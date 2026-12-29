use media_core::subtitles::{Cue, TextFormat, Transcript, TranscriptFormat, render};
use std::time::Duration;

use media_core::playback::{Direction, SubtitleDelay, SubtitlePolicy};

#[test]
fn subtitle_delay_maps_cues_in_both_directions_and_stops_at_the_limits() {
    let zero = SubtitleDelay::default();
    let later = zero.step(Direction::Forward);
    let earlier = zero.step(Direction::Backward);
    let start = Duration::from_millis(100);
    assert_eq!(later.playback_time(Duration::ZERO), start);
    assert_eq!(later.subtitle_time(start), Some(Duration::ZERO));
    assert_eq!(later.subtitle_time(Duration::ZERO), None);
    assert_eq!(earlier.playback_time(Duration::from_millis(50)), Duration::ZERO);
    assert_eq!(earlier.subtitle_time(Duration::ZERO), Some(start));
    assert_eq!(earlier.step(Direction::Forward), zero);
    for (direction, limit) in [(Direction::Backward, -10.), (Direction::Forward, 10.)] {
        let delay = (0..110).fold(zero, |delay, _| delay.step(direction));
        assert_eq!(delay.seconds(), limit);
    }
}

#[test]
fn default_policy_selects_against_the_available_tracks_and_volume() {
    assert_eq!(SubtitlePolicy::Off.select([false, true], true), None);
    assert_eq!(SubtitlePolicy::PreferManual.select([true, false], false), Some(1));
    assert_eq!(SubtitlePolicy::PreferManual.select([true, true], false), Some(0));
    assert_eq!(SubtitlePolicy::SkipAutomatic.select([true, false], false), Some(1));
    assert_eq!(SubtitlePolicy::SkipAutomatic.select([true], true), None);
    assert_eq!(SubtitlePolicy::WhenMuted.select([true], false), None);
    assert_eq!(SubtitlePolicy::WhenMuted.select([true], true), Some(0));
    assert_eq!(SubtitlePolicy::WhenMuted.select([true, false], false), Some(1));
    assert_eq!(SubtitlePolicy::WhenMuted.select([], true), None);
}

#[test]
fn cached_vtt_preserves_plain_text_and_follows_overlaps_and_gaps() {
    let vtt = render(
        vec![
            Cue::new(1.25, 5., "第一行\n<中文> &amp; -->".into()).unwrap(),
            Cue::new(2., 3., "插入".into()).unwrap(),
            Cue::new(6., 7., "末尾".into()).unwrap(),
        ],
        TextFormat::WebVtt,
    );
    let transcript = Transcript::parse(&vtt, TranscriptFormat::WebVtt).unwrap();
    assert_eq!(transcript.full_text(), "第一行\n<中文> &amp; -->\n插入\n末尾");
    for (ms, expected) in [
        (0, None),
        (1250, Some(0)),
        (2000, Some(1)),
        (3000, Some(0)),
        (5000, None),
        (6000, Some(2)),
        (7000, None),
        (1400, Some(0)),
    ] {
        assert_eq!(transcript.current(Duration::from_millis(ms)), expected);
    }
}

#[test]
fn imported_cues_keep_fractional_times_and_strip_formatting() {
    for (format, source) in [
        (
            TranscriptFormat::Srt,
            "\u{feff}1\r\n00:00:01,250 --> 00:00:03,000\r\n<i>A,B</i>\r\n你好",
        ),
        (
            TranscriptFormat::WebVtt,
            "WEBVTT\n\nNOTE ignore\n\nline-1\n00:01.250 --> 00:03.000 align:start\n<b>A,B</b>\n你好",
        ),
        (
            TranscriptFormat::SubStation,
            "[Events]\nDialogue: 0,0:00:01.25,0:00:03.00,Default,,0,0,0,,{\\b1}A,B\\N你好",
        ),
    ] {
        let transcript = Transcript::parse(source, format).unwrap();
        assert_eq!(transcript.full_text(), "A,B\n你好");
        assert_eq!(transcript.cues()[0].start(), Duration::from_millis(1250));
    }
}

#[test]
fn empty_and_malformed_subtitles_are_distinct() {
    let parse = |source| Transcript::parse(source, TranscriptFormat::WebVtt);
    assert!(parse("WEBVTT\n\n").unwrap().cues().is_empty());
    for source in [
        "garbage",
        "WEBVTT\n\n00:61.000 --> 00:65.000\na",
        "WEBVTT\n\n00:03.000 --> 00:01.000\na",
        "WEBVTT\n\n999999999999999:00:00.000 --> 00:30.000\na",
    ] {
        assert!(parse(source).is_err());
    }
}
