use std::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};

use media_core::playback::{Buffer, HardwareDecode, OutputOptions, Start, Update};

use super::*;

#[test]
fn suspension_restores_the_configured_read_ahead_and_pause() {
    let (mpv, configured) = initialize_mpv(|init| {
        init.set_option("cache-secs", 37.0)?;
        init.set_option("demuxer-readahead-secs", 2.0)
    })
    .unwrap();
    configured.unwrap();
    let values = || {
        (
            mpv.get_property::<f64>("options/cache-secs").unwrap(),
            mpv.get_property::<f64>("options/demuxer-readahead-secs")
                .unwrap(),
            mpv.get_property::<bool>("pause").unwrap(),
        )
    };

    let mut pause = PlaybackPause::default();
    pause.suspend(&mpv).unwrap();
    pause.suspend(&mpv).unwrap();
    assert_eq!(values(), (0.0, 0.0, true));
    pause.resume(&mpv, false).unwrap();
    assert_eq!(values(), (37.0, 2.0, false));
}

#[test]
fn a_suspended_player_repaints_after_resuming_paused() {
    let backend = MpvBackend::default();
    let video = video();
    let (player, mut updates) = start(&backend, video.path(), false);
    let first = next_matching(&mut updates, |update| update.frame.is_some());
    assert!(
        first
            .status
            .is_some_and(|status| status.phase == Phase::Playing)
    );

    player.send(Command::Suspend);
    player.send(Command::SetVolume(12));
    let hidden = next_matching(&mut updates, |update| {
        update
            .status
            .as_ref()
            .is_some_and(|status| status.volume == Some(12))
    });
    assert!(hidden.frame.is_none());
    assert!(
        hidden
            .status
            .is_some_and(|status| status.phase == Phase::Paused)
    );

    player.send(Command::Resume { paused: true });
    let visible = next_matching(&mut updates, |update| update.frame.is_some());
    assert!(
        visible
            .status
            .is_none_or(|status| status.phase == Phase::Paused)
    );

    player.send(Command::SetPaused(false));
    next_matching(&mut updates, |update| {
        update
            .status
            .as_ref()
            .is_some_and(|status| status.phase == Phase::Playing)
    });

    drop(player);
    backend.wait_for_stopped_players();
}

#[cfg(target_os = "macos")]
#[test]
fn an_enqueued_capture_survives_session_replacement() {
    let backend = MpvBackend::default();
    let video = video();
    let (player, mut updates) = start(&backend, video.path(), true);
    let first = next_matching(&mut updates, |update| update.frame.is_some());
    let media_core::playback::Frame::Shared(frame) = first.frame.unwrap() else {
        panic!("CoreVideo shared frame unavailable");
    };

    let capture = player.capture(frame);
    let (replacement, mut updates) = start(&backend, video.path(), true);
    assert_eq!(
        complete(capture, Instant::now() + Duration::from_secs(5))
            .unwrap()
            .into_bgra()
            .dimensions(),
        (16, 16)
    );
    next_matching(&mut updates, |update| update.frame.is_some());
    assert!(!player.is_running());

    drop(replacement);
    backend.wait_for_stopped_players();
}

fn video() -> tempfile::NamedTempFile {
    let mut video = tempfile::Builder::new().suffix(".y4m").tempfile().unwrap();
    video
        .write_all(b"YUV4MPEG2 W16 H16 F10:1 Ip A1:1 C420jpeg\n")
        .unwrap();
    for _ in 0..80 {
        video.write_all(b"FRAME\n").unwrap();
        video.write_all(&[128; 384]).unwrap();
    }
    video
}

fn start(backend: &MpvBackend, path: &Path, paused: bool) -> (Box<dyn Player>, Updates) {
    backend
        .start(
            Source::File(path.to_owned()),
            String::new(),
            Options {
                start: Start {
                    position: None,
                    paused,
                },
                mode: Mode::Video,
                video: Default::default(),
                output: OutputOptions {
                    hardware: HardwareDecode::Off,
                    super_resolution: Default::default(),
                    sync: VideoSync::Audio,
                    buffer: Buffer::VOD,
                    volume: Default::default(),
                },
                #[cfg(target_os = "macos")]
                target: Some(media_core::playback::Target::CoreVideo),
                #[cfg(not(target_os = "macos"))]
                target: None,
                startup_trace: None,
            },
            "GiliGili test",
        )
        .unwrap()
}

fn next_matching(updates: &mut Updates, matches: impl Fn(&Update) -> bool) -> Update {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let update = complete(updates.next(), deadline).expect("playback closed");
        if let Some(Phase::Failed(error)) = update.status.as_ref().map(|status| &status.phase) {
            panic!("playback failed: {error}");
        }
        if matches(&update) {
            return update;
        }
    }
}

fn complete<F: Future>(future: F, deadline: Instant) -> F::Output {
    struct Unpark(thread::Thread);

    impl std::task::Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }

    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return value;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for playback");
        thread::park_timeout(remaining);
    }
}
