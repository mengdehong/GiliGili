pub(super) mod network;

use std::{
    future::Future,
    path::Path,
    pin::pin,
    task::{Context, Poll, Waker},
    time::Instant,
};

use libmpv2::{Error as MpvError, events::Event, mpv_error};
use media_core::{
    playback::{Buffer, HardwareDecode, OutputOptions, Phase, Start, Status},
    source::{AudioCandidates, LocalMedia, LocalTracks, Media, MediaCandidate, TrackVolume},
};
use media_mpv::{AudioAdd, AudioMeter, PlaybackPause, wake::Wake};
use media_output::Update;

use super::*;

fn cached_player(paused: bool) -> Mpv {
    let (mpv, configured) = initialize_mpv(|init| {
        init.set_option("pause", paused)?;
        init.set_option("cache-secs", 37.0)?;
        init.set_option("demuxer-readahead-secs", 2.0)
    })
    .unwrap();
    configured.unwrap();
    mpv
}

fn cache_settings(mpv: &Mpv) -> (f64, f64, bool) {
    (
        mpv.get_property::<f64>("options/cache-secs").unwrap(),
        mpv.get_property::<f64>("options/demuxer-readahead-secs").unwrap(),
        read_flag(mpv, "pause").unwrap(),
    )
}

fn play_meter_audio(mpv: &Mpv, wav: &tempfile::NamedTempFile) -> Instant {
    mpv.command("loadfile", &[wav.path().to_str().unwrap()]).unwrap();
    let deadline = Instant::now() + Duration::from_secs(6);
    while !matches!(mpv.wait_event(0.1), Some(Ok(Event::PlaybackRestart))) {
        assert!(Instant::now() < deadline);
    }
    deadline
}

pub(super) fn applied_gain(mpv: &Mpv) -> Result<f64, String> {
    match mpv.get_property::<f64>("volume-gain") {
        Ok(gain) => Ok(gain),
        Err(MpvError::Raw(mpv_error::PropertyNotFound)) => {
            let filters = mpv.get_property::<String>("af").map_err(|error| error.to_string())?;
            let Some(gain) = filters.split(',').find(|filter| filter.starts_with("@gili-gain:")) else {
                return Ok(0.);
            };
            gain.strip_suffix("dB")
                .and_then(|value| value.rsplit(['=', '%']).next())
                .and_then(|value| value.parse().ok())
                .ok_or_else(|| format!("unexpected gain filter: {gain:?}"))
        }
        Err(error) => Err(error.to_string()),
    }
}

#[test]
fn audio_meter_tracks_real_pcm_and_detaches_without_changing_gain() {
    use std::io::{Seek, SeekFrom};
    let mut wav = audio();
    wav.seek(SeekFrom::Start(44)).unwrap();
    wav.write_all(&[160, 128, 96, 128].repeat(8000)).unwrap();
    let (mpv, configured) = initialize_mpv(|init| {
        init.set_option("vid", "no")?;
        match init.set_option("volume-gain", -3_f64) {
            Ok(()) => Ok(()),
            Err(MpvError::Raw(mpv_error::OptionNotFound)) => {
                init.set_option("af", "@gili-gain:volume=-3dB")
            }
            Err(error) => Err(error),
        }
    })
    .unwrap();
    configured.unwrap();
    let deadline = play_meter_audio(&mpv, &wav);
    assert_eq!(mpv.get_property::<String>("current-ao").unwrap(), "null");
    let gate = OutputGate::default();
    let mut meter = AudioMeter::default();
    assert!(meter.sample(&mpv, &gate, true).is_none());
    let rx = gate.subscribe_levels();
    let mut peak = 0_f32;
    while peak < 0.5 {
        assert!(Instant::now() < deadline, "no audio level from libmpv");
        meter.sample(&mpv, &gate, true);
        peak = peak.max(rx.try_recv().unwrap_or_default());
        std::thread::sleep(Duration::from_millis(20));
    }
    mpv.command("seek", &["5", "absolute+exact"]).unwrap();
    while meter.level() > 0. {
        assert!(Instant::now() < deadline, "meter did not settle on silent PCM");
        meter.sample(&mpv, &gate, true);
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(rx);
    assert!(meter.sample(&mpv, &gate, true).is_none());
    assert!(!gate.levels_requested());
    assert_eq!(applied_gain(&mpv).unwrap(), -3.);
    assert!(!mpv.get_property::<String>("af").unwrap().contains("gili-level"));
}

#[test]
fn audio_meter_publishes_zero_on_first_sample_of_silent_audio_after_each_attach() {
    let wav = audio();
    let (mpv, configured) = initialize_mpv(|init| init.set_option("vid", "no")).unwrap();
    configured.unwrap();
    play_meter_audio(&mpv, &wav);
    let gate = OutputGate::default();
    let mut meter = AudioMeter::default();
    let rx = gate.subscribe_levels();
    for _ in 0..2 {
        assert!(meter.sample(&mpv, &gate, true).is_some());
        assert_eq!(rx.try_recv().ok(), Some(0.));
        assert!(meter.sample(&mpv, &gate, false).is_none());
    }
}

#[test]
fn audio_meter_parks_and_detaches_filter_when_inaudible_then_resumes() {
    use std::io::{Seek, SeekFrom};
    let mut wav = audio();
    wav.seek(SeekFrom::Start(44)).unwrap();
    wav.write_all(&[160, 128, 96, 128].repeat(8000)).unwrap();
    let (mpv, configured) = initialize_mpv(|init| init.set_option("vid", "no")).unwrap();
    configured.unwrap();
    let deadline = play_meter_audio(&mpv, &wav);
    let gate = OutputGate::default();
    let mut meter = AudioMeter::default();
    let rx = gate.subscribe_levels();

    assert!(meter.sample(&mpv, &gate, false).is_none());
    assert_eq!(rx.try_recv().ok(), Some(0.));
    assert!(!mpv.get_property::<String>("af").unwrap().contains("gili-level"));
    assert!(meter.sample(&mpv, &gate, false).is_none());
    assert!(rx.try_recv().is_err());

    let mut peak = 0_f32;
    while peak < 0.3 {
        assert!(Instant::now() < deadline, "meter did not resume when audible");
        assert!(meter.sample(&mpv, &gate, true).is_some());
        peak = peak.max(rx.try_recv().unwrap_or_default());
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(mpv.get_property::<String>("af").unwrap().contains("gili-level"));

    let mut next = meter.sample(&mpv, &gate, false);
    assert!(!mpv.get_property::<String>("af").unwrap().contains("gili-level"));
    while next.is_some() {
        assert!(Instant::now() < deadline, "meter did not park after decay");
        std::thread::sleep(Duration::from_millis(45));
        next = meter.sample(&mpv, &gate, false);
    }
    assert_eq!(meter.level(), 0.);
    assert!(meter.sample(&mpv, &gate, false).is_none());

    let mut resumed_peak = 0_f32;
    while resumed_peak < 0.3 {
        assert!(Instant::now() < deadline, "meter did not resume after park");
        assert!(meter.sample(&mpv, &gate, true).is_some());
        resumed_peak = resumed_peak.max(rx.try_recv().unwrap_or_default());
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(rx);
    assert!(meter.sample(&mpv, &gate, true).is_none());
    assert!(!mpv.get_property::<String>("af").unwrap().contains("gili-level"));
}

#[test]
fn closing_active_audio_releases_the_meter_on_reuse_and_shutdown() {
    let backend = MpvBackend::default();
    let wav = audio();
    let mut worker = None;
    for _ in 0..2 {
        let mut options = video_options(false);
        options.mode = Mode::Audio;
        let (player, mut updates) = backend
            .start(Source::File(wav.path().to_owned()), String::new(), options, "test")
            .unwrap();
        let id = backend.sessions.get(0).worker_id().unwrap();
        assert_eq!(*worker.get_or_insert(id), id);
        let levels = player.output_gate().subscribe_levels();
        next_matching(&mut updates, |u| {
            u.status
                .as_ref()
                .is_some_and(|s| s.phase == Phase::Playing && s.position > 0.25)
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        complete(levels.recv(), deadline).unwrap();
        drop(player);
        while complete(levels.recv(), deadline).is_ok() {}
        assert!(complete(updates.next(), deadline).is_none());
    }
    backend.wait_for_stopped_players();
    assert!(backend.sessions.get(0).worker_id().is_none());
}

#[test]
fn fade_and_mode_switch_adjust_gain_and_preserve_output_state() {
    let mpv = cached_player(false);
    mpv.set_property("volume", 61_f64).unwrap();

    let mut pause = PlaybackPause::default();
    pause.begin_fade(&mpv, -4., false);
    if matches!(
        mpv.get_property::<f64>("volume-gain"),
        Err(MpvError::Raw(mpv_error::PropertyNotFound))
    ) {
        let af = mpv.get_property::<String>("af").unwrap();
        assert!(af.contains("gili-gain") && af.contains("-4dB"), "unexpected af: {af:?}");
        assert!(pause.tick(&mpv, true, Instant::now()).unwrap().is_none());
        pause.set_paused(&mpv, true).unwrap();
        assert!(read_flag(&mpv, "pause").unwrap());
        pause.resume(&mpv, false).unwrap();
        assert!(!read_flag(&mpv, "pause").unwrap());
        assert_eq!(mpv.get_property::<f64>("volume").unwrap(), 61.);
    } else {
        let gain = || mpv.get_property::<f64>("volume-gain").unwrap();
        assert!(gain() <= -90.);
        let now = Instant::now();
        let faded_in = now + Duration::from_millis(160);
        let faded_out = faded_in + Duration::from_millis(160);
        assert!(pause.tick(&mpv, false, now).unwrap().is_none());
        assert!(pause.tick(&mpv, true, now).unwrap().is_some());
        assert!(pause.tick(&mpv, true, faded_in).unwrap().is_none());
        assert_eq!(gain(), -4.);
        pause.set_paused(&mpv, true).unwrap();
        assert!(pause.tick(&mpv, true, faded_in).unwrap().is_some());
        assert!(!read_flag(&mpv, "pause").unwrap());
        assert!(pause.tick(&mpv, true, faded_out).unwrap().is_none());
        assert!(read_flag(&mpv, "pause").unwrap());
        assert!(gain() <= -90.);
        pause.resume(&mpv, false).unwrap();
        assert!(pause.tick(&mpv, true, faded_out).unwrap().is_some());
        assert_eq!(mpv.get_property::<f64>("volume").unwrap(), 61.);
    }

    mpv.set_property("mute", true).unwrap();
    mpv.set_property("speed", 1.25f64).unwrap();
    let mut switch = PlaybackPause::new(&mpv, false, None);
    switch.begin_fade(&mpv, -3., true);
    assert!(switch.tick(&mpv, true, Instant::now()).unwrap().is_none());
    assert_eq!(applied_gain(&mpv).unwrap(), -3.);
    assert!(read_flag(&mpv, "mute").unwrap());
    assert_eq!(mpv.get_property::<f64>("speed").unwrap(), 1.25);
}

#[test]
fn preview_limits_read_ahead_until_playback_starts() {
    let mpv = cached_player(true);
    let mut pause = PlaybackPause::new(&mpv, true, Some(PREVIEW_READ_AHEAD));
    assert_eq!(cache_settings(&mpv), (PREVIEW_READ_AHEAD.as_secs_f64(), 2.0, true));
    pause.set_startup_hold(&mpv, true).unwrap();
    pause.resume(&mpv, false).unwrap();
    assert_eq!(cache_settings(&mpv), (PREVIEW_READ_AHEAD.as_secs_f64(), 2.0, true));
    pause.set_startup_hold(&mpv, false).unwrap();
    assert_eq!(cache_settings(&mpv), (37.0, 2.0, false));
}

#[test]
fn suspension_restores_the_configured_read_ahead_and_pause() {
    let mpv = cached_player(false);
    let mut pause = PlaybackPause::default();
    pause.suspend(&mpv).unwrap();
    pause.suspend(&mpv).unwrap();
    assert_eq!(cache_settings(&mpv), (0.0, 0.0, true));
    pause.resume(&mpv, false).unwrap();
    assert_eq!(cache_settings(&mpv), (37.0, 2.0, false));
}

#[test]
fn subtitle_delay_updates_paused_text_and_resets_with_the_track() {
    use media_core::playback::{Direction, SubtitleDelay};

    let backend = MpvBackend::default();
    let video = video();
    let (player, mut updates) = start(&backend, video.path(), true);
    first_picture(player.as_ref(), &mut updates);
    let primary = backend
        .prepare_vtt(
            "WEBVTT\n\n00:00:00.000 --> 00:00:00.500\n主一\n\n00:00:00.500 --> 00:00:02.000\n主二\n",
        )
        .unwrap();
    let secondary = backend
        .prepare_vtt(
            "WEBVTT\n\n00:00:00.000 --> 00:00:00.500\nSub One\n\n00:00:00.500 --> 00:00:02.000\nSub Two\n",
        )
        .unwrap();
    let mut expect = |revision, primary_text: Option<&str>, secondary_text: Option<&str>| {
        next_matching(&mut updates, |update| {
            update.status.as_ref().is_some_and(|s| {
                assert_eq!(s.subtitle_error, None);
                s.phase == Phase::Paused
                    && s.subtitle_revision == revision
                    && s.subtitle_text.as_deref() == primary_text
                    && s.secondary_subtitle_text.as_deref() == secondary_text
            })
        });
    };
    let zero = SubtitleDelay::default();
    let early = (0..10).fold(zero, |delay, _| delay.step(Direction::Backward));
    player.send(Command::SetSubtitle {
        file: Some(primary.clone()),
        secondary: None,
        delay: zero,
        revision: 1,
    });
    expect(1, Some("主一"), None);
    player.send(Command::SetSubtitleDelay(early));
    expect(1, Some("主二"), None);
    player.send(Command::SetSubtitleDelay(zero.step(Direction::Forward)));
    expect(1, None, None);
    player.send(Command::SetSubtitle {
        file: Some(primary.clone()),
        secondary: None,
        delay: zero,
        revision: 2,
    });
    expect(2, Some("主一"), None);
    player.send(Command::SetSubtitle {
        file: Some(primary.clone()),
        secondary: Some(secondary.clone()),
        delay: zero,
        revision: 3,
    });
    expect(3, Some("主一"), Some("Sub One"));
    player.send(Command::SetSubtitleDelay(early));
    expect(3, Some("主二"), Some("Sub Two"));
    player.send(Command::SetSubtitle {
        file: Some(primary),
        secondary: None,
        delay: zero,
        revision: 4,
    });
    expect(4, Some("主一"), None);
    player.send(Command::SetSubtitle {
        file: None,
        secondary: Some(secondary),
        delay: zero,
        revision: 5,
    });
    expect(5, None, None);
    drop(player);
    backend.wait_for_stopped_players();
}

#[test]
fn playing_video_reports_timing_samples_and_clears_them_when_paused() {
    let backend = MpvBackend::default();
    let video = video();
    let (player, mut updates) = start(&backend, video.path(), false);
    let measured = next_matching(&mut updates, |update| {
        update.status.as_ref().is_some_and(|status| {
            status.stats.render_call.is_some() && status.stats.delivery_interval.is_some()
        })
    });
    let timings = measured.status.unwrap().stats;
    assert!(timings.render_call.is_some_and(|t| t.samples > 0 && t.p95 >= t.p50));
    assert!(timings.delivery_interval.is_some_and(|t| t.p95 > Duration::ZERO));
    player.send(Command::SetPaused(true));
    let paused = next_matching(&mut updates, |update| {
        update
            .status
            .as_ref()
            .is_some_and(|status| status.phase == Phase::Paused)
    });
    let stats = paused.status.unwrap().stats;
    assert!(stats.render_call.is_none() && stats.delivery_interval.is_none());
    drop(player);
    backend.wait_for_stopped_players();
}

#[test]
#[ignore = "requires GPU rendering"]
fn changing_the_shader_restarts_profiling_before_the_next_sample() {
    use media_core::playback::{EnhancementState, SuperResolution};

    let backend = MpvBackend::default();
    let video = video();
    let mut options = video_options(false);
    options.output.hardware = HardwareDecode::Auto;
    let (player, mut updates) = backend
        .start(Source::File(video.path().to_owned()), String::new(), options, "GiliGili test")
        .unwrap();
    player.resize(64., 64., 1.);
    for mode in [SuperResolution::Fsr, SuperResolution::Anime4kS] {
        player.send(Command::Video(VideoCommand::SetSuperResolution(mode)));
        let switching = next_matching(&mut updates, |update| {
            update.status.as_ref().is_some_and(|status| {
                status.super_resolution.selected == mode && status.phase == Phase::Playing
            })
        });
        let stats = switching.status.unwrap().stats;
        assert!(stats.delivery_interval.is_none() && stats.render_call.is_none());
        let measured = next_matching(&mut updates, |update| {
            update
                .status
                .as_ref()
                .is_some_and(|status| status.stats.render_call.is_some())
        });
        let status = measured.status.unwrap();
        assert_eq!(status.super_resolution.selected, mode);
        assert_eq!(status.super_resolution.state, EnhancementState::Submitted);
        assert!(status.stats.delivery_interval.is_some());
    }
    drop(player);
    backend.wait_for_stopped_players();
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires bundled libmpv and Metal"]
fn playing_video_delivers_original_frames_before_upscaling() {
    use media_core::playback::SuperResolution;
    let backend = MpvBackend::default();
    let video = video();
    let (player, mut updates) = start(&backend, video.path(), false);
    player.resize(64., 64., 1.);
    next_matching(&mut updates, |u| u.frame.is_some());
    player.send(Command::Video(VideoCommand::SetSuperResolution(SuperResolution::Fsrcnnx)));
    let mut originals = 0;
    next_matching(&mut updates, |update| {
        if let Some(Frame::Shared(frame, _)) = &update.frame {
            if frame.size() == [32, 32] {
                return true;
            }
            assert_eq!(frame.size(), [16, 16]);
            originals += 1;
        }
        false
    });
    assert!(originals >= 3, "only {originals} original frames");
    drop(player);
    backend.wait_for_stopped_players();
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires bundled libmpv and Metal"]
fn paused_resize_switches_between_restore_and_upscale() {
    use media_core::playback::{EnhancementState, EnhancementTier::Quality, SuperResolution::*};
    let backend = MpvBackend::default();
    let mut video = tempfile::Builder::new().suffix(".mp4").tempfile().unwrap();
    video
        .write_all(include_bytes!("renderer/super_resolution/bt709.mp4"))
        .unwrap();
    let (player, mut updates) = start(&backend, video.path(), true);
    player.resize(640., 360., 1.);
    next_matching(&mut updates, |u| u.frame.is_some());
    for mode in [Anime4kS, Anime4kM, Fsrcnnx, ArtCnnC4F16, ClassicAnime(Quality)] {
        player.send(Command::Video(VideoCommand::SetSuperResolution(mode)));
        for (width, height, size) in [
            (640., 360., [640, 360]),
            (641., 361., [1280, 720]),
            (480., 270., [640, 360]),
        ] {
            player.resize(width, height, 1.);
            let mut submitted = false;
            let mut rendered = false;
            next_matching(&mut updates, |update| {
                if let Some(status) = &update.status
                    && status.super_resolution.selected == mode
                {
                    assert!(status.phase == Phase::Paused);
                    submitted = status.super_resolution.state == EnhancementState::Submitted;
                }
                if let Some(Frame::Shared(frame, _)) = &update.frame {
                    rendered = frame.size() == size;
                }
                submitted && rendered
            });
        }
    }
    drop(player);
    backend.wait_for_stopped_players();
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires bundled libmpv and Metal"]
fn paused_player_repaints_when_switching_enhancement() {
    use media_core::playback::{EnhancementTier::Quality, SuperResolution::*};
    use media_output::SharedFrame;
    let backend = MpvBackend::default();
    let mut video = tempfile::Builder::new().suffix(".y4m").tempfile().unwrap();
    video
        .write_all(b"YUV4MPEG2 W1920 H1080 F24:1 Ip A1:1 C420jpeg\n")
        .unwrap();
    let mut pixels = vec![128; 1920 * 1080 * 3 / 2];
    for (i, y) in pixels[..1920 * 1080].iter_mut().enumerate() {
        *y = if (i % 1920 + i / 1920) % 64 < 32 { 72 } else { 152 };
    }
    for _ in 0..3 {
        video.write_all(b"FRAME\n").unwrap();
        video.write_all(&pixels).unwrap();
    }
    let (player, mut updates) = start(&backend, video.path(), true);
    player.resize(1920., 1080., 1.);
    let mut picture = |mode| {
        let mut frame = None;
        let mut position = None;
        next_matching(&mut updates, |update| {
            if let Some(status) = &update.status
                && status.super_resolution.selected == mode
            {
                assert!(status.phase == Phase::Paused);
                position = status.confirmed_position;
            }
            if let Some(Frame::Shared(SharedFrame::CoreVideo(output), _)) = &update.frame {
                frame = Some(output.clone());
            }
            frame.is_some() && position.is_some()
        });
        let pixels = frame.unwrap().capture_within([640, 360]).unwrap().into_bgra();
        (position.unwrap(), pixels)
    };
    let (paused_at, original) = picture(Off);
    let mut previous = original.clone();
    for mode in [
        Anime4kS,
        Anime4kM,
        Off,
        ClassicAnime(Quality),
        Fsrcnnx,
        ArtCnnC4F16,
        Off,
    ] {
        player.send(Command::Video(VideoCommand::SetSuperResolution(mode)));
        let (position, pixels) = picture(mode);
        assert_eq!(position, paused_at);
        assert!(pixels != previous, "unchanged after switching to {mode:?}");
        if mode == Off {
            assert!(pixels == original);
        }
        previous = pixels;
    }
    drop(player);
    backend.wait_for_stopped_players();
}

fn hide_video_and_wait(player: &dyn Player, updates: &mut Updates) -> (OutputGate, f64) {
    let gate = player.output_gate();
    gate.set_video_visible(false);
    player.send(Command::SetVolume(12));
    let hidden = next_matching(updates, |update| {
        update.status.as_ref().is_some_and(|status| status.volume == Some(12))
    });
    assert!(hidden.frame.is_none());
    (gate, hidden.status.unwrap().position)
}

#[test]
fn hidden_video_advances_without_frames_and_repaints_a_paused_seek_on_return() {
    let backend = MpvBackend::default();
    let video = video();
    let (player, mut updates) = start(&backend, video.path(), false);
    next_matching(&mut updates, |update| update.frame.is_some());
    let (gate, start) = hide_video_and_wait(player.as_ref(), &mut updates);
    next_matching(&mut updates, |update| {
        assert!(update.frame.is_none());
        update
            .status
            .as_ref()
            .is_some_and(|status| status.phase == Phase::Playing && status.position > start)
    });
    player.send(Command::SetPaused(true));
    player.send(Command::SeekTo { position: 4., revision: 1 });
    next_matching(&mut updates, |update| {
        assert!(update.frame.is_none());
        update
            .status
            .as_ref()
            .is_some_and(|status| status.phase == Phase::Paused && status.seek_revision == 1)
    });
    gate.set_video_visible(true);
    next_matching(&mut updates, |update| update.frame.is_some());
    player.send(Command::SetPaused(false));
    next_matching(&mut updates, |update| {
        update
            .status
            .as_ref()
            .is_some_and(|status| status.phase == Phase::Playing && status.position > 4.)
    });
    drop(player);
    backend.wait_for_stopped_players();
}

#[test]
fn a_suspended_player_repaints_after_resuming_paused() {
    let backend = MpvBackend::default();
    let video = video();
    let (player, mut updates) = start(&backend, video.path(), false);
    let first = next_matching(&mut updates, |update| update.frame.is_some());
    assert!(first.status.is_some_and(|status| status.phase == Phase::Playing));

    player.send(Command::Suspend);
    player.send(Command::SetVolume(12));
    let hidden = next_matching(&mut updates, |update| {
        update.status.as_ref().is_some_and(|status| status.volume == Some(12))
    });
    assert!(hidden.frame.is_none());
    assert!(hidden.status.is_some_and(|status| status.phase == Phase::Paused));

    player.send(Command::Resume { paused: true });
    let visible = next_matching(&mut updates, |update| update.frame.is_some());
    assert!(visible.status.is_none_or(|status| status.phase == Phase::Paused));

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
    if std::env::var_os("GILIGILI_TEST_STOCK_LIBMPV").is_some() {
        let Some(media_output::Frame::Pixels(pixels)) = first.frame else {
            panic!("expected software output")
        };
        assert_eq!(pixels.into_bgra().dimensions(), (16, 16));
        drop(player);
        backend.wait_for_stopped_players();
        return;
    }
    let media_output::Frame::Shared(frame, _) = first.frame.unwrap() else {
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

pub(super) fn video() -> tempfile::NamedTempFile {
    solid_video(128)
}

fn solid_video(luma: u8) -> tempfile::NamedTempFile {
    let mut video = tempfile::Builder::new().suffix(".y4m").tempfile().unwrap();
    video.write_all(b"YUV4MPEG2 W16 H16 F10:1 Ip A1:1 C420jpeg\n").unwrap();
    for _ in 0..80 {
        video.write_all(b"FRAME\n").unwrap();
        video.write_all(&[luma; 256]).unwrap();
        video.write_all(&[128; 128]).unwrap();
    }
    video
}

#[test]
fn local_video_formats_decode_both_picture_and_audio() {
    let backend = MpvBackend::default();
    for (suffix, data) in [
        (".avi", include_bytes!("tests/mpeg4.avi").as_slice()),
        (".mpg", include_bytes!("tests/mpeg2.mpg").as_slice()),
        (".wmv", include_bytes!("tests/wmv2.wmv").as_slice()),
        (".mkv", include_bytes!("tests/dts.mkv").as_slice()),
        (".mov", include_bytes!("tests/qtrle.mov").as_slice()),
    ] {
        let mut file = tempfile::Builder::new().suffix(suffix).tempfile().unwrap();
        file.write_all(data).unwrap();
        let (player, mut updates) = start(&backend, file.path(), true);
        let update = next_matching(&mut updates, |update| update.frame.is_some());
        let info = update.status.unwrap().info.unwrap();
        assert!(info.audio.is_some(), "missing audio for {suffix}");
        drop(player);
        backend.wait_for_stopped_players();
    }
}

fn audio() -> tempfile::NamedTempFile {
    let mut audio = tempfile::Builder::new().suffix(".wav").tempfile().unwrap();
    audio
        .write_all(b"RIFF\x24\xfa\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0")
        .unwrap();
    audio
        .write_all(b"\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\0\xfa\0\0")
        .unwrap();
    audio.write_all(&[128; 64_000]).unwrap();
    audio
}

#[test]
fn backup_audio_wakes_the_worker_and_finishes_with_configured_output() {
    let video = video();
    let audio = audio();
    let (mpv, configured) = initialize_mpv(|init| {
        init.set_option("vo", "null")?;
        init.set_option("pause", true)
    })
    .unwrap();
    configured.unwrap();
    mpv.command("loadfile", &[video.path().to_str().unwrap()]).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !matches!(mpv.wait_event(0.1), Some(Ok(Event::PlaybackRestart))) {
        assert!(Instant::now() < deadline);
    }

    let wake = Wake::new();
    let (_sender, commands) = mpsc::channel::<()>();
    let missing = audio.path().with_extension("missing");
    let mut failed = AudioAdd::start(&mpv, &wake, missing.to_str().unwrap()).unwrap();
    loop {
        wake.wait(&commands, Some(deadline), || false).unwrap();
        assert!(wake.take_events());
        if let Some(attached) = failed.poll() {
            assert!(!attached);
            break;
        }
    }
    drop(failed);
    let mut backup = AudioAdd::start(&mpv, &wake, audio.path().to_str().unwrap()).unwrap();
    loop {
        if let Some(attached) = backup.poll() {
            assert!(attached);
            break;
        }
        assert!(Instant::now() < deadline);
        mpv.wait_event(0.1);
    }
    assert_eq!(mpv.get_property::<i64>("audio-params/samplerate").unwrap(), 8000);
    assert!(mpv.get_property::<i64>("audio-out-params/samplerate").unwrap() > 0);
}

#[test]
fn split_audio_recovery_keeps_the_first_frame_paused_until_audio_is_selected() {
    let backend = MpvBackend::default();
    let video = video();
    let audio = audio();
    let missing = audio.path().with_extension("missing").to_string_lossy().into_owned();
    let source = Source::Online(Media {
        audio_key: None,
        volume: None,
        candidates: vec![MediaCandidate {
            url: video.path().to_string_lossy().into_owned(),
            audio: Some(Arc::new(AudioCandidates {
                primary: missing.clone(),
                backups: vec![missing, audio.path().to_string_lossy().into_owned()],
            })),
        }],
        referer: "https://example.org/".into(),
    });
    let (player, mut updates) = backend
        .start(source, String::new(), video_options(true), "GiliGili test")
        .unwrap();
    let first = next_matching(&mut updates, |update| update.frame.is_some());
    let status = first.status.unwrap();
    assert!(status.phase == Phase::Paused);
    assert!(status.info.unwrap().audio.is_some());
    drop(player);
    backend.wait_for_stopped_players();
}

#[test]
fn cached_video_with_volume_gain_starts_at_the_requested_position() {
    let backend = MpvBackend::default();
    let video = video();
    let mut options = video_options(true);
    let position = Duration::from_secs(2);
    options.start.position = Some(position);
    let source = Source::Local(LocalMedia {
        tracks: LocalTracks::Video {
            parts: vec![(video.path().to_owned(), 8_000)],
            audio: None,
        },
        volume: Some(TrackVolume {
            measured_i: -15.,
            measured_tp: -1.,
            target_i: -18.,
            target_tp: -1.,
        }),
    });
    let (player, mut updates) = backend.start(source, String::new(), options, "GiliGili test").unwrap();
    let first = next_matching(&mut updates, |update| update.frame.is_some());
    let status = first.status.unwrap();
    assert!(status.phase == Phase::Paused);
    assert_eq!(status.confirmed_position, Some(position));
    drop(player);
    backend.wait_for_stopped_players();
}

#[test]
fn preview_volume_and_session_do_not_replace_regular_playback() {
    let backend = MpvBackend::default();
    let video = video();
    let (regular, mut regular_updates) = start(&backend, video.path(), true);
    next_matching(&mut regular_updates, |update| update.frame.is_some());
    let mut options = video_options(true);
    options.output.volume.level = 0;
    let (preview, mut updates) = backend
        .start_preview(Source::File(video.path().to_owned()), String::new(), options, "GiliGili test")
        .unwrap();
    preview.output_gate().set_muted(true);
    let first = next_matching(&mut updates, |update| update.frame.is_some());
    assert!(
        first
            .status
            .is_some_and(|status| status.phase == Phase::Paused && status.position == 0.)
    );
    preview.send(Command::SetPaused(false));
    next_matching(&mut updates, |update| {
        update
            .status
            .as_ref()
            .is_some_and(|status| status.phase == Phase::Playing && status.position > 0.)
    });
    assert!(regular.is_running() && !regular.output_gate().muted());
    preview.send(Command::SetVolume(28));
    preview.output_gate().set_muted(false);
    next_matching(&mut updates, |update| {
        update.status.as_ref().is_some_and(|status| status.volume == Some(28))
    });
    drop(preview);
    backend.wait_for_stopped_players();
    assert!(regular.is_running());
    regular.send(Command::SetPaused(false));
    next_matching(&mut regular_updates, |update| {
        update
            .status
            .as_ref()
            .is_some_and(|status| status.phase == Phase::Playing)
    });
    drop(regular);
    backend.wait_for_stopped_players();
}

pub(super) fn video_options(paused: bool) -> Options {
    Options {
        start: Start { position: None, paused },
        mode: Mode::Video,
        video: Default::default(),
        output: OutputOptions {
            hardware: HardwareDecode::Off,
            hardware_frames: Default::default(),
            render_precision: Default::default(),
            super_resolution: Default::default(),
            hdr: Default::default(),
            interpolation: Default::default(),
            buffer: Buffer::VOD,
            volume: Default::default(),
            audio_delay_ms: 0,
        },
        #[cfg(target_os = "macos")]
        target: Some(media_output::Target::CoreVideo),
        #[cfg(not(target_os = "macos"))]
        target: None,
        window_id: 0,
        mode_switch: false,
        startup_trace: None,
    }
}

fn start(backend: &MpvBackend, path: &Path, paused: bool) -> (Box<dyn Player>, Updates) {
    backend
        .start(
            Source::File(path.to_owned()),
            String::new(),
            video_options(paused),
            "GiliGili test",
        )
        .unwrap()
}

fn next_matching(updates: &mut Updates, mut matches: impl FnMut(&Update) -> bool) -> Update {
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

pub(super) fn online(path: &Path) -> Source {
    Source::Online(Media {
        audio_key: None,
        volume: None,
        candidates: vec![MediaCandidate {
            url: path.to_string_lossy().into_owned(),
            audio: None,
        }],
        referer: "https://example.org/".into(),
    })
}

fn first_picture(player: &dyn Player, updates: &mut Updates) -> (u8, Status) {
    let update = next_matching(updates, |update| update.frame.is_some());
    let image = match update.frame.unwrap() {
        media_output::Frame::Pixels(image) => image,
        media_output::Frame::Shared(frame, _) => {
            complete(player.capture(frame), Instant::now() + Duration::from_secs(5)).unwrap()
        }
    };
    (image.into_bgra().get_pixel(8, 8)[0], update.status.unwrap())
}

#[test]
fn rewind_cache_respects_the_selected_buffer_and_is_disabled_for_live() {
    for (buffer, live, expected_mib) in [
        (Buffer::VOD, false, 32),
        (Buffer { mib: 16, seconds: 12 }, false, 16),
        (Buffer::LIVE, true, 0),
    ] {
        let mut output = video_options(true).output;
        output.buffer = buffer;
        let (mpv, configured) =
            initialize_mpv(|init| media_mpv::configure(&init, &output, "GiliGili test", true, live, 0.))
                .unwrap();
        configured.unwrap();
        assert_eq!(
            mpv.get_property::<i64>("options/demuxer-max-back-bytes").unwrap(),
            expected_mib * 1024 * 1024
        );
    }
}

#[test]
fn gpu_buffer_options_preserve_defaults_and_apply_explicit_overrides() {
    use media_core::playback::RenderPrecision;
    let ten_bit = if cfg!(target_os = "linux") {
        "rgb10a2"
    } else {
        "rgb10_a2"
    };
    for (frames, precision, expected_frames, expected_format) in [
        (None, RenderPrecision::Auto, "7", "auto"),
        (Some(0), RenderPrecision::TenBit, "0", ten_bit),
        (Some(16), RenderPrecision::EightBit, "16", "rgba8"),
    ] {
        let mut output = video_options(true).output;
        output.hardware_frames = frames.map(Into::into);
        output.render_precision = precision;
        let (mpv, configured) = initialize_mpv(|init| {
            init.set_option("hwdec-extra-frames", "7")?;
            media_mpv::configure(&init, &output, "GiliGili test", false, false, 0.)
        })
        .unwrap();
        configured.unwrap();
        assert_eq!(
            mpv.get_property::<String>("options/hwdec-extra-frames").unwrap(),
            expected_frames
        );
        assert_eq!(mpv.get_property::<String>("options/fbo-format").unwrap(), expected_format);
    }
}

#[test]
fn changed_gpu_buffers_replace_the_playback_worker() {
    use media_core::playback::RenderPrecision;
    let backend = MpvBackend::default();
    let video = video();
    let play = |frames: Option<u16>, precision| {
        let mut options = video_options(true);
        options.output.hardware_frames = frames.map(Into::into);
        options.output.render_precision = precision;
        let (player, mut updates) = backend
            .start(online(video.path()), String::new(), options, "GiliGili test")
            .unwrap();
        first_picture(player.as_ref(), &mut updates);
        backend.sessions.get(0).worker_id().unwrap()
    };
    let initial = play(None, RenderPrecision::Auto);
    let frames = play(Some(0), RenderPrecision::Auto);
    let precision = play(Some(0), RenderPrecision::TenBit);
    let reused = play(Some(0), RenderPrecision::TenBit);
    backend.wait_for_stopped_players();
    assert_ne!(initial, frames);
    assert_ne!(frames, precision);
    assert_eq!(precision, reused);
}

#[test]
fn prepared_worker_switches_paused_frames_and_isolates_the_old_controller() {
    let backend = MpvBackend::default();
    let dark = solid_video(60);
    let light = solid_video(200);
    let agent = "GiliGili test";
    backend.prepare_video(video_options(false), agent).unwrap();
    let prepared = backend.sessions.get(0).worker_id().unwrap();
    let (first, mut updates) = backend
        .start(online(dark.path()), "one".into(), video_options(true), agent)
        .unwrap();
    let (luma, status) = first_picture(first.as_ref(), &mut updates);
    assert!((20..100).contains(&luma), "dark frame: {luma}");
    assert!(status.phase == Phase::Paused);
    assert_eq!(backend.sessions.get(0).worker_id(), Some(prepared));
    first.send(Command::Suspend);
    first.send(Command::SetVolume(18));
    next_matching(&mut updates, |u| {
        u.status.as_ref().is_some_and(|status| status.volume == Some(18))
    });
    let mut options = video_options(true);
    options.video.rate = 150;
    options.start.position = Some(Duration::from_secs(2));
    let (second, mut replacement) = backend
        .start(online(light.path()), "two".into(), options, agent)
        .unwrap();
    assert_eq!(backend.sessions.get(0).worker_id(), Some(prepared));
    assert!(!first.is_running());
    first.send(Command::SetPaused(false));
    drop(first);
    assert!(complete(updates.next(), Instant::now() + Duration::from_secs(2)).is_none());
    let (luma, status) = first_picture(second.as_ref(), &mut replacement);
    assert!(luma > 150, "light frame: {luma}");
    assert!(second.is_running() && status.phase == Phase::Paused);
    assert_eq!(status.confirmed_position, Some(Duration::from_secs(2)));
    assert_eq!((status.volume, status.speed), (Some(100), 1.5));
    drop(second);
    backend.wait_for_stopped_players();
    assert!(backend.sessions.get(0).worker_id().is_none());
}

#[test]
fn failed_load_can_retry_and_changed_buffer_settings_replace_the_worker() {
    let backend = MpvBackend::default();
    let video = video();
    let agent = "GiliGili test";
    let (player, mut updates) = backend
        .start(
            online(&video.path().with_extension("missing")),
            String::new(),
            video_options(true),
            agent,
        )
        .unwrap();
    let worker = backend.sessions.get(0).worker_id().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let update = complete(updates.next(), deadline).unwrap();
        if matches!(update.status.map(|s| s.phase), Some(Phase::Failed(_))) {
            break;
        }
    }
    drop(player);
    let (retry, mut updates) = backend
        .start(online(video.path()), String::new(), video_options(true), agent)
        .unwrap();
    assert!(first_picture(retry.as_ref(), &mut updates).0 > 70);
    assert_eq!(backend.sessions.get(0).worker_id(), Some(worker));
    let mut changed = video_options(true);
    changed.output.buffer.seconds += 1;
    backend.prepare_video(changed, agent).unwrap();
    assert!(retry.is_running());
    let mut options = video_options(true);
    options.output.buffer.seconds += 1;
    let (replacement, mut updates) = backend
        .start(online(video.path()), String::new(), options, agent)
        .unwrap();
    assert_ne!(backend.sessions.get(0).worker_id(), Some(worker));
    assert!(!retry.is_running());
    assert!(first_picture(replacement.as_ref(), &mut updates).0 > 70);
    drop(replacement);
    backend.wait_for_stopped_players();
}

#[test]
fn preview_worker_delivers_terminal_error_and_reuses_cleanly() {
    let backend = MpvBackend::default();
    let dark = solid_video(60);
    let light = solid_video(200);
    let (failed, mut updates) = backend
        .start_preview(
            online(&dark.path().with_extension("missing")),
            String::new(),
            video_options(true),
            "test",
        )
        .unwrap();
    let worker = backend.previews.get(0).worker_id().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let update = complete(updates.next(), deadline).unwrap();
        if matches!(update.status.map(|s| s.phase), Some(Phase::Failed(_))) {
            break;
        }
    }
    assert!(complete(updates.next(), deadline).is_none());
    drop(failed);

    let mut first_options = video_options(true);
    first_options.output.volume.level = 0;
    first_options.video.mirrored = true;
    first_options.video.rotation = 90;
    let (first, mut updates) = backend
        .start_preview(online(dark.path()), "p1".into(), first_options, "test")
        .unwrap();
    assert_eq!(backend.previews.get(0).worker_id(), Some(worker));
    first.output_gate().set_muted(true);
    let (luma, status) = first_picture(first.as_ref(), &mut updates);
    assert!((20..100).contains(&luma), "dark preview: {luma}");
    assert!(status.phase == Phase::Paused);
    first.send(Command::SetVolume(42));
    next_matching(&mut updates, |u| u.status.as_ref().is_some_and(|s| s.volume == Some(42)));
    drop(first);

    let mut second_options = video_options(false);
    second_options.output.volume.level = 75;
    let (second, mut updates) = backend
        .start_preview(online(light.path()), "p2".into(), second_options, "test")
        .unwrap();
    assert_eq!(backend.previews.get(0).worker_id(), Some(worker));
    let (luma, status) = first_picture(second.as_ref(), &mut updates);
    assert!(luma > 150, "light preview: {luma}");
    assert_eq!(status.volume, Some(75));
    assert_eq!(status.speed, 1.0);
    drop(second);
    backend.wait_for_stopped_players();
    assert!(backend.previews.get(0).worker_id().is_none());
}

#[test]
fn live_worker_reuses_across_rooms_and_audio_only_without_leaking_state() {
    let backend = MpvBackend::default();
    let dark = solid_video(60);
    let light = solid_video(200);
    let sound = audio();
    let live_options = |audio_only, volume| {
        let mut options = video_options(false);
        options.mode = Mode::Live { audio_only };
        options.output.buffer = Buffer::LIVE;
        options.output.volume.level = volume;
        options
    };
    let live_source = |path: &Path, referer: &str| {
        Source::Online(Media {
            audio_key: None,
            volume: None,
            candidates: vec![MediaCandidate {
                url: path.to_string_lossy().into_owned(),
                audio: None,
            }],
            referer: referer.into(),
        })
    };

    let mut first_opts = live_options(false, 25);
    first_opts.video.rotation = 90;
    first_opts.video.mirrored = true;
    let (first, mut updates) = backend
        .start(
            live_source(dark.path(), "https://live.bilibili.com/1"),
            "room1".into(),
            first_opts,
            "test",
        )
        .unwrap();
    let worker = backend.sessions.get(0).worker_id().unwrap();
    first.output_gate().set_muted(true);
    let (luma, status) = first_picture(first.as_ref(), &mut updates);
    assert!((20..100).contains(&luma), "dark live: {luma}");
    assert_eq!(status.volume, Some(25));
    drop(first);

    let (audio_live, mut updates) = backend
        .start(
            live_source(sound.path(), "https://live.bilibili.com/2"),
            "room2".into(),
            live_options(true, 60),
            "test",
        )
        .unwrap();
    assert_eq!(backend.sessions.get(0).worker_id(), Some(worker));
    let audio_status = next_matching(&mut updates, |u| {
        assert!(u.frame.is_none());
        u.status.as_ref().is_some_and(|s| {
            s.phase == Phase::Playing && s.info.as_ref().is_some_and(|i| i.video.is_none())
        })
    })
    .status
    .unwrap();
    assert_eq!(audio_status.volume, Some(60));
    drop(audio_live);

    let (third, mut updates) = backend
        .start(
            live_source(light.path(), "https://live.bilibili.com/3"),
            "room3".into(),
            live_options(false, 80),
            "test",
        )
        .unwrap();
    assert_eq!(backend.sessions.get(0).worker_id(), Some(worker));
    let (luma, status) = first_picture(third.as_ref(), &mut updates);
    assert!(luma > 150, "light live: {luma}");
    assert_eq!(status.volume, Some(80));
    drop(third);

    let mut vod_opts = video_options(true);
    vod_opts.output.buffer = Buffer::LIVE;
    let (vod, mut updates) = backend
        .start(
            live_source(dark.path(), "https://www.bilibili.com/video/BV1"),
            "vod".into(),
            vod_opts,
            "test",
        )
        .unwrap();
    assert_ne!(backend.sessions.get(0).worker_id(), Some(worker));
    let (luma, status) = first_picture(vod.as_ref(), &mut updates);
    assert!((20..100).contains(&luma));
    assert!(status.phase == Phase::Paused);
    drop(vod);
    backend.wait_for_stopped_players();
    assert!(backend.sessions.get(0).worker_id().is_none());
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires VideoToolbox and a 24 fps SDR motion clip with audio"]
fn interpolation_keeps_original_pts_and_recovers_from_speed_changes_and_seeks() {
    use media_core::playback::interpolation::{State, Quality};
    use media_output::{Frame, SharedFrame};
    let backend = MpvBackend::default();
    let mut options = video_options(false);
    options.output.hardware = HardwareDecode::Auto;
    options.output.interpolation.enabled = true;
    let mut prefs = options.output.interpolation;
    let source = || Source::File(std::env::var_os("GILIGILI_INTERPOLATION_CLIP").unwrap().into());
    let (player, mut updates) = backend
        .start(source(), String::new(), options, "GiliGili test")
        .unwrap();
    let captions = backend
        .prepare_vtt(
            "WEBVTT\n\n00:00:00.000 --> 00:00:07.000\nBefore\n\n00:00:08.000 --> 00:00:14.000\nAfter\n",
        )
        .unwrap();
    player.send(Command::SetSubtitle {
        file: Some(captions),
        secondary: None,
        delay: Default::default(),
        revision: 1,
    });
    let mut pts = Vec::new();
    let mut samples = 0;
    let mut last_fps = None;
    loop {
        let update = next_matching(&mut updates, |_| true);
        if let Some(Frame::Shared(SharedFrame::CoreVideo(frame), _)) = update.frame
            && let Some(yuv) = frame.yuv()
        {
            pts.push(yuv.pts);
        }
        if let Some(status) = update.status {
            if let Some(fps) = status.stats.render_fps
                && last_fps != Some(fps)
            {
                last_fps = Some(fps);
                samples += 1;
                eprintln!(
                    "t={:.2} fps={fps:.2} {:?} p95={:?} av={:?} drops={:?}",
                    status.position,
                    status.interpolation,
                    status.stats.delivery_interval,
                    status.stats.av_offset_seconds,
                    status.stats.output_dropped_frames
                );
                if samples >= 3 && fps > 45. && status.interpolation.state == State::Active {
                    assert!(status.stats.av_offset_seconds.unwrap().abs() < 0.05);
                    assert_eq!(status.subtitle_text.as_deref(), Some("Before"));
                    let (clock, playing) = status.danmaku_clock.position(Instant::now()).unwrap();
                    assert!(playing && (clock - status.position).abs() < 0.1);
                    break;
                }
            }
            assert!(status.position < 7., "{:?}", status.info);
        }
    }
    assert!(
        pts.windows(3)
            .filter(|p| (p[0] * 24. - (p[0] * 24.).round()).abs() < 0.001
                && (p[2] - p[0] - 1. / 24.).abs() < 0.001
                && (p[1] - (p[0] + p[2]) * 0.5).abs() < 0.00001)
            .count()
            > 16
    );
    player.send(Command::SetSpeed(1.5));
    next_matching(&mut updates, |u| {
        u.status.as_ref().is_some_and(|s| s.interpolation.state == State::Speed)
    });
    player.send(Command::SeekTo { position: 8., revision: 1 });
    prefs.quality = Quality::Performance;
    player.send(Command::Video(VideoCommand::SetInterpolation(prefs)));
    player.send(Command::SetSpeed(1.));
    let resumed = next_matching(&mut updates, |u| {
        u.status.as_ref().is_some_and(|s| {
            s.seek_revision == 1
                && s.interpolation.state == State::Active
                && s.interpolation.quality == Quality::Performance
        })
    });
    let status = resumed.status.unwrap();
    assert!(status.position >= 8.);
    assert_eq!(status.subtitle_text.as_deref(), Some("After"));
    let (clock, _) = status.danmaku_clock.position(Instant::now()).unwrap();
    assert!(clock >= 8. && (clock - status.position).abs() < 0.1);
    prefs.enabled = false;
    player.send(Command::Video(VideoCommand::SetInterpolation(prefs)));
    next_matching(&mut updates, |u| {
        u.status.as_ref().is_some_and(|s| s.interpolation.state == State::Off)
    });
    prefs.enabled = true;
    player.send(Command::Video(VideoCommand::SetInterpolation(prefs)));
    next_matching(&mut updates, |u| {
        u.status
            .as_ref()
            .is_some_and(|s| s.interpolation.state == State::Active)
    });
    let worker = backend.sessions.get(0).worker_id().unwrap();
    let mut options = video_options(false);
    options.output.hardware = HardwareDecode::Auto;
    let (next, mut replacement) = backend
        .start(source(), String::new(), options, "GiliGili test")
        .unwrap();
    assert_eq!(backend.sessions.get(0).worker_id(), Some(worker));
    drop(player);
    let mut original_count = 0;
    while original_count < 10 {
        let update = next_matching(&mut replacement, |_| true);
        if let Some(status) = update.status {
            assert_eq!(status.interpolation.state, State::Off);
            assert!(status.position < 2.);
        }
        if let Some(Frame::Shared(SharedFrame::CoreVideo(frame), _)) = update.frame
            && let Some(yuv) = frame.yuv()
        {
            assert!((0.0..2.).contains(&yuv.pts));
            assert!((yuv.pts * 24. - (yuv.pts * 24.).round()).abs() < 0.001);
            original_count += 1;
        }
    }
    drop(next);
    backend.wait_for_stopped_players();
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires DMA-BUF and native fence support"]
fn paused_mirror_stays_shared_and_import_failure_recovers_without_playing() {
    use media_output::{Frame, Target};
    let mut video = tempfile::Builder::new().suffix(".y4m").tempfile().unwrap();
    video.write_all(b"YUV4MPEG2 W64 H32 F24:1 Ip A1:1 C420jpeg\n").unwrap();
    for _ in 0..8 {
        video.write_all(b"FRAME\n").unwrap();
        for _ in 0..32 {
            video.write_all(&[32; 32]).unwrap();
            video.write_all(&[224; 32]).unwrap();
        }
        video.write_all(&[128; 1024]).unwrap();
    }
    let backend = MpvBackend::default();
    let mut options = video_options(true);
    let render_node = std::env::var_os("GILIGILI_TEST_RENDER_NODE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "/dev/dri/renderD128".into());
    options.target = Some(Target::DmaBuf(video_frame::linux::Target {
        render_node,
        device_uuid: [0; 16],
        vendor_id: 0,
        hdr: false,
        direct_yuv: true,
        ten_bit_yuv: true,
        opaque_fd: true,
        rgba16f: true,
        export_sync_fd: true,
    }));
    let (player, mut updates) = backend
        .start(Source::File(video.path().into()), String::new(), options, "GiliGili test")
        .unwrap();
    player.resize(128., 64., 1.);
    let shared = |updates: &mut Updates| {
        let update = next_matching(updates, |u| u.frame.is_some());
        let Some(Frame::Shared(frame, _)) = update.frame else {
            panic!("expected DMA-BUF")
        };
        assert_eq!(frame.size(), [64, 32]);
        frame
    };
    let first = shared(&mut updates);
    let capture = |frame| {
        complete(player.capture(frame), Instant::now() + Duration::from_secs(5))
            .unwrap()
            .into_bgra()
    };
    let normal = capture(first);
    assert!(normal.get_pixel(8, 8)[0] < normal.get_pixel(56, 8)[0]);
    player.send(Command::Video(VideoCommand::SetMirror(true)));
    let mirrored = next_matching(&mut updates, |update| {
        let Some(Frame::Shared(frame, _)) = &update.frame else {
            return false;
        };
        let image = capture(frame.clone());
        image.get_pixel(8, 8)[0] > image.get_pixel(56, 8)[0]
    });
    let Some(Frame::Shared(mirrored, _)) = mirrored.frame else {
        unreachable!()
    };
    assert!(matches!(mirrored, video_frame::SharedFrame::Decoded(_)));
    mirrored.reject_import(|| "test modifier mismatch".into());
    let mirrored = shared(&mut updates);
    assert!(matches!(mirrored, video_frame::SharedFrame::DmaBuf(_)));
    let processed = capture(mirrored.clone());
    assert!(processed.get_pixel(8, 8)[0] > processed.get_pixel(56, 8)[0]);
    mirrored.reject_import(|| "test import failure".into());
    let fallback = next_matching(&mut updates, |u| matches!(u.frame, Some(Frame::Pixels(_))));
    let Some(Frame::Pixels(image)) = fallback.frame else {
        unreachable!()
    };
    let image = image.into_bgra();
    assert!(image.get_pixel(8, 8)[0] > image.get_pixel(image.width() - 8, 8)[0]);
    drop(player);
    backend.wait_for_stopped_players();
}

#[cfg(target_os = "linux")]
#[test]
fn unavailable_render_node_keeps_software_decoded_video_visible() {
    use media_output::{Frame, Target};

    let backend = MpvBackend::default();
    let video = solid_video(224);
    let mut options = video_options(true);
    options.output.hardware = HardwareDecode::Auto;
    options.target = Some(Target::DmaBuf(video_frame::linux::Target {
        render_node: video.path().with_extension("missing"),
        device_uuid: [0; 16],
        vendor_id: 0,
        hdr: true,
        direct_yuv: true,
        ten_bit_yuv: true,
        opaque_fd: true,
        rgba16f: true,
        export_sync_fd: true,
    }));
    let (player, mut updates) = backend
        .start(Source::File(video.path().into()), String::new(), options, "GiliGili test")
        .unwrap();
    let update = next_matching(&mut updates, |update| update.frame.is_some());
    let Some(Frame::Pixels(pixels)) = update.frame else {
        panic!("expected pixel fallback")
    };
    let image = pixels.into_bgra();
    assert_eq!(image.dimensions(), (16, 16));
    assert!(image.get_pixel(8, 8)[0] > 200);
    drop(player);
    backend.wait_for_stopped_players();
}

#[test]
fn paused_file_switches_tracks_without_replacing_the_player() {
    check_paused_switch(".avi", include_bytes!("tests/mpeg4.avi"), 0);
    check_paused_switch(".mov", include_bytes!("tests/qtrle.mov"), 120);
}

fn check_paused_switch(suffix: &str, data: &[u8], start_ms: u64) {
    let mut file = tempfile::Builder::new().suffix(suffix).tempfile().unwrap();
    file.write_all(data).unwrap();
    let backend = MpvBackend::default();
    let mut options = video_options(true);
    options.start.position = (start_ms > 0).then(|| Duration::from_millis(start_ms));
    let (player, mut updates) = backend
        .start(Source::File(file.path().to_owned()), String::new(), options, "test")
        .unwrap();
    let paused_video = |updates: &mut Updates| {
        let mut saw_frame = false;
        let mut position = None;
        next_matching(updates, |u| {
            saw_frame |= u.frame.is_some();
            if let Some(s) = &u.status {
                assert!(matches!(s.phase, Phase::Loading | Phase::Paused));
                position = s.confirmed_position.filter(|_| {
                    s.phase == Phase::Paused && s.info.as_ref().is_some_and(|info| info.video.is_some())
                });
            }
            saw_frame && position.is_some()
        });
        position.unwrap()
    };
    let first = paused_video(&mut updates);
    let levels = player.output_gate().subscribe_levels();
    for _ in 0..2 {
        assert!(player.switch_audio_only(true));
        next_matching(&mut updates, |u| {
            u.status.as_ref().is_some_and(|s| {
                s.phase == Phase::Paused && s.info.as_ref().is_some_and(|i| i.video.is_none())
            })
        });
        complete(levels.recv(), Instant::now() + Duration::from_secs(2)).unwrap();
        assert!(player.switch_audio_only(false));
        let restored = paused_video(&mut updates);
        assert!(
            restored.abs_diff(first) < Duration::from_millis(50),
            "paused position changed from {first:?} to {restored:?}"
        );
        while levels.try_recv().is_ok() {}
        thread::sleep(Duration::from_millis(100));
        assert!(levels.is_empty());
    }
    for audio in [true, false, true, false] {
        assert!(player.switch_audio_only(audio));
    }
    next_matching(&mut updates, |u| u.frame.is_some());
    drop(player);
    backend.wait_for_stopped_players();
}

#[test]
fn playing_file_keeps_its_clock_and_output_during_track_switches() {
    let mut file = tempfile::Builder::new().suffix(".avi").tempfile().unwrap();
    file.write_all(include_bytes!("tests/mpeg4.avi")).unwrap();
    let backend = MpvBackend::default();
    let mut options = video_options(false);
    options.video.rate = 25;
    options.output.volume.level = 35;
    let (player, mut updates) = backend
        .start(Source::File(file.path().to_owned()), String::new(), options, "test")
        .unwrap();
    next_matching(&mut updates, |u| u.frame.is_some());
    for _ in 0..2 {
        assert!(player.switch_audio_only(true));
        let status = next_matching(&mut updates, |u| {
            u.status
                .as_ref()
                .is_some_and(|s| s.info.as_ref().is_some_and(|i| i.audio.is_some() && i.video.is_none()))
        })
        .status
        .unwrap();
        let audio = next_matching(&mut updates, |u| {
            assert!(u.frame.is_none());
            u.status.as_ref().is_some_and(|s| s.position > status.position)
        })
        .status
        .unwrap();
        assert_eq!(audio.speed, 0.25);
        assert_eq!(audio.volume, Some(35));
        assert!(player.switch_audio_only(false));
        next_matching(&mut updates, |u| {
            if let Some(s) = &u.status {
                assert!(s.position + 0.05 >= audio.position);
                assert_eq!(s.speed, 0.25);
                assert_eq!(s.volume, Some(35));
            }
            u.frame.is_some()
        });
    }
    drop(player);
    backend.wait_for_stopped_players();
}

#[test]
fn danmaku_clock_stays_continuous_across_speed_hold_transitions() {
    let backend = MpvBackend::default();
    let video = video();
    let audio = audio();
    let media = Source::Local(LocalMedia {
        tracks: LocalTracks::Video {
            parts: vec![(video.path().to_owned(), 0)],
            audio: Some(audio.path().to_owned()),
        },
        volume: None,
    });
    let (player, mut updates) = backend
        .start(media, String::new(), video_options(false), "test")
        .unwrap();

    let initial = next_matching(&mut updates, |u| {
        u.status
            .as_ref()
            .is_some_and(|s| s.phase == Phase::Playing && s.position >= 0.4)
    })
    .status
    .unwrap();
    let mut last = initial.danmaku_clock.position(Instant::now()).unwrap().0;
    for (speed, hold_ms) in [(3., 800), (1., 1200)] {
        player.send(Command::SetSpeed(speed));
        let start = Instant::now();
        let mut first_position = None;
        loop {
            let update = next_matching(&mut updates, |u| u.status.is_some());
            let status = update.status.unwrap();
            let now = Instant::now();
            let (position, moving) = status.danmaku_clock.position(now).unwrap();
            assert!(position >= last, "clock moved backwards from {last} to {position}");
            last = position;
            assert!(now - start < Duration::from_secs(4), "speed {speed} did not settle");
            if status.speed != speed || status.phase != Phase::Playing {
                continue;
            }
            let first = *first_position.get_or_insert(status.position);
            if moving
                && status.position > first
                && now - start >= Duration::from_millis(hold_ms)
                && (position - status.position).abs() < 0.15
            {
                break;
            }
        }
    }

    drop(player);
    backend.wait_for_stopped_players();
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a single-layer Dolby Vision HEVC clip and VideoToolbox"]
fn dolby_vision_uses_native_hdr_and_sdr_output() {
    use media_core::playback::HdrOutput;
    use media_output::{Frame, SharedFrame};
    use video_frame::macos::Transfer;

    let backend = MpvBackend::default();
    for hardware in [HardwareDecode::Auto, HardwareDecode::AutoCopy, HardwareDecode::Off] {
        let mut options = video_options(true);
        options.output.hardware = hardware;
        let source = Source::File(std::env::var_os("GILIGILI_DOVI_CLIP").unwrap().into());
        let (player, mut updates) =
            backend.start(source, String::new(), options, "GiliGili test").unwrap();
        let mut next = |expected| {
            let mut pts = None;
            next_matching(&mut updates, |update| {
                let Some(frame) = &update.frame else { return false };
                let Frame::Shared(SharedFrame::CoreVideo(frame), _) = frame else {
                    panic!("Dolby Vision fell back to software output");
                };
                let yuv = frame.yuv().unwrap();
                pts = (yuv.color.transfer == expected).then_some(yuv.pts);
                pts.is_some()
            });
            pts.unwrap()
        };
        let pts = next(Transfer::Pq);
        player.send(Command::Video(VideoCommand::SetHdrOutput(HdrOutput::Off)));
        assert_eq!(next(Transfer::Bt1886), pts);
        player.send(Command::Video(VideoCommand::SetHdrOutput(HdrOutput::Auto)));
        assert_eq!(next(Transfer::Pq), pts);
        drop(player);
        backend.wait_for_stopped_players();
    }
}

#[test]
fn paused_multipart_playback_seeks_across_cached_files_without_resuming() {
    let backend = MpvBackend::default();
    let dark = solid_video(60);
    let light = solid_video(200);
    let source = Source::Local(LocalMedia {
        tracks: LocalTracks::Video {
            parts: vec![(dark.path().to_owned(), 8_000), (light.path().to_owned(), 8_000)],
            audio: None,
        },
        volume: None,
    });
    let mut options = video_options(true);
    options.start.position = Some(Duration::from_secs(10));
    let (player, mut updates) = backend.start(source, String::new(), options, "GiliGili test").unwrap();
    let (luma, status) = first_picture(player.as_ref(), &mut updates);
    assert!(luma > 150 && status.phase == Phase::Paused);
    assert_eq!(status.confirmed_position, Some(Duration::from_secs(10)));
    player.send(Command::SeekTo { position: 2., revision: 1 });
    let mut picture = false;
    let mut positioned = false;
    let deadline = Instant::now() + Duration::from_secs(15);
    while !positioned || !picture {
        let update = complete(updates.next(), deadline).unwrap();
        if let Some(status) = update.status {
            assert!(!matches!(status.phase, Phase::Playing | Phase::Failed(_)));
            positioned |= status.phase == Phase::Paused
                && status.seek_revision == 1
                && status.confirmed_position == Some(Duration::from_secs(2));
        }
        if let Some(frame) = update.frame {
            let image = match frame {
                Frame::Pixels(image) => image,
                Frame::Shared(frame, _) => complete(player.capture(frame), deadline).unwrap(),
            };
            picture |= image.into_bgra().get_pixel(8, 8)[0] < 100;
        }
    }
    drop(player);
    backend.wait_for_stopped_players();
}

#[test]
fn prepared_worker_is_reused_for_non_zero_gain_and_consecutive_gain_changes() {
    let backend = MpvBackend::default();
    let clip = video();
    let sound = audio();
    let agent = "GiliGili test";
    let online_with_gain = |volume: Option<TrackVolume>| {
        Source::Online(Media {
            audio_key: None,
            volume,
            candidates: vec![MediaCandidate {
                url: clip.path().to_string_lossy().into_owned(),
                audio: Some(Arc::new(AudioCandidates {
                    primary: sound.path().to_string_lossy().into_owned(),
                    backups: Vec::new(),
                })),
            }],
            referer: "https://example.org/".into(),
        })
    };

    backend.prepare_video(video_options(false), agent).unwrap();
    let prepared = backend.sessions.get(0).worker_id().unwrap();

    let cases = [
        (
            Some(TrackVolume {
                measured_i: -15.,
                measured_tp: -1.,
                target_i: -18.,
                target_tp: -1.,
            }),
            true,
            -3.,
        ),
        (
            Some(TrackVolume {
                measured_i: -20.,
                measured_tp: -3.,
                target_i: -18.5,
                target_tp: -1.,
            }),
            true,
            1.5,
        ),
        (None, true, 0.),
        (
            Some(TrackVolume {
                measured_i: -13.,
                measured_tp: -1.,
                target_i: -18.,
                target_tp: -1.,
            }),
            false,
            0.,
        ),
    ];

    for (volume, balance, expected_gain) in cases {
        let mut options = video_options(false);
        options.output.volume.balance = balance;
        let (player, mut updates) = backend
            .start(online_with_gain(volume), String::new(), options, agent)
            .unwrap();
        assert_eq!(backend.sessions.get(0).worker_id(), Some(prepared));
        next_matching(&mut updates, |update| {
            update
                .status
                .as_ref()
                .is_some_and(|status| status.phase == Phase::Playing && status.position >= 0.25)
        });
        drop(player);
        assert!(complete(updates.next(), Instant::now() + Duration::from_secs(3)).is_none());
        let deadline = Instant::now() + Duration::from_secs(3);
        let applied = loop {
            if let Some(gain) = backend.sessions.get(0).take_last_gain() {
                break gain;
            }
            assert!(Instant::now() < deadline, "timed out waiting for recorded gain");
            thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(applied.unwrap(), expected_gain);
    }

    backend.wait_for_stopped_players();
    assert!(backend.sessions.get(0).worker_id().is_none());
}

#[test]
fn hidden_video_with_audio_disables_decoding_and_restores_across_pause_seek_and_suspend() {
    let backend = MpvBackend::default().with_hidden_disable_delay(Duration::from_millis(80));
    let clip = video();
    let sound = audio();
    let media = Source::Local(LocalMedia {
        tracks: LocalTracks::Video {
            parts: vec![(clip.path().to_owned(), 0)],
            audio: Some(sound.path().to_owned()),
        },
        volume: None,
    });
    let (player, mut updates) = backend
        .start(media, String::new(), video_options(false), "GiliGili test")
        .unwrap();
    next_matching(&mut updates, |u| u.frame.is_some());
    let (gate, start_position) = hide_video_and_wait(player.as_ref(), &mut updates);
    let hidden_at = Instant::now();
    let mut advanced = start_position;
    let probe_deadline = hidden_at + Duration::from_millis(180);
    while Instant::now() < probe_deadline {
        let mut next = pin!(updates.next());
        let mut cx = Context::from_waker(Waker::noop());
        if let Poll::Ready(Some(update)) = next.as_mut().poll(&mut cx) {
            assert!(update.frame.is_none());
            if let Some(status) = update.status {
                assert!(!matches!(status.phase, Phase::Failed(_)));
                assert!(status.info.as_ref().is_some_and(|info| info.video.is_some()));
                advanced = status.position;
            }
        } else {
            thread::sleep(Duration::from_millis(10));
        }
    }
    player.send(Command::SetVolume(99));
    let hidden = next_matching(&mut updates, |u| {
        assert!(u.frame.is_none());
        if let Some(status) = &u.status {
            assert!(status.info.as_ref().is_some_and(|info| info.video.is_some()));
        }
        u.status.as_ref().is_some_and(|s| s.volume == Some(99))
    });
    if let Some(status) = hidden.status {
        advanced = status.position;
    }
    assert!(
        advanced > start_position + 0.1,
        "expected audio clock to advance while hidden: {advanced} (start {start_position})"
    );

    player.send(Command::SetPaused(true));
    player.send(Command::SeekTo { position: 4., revision: 1 });
    next_matching(&mut updates, |u| {
        assert!(u.frame.is_none());
        u.status
            .as_ref()
            .is_some_and(|s| s.phase == Phase::Paused && s.seek_revision == 1)
    });
    gate.set_video_visible(true);
    let restored = next_matching(&mut updates, |u| u.frame.is_some());
    if let Some(status) = restored.status {
        assert!(status.phase == Phase::Paused);
    }

    player.send(Command::SetPaused(false));
    next_matching(&mut updates, |u| {
        u.status
            .as_ref()
            .is_some_and(|s| s.phase == Phase::Playing && s.position > 4.)
    });

    gate.set_video_visible(false);
    thread::sleep(Duration::from_millis(160));
    player.send(Command::Suspend);
    player.send(Command::SetVolume(33));
    next_matching(&mut updates, |u| u.status.as_ref().is_some_and(|s| s.volume == Some(33)));
    gate.set_video_visible(true);
    player.send(Command::Resume { paused: true });
    next_matching(&mut updates, |u| u.frame.is_some());

    drop(player);
    backend.wait_for_stopped_players();
}

#[test]
fn prepared_subtitle_lives_until_the_last_playback_handle_is_dropped() {
    let vtt = "WEBVTT\n\n00:00:00.000 --> 00:00:01.000\nGiliGili\n";
    let selected = MpvBackend::default().prepare_vtt(vtt).unwrap();
    let path = selected.path().to_owned();
    let playing = selected.clone();

    drop(selected);
    assert_eq!(std::fs::read_to_string(playing.path()).unwrap(), vtt);

    drop(playing);
    assert!(!path.try_exists().unwrap());
}
