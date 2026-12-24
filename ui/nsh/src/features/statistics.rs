//! On-demand statistics shared by native video, audio and live playback.
//! Only mounted reports poll. Nothing from the source or track URL is shown.
use super::*;
use app_core::streams::VideoManifest;
use media_core::playback::{
    AudioStreamInfo, DynamicRange, PlaybackStats, VideoColor, VideoStreamInfo,
};
use std::time::Duration;
use ui_model::statistics as text;

const LABELS: [&str; 13] = [
    "视频流",
    "片源帧率",
    "片源色彩",
    "视频解码",
    "视频计数",
    "音频流",
    "音频解码",
    "首帧耗时",
    "实时缓冲",
    "播放线路",
    "清单标称",
    "解码声明",
    "视频输出",
];

type Lines = [Option<String>; LABELS.len()];

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Sample {
    id: i64,
    request: u32,
    width: u32,
    height: u32,
    decoder: Option<String>,
    video_output: Option<String>,
    decoder_kind: Option<String>,
    audio_decoder: Option<String>,
    video_codec: Option<String>,
    audio_codec: Option<String>,
    video_bitrate: Option<u64>,
    audio_bitrate: Option<u64>,
    source_fps: Option<f64>,
    primaries: Option<String>,
    bit_depth: Option<u8>,
    range: Option<String>,
    sample_rate: Option<u32>,
    channels: Option<u32>,
    first_frame_ms: Option<u64>,
    rendered_frames: Option<u64>,
    dropped_frames: Option<u64>,
    buffer_ms: Option<u64>,
    candidate: Option<u32>,
    retries: Option<u32>,
}

fn name(value: Option<String>) -> Option<String> {
    value.filter(|s| {
        !s.is_empty()
            && s != "unknown"
            && s.len() <= 160
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b" ._-".contains(&b))
    })
}

impl Sample {
    fn lines(self, audio_only: bool, manifest: VideoManifest) -> Lines {
        let stats = PlaybackStats {
            buffer_seconds: self.buffer_ms.map(|n| n as f64 * 0.001),
            video_bitrate: self.video_bitrate,
            audio_bitrate: self.audio_bitrate,
            ..Default::default()
        };
        let video = VideoStreamInfo {
            resolution: (self.width > 0 && self.height > 0).then_some([self.width, self.height]),
            source_fps: self.source_fps.filter(|fps| fps.is_finite() && *fps > 0.),
            codec: name(self.video_codec),
            color: VideoColor {
                primaries: name(self.primaries),
                bit_depth: self.bit_depth,
                dynamic_range: match self.range.as_deref() {
                    Some("sdr") => Some(DynamicRange::Sdr),
                    Some("pq") => Some(DynamicRange::Pq),
                    Some("hlg") => Some(DynamicRange::Hlg),
                    _ => None,
                },
                ..Default::default()
            },
            ..Default::default()
        };
        let audio = AudioStreamInfo {
            codec: name(self.audio_codec),
            sample_rate: self.sample_rate,
            channel_count: self.channels,
            ..Default::default()
        };
        let count = match (self.rendered_frames, self.dropped_frames) {
            (Some(outputs), Some(drops)) => Some(format!("输出 {outputs} · 丢弃 {drops}")),
            (Some(n), None) => Some(format!("输出 {n}")),
            (None, Some(n)) => Some(format!("丢帧 {n}")),
            _ => None,
        };
        let declared = match (manifest.frame_rate, manifest.bitrate_bps) {
            (Some(fps), Some(bps)) => Some(format!(
                "{} fps · {:.2} Mbps",
                text::source_fps(fps),
                bps.get() as f64 / 1_000_000.
            )),
            (Some(fps), None) => Some(format!("{} fps", text::source_fps(fps))),
            (None, Some(bps)) => Some(format!("{:.2} Mbps", bps.get() as f64 / 1_000_000.)),
            (None, None) => None,
        };
        let mut lines = [
            Some(text::video_summary(&video, &stats)),
            video
                .source_fps
                .map(|fps| format!("{} fps", text::source_fps(fps))),
            Some(text::color_summary(&video.color)).filter(|s| s != text::UNKNOWN),
            name(self.decoder),
            count,
            Some(text::audio_summary(&audio, &stats)),
            name(self.audio_decoder),
            self.first_frame_ms.map(|n| format!("{n} ms")),
            Some(text::buffer_summary(&stats)),
            self.candidate.map(|n| {
                let mut s = format!("候选 {}", n.saturating_add(1));
                if let Some(retries) = self.retries {
                    s.push_str(&format!(" · 重试 {retries} 次"));
                }
                s
            }),
            declared,
            match self.decoder_kind.as_deref() {
                Some("hardware") => Some("硬件加速".to_owned()),
                Some("software") => Some("仅软件".to_owned()),
                _ => None,
            },
            match self.video_output.as_deref() {
                Some("surface") => Some("SurfaceView".to_owned()),
                Some("texture") => Some("TextureView".to_owned()),
                Some("playerLayer") => Some("AVPlayerLayer".to_owned()),
                Some("metal") => Some("Metal".to_owned()),
                _ => None,
            },
        ];
        if audio_only {
            lines[..5].fill(None);
            lines[7] = None;
            lines[10..].fill(None);
        }
        lines
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Waiting,
    Received,
    Unavailable,
}

#[derive(Clone, Copy)]
pub(super) struct Statistics {
    pub visible: Signal<bool>,
    phase: Signal<Phase>,
    pending: Stored<u8>,
    rows: [Signal<Option<String>>; LABELS.len()],
    request: Stored<u32>,
    poll: Task,
    reader: ElementRef,
    offset: Stored<f32>,
}

impl Statistics {
    pub fn new(shell: Shell) -> Self {
        let panel = Self {
            visible: signal(false),
            phase: signal(Phase::Waiting),
            pending: stored(0),
            rows: std::array::from_fn(|_| signal(None)),
            request: stored(0),
            poll: Task::new(),
            reader: element_ref(),
            offset: stored(0.),
        };
        effect(move || {
            if shell.in_pip.get() || lifecycle() == Lifecycle::Background {
                panel.close();
            }
        });
        panel
    }

    pub fn open(self, video: ElementRef) {
        let request = self.request.get().wrapping_add(1).max(1);
        self.request.replace(request);
        self.phase.set(Phase::Waiting);
        self.pending.replace(0);
        self.offset.replace(0.);
        self.visible.set(true);
        self.poll.start(async move {
            loop {
                if !self.visible.get_untracked() || self.request.get() != request {
                    break;
                }
                let unanswered = self.pending.get();
                if unanswered >= 3 {
                    self.phase.set(Phase::Unavailable);
                    break;
                }
                self.pending.replace(unanswered + 1);
                video.command("statistics", Value::from(request));
                timer(Duration::from_secs(1)).await;
            }
        });
    }

    pub fn close(self) {
        if self.visible.get_untracked() {
            self.poll.cancel();
            self.visible.set(false);
        }
    }

    pub fn receive(
        self,
        data: &Value,
        id: i64,
        audio_only: bool,
        manifest: impl FnOnce(usize) -> VideoManifest,
    ) {
        if id == 0
            || !self.visible.get_untracked()
            || self.phase.get_untracked() == Phase::Unavailable
        {
            return;
        }
        let Ok(sample) = Sample::deserialize(data) else {
            return;
        };
        if sample.id != id || sample.request != self.request.get() {
            return;
        }
        self.pending.replace(0);
        let declaration = sample
            .candidate
            .map(|n| manifest(n as usize))
            .unwrap_or_default();
        for (row, value) in self
            .rows
            .into_iter()
            .zip(sample.lines(audio_only, declaration))
        {
            if row.with_untracked(|old| *old != value) {
                row.set(value);
            }
        }
        if self.phase.get_untracked() != Phase::Received {
            self.phase.set(Phase::Received);
        }
    }

    pub fn key(self, key: &str, exit: impl FnOnce()) {
        let step = match key {
            "up" => -80.,
            "down" => 80.,
            "pageUp" => -240.,
            "pageDown" => 240.,
            "ok" | "menu" | "back" | "left" => return exit(),
            _ => return,
        };
        self.reader
            .scroll_to_offset(px((self.offset.get() + step).max(0.)), true);
    }

    pub fn panel(
        self,
        ctx: Memo<policy::UiContext>,
        audio: bool,
        close: impl Fn() + Copy + 'static,
    ) -> View {
        let config =
            kit::sheet::SheetConfig::new("media-statistics", text::title(audio)).translucent();
        let body = view()
            .flex_1()
            .p(px(tokens::space::MD))
            .child(when(
                move || self.phase.get() == Phase::Waiting,
                move || {
                    nsh_core::prelude::text("正在读取播放器信息…")
                        .text_size(move || {
                            px(tokens::TypeScale::for_distance(ctx.get().distance).body)
                        })
                        .text_color(rgb(tokens::MUTED))
                },
            ))
            .child(when(
                move || self.phase.get() == Phase::Unavailable,
                move || {
                    nsh_core::prelude::text("播放器未响应，可关闭后重试")
                        .text_size(move || {
                            px(tokens::TypeScale::for_distance(ctx.get().distance).body)
                        })
                        .text_color(rgb(tokens::MUTED))
                        .number_of_lines(2)
                },
            ))
            .child(when(
                move || self.phase.get() == Phase::Received,
                move || {
                    scroll()
                        .element_ref(&self.reader)
                        .flex_1()
                        .scrollbar(false)
                        .on_scroll(move |e: &ScrollEvent| {
                            self.offset.replace(e.offset.y.0);
                        })
                        .child(LABELS.into_iter().zip(self.rows).map(move |(key, row)| {
                            let visible = computed(move || row.with(Option::is_some));
                            when(visible, move || {
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(tokens::space::SM))
                                    .px(px(tokens::space::XS))
                                    .py(move || px(if ctx.get().is_tv() { 10. } else { 9. }))
                                    .border_b_1()
                                    .border_color(tokens::hairline())
                                    .child(
                                        nsh_core::prelude::text(key)
                                            .text_size(move || {
                                                px(tokens::TypeScale::for_distance(
                                                    ctx.get().distance,
                                                )
                                                .meta)
                                            })
                                            .text_color(rgb(tokens::MUTED))
                                            .w(move || {
                                                px(if ctx.get().is_tv() { 84. } else { 68. })
                                            })
                                            .number_of_lines(1),
                                    )
                                    .child(
                                        nsh_core::prelude::text(move || {
                                            row.get().unwrap_or_default()
                                        })
                                        .text_size(move || {
                                            px(tokens::TypeScale::for_distance(ctx.get().distance)
                                                .label)
                                        })
                                        .text_color(rgb(tokens::player::INK))
                                        .number_of_lines(3)
                                        .flex_1(),
                                    )
                            })
                        }))
                },
            ));
        kit::sheet::adaptive_sheet(ctx, config, close, body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn no_urls_fabricated_counters_or_video_in_an_audio_report() {
        let value = json!({
            "width":1920,"height":1080, "videoCodec":"h264","audioCodec":"aac",
            "decoder":"https://example.invalid/private?signature=never",
            "audioDecoder":"c2.android.aac.decoder",
            "decoderKind":"software","videoOutput":"texture",
            "renderedFrames":123, "droppedFrames":0, "bitDepth":10,
            "range":"pq", "candidate":0, "bufferMs":0, "firstFrameMs":321
        });
        let video = Sample::deserialize(&value)
            .unwrap()
            .lines(false, VideoManifest::default());
        assert_eq!(video[0].as_deref(), Some("1920×1080 · H.264 (AVC)"));
        assert!(video[1].is_none() && video[3].is_none());
        assert_eq!(video[2].as_deref(), Some("10-bit · HDR (PQ)"));
        assert_eq!(video[4].as_deref(), Some("输出 123 · 丢弃 0"));
        assert_eq!(video[8].as_deref(), Some("0.0 秒"));
        assert_eq!(video[11].as_deref(), Some("仅软件"));
        assert_eq!(video[12].as_deref(), Some("TextureView"));
        let audio = Sample::deserialize(&value)
            .unwrap()
            .lines(true, VideoManifest::default());
        assert!(audio[..5].iter().all(Option::is_none) && audio[7].is_none());
        assert_eq!(audio[6].as_deref(), Some("c2.android.aac.decoder"));
        assert!(audio[10..].iter().all(Option::is_none));
        let missing = Sample::default().lines(false, VideoManifest::default());
        assert_eq!(missing[8].as_deref(), Some("未报告"));
        assert!(missing[4].is_none());
    }
}
