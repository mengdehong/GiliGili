use std::{
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

use app_core::danmaku::{Danmaku, Index, Mode, Segment, UserHash, segment_index};

use prost::Message;

use super::{WireDanmaku, WireSegment, decode_index, decode_segment};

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
        assert_eq!(
            decode_segment(bytes).unwrap(),
            Segment {
                closed: false,
                comments: Vec::new(),
            },
        );
    }
    assert!(decode_segment(b"\x10\x01").unwrap().closed);
    assert!(decode_segment(b"\x0a\x03\x08\x01").is_err());
    assert!(decode_segment(b"\x0a\x02\x3a\x01").is_err());
}

#[test]
fn decodes_index_segment_count_and_closed_state() {
    assert_eq!(
        decode_index(b"\x22\x06\x08\xc0\xfc\x15\x10\x09").unwrap(),
        Index {
            segments: 9,
            closed: false,
        },
    );
    assert_eq!(
        decode_index(b"\x08\x01").unwrap(),
        Index {
            segments: 0,
            closed: true,
        },
    );
    assert!(decode_index(b"\x22\x02\x10").is_err());
}

#[test]
fn counts_six_minute_segments_from_one() {
    assert_eq!(segment_index(Duration::ZERO), 1);
    assert_eq!(
        segment_index(Duration::from_secs(360) - Duration::from_nanos(1)),
        1,
    );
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
    assert_eq!(motion.sample(1.), ([0.625, 0.375], 0.5));
    assert!(motion.outline);
}
