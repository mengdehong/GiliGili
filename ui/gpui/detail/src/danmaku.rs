mod compose;
mod mask;
mod panel;
mod settings;

use ui_core::network::{Priority, ReadExecutor};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    num::NonZeroU64,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use app_core::{
    accounts::{Buvid, Purpose, Session},
    danmaku::{Danmaku, Index, UserHash, segment_index},
    links::Bvid,
};
use gpui_kit::{
    App, AppContext, Context, Entity, IntoElement, Pixels, Size, Task, ViewElement, WeakEntity, Window,
};
use http::HeaderValue;
use ui_core::danmaku::{CloudRules, Matcher, RuleSync};

use ui_core::{
    preferences::danmaku::{BlockType, FontScale, Numeric, Prefs, Rule},
    snapshot::{Load, Read},
};
use ui_kit::ui::player::danmaku::{
    Cue, Occurrence, Overlay, Style, Timeline, VideoInteraction, VideoMask, VideoOverlay,
};

use super::{DetailView, Phase, Progress, Status};
use compose::Composer;
use mask::Mask;
use panel::List;

type Id = NonZeroU64;
const SEGMENT_SECONDS: u64 = 360;

pub enum DanmakuPreferences {
    Toggle,
    ToggleWithHint,
    AddKeyword(String),
    SaveDefaults(DefaultChanges),
}

impl DanmakuPreferences {
    pub fn apply(&self, prefs: &mut Prefs) {
        match self {
            Self::Toggle | Self::ToggleWithHint => prefs.enabled = !prefs.enabled,
            Self::AddKeyword(keyword) if !prefs.has_keyword(keyword) => {
                prefs.rules.push(Rule::Keyword(keyword.clone()));
            }
            Self::AddKeyword(_) => {}
            Self::SaveDefaults(changes) => changes.apply(prefs),
        }
    }
}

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
            .read_account(Purpose::Main, app_core::accounts::AccountScope::IncludeGuest)?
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
        prefetch: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SegmentRequest {
    Prefetch,
    Load,
    Refresh,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FilterKey {
    rules_revision: u64,
    cloud_level: u16,
    blocked_types: u8,
    exact_revision: u64,
}

#[derive(Clone)]
struct FilteredPage {
    key: FilterKey,
    rows_revision: u64,
    allowed: Arc<Vec<u64>>,
}

#[derive(Default)]
struct PageData {
    rows: Arc<Vec<Danmaku>>,
    rows_revision: u64,
    filtered: Option<FilteredPage>,
    closed: bool,
    fetch: Fetch,
}

impl PageData {
    fn ready(rows: Vec<Danmaku>) -> Self {
        Self {
            rows: Arc::new(rows),
            rows_revision: 1,
            filtered: None,
            closed: false,
            fetch: Fetch::Ready,
        }
    }

    fn set_rows(&mut self, rows: Vec<Danmaku>) {
        self.rows = Arc::new(rows);
        self.rows_revision = self.rows_revision.wrapping_add(1);
        self.filtered = None;
    }

    fn mutate_rows(&mut self, edit: impl FnOnce(&mut Vec<Danmaku>)) {
        edit(Arc::make_mut(&mut self.rows));
        self.rows_revision = self.rows_revision.wrapping_add(1);
        self.filtered = None;
    }
}

fn has_list_content(total: Option<u64>, pages: Option<&BTreeMap<u64, PageData>>) -> bool {
    total != Some(0) || pages.is_some_and(|pages| pages.values().any(|page| !page.rows.is_empty()))
}

struct Filter {
    local: Arc<Matcher>,
    cloud: Option<Arc<CloudRules>>,
    revision: u64,
}

struct FilterSnapshot {
    key: FilterKey,
    local: Arc<Matcher>,
    cloud: Option<Arc<CloudRules>>,
    exact: Arc<HashSet<String>>,
}

fn block_type_bit(kind: BlockType) -> u8 {
    match kind {
        BlockType::Scroll => 1 << 0,
        BlockType::Top => 1 << 1,
        BlockType::Bottom => 1 << 2,
        BlockType::Colored => 1 << 3,
        BlockType::Advanced => 1 << 4,
    }
}

const ALL_BLOCK_TYPES: [BlockType; 5] = [
    BlockType::Scroll,
    BlockType::Top,
    BlockType::Bottom,
    BlockType::Colored,
    BlockType::Advanced,
];

impl FilterSnapshot {
    fn allows(&self, row: &Danmaku) -> bool {
        let content = row.display_text();
        if !danmaku_core::allows_style(row, self.key.cloud_level, |kind| {
            self.key.blocked_types & block_type_bit(kind) != 0
        }) || (!self.exact.is_empty() && self.exact.contains(content))
        {
            return false;
        }
        !self
            .local
            .blocks_with_cloud(self.cloud.as_deref(), content, row.user_hash)
    }
}

struct SegmentInput {
    page: u64,
    rows_revision: u64,
    rows: Arc<Vec<Danmaku>>,
    cached: Option<Arc<Vec<u64>>>,
}

struct RebuildInput {
    revision: u64,
    segments: Vec<SegmentInput>,
    filter: FilterSnapshot,
    uid: Option<UserHash>,
    merge: bool,
}

struct RebuildOutput {
    cues: Arc<Vec<Cue>>,
    computed: Vec<(u64, FilteredPage)>,
}

fn build_allowed_bits(rows: &[Danmaku], filter: &FilterSnapshot) -> Arc<Vec<u64>> {
    let mut bits = vec![0u64; rows.len().div_ceil(64)];
    for (index, row) in rows.iter().enumerate() {
        if filter.allows(row) {
            bits[index >> 6] |= 1u64 << (index & 63);
        }
    }
    Arc::new(bits)
}

fn bit_is_set(bits: &[u64], index: usize) -> bool {
    bits.get(index >> 6).is_some_and(|word| (word >> (index & 63)) & 1 != 0)
}

fn compute_cues(
    segments: Vec<SegmentInput>,
    filter: FilterSnapshot,
    uid: Option<UserHash>,
    merge: bool,
) -> RebuildOutput {
    let mut computed = Vec::new();
    let mut resolved = Vec::with_capacity(segments.len());
    for segment in segments {
        let bits = match segment.cached {
            Some(bits) => bits,
            None => {
                let bits = build_allowed_bits(&segment.rows, &filter);
                computed.push((
                    segment.page,
                    FilteredPage {
                        key: filter.key,
                        rows_revision: segment.rows_revision,
                        allowed: bits.clone(),
                    },
                ));
                bits
            }
        };
        resolved.push((segment.rows, bits));
    }
    let spans: Vec<(std::ops::Range<usize>, &Arc<Vec<u64>>)> = resolved
        .iter()
        .map(|(rows, bits)| {
            let range = rows.as_ptr_range();
            (range.start.addr()..range.end.addr(), bits)
        })
        .collect();
    let rows = resolved.iter().flat_map(|(rows, _)| rows.iter());
    let cues = danmaku_core::group_rows(
        rows,
        uid,
        merge,
        |row| {
            let addr = std::ptr::from_ref(row).addr();
            spans.iter().any(|(range, bits)| {
                range.contains(&addr)
                    && bit_is_set(bits, (addr - range.start) / std::mem::size_of::<Danmaku>())
            })
        },
        |row, own| Cue {
            occurrences: smallvec::smallvec![Occurrence { id: row.id, delay: Duration::ZERO }],
            position: row.position.as_secs_f64(),
            mode: row.mode,
            font_size: row.font_size,
            color: row.color,
            colorful: row.colorful,
            parts: row.parts().collect(),
            advanced: row.advanced.clone(),
            own,
        },
        |cue, id, delay| cue.occurrences.push(Occurrence { id, delay }),
    );
    RebuildOutput { cues: Arc::new(cues), computed }
}

#[derive(Clone, Default)]
pub struct DefaultChanges {
    numeric: HashMap<Numeric, u16>,
    blocked: HashMap<BlockType, bool>,
    merge: Option<bool>,
    avoid_subjects: Option<bool>,
}

impl DefaultChanges {
    fn is_empty(&self) -> bool {
        self.numeric.is_empty()
            && self.blocked.is_empty()
            && self.merge.is_none()
            && self.avoid_subjects.is_none()
    }

    fn retain_differences(&mut self, prefs: &Prefs) {
        self.numeric.retain(|kind, value| kind.setting().value(prefs) != *value);
        self.blocked
            .retain(|kind, blocked| prefs.blocked.contains(kind) != *blocked);
        self.merge = self.merge.filter(|merge| *merge != prefs.merge);
        self.avoid_subjects = self.avoid_subjects.filter(|avoid| *avoid != prefs.avoid_subjects);
    }

    fn apply(&self, prefs: &mut Prefs) {
        for (&kind, &value) in &self.numeric {
            kind.setting().set(prefs, value);
        }
        for (&kind, &blocked) in &self.blocked {
            if blocked {
                prefs.blocked.insert(kind);
            } else {
                prefs.blocked.remove(&kind);
            }
        }
        if let Some(merge) = self.merge {
            prefs.merge = merge;
        }
        if let Some(avoid_subjects) = self.avoid_subjects {
            prefs.avoid_subjects = avoid_subjects;
        }
    }
}

struct QuickSettings {
    video: Video,
    defaults: DefaultChanges,
    exact: Arc<HashSet<String>>,
    exact_revision: u64,
}

impl QuickSettings {
    fn new(video: Video) -> Self {
        Self {
            video,
            defaults: DefaultChanges::default(),
            exact: Arc::default(),
            exact_revision: 0,
        }
    }

    fn insert_exact(&mut self, content: String) -> bool {
        if self.exact.contains(&content) {
            return false;
        }
        Arc::make_mut(&mut self.exact).insert(content);
        self.exact_revision = self.exact_revision.wrapping_add(1).max(1);
        true
    }
}

enum DefaultsFeedback {
    Saved { _expiry: Task<()> },
    Failed(String),
}

#[derive(Default)]
enum IndexState {
    #[default]
    Idle,
    Loading {
        previous: Option<Index>,
        _task: Task<()>,
    },
    Ready(Index),
    Failed,
}

impl IndexState {
    fn index(&self) -> Option<&Index> {
        match self {
            Self::Ready(index) => Some(index),
            Self::Loading { previous, .. } => previous.as_ref(),
            Self::Idle | Self::Failed => None,
        }
    }

    fn take_ready(&mut self) -> Option<Index> {
        match std::mem::take(self) {
            Self::Ready(index) | Self::Loading { previous: Some(index), .. } => Some(index),
            Self::Idle | Self::Loading { previous: None, .. } | Self::Failed => None,
        }
    }
}

#[derive(Default)]
enum CachedLoad {
    #[default]
    Idle,
    Loading {
        _task: Task<()>,
    },
    Ready,
}

struct OnlineDanmaku {
    video: Video,
    account: Result<Account, String>,
    membership: Read<bool>,
    index: IndexState,
    pages: BTreeMap<u64, PageData>,
    mask: Mask,
    sent: HashMap<Id, Danmaku>,
    recalled: HashSet<Id>,
    liked: HashSet<(Id, Id)>,
}

#[derive(Default)]
enum DanmakuSource {
    #[default]
    Unbound,
    Online(Box<OnlineDanmaku>),
    Cached {
        video: Video,
        pages: BTreeMap<u64, PageData>,
        count: usize,
        load: CachedLoad,
    },
}

pub(super) struct DanmakuState {
    prefs: Prefs,
    quick: Option<QuickSettings>,
    defaults_feedback: Option<DefaultsFeedback>,
    prefs_error: Option<String>,
    filter: Filter,
    source: DanmakuSource,
    list: Option<List>,
    composer: Option<Composer>,
    timeline_page: Option<u64>,
    cues: Arc<Vec<Cue>>,
    rebuild_revision: u64,
    rebuild_task: Option<Task<()>>,
    pending_clear_overlay: bool,
    overlay: Entity<Overlay>,
    write: Option<Task<()>>,
    send_confirmation: Option<Task<()>>,
    notice: Option<String>,
}

impl DanmakuState {
    pub(super) fn fps(&self, cx: &App) -> Option<f64> {
        self.overlay.read(cx).fps()
    }

    pub(super) fn cached_count(&self) -> usize {
        match &self.source {
            DanmakuSource::Cached { count, .. } => *count,
            DanmakuSource::Unbound | DanmakuSource::Online(_) => 0,
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn is_enabled(&self) -> bool {
        self.prefs.enabled
    }

    pub(super) fn new(prefs: Prefs, cx: &mut Context<DetailView>) -> Self {
        let cloud = cx.try_global::<RuleSync>().and_then(|sync| sync.rules.clone());
        Self {
            filter: Filter {
                local: Arc::new(Matcher::local(&prefs.rules, cloud.as_deref())),
                cloud,
                revision: 1,
            },
            prefs,
            quick: None,
            defaults_feedback: None,
            prefs_error: None,
            source: DanmakuSource::Unbound,
            list: None,
            composer: None,
            timeline_page: None,
            cues: Arc::default(),
            rebuild_revision: 0,
            rebuild_task: None,
            pending_clear_overlay: false,
            overlay: cx.new(|_| Overlay::default()),
            write: None,
            send_confirmation: None,
            notice: None,
        }
    }

    pub(super) fn clear_overlay(&self, cx: &App) {
        self.overlay.read(cx).clear();
    }

    pub(super) fn release_overlay(&mut self, cx: &mut Context<DetailView>) {
        self.clear_mask();
        self.timeline_page = None;
        self.rebuild_revision = self.rebuild_revision.wrapping_add(1);
        self.rebuild_task = None;
        self.pending_clear_overlay = false;
        self.cues = Arc::default();
        self.overlay = cx.new(|_| Overlay::default());
    }

    pub(super) fn reset(&mut self, cx: &mut Context<DetailView>) {
        let quick = self.quick.take();
        let next_revision = self.rebuild_revision.wrapping_add(1);
        *self = Self::new(std::mem::take(&mut self.prefs), cx);
        self.rebuild_revision = next_revision;
        self.quick = quick;
    }

    fn video(&self) -> Option<&Video> {
        match &self.source {
            DanmakuSource::Unbound => None,
            DanmakuSource::Online(online) => Some(&online.video),
            DanmakuSource::Cached { video, .. } => Some(video),
        }
    }

    fn pages(&self) -> Option<&BTreeMap<u64, PageData>> {
        match &self.source {
            DanmakuSource::Unbound => None,
            DanmakuSource::Online(online) => Some(&online.pages),
            DanmakuSource::Cached { pages, .. } => Some(pages),
        }
    }

    fn pages_mut(&mut self) -> Option<&mut BTreeMap<u64, PageData>> {
        match &mut self.source {
            DanmakuSource::Unbound => None,
            DanmakuSource::Online(online) => Some(&mut online.pages),
            DanmakuSource::Cached { pages, .. } => Some(pages),
        }
    }

    fn index(&self) -> Option<&Index> {
        match &self.source {
            DanmakuSource::Online(online) => online.index.index(),
            DanmakuSource::Unbound | DanmakuSource::Cached { .. } => None,
        }
    }

    fn index_failed(&self) -> bool {
        match &self.source {
            DanmakuSource::Online(online) => matches!(online.index, IndexState::Failed),
            DanmakuSource::Unbound | DanmakuSource::Cached { .. } => false,
        }
    }

    fn membership(&self) -> Option<&Read<bool>> {
        match &self.source {
            DanmakuSource::Online(online) => Some(&online.membership),
            DanmakuSource::Unbound | DanmakuSource::Cached { .. } => None,
        }
    }

    fn account(&self) -> Option<&Result<Account, String>> {
        match &self.source {
            DanmakuSource::Online(online) => Some(&online.account),
            DanmakuSource::Unbound | DanmakuSource::Cached { .. } => None,
        }
    }

    fn clear_mask(&mut self) {
        if let DanmakuSource::Online(online) = &mut self.source {
            online.mask = Mask::default();
        }
    }

    fn quick(&self) -> Option<&QuickSettings> {
        self.quick.as_ref()
    }

    fn numeric(&self, kind: Numeric, default: u16) -> u16 {
        self.quick()
            .and_then(|quick| quick.defaults.numeric.get(&kind).copied())
            .unwrap_or(default)
    }

    fn blocks_type(&self, kind: BlockType) -> bool {
        self.quick()
            .and_then(|quick| quick.defaults.blocked.get(&kind).copied())
            .unwrap_or_else(|| self.prefs.blocked.contains(&kind))
    }

    fn merge(&self) -> bool {
        self.quick()
            .and_then(|quick| quick.defaults.merge)
            .unwrap_or(self.prefs.merge)
    }

    fn avoid_subjects(&self) -> bool {
        self.quick()
            .and_then(|quick| quick.defaults.avoid_subjects)
            .unwrap_or(self.prefs.avoid_subjects)
    }

    fn uid(&self) -> Option<Id> {
        self.account()?.as_ref().ok().and_then(Account::uid)
    }

    fn refresh_account(&mut self, api: &app_core::Application, cx: &mut Context<DetailView>) -> bool {
        let DanmakuSource::Online(online) = &mut self.source else {
            return false;
        };
        let previous = online.account.as_ref().ok().and_then(Account::uid);
        online.account = Account::selected(api);
        let current = online.account.as_ref().ok().and_then(Account::uid);
        if current == previous {
            return false;
        }
        online.membership = Read::Idle;
        if let Some(composer) = &mut self.composer {
            composer.clear_vip_color();
        }
        self.rebuild_cues(cx);
        true
    }

    fn set_prefs(&mut self, prefs: Prefs, error: Option<String>, cx: &mut Context<DetailView>) {
        let rules_changed = self.prefs.rules != prefs.rules;
        let rebuild = rules_changed
            || self.prefs.merge != prefs.merge
            || self.prefs.cloud_level != prefs.cloud_level
            || self.prefs.blocked != prefs.blocked;
        if rules_changed {
            self.filter.local = Arc::new(Matcher::local(&prefs.rules, self.filter.cloud.as_deref()));
            self.filter.revision = self.filter.revision.wrapping_add(1);
        }
        self.prefs = prefs;
        self.prefs_error = error;
        if let Some(quick) = &mut self.quick {
            quick.defaults.retain_differences(&self.prefs);
        }
        if !self.avoid_subjects() {
            self.clear_mask();
        }
        if rebuild {
            self.rebuild_cues_and_clear_overlay(cx);
        }
    }

    fn has_closed_danmaku(&self) -> bool {
        self.index().is_some_and(|index| index.closed)
            || self
                .timeline_page
                .and_then(|page| self.pages()?.get(&page))
                .is_some_and(|page| page.closed)
    }

    fn filter_snapshot(&self) -> FilterSnapshot {
        let mut blocked_types = 0u8;
        for kind in ALL_BLOCK_TYPES {
            if self.blocks_type(kind) {
                blocked_types |= block_type_bit(kind);
            }
        }
        let (exact, exact_revision) = self
            .quick()
            .filter(|quick| !quick.exact.is_empty())
            .map_or_else(|| (Arc::default(), 0), |quick| (quick.exact.clone(), quick.exact_revision));
        FilterSnapshot {
            key: FilterKey {
                rules_revision: self.filter.revision,
                cloud_level: self.numeric(Numeric::Cloud, self.prefs.cloud_level),
                blocked_types,
                exact_revision,
            },
            local: self.filter.local.clone(),
            cloud: self.filter.cloud.clone(),
            exact,
        }
    }

    fn prepare_rebuild(&mut self) -> Option<RebuildInput> {
        self.rebuild_revision = self.rebuild_revision.wrapping_add(1);
        self.rebuild_task = None;
        let page = self.timeline_page?;
        let filter = self.filter_snapshot();
        let uid = self.uid().map(UserHash::from_uid);
        let merge = self.merge();
        let pages = self.pages()?;
        let mut segments = Vec::with_capacity(3);
        let mut any_rows = false;
        for (&index, data) in pages.range(page.saturating_sub(1)..=page + 1) {
            if data.rows.is_empty() {
                continue;
            }
            any_rows = true;
            let cached = data
                .filtered
                .as_ref()
                .filter(|cached| cached.key == filter.key && cached.rows_revision == data.rows_revision)
                .map(|cached| cached.allowed.clone());
            segments.push(SegmentInput {
                page: index,
                rows_revision: data.rows_revision,
                rows: data.rows.clone(),
                cached,
            });
        }
        if !any_rows {
            self.cues = Arc::default();
            return None;
        }
        Some(RebuildInput {
            revision: self.rebuild_revision,
            segments,
            filter,
            uid,
            merge,
        })
    }

    fn apply_rebuild(&mut self, output: RebuildOutput) {
        if let Some(pages) = self.pages_mut() {
            for (page_index, filtered) in output.computed {
                if let Some(page) = pages.get_mut(&page_index)
                    && page.rows_revision == filtered.rows_revision
                {
                    page.filtered = Some(filtered);
                }
            }
        }
        self.cues = output.cues;
    }

    fn schedule_rebuild_in<V: 'static>(
        &mut self,
        clear_overlay: bool,
        cx: &mut Context<V>,
        access: fn(&mut V) -> &mut Self,
    ) {
        self.pending_clear_overlay |= clear_overlay;
        let Some(RebuildInput { revision, segments, filter, uid, merge }) = self.prepare_rebuild()
        else {
            if std::mem::take(&mut self.pending_clear_overlay) {
                self.clear_overlay(cx);
            }
            return;
        };
        self.rebuild_task = Some(cx.spawn(async move |view, cx| {
            let output = cx
                .background_executor()
                .spawn(async move { compute_cues(segments, filter, uid, merge) })
                .await;
            let _ = view.update(cx, |view, cx| {
                let state = access(view);
                if state.rebuild_revision != revision {
                    return;
                }
                state.rebuild_task = None;
                state.apply_rebuild(output);
                if std::mem::take(&mut state.pending_clear_overlay) {
                    state.clear_overlay(cx);
                }
                cx.notify();
            });
        }));
    }

    fn rebuild_cues(&mut self, cx: &mut Context<DetailView>) {
        self.schedule_rebuild_in(false, cx, |view| &mut view.danmaku);
    }

    fn rebuild_cues_and_clear_overlay(&mut self, cx: &mut Context<DetailView>) {
        self.schedule_rebuild_in(true, cx, |view| &mut view.danmaku);
    }

    fn style(&self, fullscreen: bool) -> Style {
        let prefs = &self.prefs;
        let (kind, base) = if fullscreen {
            (Numeric::FullscreenSize, FontScale::FULLSCREEN_PX)
        } else {
            (Numeric::WindowSize, FontScale::WINDOW_PX)
        };
        let scale = self.numeric(kind, kind.setting().value(prefs));
        Style {
            font_size: f32::from(base) * f32::from(scale) / 100.,
            font_weight: prefs.font_weight,
            outline: f32::from(prefs.outline) / 10.,
            line_height: f32::from(prefs.line_height) / 10.,
            opacity: f32::from(self.numeric(Numeric::Opacity, prefs.opacity)) / 100.,
            area: f32::from(self.numeric(Numeric::Area, prefs.area)) / 100.,
            scroll_duration: f32::from(self.numeric(Numeric::ScrollDuration, prefs.scroll_duration))
                / 10.,
            fixed_duration: f32::from(prefs.fixed_duration) / 10.,
            massive: prefs.massive,
            fixed_to_scroll: prefs.fixed_to_scroll,
            fixed_speed: prefs.fixed_speed,
        }
    }
}

impl DetailView {
    #[cfg(feature = "memory-soak")]
    pub fn playing_sample(&self, cid: NonZeroU64, cx: &App) -> bool {
        self.danmaku.video().is_some_and(|video| video.cid == cid)
            && !self.danmaku.cues.is_empty()
            && !self.frame.read(cx).waiting_for_first_paint()
            && self.playback.active().is_some_and(|active| {
                active.status.phase == Phase::Playing && active.status.position >= 0.25
            })
    }

    pub(super) fn cloud_rules_changed(&mut self, cx: &mut Context<Self>) {
        let rules = &cx.global::<RuleSync>().rules;
        match (&self.danmaku.filter.cloud, rules) {
            (None, None) => return,
            (Some(old), Some(new)) if old.data.rules == new.data.rules => return,
            _ => {}
        }
        self.danmaku.filter.local =
            Arc::new(Matcher::local(&self.danmaku.prefs.rules, rules.as_deref()));
        self.danmaku.filter.cloud = rules.clone();
        self.danmaku.filter.revision = self.danmaku.filter.revision.wrapping_add(1);
        self.danmaku.rebuild_cues_and_clear_overlay(cx);
        cx.notify();
    }

    pub fn sync_danmaku_preferences(&mut self, prefs: &Prefs, cx: &mut Context<Self>) {
        if self.danmaku.prefs != *prefs {
            self.set_danmaku_preferences(prefs.clone(), None, cx);
        }
    }

    pub fn set_danmaku_preferences(
        &mut self,
        prefs: Prefs,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let previous_enabled = self.danmaku.prefs.enabled;
        let previous_avoid_subjects = self.danmaku.avoid_subjects();
        self.danmaku.set_prefs(prefs, error, cx);
        if previous_enabled && !self.danmaku.prefs.enabled {
            self.danmaku.clear_overlay(cx);
        }
        if self.danmaku.prefs.enabled
            && (!previous_enabled || (self.danmaku.avoid_subjects() && !previous_avoid_subjects))
        {
            self.update_danmaku(cx);
        }
        cx.notify();
    }

    #[cfg(feature = "memory-soak")]
    pub fn sample_danmaku(
        &self,
        interval: &std::ops::Range<f64>,
        cx: &App,
    ) -> (bool, usize, Option<f64>, usize) {
        let cues = &self.danmaku.cues;
        let first = cues.partition_point(|cue| cue.position < interval.start);
        let end = cues.partition_point(|cue| cue.position < interval.end);
        (self.danmaku_enabled(), cues.len(), self.danmaku.fps(cx), end - first)
    }

    pub(super) fn danmaku_enabled(&self) -> bool {
        self.danmaku.prefs.enabled
    }

    pub(super) fn toggle_danmaku(&mut self, cx: &mut Context<Self>) {
        cx.emit(DanmakuPreferences::Toggle);
    }

    pub(super) fn online_danmaku_list_available(&self) -> bool {
        let Load::Ready(video) = &self.detail else {
            return false;
        };
        !self.media.audio_only
            && self.playback_kind().supports_online_danmaku()
            && video.start.is_ok()
            && has_list_content(
                video.detail.stats.as_ref().and_then(|stats| stats.danmaku),
                self.danmaku.pages(),
            )
    }

    fn bind_danmaku(&mut self, cx: &mut Context<Self>) -> Option<Video> {
        if !self.playback_kind().supports_danmaku_controls() {
            return None;
        }
        let Load::Ready(video) = &self.detail else {
            return None;
        };
        let start = video.start.as_ref().ok()?;
        let video = Video {
            bvid: video.detail.bvid.clone(),
            aid: video.detail.aid,
            cid: self.interaction.active_cid().unwrap_or(start.cid),
        };
        let cached = self.playback_kind().uses_cached_danmaku();
        let same = match &self.danmaku.source {
            DanmakuSource::Online(online) if !cached => online.video == video,
            DanmakuSource::Cached { video: current, .. } if cached => current == &video,
            DanmakuSource::Unbound | DanmakuSource::Online(_) | DanmakuSource::Cached { .. } => false,
        };
        if !same {
            self.danmaku.reset(cx);
            if self.danmaku.quick.as_ref().is_some_and(|quick| quick.video != video) {
                self.danmaku.quick = None;
            }
            self.danmaku.source = if cached {
                DanmakuSource::Cached {
                    video: video.clone(),
                    pages: BTreeMap::new(),
                    count: 0,
                    load: CachedLoad::Idle,
                }
            } else {
                RuleSync::on_video(cx);
                DanmakuSource::Online(Box::new(OnlineDanmaku {
                    video: video.clone(),
                    account: Account::selected(&self.api),
                    membership: Read::Idle,
                    index: IndexState::Idle,
                    pages: BTreeMap::new(),
                    mask: Mask::default(),
                    sent: HashMap::new(),
                    recalled: HashSet::new(),
                    liked: HashSet::new(),
                }))
            };
        }
        Some(video)
    }

    fn danmaku_quick_mut(&mut self, cx: &mut Context<Self>) -> Option<&mut QuickSettings> {
        let video = self.bind_danmaku(cx)?;
        Some(self.danmaku.quick.get_or_insert_with(|| QuickSettings::new(video)))
    }

    pub(super) fn prefetch_danmaku_target(&mut self, position: Duration, cx: &mut Context<Self>) {
        if self.playback_kind().supports_online_danmaku()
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
            match &self.danmaku.source {
                DanmakuSource::Cached { load: CachedLoad::Idle, .. } => {
                    self.load_cached_danmaku(cx);
                }
                DanmakuSource::Online(_)
                    if self.sidebar_tab == Some(super::episodes::SidebarTab::Danmaku)
                        && self.danmaku.list.is_none() =>
                {
                    if self.online_danmaku_list_available() {
                        self.open_danmaku_list(segment_index(position), cx);
                    } else {
                        self.sidebar_tab = None;
                    }
                }
                DanmakuSource::Unbound
                | DanmakuSource::Online(_)
                | DanmakuSource::Cached {
                    load: CachedLoad::Loading { .. } | CachedLoad::Ready,
                    ..
                } => {}
            }
            if self.danmaku.prefs.enabled {
                self.danmaku_at(position, None, cx);
            }
        }
    }

    pub(super) fn load_cached_danmaku(&mut self, cx: &mut Context<Self>) {
        if !self.playback_kind().uses_cached_danmaku() || self.bind_danmaku(cx).is_none() {
            return;
        }
        let Some(entry) = self.cached_entry(cx).cloned() else {
            return;
        };
        let app = ui_core::services::application(cx);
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
                            pages.entry(segment_index(row.position)).or_default().push(row);
                        }
                    }
                    pages
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if let DanmakuSource::Cached { pages: target_pages, count, load, .. } =
                    &mut view.danmaku.source
                {
                    *count = pages.values().map(Vec::len).sum();
                    *target_pages = pages
                        .into_iter()
                        .map(|(index, rows)| (index, PageData::ready(rows)))
                        .collect();
                    *load = CachedLoad::Ready;
                    view.danmaku.rebuild_cues(cx);
                    cx.notify();
                }
            });
        });
        if let DanmakuSource::Cached { load, .. } = &mut self.danmaku.source {
            *load = CachedLoad::Loading { _task: task };
        }
    }

    pub(super) fn refresh_playback_danmaku(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(active) = self.playback.active() else {
            return false;
        };
        let status = &active.status;
        let clock = status.danmaku_clock;
        let page = self.danmaku.timeline_page;
        self.update_danmaku(cx);
        self.danmaku
            .overlay
            .update(cx, |overlay, cx| overlay.set_video_clock(clock, window, cx));
        page != self.danmaku.timeline_page
    }

    pub(super) fn update_danmaku(&mut self, cx: &mut Context<Self>) {
        if self.media.audio_only || !self.danmaku.prefs.enabled || self.danmaku.has_closed_danmaku() {
            return;
        }
        if let Some(active) = self.playback.active()
            && matches!(active.progress, Progress::Following)
            && let Some(position) = active.status.confirmed_position
        {
            let duration = Duration::try_from_secs_f64(active.status.duration).ok();
            self.danmaku_at(position, duration, cx);
        }
    }

    fn danmaku_at(&mut self, position: Duration, duration: Option<Duration>, cx: &mut Context<Self>) {
        let index = segment_index(position);
        if self.danmaku.timeline_page.replace(index) != Some(index) {
            self.danmaku.rebuild_cues(cx);
        }
        if !self.playback_kind().supports_online_danmaku() {
            return;
        }
        self.update_danmaku_mask(position, cx);
        self.fetch_danmaku_segment(index, SegmentRequest::Load, cx);
        let offset = position.as_secs() % SEGMENT_SECONDS;
        if index > 1 && offset < 30 {
            self.fetch_danmaku_segment(index - 1, SegmentRequest::Load, cx);
        }
        if offset >= SEGMENT_SECONDS - 15
            && duration.is_some_and(|duration| duration > Duration::from_secs(index * SEGMENT_SECONDS))
        {
            self.fetch_danmaku_segment(index + 1, SegmentRequest::Load, cx);
        }
    }

    fn fetch_danmaku_segment(&mut self, index: u64, request: SegmentRequest, cx: &mut Context<Self>) {
        let DanmakuSource::Online(online) = &mut self.danmaku.source else {
            return;
        };
        let prefetch = request == SegmentRequest::Prefetch;
        let page = online.pages.entry(index).or_default();
        match &mut page.fetch {
            Fetch::Loading { demanded, .. } => {
                *demanded |= !prefetch;
                return;
            }
            Fetch::Idle => {}
            Fetch::Failed { prefetch: true } if !prefetch => {}
            Fetch::Ready | Fetch::Failed { .. } if request == SegmentRequest::Refresh => {}
            Fetch::Ready | Fetch::Failed { .. } => return,
        }
        let video = online.video.clone();
        let cookie = online.account.as_ref().ok().and_then(Account::cookie);
        let api = self.api.clone();
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::page(prefetch), async move {
                    api.danmaku()
                        .danmaku_segment(&video.bvid, video.cid, index, cookie.as_ref())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                let retry = {
                    let DanmakuSource::Online(online) = &mut view.danmaku.source else {
                        return;
                    };
                    let Some(page) = online.pages.get_mut(&index) else {
                        return;
                    };
                    let retry = prefetch
                        && result.is_err()
                        && matches!(page.fetch, Fetch::Loading { demanded: true, .. });
                    page.fetch = match result {
                        Ok(Some(segment)) => {
                            let mut rows = segment.comments;
                            if !online.recalled.is_empty() {
                                rows.retain(|row| !online.recalled.contains(&row.id));
                            }
                            let mut sent = online
                                .sent
                                .values()
                                .filter(|row| segment_index(row.position) == index)
                                .peekable();
                            if sent.peek().is_some() {
                                let mut seen: HashSet<_> = rows.iter().map(|row| row.id).collect();
                                rows.extend(sent.filter(|row| seen.insert(row.id)).cloned());
                            }
                            rows.sort_by_key(|row| row.position);
                            page.set_rows(rows);
                            page.closed = segment.closed;
                            Fetch::Ready
                        }
                        Ok(None) => Fetch::Ready,
                        Err(_) => Fetch::Failed { prefetch },
                    };
                    retry
                };
                if retry {
                    view.fetch_danmaku_segment(index, SegmentRequest::Load, cx);
                    return;
                }
                if request == SegmentRequest::Refresh {
                    view.dismiss_empty_danmaku_list();
                }
                if view.danmaku.timeline_page.is_some_and(|page| page.abs_diff(index) <= 1) {
                    view.danmaku.rebuild_cues(cx);
                }
                cx.notify();
            });
        });
        if let DanmakuSource::Online(online) = &mut self.danmaku.source {
            online.pages.entry(index).or_default().fetch =
                Fetch::Loading { _task: task, demanded: !prefetch };
        }
        cx.notify();
    }

    fn fetch_danmaku_index(&mut self, refresh: bool, cx: &mut Context<Self>) {
        let DanmakuSource::Online(online) = &mut self.danmaku.source else {
            return;
        };
        match online.index {
            IndexState::Loading { .. } => return,
            IndexState::Ready(_) | IndexState::Failed if !refresh => return,
            IndexState::Idle | IndexState::Ready(_) | IndexState::Failed => {}
        }
        let video = online.video.clone();
        let Some(aid) = video.aid else { return };
        let cookie = online.account.as_ref().ok().and_then(Account::cookie);
        let previous = online.index.take_ready();
        let api = self.api.clone();
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Interactive, async move {
                    api.danmaku()
                        .danmaku_index(&video.bvid, aid, video.cid, cookie.as_ref())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if let DanmakuSource::Online(online) = &mut view.danmaku.source {
                    online.index = match result {
                        Ok(data) => IndexState::Ready(data),
                        Err(_) => IndexState::Failed,
                    };
                    cx.notify();
                }
            });
        });
        if let DanmakuSource::Online(online) = &mut self.danmaku.source {
            online.index = IndexState::Loading { previous, _task: task };
        }
        cx.notify();
    }

    fn danmaku_interaction(owner: WeakEntity<Self>) -> VideoInteraction {
        let player = owner.clone();
        VideoInteraction {
            actions: Rc::new(move |id, cx| {
                let owner = owner.upgrade()?;
                Some(
                    owner
                        .read(cx)
                        .danmaku_hover_actions(id, owner.downgrade(), cx)
                        .into_any_element(),
                )
            }),
            jump: Rc::new(move |id, seconds, window, cx| {
                let _ = player.update(cx, |view, cx| {
                    let target = seconds as f64;
                    if !view.controls_locked(window)
                        && view.hovered_danmaku(id, cx).is_some()
                        && view
                            .playback
                            .active()
                            .is_some_and(|active| target < active.status.duration)
                    {
                        view.pending_stage_click = None;
                        view.seek_to(target);
                        cx.notify();
                    }
                });
            }),
        }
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
        if !visible {
            overlay.clear();
        } else if interaction.is_none() {
            overlay.clear_hover();
        }
        visible.then(|| {
            ViewElement::new(VideoOverlay {
                overlay: state.overlay.clone(),
                cues: state.cues.clone(),
                style: state.style(fullscreen),
                timeline: Timeline::Video {
                    duration: status.duration,
                    picture,
                    seek_revision: status.seek_revision,
                    interaction: interaction.map(Self::danmaku_interaction),
                    mask: state.avoid_subjects().then(|| VideoMask {
                        segments: match &state.source {
                            DanmakuSource::Online(online) => online.mask.segments(),
                            DanmakuSource::Unbound | DanmakuSource::Cached { .. } => [None, None],
                        },
                        rotation: self.video_options().rotation,
                    }),
                },
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::danmaku::Mode;

    #[test]
    fn saving_quick_settings_only_updates_edited_defaults_and_clears_the_draft() {
        let mut prefs = Prefs {
            font_scale: FontScale { window_scale: 100, fullscreen_scale: 115 },
            blocked: [BlockType::Top, BlockType::Advanced].into(),
            rules: vec![Rule::Keyword("剧透".into())],
            ..Prefs::default()
        };
        let mut changes = DefaultChanges {
            numeric: [
                (Numeric::Opacity, 75),
                (Numeric::WindowSize, prefs.font_scale.window_scale),
            ]
            .into(),
            blocked: [(BlockType::Top, false), (BlockType::Bottom, true)].into(),
            merge: Some(true),
            avoid_subjects: Some(false),
        };

        changes.retain_differences(&prefs);
        prefs.font_scale.window_scale = 114;
        prefs.avoid_subjects = true;
        DanmakuPreferences::SaveDefaults(changes.clone()).apply(&mut prefs);

        assert_eq!(prefs.opacity, 75);
        assert_eq!(prefs.font_scale.window_scale, 114);
        assert_eq!(prefs.font_scale.fullscreen_scale, 115);
        assert_eq!(prefs.blocked, [BlockType::Bottom, BlockType::Advanced].into());
        assert_eq!(prefs.rules, vec![Rule::Keyword("剧透".into())]);
        assert!(prefs.merge);
        assert!(prefs.avoid_subjects);
        changes.retain_differences(&prefs);
        assert!(changes.is_empty());
    }

    fn row(id: u64, secs: u64, text: &str) -> Danmaku {
        Danmaku {
            id: NonZeroU64::new(id).unwrap(),
            position: Duration::from_secs(secs),
            mode: Mode::Scroll,
            font_size: None,
            color: 0xffffff,
            colorful: false,
            likes: 0,
            user_hash: None,
            text: text.into(),
            advanced: None,
            picture: None,
            weight: 5,
        }
    }

    #[test]
    fn danmaku_list_hides_only_for_a_confirmed_empty_video() {
        assert!(!has_list_content(Some(0), None));
        let mut pages = BTreeMap::from([(25, PageData::ready(vec![]))]);
        assert!(!has_list_content(Some(0), Some(&pages)));
        assert!(has_list_content(None, Some(&pages)));
        assert!(has_list_content(Some(1), Some(&pages)));

        pages.insert(1, PageData::ready(vec![row(1, 10, "第一条")]));
        assert!(has_list_content(Some(0), Some(&pages)));
        pages.get_mut(&1).unwrap().set_rows(vec![]);
        assert!(!has_list_content(Some(0), Some(&pages)));
    }

    #[test]
    fn async_rebuild_caches_segments_invalidates_on_changes_and_drops_stale_revisions() {
        use gpui_kit::{AppContext, TestAppContext, TestDispatcher};

        struct Harness(DanmakuState);

        let app = TestAppContext::build(TestDispatcher::new(0), None);
        let entity = app.update(|cx| {
            let prefs = Prefs {
                rules: vec![Rule::Keyword("blocked".into())],
                ..Prefs::default()
            };
            let mut pages = BTreeMap::new();
            pages.insert(1, PageData::ready(vec![row(1, 10, "blocked"), row(2, 20, "keep1")]));
            pages.insert(
                2,
                PageData::ready(vec![row(1, 370, "duplicate_of_blocked"), row(3, 380, "keep2")]),
            );
            pages.insert(3, PageData::ready(vec![row(4, 730, "keep3")]));
            let overlay = cx.new(|_| Overlay::default());
            cx.new(|_| {
                Harness(DanmakuState {
                    filter: Filter {
                        local: Arc::new(Matcher::local(&prefs.rules, None)),
                        cloud: None,
                        revision: 1,
                    },
                    prefs,
                    quick: None,
                    defaults_feedback: None,
                    prefs_error: None,
                    source: DanmakuSource::Cached {
                        video: Video {
                            bvid: Bvid::parse("BV1xx411c7mD").unwrap(),
                            aid: None,
                            cid: NonZeroU64::MIN,
                        },
                        pages,
                        count: 5,
                        load: CachedLoad::Ready,
                    },
                    list: None,
                    composer: None,
                    timeline_page: Some(2),
                    cues: Arc::default(),
                    rebuild_revision: 0,
                    rebuild_task: None,
                    pending_clear_overlay: false,
                    overlay,
                    write: None,
                    send_confirmation: None,
                    notice: None,
                })
            })
        });

        app.update(|cx| {
            entity.update(cx, |h, cx| h.0.schedule_rebuild_in(false, cx, |h| &mut h.0));
            assert!(entity.read(cx).0.cues.is_empty());
        });
        app.run_until_parked();
        app.update(|cx| {
            let state = &entity.read(cx).0;
            let ids: Vec<_> = state.cues.iter().map(|c| c.occurrences[0].id.get()).collect();
            assert_eq!(ids, [2, 3, 4]);
            let pages = state.pages().unwrap();
            assert!(pages.values().all(|page| page.filtered.is_some()));
        });

        let cached_ptrs = app.update(|cx| {
            entity
                .read(cx)
                .0
                .pages()
                .unwrap()
                .iter()
                .map(|(&k, p)| (k, Arc::as_ptr(&p.filtered.as_ref().unwrap().allowed)))
                .collect::<BTreeMap<_, _>>()
        });

        app.update(|cx| {
            entity.update(cx, |h, cx| {
                h.0.schedule_rebuild_in(false, cx, |h| &mut h.0);
                h.0.prefs.rules.push(Rule::Keyword("keep2".into()));
                h.0.filter.local = Arc::new(Matcher::local(&h.0.prefs.rules, None));
                h.0.filter.revision += 1;
                h.0.schedule_rebuild_in(false, cx, |h| &mut h.0);
            });
        });
        app.run_until_parked();
        app.update(|cx| {
            let state = &entity.read(cx).0;
            let ids: Vec<_> = state.cues.iter().map(|c| c.occurrences[0].id.get()).collect();
            assert_eq!(ids, [2, 4]);
            for (&k, old_ptr) in &cached_ptrs {
                let new_ptr =
                    Arc::as_ptr(&state.pages().unwrap()[&k].filtered.as_ref().unwrap().allowed);
                assert_ne!(new_ptr, *old_ptr);
            }
        });

        let ptr_page1 = app.update(|cx| {
            Arc::as_ptr(
                &entity.read(cx).0.pages().unwrap()[&1]
                    .filtered
                    .as_ref()
                    .unwrap()
                    .allowed,
            )
        });
        app.update(|cx| {
            entity.update(cx, |h, cx| {
                h.0.pages_mut().unwrap().get_mut(&2).unwrap().mutate_rows(|rows| {
                    rows.push(row(5, 390, "added"));
                });
                h.0.schedule_rebuild_in(false, cx, |h| &mut h.0);
            });
        });
        app.run_until_parked();
        app.update(|cx| {
            let state = &entity.read(cx).0;
            let ids: Vec<_> = state.cues.iter().map(|c| c.occurrences[0].id.get()).collect();
            assert_eq!(ids, [2, 5, 4]);
            let next_ptr_page1 =
                Arc::as_ptr(&state.pages().unwrap()[&1].filtered.as_ref().unwrap().allowed);
            assert_eq!(next_ptr_page1, ptr_page1);
        });
    }
}
