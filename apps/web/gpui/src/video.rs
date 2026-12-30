use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use image::RgbaImage;
use media_core::{
    danmaku::Clock,
    playback::{
        CdnEndpoint, Enhancement, Phase, PlaybackInfo, PlaybackStats, Status, SubtitleDelay,
        SubtitleFile, VideoColor, VideoStreamInfo, interpolation,
    },
    source::Source,
    time::Instant,
};
use media_output::{Backend, BgraImage, Command, Frame, Options, OutputGate, Player, Reporter, Updates};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;

use crate::VIRTUAL_MEDIA_BASE;

#[derive(Clone, Debug, PartialEq)]
struct VttCue {
    start: f64,
    end: f64,
    text: String,
}

type SubtitleRegistry = Arc<Mutex<HashMap<PathBuf, Arc<[VttCue]>>>>;

struct PreparedVtt {
    path: PathBuf,
    registry: SubtitleRegistry,
}

impl AsRef<Path> for PreparedVtt {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for PreparedVtt {
    fn drop(&mut self) {
        if let Ok(mut map) = self.registry.lock() {
            map.remove(&self.path);
        }
    }
}

fn parse_vtt_timestamp(raw: &str) -> Option<f64> {
    let cleaned = raw.trim().replace(',', ".");
    let mut parts = cleaned.split(':');
    let first = parts.next()?;
    let second = parts.next()?;
    let (hours, minutes, seconds) = match parts.next() {
        Some(third) => {
            if parts.next().is_some() {
                return None;
            }
            (first.parse::<f64>().ok()?, second.parse::<f64>().ok()?, third.parse::<f64>().ok()?)
        }
        None => (0.0, first.parse::<f64>().ok()?, second.parse::<f64>().ok()?),
    };
    if !hours.is_finite() || !minutes.is_finite() || !seconds.is_finite() {
        return None;
    }
    Some(hours * 3600.0 + minutes * 60.0 + seconds)
}

fn strip_vtt_tags(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut in_tag = false;
    for ch in line.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn parse_vtt(input: &str) -> Vec<VttCue> {
    let normalized = input
        .strip_prefix('\u{feff}')
        .unwrap_or(input)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut cues = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed.is_empty()
            || trimmed.starts_with("WEBVTT")
            || trimmed.starts_with("NOTE")
            || trimmed.starts_with("STYLE")
            || trimmed.starts_with("REGION")
        {
            if trimmed.starts_with("NOTE")
                || trimmed.starts_with("STYLE")
                || trimmed.starts_with("REGION")
            {
                while i < lines.len() && !lines[i].trim().is_empty() {
                    i += 1;
                }
            }
            i += 1;
            continue;
        }

        if let Some((start_raw, rest)) = trimmed.split_once("-->") {
            let end_raw = rest.split_whitespace().next().unwrap_or("");
            i += 1;
            let mut text_lines = Vec::new();
            while i < lines.len() && !lines[i].trim().is_empty() {
                let cleaned = strip_vtt_tags(lines[i]).trim().to_owned();
                if !cleaned.is_empty() {
                    text_lines.push(cleaned);
                }
                i += 1;
            }
            if let (Some(start), Some(end)) =
                (parse_vtt_timestamp(start_raw), parse_vtt_timestamp(end_raw))
                && end > start
                && !text_lines.is_empty()
            {
                cues.push(VttCue { start, end, text: text_lines.join("\n") });
            }
            continue;
        }

        i += 1;
    }

    cues
}

fn active_cue_text(cues: &[VttCue], position: f64, delay: SubtitleDelay) -> Option<String> {
    if !position.is_finite() || position < 0.0 {
        return None;
    }
    let query = delay.subtitle_time(Duration::from_secs_f64(position))?.as_secs_f64();
    let mut matched: Vec<&str> = Vec::new();
    for cue in cues {
        if cue.start <= query && query < cue.end {
            matched.push(cue.text.as_str());
        }
    }
    (!matched.is_empty()).then(|| matched.join("\n"))
}

pub struct WebVideoBackend {
    media_base_url: String,
    fallback_video_url: String,
    subtitles: SubtitleRegistry,
    next_vtt_id: AtomicU64,
}

impl WebVideoBackend {
    pub fn new(media_base_url: String) -> Self {
        let trimmed = media_base_url.trim_end_matches('/').to_owned();
        let fallback_video_url = format!("{trimmed}/orbit/earth.mp4");
        Self {
            media_base_url: trimmed,
            fallback_video_url,
            subtitles: Arc::new(Mutex::new(HashMap::new())),
            next_vtt_id: AtomicU64::new(1),
        }
    }

    fn resolve_url(&self, media: &Source) -> String {
        let raw = match media {
            Source::Online(online) => online.candidates.first().map(|candidate| candidate.url.as_str()),
            Source::Local(_) | Source::File(_) => None,
        };
        match raw {
            Some(url) if url.starts_with(VIRTUAL_MEDIA_BASE) => {
                let suffix = &url[VIRTUAL_MEDIA_BASE.len()..];
                format!("{}{suffix}", self.media_base_url)
            }
            Some(url) if !url.is_empty() => url.to_owned(),
            _ => self.fallback_video_url.clone(),
        }
    }

    fn spawn_session(
        &self,
        media: Source,
        options: Options,
        preview: bool,
    ) -> io::Result<(Box<dyn Player>, Updates)> {
        let url = self.resolve_url(&media);
        let (updates, reporter) = Updates::channel();
        let (commands_tx, commands_rx) = async_channel::unbounded();
        let gate = OutputGate::default();
        let alive = Arc::new(AtomicBool::new(true));

        let player = WebVideoPlayer {
            commands: commands_tx,
            gate: gate.clone(),
            alive: alive.clone(),
        };

        wasm_bindgen_futures::spawn_local(run_video_loop(VideoLoopSession {
            url,
            options,
            preview,
            commands: commands_rx,
            reporter,
            gate,
            alive,
            subtitles: self.subtitles.clone(),
        }));

        Ok((Box::new(player), updates))
    }
}

impl Backend for WebVideoBackend {
    fn start(
        &self,
        media: Source,
        _title: String,
        options: Options,
        _user_agent: &'static str,
    ) -> io::Result<(Box<dyn Player>, Updates)> {
        self.spawn_session(media, options, false)
    }

    fn start_preview(
        &self,
        media: Source,
        _title: String,
        options: Options,
        _user_agent: &'static str,
    ) -> io::Result<(Box<dyn Player>, Updates)> {
        self.spawn_session(media, options, true)
    }

    fn prepare_vtt(&self, text: &str) -> io::Result<SubtitleFile> {
        let cues: Arc<[VttCue]> = parse_vtt(text).into();
        let id = self.next_vtt_id.fetch_add(1, Ordering::Relaxed);
        let path = PathBuf::from(format!("/browser-vtt-{id}.vtt"));
        let mut map = self.subtitles.lock().unwrap_or_else(|e| e.into_inner());
        map.insert(path.clone(), cues);
        Ok(SubtitleFile::Vtt(Arc::new(PreparedVtt {
            path,
            registry: self.subtitles.clone(),
        })))
    }

    fn wait_for_stopped_players(&self) {}
}

struct WebVideoPlayer {
    commands: async_channel::Sender<Command>,
    gate: OutputGate,
    alive: Arc<AtomicBool>,
}

impl Player for WebVideoPlayer {
    fn is_running(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    fn output_gate(&self) -> OutputGate {
        self.gate.clone()
    }

    fn send(&self, command: Command) {
        let _ = self.commands.try_send(command);
    }

    fn resize(&self, _width: f32, _height: f32, _scale: f32) {}
}

impl Drop for WebVideoPlayer {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
        self.commands.close();
    }
}

struct DomVideoGuard {
    video: web_sys::HtmlVideoElement,
}

impl Drop for DomVideoGuard {
    fn drop(&mut self) {
        let _ = self.video.pause();
        self.video.remove_attribute("src").ok();
        self.video.load();
        let element: &web_sys::Element = self.video.as_ref();
        element.remove();
    }
}

async fn sleep_ms(ms: i32) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
    });
    let _ = JsFuture::from(promise).await;
}

async fn try_play_video(video: &web_sys::HtmlVideoElement, allow_audio: bool) {
    if !allow_audio {
        video.set_muted(true);
    }
    if let Ok(promise) = video.play()
        && JsFuture::from(promise).await.is_err()
    {
        video.set_muted(true);
        if let Ok(retry) = video.play() {
            let _ = JsFuture::from(retry).await;
        }
    }
}

fn create_dom_video(
    url: &str,
    muted: bool,
) -> Result<(DomVideoGuard, web_sys::HtmlCanvasElement, web_sys::CanvasRenderingContext2d), String> {
    let window = web_sys::window().ok_or_else(|| "缺少浏览器窗口对象。".to_owned())?;
    let document = window.document().ok_or_else(|| "缺少浏览器文档对象。".to_owned())?;
    let video: web_sys::HtmlVideoElement = document
        .create_element("video")
        .map_err(|_| "无法创建 HTML5 video 元素。".to_owned())?
        .dyn_into()
        .map_err(|_| "HTML5 video 类型转换失败。".to_owned())?;

    video.set_cross_origin(Some("anonymous"));
    video.set_preload("auto");
    video.set_attribute("playsinline", "true").ok();
    video.set_attribute("webkit-playsinline", "true").ok();
    video.set_muted(muted);
    let style = video.style();
    let _ = style.set_property("position", "fixed");
    let _ = style.set_property("left", "0");
    let _ = style.set_property("top", "0");
    let _ = style.set_property("width", "2px");
    let _ = style.set_property("height", "2px");
    let _ = style.set_property("opacity", "0.001");
    let _ = style.set_property("pointer-events", "none");
    let _ = style.set_property("z-index", "-1");

    if let Some(body) = document.body() {
        let _ = body.append_child(&video);
    }
    video.set_src(url);
    video.load();

    let canvas: web_sys::HtmlCanvasElement = document
        .create_element("canvas")
        .map_err(|_| "无法创建视频帧画布。".to_owned())?
        .dyn_into()
        .map_err(|_| "视频帧画布类型转换失败。".to_owned())?;

    let context_options = js_sys::Object::new();
    let _ =
        js_sys::Reflect::set(&context_options, &JsValue::from_str("willReadFrequently"), &JsValue::TRUE);
    let ctx: web_sys::CanvasRenderingContext2d = canvas
        .get_context_with_context_options("2d", &context_options)
        .ok()
        .flatten()
        .ok_or_else(|| "无法初始化 2D 帧提取上下文。".to_owned())?
        .dyn_into()
        .map_err(|_| "2D 上下文类型转换失败。".to_owned())?;

    Ok((DomVideoGuard { video }, canvas, ctx))
}

fn extract_bgra_frame(
    video: &web_sys::HtmlVideoElement,
    canvas: &web_sys::HtmlCanvasElement,
    ctx: &web_sys::CanvasRenderingContext2d,
) -> Option<(BgraImage, [u32; 2])> {
    if video.ready_state() < 2 {
        return None;
    }
    let width = video.video_width();
    let height = video.video_height();
    if width == 0 || height == 0 {
        return None;
    }
    if canvas.width() != width || canvas.height() != height {
        canvas.set_width(width);
        canvas.set_height(height);
    }
    ctx.draw_image_with_html_video_element(video, 0.0, 0.0).ok()?;
    let image_data = ctx.get_image_data(0.0, 0.0, f64::from(width), f64::from(height)).ok()?;
    let mut bytes = image_data.data().0;
    for pixel in bytes.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let bgra = RgbaImage::from_raw(width, height, bytes)?;
    Some((BgraImage::from_bgra(bgra), [width, height]))
}

fn clone_bgra(bytes: &[u8], size: [u32; 2]) -> Option<BgraImage> {
    RgbaImage::from_raw(size[0], size[1], bytes.to_vec()).map(BgraImage::from_bgra)
}

fn buffered_end(video: &web_sys::HtmlVideoElement, position: f64) -> Option<f64> {
    let ranges: web_sys::TimeRanges = video.buffered();
    let count = ranges.length();
    let mut best = None;
    for idx in 0..count {
        let Ok(start) = ranges.start(idx) else {
            continue;
        };
        let Ok(end) = ranges.end(idx) else {
            continue;
        };
        if (position + 0.25 >= start && position <= end + 0.5) || best.is_none() {
            best = Some(end);
        }
    }
    best
}

struct VideoLoopSession {
    url: String,
    options: Options,
    preview: bool,
    commands: async_channel::Receiver<Command>,
    reporter: Reporter,
    gate: OutputGate,
    alive: Arc<AtomicBool>,
    subtitles: SubtitleRegistry,
}

async fn run_video_loop(session: VideoLoopSession) {
    let VideoLoopSession {
        url,
        options,
        preview,
        commands,
        reporter,
        gate,
        alive,
        subtitles,
    } = session;
    reporter.begin_attempt();

    let mut volume = options.output.volume.level;
    let mut segment_muted = false;
    let initial_muted = preview || volume == 0 || gate.muted();
    let (guard, canvas, ctx) = match create_dom_video(&url, initial_muted) {
        Ok(created) => created,
        Err(error) => {
            reporter.publish(Some(Status { phase: Phase::Failed(error), ..Status::default() }), None);
            alive.store(false, Ordering::Release);
            return;
        }
    };

    let video = &guard.video;
    let applied_volume = f64::from(volume.min(100)) / 100.0;
    video.set_volume(applied_volume.clamp(0.0, 1.0));

    let failed_flag = Arc::new(AtomicBool::new(false));
    let on_error_flag = failed_flag.clone();
    let error_closure = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
        on_error_flag.store(true, Ordering::Release);
    });
    video
        .add_event_listener_with_callback("error", error_closure.as_ref().unchecked_ref())
        .ok();

    let mut speed = 1.0_f64;
    let mut desired_paused = options.start.paused;
    let mut suspended = false;
    let mut seek_revision = 0_u64;
    let mut subtitle_revision = 0_u64;
    let mut primary_cues: Option<Arc<[VttCue]>> = None;
    let mut secondary_cues: Option<Arc<[VttCue]>> = None;
    let mut subtitle_delay = SubtitleDelay::default();
    let mut pending_initial_seek = options.start.position.map(|pos| pos.as_secs_f64());
    let mut danmaku_clock = Clock::default();
    let mut last_frame_pos = -1.0_f64;
    let mut force_frame = true;
    let mut last_captured: Option<(Vec<u8>, [u32; 2])> = None;
    let mut info_cache: Option<Arc<PlaybackInfo>> = None;

    if !desired_paused {
        try_play_video(video, !initial_muted).await;
    }

    while alive.load(Ordering::Acquire) && !reporter.is_closed() {
        while let Ok(command) = commands.try_recv() {
            match command {
                Command::TogglePause => {
                    desired_paused = !desired_paused;
                    if desired_paused || suspended {
                        let _ = video.pause();
                    } else {
                        let allow_audio = !preview && !segment_muted && !gate.muted() && volume > 0;
                        try_play_video(video, allow_audio).await;
                    }
                    force_frame = true;
                }
                Command::SetPaused(paused) => {
                    desired_paused = paused;
                    if desired_paused || suspended {
                        let _ = video.pause();
                    } else {
                        let allow_audio = !preview && !segment_muted && !gate.muted() && volume > 0;
                        try_play_video(video, allow_audio).await;
                    }
                    force_frame = true;
                }
                Command::Suspend => {
                    suspended = true;
                    let _ = video.pause();
                }
                Command::Resume { paused } => {
                    suspended = false;
                    desired_paused = paused;
                    if !desired_paused {
                        let allow_audio = !preview && !segment_muted && !gate.muted() && volume > 0;
                        try_play_video(video, allow_audio).await;
                    }
                    force_frame = true;
                }
                Command::SetSpeed(next_speed) => {
                    speed = next_speed.clamp(0.25, 4.0);
                    video.set_playback_rate(speed);
                }
                Command::SetVolume(next_volume) => {
                    volume = next_volume;
                    let normalized = (f64::from(volume.min(100)) / 100.0).clamp(0.0, 1.0);
                    video.set_volume(normalized);
                    let muted = preview || segment_muted || gate.muted() || volume == 0;
                    video.set_muted(muted);
                }
                Command::SetSegmentMute(mute) => {
                    segment_muted = mute;
                    let muted = preview || segment_muted || gate.muted() || volume == 0;
                    video.set_muted(muted);
                }
                Command::SeekTo { position, revision } => {
                    seek_revision = revision;
                    let clamped = position.max(0.0);
                    video.set_current_time(clamped);
                    danmaku_clock.reset();
                    force_frame = true;
                }
                Command::Replay { revision } => {
                    seek_revision = revision;
                    desired_paused = false;
                    video.set_current_time(0.0);
                    danmaku_clock.reset();
                    let allow_audio = !preview && !segment_muted && !gate.muted() && volume > 0;
                    try_play_video(video, allow_audio).await;
                    force_frame = true;
                }
                Command::SetSubtitle { file, secondary, delay, revision } => {
                    subtitle_revision = revision;
                    subtitle_delay = delay;
                    let map = subtitles.lock().unwrap_or_else(|e| e.into_inner());
                    primary_cues = file.as_ref().and_then(|f| map.get(f.path()).cloned());
                    secondary_cues = secondary.as_ref().and_then(|f| map.get(f.path()).cloned());
                }
                Command::SetSubtitleDelay(delay) => {
                    subtitle_delay = delay;
                }
                Command::CaptureFrame(capture) => {
                    let result = extract_bgra_frame(video, &canvas, &ctx)
                        .map(|(image, _)| image)
                        .or_else(|| {
                            last_captured
                                .as_ref()
                                .and_then(|(bytes, size)| clone_bgra(bytes, *size))
                        })
                        .ok_or_else(|| "视频画面尚未就绪。".to_owned());
                    let _ = capture.reply.try_send(result);
                }
                Command::SetAudioOnly(_)
                | Command::SetAudioDelay(_)
                | Command::Video(_)
                | Command::Rotate(_) => {}
            }
        }

        if failed_flag.load(Ordering::Acquire) {
            reporter.publish(
                Some(Status {
                    phase: Phase::Failed("浏览器无法加载或解码演示视频流。".to_owned()),
                    ..Status::default()
                }),
                None,
            );
            break;
        }

        if let Some(target_pos) = pending_initial_seek
            && video.ready_state() >= 1
        {
            video.set_current_time(target_pos.max(0.0));
            pending_initial_seek = None;
            force_frame = true;
        }

        let raw_duration = video.duration();
        let duration = if raw_duration.is_finite() && raw_duration > 0.0 {
            raw_duration
        } else {
            0.0
        };
        let raw_pos = video.current_time();
        let position = if raw_pos.is_finite() && raw_pos >= 0.0 {
            if duration > 0.0 {
                raw_pos.min(duration)
            } else {
                raw_pos
            }
        } else {
            0.0
        };

        let ready = video.ready_state();
        let ended = video.ended();
        let phase = if ended {
            Phase::Ended
        } else if ready < 2 {
            if duration > 0.0 {
                Phase::Buffering
            } else {
                Phase::Loading
            }
        } else if desired_paused || suspended || video.paused() {
            if !desired_paused && !suspended && !ended {
                try_play_video(video, false).await;
            }
            if video.paused() {
                Phase::Paused
            } else {
                Phase::Playing
            }
        } else {
            Phase::Playing
        };

        let playing = matches!(phase, Phase::Playing);
        danmaku_clock.observe(position, playing, speed, Instant::now());

        let width = video.video_width();
        let height = video.video_height();
        let display_size = (width > 0 && height > 0).then_some([width, height]);

        if info_cache.is_none()
            && let Some(size) = display_size
        {
            info_cache = Some(Arc::new(PlaybackInfo {
                video: Some(VideoStreamInfo {
                    resolution: Some(size),
                    codec: Some("H.264 (AVC1)".to_owned()),
                    source_fps: Some(24.0),
                    color: VideoColor {
                        primaries: Some("BT.709".to_owned()),
                        transfer: Some("BT.709".to_owned()),
                        matrix: Some("BT.709".to_owned()),
                        pixel_format: Some("BGRA8 (HTML5 Canvas)".to_owned()),
                        bit_depth: Some(8),
                        dynamic_range: Some(media_core::playback::DynamicRange::Sdr),
                    },
                    decoder: Some("Browser HTML5 Video".to_owned()),
                    hardware_decoder: None,
                    hardware_decoder_mode: Some("Web Platform".to_owned()),
                }),
                audio: None,
                video_cdn: Some(CdnEndpoint { host: "demo-media".to_owned(), url: url.clone() }),
                audio_cdn: None,
            }));
        }

        if gate.levels_requested() {
            let level = if playing && !video.muted() && volume > 0 {
                (f32::from(volume.min(100)) / 100.0) * 0.45
            } else {
                0.0
            };
            gate.publish_level(level);
        }

        let should_extract = gate.video_visible()
            && ready >= 2
            && (force_frame || (position - last_frame_pos).abs() >= 0.015);
        let frame = if should_extract {
            if let Some((bgra, size)) = extract_bgra_frame(video, &canvas, &ctx) {
                last_frame_pos = position;
                force_frame = false;
                let raw_clone = bgra.into_bgra();
                last_captured = Some((raw_clone.as_raw().clone(), size));
                Some(Frame::Pixels(BgraImage::from_bgra(raw_clone)))
            } else {
                None
            }
        } else {
            None
        };

        let buf_end = buffered_end(video, position);
        let status = Status {
            phase,
            exhausted_routes: None,
            position,
            duration,
            seekable: duration > 0.0,
            seek_revision,
            confirmed_position: Some(Duration::from_secs_f64(position)),
            danmaku_clock,
            display_size,
            info: info_cache.clone(),
            stats: PlaybackStats {
                render_fps: playing.then_some(24.0),
                buffer_end_seconds: buf_end,
                buffer_seconds: buf_end.map(|end| (end - position).max(0.0)),
                ..PlaybackStats::default()
            },
            subtitle_revision,
            subtitle_text: primary_cues
                .as_deref()
                .and_then(|cues| active_cue_text(cues, position, subtitle_delay)),
            secondary_subtitle_text: secondary_cues
                .as_deref()
                .and_then(|cues| active_cue_text(cues, position, subtitle_delay)),
            subtitle_error: None,
            speed,
            volume: Some(volume),
            super_resolution: Enhancement::default(),
            interpolation: interpolation::Report::default(),
            supports_super_resolution: false,
        };

        reporter.publish(Some(status), frame);
        sleep_ms(if playing { 33 } else { 80 }).await;
    }

    video
        .remove_event_listener_with_callback("error", error_closure.as_ref().unchecked_ref())
        .ok();
    alive.store(false, Ordering::Release);
    reporter.close();
}

#[cfg(test)]
mod tests {
    use media_core::playback::Direction;

    use super::*;

    #[test]
    fn parses_webvtt_cues_and_resolves_delay() {
        let vtt = "\u{feff}WEBVTT\n\nNOTE header note\n\n1\n00:00:01.000 --> 00:00:03.500 align:middle\n<i>第一行</i> &amp; 测试\n第二行\n\n00:05.000 --> 00:07.000\nSecond cue\n";
        let cues = parse_vtt(vtt);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].text, "第一行 & 测试\n第二行");
        assert_eq!(cues[1].text, "Second cue");

        let zero = SubtitleDelay::default();
        assert_eq!(active_cue_text(&cues, 0.5, zero), None);
        assert_eq!(active_cue_text(&cues, 1.5, zero).as_deref(), Some("第一行 & 测试\n第二行"));
        assert_eq!(active_cue_text(&cues, 5.5, zero).as_deref(), Some("Second cue"));

        let delayed = zero.step(Direction::Forward).step(Direction::Forward);
        assert_eq!(active_cue_text(&cues, 1.1, delayed), None);
        assert_eq!(active_cue_text(&cues, 1.3, delayed).as_deref(), Some("第一行 & 测试\n第二行"));
    }
}
