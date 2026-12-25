#[cfg(any(target_os = "ios", target_os = "tvos"))]
mod apple;
#[cfg(any(target_os = "ios", target_os = "tvos"))]
use apple as platform;
#[cfg(not(any(target_os = "ios", target_os = "tvos")))]
mod android;
#[cfg(not(any(target_os = "ios", target_os = "tvos")))]
use android as platform;

use std::{
    collections::HashMap,
    convert::Infallible,
    future::Future,
    path::PathBuf,
    pin::pin,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicI64, Ordering},
        mpsc,
    },
    task::{Context, Poll, Waker},
    thread::{self, JoinHandle},
    time::Duration,
};

use libmpv2::Mpv;
use media_core::{
    playback::{
        Buffer, Command, DynamicRange, HardwareDecoder, Mode, Options, OutputOptions, Phase, Start,
        Status, VideoCommand, VideoOptions, Volume, session::Updates,
    },
    source::{AudioCandidates, LocalMedia, LocalTracks, Media, MediaCandidate, Source},
};
use media_mpv::{Changes, Job, Render, Session, VideoOutput, diagnostics::Measurements};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    primary: String,
    audio: Option<String>,
    #[serde(default)]
    segments: Vec<(PathBuf, u64)>,
    root: Option<PathBuf>,
    audio_only: bool,
    live: bool,
    agent: String,
    referer: String,
    #[cfg(not(any(target_os = "ios", target_os = "tvos")))]
    ca: Option<String>,
    position: u64,
    paused: bool,
    rate: u16,
    volume: u16,
    #[serde(default)]
    volume_gain_db: f64,
    buffer: Option<Buffer>,
}

impl Request {
    fn output(&self) -> (OutputOptions, f64) {
        let mut buffer = self
            .buffer
            .unwrap_or(if self.live { Buffer::LIVE } else { Buffer::VOD });
        buffer.normalize();
        let gain = if self.live || !self.volume_gain_db.is_finite() {
            0.
        } else {
            self.volume_gain_db.clamp(-96., 12.)
        };
        let output = OutputOptions {
            hardware: Default::default(),
            super_resolution: Default::default(),
            hdr: Default::default(),
            interpolation: Default::default(),
            buffer,
            volume: Volume {
                level: self.volume,
                ..Volume::default()
            },
        };
        (output, gain)
    }

    fn source(self) -> Result<Source, String> {
        if let Some(root) = self.root {
            let file = |path: PathBuf| {
                let relative = path.strip_prefix(&root).map_err(|_| "local path")?;
                let mut checked = root.clone();
                if !checked.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
                    return Err("local root".to_owned());
                }
                for component in relative.components() {
                    let std::path::Component::Normal(name) = component else {
                        return Err("local path".to_owned());
                    };
                    checked.push(name);
                    if !checked
                        .symlink_metadata()
                        .is_ok_and(|meta| !meta.is_symlink())
                    {
                        return Err("local file".to_owned());
                    }
                }
                if !checked.is_file() {
                    return Err("local file".to_owned());
                }
                Ok(checked)
            };
            let tracks = if self.audio_only {
                LocalTracks::Audio(file(self.primary.into())?)
            } else {
                let parts = if self.segments.is_empty() {
                    vec![(file(self.primary.into())?, 0)]
                } else {
                    self.segments
                        .into_iter()
                        .map(|(path, ms)| Ok((file(path)?, ms)))
                        .collect::<Result<_, String>>()?
                };
                LocalTracks::Video {
                    parts,
                    audio: self.audio.map(PathBuf::from).map(file).transpose()?,
                }
            };
            return Ok(Source::Local(LocalMedia {
                tracks,
                volume: None,
            }));
        }
        let audio = self.audio.map(|primary| {
            Arc::new(AudioCandidates {
                primary,
                backups: vec![],
            })
        });
        Ok(Source::Online(Media {
            audio_key: None,
            volume: None,
            candidates: vec![MediaCandidate {
                url: self.primary,
                audio,
            }],
            referer: self.referer,
        }))
    }
}

struct Direct<'a>(&'a Mpv);

impl VideoOutput for Direct<'_> {
    type Frame = ();
    type Capture = Infallible;

    fn command(&mut self, _: VideoCommand, _: &Phase, _: &mut Measurements) -> Changes {
        Changes::default()
    }
    fn capture(&self, request: Infallible) {
        match request {}
    }
    fn can_fallback(&self) -> bool {
        false
    }
    fn fallback(&mut self) -> Result<(), String> {
        Err("native output".into())
    }

    fn render(&mut self, pass: &mut Render<()>) -> Result<Option<()>, String> {
        if !pass.due || pass.ready || !pass.visible || pass.display_size.is_none() {
            return Ok(None);
        }
        platform::validate(self.0)?;
        Ok(Some(()))
    }
}

fn play(
    target: platform::Target,
    request: Request,
    commands: mpsc::Receiver<Command>,
    reporter: Arc<media_core::playback::session::Reporter<()>>,
) -> Result<(), String> {
    #[cfg(not(any(target_os = "ios", target_os = "tvos")))]
    let _guard = target.initialize()?;
    let (output, gain) = request.output();
    let mode = if request.live {
        Mode::Live { audio_only: false }
    } else {
        Mode::vod(request.audio_only)
    };
    let options = Options {
        window_id: 0,
        target: None::<()>,
        mode,
        output,
        mode_switch: false,
        startup_trace: None,
        start: Start {
            position: (request.position > 0).then(|| Duration::from_millis(request.position)),
            paused: request.paused,
        },
        video: VideoOptions {
            rate: request.rate,
            ..VideoOptions::default()
        },
    };
    let online = request.root.is_none();
    let mut configured = Ok(());
    let mpv = Mpv::with_initializer(|init| {
        configured = (|| {
            media_mpv::configure(&init, &output, &request.agent, online, request.live, gain)?;
            target.configure(&init, &request)
        })();
        Ok(())
    })
    .map_err(|e| e.to_string())?;
    configured.map_err(|e| e.to_string())?;
    if reporter.is_closed() {
        return Ok(());
    }
    let job = Job {
        media: request.source()?,
        commands,
        options,
        reporter,
        title: "GiliGili".into(),
        initial_read_ahead: None,
        relay: None,
        gate: Default::default(),
    };
    let shutdown = unsafe { libmpv2_sys::mpv_create_client(mpv.ctx.as_ptr(), std::ptr::null()) };
    if shutdown.is_null() {
        return Err("mpv client".into());
    }
    let result =
        Session::new(&mpv, gain).and_then(|mut session| session.play(job, |_, _| Ok(Direct(&mpv))));
    drop(mpv);
    unsafe { libmpv2_sys::mpv_terminate_destroy(shutdown) };
    result
}

struct Player {
    commands: mpsc::Sender<Command>,
    worker: JoinHandle<()>,
    updates: Updates<()>,
    revision: u64,
}

static PLAYERS: LazyLock<Mutex<HashMap<i64, Player>>> = LazyLock::new(Default::default);
static NEXT: AtomicI64 = AtomicI64::new(1);

fn open(target: platform::Target, request: Request) -> i64 {
    let (commands, receiver) = mpsc::channel();
    let (mut updates, reporter) = Updates::channel();
    let reporter = Arc::new(reporter);
    reporter.begin_attempt();
    let Ok(handle) = thread::Builder::new()
        .name("gili-mpv".into())
        .spawn(move || {
            if let Err(reason) = play(target, request, receiver, reporter.clone()) {
                reporter.publish(
                    Some(Status {
                        phase: Phase::Failed(reason),
                        ..Default::default()
                    }),
                    None,
                );
                reporter.close();
            }
        })
    else {
        return 0;
    };
    updates.wake_worker_on_close(handle.thread().clone());
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    PLAYERS.lock().unwrap_or_else(|e| e.into_inner()).insert(
        id,
        Player {
            commands,
            worker: handle,
            updates,
            revision: 0,
        },
    );
    id
}

fn control(id: i64, op: i32, value: i64) {
    let mut players = PLAYERS.lock().unwrap_or_else(|e| e.into_inner());
    if op == 0 {
        let player = players.remove(&id);
        drop(players);
        if let Some(player) = player {
            drop(player.updates);
            let _ = player.worker.join();
        }
        return;
    }
    let Some(player) = players.get_mut(&id) else {
        return;
    };
    let command = match op {
        1 => Command::SetPaused(value != 0),
        2 => {
            player.revision += 1;
            Command::SeekTo {
                position: value.max(0) as f64 / 1000.,
                revision: player.revision,
            }
        }
        3 => Command::SetSpeed(value as f64 / 100.),
        4 => Command::SetVolume(value.clamp(0, 100) as u16),
        _ => return,
    };
    let _ = player.commands.send(command);
    player.worker.thread().unpark();
}

fn snapshot(status: Status, frame: bool) -> String {
    let phase = match status.phase {
        Phase::Failed(_) => "failed",
        Phase::Playing => "playing",
        Phase::Paused => "paused",
        Phase::Ended => "ended",
        Phase::Loading | Phase::Buffering => "buffering",
    };
    let video = status.info.as_ref().and_then(|info| info.video.as_ref());
    let audio = status.info.as_ref().and_then(|info| info.audio.as_ref());
    let range = video.and_then(|v| v.color.dynamic_range).map(|v| match v {
        DynamicRange::Sdr => "sdr",
        DynamicRange::Hlg => "hlg",
        DynamicRange::Hdr10 | DynamicRange::Pq => "pq",
        DynamicRange::DolbyVision { .. } => "dv",
    });
    let hw = video.and_then(|v| match &v.hardware_decoder {
        Some(HardwareDecoder::Hardware(name)) => Some(name),
        _ => None,
    });
    let stats = status.stats;
    let millis = |seconds: f64| (seconds * 1000.).round() as u64;
    json!({
        "phase": phase,
        "frame": frame,
        "position": millis(status.position),
        "duration": millis(status.duration),
        "revision": status.seek_revision,
        "size": status.display_size,
        "seekable": status.seekable,
        "decoder": hw,
        "videoCodec": video.and_then(|v| v.codec.as_ref()),
        "range": range,
        "sourceFps": video.and_then(|v| v.source_fps),
        "primaries": video.and_then(|v| v.color.primaries.as_ref()),
        "bitDepth": video.and_then(|v| v.color.bit_depth),
        "audioCodec": audio.and_then(|a| a.codec.as_ref()),
        "channels": audio.and_then(|a| a.channel_count),
        "sampleRate": audio.and_then(|a| a.sample_rate),
        "videoBitrate": stats.video_bitrate,
        "audioBitrate": stats.audio_bitrate,
        "bufferMs": stats.buffer_seconds.map(millis),
        "bufferEnd": stats.buffer_end_seconds.map(millis),
        "droppedFrames": stats.decoder_dropped_frames.unwrap_or(0) + stats.output_dropped_frames.unwrap_or(0)
    }).to_string()
}

fn poll(id: i64) -> Option<String> {
    let update = {
        let mut players = PLAYERS.lock().unwrap_or_else(|e| e.into_inner());
        let player = players.get_mut(&id)?;
        let mut cx = Context::from_waker(Waker::noop());
        let mut next = pin!(player.updates.next());
        match next.as_mut().poll(&mut cx) {
            Poll::Ready(Some(update)) => update,
            _ => return None,
        }
    };

    Some(snapshot(update.status?, update.frame.is_some()))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    fn request() -> Result<Request, serde_json::Error> {
        serde_json::from_value(json!({
            "primary": "https://example.invalid/video", "audioOnly": false, "live": false,
            "agent": "GiliGili", "referer": "", "position": 0, "paused": true,
            "rate": 100, "volume": 60
        }))
    }

    #[test]
    fn older_sources_keep_default_buffers_and_no_gain() -> Result<(), serde_json::Error> {
        let mut request = request()?;
        let (output, gain) = request.output();
        assert_eq!(output.buffer, Buffer::VOD);
        assert_eq!(gain, 0.);
        request.live = true;
        request.volume_gain_db = 3.;
        let (output, gain) = request.output();
        assert_eq!(output.buffer, Buffer::LIVE);
        assert_eq!(gain, 0.);
        Ok(())
    }

    #[test]
    fn host_options_reach_the_mpv_demuxer_and_audio_output()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut request = request()?;
        request.buffer = Some(Buffer {
            mib: 64,
            seconds: 30,
        });
        request.volume_gain_db = -4.;
        unsafe { libmpv2_sys::load(std::path::Path::new("libmpv.so.2"))? };
        let (output, gain) = request.output();
        assert_eq!(output.volume.level, 60);
        let mpv = Mpv::with_initializer(|init| {
            media_mpv::configure(&init, &output, &request.agent, true, request.live, gain)?;
            init.set_option("vo", "null")?;
            init.set_option("ao", "null")
        })?;
        assert_eq!(
            mpv.get_property::<i64>("options/demuxer-max-bytes")?,
            64 * 1024 * 1024
        );
        assert_eq!(mpv.get_property::<f64>("options/cache-secs")?, 30.);
        if let Ok(db) = mpv.get_property::<f64>("options/volume-gain") {
            assert_eq!(db, -4.);
        } else {
            assert!(mpv.get_property::<String>("options/af")?.contains("-4dB"));
        }
        Ok(())
    }
}
