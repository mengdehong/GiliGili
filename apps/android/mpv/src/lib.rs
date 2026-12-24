use std::{
    collections::HashMap,
    convert::Infallible,
    ffi::c_void,
    future::Future,
    path::{Path, PathBuf},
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

use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JClass, JObject, JString},
    sys::{jlong, jstring},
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
    segments: Vec<(PathBuf, u64)>,
    root: Option<PathBuf>,
    audio_only: bool,
    live: bool,
    agent: String,
    referer: String,
    ca: Option<String>,
    position: u64,
    paused: bool,
    rate: u16,
    volume: u16,
}

impl Request {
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
        if self.0.get_property::<String>("current-vo").as_deref() != Ok("mediacodec_embed")
            || self.0.get_property::<String>("hwdec-current").as_deref() != Ok("mediacodec")
        {
            return Err("native decoder unavailable".into());
        }
        Ok(Some(()))
    }
}

fn play(
    vm: JavaVM,
    surface: Option<GlobalRef>,
    request: Request,
    commands: mpsc::Receiver<Command>,
    reporter: Arc<media_core::playback::session::Reporter<()>>,
) -> Result<(), String> {
    let _attached = vm.attach_current_thread().map_err(|e| e.to_string())?;
    unsafe {
        libmpv2_sys::load_checked(Path::new("libmpv.so"), |lib| {
            let set_vm = lib
                .get::<unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32>(
                    c"av_jni_set_java_vm".to_bytes_with_nul(),
                )
                .map_err(std::io::Error::other)?;
            if set_vm(vm.get_java_vm_pointer().cast(), std::ptr::null_mut()) < 0 {
                return Err(std::io::Error::other("JNI initialization"));
            }
            Ok(())
        })
    }
    .map_err(|e| e.to_string())?;
    let output = OutputOptions {
        hardware: Default::default(),
        super_resolution: Default::default(),
        hdr: Default::default(),
        interpolation: Default::default(),
        buffer: if request.live {
            Buffer::LIVE
        } else {
            Buffer::VOD
        },
        volume: Volume {
            level: request.volume,
            ..Volume::default()
        },
    };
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
            media_mpv::configure(&init, &output, &request.agent, online, request.live, 0.)?;
            init.set_option("ao", "audiotrack")?;
            if let Some(ca) = &request.ca {
                init.set_option("tls-ca-file", ca.as_str())?;
            }
            if let Some(surface) = &surface {
                init.set_option("wid", surface.as_obj().as_raw() as i64)?;
                init.set_option("vo", "mediacodec_embed")?;
                init.set_option("hwdec", "mediacodec")?;
                init.set_option("hwdec-codecs", "all")?;
            } else {
                init.set_option("vid", "no")?;
            }
            Ok::<_, libmpv2::Error>(())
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
        Session::new(&mpv, 0.).and_then(|mut session| session.play(job, |_, _| Ok(Direct(&mpv))));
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

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_giligili_lab_MpvPlayer_open(
    mut env: JNIEnv,
    _: JClass,
    surface: JObject,
    data: JString,
) -> jlong {
    let Ok(vm) = env.get_java_vm() else { return 0 };
    let Ok(data) = env.get_string(&data) else {
        return 0;
    };
    let Ok(request) = serde_json::from_str::<Request>(&String::from(data)) else {
        return 0;
    };
    let surface = if surface.is_null() {
        None
    } else {
        env.new_global_ref(surface).ok()
    };
    if request.audio_only != surface.is_none() {
        return 0;
    }
    let (commands, receiver) = mpsc::channel();
    let (mut updates, reporter) = Updates::channel();
    let reporter = Arc::new(reporter);
    reporter.begin_attempt();
    let Ok(handle) = thread::Builder::new()
        .name("gili-mpv".into())
        .spawn(move || {
            if let Err(reason) = play(vm, surface, request, receiver, reporter.clone()) {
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

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_giligili_lab_MpvPlayer_control(
    _: JNIEnv,
    _: JClass,
    id: jlong,
    op: i32,
    value: jlong,
) {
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

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_giligili_lab_MpvPlayer_poll(
    env: JNIEnv,
    _: JClass,
    id: jlong,
) -> jstring {
    let update = {
        let mut players = PLAYERS.lock().unwrap_or_else(|e| e.into_inner());
        let Some(player) = players.get_mut(&id) else {
            return std::ptr::null_mut();
        };
        let mut cx = Context::from_waker(Waker::noop());
        let mut next = pin!(player.updates.next());
        match next.as_mut().poll(&mut cx) {
            Poll::Ready(Some(update)) => update,
            _ => return std::ptr::null_mut(),
        }
    };
    let Some(status) = update.status else {
        return std::ptr::null_mut();
    };
    env.new_string(snapshot(status, update.frame.is_some()))
        .map(JString::into_raw)
        .unwrap_or(std::ptr::null_mut())
}
