mod compose;
mod mask;
pub(crate) mod overlay;
mod panel;
mod settings;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    num::NonZeroU64,
    sync::Arc,
    time::Duration,
};

use app_core::{
    accounts::{Buvid, Purpose, Session},
    danmaku::{Danmaku, Index, Mode, UserHash, segment_index},
    links::Bvid,
};
use gpui_kit::{
    App, AppContext, Context, Entity, IntoElement, Pixels, Size, Task, ViewElement, WeakEntity,
};
use http::HeaderValue;
use regex::Regex;

use crate::{
    preferences::danmaku::{BlockType, Prefs, Rule},
    ui::Load,
};

use super::{DetailView, Phase, Playback, Progress, Status};
use compose::Composer;
use mask::Mask;
use overlay::{Cue, Overlay, Style, Timeline, VideoMask, VideoOverlay};
use panel::List;
use settings::RuleEditor;

type Id = NonZeroU64;
const MERGE_WINDOW: Duration = Duration::from_secs(5);
const SEGMENT_SECONDS: u64 = 360;

pub struct DanmakuPreferences(pub Prefs);

#[derive(Clone, PartialEq, Eq)]
struct Video {
    bvid: Bvid,
    aid: Option<Id>,
    cid: Id,
}

#[derive(Clone)]
struct Account {
    session: Option<Session>,
    buvid: Option<Buvid>,
}

impl Account {
    fn selected(api: &app_core::Application) -> Result<Self, String> {
        let (session, buvid) = api
            .read_account(
                Purpose::Main,
                app_core::accounts::AccountScope::IncludeGuest,
            )?
            .require_saved("主账号已退出，请重新登录。")?;
        Ok(Self { session, buvid })
    }

    fn uid(&self) -> Option<Id> {
        self.session.as_ref().map(|session| session.account().mid)
    }

    fn cookie(&self) -> Option<HeaderValue> {
        app_core::accounts::account_cookie(self.session.as_ref(), self.buvid.as_ref())
    }
}

#[derive(Default)]
enum Fetch {
    #[default]
    Idle,
    Loading {
        _task: Task<()>,
        demanded: bool,
    },
    Ready,
    Failed {
        error: String,
        prefetch: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SegmentRequest {
    Prefetch,
    Load,
    Refresh,
}

#[derive(Default)]
struct PageData {
    rows: Arc<Vec<Danmaku>>,
    closed: bool,
    fetch: Fetch,
}

struct Filter {
    keywords: Vec<String>,
    patterns: Vec<Regex>,
    users: HashSet<UserHash>,
}

impl Filter {
    fn new(rules: &[Rule]) -> Self {
        let mut filter = Self {
            keywords: Vec::new(),
            patterns: Vec::new(),
            users: HashSet::new(),
        };
        for rule in rules {
            match rule {
                Rule::Keyword(text) => filter.keywords.push(text.clone()),
                Rule::Regex(pattern) => filter.patterns.extend(Regex::new(pattern).ok()),
                Rule::User(uid) => {
                    filter.users.insert(UserHash::from_uid(*uid));
                }
            }
        }
        filter
    }

    fn allows(&self, row: &Danmaku, prefs: &Prefs) -> bool {
        let block_type = match row.mode {
            Mode::Scroll | Mode::Reverse => BlockType::Scroll,
            Mode::Top => BlockType::Top,
            Mode::Bottom => BlockType::Bottom,
            Mode::Advanced => BlockType::Advanced,
            Mode::Other(_) => return false,
        };
        let matches_type = prefs.blocked.contains(&block_type)
            || ((row.colorful || row.color != 0xffffff)
                && prefs.blocked.contains(&BlockType::Colored));
        if (prefs.cloud_level > 0 && row.weight < i32::from(prefs.cloud_level))
            || matches_type
            || row.user_hash.is_some_and(|user| self.users.contains(&user))
        {
            return false;
        }
        if self.keywords.is_empty() && self.patterns.is_empty() {
            return true;
        }
        let content = row.display_text();
        !self
            .keywords
            .iter()
            .any(|keyword| content.contains(keyword))
            && !self
                .patterns
                .iter()
                .any(|pattern| pattern.is_match(content))
    }
}

pub(super) struct DanmakuState {
    prefs: Prefs,
    prefs_error: Option<String>,
    filter: Filter,
    video: Option<Video>,
    account: Result<Account, String>,
    membership: Option<Load<bool>>,
    membership_request: Option<Task<()>>,
    list: Option<List>,
    rule_editor: Option<RuleEditor>,
    composer: Option<Composer>,
    pages: BTreeMap<u64, PageData>,
    index: Option<Load<Index>>,
    index_request: Option<Task<()>>,
    sent: HashMap<Id, Danmaku>,
    recalled: HashSet<Id>,
    liked: HashSet<(Id, Id)>,
    timeline_page: Option<u64>,
    cues: Arc<Vec<Cue>>,
    overlay: Entity<Overlay>,
    mask: Mask,
    write: Option<Task<()>>,
    notice: Option<String>,
}

impl DanmakuState {
    pub(super) fn new(prefs: Prefs, cx: &mut Context<DetailView>) -> Self {
        Self {
            filter: Filter::new(&prefs.rules),
            prefs,
            prefs_error: None,
            video: None,
            account: Ok(Account {
                session: None,
                buvid: None,
            }),
            membership: None,
            membership_request: None,
            list: None,
            rule_editor: None,
            composer: None,
            pages: BTreeMap::new(),
            index: None,
            index_request: None,
            sent: HashMap::new(),
            recalled: HashSet::new(),
            liked: HashSet::new(),
            timeline_page: None,
            cues: Arc::default(),
            overlay: cx.new(|_| Overlay::default()),
            mask: Mask::default(),
            write: None,
            notice: None,
        }
    }

    pub(super) fn reset(&mut self, cx: &mut Context<DetailView>) {
        *self = Self::new(std::mem::take(&mut self.prefs), cx);
    }

    fn uid(&self) -> Option<Id> {
        self.account.as_ref().ok().and_then(Account::uid)
    }

    fn refresh_account(&mut self, api: &app_core::Application) -> bool {
        let previous = self.uid();
        self.account = Account::selected(api);
        if self.uid() == previous {
            return false;
        }
        self.membership_request.take();
        self.membership = None;
        if let Some(composer) = &mut self.composer {
            composer.clear_vip_color();
        }
        self.rebuild_cues();
        true
    }

    fn set_prefs(&mut self, prefs: Prefs, error: Option<String>) {
        let rules_changed = self.prefs.rules != prefs.rules;
        let rebuild = rules_changed
            || self.prefs.merge != prefs.merge
            || self.prefs.cloud_level != prefs.cloud_level
            || self.prefs.blocked != prefs.blocked;
        if rules_changed {
            self.filter = Filter::new(&prefs.rules);
        }
        if self.prefs.avoid_subjects && !prefs.avoid_subjects {
            self.mask = Mask::default();
        }
        self.prefs = prefs;
        self.prefs_error = error;
        if rebuild {
            self.rebuild_cues();
        }
    }

    fn has_closed_danmaku(&self) -> bool {
        matches!(self.index, Some(Load::Ready(Index { closed: true, .. })))
            || self
                .timeline_page
                .and_then(|page| self.pages.get(&page))
                .is_some_and(|page| page.closed)
    }

    fn rebuild_cues(&mut self) {
        let Some(page) = self.timeline_page else {
            return;
        };
        let uid = self.uid().map(UserHash::from_uid);
        let mut rows: Vec<_> = self
            .pages
            .range(page.saturating_sub(1)..=page + 1)
            .flat_map(|(_, page)| page.rows.iter())
            .collect();
        rows.sort_by_key(|row| (row.position, row.id));
        let mut seen = HashSet::new();
        let mut latest = HashMap::<&str, (Duration, usize)>::new();
        let mut cues: Vec<Cue> = Vec::new();
        for row in rows {
            if !seen.insert(row.id) {
                continue;
            }
            if !self.filter.allows(row, &self.prefs) {
                continue;
            }
            let own = uid.is_some() && uid == row.user_hash;
            if self.prefs.merge && !own {
                if let Some(&(start, index)) = latest.get(row.text.as_str())
                    && row.position - start <= MERGE_WINDOW
                {
                    cues[index].ids.push(row.id);
                    continue;
                }
                latest.insert(&row.text, (row.position, cues.len()));
            }
            cues.push(Cue {
                ids: smallvec::smallvec![row.id],
                position: row.position.as_secs_f64(),
                mode: row.mode,
                font_size: row.font_size,
                color: row.color,
                colorful: row.colorful,
                text: row.text.clone(),
                advanced: row.advanced.clone(),
                own,
            });
        }
        self.cues = Arc::new(cues);
    }

    fn style(&self, fullscreen: bool) -> Style {
        let prefs = &self.prefs;
        Style {
            font_size: f32::from(if fullscreen {
                prefs.fullscreen_font_size
            } else {
                prefs.font_size
            }),
            font_weight: prefs.font_weight,
            outline: f32::from(prefs.outline) / 10.,
            line_height: f32::from(prefs.line_height) / 10.,
            opacity: f32::from(prefs.opacity) / 100.,
            area: f32::from(prefs.area) / 100.,
            scroll_duration: f32::from(prefs.scroll_duration) / 10.,
            fixed_duration: f32::from(prefs.fixed_duration) / 10.,
            massive: prefs.massive,
            fixed_to_scroll: prefs.fixed_to_scroll,
            fixed_speed: prefs.fixed_speed,
        }
    }
}

impl DetailView {
    pub fn set_danmaku_preferences(
        &mut self,
        prefs: Prefs,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let previous = &self.danmaku.prefs;
        let start = prefs.enabled
            && (!previous.enabled || (prefs.avoid_subjects && !previous.avoid_subjects));
        self.danmaku.set_prefs(prefs, error);
        if start {
            self.update_danmaku(cx);
        }
        cx.notify();
    }

    pub(super) fn toggle_danmaku(&mut self, cx: &mut Context<Self>) {
        self.edit_danmaku_preferences(cx, |prefs| prefs.enabled = !prefs.enabled);
    }

    fn edit_danmaku_preferences(&self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Prefs)) {
        let mut prefs = self.danmaku.prefs.clone();
        edit(&mut prefs);
        prefs.normalize();
        cx.emit(DanmakuPreferences(prefs));
    }

    fn bind_danmaku(&mut self, cx: &mut Context<Self>) -> Option<Video> {
        let Load::Ready(video) = &self.detail else {
            return None;
        };
        let start = video.start.as_ref().ok()?;
        let video = Video {
            bvid: video.detail.bvid.clone(),
            aid: video.detail.aid(),
            cid: self.interaction.active_cid().unwrap_or(start.cid),
        };
        if self.danmaku.video.as_ref() != Some(&video) {
            self.danmaku.reset(cx);
            self.danmaku.video = Some(video.clone());
            if self.cached.is_none() {
                self.danmaku.refresh_account(&self.api);
            }
        }
        Some(video)
    }

    pub(super) fn prefetch_danmaku_target(&mut self, position: Duration, cx: &mut Context<Self>) {
        if self.cached.is_none()
            && !self.media.audio_only
            && self.danmaku.prefs.enabled
            && matches!(&self.detail, Load::Ready(video) if !video.detail.interactive)
            && self.bind_danmaku(cx).is_some()
            && !self.danmaku.has_closed_danmaku()
        {
            self.fetch_danmaku_segment(segment_index(position), SegmentRequest::Prefetch, cx);
        }
    }

    pub(super) fn start_danmaku(&mut self, position: Duration, cx: &mut Context<Self>) {
        if self.bind_danmaku(cx).is_some() {
            if self.cached.is_some() {
                self.load_cached_danmaku(cx);
            } else if self.sidebar_tab == Some(super::episodes::SidebarTab::Danmaku)
                && self.danmaku.list.is_none()
            {
                self.open_danmaku_list(segment_index(position), cx);
            }
            if self.danmaku.prefs.enabled {
                self.danmaku_at(position, None, cx);
            }
        }
    }

    pub(super) fn load_cached_danmaku(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.cached_entry(cx).cloned() else {
            return;
        };
        let app = crate::application(cx);
        let task = cx.spawn(async move |this, cx| {
            let pages = cx
                .background_executor()
                .spawn(async move {
                    let mut pages = BTreeMap::<u64, Vec<Danmaku>>::new();
                    if let Some(segment) = app
                        .offline()
                        .danmaku(&entry)
                        .ok()
                        .and_then(|data| app.danmaku().decode_danmaku_segment(&data).ok())
                    {
                        for row in segment.comments {
                            pages
                                .entry(segment_index(row.position))
                                .or_default()
                                .push(row);
                        }
                    }
                    pages
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.danmaku.pages = pages
                    .into_iter()
                    .map(|(index, rows)| {
                        (
                            index,
                            PageData {
                                rows: Arc::new(rows),
                                closed: false,
                                fetch: Fetch::Ready,
                            },
                        )
                    })
                    .collect();
                view.danmaku.rebuild_cues();
                cx.notify();
            });
        });
        self.danmaku.index_request = Some(task);
    }

    pub(super) fn update_danmaku(&mut self, cx: &mut Context<Self>) {
        if !self.danmaku.prefs.enabled || self.danmaku.has_closed_danmaku() {
            return;
        }
        if let Playback::Active {
            status,
            progress: Progress::Following,
            ..
        } = &self.playback
            && let Some(position) = status.confirmed_position
        {
            self.danmaku_at(
                position,
                Duration::try_from_secs_f64(status.duration).ok(),
                cx,
            );
        }
    }

    fn danmaku_at(
        &mut self,
        position: Duration,
        duration: Option<Duration>,
        cx: &mut Context<Self>,
    ) {
        let index = segment_index(position);
        if self.danmaku.timeline_page.replace(index) != Some(index) {
            self.danmaku.rebuild_cues();
        }
        if self.cached.is_some() {
            return;
        }
        self.update_danmaku_mask(position, cx);
        self.fetch_danmaku_segment(index, SegmentRequest::Load, cx);
        let offset = position.as_secs() % SEGMENT_SECONDS;
        if index > 1 && offset < 30 {
            self.fetch_danmaku_segment(index - 1, SegmentRequest::Load, cx);
        }
        if offset >= SEGMENT_SECONDS - 15
            && duration
                .is_some_and(|duration| duration > Duration::from_secs(index * SEGMENT_SECONDS))
        {
            self.fetch_danmaku_segment(index + 1, SegmentRequest::Load, cx);
        }
    }

    fn fetch_danmaku_segment(
        &mut self,
        index: u64,
        request: SegmentRequest,
        cx: &mut Context<Self>,
    ) {
        let Some(video) = self.danmaku.video.clone() else {
            return;
        };
        let prefetch = request == SegmentRequest::Prefetch;
        let page = self.danmaku.pages.entry(index).or_default();
        match &mut page.fetch {
            Fetch::Loading { demanded, .. } => {
                *demanded |= !prefetch;
                return;
            }
            Fetch::Idle => {}
            Fetch::Failed { prefetch: true, .. } if !prefetch => {}
            _ if request == SegmentRequest::Refresh => {}
            _ => return,
        }
        let cookie = self.danmaku.account.as_ref().ok().and_then(Account::cookie);
        let api = self.api.clone();
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    api.danmaku()
                        .danmaku_segment(&video.bvid, video.cid, index, cookie.as_ref())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                let state = &mut view.danmaku;
                let Some(page) = state.pages.get_mut(&index) else {
                    return;
                };
                let retry = prefetch
                    && result.is_err()
                    && matches!(page.fetch, Fetch::Loading { demanded: true, .. });
                page.fetch = match result {
                    Ok(Some(segment)) => {
                        let mut rows = segment.comments;
                        rows.retain(|row| !state.recalled.contains(&row.id));
                        let mut seen: HashSet<_> = rows.iter().map(|row| row.id).collect();
                        rows.extend(
                            state
                                .sent
                                .values()
                                .filter(|row| {
                                    segment_index(row.position) == index && seen.insert(row.id)
                                })
                                .cloned(),
                        );
                        rows.sort_by_key(|row| row.position);
                        page.rows = Arc::new(rows);
                        page.closed = segment.closed;
                        Fetch::Ready
                    }
                    Ok(None) => Fetch::Ready,
                    Err(error) => Fetch::Failed {
                        error: error.to_string(),
                        prefetch,
                    },
                };
                if retry {
                    view.fetch_danmaku_segment(index, SegmentRequest::Load, cx);
                    return;
                }
                if state
                    .timeline_page
                    .is_some_and(|page| page.abs_diff(index) <= 1)
                {
                    state.rebuild_cues();
                }
                cx.notify();
            });
        });
        page.fetch = Fetch::Loading {
            _task: task,
            demanded: !prefetch,
        };
        cx.notify();
    }

    fn fetch_danmaku_index(&mut self, refresh: bool, cx: &mut Context<Self>) {
        if self.danmaku.index_request.is_some() || (!refresh && self.danmaku.index.is_some()) {
            return;
        }
        let Some(video) = self.danmaku.video.clone() else {
            return;
        };
        let Some(aid) = video.aid else { return };
        let cookie = self.danmaku.account.as_ref().ok().and_then(Account::cookie);
        let api = self.api.clone();
        self.danmaku.index_request = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    api.danmaku()
                        .danmaku_index(&video.bvid, aid, video.cid, cookie.as_ref())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.danmaku.index_request.take();
                view.danmaku.index = Some(result.into());
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn danmaku_overlay(
        &self,
        status: &Status,
        progress: &Progress,
        fullscreen: bool,
        picture: Size<Pixels>,
        interaction: Option<WeakEntity<Self>>,
        cx: &App,
    ) -> Option<impl IntoElement + use<>> {
        let state = &self.danmaku;
        let overlay = state.overlay.read(cx);
        let visible = status.confirmed_position.is_some()
            && state.prefs.enabled
            && !state.has_closed_danmaku()
            && !state.cues.is_empty()
            && !matches!(progress, Progress::Seeking { .. })
            && status.phase != Phase::Ended;
        let interaction = interaction.filter(|_| state.prefs.hover_actions);
        if !visible || interaction.is_none() {
            overlay.clear_hover();
        }
        visible.then(|| {
            ViewElement::new(VideoOverlay {
                overlay: state.overlay.clone(),
                cues: state.cues.clone(),
                style: state.style(fullscreen),
                timeline: Timeline::Video {
                    clock: status.danmaku_clock,
                    seek_revision: status.seek_revision,
                    stable_glyphs: state.prefs.stable_glyphs,
                    interaction,
                    mask: state.prefs.avoid_subjects.then(|| VideoMask {
                        segments: state.mask.segments(),
                        picture,
                        rotation: self.video_options().rotation,
                    }),
                },
            })
        })
    }
}
