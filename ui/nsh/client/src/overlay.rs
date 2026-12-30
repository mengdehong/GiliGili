//! Comments and caption text are read independently. A delayed comment
//! segment must not hold the catalog, cancel a track, or suppress captions.
use media_core::time::Instant;
use std::{
    collections::{HashSet, VecDeque},
    num::NonZeroU64,
    ops::Range,
    sync::Arc,
    time::Duration,
};

use app_core::{
    Application,
    accounts::{Identity, Purpose},
    danmaku::{Advanced, Coordinate, Danmaku, Mode, Segment, Trajectory, UserHash},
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
pub const SEEK_BACK_MS: u64 = 6000;
const HISTORY_MS: u64 = 30_000 + SEEK_BACK_MS;
const CANDIDATES_PER_SECOND: usize = 64;
const ADVANCED_CANDIDATES_PER_SECOND: usize = 64;
const ADMITTED_PER_SECOND: usize = 8;
const MAX_REGULAR: usize = 800;
const MAX_ADVANCED: usize = danmaku_core::advanced::MAX_ITEMS;
const MAX_ADVANCED_MS: u64 = 60_000;

#[derive(Clone)]
struct Chunk {
    data: Arc<[Danmaku]>,
    range: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TrajectoryPayload {
    Line {
        #[serde(rename = "fromX")]
        from_x: f32,
        #[serde(rename = "fromXRel")]
        from_x_rel: bool,
        #[serde(rename = "fromY")]
        from_y: f32,
        #[serde(rename = "fromYRel")]
        from_y_rel: bool,
        #[serde(rename = "toX")]
        to_x: f32,
        #[serde(rename = "toXRel")]
        to_x_rel: bool,
        #[serde(rename = "toY")]
        to_y: f32,
        #[serde(rename = "toYRel")]
        to_y_rel: bool,
    },
    Path {
        points: Vec<[f32; 2]>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdvancedPayload {
    pub duration_ms: u64,
    pub travel_ms: u64,
    pub delay_ms: u64,
    pub alpha_start: f32,
    pub alpha_end: f32,
    pub ease_in: bool,
    pub outline: bool,
    pub rotate_z: f32,
    pub horizontal_scale: f32,
    pub font_size: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    pub layer_segment: u64,
    pub layer_order: usize,
    pub trajectory: TrajectoryPayload,
}

fn sample_path(
    points: impl Iterator<Item = [f32; 2]>,
    count: usize,
    limit: usize,
) -> Vec<[f32; 2]> {
    if count <= limit {
        return points.collect();
    }
    let mut next = 0;
    points
        .enumerate()
        .filter_map(|(i, point)| {
            if i == next * (count - 1) / (limit - 1) {
                next += 1;
                Some(point)
            } else {
                None
            }
        })
        .collect()
}

fn fit_paths(comments: &mut [Comment]) {
    let paths: Vec<_> = comments
        .iter_mut()
        .filter_map(|comment| match &mut comment.advanced.as_mut()?.trajectory {
            TrajectoryPayload::Path { points } => Some(points),
            TrajectoryPayload::Line { .. } => None,
        })
        .collect();
    let budget = danmaku_core::advanced::MAX_PATH_POINTS;
    if paths.iter().map(|points| points.len()).sum::<usize>() <= budget {
        return;
    }
    let limit = budget / paths.len();
    for points in paths {
        if points.len() > limit {
            *points = sample_path(points.iter().copied(), points.len(), limit);
        }
    }
}

impl AdvancedPayload {
    fn from_row(row: &Danmaku, motion: &Advanced, min_duration_ms: u64) -> Option<Self> {
        if !motion.duration.is_finite() || motion.duration <= 0. {
            return None;
        }
        let duration_ms = (motion.duration * 1000.)
            .round()
            .clamp(1., MAX_ADVANCED_MS as f64) as u64;
        if duration_ms <= min_duration_ms {
            return None;
        }
        let travel_ms = if motion.travel.is_finite() {
            (motion.travel * 1000.).round().clamp(0., 60_000.) as u64
        } else {
            0
        };
        let delay_ms = if motion.delay.is_finite() {
            (motion.delay * 1000.).round().clamp(0., 60_000.) as u64
        } else {
            0
        };
        let coord = |c: Coordinate| match c {
            Coordinate::Absolute(v) => (v, false),
            Coordinate::Relative(v) => (v, true),
        };
        let trajectory = match &motion.trajectory {
            Trajectory::Line { from, to } => {
                let (from_x, from_x_rel) = coord(from[0]);
                let (from_y, from_y_rel) = coord(from[1]);
                let (to_x, to_x_rel) = coord(to[0]);
                let (to_y, to_y_rel) = coord(to[1]);
                TrajectoryPayload::Line {
                    from_x,
                    from_x_rel,
                    from_y,
                    from_y_rel,
                    to_x,
                    to_x_rel,
                    to_y,
                    to_y_rel,
                }
            }
            Trajectory::Path(path) => TrajectoryPayload::Path {
                points: sample_path(path.points(), path.points().count(), 128),
            },
        };
        let alpha_start = if motion.alpha.0.is_finite() {
            motion.alpha.0.clamp(0., 1.)
        } else {
            1.
        };
        let alpha_end = if motion.alpha.1.is_finite() {
            motion.alpha.1.clamp(0., 1.)
        } else {
            alpha_start
        };
        let rotate_z = if motion.rotation.is_finite() {
            motion.rotation
        } else {
            0.
        };
        let horizontal_scale = if motion.horizontal_scale.is_finite() {
            motion.horizontal_scale
        } else {
            1.
        };
        Some(Self {
            duration_ms,
            travel_ms,
            delay_ms,
            alpha_start,
            alpha_end,
            ease_in: motion.ease_in,
            outline: motion.outline,
            rotate_z,
            horizontal_scale,
            font_size: row.font_size.map_or(36, |s| s.get().min(256)),
            family: motion.family.clone(),
            layer_segment: motion.layer.segment,
            layer_order: motion.layer.order,
            trajectory,
        })
    }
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
    pub own: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advanced: Option<AdvancedPayload>,
}

#[cfg(feature = "test-fixtures")]
impl Comment {
    pub fn fixture(id: NonZeroU64, time_ms: u64, text: impl Into<String>) -> Self {
        Self {
            id,
            time_ms,
            mode: "scroll",
            text: text.into(),
            color: 0xffffff,
            own: false,
            advanced: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveComment {
    pub seq: u64,
    pub text: String,
    pub mode: &'static str,
    pub color: u32,
    pub own: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LiveTimeline<'a> {
    id: i64,
    live: bool,
    danmaku: &'a [LiveComment],
    style: Style,
}

pub fn live_frame(
    id: i64,
    comments: &[LiveComment],
    settings: &Comments,
    fullscreen: bool,
) -> Result<String, String> {
    let timeline = LiveTimeline {
        id,
        live: true,
        danmaku: comments,
        style: Style::new(settings, fullscreen),
    };
    let json = serde_json::to_string(&timeline).map_err(|_| "无法生成直播弹幕时间轴")?;
    if json.len() > 1 << 20 {
        return Err("直播弹幕窗口过大".into());
    }
    Ok(json)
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
        Self {
            scale: if fullscreen {
                p.font_scale.fullscreen_scale
            } else {
                p.font_scale.window_scale
            },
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

#[derive(Clone)]
pub struct Window {
    start_ms: u64,
    end_ms: u64,
    chunks: Vec<Chunk>,
    owner: Option<NonZeroU64>,
    recalled: HashSet<NonZeroU64>,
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
    pub advanced: bool,
    pub offset_ms: i32,
    pub caption_scale: u16,
    pub caption_style: CaptionStyle,
}

pub struct Frame {
    pub json: String,
    pub comments: Arc<[Comment]>,
    pub captions: usize,
    pub valid_from_ms: u64,
    pub refresh_ms: u64,
}

impl Window {
    pub fn at(position: u64) -> Self {
        Self {
            start_ms: position.saturating_sub(HISTORY_MS),
            end_ms: position.saturating_add(60_000),
            chunks: Vec::new(),
            owner: None,
            recalled: HashSet::new(),
        }
    }

    fn raw_start_ms(&self) -> u64 {
        self.start_ms
            .saturating_sub(MAX_ADVANCED_MS + SEEK_BACK_MS - HISTORY_MS)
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
            advanced,
            caption_scale,
            caption_style,
        } = display;
        let mut valid_from_ms = position.saturating_sub(SEEK_BACK_MS);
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
            valid_from_ms = position;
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
        let (mut danmaku, mut omitted) = if self.covers(position) {
            self.display_comments_since(
                &settings,
                cloud.as_deref(),
                advanced,
                start_ms.max(self.start_ms),
            )
        } else {
            (Vec::new(), None)
        };
        let first_expiry = |rows: &[Comment]| {
            rows.iter()
                .filter_map(|row| {
                    let duration = row.advanced.as_ref()?.duration_ms;
                    Some(row.time_ms.saturating_add(duration))
                })
                .min()
                .unwrap_or(u64::MAX)
        };
        if omitted.is_some() && first_expiry(&danmaku) <= position {
            valid_from_ms = position;
            (danmaku, omitted) =
                self.display_comments_since(&settings, cloud.as_deref(), advanced, position);
        }
        if let Some(time) = omitted {
            refresh_ms = refresh_ms.min(time.saturating_sub(1000).max(first_expiry(&danmaku)));
        }
        fit_paths(&mut danmaku);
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
            valid_from_ms,
            refresh_ms,
        })
    }
}

enum Origin {
    #[cfg(feature = "test-fixtures")]
    Fixture(Arc<[Danmaku]>),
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WindowRequest {
    Cached,
    Playing,
    Refresh,
}

const SEGMENT_MS: u64 = 360_000;
const REFRESH_INTERVAL: Duration = Duration::from_secs(90);

struct CachedSegment {
    index: u64,
    checked: Instant,
    items: Arc<[Danmaku]>,
}

#[derive(Default)]
struct SegmentCache(VecDeque<CachedSegment>);

impl SegmentCache {
    fn read(
        &mut self,
        index: u64,
        request: WindowRequest,
        now: Instant,
        fetch: impl FnOnce() -> Result<Option<Segment>, String>,
    ) -> Result<Arc<[Danmaku]>, String> {
        let cached = self.0.iter_mut().find(|entry| entry.index == index);
        if let Some(entry) = cached {
            if request == WindowRequest::Cached
                || (request == WindowRequest::Playing
                    && now.duration_since(entry.checked) < REFRESH_INTERVAL)
            {
                return Ok(entry.items.clone());
            }
            entry.checked = now;
            match fetch() {
                Ok(Some(segment)) => entry.items = normalize_online(segment, index),
                Ok(None) => {}
                Err(error) if request == WindowRequest::Refresh => return Err(error),
                Err(_) => log::warn!("danmaku refresh failed for segment {index}, using cache"),
            }
            return Ok(entry.items.clone());
        }
        let items = fetch()?
            .map(|segment| normalize_online(segment, index))
            .unwrap_or_default();
        if self.0.len() == 2 {
            self.0.pop_front();
        }
        self.0.push_back(CachedSegment {
            index,
            checked: now,
            items: items.clone(),
        });
        Ok(items)
    }
}

fn normalize_online(segment: Segment, index: u64) -> Arc<[Danmaku]> {
    normalize(
        segment,
        Some(index),
        (SEGMENT_MS / 1000) as usize * CANDIDATES_PER_SECOND,
    )
}

#[derive(Default, Clone)]
pub struct OverlayEdits {
    sent: Vec<Danmaku>,
    recalled: HashSet<NonZeroU64>,
}

impl OverlayEdits {
    pub fn recall(&mut self, id: NonZeroU64) {
        self.recalled.insert(id);
        self.sent.retain(|row| row.id != id);
    }

    pub fn record_sent(&mut self, row: Danmaku) {
        self.recalled.remove(&row.id);
        if !self.sent.iter().any(|existing| existing.id == row.id) {
            self.sent.push(row);
            self.sent.sort_by_key(|c| (c.position, c.id));
        }
    }

    pub fn apply(&self, window: &Arc<Window>) -> Arc<Window> {
        if self.sent.is_empty() && self.recalled.is_empty() {
            return window.clone();
        }
        let mut updated = window.as_ref().clone();
        updated.recalled.clone_from(&self.recalled);
        if !self.sent.is_empty() {
            extend_window(&mut updated, &self.sent.clone().into());
        }
        Arc::new(updated)
    }
}

pub struct OverlayLoader {
    origin: Origin,
    segments: SegmentCache,
}

impl OverlayLoader {
    #[cfg(feature = "test-fixtures")]
    pub fn fixture(text: &str) -> Self {
        Self {
            origin: Origin::Fixture(Arc::from([fixture_row(1, 1000, text)])),
            segments: SegmentCache::default(),
        }
    }

    pub fn new(bvid: Bvid, cid: NonZeroU64) -> Self {
        Self {
            origin: Origin::Network { bvid, cid },
            segments: SegmentCache::default(),
        }
    }

    pub fn local(queue: crate::downloads::Downloads, local: &crate::catalog::Local) -> Self {
        Self {
            origin: Origin::Offline {
                queue,
                key: local.key.clone(),
                comments: None,
            },
            segments: SegmentCache::default(),
        }
    }

    pub fn window(
        &mut self,
        app: &Application,
        position_ms: u64,
        request: WindowRequest,
    ) -> Result<Window, String> {
        let mut timeline = Window::at(position_ms);
        if let Some(Identity::Saved(id)) = app
            .accounts()
            .ok()
            .and_then(|accounts| accounts.selected(Purpose::Main).ok())
        {
            timeline.owner = Some(id);
        }
        let (bvid, cid) = match &mut self.origin {
            #[cfg(feature = "test-fixtures")]
            Origin::Fixture(rows) => {
                extend_window(&mut timeline, rows);
                return Ok(timeline);
            }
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
        let first = timeline.raw_start_ms() / SEGMENT_MS + 1;
        let current = position_ms / SEGMENT_MS + 1;
        let last = (timeline.end_ms - 1) / SEGMENT_MS + 1;
        for index in first..=last {
            let policy = if index == current {
                request
            } else {
                WindowRequest::Cached
            };
            let result = self.segments.read(index, policy, Instant::now(), || {
                let account = app.playback_account().map_err(|e| e.to_string())?;
                app.danmaku()
                    .danmaku_segment(bvid, cid, index, account.cookie.as_ref())
                    .map_err(|e| e.to_string())
            });
            match result {
                Ok(items) => extend_window(&mut timeline, &items),
                Err(error) if index == current => return Err(error),
                Err(_) => log::warn!("adjacent danmaku segment {index} unavailable"),
            }
        }
        Ok(timeline)
    }
}

fn normalize(mut segment: Segment, index: Option<u64>, limit: usize) -> Arc<[Danmaku]> {
    segment
        .comments
        .sort_by_key(|c| (c.position, std::cmp::Reverse(c.weight), c.id));
    let mut bucket = u64::MAX;
    let mut regular_count = 0;
    let mut advanced_count = 0;
    segment
        .comments
        .into_iter()
        .filter(|row| {
            let is_advanced = matches!(row.mode, Mode::Advanced) && row.advanced.is_some();
            if !is_advanced
                && !matches!(
                    row.mode,
                    Mode::Scroll | Mode::Top | Mode::Bottom | Mode::Reverse
                )
            {
                return false;
            }
            let second = row.position.as_secs();
            if index.is_some_and(|n| second / (SEGMENT_MS / 1000) + 1 != n) {
                return false;
            }
            if second != bucket {
                bucket = second;
                regular_count = 0;
                advanced_count = 0;
            }
            if is_advanced {
                advanced_count += 1;
                advanced_count <= ADVANCED_CANDIDATES_PER_SECOND
            } else {
                regular_count += 1;
                regular_count <= CANDIDATES_PER_SECOND
            }
        })
        .take(limit)
        .collect()
}

fn extend_window(window: &mut Window, items: &Arc<[Danmaku]>) {
    let start = window.raw_start_ms();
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
    #[cfg_attr(not(test), allow(dead_code))]
    fn display_comments(
        &self,
        settings: &Comments,
        cloud: Option<&crate::comments::cloud::CloudRules>,
        allow_advanced: bool,
    ) -> Vec<Comment> {
        self.display_comments_since(settings, cloud, allow_advanced, self.start_ms)
            .0
    }

    fn display_comments_since(
        &self,
        settings: &Comments,
        cloud: Option<&crate::comments::cloud::CloudRules>,
        allow_advanced: bool,
        min_advanced_end_ms: u64,
    ) -> (Vec<Comment>, Option<u64>) {
        let prefs = settings.prefs();
        let rows = self
            .chunks
            .iter()
            .flat_map(|chunk| &chunk.data[chunk.range.clone()])
            .filter(|row| {
                row.mode == Mode::Advanced
                    || row.position.as_millis() >= u128::from(self.start_ms.saturating_sub(5000))
            })
            .filter(|row| !self.recalled.contains(&row.id));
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
        let mut regular_total = 0;
        let mut advanced_total = 0;
        let mut omitted = None;
        let comments = cues
            .into_iter()
            .filter_map(|group| {
                let row = group.row;
                let time_ms = u64::try_from(row.position.as_millis()).ok()?;
                if row.mode == Mode::Advanced {
                    if !allow_advanced || omitted.is_some() {
                        return None;
                    }
                    let motion = row.advanced.as_deref()?;
                    if motion.horizontal_scale.abs() < f32::EPSILON
                        || (motion.alpha.0 <= 0. && motion.alpha.1 <= 0.)
                    {
                        return None;
                    }
                    let payload = AdvancedPayload::from_row(
                        row,
                        motion,
                        min_advanced_end_ms.saturating_sub(time_ms),
                    )?;
                    let text: String = row.display_text().chars().take(240).collect();
                    if text.is_empty() {
                        return None;
                    }
                    if advanced_total == MAX_ADVANCED {
                        omitted = Some(time_ms);
                        return None;
                    }
                    advanced_total += 1;
                    return Some(Comment {
                        id: row.id,
                        time_ms,
                        mode: "advanced",
                        text,
                        color: row.color & 0xffffff,
                        own: group.own,
                        advanced: Some(payload),
                    });
                }
                if regular_total >= MAX_REGULAR || time_ms < self.start_ms {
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
                regular_total += 1;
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
                    advanced: None,
                })
            })
            .collect();
        (comments, omitted)
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
fn fixture_row(id: u64, ms: u64, text: &str) -> Danmaku {
    Danmaku {
        id: NonZeroU64::new(id).unwrap_or(NonZeroU64::MIN),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comments::{Control, Rule};

    use super::fixture_row as row;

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
    fn danmaku_refresh_bypasses_fresh_cache_and_playback_rechecks_only_when_due() {
        use WindowRequest::*;
        let mut cache = SegmentCache::default();
        let now = Instant::now();
        let fetch = |id| {
            Ok(Some(Segment {
                comments: vec![row(id, 1, "new")],
                closed: false,
            }))
        };
        let first = cache.read(1, Playing, now, || Ok(None)).unwrap();
        assert!(first.is_empty());
        let fresh = cache.read(1, Refresh, now, || fetch(1)).unwrap();
        assert_eq!(fresh[0].id.get(), 1);
        let due = now + REFRESH_INTERVAL;
        for (mode, at) in [(Playing, now + Duration::from_secs(45)), (Cached, due)] {
            let kept = cache.read(1, mode, at, || fetch(2)).unwrap();
            assert!(Arc::ptr_eq(&fresh, &kept));
        }
        let replaced = cache.read(1, Playing, due, || fetch(3)).unwrap();
        assert_eq!(replaced[0].id.get(), 3);
        let unchanged = cache.read(1, Refresh, due, || Ok(None)).unwrap();
        assert!(Arc::ptr_eq(&replaced, &unchanged));
        assert!(
            cache
                .read(1, Refresh, due, || Err("timeout".into()))
                .is_err()
        );
        let retry = due + REFRESH_INTERVAL;
        let stale = cache
            .read(1, Playing, retry, || Err("timeout".into()))
            .unwrap();
        assert!(Arc::ptr_eq(&replaced, &stale));
        let held = cache.read(1, Playing, retry, || fetch(4)).unwrap();
        assert!(Arc::ptr_eq(&replaced, &held));
        let empty = cache
            .read(1, Refresh, retry, || {
                Ok(Some(Segment {
                    comments: vec![],
                    closed: false,
                }))
            })
            .unwrap();
        assert!(empty.is_empty());
    }

    #[test]
    fn danmaku_refresh_merges_local_sends_once_and_keeps_recalls_hidden() {
        let mut edits = OverlayEdits::default();
        let sent = row(1, 100, "sent");
        edits.record_sent(sent.clone());
        let mut window = Window::at(100);
        let display = |edits: &OverlayEdits, window: &Window| {
            edits.apply(&Arc::new(window.clone())).display_comments(
                &Comments::default(),
                None,
                true,
            )
        };
        assert_eq!(display(&edits, &window).len(), 1);
        extend_window(
            &mut window,
            &rows(vec![sent.clone(), row(2, 120, "other")], 1),
        );
        assert_eq!(display(&edits, &window).len(), 2);
        edits.recall(sent.id);
        let comments = display(&edits, &window);
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].text, "other");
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
        assert_eq!(window.display_comments(&config, None, true).len(), 3);
        Control::Merge.apply(&mut config, 1);
        let selected = window.display_comments(&config, None, true);
        assert_eq!(selected.len(), 2);
        assert_eq!(selected[0].text, "same  ×2");
        assert_eq!(selected[1].time_ms, 365000);
        config
            .edit_rule(None, Some(Rule::Keyword("same".into())))
            .unwrap();
        assert!(window.display_comments(&config, None, true).is_empty());
        config.edit_rule(Some(0), None).unwrap();
        assert_eq!(window.display_comments(&config, None, true).len(), 2);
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
            synced_at: media_core::time::system_now(),
            valid_for: std::time::Duration::from_secs(30),
        });
        assert_eq!(
            window.display_comments(&settings, Some(&rules), true).len(),
            3
        );
        settings.set_sync_rules(true);
        let result = window.display_comments(&settings, Some(&rules), true);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].text, "kept");
        window.owner = NonZeroU64::new(2);
        assert_eq!(
            window.display_comments(&settings, Some(&rules), true).len(),
            3
        );
        window.owner = None;
        assert_eq!(
            window.display_comments(&settings, Some(&rules), true).len(),
            3
        );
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
        assert_eq!(window.display_comments(&settings, None, true).len(), 8);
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
                    advanced: true,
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
        assert!(data["danmaku"][0].get("advanced").is_none());
        Control::Top.apply(&mut settings, 1);
        assert!(window.display_comments(&settings, None, true).is_empty());
    }

    #[test]
    fn advanced_danmaku_preserves_mode7_fields_and_respects_block_and_gating() {
        use app_core::danmaku::{Layer, Polyline};
        use std::num::NonZeroU32;
        let line_motion = Advanced {
            layer: Layer {
                segment: 1,
                order: 7,
            },
            text: "第一行\n第二行".into(),
            family: Some("SimHei".into()),
            trajectory: Trajectory::Line {
                from: [Coordinate::Relative(0.2), Coordinate::Absolute(40.)],
                to: [Coordinate::Relative(0.85), Coordinate::Absolute(200.)],
            },
            alpha: (0.25, 1.0),
            duration: 4.5,
            travel: 1.5,
            delay: 0.5,
            ease_in: true,
            outline: false,
            rotation: 45.,
            horizontal_scale: 0.5,
        };
        let path_motion = Advanced {
            layer: Layer {
                segment: 1,
                order: 8,
            },
            text: "轨迹".into(),
            family: None,
            trajectory: Trajectory::Path(
                Polyline::new([[10., 20.], [110., 20.], [110., 120.]]).unwrap(),
            ),
            alpha: (1.0, 0.0),
            duration: 3.0,
            travel: 2.0,
            delay: 0.0,
            ease_in: false,
            outline: true,
            rotation: 0.,
            horizontal_scale: 1.0,
        };
        let mut first = row(10, 1000, "raw");
        first.mode = Mode::Advanced;
        first.font_size = NonZeroU32::new(48);
        first.color = 0x123456;
        first.advanced = Some(Arc::new(line_motion));
        let mut second = row(11, 1000, "raw2");
        second.mode = Mode::Advanced;
        second.advanced = Some(Arc::new(path_motion));
        let mut malformed = row(12, 1000, "broken");
        malformed.mode = Mode::Advanced;
        let normal = row(13, 1000, "普通");

        let mut window = Window::at(1000);
        extend_window(
            &mut window,
            &rows(vec![first, second, malformed, normal], 1),
        );
        let mut settings = Comments::default();

        let enabled_frame = window
            .frame(
                1,
                1000,
                None,
                Display {
                    settings: settings.clone(),
                    cloud: None,
                    fullscreen: false,
                    advanced: true,
                    offset_ms: 0,
                    caption_scale: 100,
                    caption_style: Default::default(),
                },
            )
            .unwrap();
        assert_eq!(enabled_frame.comments.len(), 3);
        let data: serde_json::Value = serde_json::from_str(&enabled_frame.json).unwrap();
        let list = data["danmaku"].as_array().unwrap();
        let adv0 = list.iter().find(|v| v["text"] == "第一行\n第二行").unwrap();
        assert_eq!(adv0["mode"], "advanced");
        assert_eq!(adv0["color"], 0x123456);
        assert_eq!(adv0["advanced"]["durationMs"], 4500);
        assert_eq!(adv0["advanced"]["travelMs"], 1500);
        assert_eq!(adv0["advanced"]["delayMs"], 500);
        assert_eq!(adv0["advanced"]["alphaStart"], 0.25);
        assert_eq!(adv0["advanced"]["alphaEnd"], 1.0);
        assert_eq!(adv0["advanced"]["easeIn"], true);
        assert_eq!(adv0["advanced"]["outline"], false);
        assert_eq!(adv0["advanced"]["rotateZ"], 45.0);
        assert_eq!(adv0["advanced"]["horizontalScale"], 0.5);
        assert_eq!(adv0["advanced"]["fontSize"], 48);
        assert_eq!(adv0["advanced"]["family"], "SimHei");
        assert_eq!(adv0["advanced"]["layerSegment"], 1);
        assert_eq!(adv0["advanced"]["layerOrder"], 7);
        assert_eq!(adv0["advanced"]["trajectory"]["kind"], "line");
        assert_eq!(adv0["advanced"]["trajectory"]["fromXRel"], true);
        assert_eq!(adv0["advanced"]["trajectory"]["fromYRel"], false);

        let adv1 = list.iter().find(|v| v["text"] == "轨迹").unwrap();
        assert_eq!(adv1["advanced"]["trajectory"]["kind"], "path");
        assert_eq!(
            adv1["advanced"]["trajectory"]["points"],
            serde_json::json!([[10.0, 20.0], [110.0, 20.0], [110.0, 120.0]])
        );

        let reg = list.iter().find(|v| v["text"] == "普通").unwrap();
        assert_eq!(reg["mode"], "scroll");
        assert!(reg.get("advanced").is_none());

        let gated = window.display_comments(&settings, None, false);
        assert_eq!(gated.len(), 1);
        assert_eq!(gated[0].mode, "scroll");

        Control::Advanced.apply(&mut settings, 1);
        let blocked = window.display_comments(&settings, None, true);
        assert_eq!(blocked.len(), 1);
        assert_eq!(blocked[0].mode, "scroll");
    }

    fn advanced_row(id: u64, at: u64, duration: f64) -> Danmaku {
        let mut item = row(id, at, "raw");
        item.mode = Mode::Advanced;
        item.advanced = Some(Arc::new(Advanced {
            layer: app_core::danmaku::Layer {
                segment: 1,
                order: id as usize,
            },
            text: "高级".into(),
            family: None,
            trajectory: Trajectory::Line {
                from: [Coordinate::Relative(0.5); 2],
                to: [Coordinate::Relative(0.5); 2],
            },
            alpha: (1., 1.),
            duration,
            travel: 0.,
            delay: 0.,
            ease_in: false,
            outline: true,
            rotation: 0.,
            horizontal_scale: 1.,
        }));
        item
    }

    fn advanced_frame(items: Vec<Danmaku>, at: u64) -> Frame {
        let mut window = Window::at(at);
        extend_window(&mut window, &rows(items, 1));
        window
            .frame(
                1,
                at,
                None,
                Display {
                    settings: Comments::default(),
                    cloud: None,
                    fullscreen: false,
                    advanced: true,
                    offset_ms: 0,
                    caption_scale: 100,
                    caption_style: Default::default(),
                },
            )
            .unwrap()
    }

    #[test]
    fn expired_history_advanced_danmaku_do_not_starve_current_position() {
        for (start, rate) in [(5000, 32), (31_000, 64)] {
            let mut items: Vec<_> = (0..MAX_ADVANCED as u64 + 32)
                .map(|i| advanced_row(i + 1, start + i / rate * 1000, 2.))
                .collect();
            items.push(advanced_row(999, 40_000, 3.));
            let frame = advanced_frame(items, 40_000);
            assert_eq!(frame.comments.len(), 1);
            assert_eq!(frame.comments[0].id.get(), 999);
            assert_eq!(
                frame.valid_from_ms,
                if start == 5000 { 34_000 } else { 40_000 }
            );
        }
    }

    #[test]
    fn seeking_into_a_long_advanced_comment_keeps_it_until_its_end() {
        let item = advanced_row(1, 1000, 60.);
        assert_eq!(advanced_frame(vec![item.clone()], 60_999).comments.len(), 1);
        assert!(advanced_frame(vec![item], 71_000).comments.is_empty());
    }

    #[test]
    fn dense_advanced_window_refreshes_before_the_first_omitted_comment() {
        let items: Vec<_> = (0..=MAX_ADVANCED as u64)
            .map(|i| advanced_row(i + 1, i * 50, 1.))
            .collect();
        let first = advanced_frame(items.clone(), 0);
        assert_eq!(first.comments.len(), MAX_ADVANCED);
        assert!((1000..=12_800).contains(&first.refresh_ms));
        let next = advanced_frame(items, first.refresh_ms);
        assert_eq!(next.comments.last().unwrap().time_ms, 12_800);
    }

    #[test]
    fn path_budget_preserves_both_endpoints_for_every_comment() {
        use app_core::danmaku::Polyline;
        let mut item = advanced_row(1, 0, 4.);
        Arc::make_mut(item.advanced.as_mut().unwrap()).trajectory =
            Trajectory::Path(Polyline::new((0..200).map(|x| [x as f32, 0.])).unwrap());
        let items = (1..=48)
            .map(|id| Danmaku {
                id: NonZeroU64::new(id).unwrap(),
                ..item.clone()
            })
            .collect();
        let frame = advanced_frame(items, 0);
        assert_eq!(frame.comments.len(), 48);
        let mut total = 0;
        for comment in frame.comments.iter() {
            let TrajectoryPayload::Path { points } = &comment.advanced.as_ref().unwrap().trajectory
            else {
                unreachable!()
            };
            assert_eq!(points.first(), Some(&[0., 0.]));
            assert_eq!(points.last(), Some(&[199., 0.]));
            total += points.len();
        }
        assert!(total <= danmaku_core::advanced::MAX_PATH_POINTS);
    }

    #[test]
    fn live_frame_encodes_live_flag_sequences_and_fullscreen_style() {
        let settings = Comments::default();
        let rows = [
            LiveComment {
                seq: 11,
                text: "666".into(),
                mode: "scroll",
                color: 0xffffff,
                own: false,
            },
            LiveComment {
                seq: 12,
                text: "主播好".into(),
                mode: "scroll",
                color: 0xffffff,
                own: true,
            },
        ];
        let encoded = live_frame(42, &rows, &settings, true).unwrap();
        let data: serde_json::Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(data["id"], 42);
        assert_eq!(data["live"], true);
        assert_eq!(data["style"]["scale"], 100);
        assert_eq!(data["danmaku"][0]["seq"], 11);
        assert_eq!(data["danmaku"][0]["text"], "666");
        assert_eq!(data["danmaku"][0]["own"], false);
        assert_eq!(data["danmaku"][1]["seq"], 12);
        assert_eq!(data["danmaku"][1]["own"], true);
    }
}
