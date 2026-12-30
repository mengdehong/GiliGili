use media_core::subtitles::{Cue, TextFormat, Transcript, TranscriptFormat, render};
use std::time::Duration;

use media_core::playback::{Direction, SubtitleDelay, SubtitlePolicy};

#[test]
fn subtitle_delay_maps_cues_in_both_directions_and_stops_at_the_limits() {
    let zero = SubtitleDelay::default();
    let later = zero.step(Direction::Forward);
    let earlier = zero.step(Direction::Backward);
    assert_eq!(SubtitleDelay::from_seconds(0.14), later);
    assert_eq!(SubtitleDelay::from_seconds(-0.05), earlier);
    assert_eq!(SubtitleDelay::from_seconds(-0.04), zero);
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
        assert_eq!(SubtitleDelay::from_seconds(limit * 10.), delay);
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

mod property_tests {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use media_core::subtitles::{Cue, TextFormat, Transcript, TranscriptFormat, ordered, render};
    use proptest::prelude::*;

    fn vtt_line_strategy() -> impl Strategy<Value = String> {
        prop::collection::vec(
            prop_oneof![
                Just("abc"),
                Just("你好"),
                Just("012"),
                Just(" "),
                Just("<tag>"),
                Just("x & y"),
                Just("&amp;"),
                Just("-->"),
                Just("NOTE"),
                Just("字幕!"),
            ],
            1..=5,
        )
        .prop_map(|parts| parts.concat())
        .prop_filter("non-blank line", |s| !s.trim().is_empty())
    }

    fn srt_line_strategy() -> impl Strategy<Value = String> {
        prop::collection::vec(
            prop_oneof![
                Just("hello"),
                Just("字幕"),
                Just("123"),
                Just(" "),
                Just("A,B"),
                Just("!?."),
                Just("行"),
            ],
            1..=5,
        )
        .prop_map(|parts| parts.concat())
        .prop_filter("non-blank line", |s| !s.trim().is_empty())
    }

    fn adversarial_subtitle_strategy() -> impl Strategy<Value = String> {
        prop_oneof![
            any::<String>(),
            prop::collection::vec(
                prop_oneof![
                    Just("WEBVTT"),
                    Just("\u{feff}"),
                    Just("\r\n"),
                    Just("\n\n"),
                    Just("\n"),
                    Just(" --> "),
                    Just("-->"),
                    Just("00:00:01.250"),
                    Just("00:00:03,000"),
                    Just("0:00:01.25"),
                    Just("999999999999999:00:00.000"),
                    Just("00:60.000"),
                    Just("NOTE comment"),
                    Just("STYLE"),
                    Just("REGION"),
                    Just("[Events]"),
                    Just("Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,"),
                    Just("Dialogue: bad"),
                    Just("<i>"),
                    Just("</i>"),
                    Just("{{\\b1}}"),
                    Just("\\N"),
                    Just("&lt;&gt;&amp;&nbsp;"),
                    Just("中文🙂"),
                    Just("1"),
                ],
                0..=30,
            )
            .prop_map(|parts| parts.concat()),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 128,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn render_parse_round_trip_webvtt(
            raw in prop::collection::vec(
                (0u64..360_000_000, 1u64..60_000, prop::collection::vec(vtt_line_strategy(), 1..=3)),
                0..=16,
            )
        ) {
            let mut expected_cues = Vec::new();
            let mut render_cues = Vec::new();
            for (start_ms, dur_ms, lines) in raw {
                let text = lines.join("\n");
                let from = start_ms as f64 / 1000.0;
                let to = (start_ms + dur_ms) as f64 / 1000.0;
                expected_cues.push(Cue::new(from, to, text.clone()).unwrap());
                render_cues.push(Cue::new(from, to, text).unwrap());
            }
            let expected: Vec<(u64, u64, String)> = ordered(expected_cues)
                .into_iter()
                .map(Cue::into_parts)
                .collect();
            let rendered = render(render_cues, TextFormat::WebVtt);
            let parsed = Transcript::parse(&rendered, TranscriptFormat::WebVtt).unwrap();
            let actual: Vec<(u64, u64, String)> =
                parsed.into_cues().into_iter().map(Cue::into_parts).collect();
            prop_assert_eq!(actual, expected);
        }

        #[test]
        fn render_parse_round_trip_srt(
            raw in prop::collection::vec(
                (0u64..360_000_000, 1u64..60_000, prop::collection::vec(srt_line_strategy(), 1..=3)),
                0..=16,
            )
        ) {
            let mut expected_cues = Vec::new();
            let mut render_cues = Vec::new();
            for (start_ms, dur_ms, lines) in raw {
                let text = lines.join("\n");
                let from = start_ms as f64 / 1000.0;
                let to = (start_ms + dur_ms) as f64 / 1000.0;
                expected_cues.push(Cue::new(from, to, text.clone()).unwrap());
                render_cues.push(Cue::new(from, to, text).unwrap());
            }
            let expected: Vec<(u64, u64, String)> = ordered(expected_cues)
                .into_iter()
                .map(Cue::into_parts)
                .collect();
            let rendered = render(render_cues, TextFormat::Srt);
            let parsed = Transcript::parse(&rendered, TranscriptFormat::Srt).unwrap();
            let actual: Vec<(u64, u64, String)> =
                parsed.into_cues().into_iter().map(Cue::into_parts).collect();
            prop_assert_eq!(actual, expected);
        }

        #[test]
        fn transcript_current_matches_bruteforce_oracle(
            raw in prop::collection::vec((0u64..=200, 1u64..=100), 0..=24)
        ) {
            let cues: Vec<Cue> = raw
                .into_iter()
                .enumerate()
                .map(|(idx, (start_ms, dur_ms))| {
                    Cue::new(
                        start_ms as f64 / 1000.0,
                        (start_ms + dur_ms) as f64 / 1000.0,
                        format!("cue-{idx}"),
                    )
                    .unwrap()
                })
                .collect();
            let rendered = render(cues, TextFormat::WebVtt);
            let transcript = Transcript::parse(&rendered, TranscriptFormat::WebVtt).unwrap();
            let parts: Vec<(u64, u64, String)> = Transcript::parse(&rendered, TranscriptFormat::WebVtt)
                .unwrap()
                .into_cues()
                .into_iter()
                .map(Cue::into_parts)
                .collect();
            prop_assert_eq!(transcript.cues().len(), parts.len());

            let mut probes = BTreeSet::from([0u64]);
            for &(start, end, _) in &parts {
                probes.insert(start.saturating_sub(1));
                probes.insert(start);
                probes.insert(start + (end - start) / 2);
                probes.insert(end.saturating_sub(1));
                probes.insert(end);
                probes.insert(end + 1);
            }

            for t in probes {
                let expected = parts
                    .iter()
                    .enumerate()
                    .rev()
                    .find(|(_, (s, e, _))| *s <= t && t < *e)
                    .map(|(idx, _)| idx);
                prop_assert_eq!(transcript.current(Duration::from_millis(t)), expected);
            }
        }

        #[test]
        fn adversarial_subtitle_parse_never_panics(source in adversarial_subtitle_strategy()) {
            for format in [
                TranscriptFormat::WebVtt,
                TranscriptFormat::Srt,
                TranscriptFormat::SubStation,
            ] {
                if let Ok(transcript) = Transcript::parse(&source, format) {
                    let parts: Vec<(u64, u64, String)> =
                        transcript.into_cues().into_iter().map(Cue::into_parts).collect();
                    for window in parts.windows(2) {
                        prop_assert!(window[0].0 <= window[1].0);
                    }
                    for (start, end, text) in parts {
                        prop_assert!(start < end);
                        prop_assert!(!text.trim().is_empty());
                    }
                }
            }
        }
    }
}
