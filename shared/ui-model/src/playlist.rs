//! Shared playback order, visible episode identities and player menus.
use std::{borrow::Cow, num::NonZeroU32};
use media_core::playback::ProgressStyle;
use media_core::playlist::{EndBehavior, Order};

use EndBehavior::{Advance, Related, RepeatCurrent, RepeatList, Stop};

pub const PROGRESS_STYLES: [(ProgressStyle, &str); 3] = [
    (ProgressStyle::Standard, "标准"),
    (ProgressStyle::Thin, "细线"),
    (ProgressStyle::Hidden, "隐藏"),
];

pub fn progress_height(style: ProgressStyle) -> Option<f32> {
    match style {
        ProgressStyle::Standard => Some(4.),
        ProgressStyle::Thin => Some(2.),
        ProgressStyle::Hidden => None,
    }
}

pub const END_BEHAVIORS: [(Option<EndBehavior>, &str); 6] = [
    (None, "跟随来源"),
    (Some(Stop), "暂停"),
    (Some(Advance), "顺序播放"),
    (Some(RepeatCurrent), "单集循环"),
    (Some(RepeatList), "列表循环"),
    (Some(Related), "连播推荐"),
];

pub const ORDERS: [(Order, &str); 3] = [
    (Order::Forward, "正序"),
    (Order::Reverse, "倒序"),
    (Order::Shuffle, "随机"),
];

pub const AUDIO_POLICIES: [(EndBehavior, &str); 4] = [
    (Advance, "顺序播放"),
    (RepeatCurrent, "单集循环"),
    (RepeatList, "列表循环"),
    (Stop, "播完暂停"),
];

pub fn title_with_suffix(title: &str, suffix: Option<&str>) -> String {
    let title = title.trim();
    match suffix.map(str::trim).filter(|suffix| !suffix.is_empty()) {
        Some(suffix) if title.is_empty() => suffix.to_owned(),
        Some(suffix) if suffix != title => format!("{title} · {suffix}"),
        _ => title.to_owned(),
    }
}

/// Local history stores the upload title even when it tracks multiple
/// parts independently. Keep the stored title suitable for other uses.
pub fn history_title(title: &str, part: Option<NonZeroU32>) -> Cow<'_, str> {
    match part {
        Some(part) if part.get() > 1 => Cow::Owned(format!("P{part} · {title}")),
        _ => Cow::Borrowed(title),
    }
}

/// A reverse playlist displays its last entry first. Shuffle changes
/// traversal only, so the user can still locate a row in source order.
/// This mapping is its own inverse. Stale rows stay out of bounds.
pub fn playback_position(index: usize, len: usize, order: Order) -> usize {
    match order {
        Order::Reverse if index < len => len - 1 - index,
        _ => index,
    }
}

pub fn playback_positions(len: usize, order: Order) -> impl Iterator<Item = usize> {
    (0..len).map(move |index| playback_position(index, len, order))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_titles_append_only_distinct_nonempty_suffixes() {
        assert_eq!(title_with_suffix("作品名", Some("分集名")), "作品名 · 分集名");
        assert_eq!(title_with_suffix("视频名", Some("视频名")), "视频名");
        assert_eq!(title_with_suffix("视频名", Some("  ")), "视频名");
    }

    #[test]
    fn only_explicit_later_parts_need_an_extra_number() {
        assert_eq!(history_title("课程", None), "课程");
        assert_eq!(history_title("课程", NonZeroU32::new(1)), "课程");
        assert_eq!(history_title("课程", NonZeroU32::new(314)), "P314 · 课程");
    }

    #[test]
    fn display_rows_and_source_indices_round_trip_across_order_changes() {
        for order in [Order::Forward, Order::Reverse, Order::Shuffle] {
            for len in [0, 1, 2, 19, 512, 940] {
                for (row, source) in playback_positions(len, order).enumerate() {
                    assert!(source < len);
                    assert_eq!(playback_position(source, len, order), row);
                }
                assert_eq!(playback_position(len, len, order), len);
            }
        }
        assert_eq!(playback_positions(3, Order::Reverse).collect::<Vec<_>>(), [2, 1, 0]);
        assert_eq!(playback_positions(3, Order::Shuffle).collect::<Vec<_>>(), [0, 1, 2]);
    }
}
