use std::{
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

use app_core::danmaku::{Danmaku, Index, Layer, Mode, Segment, UserHash, segment_index};

use prost::Message;

use super::{WireDanmaku, WireSegment, decode_index, decode_segment, validate_segment};

#[test]
fn decodes_fields_and_preserves_wire_order_at_equal_positions() {
    let bytes = [
        &b"\x10\x01"[..],
        b"\x0a\x0a\x08\x96\x01\x10\xd0\x0f\x18\x05\x3a\x00",
        b"\x0a\x0a\x08\x07\x10\xd0\x0f\x18\x05\x3a\x01a",
        b"\x0a\x26\x08\x63\x10\xe8\x07\x18\x06\x20\x19\x28\x00\x32\x03abc\x3a\x06\xe5\xbc\xb9\xe5\xb9\x95\x48\x03\x62\x02\x31\x30\x78\xce\x01\xc0\x01\xe1\xd4\x03",
        b"\x0a\x0f\x10\xe8\x07\x18\x07\x3a\x04test\x62\x02\x34\x32",
        b"\x0a\x08\x08\x06\x10\x00\x18\x04\x3a\x00",
        b"\x32\x01x",
    ]
    .concat();

    let segment = decode_segment(&bytes).unwrap();

    assert!(segment.closed);
    assert_eq!(
        segment.comments,
        [
            Danmaku {
                id: NonZeroU64::new(99).unwrap(),
                position: Duration::from_secs(1),
                mode: Mode::Reverse,
                font_size: NonZeroU32::new(25),
                color: 0,
                colorful: true,
                likes: 206,
                user_hash: Some(UserHash::new(0xabc)),
                text: "弹幕".into(),
                advanced: None,
                picture: None,
                weight: 3,
            },
            Danmaku {
                id: NonZeroU64::new(42).unwrap(),
                position: Duration::from_secs(1),
                mode: Mode::Advanced,
                font_size: None,
                color: 0xff_ffff,
                colorful: false,
                likes: 0,
                user_hash: None,
                text: "test".into(),
                advanced: None,
                picture: None,
                weight: 0,
            },
            Danmaku {
                id: NonZeroU64::new(7).unwrap(),
                position: Duration::from_secs(2),
                mode: Mode::Top,
                font_size: None,
                color: 0xff_ffff,
                colorful: false,
                likes: 0,
                user_hash: None,
                text: "a".into(),
                advanced: None,
                picture: None,
                weight: 0,
            },
        ],
    );
}

#[test]
fn skips_invalid_comments() {
    let bytes = [
        &b"\x0a\x03\x3a\x01a"[..],
        b"\x0a\x08\x3a\x01a\x62\x03abc",
        b"\x0a\x10\x08\x01\x10\xff\xff\xff\xff\xff\xff\xff\xff\xff\x01\x3a\x01a",
        b"\x0a\x07\x08\x01\x3a\x03 \t\n",
        b"\x0a\x0a\x08\x01\x28\x80\x80\x80\x08\x3a\x01a",
    ]
    .concat();

    assert!(validate_segment(&bytes).is_ok());
    assert!(decode_segment(&bytes).unwrap().comments.is_empty());
}

#[test]
fn maps_standard_modes_and_preserves_unknown_modes() {
    for (mode, expected) in [
        (0, Mode::Other(0)),
        (1, Mode::Scroll),
        (2, Mode::Scroll),
        (3, Mode::Scroll),
        (4, Mode::Bottom),
        (5, Mode::Top),
        (6, Mode::Reverse),
        (7, Mode::Advanced),
        (127, Mode::Other(127)),
    ] {
        let bytes = [0x0a, 0x07, 0x08, 0x01, 0x18, mode, 0x3a, 0x01, b'a'];
        let segment = decode_segment(&bytes).unwrap();
        assert_eq!(segment.comments[0].mode, expected);
    }
}

#[test]
fn distinguishes_empty_closed_and_malformed_responses() {
    for bytes in [&b""[..], b"\x10\x02"] {
        assert!(validate_segment(bytes).is_ok());
        assert_eq!(
            decode_segment(bytes).unwrap(),
            Segment { closed: false, comments: Vec::new() },
        );
    }
    assert!(validate_segment(b"\x10\x01").is_ok());
    assert!(decode_segment(b"\x10\x01").unwrap().closed);
    for bytes in [b"\x0a\x03\x08\x01", b"\x0a\x02\x3a\x01"] {
        assert!(validate_segment(bytes).is_err());
        assert!(decode_segment(bytes).is_err());
    }
}

#[test]
fn decodes_index_segment_count_and_closed_state() {
    assert_eq!(
        decode_index(b"\x22\x06\x08\xc0\xfc\x15\x10\x09").unwrap(),
        Index {
            segments: 9,
            closed: false,
            expressions: Vec::new()
        },
    );
    assert_eq!(
        decode_index(b"\x08\x01").unwrap(),
        Index { segments: 0, closed: true, expressions: Vec::new() },
    );
    assert!(decode_index(b"\x22\x02\x10").is_err());
}

#[test]
fn counts_six_minute_segments_from_one() {
    assert_eq!(segment_index(Duration::ZERO), 1);
    assert_eq!(segment_index(Duration::from_secs(360) - Duration::from_nanos(1)), 1,);
    assert_eq!(segment_index(Duration::from_secs(360)), 2);
    assert_eq!(segment_index(Duration::from_secs(720)), 3);
}

#[test]
fn decodes_advanced_motion_with_mixed_coordinates_and_alpha() {
    let bytes = WireSegment {
        comments: vec![WireDanmaku {
            id: 1,
            mode: 7,
            text: r#"["960",0.25,"0-1",2,"Move",0,0,0.75,"540",2000,0,true]"#.into(),
            ..WireDanmaku::default()
        }],
        ..WireSegment::default()
    }
    .encode_to_vec();
    let segment = decode_segment(&bytes).unwrap();
    let comment = &segment.comments[0];
    let motion = comment.advanced.as_deref().unwrap();
    assert_eq!(comment.display_text(), "Move");
    assert_eq!(motion.sample(1., [800., 400.], [0.; 2]), ([690., 430.], 0.5));
    assert!(motion.outline);
}

#[test]
fn maps_picture_positions_without_losing_filter_text() {
    use app_core::danmaku::Part;
    let comments = [20004, 20005, 20006]
        .into_iter()
        .map(|id| WireDanmaku {
            id,
            mode: 1,
            text: "妙啊".into(),
            animation: format!(r#"{{"id":{id},"resource":"i0.hdslb.com/emote.png"}}"#),
            ..WireDanmaku::default()
        })
        .collect();
    let bytes = WireSegment { comments, state: 0 }.encode_to_vec();
    let segment = decode_segment(&bytes).unwrap();
    let image = |label: &str| Part::Emote {
        label: label.into(),
        url: "https://i0.hdslb.com/emote.png".into(),
    };
    let text = || Part::Text("妙啊".into());
    let parts: Vec<Vec<_>> = segment.comments.iter().map(|row| row.parts().collect()).collect();
    assert_eq!(parts, [vec![image("妙啊")], vec![image(""), text()], vec![text(), image("")]]);
    assert!(segment.comments.iter().all(|row| row.display_text() == "妙啊"));
}

#[test]
fn ignores_invalid_or_unrelated_animations_and_preserves_plain_text() {
    for animation in [
        "invalid",
        r#"{"id":20004,"resource":"https://i0.hdslb.com.example.org/test"}"#,
        r#"{"id":20004,"resource":"http://localhost/test"}"#,
        r#"{"id":20004,"resource":"//i0.hdslb.com:8000/test"}"#,
        r#"{"id":20025,"resource":"//i0.hdslb.com/test"}"#,
    ] {
        let row = WireDanmaku {
            id: 1,
            mode: 1,
            text: "hello".into(),
            animation: animation.into(),
            ..WireDanmaku::default()
        }
        .into_comment(0)
        .unwrap();
        assert!(row.picture.is_none());
        assert_eq!(row.display_text(), "hello");
    }
}

#[test]
fn expression_previews_match_whole_keywords_and_inclusive_millisecond_periods() {
    use super::{WireExpression, WireExpressions, WireIndex, WirePeriod};
    let expression = |keyword: &str, start, end| WireExpression {
        keywords: vec![keyword.to_owned()],
        url: "//i0.hdslb.com/test".into(),
        periods: vec![WirePeriod { start, end }],
    };
    let bytes = WireIndex {
        expressions: vec![WireExpressions {
            data: vec![
                expression("喵", 100, 150),
                expression("汪", 0, -1),
                expression("错", 200, 100),
            ],
        }],
        ..WireIndex::default()
    }
    .encode_to_vec();
    let index = decode_index(&bytes).unwrap();
    let matches = |text, ms| index.preview(text, Duration::from_millis(ms)).is_some();
    assert!(!matches("喵", 99));
    assert!(matches("喵", 100));
    assert!(matches("喵", 150));
    assert!(!matches("喵", 151));
    assert!(!matches("喵喵", 120));
    assert!(matches("汪", 1_000_000));
    assert!(!matches("错", 150));
}

#[test]
fn sends_use_confirmed_picture_metadata_and_require_a_valid_id() {
    use app_core::danmaku::Picture;
    let animation = serde_json::json!({"id":20004,"resource":"//i0.hdslb.com/emote.webp"});
    for value in [animation.clone(), animation.to_string().into()] {
        let response = serde_json::json!({"dmid_str":"42", "animation":value});
        let sent = serde_json::from_value::<super::Sent>(response)
            .unwrap()
            .into_sent()
            .unwrap();
        assert_eq!(sent.id.get(), 42);
        assert!(matches!(sent.picture.as_deref(), Some(Picture::Replace(_))));
    }
    let malformed: super::Sent = serde_json::from_str(r#"{"dmid_str":"0"}"#).unwrap();
    assert!(malformed.into_sent().is_err());
}

fn parse_advanced(text: &str) -> Option<app_core::danmaku::Advanced> {
    super::parse_advanced(text, Layer { segment: 1, order: 0 })
}

#[test]
fn path_overrides_shared_line_coordinates_in_the_wind_sequence() {
    let cues = [
        (61500, "风", 4., "M128,145L127,146L123,147L117,148L78,148L78,148", [78., 148.]),
        (61800, "起", 3.5, "M133,237L130,237L81,237L81,236L81,236", [81., 236.]),
        (62000, "兮", 3.5, "M121,293L120,294L93,294L91,293L78,293L78,293", [78., 293.]),
        (62500, "云", 3., "M123,348L120,349L98,348L88,347L79,347L79,347", [79., 347.]),
        (64000, "扬", 1., "M120,484L113,484L72,484L72,484", [72., 484.]),
    ];
    for (start, text, duration, path, end) in cues {
        let raw = format!(
            r#"["176","126","1-1","{duration}","{text}","0","0","25","132","60",0,1,"SimHei",1,"{path}"]"#
        );
        let motion = parse_advanced(&raw).unwrap();
        assert_eq!(motion.family.as_deref(), Some("SimHei"));
        for time in [63167, 64167] {
            if time < start {
                continue;
            }
            let elapsed = f64::from(time - start) / 1000.;
            assert!(elapsed < motion.duration);
            for viewport in [[800., 600.], [1920., 1080.]] {
                assert_eq!(motion.sample(elapsed, viewport, [60.; 2]), (end, 1.));
            }
        }
    }
}

#[test]
fn preserves_paint_order_when_sorting_advanced_cues_for_playback() {
    let comment = |id, progress, text: &str| WireDanmaku {
        id,
        mode: 7,
        progress,
        text: text.to_owned(),
        ..WireDanmaku::default()
    };
    let bytes = WireSegment {
        comments: vec![
            comment(1, 62000, r#"[78,293,1,3.5,"兮"]"#),
            comment(2, 61709, r#"[10,9,"1-1",4,"大风起兮云飞扬",4,3,58,310,700,0,1,"FangSong",1]"#),
        ],
        ..WireSegment::default()
    }
    .encode_to_vec();
    let segment = decode_segment(&bytes).unwrap();
    let blue = segment.comments[0].advanced.as_ref().unwrap();
    let red = segment.comments[1].advanced.as_ref().unwrap();
    assert!(blue.layer > red.layer);
    assert_eq!(blue.sample(1.458, [1000., 600.], [350., 50.]).0, [58., 310.]);
    assert_eq!(blue.rotation, 4.);
    assert_eq!(blue.family.as_deref(), Some("FangSong"));
}

#[test]
fn interpolates_path_distance_with_delay_and_independent_fade() {
    let motion = parse_advanced(
        r#"[0,0,"1-0",4,"a\rb",0,0,99,99,2000,1000,0,"\"Microsoft YaHei\"",1,"M0,0L0,0L3,4L18,4L18,4"]"#,
    )
    .unwrap();
    assert_eq!(motion.text, "a\nb");
    assert_eq!(motion.family.as_deref(), Some("Microsoft YaHei"));
    assert!(!motion.outline);
    let sample = |time| motion.sample(time, [500., 200.], [20.; 2]);
    assert_eq!(sample(0.5), ([0., 0.], 0.875));
    assert_eq!(sample(2.), ([3., 4.], 0.5));
    assert_eq!(sample(2.5), ([9.25, 4.], 0.375));
    assert_eq!(sample(3.), ([18., 4.], 0.25));
    assert_eq!(sample(3.5), ([18., 4.], 0.125));
}

#[test]
fn handles_stationary_and_malformed_paths() {
    let parse = |path: &str| {
        parse_advanced(&format!(r#"[1,"1","1-1",4,"字",0,0,-4,50,0,500,1,"SimSun",0,"{path}"]"#))
    };
    for path in ["M12,4", "M12,4L12,4"] {
        let motion = parse(path).unwrap();
        assert_eq!(motion.sample(1., [800.; 2], [0.; 2]).0, [12., 4.]);
    }
    for path in ["M1", "M1,2L", "M1,2LNaN,4", "M1,2L3,1e100", "L1,2"] {
        assert!(parse(path).is_none());
    }
    let motion = parse("").unwrap();
    assert_eq!(motion.sample(0., [800.; 2], [0.; 2]).0, [1., 1.]);
    assert_eq!(motion.sample(0.5, [800.; 2], [0.; 2]).0, [-4., 50.]);
}

#[test]
fn mixed_coordinates_preserve_the_absolute_axis_and_do_not_reanchor() {
    let motion = parse_advanced(r#"[0.99,0,1,2,"text",0,0,10,0.95,1000]"#).unwrap();
    assert_eq!(motion.sample(0., [400., 200.], [80., 25.]).0, [396., 0.]);
    assert_eq!(motion.sample(1., [400., 200.], [80., 25.]).0, [10., 190.]);
}

#[test]
fn anchors_relative_text_at_edges_on_resize() {
    let motion = parse_advanced(r#"[0.95,"0.9",1,2,"text"]"#).unwrap();
    assert_eq!(motion.sample(0., [400., 200.], [80., 25.]).0, [300., 155.]);
    assert_eq!(motion.sample(0., [2000., 500.], [80., 25.]).0, [1900., 450.]);
}

#[test]
fn account_rules_preserve_keywords_patterns_and_hexadecimal_user_hashes() {
    use app_core::danmaku::BlockRule;
    let response: super::WireRules = serde_json::from_str(
        r#"{"valid":86400,"rule":[
        {"id":11,"mid":42,"type":0,"filter":"剧透"},
        {"id":12,"mid":42,"type":1,"filter":"^广告"},
        {"id":13,"mid":42,"type":2,"filter":"1234567"}
    ]}"#,
    )
    .unwrap();
    let rules = response.decode(NonZeroU64::new(42).unwrap()).unwrap();
    assert!(rules.fresh());
    let remove = super::RuleChange::Remove(rules.rules[2].id.unwrap());
    assert_eq!(
        super::rule_form(&remove),
        ("/x/dm/filter/user/del", vec![("ids", "13".into())])
    );
    assert_eq!(rules.changed(&remove).unwrap().rules, rules.rules[..2]);
    assert!(rules.changed(&super::RuleChange::AddKeyword("剧透".into())).is_err());
    let add = super::RuleChange::AddRegex("abc".into());
    assert_eq!(
        super::rule_form(&add),
        ("/x/dm/filter/user/add", vec![("type", "1".into()), ("filter", "abc".into())])
    );
    assert!(rules.changed(&add).unwrap().rules.last().unwrap().id.is_none());
    assert_eq!(rules.valid_for, Duration::from_hours(24));
    assert_eq!(
        rules.rules.iter().map(|r| r.value.clone()).collect::<Vec<_>>(),
        [
            BlockRule::Keyword("剧透".into()),
            BlockRule::Regex("^广告".into()),
            BlockRule::User(UserHash::new(0x1234567)),
        ]
    );
}

#[test]
fn only_valid_empty_account_rules_clear_the_previous_snapshot() {
    let decode = |json| {
        serde_json::from_str::<super::WireRules>(json)
            .ok()
            .and_then(|response| response.decode(NonZeroU64::new(42).unwrap()).ok())
    };
    assert!(decode(r#"{"valid":10,"rule":[]}"#).unwrap().rules.is_empty());
    assert!(decode(r#"{"valid":10}"#).is_none());
    assert!(decode(r#"{"valid":10,"rule":[{"id":14,"mid":7,"type":0,"filter":"abc"}]}"#).is_none());
    assert!(decode(r#"{"valid":10,"rule":[{"id":13,"mid":42,"type":2,"filter":"xyz"}]}"#).is_none());
}

#[test]
fn binary_limit_does_not_mask_json_errors() -> Result<(), http::Error> {
    use super::{RequestError, danmaku_bytes};

    let limit = 4 * 1024 * 1024;
    let mut bytes = br#"{"code":-101}"#.to_vec();
    bytes.resize(limit + 1, b' ');
    let bytes = hyper::body::Bytes::from(bytes);
    let binary = http::Response::new(bytes.slice(..limit));
    assert!(danmaku_bytes(binary.into(), &bytes[..limit]).is_ok());
    let oversized = http::Response::new(bytes.clone());
    assert!(matches!(
        danmaku_bytes(oversized.into(), &bytes),
        Err(RequestError::InvalidResponse(_))
    ));
    let json = http::Response::builder()
        .header(http::header::CONTENT_TYPE, "application/json")
        .body(bytes.clone())?;
    assert!(matches!(danmaku_bytes(json.into(), &bytes), Err(RequestError::SignIn(_))));
    Ok(())
}

mod property_tests {
    use super::*;
    use crate::bilibili::danmaku::{
        MAX_RGB, WireExpression, WireExpressions, WireIndex, WireIndexConfig, WirePeriod,
    };
    use app_core::danmaku::Picture;
    use proptest::prelude::*;

    fn wire_danmaku_strategy() -> impl Strategy<Value = WireDanmaku> {
        let animation = prop_oneof![
            Just(String::new()),
            Just(r#"{"id":20004,"resource":"//i0.hdslb.com/a.png"}"#.to_owned()),
            Just(r#"{"id":20005,"resource":"https://i0.hdslb.com:8443/a.png"}"#.to_owned()),
            Just(r#"{"id":20006,"resource":"https://evil.example/a.png"}"#.to_owned()),
            ".{0,40}",
        ];
        (
            any::<i64>(),
            -10i32..=1_000_000i32,
            -2i32..=12i32,
            -2i32..=64i32,
            prop::option::of(0u32..=0x200_0000u32),
            "[0-9a-fA-Fz]{0,10}",
            ".{0,48}",
            animation,
            prop_oneof![Just(0i32), Just(60001i32), Just(1i32)],
        )
            .prop_map(
                |(id, progress, mode, font_size, color, user_hash, text, animation, colorful)| {
                    WireDanmaku {
                        id,
                        progress,
                        mode,
                        font_size,
                        color,
                        user_hash,
                        text,
                        weight: 0,
                        id_str: String::new(),
                        likes: 0,
                        animation,
                        colorful,
                    }
                },
            )
    }

    fn json_scalar_strategy() -> impl Strategy<Value = serde_json::Value> {
        prop_oneof![
            Just(serde_json::Value::Null),
            any::<bool>().prop_map(serde_json::Value::Bool),
            (-1_000_000i64..=1_000_000i64).prop_map(|n| serde_json::json!(n)),
            prop_oneof![
                Just(0.0f64),
                Just(0.5f64),
                Just(1.0f64),
                Just(-1.0f64),
                Just(1e30f64),
                Just(1e100f64),
            ]
            .prop_map(|n| serde_json::json!(n)),
            prop_oneof![
                Just("0-1".to_owned()),
                Just("1-0".to_owned()),
                Just("1.5--0.2".to_owned()),
                Just("true".to_owned()),
                Just("SimHei".to_owned()),
                Just("M0,0L10,20L10,20".to_owned()),
                Just("M0,0L1e100,2".to_owned()),
                Just("M1".to_owned()),
                Just("hello\r\nworld".to_owned()),
                Just("   ".to_owned()),
                ".{0,24}",
            ]
            .prop_map(serde_json::Value::String),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 128,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn arbitrary_protobuf_bytes_never_panic_and_enforce_segment_invariants(
            bytes in prop::collection::vec(any::<u8>(), 0..=512),
        ) {
            let valid = validate_segment(&bytes).is_ok();
            let decoded = decode_segment(&bytes);
            prop_assert_eq!(decoded.is_ok(), valid);
            if let Ok(segment) = decoded {
                for pair in segment.comments.windows(2) {
                    prop_assert!(pair[0].position <= pair[1].position);
                }
                for comment in &segment.comments {
                    prop_assert!(comment.color <= MAX_RGB);
                    if let Some(picture) = comment.picture.as_deref() {
                        let url = match picture {
                            Picture::Replace(u) | Picture::Prefix(u) | Picture::Suffix(u) => u,
                        };
                        prop_assert!(app_core::bili_image_host(url));
                        prop_assert!(url.port().is_none());
                    }
                    if comment.text.trim().is_empty() {
                        prop_assert!(matches!(comment.picture.as_deref(), Some(Picture::Replace(_))));
                    }
                }
            }
            if let Ok(index) = decode_index(&bytes) {
                for expr in &index.expressions {
                    prop_assert!(!expr.keywords.is_empty());
                    prop_assert!(!expr.periods.is_empty());
                    prop_assert!(app_core::bili_image_host(&expr.url));
                    prop_assert!(expr.url.port().is_none());
                    for period in &expr.periods {
                        prop_assert!(period.start() <= period.end());
                    }
                }
            }
        }

        #[test]
        fn structured_wire_segments_and_indexes_enforce_filter_and_sort_invariants(
            comments in prop::collection::vec(wire_danmaku_strategy(), 0..=12),
            state in -1i32..=3i32,
            segments in -5i64..=100i64,
            url in prop_oneof![
                Just("//i0.hdslb.com/a.webp".to_owned()),
                Just("https://i0.hdslb.com:444/a.webp".to_owned()),
                Just("https://evil.example/a.webp".to_owned()),
            ],
            periods in prop::collection::vec((-2i64..=1000i64, -2i64..=1000i64), 0..=4),
        ) {
            let bytes = WireSegment { comments, state }.encode_to_vec();
            prop_assert!(validate_segment(&bytes).is_ok());
            let segment = decode_segment(&bytes).unwrap();
            prop_assert_eq!(segment.closed, state == 1);
            for pair in segment.comments.windows(2) {
                prop_assert!(pair[0].position <= pair[1].position);
            }
            for comment in &segment.comments {
                prop_assert!(comment.color <= MAX_RGB);
                if let Some(picture) = comment.picture.as_deref() {
                    let u = match picture {
                        Picture::Replace(u) | Picture::Prefix(u) | Picture::Suffix(u) => u,
                    };
                    prop_assert!(app_core::bili_image_host(u));
                    prop_assert!(u.port().is_none());
                }
            }

            let idx_bytes = WireIndex {
                state,
                config: Some(WireIndexConfig { segments }),
                expressions: vec![WireExpressions {
                    data: vec![WireExpression {
                        keywords: vec!["k".into(), "  ".into()],
                        url,
                        periods: periods
                            .into_iter()
                            .map(|(start, end)| WirePeriod { start, end })
                            .collect(),
                    }],
                }],
            }
            .encode_to_vec();
            let index = decode_index(&idx_bytes).unwrap();
            prop_assert_eq!(index.closed, state == 1);
            prop_assert_eq!(index.segments, u64::try_from(segments).unwrap_or_default());
            for expr in &index.expressions {
                prop_assert!(app_core::bili_image_host(&expr.url));
                prop_assert!(expr.url.port().is_none());
            }
        }

        #[test]
        fn parse_advanced_produces_finite_bounded_samples_on_adversarial_inputs(
            raw in prop_oneof![
                ".*",
                prop::collection::vec(json_scalar_strategy(), 0..=16)
                    .prop_map(|arr| serde_json::Value::Array(arr).to_string()),
            ],
        ) {
            if let Some(adv) = parse_advanced(&raw) {
                prop_assert!(adv.duration.is_finite() && adv.duration > 0.0);
                prop_assert!(adv.alpha.0.is_finite() && (0.0..=1.0).contains(&adv.alpha.0));
                prop_assert!(adv.alpha.1.is_finite() && (0.0..=1.0).contains(&adv.alpha.1));
                prop_assert!(adv.travel.is_finite() && adv.travel >= 0.0);
                prop_assert!(adv.delay.is_finite() && adv.delay >= 0.0);
                prop_assert!(adv.rotation.is_finite());
                prop_assert!(adv.horizontal_scale.is_finite());
                prop_assert!(!adv.text.trim().is_empty());
                prop_assert!(
                    adv.family
                        .as_deref()
                        .is_none_or(|f| !f.is_empty() && !f.contains(char::is_control))
                );
                for elapsed in [0.0, adv.delay, adv.duration * 0.5, adv.duration] {
                    let ([x, y], alpha) = adv.sample(elapsed, [800.0, 450.0], [100.0, 24.0]);
                    prop_assert!(x.is_finite() && y.is_finite());
                    prop_assert!(alpha.is_finite() && (0.0..=1.0).contains(&alpha));
                }
            }
        }
    }
}
