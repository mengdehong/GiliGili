use super::*;

#[test]
fn observed_properties_merge_without_invalidating_unrelated_groups() {
    let mut changes = PropertyChanges::default();
    assert!(!changes.changed());
    changes.observe("volume", PropertyData::Double(13.2));
    changes.observe("volume", PropertyData::Double(23.7));
    changes.observe("speed", PropertyData::Double(1.5));
    changes.observe("seekable", PropertyData::Flag(true));
    assert!(changes.changed());
    assert!(!changes.geometry && !changes.subtitle && !changes.transport);
    let mut status = Status::default();
    changes.apply(&mut status);
    assert_eq!(status.volume, Some(24));
    assert_eq!(status.speed, 1.5);
    assert!(status.seekable);
    changes.observe("sub-text", PropertyData::None);
    assert!(changes.subtitle && !changes.geometry && !changes.transport);
    let mut secondary = PropertyChanges::default();
    secondary.observe("secondary-sub-text", PropertyData::None);
    assert!(secondary.subtitle && !secondary.geometry && !secondary.transport);
    changes.observe("video-out-params/rotate", PropertyData::Int64(90));
    assert!(changes.geometry && changes.subtitle && !changes.transport);
}

#[test]
fn transport_and_unavailable_values_require_a_synchronous_snapshot() {
    for name in [
        "pause",
        "seeking",
        "paused-for-cache",
        "eof-reached",
        "duration",
        "volume",
        "speed",
    ] {
        let mut changes = PropertyChanges::default();
        changes.observe(name, PropertyData::None);
        changes.observe("volume", PropertyData::Double(45.0));
        assert!(changes.transport);
    }
}

#[test]
fn rapid_online_seeks_only_dispatch_the_latest_target_without_blocking_controls() {
    for interval in [16, 50] {
        let mut queue = SeekQueue::<()>::default();
        let start = Instant::now();
        for revision in 1..=20 {
            let now = start + Duration::from_millis(revision * interval);
            assert!(queue.update(None, now).is_none());
            let command = Command::SeekTo { position: revision as f64 * 5., revision };
            assert!(queue.update(Some(command), now).is_none());
        }
        let deadline = queue.deadline().unwrap();
        assert!(matches!(
            queue.update(Some(Command::SetPaused(true)), deadline),
            Some(Command::SetPaused(true))
        ));
        assert!(matches!(
            queue.update(None, deadline),
            Some(Command::SeekTo { position: 100., revision: 20 })
        ));
        assert!(queue.update(None, deadline).is_none());
    }
}

#[test]
fn slower_seek_repeats_extend_the_window_and_replay_cancels_the_target() {
    let mut queue = SeekQueue::<()>::default();
    let start = Instant::now();
    let seek = |revision| Some(Command::SeekTo { position: 5., revision });
    queue.update(seek(1), start);
    assert!(matches!(
        queue.update(None, start + SEEK_COALESCE),
        Some(Command::SeekTo { revision: 1, .. })
    ));
    for revision in 2..=5 {
        let now = start + Duration::from_millis((revision - 1) * 125);
        assert!(queue.update(None, now).is_none());
        queue.update(seek(revision), now);
    }
    assert!(matches!(
        queue.update(Some(Command::Replay { revision: 6 }), start + Duration::from_millis(520)),
        Some(Command::Replay { revision: 6 })
    ));
    assert!(queue.deadline().is_none());
}

#[test]
fn output_mode_and_open_phase_enforce_valid_transitions() {
    let now = Instant::now();
    let deadline = now + VIDEO_RESTORE_TIMEOUT;
    let mut mode = OutputMode::Video(VideoVisibility::Visible { restoring_until: Some(deadline) });
    assert!(mode.is_video());
    assert!(!mode.is_audio_only());
    assert!(mode.video_visible());
    assert!(!mode.video_decoding_disabled());
    assert_eq!(mode.restoring_until(), Some(deadline));
    assert_eq!(mode.hide_disable_at(), None);

    mode.clear_restore();
    assert_eq!(mode.restoring_until(), None);
    assert!(mode.video_visible());

    let disable_at = now + HIDDEN_VIDEO_DISABLE_DELAY;
    mode = OutputMode::Video(VideoVisibility::HiddenPending { disable_at });
    assert!(mode.is_video());
    assert!(!mode.is_audio_only());
    assert!(!mode.video_visible());
    assert!(!mode.video_decoding_disabled());
    assert_eq!(mode.hide_disable_at(), Some(disable_at));
    assert!(!mode.reset_for_stream());
    assert!(mode.video_visible());

    mode = OutputMode::Video(VideoVisibility::HiddenSkipped);
    assert!(!mode.video_visible());
    assert!(!mode.video_decoding_disabled());
    assert_eq!(mode.hide_disable_at(), None);
    assert!(!mode.reset_for_stream());

    mode = OutputMode::Video(VideoVisibility::HiddenDisabled);
    assert!(mode.is_video());
    assert!(!mode.is_audio_only());
    assert!(!mode.video_visible());
    assert!(mode.video_decoding_disabled());
    assert_eq!(mode.hide_disable_at(), None);
    assert!(mode.reset_for_stream());
    assert!(mode.video_visible());
    assert!(!mode.video_decoding_disabled());

    let mut audio = OutputMode::AudioOnly(AudioMeter::default());
    assert!(!audio.is_video());
    assert!(audio.is_audio_only());
    assert!(audio.video_visible());
    assert!(!audio.video_decoding_disabled());
    assert_eq!(audio.restoring_until(), None);
    assert_eq!(audio.hide_disable_at(), None);
    audio.clear_restore();
    assert!(!audio.reset_for_stream());
    assert!(audio.is_audio_only());

    let mut open: OpenPhase<'_, u32> = OpenPhase::new(true);
    assert!(open.is_awaiting_start_file());
    assert!(!open.has_pending_frame());
    assert!(!open.store_pending_frame(1));
    open.defer_seek(12.5);
    open.defer_seek(25.0);

    open.on_start_file();
    assert!(!open.is_awaiting_start_file());
    assert_eq!(open.take_pending_seek(), Some(25.0));
    assert_eq!(open.take_pending_seek(), None);
    open.defer_seek(40.0);
    assert_eq!(open.take_pending_seek(), Some(40.0));
    assert!(open.store_pending_frame(42));
    assert!(!open.store_pending_frame(43));
    assert!(open.has_pending_frame());

    open.discard_pending_frame();
    assert!(!open.has_pending_frame());
    assert!(open.store_pending_frame(99));
    assert_eq!(open.mark_running(), Some(99));
    assert!(!open.has_pending_frame());
    assert!(!open.store_pending_frame(100));
    assert_eq!(open.mark_running(), None);
}

fn load_test_libmpv() {
    if libmpv2_sys::library().is_some() {
        return;
    }
    let mut candidates = Vec::new();
    if let Some(configured) = std::env::var_os("GILIGILI_PATCHED_LIBMPV").filter(|path| !path.is_empty())
    {
        candidates.push(std::path::PathBuf::from(configured));
    }
    if cfg!(target_os = "macos") {
        candidates.extend(
            [
                "/opt/homebrew/opt/mpv/lib/libmpv.2.dylib",
                "/opt/homebrew/lib/libmpv.2.dylib",
                "/usr/local/opt/mpv/lib/libmpv.2.dylib",
                "libmpv.2.dylib",
            ]
            .into_iter()
            .map(std::path::PathBuf::from),
        );
    } else if cfg!(windows) {
        candidates.push(std::path::PathBuf::from("libmpv-2.dll"));
    } else {
        candidates.push(std::path::PathBuf::from("libmpv.so.2"));
    }
    let mut last_error = None;
    for path in candidates {
        match unsafe { libmpv2_sys::load(&path) } {
            Ok(()) => return,
            Err(error) => last_error = Some((path, error)),
        }
    }
    let (path, error) = last_error.unwrap();
    panic!("failed to load libmpv (last tried {}): {error}", path.display());
}

struct NullOutput;

impl VideoOutput for NullOutput {
    type Frame = ();
    type Capture = std::convert::Infallible;
    fn command(
        &mut self,
        _: media_core::playback::VideoCommand,
        _: &Phase,
        _: &mut Measurements,
    ) -> Changes {
        Changes::default()
    }
    fn capture(&self, request: std::convert::Infallible) {
        match request {}
    }
    fn can_fallback(&self) -> bool {
        false
    }
    fn fallback(&mut self) -> Result<(), String> {
        Err("null".into())
    }
    fn render(&mut self, _: &mut Render<()>) -> Result<Option<()>, String> {
        Ok(None)
    }
}

#[test]
fn seek_during_opening_defers_until_file_loaded_without_failing() {
    use std::{
        future::Future,
        pin::pin,
        task::{Context, Poll, Waker},
    };
    use media_core::{
        playback::{Buffer, OutputOptions, Start, VideoOptions, Volume, session::Updates},
        source::LocalMedia,
    };

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("opening-seek.wav");
    write_test_wav(&path, 6);

    load_test_libmpv();

    let mpv = Mpv::with_initializer(|init| {
        init.set_option("vo", "null")?;
        init.set_option("ao", "null")?;
        init.set_option("vid", "no")?;
        init.set_option("config", "no")?;
        init.set_option("terminal", "no")?;
        Ok(())
    })
    .unwrap();
    let (mut updates, reporter) = Updates::channel();
    let reporter = Arc::new(reporter);
    let (tx, rx) = mpsc::channel();
    tx.send(Command::SeekTo { position: 2.0, revision: 1 }).unwrap();
    tx.send(Command::SeekTo { position: 3.5, revision: 2 }).unwrap();

    let job = Job {
        relay: None,
        media: Source::Local(LocalMedia {
            tracks: LocalTracks::Audio(path.clone()),
            volume: None,
        }),
        options: Options {
            window_id: 0,
            target: None::<()>,
            mode: Mode::vod(true),
            output: OutputOptions {
                hardware: Default::default(),
                hardware_frames: Default::default(),
                render_precision: Default::default(),
                super_resolution: Default::default(),
                hdr: Default::default(),
                interpolation: Default::default(),
                buffer: Buffer::VOD,
                volume: Volume::default(),
                audio_delay_ms: 0,
            },
            mode_switch: false,
            startup_trace: None,
            start: Start { position: None, paused: true },
            video: VideoOptions::default(),
        },
        initial_read_ahead: None,
        title: "test".into(),
        reporter: reporter.clone(),
        commands: rx,
        gate: OutputGate::default(),
    };

    let worker = std::thread::spawn(move || {
        let mut session = Session::new(&mpv, 0.0)?;
        session.play(job, |_, _| Ok(NullOutput))
    });
    updates.wake_worker_on_close(worker.thread().clone());

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut confirmed = None;
    let mut failed = None;
    while Instant::now() < deadline {
        let mut next = pin!(updates.next());
        let mut cx = Context::from_waker(Waker::noop());
        if let Poll::Ready(Some(update)) = next.as_mut().poll(&mut cx)
            && let Some(status) = update.status
        {
            if let Phase::Failed(message) = status.phase {
                failed = Some(message);
                break;
            }
            if status.seek_revision == 2 && status.position >= 3.0 {
                confirmed = Some(status);
                break;
            }
        }
        if worker.is_finished() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(updates);
    drop(tx);
    let outcome = worker.join().unwrap();
    assert!(failed.is_none(), "pre-load seek failed playback: {failed:?}");
    assert!(outcome.is_ok(), "unexpected playback error: {outcome:?}");
    let status = confirmed.expect("pre-load seek revision 2 should confirm at >= 3.0s");
    assert!(status.phase == Phase::Paused);
    assert!(status.position >= 3.0 && status.position <= 4.5);
}

fn write_test_wav(path: &Path, seconds: u32) {
    let sample_rate: u32 = 8000;
    let data_len = sample_rate * seconds * 2;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.resize(44 + data_len as usize, 0);
    std::fs::write(path, &wav).unwrap();
}

fn write_test_y4m(path: &Path, frames: usize) {
    let mut data = Vec::from(b"YUV4MPEG2 W16 H16 F10:1 Ip A1:1 C420jpeg\n".as_slice());
    for _ in 0..frames {
        data.extend_from_slice(b"FRAME\n");
        data.extend_from_slice(&[128u8; 256]);
        data.extend_from_slice(&[128u8; 128]);
    }
    std::fs::write(path, &data).unwrap();
}

#[test]
fn session_reuses_mpv_across_jobs_with_different_gains_and_supports_labeled_af() {
    use std::{
        future::Future,
        pin::pin,
        task::{Context, Poll, Waker},
    };
    use media_core::{
        playback::{Buffer, OutputOptions, Start, VideoOptions, Volume, session::Updates},
        source::LocalMedia,
    };

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session-gain.wav");
    write_test_wav(&path, 6);
    load_test_libmpv();

    let mpv = Mpv::with_initializer(|init| {
        init.set_option("vo", "null")?;
        init.set_option("ao", "null")?;
        init.set_option("vid", "no")?;
        init.set_option("config", "no")?;
        init.set_option("terminal", "no")?;
        Ok(())
    })
    .unwrap();

    mpv.command("af", &["add", &format!("{}:volume=-4dB", options::GAIN_FILTER_LABEL)])
        .unwrap();
    assert!(mpv.get_property::<String>("af").unwrap().contains("gili-gain"));
    mpv.command("af", &["remove", options::GAIN_FILTER_LABEL]).unwrap();
    assert!(!mpv.get_property::<String>("af").unwrap().contains("gili-gain"));

    let mut session = Session::new(&mpv, 0.0).unwrap();
    for expected_gain in [-4.5, 1.5, 0.0] {
        let (mut updates, reporter) = Updates::channel();
        let reporter = Arc::new(reporter);
        let (tx, rx) = mpsc::channel();
        let job = Job {
            relay: None,
            media: Source::Local(LocalMedia {
                tracks: LocalTracks::Audio(path.clone()),
                volume: None,
            }),
            options: Options {
                window_id: 0,
                target: None::<()>,
                mode: Mode::vod(true),
                output: OutputOptions {
                    hardware: Default::default(),
                    hardware_frames: Default::default(),
                    render_precision: Default::default(),
                    super_resolution: Default::default(),
                    hdr: Default::default(),
                    interpolation: Default::default(),
                    buffer: Buffer::VOD,
                    volume: Volume::default(),
                    audio_delay_ms: 0,
                },
                mode_switch: false,
                startup_trace: None,
                start: Start { position: None, paused: false },
                video: VideoOptions::default(),
            },
            initial_read_ahead: None,
            title: "gain".into(),
            reporter: reporter.clone(),
            commands: rx,
            gate: OutputGate::default(),
        };
        let worker_thread = std::thread::current();
        updates.wake_worker_on_close(worker_thread.clone());
        let observer = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut playing_since = None;
            while Instant::now() < deadline {
                let mut next = pin!(updates.next());
                let mut cx = Context::from_waker(Waker::noop());
                if let Poll::Ready(Some(update)) = next.as_mut().poll(&mut cx)
                    && let Some(status) = update.status
                    && status.phase == Phase::Playing
                {
                    let since = *playing_since.get_or_insert_with(Instant::now);
                    if since.elapsed() >= Duration::from_millis(250) {
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(playing_since.is_some(), "expected playing phase for gain {expected_gain}");
            drop(updates);
            drop(tx);
        });
        session.set_gain(expected_gain);
        session.play(job, |_, _| Ok(NullOutput)).unwrap();
        observer.join().unwrap();
        match mpv.get_property::<f64>("volume-gain") {
            Ok(actual) => assert_eq!(actual, expected_gain),
            Err(MpvError::Raw(mpv_error::PropertyNotFound)) => {
                let af = mpv.get_property::<String>("af").unwrap();
                if expected_gain == 0.0 {
                    assert!(!af.contains("gili-gain"), "expected gain filter removed, got {af:?}");
                } else {
                    assert!(
                        af.contains("gili-gain") && af.contains(&format!("{expected_gain}dB")),
                        "expected gain filter for {expected_gain}, got {af:?}"
                    );
                }
            }
            Err(error) => panic!("unexpected volume-gain error: {error:?}"),
        }
        mpv.command("stop", &[]).unwrap();
        while mpv.wait_event(0.).is_some() {}
    }
}

#[test]
fn hidden_video_transitions_cover_grace_pause_seek_audio_only_and_suspend() {
    use std::{
        convert::Infallible,
        future::Future,
        pin::pin,
        sync::{
            Mutex,
            atomic::{AtomicBool, Ordering},
        },
        task::{Context, Poll, Waker},
    };
    use media_core::{
        playback::{Buffer, OutputOptions, Start, VideoCommand, VideoOptions, Volume, session::Updates},
        source::LocalMedia,
    };

    #[derive(Default)]
    struct Trace {
        events: Mutex<Vec<&'static str>>,
        vid_disabled: AtomicBool,
    }

    struct RecordingOutput<'a> {
        mpv: &'a Mpv,
        trace: Arc<Trace>,
        emitted: bool,
    }

    impl VideoOutput for RecordingOutput<'_> {
        type Frame = ();
        type Capture = Infallible;
        fn command(&mut self, _: VideoCommand, _: &Phase, _: &mut Measurements) -> Changes {
            Changes::default()
        }
        fn capture(&self, request: Infallible) {
            match request {}
        }
        fn visible(&mut self, visible: bool) {
            self.trace
                .events
                .lock()
                .unwrap()
                .push(if visible { "visible" } else { "hidden" });
            if visible {
                self.emitted = false;
            }
        }
        fn set_video_decoded(&mut self, decoded: bool, _: &Status) {
            let disabled = self.mpv.get_property::<i64>("vid").is_err();
            self.trace.vid_disabled.store(disabled, Ordering::Release);
            self.trace
                .events
                .lock()
                .unwrap()
                .push(if decoded { "decode_on" } else { "decode_off" });
            if decoded {
                self.emitted = false;
            }
        }
        fn set_audio_only(&mut self, audio: bool, _: &Status) {
            self.trace.events.lock().unwrap().push(if audio {
                "audio_only_on"
            } else {
                "audio_only_off"
            });
            if !audio {
                self.emitted = false;
            }
        }
        fn redraw(&mut self) {
            self.emitted = false;
        }
        fn can_fallback(&self) -> bool {
            false
        }
        fn fallback(&mut self) -> Result<(), String> {
            Err("recording".into())
        }
        fn render(&mut self, pass: &mut Render<()>) -> Result<Option<()>, String> {
            if !pass.visible || !pass.can_render {
                return Ok(None);
            }
            if !self.emitted || pass.redraw {
                self.emitted = true;
                return Ok(Some(()));
            }
            Ok(None)
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let y4m = dir.path().join("hidden.y4m");
    let wav = dir.path().join("hidden.wav");
    write_test_y4m(&y4m, 80);
    write_test_wav(&wav, 8);
    load_test_libmpv();

    let mpv = Mpv::with_initializer(|init| {
        init.set_option("vo", "null")?;
        init.set_option("ao", "null")?;
        init.set_option("config", "no")?;
        init.set_option("terminal", "no")?;
        Ok(())
    })
    .unwrap();
    let make_job =
        |reporter: Arc<media_core::playback::session::Reporter<()>>, commands, gate: OutputGate| Job {
            relay: None,
            media: Source::Local(LocalMedia {
                tracks: LocalTracks::Video {
                    parts: vec![(y4m.clone(), 0)],
                    audio: Some(wav.clone()),
                },
                volume: None,
            }),
            options: Options {
                window_id: 0,
                target: None::<()>,
                mode: Mode::Video,
                output: OutputOptions {
                    hardware: Default::default(),
                    hardware_frames: Default::default(),
                    render_precision: Default::default(),
                    super_resolution: Default::default(),
                    hdr: Default::default(),
                    interpolation: Default::default(),
                    buffer: Buffer::VOD,
                    volume: Volume::default(),
                    audio_delay_ms: 0,
                },
                mode_switch: false,
                startup_trace: None,
                start: Start { position: None, paused: false },
                video: VideoOptions::default(),
            },
            initial_read_ahead: None,
            title: "hidden".into(),
            reporter,
            commands,
            gate,
        };

    let (mut grace_updates, grace_reporter) = Updates::channel();
    let (grace_tx, grace_rx) = mpsc::channel();
    let grace_gate = OutputGate::default();
    let grace_job = make_job(Arc::new(grace_reporter), grace_rx, grace_gate.clone());

    let (mut updates, reporter) = Updates::channel();
    let (tx, rx) = mpsc::channel();
    let gate = OutputGate::default();
    let job = make_job(Arc::new(reporter), rx, gate.clone());
    let trace = Arc::new(Trace::default());

    let worker_trace = trace.clone();
    let worker = std::thread::spawn(move || {
        let mut session = Session::new(&mpv, 0.0)?;
        session.set_hidden_disable_delay(Duration::from_secs(5));
        session.play(grace_job, |_, _| {
            Ok(RecordingOutput {
                mpv: &mpv,
                trace: worker_trace.clone(),
                emitted: false,
            })
        })?;
        let _ = mpv.command("stop", &[]);
        while mpv.wait_event(0.).is_some() {}
        session.set_hidden_disable_delay(Duration::from_millis(120));
        session.play(job, |_, _| {
            Ok(RecordingOutput { mpv: &mpv, trace: worker_trace, emitted: false })
        })
    });
    grace_updates.wake_worker_on_close(worker.thread().clone());
    grace_gate.wake_worker_on_change(worker.thread().clone());
    updates.wake_worker_on_close(worker.thread().clone());
    gate.wake_worker_on_change(worker.thread().clone());

    let send = |cmd: Command<Infallible>| {
        tx.send(cmd).unwrap();
        worker.thread().unpark();
    };
    fn next_matching(
        updates: &mut Updates<()>,
        mut pred: impl FnMut(&media_core::playback::session::Update<()>) -> bool,
    ) -> media_core::playback::session::Update<()> {
        let deadline = Instant::now() + Duration::from_secs(6);
        while Instant::now() < deadline {
            let mut next = pin!(updates.next());
            let mut cx = Context::from_waker(Waker::noop());
            if let Poll::Ready(Some(update)) = next.as_mut().poll(&mut cx) {
                if let Some(Phase::Failed(err)) = update.status.as_ref().map(|s| &s.phase) {
                    panic!("playback failed: {err}");
                }
                if pred(&update) {
                    return update;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("timed out waiting for update");
    }
    let wait_for_event = |target: &str| {
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            if trace.events.lock().unwrap().contains(&target) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out waiting for event {target}; got {:?}", trace.events.lock().unwrap());
    };

    next_matching(&mut grace_updates, |u| u.frame.is_some());
    grace_gate.set_video_visible(false);
    wait_for_event("hidden");
    grace_gate.set_video_visible(true);
    wait_for_event("visible");
    next_matching(&mut grace_updates, |u| u.frame.is_some());
    assert!(!trace.events.lock().unwrap().contains(&"decode_off"));
    drop(grace_updates);
    drop(grace_tx);

    next_matching(&mut updates, |u| u.frame.is_some());

    trace.events.lock().unwrap().clear();
    gate.set_video_visible(false);
    wait_for_event("decode_off");
    assert!(trace.vid_disabled.load(Ordering::Acquire));

    send(Command::SetPaused(true));
    send(Command::SeekTo { position: 3.0, revision: 1 });
    let seeked = next_matching(&mut updates, |u| {
        assert!(u.frame.is_none());
        u.status
            .as_ref()
            .is_some_and(|s| s.phase == Phase::Paused && s.seek_revision == 1)
    });
    let seeked_status = seeked.status.unwrap();
    assert!(seeked_status.info.as_ref().is_some_and(|i| i.video.is_some()));
    assert!(seeked_status.position >= 2.5 && seeked_status.position <= 3.5);

    gate.set_video_visible(true);
    wait_for_event("decode_on");
    next_matching(&mut updates, |u| u.frame.is_some());

    trace.events.lock().unwrap().clear();
    gate.set_video_visible(false);
    wait_for_event("decode_off");
    send(Command::SetAudioOnly(true));
    next_matching(&mut updates, |u| {
        u.status
            .as_ref()
            .is_some_and(|s| s.info.as_ref().is_some_and(|i| i.video.is_none()))
    });
    trace.events.lock().unwrap().clear();
    send(Command::SetAudioOnly(false));
    wait_for_event("decode_off");
    assert!(trace.vid_disabled.load(Ordering::Acquire));
    gate.set_video_visible(true);
    wait_for_event("decode_on");
    next_matching(&mut updates, |u| u.frame.is_some());

    trace.events.lock().unwrap().clear();
    gate.set_video_visible(false);
    wait_for_event("decode_off");
    send(Command::Suspend);
    send(Command::SetVolume(55));
    next_matching(&mut updates, |u| u.status.as_ref().is_some_and(|s| s.volume == Some(55)));
    gate.set_video_visible(true);
    send(Command::SetVolume(54));
    next_matching(&mut updates, |u| u.status.as_ref().is_some_and(|s| s.volume == Some(54)));
    assert!(!trace.events.lock().unwrap().contains(&"decode_on"));
    send(Command::Resume { paused: true });
    wait_for_event("decode_on");
    next_matching(&mut updates, |u| u.frame.is_some());

    trace.events.lock().unwrap().clear();
    gate.set_video_visible(false);
    send(Command::Suspend);
    send(Command::SetVolume(56));
    next_matching(&mut updates, |u| u.status.as_ref().is_some_and(|s| s.volume == Some(56)));
    std::thread::sleep(Duration::from_millis(200));
    assert!(!trace.events.lock().unwrap().contains(&"decode_off"));
    send(Command::Resume { paused: false });
    wait_for_event("decode_off");

    drop(updates);
    drop(tx);
    let outcome = worker.join().unwrap();
    assert!(outcome.is_ok(), "unexpected playback error: {outcome:?}");
}

#[test]
fn audio_delay_applies_at_start_and_updates_in_real_time() {
    use std::{
        future::Future,
        pin::pin,
        task::{Context, Poll, Waker},
    };
    use media_core::{
        playback::{
            AUDIO_DELAY_MIN_MS, Buffer, OutputOptions, Start, VideoOptions, Volume, session::Updates,
        },
        source::LocalMedia,
    };

    struct DelayProbeOutput<'a>(&'a Mpv);

    impl VideoOutput for DelayProbeOutput<'_> {
        type Frame = ();
        type Capture = mpsc::Sender<f64>;
        fn command(
            &mut self,
            _: media_core::playback::VideoCommand,
            _: &Phase,
            _: &mut Measurements,
        ) -> Changes {
            Changes::default()
        }
        fn capture(&self, reply: mpsc::Sender<f64>) {
            let _ = reply.send(self.0.get_property::<f64>("audio-delay").unwrap());
        }
        fn can_fallback(&self) -> bool {
            false
        }
        fn fallback(&mut self) -> Result<(), String> {
            Err("probe".into())
        }
        fn render(&mut self, _: &mut Render<()>) -> Result<Option<()>, String> {
            Ok(None)
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("delay.wav");
    write_test_wav(&path, 8);
    load_test_libmpv();

    let mpv = Mpv::with_initializer(|init| {
        init.set_option("vo", "null")?;
        init.set_option("ao", "null")?;
        init.set_option("config", "no")?;
        init.set_option("terminal", "no")?;
        Ok(())
    })
    .unwrap();
    let (mut updates, reporter) = Updates::channel();
    let reporter = Arc::new(reporter);
    let (tx, rx) = mpsc::channel();

    let job = Job {
        relay: None,
        media: Source::Local(LocalMedia {
            tracks: LocalTracks::Audio(path.clone()),
            volume: None,
        }),
        options: Options {
            window_id: 0,
            target: None::<()>,
            mode: Mode::vod(true),
            output: OutputOptions {
                hardware: Default::default(),
                hardware_frames: Default::default(),
                render_precision: Default::default(),
                super_resolution: Default::default(),
                hdr: Default::default(),
                interpolation: Default::default(),
                buffer: Buffer::VOD,
                volume: Volume::default(),
                audio_delay_ms: -175,
            },
            mode_switch: false,
            startup_trace: None,
            start: Start { position: None, paused: true },
            video: VideoOptions::default(),
        },
        initial_read_ahead: None,
        title: "audio-delay".into(),
        reporter: reporter.clone(),
        commands: rx,
        gate: OutputGate::default(),
    };

    let worker_thread = std::thread::current();
    updates.wake_worker_on_close(worker_thread.clone());

    let driver = std::thread::spawn(move || {
        let wait_ready = |updates: &mut Updates<()>| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                let mut next = pin!(updates.next());
                let mut cx = Context::from_waker(Waker::noop());
                if let Poll::Ready(Some(update)) = next.as_mut().poll(&mut cx)
                    && let Some(status) = update.status
                    && matches!(status.phase, Phase::Paused | Phase::Playing)
                {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("timed out waiting for paused/playing status");
        };
        let read_delay = |tx: &mpsc::Sender<Command<mpsc::Sender<f64>>>| {
            let (reply_tx, reply_rx) = mpsc::channel();
            tx.send(Command::CaptureFrame(reply_tx)).unwrap();
            worker_thread.unpark();
            reply_rx.recv_timeout(Duration::from_secs(5)).unwrap()
        };
        wait_ready(&mut updates);
        assert!((read_delay(&tx) - (-0.175)).abs() < 1e-6);

        tx.send(Command::SetAudioDelay(250)).unwrap();
        assert!((read_delay(&tx) - 0.25).abs() < 1e-6);

        tx.send(Command::SetAudioDelay(-9999)).unwrap();
        let expected_min = f64::from(AUDIO_DELAY_MIN_MS) / 1000.;
        assert!((read_delay(&tx) - expected_min).abs() < 1e-6);

        tx.send(Command::SetAudioDelay(0)).unwrap();
        assert!(read_delay(&tx).abs() < 1e-6);

        drop(updates);
        drop(tx);
        worker_thread.unpark();
    });

    let mut session = Session::new(&mpv, 0.0).unwrap();
    let result = session.play(job, |_, _| Ok(DelayProbeOutput(&mpv)));
    driver.join().unwrap();
    assert!(result.is_ok(), "unexpected error: {result:?}");
}

#[test]
fn non_error_and_early_play_exits_restore_capped_cache_limits() {
    use std::{
        future::Future,
        pin::pin,
        task::{Context, Poll, Waker},
    };
    use media_core::{
        playback::{Buffer, OutputOptions, Start, VideoOptions, Volume, session::Updates},
        source::{LocalMedia, Media},
    };

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cache-restore.wav");
    write_test_wav(&path, 6);
    load_test_libmpv();

    let mpv = Mpv::with_initializer(|init| {
        init.set_option("vo", "null")?;
        init.set_option("ao", "null")?;
        init.set_option("vid", "no")?;
        init.set_option("config", "no")?;
        init.set_option("terminal", "no")?;
        init.set_option("cache-secs", 37.0)?;
        init.set_option("demuxer-readahead-secs", 15.0)?;
        Ok(())
    })
    .unwrap();
    let mut session = Session::new(&mpv, 0.0).unwrap();

    let make_options = |paused| Options {
        window_id: 0,
        target: None::<()>,
        mode: Mode::vod(true),
        output: OutputOptions {
            hardware: Default::default(),
            hardware_frames: Default::default(),
            render_precision: Default::default(),
            super_resolution: Default::default(),
            hdr: Default::default(),
            interpolation: Default::default(),
            buffer: Buffer::VOD,
            volume: Volume::default(),
            audio_delay_ms: 0,
        },
        mode_switch: false,
        startup_trace: None,
        start: Start { position: None, paused },
        video: VideoOptions::default(),
    };
    let read_cache = || {
        (
            mpv.get_property::<f64>("options/cache-secs").unwrap(),
            mpv.get_property::<f64>("options/demuxer-readahead-secs").unwrap(),
        )
    };
    assert_eq!(read_cache(), (37.0, 15.0));

    {
        let (_updates, reporter) = Updates::channel();
        let (tx, rx) = mpsc::channel();
        drop(tx);
        let job = Job {
            relay: None,
            media: Source::Local(LocalMedia {
                tracks: LocalTracks::Audio(path.clone()),
                volume: None,
            }),
            options: make_options(true),
            initial_read_ahead: Some(Duration::from_secs(3)),
            title: "preload-recv-close".into(),
            reporter: Arc::new(reporter),
            commands: rx,
            gate: OutputGate::default(),
        };
        session.play(job, |_, _| Ok(NullOutput)).unwrap();
        assert_eq!(read_cache(), (37.0, 15.0));
        while mpv.wait_event(0.).is_some() {}
    }

    {
        let (mut updates, reporter) = Updates::channel();
        let (tx, rx) = mpsc::channel();
        let job = Job {
            relay: None,
            media: Source::Local(LocalMedia {
                tracks: LocalTracks::Audio(path.clone()),
                volume: None,
            }),
            options: make_options(false),
            initial_read_ahead: None,
            title: "suspend-recv-close".into(),
            reporter: Arc::new(reporter),
            commands: rx,
            gate: OutputGate::default(),
        };
        let worker_thread = std::thread::current();
        let observer = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut suspended = false;
            while Instant::now() < deadline {
                let mut next = pin!(updates.next());
                let mut cx = Context::from_waker(Waker::noop());
                if let Poll::Ready(Some(update)) = next.as_mut().poll(&mut cx)
                    && let Some(status) = update.status
                    && status.phase == Phase::Playing
                {
                    tx.send(Command::Suspend).unwrap();
                    worker_thread.unpark();
                    std::thread::sleep(Duration::from_millis(50));
                    drop(tx);
                    worker_thread.unpark();
                    suspended = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(suspended, "timed out waiting for playing phase");
            updates
        });
        session.play(job, |_, _| Ok(NullOutput)).unwrap();
        let _keep_updates_alive = observer.join().unwrap();
        assert_eq!(read_cache(), (37.0, 15.0));
        while mpv.wait_event(0.).is_some() {}
    }

    {
        let (_updates, reporter) = Updates::channel();
        let (_tx, rx) = mpsc::channel();
        let job = Job {
            relay: None,
            media: Source::Online(Media {
                audio_key: None,
                volume: None,
                candidates: Vec::new(),
                referer: "https://www.bilibili.com/".into(),
            }),
            options: make_options(true),
            initial_read_ahead: Some(Duration::from_secs(3)),
            title: "empty-candidates".into(),
            reporter: Arc::new(reporter),
            commands: rx,
            gate: OutputGate::default(),
        };
        session.play(job, |_, _| Ok(NullOutput)).unwrap();
        assert_eq!(read_cache(), (37.0, 15.0));
    }
}

#[test]
fn rapid_local_seeks_coalesce_without_relay_and_land_on_final_target() {
    use std::{
        convert::Infallible,
        future::Future,
        pin::pin,
        sync::atomic::{AtomicUsize, Ordering},
        task::{Context, Poll, Waker},
    };
    use media_core::{
        playback::{Buffer, OutputOptions, Start, VideoCommand, VideoOptions, Volume, session::Updates},
        source::LocalMedia,
    };

    struct CountingSeekOutput(Arc<AtomicUsize>);

    impl VideoOutput for CountingSeekOutput {
        type Frame = ();
        type Capture = Infallible;
        fn command(&mut self, _: VideoCommand, _: &Phase, _: &mut Measurements) -> Changes {
            Changes::default()
        }
        fn capture(&self, request: Infallible) {
            match request {}
        }
        fn seek(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
        fn can_fallback(&self) -> bool {
            false
        }
        fn fallback(&mut self) -> Result<(), String> {
            Err("counting".into())
        }
        fn render(&mut self, _: &mut Render<()>) -> Result<Option<()>, String> {
            Ok(None)
        }
    }

    let path = std::env::temp_dir()
        .join(format!("giligili-mpv-local-seek-coalesce-{}.wav", std::process::id()));
    write_test_wav(&path, 8);
    load_test_libmpv();

    let mpv = Mpv::with_initializer(|init| {
        init.set_option("vo", "null")?;
        init.set_option("ao", "null")?;
        init.set_option("vid", "no")?;
        init.set_option("config", "no")?;
        init.set_option("terminal", "no")?;
        Ok(())
    })
    .unwrap();
    let (mut updates, reporter) = Updates::channel();
    let reporter = Arc::new(reporter);
    let (tx, rx) = mpsc::channel();
    let seeks = Arc::new(AtomicUsize::new(0));
    let worker_seeks = seeks.clone();

    let job = Job {
        relay: None,
        media: Source::Local(LocalMedia {
            tracks: LocalTracks::Audio(path.clone()),
            volume: None,
        }),
        options: Options {
            window_id: 0,
            target: None::<()>,
            mode: Mode::vod(true),
            output: OutputOptions {
                hardware: Default::default(),
                hardware_frames: Default::default(),
                render_precision: Default::default(),
                super_resolution: Default::default(),
                hdr: Default::default(),
                interpolation: Default::default(),
                buffer: Buffer::VOD,
                volume: Volume::default(),
                audio_delay_ms: 0,
            },
            mode_switch: false,
            startup_trace: None,
            start: Start { position: None, paused: true },
            video: VideoOptions::default(),
        },
        initial_read_ahead: None,
        title: "local-seek-coalesce".into(),
        reporter: reporter.clone(),
        commands: rx,
        gate: OutputGate::default(),
    };

    let worker = std::thread::spawn(move || {
        let mut session = Session::new(&mpv, 0.0)?;
        session.play(job, |_, _| Ok(CountingSeekOutput(worker_seeks)))
    });
    updates.wake_worker_on_close(worker.thread().clone());

    fn poll_until(updates: &mut Updates<()>, mut pred: impl FnMut(&Status) -> bool) -> Status {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let mut next = pin!(updates.next());
            let mut cx = Context::from_waker(Waker::noop());
            if let Poll::Ready(Some(update)) = next.as_mut().poll(&mut cx)
                && let Some(status) = update.status
            {
                if let Phase::Failed(err) = status.phase {
                    panic!("playback failed: {err}");
                }
                if pred(&status) {
                    return status;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("timed out waiting for status");
    }

    poll_until(&mut updates, |s| s.phase == Phase::Paused);

    for revision in 1..=12u64 {
        tx.send(Command::SeekTo { position: revision as f64 * 0.4, revision })
            .unwrap();
        worker.thread().unpark();
        if revision < 12 {
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    let landed = poll_until(&mut updates, |s| s.seek_revision == 12);
    assert!(
        (landed.position - 4.8).abs() <= 0.25,
        "expected exact final seek target ~4.8s, got {}",
        landed.position
    );
    let dispatched = seeks.load(Ordering::Relaxed);
    assert!(dispatched <= 2, "expected coalesced local seeks <= 2, got {dispatched}");

    drop(updates);
    drop(tx);
    let outcome = worker.join().unwrap();
    let _ = std::fs::remove_file(&path);
    assert!(outcome.is_ok(), "unexpected playback error: {outcome:?}");
}
