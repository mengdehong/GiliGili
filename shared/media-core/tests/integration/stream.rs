use std::time::Duration;

use media_core::{
    playback::{
        Phase, Status,
        stream::{
            PositionSample, RecoveryStep, Retry, RouteRecovery, StreamError, StreamEvent, StreamState,
        },
    },
    time::Instant,
};

#[test]
fn split_audio_start_waits_for_progress_before_animating_danmaku() {
    let mut stream = StreamState::new(true, true);
    stream.observe(StreamEvent::Loaded);
    stream.observe(StreamEvent::Restarted);
    assert_eq!(stream.prepare(Duration::ZERO, true, || true), Ok(true));
    let mut status = Status { speed: 1., ..Status::default() };
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let sample = |position| PositionSample {
        position: Some(position),
        seeking: Some(false),
        ..PositionSample::default()
    };

    for ms in [0, 100, 200] {
        stream.update_status(&mut status, sample(12.), at(ms));
        assert!(stream.waiting_for_progress());
        assert!(status.phase == Phase::Playing);
        assert_eq!(status.confirmed_position, Some(Duration::from_secs(12)));
        assert_eq!(status.danmaku_clock.position(at(ms + 90)), Some((12., false)));
    }
    stream.update_status(&mut status, sample(12.08), at(350));
    assert!(!stream.waiting_for_progress());
    assert_eq!(status.danmaku_clock.position(at(350)), Some((12.08, true)));
    assert_eq!(status.danmaku_clock.position(at(400)), Some((12.08 + 0.05, true)));
}

#[test]
fn starts_after_file_restart_and_first_frame_even_at_deadline() {
    let mut stream = StreamState::new(true, false);
    let before_deadline = Duration::from_secs(11);
    let deadline = Duration::from_secs(12);

    assert!(stream.waiting_for_restart());
    assert_eq!(stream.prepare(before_deadline, true, || false), Ok(false));
    stream.observe(StreamEvent::Loaded);
    assert!(stream.loaded());
    assert!(stream.waiting_for_restart());
    assert!(stream.waiting_for_playback());
    assert!(stream.waiting_for_restart());
    assert_eq!(stream.prepare(before_deadline, true, || false), Ok(false));

    stream.observe(StreamEvent::Restarted);
    assert!(!stream.waiting_for_restart());
    assert_eq!(stream.prepare(before_deadline, false, || false), Ok(false));
    assert!(!stream.should_report(true));
    assert_eq!(stream.prepare(deadline, false, || false), Err(StreamError::Timeout));
    assert_eq!(stream.prepare(deadline, true, || false), Ok(true));
    assert!(stream.should_report(true));
    assert!(!stream.should_report(false));
    stream.observe(StreamEvent::Seeking);
    assert!(!stream.waiting_for_restart());
}

#[test]
fn selects_fallback_based_on_which_stage_failed() {
    let mut stream = StreamState::new(false, true);
    assert_eq!(stream.end(true), Ok(()));
    assert_eq!(stream.retry(), Retry::NextCandidate);
    stream.observe(StreamEvent::OpenFailed);
    assert_eq!(stream.retry(), Retry::NextUrl);

    let mut stream = StreamState::new(false, true);
    stream.observe(StreamEvent::Loaded);
    stream.observe(StreamEvent::OpenFailed);
    stream.observe(StreamEvent::Restarted);
    assert_eq!(stream.end(true), Err(StreamError::Interrupted));
    assert_eq!(
        stream.prepare(Duration::ZERO, false, || false),
        Err(StreamError::MissingAudio)
    );
    assert_eq!(stream.retry(), Retry::NextCandidate);
    assert_eq!(stream.prepare(Duration::ZERO, false, || true), Ok(true));
    assert_eq!(stream.end(false), Err(StreamError::Interrupted));
    assert_eq!(stream.retry(), Retry::Stop);
}

#[test]
fn end_overrides_pause_and_uses_duration_as_final_position() {
    let mut stream = StreamState::new(false, true);
    stream.observe(StreamEvent::Loaded);
    stream.observe(StreamEvent::Restarted);
    assert_eq!(stream.prepare(Duration::ZERO, false, || true), Ok(true));

    let mut status = Status::default();
    for (ended, paused, buffering, expected) in [
        (false, false, false, Phase::Playing),
        (false, false, true, Phase::Buffering),
        (false, true, true, Phase::Paused),
        (true, true, true, Phase::Ended),
    ] {
        stream.update_status(
            &mut status,
            PositionSample {
                ended,
                paused,
                buffering,
                seeking: Some(false),
                position: Some(1.25),
                duration: 2.5,
            },
            Instant::now(),
        );
        assert!(status.phase == expected);
    }
    assert_eq!(status.confirmed_position, Some(Duration::from_millis(2500)));
    assert_eq!(status.danmaku_clock.position(Instant::now()), Some((2.5, false)));
}

#[test]
fn acknowledges_seek_and_replay_only_after_position_is_confirmed() {
    let mut stream = StreamState::new(false, true);
    stream.observe(StreamEvent::Loaded);
    stream.observe(StreamEvent::Restarted);
    assert_eq!(stream.prepare(Duration::ZERO, false, || true), Ok(true));
    let mut status = Status { speed: 1., ..Status::default() };
    let now = Instant::now();
    let at = |position, seeking| PositionSample {
        position: Some(position),
        seeking,
        ..PositionSample::default()
    };

    stream.update_status(&mut status, at(29.5, Some(false)), now);
    assert_eq!(
        status.danmaku_clock.position(now + Duration::from_millis(10)),
        Some((29.51, true))
    );

    stream.begin_seek(30., 7, now);
    stream.update_status(&mut status, at(29.5, Some(false)), now);
    assert_eq!(status.seek_revision, 0);
    assert_eq!(status.confirmed_position, None);
    assert_eq!(status.danmaku_clock.position(now), None);

    stream.observe(StreamEvent::Seeking);
    stream.update_status(&mut status, at(30., Some(false)), now);
    assert_eq!(status.confirmed_position, None);
    stream.observe(StreamEvent::Restarted);
    assert!(stream.should_report(false));
    stream.update_status(&mut status, at(30.2505, Some(false)), now);
    assert_eq!(status.seek_revision, 7);
    assert_eq!(status.confirmed_position, Some(Duration::from_millis(30250)));
    assert_eq!(status.danmaku_clock.position(now), Some((30.2505, true)));

    stream.begin_seek(0., 8, now);
    stream.update_status(&mut status, at(0., Some(false)), now);
    assert_eq!(status.seek_revision, 7);
    stream.observe(StreamEvent::Seeking);
    stream.observe(StreamEvent::Restarted);
    stream.update_status(&mut status, at(0., None), now);
    assert_eq!(status.seek_revision, 7);
    assert_eq!(status.confirmed_position, None);
    stream.update_status(&mut status, at(0., Some(false)), now);
    assert_eq!(status.seek_revision, 8);
    assert_eq!(status.confirmed_position, Some(Duration::ZERO));
}

#[test]
fn stalled_stream_retries_once_until_playback_advances() {
    let mut stream = StreamState::new(true, true);
    let start = Instant::now();
    let at = |seconds| start + Duration::from_secs(seconds);
    let position = Duration::from_secs(23);
    let mut status = Status {
        phase: Phase::Playing,
        confirmed_position: Some(position),
        ..Status::default()
    };
    assert_eq!(stream.stalled_position(&status, at(0), None), Ok(None));
    status.confirmed_position = None;
    assert_eq!(
        stream.stalled_position(&status, start + Duration::from_millis(3999), None),
        Ok(None)
    );
    assert_eq!(
        stream.stalled_position(&status, start + Duration::from_millis(4000), None),
        Ok(Some(position))
    );
    stream.reopen(true);
    status.phase = Phase::Buffering;
    assert_eq!(stream.stalled_position(&status, at(10), None), Ok(None));
    assert_eq!(stream.stalled_position(&status, at(15), None), Ok(None));
    assert_eq!(stream.stalled_position(&status, at(22), None), Err(StreamError::Timeout));

    status.phase = Phase::Playing;
    status.confirmed_position = Some(Duration::from_secs(25));
    assert_eq!(stream.stalled_position(&status, at(23), None), Ok(None));
    status.phase = Phase::Buffering;
    assert_eq!(stream.stalled_position(&status, at(28), None), Ok(status.confirmed_position));
}

#[test]
fn a_speculative_position_does_not_cancel_paused_seek_recovery() {
    let mut stream = StreamState::new(false, true);
    stream.observe(StreamEvent::Loaded);
    stream.observe(StreamEvent::Restarted);
    assert_eq!(stream.prepare(Duration::ZERO, false, || true), Ok(true));
    let now = Instant::now();
    let mut status = Status::default();
    stream.begin_seek(20., 2, now);
    stream.update_status(
        &mut status,
        PositionSample {
            paused: true,
            position: Some(20.),
            seeking: Some(false),
            ..Default::default()
        },
        now,
    );
    assert_eq!(status.seek_revision, 0);
    assert_eq!(status.confirmed_position, None);
    stream.observe(StreamEvent::Seeking);
    assert_eq!(
        stream.stalled_position(&status, now + Duration::from_secs(4), None),
        Ok(Some(Duration::from_secs(20)))
    );
}

#[test]
fn only_an_outstanding_seek_allows_recovery_while_paused() {
    let mut stream = StreamState::new(true, true);
    let start = Instant::now();
    let at = |seconds| start + Duration::from_secs(seconds);
    let status = Status { phase: Phase::Paused, ..Status::default() };
    assert_eq!(stream.stalled_position(&status, at(0), None), Ok(None));
    assert_eq!(stream.stalled_position(&status, at(20), None), Ok(None));
    stream.begin_seek(30., 1, at(21));
    assert_eq!(stream.stalled_position(&status, at(21), None), Ok(None));
    stream.begin_seek(12., 2, at(25));
    assert_eq!(stream.stalled_position(&status, at(25), None), Ok(None));
    assert_eq!(stream.stalled_position(&status, at(26), None), Ok(None));
    assert_eq!(
        stream.stalled_position(&status, at(25) + Duration::from_millis(4000), None),
        Ok(Some(Duration::from_secs(12)))
    );
}

#[test]
fn playing_without_forward_progress_triggers_recovery_despite_timestamp_jitter() {
    let mut stream = StreamState::new(true, true);
    let start = Instant::now();
    let mut status = Status { phase: Phase::Playing, ..Status::default() };
    for (elapsed, position) in [(0, 5000), (1000, 4990), (2000, 5000)] {
        status.confirmed_position = Some(Duration::from_millis(position));
        assert_eq!(
            stream.stalled_position(&status, start + Duration::from_millis(elapsed), None),
            Ok(None)
        );
    }
    assert_eq!(
        stream.stalled_position(&status, start + Duration::from_millis(4000), None),
        Ok(Some(Duration::from_secs(5)))
    );
}

#[test]
fn reopening_a_seek_keeps_the_last_target_and_original_deadline() {
    let mut stream = StreamState::new(true, true);
    let status = Status::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    stream.begin_seek(42., 3, start);
    assert_eq!(stream.stalled_position(&status, start, None), Ok(None));
    assert_eq!(stream.reopen(true), Some(Duration::from_secs(42)));
    assert_eq!(stream.stalled_position(&status, at(3999), None), Ok(None));
    assert_eq!(
        stream.stalled_position(&status, at(4000), None),
        Ok(Some(Duration::from_secs(42)))
    );
    stream.reopen(true);
    assert_eq!(stream.stalled_position(&status, at(4001), None), Ok(None));
    assert_eq!(stream.stalled_position(&status, at(8000), None), Ok(None));
    assert_eq!(stream.seek_deadline(), Some(at(16000)));
    assert_eq!(stream.stalled_position(&status, at(16000), None), Err(StreamError::Timeout));
}

#[test]
fn route_refresh_and_quality_fallback_share_one_deadline() {
    let now = Instant::now();
    let mut recovery = RouteRecovery::default();
    assert_eq!(recovery.advance(now), Some(RecoveryStep::Refresh));
    let deadline = recovery.deadline().unwrap();
    assert_eq!(deadline.duration_since(now), Duration::from_secs(8));
    assert_eq!(
        recovery.advance(now + Duration::from_secs(3)),
        Some(RecoveryStep::LowerQuality)
    );
    assert_eq!(recovery.deadline(), Some(deadline));
    assert_eq!(recovery.advance(now + Duration::from_secs(4)), None);
    assert_eq!(recovery.advance(deadline), None);

    let mut late = RouteRecovery::default();
    assert_eq!(late.advance(now), Some(RecoveryStep::Refresh));
    assert_eq!(late.advance(deadline), None);
}

#[test]
fn only_stable_playback_rearms_route_refresh() {
    let now = Instant::now();
    let at = |seconds| now + Duration::from_secs(seconds);
    let mut recovery = RouteRecovery::default();
    let sample = |phase, seconds| Status {
        phase,
        confirmed_position: Some(Duration::from_secs(seconds)),
        ..Status::default()
    };
    assert_eq!(recovery.advance(now), Some(RecoveryStep::Refresh));
    recovery.observe(&sample(Phase::Playing, 120), at(1));
    recovery.observe(&sample(Phase::Paused, 121), at(2));
    recovery.observe(&sample(Phase::Playing, 121), at(300));
    recovery.observe(&sample(Phase::Playing, 121), at(316));
    assert_eq!(recovery.advance(at(316)), None);
    recovery.observe(&sample(Phase::Buffering, 121), at(317));
    recovery.observe(&sample(Phase::Playing, 121), at(318));
    recovery.observe(&sample(Phase::Playing, 135), at(332));
    assert_eq!(recovery.advance(at(332)), None);
    recovery.observe(&sample(Phase::Playing, 136), at(333));
    assert_eq!(recovery.advance(at(333)), Some(RecoveryStep::Refresh));
}

#[test]
fn begin_seek_clears_previous_restarted_state_without_begin_poll() {
    let mut stream = StreamState::new(false, true);
    stream.observe(StreamEvent::Loaded);
    stream.observe(StreamEvent::Restarted);
    assert_eq!(stream.prepare(Duration::ZERO, false, || true), Ok(true));

    let now = Instant::now();
    stream.begin_seek(10., 1, now);
    stream.observe(StreamEvent::Seeking);
    stream.observe(StreamEvent::Restarted);
    assert!(stream.should_report(false));

    stream.begin_seek(25., 2, now + Duration::from_millis(50));
    assert!(!stream.should_report(false));
    let mut status = Status::default();
    stream.update_status(
        &mut status,
        PositionSample {
            position: Some(25.),
            seeking: Some(false),
            ..PositionSample::default()
        },
        now + Duration::from_millis(60),
    );
    assert_eq!(status.seek_revision, 0);
    assert_eq!(status.confirmed_position, None);
}

#[test]
fn reopen_resets_initial_progress_and_ignores_restarted_before_loaded() {
    let mut stream = StreamState::new(true, true);
    stream.observe(StreamEvent::Restarted);
    assert!(stream.waiting_for_restart());
    assert_eq!(stream.prepare(Duration::ZERO, true, || true), Ok(false));

    stream.observe(StreamEvent::Loaded);
    stream.observe(StreamEvent::Restarted);
    assert_eq!(stream.prepare(Duration::ZERO, true, || true), Ok(true));
    assert!(stream.waiting_for_progress());

    assert_eq!(stream.reopen(true), None);
    assert!(!stream.waiting_for_progress());
    assert!(stream.waiting_for_restart());
    assert!(!stream.ready());
}

#[test]
fn suspend_pauses_stall_watch_without_discarding_retried_anchor() {
    let mut stream = StreamState::new(true, true);
    let start = Instant::now();
    let at = |seconds| start + Duration::from_secs(seconds);
    let mut status = Status {
        phase: Phase::Playing,
        confirmed_position: Some(Duration::from_secs(10)),
        ..Status::default()
    };

    assert_eq!(stream.stalled_position(&status, at(0), None), Ok(None));
    status.confirmed_position = None;
    assert_eq!(
        stream.stalled_position(&status, at(4), None),
        Ok(Some(Duration::from_secs(10)))
    );

    stream.suspend();
    assert_eq!(stream.stalled_position(&status, at(20), None), Ok(None));
    assert_eq!(stream.stalled_position(&status, at(31), None), Ok(None));
    assert_eq!(stream.stalled_position(&status, at(32), None), Err(StreamError::Timeout));
}

#[test]
fn seek_interrupting_seek_ignores_stale_restart_and_confirms_latest_revision() {
    let mut stream = StreamState::new(false, true);
    stream.observe(StreamEvent::Loaded);
    stream.observe(StreamEvent::Restarted);
    assert_eq!(stream.prepare(Duration::ZERO, false, || true), Ok(true));

    let now = Instant::now();
    let mut status = Status { speed: 1., ..Status::default() };
    let sample = |position, seeking| PositionSample {
        position: Some(position),
        seeking,
        ..PositionSample::default()
    };

    stream.begin_seek(10., 1, now);
    stream.observe(StreamEvent::Seeking);

    stream.begin_seek(50., 2, now + Duration::from_millis(40));
    stream.observe(StreamEvent::Restarted);
    stream.update_status(&mut status, sample(10.0, Some(false)), now + Duration::from_millis(50));
    assert_eq!(status.seek_revision, 0);
    assert_eq!(status.confirmed_position, None);
    assert!(stream.awaiting_seek());

    stream.observe(StreamEvent::Seeking);
    stream.observe(StreamEvent::Restarted);
    assert!(stream.should_report(false));
    stream.update_status(&mut status, sample(50.4, Some(false)), now + Duration::from_millis(80));
    assert_eq!(status.seek_revision, 2);
    assert_eq!(status.confirmed_position, Some(Duration::from_millis(50400)));
    assert!(!stream.awaiting_seek());
}

#[test]
fn reopen_and_delayed_first_frame_or_seeking_flag_preserve_restarted_seek() {
    let mut stream = StreamState::new(true, true);
    let now = Instant::now();
    let mut status = Status { speed: 1., ..Status::default() };
    let sample = |position, seeking| PositionSample { position, seeking, ..PositionSample::default() };

    stream.begin_seek(30., 4, now);
    assert_eq!(stream.reopen(true), Some(Duration::from_secs(30)));
    stream.observe(StreamEvent::Loaded);
    stream.observe(StreamEvent::Restarted);
    assert_eq!(stream.prepare(Duration::from_millis(50), false, || true), Ok(false));
    assert!(!stream.ready());

    assert_eq!(stream.prepare(Duration::from_millis(120), true, || true), Ok(true));
    assert!(stream.should_report(false));
    stream.update_status(
        &mut status,
        sample(Some(30.35), Some(false)),
        now + Duration::from_millis(120),
    );
    assert_eq!(status.seek_revision, 4);
    assert_eq!(status.confirmed_position, Some(Duration::from_millis(30350)));
    assert!(!stream.awaiting_seek());

    stream.begin_seek(80., 5, now + Duration::from_millis(200));
    stream.observe(StreamEvent::Seeking);
    stream.observe(StreamEvent::Restarted);
    stream.update_status(&mut status, sample(Some(30.4), Some(true)), now + Duration::from_millis(220));
    assert_eq!(status.seek_revision, 4);
    assert_eq!(status.confirmed_position, None);
    assert!(stream.should_report(false));

    stream.update_status(&mut status, sample(None, Some(false)), now + Duration::from_millis(240));
    assert_eq!(status.seek_revision, 4);
    assert_eq!(status.confirmed_position, None);

    stream.update_status(&mut status, sample(Some(80.6), Some(false)), now + Duration::from_millis(260));
    assert_eq!(status.seek_revision, 5);
    assert_eq!(status.confirmed_position, Some(Duration::from_millis(80600)));
    assert!(!stream.awaiting_seek());
    assert!(!stream.should_report(false));
}

#[test]
fn rapid_seek_burst_across_states_and_reopen_recovers_latest_revision() {
    let mut stream = StreamState::new(true, true);
    let base = Instant::now();
    let mut status = Status { speed: 1., ..Status::default() };

    for rev in 1..=10u64 {
        let now = base + Duration::from_millis(rev * 30);
        stream.begin_seek(rev as f64 * 12., rev, now);
        match rev % 3 {
            0 => {
                assert_eq!(stream.reopen(true), Some(Duration::from_secs(rev * 12)));
                stream.observe(StreamEvent::Loaded);
            }
            1 => {
                stream.observe(StreamEvent::Seeking);
            }
            _ => {
                stream.observe(StreamEvent::Seeking);
                stream.observe(StreamEvent::Restarted);
            }
        }
    }

    assert_eq!(stream.reopen(true), Some(Duration::from_secs(120)));
    stream.observe(StreamEvent::Loaded);
    stream.observe(StreamEvent::Restarted);
    assert_eq!(stream.prepare(Duration::from_millis(50), true, || true), Ok(true));
    let done = base + Duration::from_millis(400);
    stream.update_status(
        &mut status,
        PositionSample {
            position: Some(120.4),
            seeking: Some(false),
            ..PositionSample::default()
        },
        done,
    );
    assert_eq!(status.seek_revision, 10);
    assert_eq!(status.confirmed_position, Some(Duration::from_millis(120400)));
    assert!(!stream.awaiting_seek());
    assert_eq!(
        stream.stalled_position(&status, done + Duration::from_secs(1), None),
        Ok(None)
    );
}

mod property_tests {
    use std::time::Duration;

    use media_core::{
        playback::{
            Phase, Status,
            stream::{
                PositionSample, RecoveryStep, Retry, RouteRecovery, START_TIMEOUT, StreamError,
                StreamEvent, StreamState, VOD_TIMEOUT,
            },
        },
        time::Instant,
    };
    use proptest::prelude::*;

    #[derive(Clone, Copy, Debug)]
    enum EventChoice {
        Loaded,
        Seeking,
        Restarted,
        OpenFailed,
    }

    impl EventChoice {
        fn into_event(self) -> StreamEvent {
            match self {
                Self::Loaded => StreamEvent::Loaded,
                Self::Seeking => StreamEvent::Seeking,
                Self::Restarted => StreamEvent::Restarted,
                Self::OpenFailed => StreamEvent::OpenFailed,
            }
        }
    }

    #[derive(Clone, Debug)]
    enum StreamOp {
        Observe(EventChoice),
        Prepare {
            elapsed_ms: u64,
            frame_available: bool,
            audio_available: bool,
        },
        BeginSeek {
            pos_ms: u64,
            dt_ms: u64,
        },
        UpdateStatus {
            ended: bool,
            paused: bool,
            buffering: bool,
            seeking: Option<bool>,
            position_ms: Option<u64>,
            duration_ms: u64,
            speed_centis: u16,
            dt_ms: u64,
        },
        Reopen {
            audio_required: bool,
        },
        Suspend,
        SetFrameRequired(bool),
        PollStall {
            dt_ms: u64,
            start_ms: Option<u64>,
        },
        End {
            stopped: bool,
        },
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum ModelLifecycle {
        Opening,
        Loaded { playback_ready: bool },
        Ready { playback_ready: bool },
        Unavailable,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum ModelSeek {
        Idle,
        Queued { position: f64, revision: u64 },
        Seeking { position: f64, revision: u64 },
        Restarted { position: f64, revision: u64 },
    }

    fn event_strategy() -> impl Strategy<Value = EventChoice> {
        prop_oneof![
            Just(EventChoice::Loaded),
            Just(EventChoice::Seeking),
            Just(EventChoice::Restarted),
            Just(EventChoice::OpenFailed),
        ]
    }

    fn stream_op_strategy() -> impl Strategy<Value = StreamOp> {
        prop_oneof![
            event_strategy().prop_map(StreamOp::Observe),
            (0u64..=15_000, any::<bool>(), any::<bool>()).prop_map(
                |(elapsed_ms, frame_available, audio_available)| StreamOp::Prepare {
                    elapsed_ms,
                    frame_available,
                    audio_available,
                },
            ),
            (0u64..=120_000, 0u64..=5_000)
                .prop_map(|(pos_ms, dt_ms)| StreamOp::BeginSeek { pos_ms, dt_ms }),
            (
                any::<bool>(),
                any::<bool>(),
                any::<bool>(),
                prop_oneof![Just(None), Just(Some(false)), Just(Some(true))],
                prop::option::of(0u64..=120_000),
                0u64..=120_000,
                50u16..=200,
                0u64..=2_000,
            )
                .prop_map(
                    |(
                        ended,
                        paused,
                        buffering,
                        seeking,
                        position_ms,
                        duration_ms,
                        speed_centis,
                        dt_ms,
                    )| {
                        StreamOp::UpdateStatus {
                            ended,
                            paused,
                            buffering,
                            seeking,
                            position_ms,
                            duration_ms,
                            speed_centis,
                            dt_ms,
                        }
                    },
                ),
            any::<bool>().prop_map(|audio_required| StreamOp::Reopen { audio_required }),
            Just(StreamOp::Suspend),
            any::<bool>().prop_map(StreamOp::SetFrameRequired),
            (0u64..=14_000, prop::option::of(0u64..=60_000))
                .prop_map(|(dt_ms, start_ms)| { StreamOp::PollStall { dt_ms, start_ms } }),
            any::<bool>().prop_map(|stopped| StreamOp::End { stopped }),
        ]
    }

    #[derive(Clone, Copy, Debug)]
    enum PhaseChoice {
        Loading,
        Playing,
        Paused,
        Buffering,
        Ended,
        Failed,
    }

    impl PhaseChoice {
        fn into_phase(self) -> Phase {
            match self {
                Self::Loading => Phase::Loading,
                Self::Playing => Phase::Playing,
                Self::Paused => Phase::Paused,
                Self::Buffering => Phase::Buffering,
                Self::Ended => Phase::Ended,
                Self::Failed => Phase::Failed("err".into()),
            }
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum RecoveryOp {
        Advance {
            dt_ms: u64,
        },
        Observe {
            dt_ms: u64,
            phase: PhaseChoice,
            confirmed_ms: Option<u64>,
        },
    }

    fn recovery_op_strategy() -> impl Strategy<Value = RecoveryOp> {
        let phase = prop_oneof![
            3 => Just(PhaseChoice::Playing),
            1 => Just(PhaseChoice::Paused),
            1 => Just(PhaseChoice::Buffering),
            1 => Just(PhaseChoice::Ended),
            1 => Just(PhaseChoice::Loading),
            1 => Just(PhaseChoice::Failed),
        ];
        prop_oneof![
            (0u64..=12_000).prop_map(|dt_ms| RecoveryOp::Advance { dt_ms }),
            (0u64..=20_000, phase, prop::option::of(0u64..=300_000)).prop_map(
                |(dt_ms, phase, confirmed_ms)| RecoveryOp::Observe { dt_ms, phase, confirmed_ms },
            ),
        ]
    }

    fn assert_stream_invariants(
        stream: &StreamState,
        lifecycle: ModelLifecycle,
        seek: ModelSeek,
        status: &Status,
        max_rev: u64,
        last_rev: u64,
        now: Instant,
    ) -> Result<(), TestCaseError> {
        let expected_loaded =
            matches!(lifecycle, ModelLifecycle::Loaded { .. } | ModelLifecycle::Ready { .. });
        let expected_ready = matches!(lifecycle, ModelLifecycle::Ready { .. });
        let expected_waiting_playback = matches!(lifecycle, ModelLifecycle::Loaded { .. });
        let expected_waiting_restart = match lifecycle {
            ModelLifecycle::Opening | ModelLifecycle::Unavailable => true,
            ModelLifecycle::Loaded { playback_ready } => !playback_ready,
            ModelLifecycle::Ready { .. } => false,
        };
        let expected_retry = match lifecycle {
            ModelLifecycle::Opening | ModelLifecycle::Loaded { .. } => Retry::NextCandidate,
            ModelLifecycle::Unavailable => Retry::NextUrl,
            ModelLifecycle::Ready { .. } => Retry::Stop,
        };
        let expected_awaiting_seek = !matches!(seek, ModelSeek::Idle);

        prop_assert_eq!(stream.loaded(), expected_loaded);
        prop_assert_eq!(stream.ready(), expected_ready);
        prop_assert_eq!(stream.waiting_for_playback(), expected_waiting_playback);
        prop_assert_eq!(stream.waiting_for_restart(), expected_waiting_restart);
        prop_assert_eq!(stream.retry(), expected_retry);
        prop_assert_eq!(stream.awaiting_seek(), expected_awaiting_seek);

        if stream.ready() {
            prop_assert!(stream.loaded());
            prop_assert!(!stream.waiting_for_playback());
            prop_assert!(!stream.waiting_for_restart());
        }
        prop_assert_eq!(stream.retry() == Retry::Stop, stream.ready());
        prop_assert_eq!(stream.end(true).is_ok(), !stream.loaded());
        prop_assert_eq!(stream.end(false), Err(StreamError::Interrupted));
        if stream.waiting_for_progress() {
            prop_assert!(stream.ready());
        }
        if stream.seek_deadline().is_some() {
            prop_assert!(stream.awaiting_seek());
        }
        prop_assert_eq!(stream.should_report(true), stream.ready());
        let expected_unperiodic = stream.ready() && matches!(seek, ModelSeek::Restarted { .. });
        prop_assert_eq!(stream.should_report(false), expected_unperiodic);
        if stream.should_report(false) {
            prop_assert!(stream.ready() && stream.awaiting_seek());
        }
        prop_assert!(status.seek_revision >= last_rev);
        prop_assert!(status.seek_revision <= max_rev);
        let _ = now;
        Ok(())
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 128,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn stream_state_stateful_model_preserves_invariants(
            mut frame_required in any::<bool>(),
            mut audio_required in any::<bool>(),
            ops in prop::collection::vec(stream_op_strategy(), 1..=40),
        ) {
            let mut stream = StreamState::new(frame_required, audio_required);
            let mut lifecycle = ModelLifecycle::Opening;
            let mut seek = ModelSeek::Idle;
            let mut status = Status { speed: 1., ..Status::default() };
            let mut now = Instant::now();
            let mut next_rev = 0u64;
            let mut last_rev = 0u64;

            assert_stream_invariants(&stream, lifecycle, seek, &status, next_rev, last_rev, now)?;

            for op in ops {
                match op {
                    StreamOp::Observe(event) => {
                        stream.observe(event.into_event());
                        match event {
                            EventChoice::Loaded => {
                                lifecycle = match lifecycle {
                                    ModelLifecycle::Opening | ModelLifecycle::Unavailable => {
                                        ModelLifecycle::Loaded { playback_ready: false }
                                    }
                                    ModelLifecycle::Loaded { playback_ready }
                                    | ModelLifecycle::Ready { playback_ready } => {
                                        ModelLifecycle::Loaded { playback_ready }
                                    }
                                };
                            }
                            EventChoice::Seeking => {
                                match &mut lifecycle {
                                    ModelLifecycle::Loaded { playback_ready }
                                    | ModelLifecycle::Ready { playback_ready } => {
                                        *playback_ready = false;
                                    }
                                    ModelLifecycle::Opening | ModelLifecycle::Unavailable => {}
                                }
                                match seek {
                                    ModelSeek::Idle => {}
                                    ModelSeek::Queued { position, revision }
                                    | ModelSeek::Seeking { position, revision }
                                    | ModelSeek::Restarted { position, revision } => {
                                        seek = ModelSeek::Seeking { position, revision };
                                    }
                                }
                            }
                            EventChoice::Restarted => {
                                match &mut lifecycle {
                                    ModelLifecycle::Loaded { playback_ready }
                                    | ModelLifecycle::Ready { playback_ready } => {
                                        *playback_ready = true;
                                    }
                                    ModelLifecycle::Opening | ModelLifecycle::Unavailable => {}
                                }
                                match seek {
                                    ModelSeek::Idle | ModelSeek::Queued { .. } => {}
                                    ModelSeek::Seeking { position, revision }
                                    | ModelSeek::Restarted { position, revision } => {
                                        seek = ModelSeek::Restarted { position, revision };
                                    }
                                }
                            }
                            EventChoice::OpenFailed => {
                                if lifecycle == ModelLifecycle::Opening {
                                    lifecycle = ModelLifecycle::Unavailable;
                                }
                            }
                        }
                    }
                    StreamOp::Prepare { elapsed_ms, frame_available, audio_available } => {
                        let elapsed = Duration::from_millis(elapsed_ms);
                        let res = stream.prepare(elapsed, frame_available, || audio_available);
                        match lifecycle {
                            ModelLifecycle::Loaded { playback_ready: true }
                                if !frame_required || frame_available =>
                            {
                                if audio_required && !audio_available {
                                    prop_assert_eq!(res, Err(StreamError::MissingAudio));
                                } else {
                                    prop_assert_eq!(res, Ok(true));
                                    lifecycle = ModelLifecycle::Ready { playback_ready: true };
                                }
                            }
                            ModelLifecycle::Ready { .. } => {
                                prop_assert_eq!(res, Ok(false));
                            }
                            ModelLifecycle::Opening
                            | ModelLifecycle::Loaded { .. }
                            | ModelLifecycle::Unavailable => {
                                if elapsed >= START_TIMEOUT {
                                    prop_assert_eq!(res, Err(StreamError::Timeout));
                                } else {
                                    prop_assert_eq!(res, Ok(false));
                                }
                            }
                        }
                    }
                    StreamOp::BeginSeek { pos_ms, dt_ms } => {
                        now += Duration::from_millis(dt_ms);
                        next_rev += 1;
                        let pos = pos_ms as f64 / 1000.0;
                        stream.begin_seek(pos, next_rev, now);
                        seek = ModelSeek::Queued { position: pos, revision: next_rev };
                        prop_assert!(stream.awaiting_seek());
                        prop_assert_eq!(stream.seek_deadline(), Some(now + VOD_TIMEOUT));
                        prop_assert!(!stream.waiting_for_progress());
                    }
                    StreamOp::UpdateStatus {
                        ended,
                        paused,
                        buffering,
                        seeking,
                        position_ms,
                        duration_ms,
                        speed_centis,
                        dt_ms,
                    } => {
                        now += Duration::from_millis(dt_ms);
                        status.speed = f64::from(speed_centis) / 100.0;
                        let duration = duration_ms as f64 / 1000.0;
                        let position = position_ms.map(|ms| ms as f64 / 1000.0);
                        stream.update_status(
                            &mut status,
                            PositionSample {
                                ended,
                                paused,
                                buffering,
                                seeking,
                                position,
                                duration,
                            },
                            now,
                        );
                        let expected_phase = if ended {
                            Phase::Ended
                        } else if paused {
                            Phase::Paused
                        } else if buffering {
                            Phase::Buffering
                        } else {
                            Phase::Playing
                        };
                        prop_assert!(status.phase == expected_phase);

                        let effective_pos = if ended && duration > 0.0 {
                            Some(duration)
                        } else {
                            position
                        };
                        let playback_ready = match lifecycle {
                            ModelLifecycle::Loaded { playback_ready }
                            | ModelLifecycle::Ready { playback_ready } => playback_ready,
                            ModelLifecycle::Opening | ModelLifecycle::Unavailable => false,
                        };
                        let ready = playback_ready && seeking == Some(false);
                        if ready && effective_pos.is_some() {
                            match seek {
                                ModelSeek::Restarted { revision, .. } => {
                                    last_rev = revision;
                                    seek = ModelSeek::Idle;
                                }
                                ModelSeek::Seeking { position: target, revision }
                                    if (status.position - target).abs() < 0.15 =>
                                {
                                    last_rev = revision;
                                    seek = ModelSeek::Idle;
                                }
                                ModelSeek::Idle
                                | ModelSeek::Queued { .. }
                                | ModelSeek::Seeking { .. } => {}
                            }
                        }
                        prop_assert_eq!(status.seek_revision, last_rev);
                        if stream.awaiting_seek() {
                            prop_assert_eq!(status.confirmed_position, None);
                            prop_assert_eq!(status.danmaku_clock.position(now), None);
                        } else if ready && effective_pos.is_some() {
                            prop_assert!(status.confirmed_position.is_some());
                        } else {
                            prop_assert_eq!(status.confirmed_position, None);
                            prop_assert_eq!(status.danmaku_clock.position(now), None);
                        }
                    }
                    StreamOp::Reopen { audio_required: next_audio } => {
                        let expected_target = match seek {
                            ModelSeek::Idle => None,
                            ModelSeek::Queued { position, revision }
                            | ModelSeek::Seeking { position, revision }
                            | ModelSeek::Restarted { position, revision } => {
                                seek = ModelSeek::Seeking { position, revision };
                                Duration::try_from_secs_f64(position).ok()
                            }
                        };
                        let before_awaiting = stream.awaiting_seek();
                        let actual = stream.reopen(next_audio);
                        audio_required = next_audio;
                        lifecycle = ModelLifecycle::Opening;
                        prop_assert_eq!(actual, expected_target);
                        prop_assert_eq!(stream.awaiting_seek(), before_awaiting);
                    }
                    StreamOp::Suspend => {
                        stream.suspend();
                    }
                    StreamOp::SetFrameRequired(required) => {
                        frame_required = required;
                        stream.set_frame_required(required);
                    }
                    StreamOp::PollStall { dt_ms, start_ms } => {
                        now += Duration::from_millis(dt_ms);
                        let start = start_ms.map(Duration::from_millis);
                        let result = stream.stalled_position(&status, now, start);
                        if !stream.awaiting_seek()
                            && matches!(status.phase, Phase::Paused | Phase::Ended | Phase::Failed(_))
                        {
                            prop_assert_eq!(result, Ok(None));
                        }
                    }
                    StreamOp::End { stopped } => {
                        let expected = if stopped && !stream.loaded() {
                            Ok(())
                        } else {
                            Err(StreamError::Interrupted)
                        };
                        prop_assert_eq!(stream.end(stopped), expected);
                    }
                }

                assert_stream_invariants(&stream, lifecycle, seek, &status, next_rev, last_rev, now)?;
            }
        }

        #[test]
        fn route_recovery_stateful_model_matches_reference(
            ops in prop::collection::vec(recovery_op_strategy(), 1..=40),
        ) {
            let mut recovery = RouteRecovery::default();
            let mut attempt: Option<(RecoveryStep, Instant)> = None;
            let mut playing: Option<(Instant, Duration)> = None;
            let mut now = Instant::now();

            for op in ops {
                match op {
                    RecoveryOp::Advance { dt_ms } => {
                        now += Duration::from_millis(dt_ms);
                        let actual = recovery.advance(now);
                        let expected = match attempt {
                            None => {
                                attempt = Some((RecoveryStep::Refresh, now + VOD_TIMEOUT * 2));
                                playing = None;
                                Some(RecoveryStep::Refresh)
                            }
                            Some((RecoveryStep::Refresh, deadline)) if now < deadline => {
                                attempt = Some((RecoveryStep::LowerQuality, deadline));
                                playing = None;
                                Some(RecoveryStep::LowerQuality)
                            }
                            _ => None,
                        };
                        prop_assert_eq!(actual, expected);
                    }
                    RecoveryOp::Observe { dt_ms, phase, confirmed_ms } => {
                        now += Duration::from_millis(dt_ms);
                        let status = Status {
                            phase: phase.into_phase(),
                            confirmed_position: confirmed_ms.map(Duration::from_millis),
                            ..Status::default()
                        };
                        recovery.observe(&status, now);
                        if attempt.is_some() {
                            if let Some(pos) = status.confirmed_position.filter(|_| status.phase == Phase::Playing) {
                                let (since, start) = *playing.get_or_insert((now, pos));
                                if now.saturating_duration_since(since) >= Duration::from_secs(15)
                                    && pos > start
                                {
                                    attempt = None;
                                    playing = None;
                                }
                            } else {
                                playing = None;
                            }
                        }
                    }
                }
                prop_assert_eq!(recovery.deadline(), attempt.map(|(_, d)| d));
            }
        }
    }
}
