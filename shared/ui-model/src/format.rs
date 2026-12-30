//! Compact values on video cards and in library and player controls.
use std::{borrow::Cow, time::Duration};
use app_core::list::Progress;
use app_core::pgc_browse::{BrowseKind, FollowPosition, FollowedSeason};
use app_core::streams::{PartialReason, PlaybackAccess, QualityAvailability, StreamCatalog, VideoQuality};
use chrono::{DateTime, Datelike, Local};

pub fn search_matches(word: &str, query: &str) -> Vec<std::ops::Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    word.to_ascii_lowercase()
        .match_indices(&query.to_ascii_lowercase())
        .map(|(start, matched)| start..start + matched.len())
        .collect()
}

pub fn episode_unit(kind: BrowseKind) -> &'static str {
    match kind {
        BrowseKind::Anime => "话",
        BrowseKind::Film => "集",
    }
}

pub fn format_follow_elapsed(elapsed: Duration) -> String {
    let total = elapsed.as_secs();
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub fn compact_follow_details(item: &FollowedSeason, kind: BrowseKind) -> String {
    let unit = episode_unit(kind);
    if item.is_complete() {
        return "已看完".into();
    }
    match (item.position(), item.total) {
        (Some(FollowPosition { episode: Some(ep), .. }), Some(total)) => {
            format!("第{ep}{unit} / 共{total}{unit}")
        }
        (Some(FollowPosition { episode: Some(ep), .. }), None) => format!("第{ep}{unit}"),
        (Some(FollowPosition { elapsed: Some(elapsed), .. }), _) if elapsed.as_secs() > 0 => {
            format!("看到 {}", format_follow_elapsed(elapsed))
        }
        _ if item.progress_text.is_some() => item.progress_text.clone().unwrap_or_default(),
        (None, Some(total)) => format!("共{total}{unit}"),
        _ => String::new(),
    }
}

pub fn follow_progress_label(item: &FollowedSeason, kind: BrowseKind) -> String {
    let unit = episode_unit(kind);
    if let Some(position) = item.position() {
        return match (position.episode, position.elapsed.filter(|t| t.as_secs() > 0)) {
            (Some(episode), Some(elapsed)) => {
                format!("看到第{episode}{unit} {}", format_follow_elapsed(elapsed))
            }
            (Some(episode), None) => format!("看到第{episode}{unit}"),
            (None, Some(elapsed)) => format!("看到 {}", format_follow_elapsed(elapsed)),
            (None, None) => item.progress_text.clone().unwrap_or_else(|| "尚未观看".into()),
        };
    }
    if let Some(text) = &item.progress_text {
        return text.clone();
    }
    if item.is_complete() {
        "已看完".into()
    } else {
        "尚未观看".into()
    }
}

pub fn compact_pgc_details(details: &[String], kind: BrowseKind) -> String {
    if let [detail] = details
        && !detail.contains(" · ")
    {
        return compact_pgc_detail(detail, kind).into_owned();
    }
    details
        .iter()
        .flat_map(|detail| detail.split(" · "))
        .map(|detail| compact_pgc_detail(detail, kind))
        .collect::<Vec<_>>()
        .join(" · ")
}

fn compact_pgc_detail(detail: &str, kind: BrowseKind) -> Cow<'_, str> {
    if kind == BrowseKind::Film
        && let Some((year, date)) = detail.strip_suffix("上映").and_then(|date| date.split_once('年'))
        && year.len() == 4
        && year.bytes().all(|digit| digit.is_ascii_digit())
        && (date.is_empty()
            || date
                .strip_suffix('日')
                .and_then(|date| date.split_once('月'))
                .is_some_and(|(month, day)| {
                    month.parse::<u8>().is_ok_and(|month| (1..=12).contains(&month))
                        && day.parse::<u8>().is_ok_and(|day| (1..=31).contains(&day))
                }))
    {
        return Cow::Borrowed(year);
    }
    if let Some(count) = detail.strip_suffix("次播放")
        && count.chars().next().is_some_and(|first| first.is_ascii_digit())
        && count
            .chars()
            .all(|digit| digit.is_ascii_digit() || matches!(digit, '.' | ',' | '万' | '亿'))
    {
        return Cow::Owned(format!("{count}播放"));
    }
    Cow::Borrowed(detail)
}

pub fn published_label(date: DateTime<Local>, now: DateTime<Local>) -> String {
    let age = now.signed_duration_since(date);
    match age.num_seconds() {
        0..60 => "刚刚".into(),
        60..3600 => format!("{}分钟前", age.num_minutes()),
        3600..86400 => format!("{}小时前", age.num_hours()),
        _ if date.year() == now.year() => date.format("%m-%d").to_string(),
        _ => date.format("%Y-%m-%d").to_string(),
    }
}

pub fn video_label(id: u32, fallback: &str) -> &str {
    match VideoQuality::from_code(id) {
        Some(VideoQuality::P8k) => "8K",
        Some(VideoQuality::Hdr) => "HDR",
        Some(VideoQuality::P4k) => "4K",
        Some(VideoQuality::P1080p60) => "1080P60",
        Some(VideoQuality::P1080High) => "1080P+",
        Some(VideoQuality::P1080) => "1080P",
        Some(VideoQuality::P720p60) => "720P60",
        Some(VideoQuality::P720) => "720P",
        Some(VideoQuality::P480) => "480P",
        Some(VideoQuality::P360) => "360P",
        Some(VideoQuality::P240) => "240P",
        _ => fallback,
    }
}

pub fn playable_video_qualities(catalog: &StreamCatalog) -> impl Iterator<Item = (u32, &str)> {
    catalog
        .video_qualities()
        .into_iter()
        .filter(|option| option.availability == QualityAvailability::Playable)
        .map(|option| (option.quality, video_label(option.quality, option.label)))
}

#[derive(Clone, Copy)]
pub struct PartialSource {
    available: Duration,
    total: Duration,
    reason: PartialReason,
}

impl PartialSource {
    pub fn from_access(access: PlaybackAccess) -> Option<Self> {
        let PlaybackAccess::Partial { available, total, reason } = access else {
            return None;
        };
        Some(Self { available, total, reason })
    }

    pub fn is_supporter_preview(self) -> bool {
        self.reason == PartialReason::SupporterPreview
    }

    pub fn is_preview(self) -> bool {
        self.reason != PartialReason::Unknown
    }

    pub fn badge(self) -> &'static str {
        if self.is_preview() { "试看" } else { "片段" }
    }

    pub fn label(self) -> &'static str {
        match self.reason {
            PartialReason::SupporterPreview => "充电专属试看",
            PartialReason::PaidPreview => "付费试看",
            PartialReason::Unknown => "片源不完整",
        }
    }

    pub fn notice(self) -> String {
        let time = clock(self.available.as_secs_f64().round() as u64);
        format!("{} {} · 不记录进度", self.label(), time)
    }

    pub fn duration(self) -> String {
        let time = |d: Duration| clock(d.as_secs_f64().round() as u64);
        let total = if self.is_preview() { "全片" } else { "标注" };
        format!("可播放 {} · {total} {}", time(self.available), time(self.total))
    }

    pub fn ending(self) -> &'static str {
        if self.is_preview() {
            "试看结束"
        } else {
            "当前片段已播完"
        }
    }
}

pub fn supporter_info(
    detail: app_core::SupporterAccess,
    playback: Option<PlaybackAccess>,
) -> Option<String> {
    use app_core::SupporterAccess;
    let source = playback.and_then(PartialSource::from_access);
    if detail == SupporterAccess::Unspecified && !source.is_some_and(PartialSource::is_supporter_preview)
    {
        return None;
    }
    if let Some(source) = source {
        let time = |d: Duration| clock(d.as_secs_f64().round() as u64);
        let label = if source.is_supporter_preview() {
            "试看"
        } else {
            "可播放"
        };
        return Some(format!("{label} {} / 全片 {}", time(source.available), time(source.total)));
    }
    Some(match playback {
        Some(PlaybackAccess::Full) => "已解锁全片".into(),
        Some(PlaybackAccess::Preview { limit: Some(limit), .. }) => {
            format!("试看 {}", clock(limit.as_secs_f64().round() as u64))
        }
        Some(PlaybackAccess::Preview { .. }) => "仅可试看".into(),
        _ => match detail {
            SupporterAccess::Unlocked => "已解锁全片".into(),
            SupporterAccess::Preview => "可试看".into(),
            _ => "充电后可看全片".into(),
        },
    })
}

pub fn clock(seconds: u64) -> String {
    let hours = seconds / 3600;
    let minutes = seconds / 60 % 60;
    let seconds = seconds % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

pub fn history_viewed(at: DateTime<Local>, today: chrono::NaiveDate, grid: bool) -> String {
    let date = at.date_naive();
    let format = if date == today {
        if grid { "今天 %H:%M" } else { "%H:%M" }
    } else if Some(date) == today.pred_opt() {
        if grid { "昨天 %H:%M" } else { "%H:%M" }
    } else {
        "%Y-%m-%d %H:%M"
    };
    at.format(format).to_string()
}

pub fn history_duration(duration: Option<Duration>, progress: Option<Progress>) -> Option<String> {
    let total = duration.filter(|time| !time.is_zero())?;
    let elapsed = match progress {
        Some(Progress::Completed) => total,
        Some(Progress::Elapsed(elapsed)) => elapsed.min(total),
        None => return Some(clock(total.as_secs())),
    };
    Some(format!("{}/{}", clock(elapsed.as_secs()), clock(total.as_secs())))
}

pub fn format_time(position: f64) -> String {
    let millis = (position.max(0.) * 1000.).round() as u64;
    let clock = clock(millis / 1000);
    let fraction = millis % 1000;
    if fraction == 0 {
        clock
    } else {
        format!("{clock}.{fraction:03}").trim_end_matches('0').to_owned()
    }
}

pub fn parse_time(value: &str) -> Option<f64> {
    let mut parts = value.trim().split([':', '：']).rev();
    let digits = parts.next()?.trim_start();
    let seconds = digits.parse::<f64>().ok()?;
    let Some(minutes) = parts.next() else {
        return (seconds.is_finite() && seconds >= 0.).then_some(seconds);
    };
    // A keyboard can insert a space after punctuation or reorder an
    // edit to "1：.02375". Require seconds before the decimal in a clock.
    if !digits.starts_with(|c: char| c.is_ascii_digit()) || !(0. ..60.).contains(&seconds) {
        return None;
    }
    let minutes = minutes.trim().parse::<u64>().ok()?;
    let hours = match parts.next() {
        Some(hours) if minutes < 60 => hours.trim().parse::<u64>().ok()?,
        Some(_) => return None,
        None => 0,
    };
    parts
        .next()
        .is_none()
        .then_some(hours as f64 * 3600. + minutes as f64 * 60. + seconds)
}

/// Interpret a user-entered position within a known playable interval.
pub fn seek_position(value: &str, duration: f64) -> Result<f64, &'static str> {
    let position = parse_time(value).ok_or("请输入秒数或时:分:秒，例如 1:23.5。")?;
    if !duration.is_finite() || duration <= 0. {
        return Err("当前无法确定播放时长。");
    }
    if position > duration {
        return Err("时间超过了播放时长。");
    }
    Ok(position)
}

pub fn abbreviated_count(count: u64) -> String {
    const WAN: u64 = 10_000;
    const YI: u64 = WAN * WAN;

    if count < WAN {
        return count.to_string();
    }
    let (step, unit) = if count >= YI - WAN / 20 {
        (YI / 10, "亿")
    } else {
        (WAN / 10, "万")
    };
    let tenths = count / step + u64::from(count % step >= step / 2);
    let whole = tenths / 10;
    match tenths % 10 {
        0 => format!("{whole}{unit}"),
        digit => format!("{whole}.{digit}{unit}"),
    }
}

pub fn format_bytes(value: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = KIB * 1024;
    const GIB: u64 = MIB * 1024;
    if value >= GIB {
        format!("{:.2} GiB", value as f64 / GIB as f64)
    } else if value >= MIB {
        format!("{:.1} MiB", value as f64 / MIB as f64)
    } else if value >= KIB {
        format!("{:.1} KiB", value as f64 / KIB as f64)
    } else {
        format!("{value} B")
    }
}

pub fn grouped_count(count: u64) -> String {
    let digits = count.to_string();
    let mut grouped = String::with_capacity(digits.len() + (digits.len() - 1) / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_highlights_repeated_matches_at_utf8_boundaries() {
        let word = "听绿光Live和绿光LIVE";
        let hits = search_matches(word, "绿光live");
        assert_eq!(
            hits.into_iter().map(|range| &word[range]).collect::<Vec<_>>(),
            ["绿光Live", "绿光LIVE"]
        );
        assert!(search_matches(word, "").is_empty());
    }

    #[test]
    fn parses_seconds_and_clock_values_to_the_same_time() {
        assert_eq!(parse_time("62.25"), Some(62.25));
        assert_eq!(parse_time("1:02.25"), Some(62.25));
        assert_eq!(parse_time("1: 02.375"), Some(62.375));
        assert_eq!(parse_time("0： 1： 02.375"), Some(62.375));
        assert_eq!(parse_time("1: .02375"), None);
        assert_eq!(parse_time("1：.02375"), None);
        assert_eq!(parse_time(".5"), Some(0.5));
        assert_eq!(parse_time("1:0 2.375"), None);
        assert_eq!(parse_time("1:01:02.25"), Some(3662.25));
        assert_eq!(parse_time(&format_time(59.9999)), Some(60.));
        assert_eq!(parse_time("0:60"), None);
        assert_eq!(parse_time("NaN"), None);
    }

    #[test]
    fn seek_entry_respects_the_current_media_limit() {
        assert_eq!(seek_position(" 0:59.875 ", 59.875), Ok(59.875));
        assert!(seek_position("60", 59.875).is_err());
        assert!(seek_position("2:60:00", 4.0 * 3600.).is_err());
        assert!(seek_position("-1", 62.).is_err());
        assert!(seek_position("1", f64::NAN).is_err());
    }

    #[test]
    fn supporter_details_follow_the_playing_source() {
        use app_core::SupporterAccess::*;
        let preview = PlaybackAccess::Partial {
            available: Duration::from_millis(999991),
            total: Duration::from_millis(4137795),
            reason: PartialReason::SupporterPreview,
        };
        assert!(supporter_info(Unspecified, None).is_none());
        assert_eq!(
            supporter_info(Unspecified, Some(preview)).as_deref(),
            Some("试看 16:40 / 全片 1:08:58")
        );
        assert_eq!(
            supporter_info(Preview, Some(PlaybackAccess::Full)).as_deref(),
            Some("已解锁全片")
        );
    }

    #[test]
    fn partial_source_shows_nearest_seconds_and_preserves_hours() {
        let mut source = PartialSource::from_access(PlaybackAccess::Partial {
            available: Duration::from_millis(999991),
            total: Duration::from_millis(4137795),
            reason: PartialReason::SupporterPreview,
        })
        .unwrap();
        assert_eq!(source.notice(), "充电专属试看 16:40 · 不记录进度");
        assert_eq!(source.duration(), "可播放 16:40 · 全片 1:08:58");
        assert_eq!(source.ending(), "试看结束");
        source.reason = PartialReason::Unknown;
        assert_eq!(source.ending(), "当前片段已播完");
        assert_eq!(source.label(), "片源不完整");
        assert!(PartialSource::from_access(PlaybackAccess::Full).is_none());
    }

    #[test]
    fn elapsed_time_switches_to_hours_at_the_exact_boundary() {
        assert_eq!(clock(0), "00:00");
        assert_eq!(clock(3599), "59:59");
        assert_eq!(clock(3600), "1:00:00");
        assert_eq!(clock(90_000), "25:00:00");
    }

    #[test]
    fn counts_round_to_one_decimal_and_omit_trailing_zeroes() {
        for (count, expected) in [
            (0, "0"),
            (9_999, "9999"),
            (10_000, "1万"),
            (10_001, "1万"),
            (10_500, "1.1万"),
            (484_410, "48.4万"),
            (55_134_000, "5513.4万"),
            (99_999_499, "9999.9万"),
            (99_999_500, "1亿"),
            (100_000_000, "1亿"),
            (123_000_000, "1.2亿"),
        ] {
            assert_eq!(abbreviated_count(count), expected, "{count}");
        }
        assert_eq!(grouped_count(123_456_789), "123,456,789");
        assert_eq!(format_bytes(2048), "2.0 KiB");
        assert_eq!(format_bytes(1 << 20), "1.0 MiB");
        assert_eq!(format_bytes(1 << 30), "1.00 GiB");
    }

    #[test]
    fn published_label_uses_elapsed_time_across_new_year_and_omits_current_year() {
        use chrono::{TimeDelta, TimeZone};
        let new_year = Local.with_ymd_and_hms(2026, 1, 1, 1, 30, 0).unwrap();
        for (seconds, expected) in [
            (0, "刚刚"),
            (59, "刚刚"),
            (60, "1分钟前"),
            (3599, "59分钟前"),
            (3600, "1小时前"),
            (10800, "3小时前"),
            (86399, "23小时前"),
            (86400, "2025-12-31"),
        ] {
            assert_eq!(published_label(new_year - TimeDelta::seconds(seconds), new_year), expected);
        }
        let now = Local.with_ymd_and_hms(2026, 12, 19, 14, 30, 0).unwrap();
        assert_eq!(published_label(now - TimeDelta::hours(24), now), "12-18");
        let old = Local.with_ymd_and_hms(2022, 7, 25, 14, 30, 0).unwrap();
        assert_eq!(published_label(old, now), "2022-07-25");
    }

    #[test]
    fn history_duration_handles_completed_unknown_and_partial_playback() {
        let total = Some(Duration::from_secs(775));
        assert_eq!(
            history_duration(total, Some(Progress::Elapsed(Duration::from_secs(61)))).as_deref(),
            Some("01:01/12:55")
        );
        assert_eq!(
            history_duration(total, Some(Progress::Completed)).as_deref(),
            Some("12:55/12:55")
        );
        assert_eq!(history_duration(Some(Duration::ZERO), Some(Progress::Completed)), None);
        assert_eq!(history_duration(None, None), None);
    }

    #[test]
    fn anime_details_keep_dates_and_episode_information() {
        assert_eq!(
            compact_pgc_details(&["2021年12月25日上映 · 9.6亿次播放".into()], BrowseKind::Anime),
            "2021年12月25日上映 · 9.6亿播放",
        );
        assert_eq!(
            compact_pgc_details(
                &["19:30".into(), "第12话".into(), "延期至1月6日".into()],
                BrowseKind::Anime,
            ),
            "19:30 · 第12话 · 延期至1月6日",
        );
    }

    #[test]
    fn film_details_fit_a_short_metadata_line() {
        assert_eq!(
            compact_pgc_details(&["2021年12月25日上映 · 837.4万追剧".into()], BrowseKind::Film),
            "2021 · 837.4万追剧",
        );
        assert_eq!(
            compact_pgc_details(&["全16集".into(), "9.6亿次播放".into()], BrowseKind::Film),
            "全16集 · 9.6亿播放",
        );
        assert_eq!(
            compact_pgc_details(&["看到第3集".into(), "尚未上映".into()], BrowseKind::Film),
            "看到第3集 · 尚未上映",
        );
    }

    #[test]
    fn menu_lists_each_playable_quality_once_in_descending_order() {
        use app_core::streams::{AudioTrack, AudioTranslation, Codec, VideoFormat, VideoSource};

        let mut cat = StreamCatalog {
            volume: None,
            video: vec![],
            audio: [30216, 30280]
                .into_iter()
                .map(|quality| AudioTrack {
                    key: None,
                    quality,
                    label: String::new(),
                    bitrate_bps: None,
                    urls: vec![],
                })
                .collect(),
            translations: vec![],
            translation: AudioTranslation::Off,
            access: PlaybackAccess::Full,
            advertised_formats: vec![],
            account_uid: None,
            pgc_segments: vec![],
            resume_position: None,
            referer: String::new(),
        };
        for quality in [80, 64, 32, 16] {
            for codec in [Codec::Avc, Codec::Hevc] {
                cat.add_video(
                    quality,
                    String::new(),
                    Some(codec),
                    VideoSource {
                        manifest: Default::default(),
                        segments: vec![],
                        separate_audio: true,
                    },
                );
            }
        }
        for track in &mut cat.video {
            if track.quality == 16 {
                track.quality = 112;
            }
        }
        cat.advertised_formats.push(VideoFormat {
            quality: 120,
            label: "4K".into(),
            availability: QualityAvailability::Membership,
        });
        assert_eq!(
            playable_video_qualities(&cat).collect::<Vec<_>>(),
            [(112, "1080P+"), (80, "1080P"), (64, "720P"), (32, "480P")]
        );
    }

    mod property_tests {
        use super::*;
        use app_core::streams::{AudioTranslation, Codec, VideoFormat, VideoSource};
        use proptest::prelude::*;
        use std::collections::{HashMap, HashSet};

        fn parse_abbreviated_u128(text: &str) -> u128 {
            let (digits, unit_scale, tenth_scale) = if let Some(s) = text.strip_suffix('亿') {
                (s, 100_000_000u128, 10_000_000u128)
            } else if let Some(s) = text.strip_suffix('万') {
                (s, 10_000u128, 1_000u128)
            } else {
                return text.parse::<u128>().unwrap();
            };
            match digits.split_once('.') {
                Some((whole, frac)) => {
                    whole.parse::<u128>().unwrap() * unit_scale
                        + frac.parse::<u128>().unwrap() * tenth_scale
                }
                None => digits.parse::<u128>().unwrap() * unit_scale,
            }
        }

        fn arb_time_input() -> impl Strategy<Value = String> {
            prop_oneof![
                "\\PC{0,32}",
                Just("NaN".into()),
                Just("inf".into()),
                Just("-inf".into()),
                Just("-1".into()),
                Just("-0.0".into()),
                Just("1:60".into()),
                Just("1:60:00".into()),
                Just("1:2:3:4".into()),
                Just("1：.5".into()),
                Just("0： 1： 02.375".into()),
                Just("18446744073709551615:59:59".into()),
                (0u64..=100, 0u64..=65, 0u64..=65).prop_map(|(h, m, s)| format!("{h}:{m:02}:{s:02}")),
            ]
        }

        fn arb_duration_f64() -> impl Strategy<Value = f64> {
            prop_oneof![
                Just(f64::NAN),
                Just(f64::INFINITY),
                Just(f64::NEG_INFINITY),
                Just(-1.0),
                Just(0.0),
                0.001f64..=500_000.0,
            ]
        }

        fn arb_quality_code() -> impl Strategy<Value = u32> {
            prop_oneof![
                Just(129u32),
                Just(127u32),
                Just(126u32),
                Just(125u32),
                Just(120u32),
                Just(116u32),
                Just(112u32),
                Just(100u32),
                Just(80u32),
                Just(74u32),
                Just(64u32),
                Just(32u32),
                Just(16u32),
                Just(6u32),
                Just(50u32),
                Just(200u32),
            ]
        }

        fn arb_codec() -> impl Strategy<Value = Option<Codec>> {
            prop_oneof![
                Just(None),
                Just(Some(Codec::Avc)),
                Just(Some(Codec::Hevc)),
                Just(Some(Codec::Av1)),
            ]
        }

        fn arb_availability() -> impl Strategy<Value = QualityAvailability> {
            prop_oneof![
                Just(QualityAvailability::Playable),
                Just(QualityAvailability::Membership),
                Just(QualityAvailability::SignIn),
                Just(QualityAvailability::Unavailable),
            ]
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 96,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn search_matches_returns_valid_non_overlapping_ascii_case_insensitive_spans(
                prefix in "\\PC{0,12}",
                needle in "\\PC{0,8}",
                middle in "\\PC{0,8}",
                suffix in "\\PC{0,12}",
                flip_case in any::<bool>(),
            ) {
                let query = if flip_case {
                    needle
                        .chars()
                        .map(|c| {
                            if c.is_ascii_lowercase() {
                                c.to_ascii_uppercase()
                            } else {
                                c.to_ascii_lowercase()
                            }
                        })
                        .collect()
                } else {
                    needle.clone()
                };
                let word = format!("{prefix}{needle}{middle}{needle}{suffix}");
                let hits = search_matches(&word, &query);
                if query.is_empty() {
                    prop_assert!(hits.is_empty());
                    return Ok(());
                }
                let mut prev_end = 0;
                for range in hits {
                    prop_assert!(range.start < range.end);
                    prop_assert!(range.end <= word.len());
                    prop_assert!(word.is_char_boundary(range.start));
                    prop_assert!(word.is_char_boundary(range.end));
                    prop_assert!(prev_end <= range.start);
                    prop_assert!(word[range.clone()].eq_ignore_ascii_case(&query));
                    prev_end = range.end;
                }
            }

            #[test]
            fn clock_follow_elapsed_and_format_time_round_trip_through_parse_time(
                secs in 0u64..=10_000_000,
                millis in 0u64..=360_000_000,
            ) {
                prop_assert_eq!(parse_time(&clock(secs)), Some(secs as f64));
                prop_assert_eq!(
                    parse_time(&format_follow_elapsed(Duration::from_secs(secs))),
                    Some(secs as f64),
                );
                let pos = millis as f64 / 1000.0;
                let parsed = parse_time(&format_time(pos));
                prop_assert!(parsed.is_some_and(|p| (p - pos).abs() < 1e-9));
            }

            #[test]
            fn parse_time_and_seek_position_handle_adversarial_inputs(
                input in arb_time_input(),
                duration in arb_duration_f64(),
            ) {
                let parsed = parse_time(&input);
                if let Some(t) = parsed {
                    prop_assert!(t.is_finite() && t >= 0.0);
                }
                let seek = seek_position(&input, duration);
                match (parsed, duration.is_finite() && duration > 0.0) {
                    (Some(p), true) if p <= duration => prop_assert_eq!(seek, Ok(p)),
                    _ => prop_assert!(seek.is_err()),
                }
            }

            #[test]
            fn count_and_byte_formatters_preserve_format_and_monotonicity(
                a in prop_oneof![
                    any::<u64>(),
                    9_990u64..=10_020,
                    99_999_490u64..=100_000_020,
                ],
                b in prop_oneof![
                    any::<u64>(),
                    9_990u64..=10_020,
                    99_999_490u64..=100_000_020,
                ],
            ) {
                let grouped = grouped_count(a);
                prop_assert_eq!(grouped.replace(',', ""), a.to_string());
                let groups: Vec<_> = grouped.split(',').collect();
                prop_assert!((1..=3).contains(&groups[0].len()));
                for group in &groups[1..] {
                    prop_assert_eq!(group.len(), 3);
                }

                let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                let s_lo = abbreviated_count(lo);
                let s_hi = abbreviated_count(hi);
                prop_assert!(!s_lo.ends_with(".0万") && !s_lo.ends_with(".0亿"));
                prop_assert!(!s_hi.ends_with(".0万") && !s_hi.ends_with(".0亿"));
                prop_assert!(parse_abbreviated_u128(&s_lo) <= parse_abbreviated_u128(&s_hi));

                let formatted_bytes = format_bytes(a);
                let (num, unit) = formatted_bytes.split_once(' ').unwrap();
                prop_assert!(matches!(unit, "B" | "KiB" | "MiB" | "GiB"));
                let parsed_num = num.parse::<f64>().unwrap();
                prop_assert!(parsed_num.is_finite() && parsed_num >= 0.0);
            }

            #[test]
            fn playable_video_qualities_dedups_sorts_descending_and_maps_labels(
                tracks in prop::collection::vec((arb_quality_code(), arb_codec(), "[a-zA-Z0-9]{0,6}"), 0..=16),
                advertised in prop::collection::vec((arb_quality_code(), "[a-zA-Z0-9]{0,6}", arb_availability()), 0..=12),
            ) {
                let mut cat = StreamCatalog {
                    volume: None,
                    video: vec![],
                    audio: vec![],
                    translations: vec![],
                    translation: AudioTranslation::Off,
                    access: PlaybackAccess::Full,
                    advertised_formats: vec![],
                    account_uid: None,
                    pgc_segments: vec![],
                    resume_position: None,
                    referer: String::new(),
                };
                let mut seen_all = HashSet::new();
                let mut expected_playable = HashMap::new();

                for (quality, codec, label) in tracks {
                    if seen_all.insert(quality) {
                        expected_playable.insert(quality, label.clone());
                    }
                    cat.add_video(
                        quality,
                        label,
                        codec,
                        VideoSource {
                            manifest: Default::default(),
                            segments: vec![],
                            separate_audio: true,
                        },
                    );
                }
                for (quality, label, availability) in advertised {
                    if seen_all.insert(quality) && availability == QualityAvailability::Playable {
                        expected_playable.insert(quality, label.clone());
                    }
                    cat.advertised_formats.push(VideoFormat { quality, label, availability });
                }

                let output: Vec<_> = playable_video_qualities(&cat).collect();
                for pair in output.windows(2) {
                    prop_assert!(pair[0].0 > pair[1].0);
                }
                let out_ids: HashSet<u32> = output.iter().map(|&(q, _)| q).collect();
                let expected_ids: HashSet<u32> = expected_playable.keys().copied().collect();
                prop_assert_eq!(out_ids, expected_ids);
                for (q, label) in output {
                    let fallback = &expected_playable[&q];
                    prop_assert_eq!(label, video_label(q, fallback));
                }
            }
        }
    }
}
