//! Comments and caption text are read independently. A delayed comment
//! segment must not hold the catalog, cancel a track, or suppress captions.
use std::{collections::VecDeque, num::NonZeroU64, ops::Range, sync::Arc};

use app_core::{
    Application,
    accounts::{Identity, Purpose},
    danmaku::{Danmaku, Mode, Segment, UserHash},
    links::Bvid,
};
use serde::Serialize;

use crate::{
    captions::{Captions, Subtitle},
    comments::Comments,
    preferences::subtitles::CaptionStyle,
};

// Bound both the unfiltered search space and the much smaller display list.
// 12 s fixed speed across a viewport plus a 1.5-viewport glyph, with seek
// headroom. The earliest possible 5 s group start is held in the raw range.
const HISTORY_MS: u64 = 36_000;
const CANDIDATES_PER_SECOND: usize = 64;
const ADMITTED_PER_SECOND: usize = 8;

struct Chunk {
    data: Arc<[Danmaku]>,
    range: Range<usize>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    #[serde(skip)]
    pub id: NonZeroU64,
    pub time_ms: u64,
    pub mode: &'static str,
    pub text: String,
    pub color: u32,
    own: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Style {
    pub scale: u16,
    pub weight: u16,
    pub line_height: u16,
    pub outline: u16,
    pub opacity: u16,
    pub area: u16,
    scroll_ms: u16,
    fixed_ms: u16,
    fixed_speed: bool,
    massive: bool,
}

impl Style {
    pub fn new(settings: &Comments, fullscreen: bool) -> Self {
        let p = settings.prefs();
        let standard = danmaku_core::preferences::Prefs::default();
        let (size, default) = if fullscreen {
            (p.fullscreen_font_size, standard.fullscreen_font_size)
        } else {
            (p.font_size, standard.font_size)
        };
        Self {
            scale: size * 100 / default,
            weight: p.font_weight,
            line_height: p.line_height,
            outline: p.outline,
            opacity: p.opacity,
            area: p.area,
            scroll_ms: p.scroll_duration * 100,
            fixed_ms: p.fixed_duration * 100,
            fixed_speed: p.fixed_speed,
            massive: p.massive,
        }
    }
}

pub struct Window {
    start_ms: u64,
    end_ms: u64,
    chunks: Vec<Chunk>,
    owner: Option<NonZeroU64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Timeline<'a> {
    id: i64,
    start_ms: u64,
    end_ms: u64,
    danmaku: &'a [Comment],
    style: Style,
    caption_scale: u16,
    caption_style: CaptionStyle,
    subtitles: Vec<Subtitle>,
}

#[derive(Clone)]
pub struct Display {
    pub settings: Comments,
    pub cloud: Option<Arc<crate::comments::cloud::CloudRules>>,
    pub fullscreen: bool,
    pub offset_ms: i32,
    pub caption_scale: u16,
    pub caption_style: CaptionStyle,
}

pub struct Frame {
    pub json: String,
    pub comments: Arc<[Comment]>,
    pub captions: usize,
    pub refresh_ms: u64,
}

impl Window {
    pub fn at(position: u64) -> Self {
        Self {
            start_ms: position.saturating_sub(HISTORY_MS),
            end_ms: position.saturating_add(60_000),
            chunks: Vec::new(),
            owner: None,
        }
    }

    pub fn covers(&self, position: u64) -> bool {
        self.start_ms <= position && position < self.end_ms
    }

    pub fn frame(
        &self,
        id: i64,
        position: u64,
        captions: Option<&Captions>,
        display: Display,
    ) -> Result<Frame, String> {
        let Display {
            offset_ms,
            settings,
            cloud,
            fullscreen,
            caption_scale,
            caption_style,
        } = display;
        let start_ms = position.saturating_sub(10_000);
        let end_ms = position.saturating_add(60_000);
        let mut subtitles =
            captions.map_or_else(Vec::new, |c| c.window(start_ms, end_ms, offset_ms));
        // Dense karaoke or malformed input may fill the platform budget
        // within the look-behind. Prioritize the actual playback position.
        if let Some(captions) = captions
            && subtitles.len() == crate::captions::MAX_WINDOW
            && subtitles.last().is_some_and(|c| c.end_ms <= position)
        {
            subtitles = captions.window(position, end_ms, offset_ms);
        }
        let mut refresh_ms = position.saturating_add(45_000);
        if subtitles.len() == crate::captions::MAX_WINDOW
            && let Some(last) = subtitles.last()
        {
            refresh_ms = refresh_ms.min(
                last.end_ms
                    .saturating_sub(1_000)
                    .max(position.saturating_add(1)),
            );
        }
        let danmaku = if self.covers(position) {
            self.display_comments(&settings, cloud.as_deref())
        } else {
            Vec::new()
        };
        let mut timeline = Timeline {
            id,
            start_ms: start_ms.min(self.start_ms),
            end_ms,
            danmaku: &danmaku,
            style: Style::new(&settings, fullscreen),
            caption_scale,
            caption_style,
            subtitles,
        };
        let encode = |timeline: &Timeline<'_>| {
            serde_json::to_string(timeline).map_err(|_| "无法生成字幕时间轴")
        };
        let mut json = encode(&timeline)?;
        // Keep both native overlay decoders within one MiB even for text
        // that expands during JSON escaping. The reader keeps full lines.
        if json.len() > 1 << 20 {
            for cue in &mut timeline.subtitles {
                if let Some((at, _)) = cue.text.char_indices().nth(180) {
                    cue.text.truncate(at);
                }
            }
            json = encode(&timeline)?;
        }
        if json.len() > 1 << 20 {
            return Err("字幕窗口过大".into());
        }
        Ok(Frame {
            json,
            captions: timeline.subtitles.len(),
            comments: danmaku.into(),
            refresh_ms,
        })
    }
}

enum Origin {
    Network {
        bvid: Bvid,
        cid: NonZeroU64,
    },
    Offline {
        queue: crate::downloads::Downloads,
        key: app_core::offline::Key,
        comments: Option<Arc<[Danmaku]>>,
    },
}

pub struct OverlayLoader {
    origin: Origin,
    segments: VecDeque<(u64, Arc<[Danmaku]>)>,
}

impl OverlayLoader {
    pub fn new(bvid: Bvid, cid: NonZeroU64) -> Self {
        Self {
            origin: Origin::Network { bvid, cid },
            segments: VecDeque::new(),
        }
    }

    pub fn local(queue: crate::downloads::Downloads, local: &crate::catalog::Local) -> Self {
        Self {
            origin: Origin::Offline {
                queue,
                key: local.key.clone(),
                comments: None,
            },
            segments: VecDeque::new(),
        }
    }

    pub fn window(&mut self, app: &Application, position_ms: u64) -> Result<Window, String> {
        let mut timeline = Window::at(position_ms);
        if let Some(Identity::Saved(id)) = app
            .accounts()
            .ok()
            .and_then(|accounts| accounts.selected(Purpose::Main).ok())
        {
            timeline.owner = Some(id);
        }
        let (bvid, cid) = match &mut self.origin {
            Origin::Offline {
                queue,
                key,
                comments,
                ..
            } => {
                let items = comments.get_or_insert_with(|| {
                    queue
                        .danmaku(key)
                        .map(|segment| normalize(segment, None, 72_000))
                        .unwrap_or_default()
                });
                extend_window(&mut timeline, items);
                return Ok(timeline);
            }
            Origin::Network { bvid, cid, .. } => (bvid, *cid),
        };
        let first = timeline.start_ms.saturating_sub(5000) / 360_000 + 1;
        let last = (timeline.end_ms - 1) / 360_000 + 1;
        for index in first..=last {
            if let Some((_, items)) = self.segments.iter().find(|(cached, _)| *cached == index) {
                extend_window(&mut timeline, items);
                continue;
            }
            let account = app.playback_account().map_err(|e| e.to_string())?;
            let result = app
                .danmaku()
                .danmaku_segment(bvid, cid, index, account.cookie.as_ref());
            let items = match result {
                Ok(Some(segment)) => normalize(segment, Some(index), 360 * CANDIDATES_PER_SECOND),
                Ok(None) => Arc::from([]),
                Err(_) if !timeline.chunks.is_empty() => {
                    continue;
                }
                Err(error) => return Err(error.to_string()),
            };
            extend_window(&mut timeline, &items);
            if self.segments.len() == 2 {
                self.segments.pop_front();
            }
            self.segments.push_back((index, items));
        }
        Ok(timeline)
    }
}

fn normalize(mut segment: Segment, index: Option<u64>, limit: usize) -> Arc<[Danmaku]> {
    segment
        .comments
        .sort_by_key(|c| (c.position, std::cmp::Reverse(c.weight), c.id));
    let mut bucket = u64::MAX;
    let mut count = 0;
    segment
        .comments
        .into_iter()
        .filter(|row| {
            if !matches!(
                row.mode,
                Mode::Scroll | Mode::Top | Mode::Bottom | Mode::Reverse
            ) {
                return false;
            }
            let second = row.position.as_secs();
            if index.is_some_and(|n| second / 360 + 1 != n) {
                return false;
            }
            if second != bucket {
                bucket = second;
                count = 0;
            }
            count += 1;
            count <= CANDIDATES_PER_SECOND
        })
        .take(limit)
        .collect()
}

fn extend_window(window: &mut Window, items: &Arc<[Danmaku]>) {
    let start = window.start_ms.saturating_sub(5000);
    let first = items.partition_point(|c| c.position.as_millis() < u128::from(start));
    let last = items.partition_point(|c| c.position.as_millis() < u128::from(window.end_ms));
    if first < last {
        window.chunks.push(Chunk {
            data: items.clone(),
            range: first..last,
        });
    }
}

impl Window {
    fn display_comments(
        &self,
        settings: &Comments,
        cloud: Option<&crate::comments::cloud::CloudRules>,
    ) -> Vec<Comment> {
        let prefs = settings.prefs();
        let rows = self
            .chunks
            .iter()
            .flat_map(|chunk| &chunk.data[chunk.range.clone()]);
        let cloud =
            cloud.filter(|rules| settings.sync_rules() && Some(rules.data.owner) == self.owner);
        let cues = settings.filter().select_with_cloud(
            rows,
            prefs,
            self.owner.map(UserHash::from_uid),
            cloud,
        );
        let mut second = u64::MAX;
        let mut count = 0;
        cues.into_iter()
            .filter_map(|group| {
                let row = group.row;
                let time_ms = u64::try_from(row.position.as_millis()).ok()?;
                if time_ms < self.start_ms {
                    return None;
                }
                let mode = match row.mode {
                    Mode::Top | Mode::Bottom if prefs.fixed_to_scroll => "scroll",
                    Mode::Top => "top",
                    Mode::Bottom => "bottom",
                    Mode::Reverse => "reverse",
                    Mode::Scroll => "scroll",
                    _ => return None,
                };
                if time_ms / 1000 != second {
                    second = time_ms / 1000;
                    count = 0;
                }
                if count >= ADMITTED_PER_SECOND {
                    return None;
                }
                count += 1;
                let mut text: String = row.display_text().chars().take(120).collect();
                if group.count > 1 {
                    text.push_str(&format!("  ×{}", group.count));
                }
                Some(Comment {
                    id: row.id,
                    time_ms,
                    mode,
                    text,
                    color: row.color & 0xffffff,
                    own: group.own,
                })
            })
            .take(800)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comments::{Control, Rule};
    use std::time::Duration;

    fn row(id: u64, ms: u64, text: &str) -> Danmaku {
        Danmaku {
            id: NonZeroU64::new(id).unwrap(),
            position: Duration::from_millis(ms),
            mode: Mode::Scroll,
            font_size: None,
            color: 0xffffff,
            colorful: false,
            likes: 0,
            user_hash: None,
            text: text.into(),
            advanced: None,
            picture: None,
            weight: 1,
        }
    }
    fn rows(items: Vec<Danmaku>, segment: u64) -> Arc<[Danmaku]> {
        normalize(
            Segment {
                closed: false,
                comments: items,
            },
            Some(segment),
            360 * CANDIDATES_PER_SECOND,
        )
    }

    #[test]
    fn adjacent_segments_merge_once_and_changes_reuse_the_same_input() {
        let before = rows(vec![row(2, 360000, "overlap"), row(1, 359999, "same")], 1);
        let after = rows(
            vec![
                row(2, 360000, "same"),
                row(3, 365000, "same"),
                row(4, 420000, "outside"),
            ],
            2,
        );
        let mut window = Window::at(360000);
        extend_window(&mut window, &before);
        extend_window(&mut window, &after);
        let mut config = Comments::default();
        assert_eq!(window.display_comments(&config, None).len(), 3);
        Control::Merge.apply(&mut config, 1);
        let selected = window.display_comments(&config, None);
        assert_eq!(selected.len(), 2);
        assert_eq!(selected[0].text, "same  ×2");
        assert_eq!(selected[1].time_ms, 365000);
        config
            .edit_rule(None, Some(Rule::Keyword("same".into())))
            .unwrap();
        assert!(window.display_comments(&config, None).is_empty());
        config.edit_rule(Some(0), None).unwrap();
        assert_eq!(window.display_comments(&config, None).len(), 2);
        assert_eq!(Arc::strong_count(&before), 2);
    }

    #[test]
    fn cloud_rules_are_applied_before_merge_and_never_cross_account_boundaries() {
        use crate::comments::cloud::CloudRules;
        use app_core::danmaku::{AccountRule, BlockRule, BlockRules};
        let uid = NonZeroU64::MIN;
        let hidden = UserHash::new(100);
        let mut user = row(4, 4, "by user");
        user.user_hash = Some(hidden);
        let mut window = Window::at(0);
        window.owner = Some(uid);
        extend_window(
            &mut window,
            &rows(
                vec![
                    row(1, 1, "LOCAL"),
                    row(2, 2, "Spoiler"),
                    row(3, 3, "kept"),
                    user,
                ],
                1,
            ),
        );
        let mut settings = Comments::default();
        settings
            .edit_rule(None, Some(Rule::Keyword("LOCAL".into())))
            .unwrap();
        let rules = CloudRules::compile(BlockRules {
            owner: uid,
            rules: [
                BlockRule::Regex("/spoiler/i".into()),
                BlockRule::User(hidden),
            ]
            .map(|value| AccountRule { id: None, value })
            .into(),
            synced_at: std::time::SystemTime::now(),
            valid_for: std::time::Duration::from_secs(30),
        });
        assert_eq!(window.display_comments(&settings, Some(&rules)).len(), 3);
        settings.set_sync_rules(true);
        let result = window.display_comments(&settings, Some(&rules));
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].text, "kept");
        window.owner = NonZeroU64::new(2);
        assert_eq!(window.display_comments(&settings, Some(&rules)).len(), 3);
        window.owner = None;
        assert_eq!(window.display_comments(&settings, Some(&rules)).len(), 3);
    }

    #[test]
    fn filtering_before_admission_and_conversion_do_not_leak_private_fields() {
        let mut items: Vec<_> = (1..=20).map(|n| row(n, n, "hidden")).collect();
        let mut own = row(21, 25, "visible");
        let uid = NonZeroU64::new(123456789).unwrap();
        own.user_hash = Some(UserHash::from_uid(uid));
        own.mode = Mode::Top;
        items.push(own);
        let mut window = Window::at(0);
        window.owner = Some(uid);
        extend_window(&mut window, &rows(items, 1));
        let mut settings = Comments::default();
        assert_eq!(window.display_comments(&settings, None).len(), 8);
        settings
            .edit_rule(None, Some(Rule::Regex("^hid".into())))
            .unwrap();
        Control::Convert.apply(&mut settings, 1);
        Control::Opacity.apply(&mut settings, 1);
        let frame = window
            .frame(
                1,
                0,
                None,
                Display {
                    settings: settings.clone(),
                    cloud: None,
                    fullscreen: false,
                    offset_ms: 0,
                    caption_scale: 100,
                    caption_style: Default::default(),
                },
            )
            .unwrap();
        assert_eq!(frame.comments.len(), 1);
        assert_eq!(frame.comments[0].time_ms, 25);
        assert_eq!(frame.comments[0].text, "visible");
        assert_eq!(frame.comments[0].mode, "scroll");
        assert!(!frame.json.contains("123456789") && !frame.json.contains("hid"));
        let data: serde_json::Value = serde_json::from_str(&frame.json).unwrap();
        assert_eq!(data["style"]["opacity"], 40);
        assert_eq!(data["style"]["scrollMs"], 7000);
        assert_eq!(data["danmaku"][0]["mode"], "scroll");
        assert_eq!(data["danmaku"][0]["own"], true);
        Control::Top.apply(&mut settings, 1);
        assert!(window.display_comments(&settings, None).is_empty());
    }
}
