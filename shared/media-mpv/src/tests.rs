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
    let deadline = Instant::now() + VIDEO_RESTORE_TIMEOUT;
    let mut mode = OutputMode::Video { visible: false, restoring_until: Some(deadline) };
    assert!(mode.is_video());
    assert!(!mode.is_audio_only());
    assert!(!mode.video_visible());
    assert_eq!(mode.restoring_until(), Some(deadline));

    mode.clear_restore();
    assert_eq!(mode.restoring_until(), None);
    assert!(!mode.video_visible());

    mode.reset_for_stream();
    assert!(mode.video_visible());
    assert_eq!(mode.restoring_until(), None);

    let mut audio = OutputMode::AudioOnly(AudioMeter::default());
    assert!(!audio.is_video());
    assert!(audio.is_audio_only());
    assert!(audio.video_visible());
    assert_eq!(audio.restoring_until(), None);
    audio.clear_restore();
    audio.reset_for_stream();
    assert!(audio.is_audio_only());

    let mut open: OpenPhase<'_, u32> = OpenPhase::new(true);
    assert!(open.is_awaiting_start_file());
    assert!(!open.has_pending_frame());
    assert!(!open.store_pending_frame(1));

    open.on_start_file();
    assert!(!open.is_awaiting_start_file());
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
