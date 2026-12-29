mod render;

use ui_core::space::has_uploads;
use ui_core::network::{Priority, ReadExecutor};
use ui_dynamics::{DynamicsView, DynamicsEvent, Screen, FeedTab, compose::ResolveComposerChrome};

use std::{
    collections::{HashMap, HashSet},
    num::NonZeroU64,
};

use app_core::{
    Application, Episode, RequestError,
    accounts::Purpose,
    favorites::SubscriptionId,
    links::{LinkTarget, SpaceLink, SpaceSection, VideoId, VideoLink},
    list::ListAction,
    snapshots::{self, SnapshotStore},
    space::{
        SpaceClient,
        content::{
            CollectionId, ContentItem, ContentKind, ContentPage, Cursor, ItemTarget, Medal, Profile,
            SpaceTab,
        },
    },
};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, ScrollHandle, Subscription, Task, Window,
    base::input::{InputEvent, InputState},
};

use ui_core::snapshot::{LoadMode, Read};
use ui_core::accounts::AccountChanges;
use ui_core::playback::{EpisodePage, ListOrigin, ListPlayback};
use ui_core::{preferences::Settings, services::CurrentSettings};
use ui_kit::ui::{Palette, grid::CardGrid, page::PAGE_INSET as INSET};
use ui_library::{
    favorites_view::{DetailOrigin, Location},
    relations_view::{OwnRelationsTab, RelationsEvent, RelationsView},
    space_account_view::{Section as AccountSection, SpaceAccountEvent, SpaceAccountView},
};

const SPACE_CONTENT_WIDTH: f32 = 760.;

pub enum SpaceEvent {
    Dynamic(DynamicsEvent),
    SelectSubpage(SpaceSubpage),
    Profile(NonZeroU64),
    Content(LinkTarget),
    Playlist(ListPlayback),
    Favorites(Location),
    Collection(NonZeroU64, CollectionId, String),
    Relations(OwnRelationsTab),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SpaceSubpage {
    Home,
    Content {
        tab: SpaceTab,
        kind: ContentKind,
    },
    Collection {
        tab: SpaceTab,
        kind: ContentKind,
        id: CollectionId,
        title: String,
    },
    Medals,
    Account(AccountSection),
}

impl SpaceSubpage {
    pub fn dynamics() -> Self {
        Self::Content {
            tab: SpaceTab::Dynamics,
            kind: ContentKind::Dynamics,
        }
    }

    pub fn is_media(&self) -> bool {
        matches!(
            self,
            Self::Home
                | Self::Content {
                    tab: SpaceTab::Home,
                    kind: ContentKind::RecentCoins | ContentKind::RecentLikes
                }
        )
    }

    fn for_tab(tab: SpaceTab, sections: &[ContentKind]) -> Self {
        match (tab, sections.first()) {
            (SpaceTab::Home, _) | (_, None) => Self::Home,
            (SpaceTab::Uploads, Some(ContentKind::Videos)) if sections.len() == 1 => {
                Self::Content { tab, kind: ContentKind::Videos }
            }
            (SpaceTab::Uploads, _) if has_uploads(sections) => {
                Self::Content { tab, kind: ContentKind::AllUploads }
            }
            (_, Some(&kind)) => Self::Content { tab, kind },
        }
    }
}

struct Content {
    tab: SpaceTab,
    kind: ContentKind,
    collection: Option<(CollectionId, String)>,
    keyword: String,
    previous: Vec<(Cursor, Vec<Episode>)>,
    data: Read<ContentPage>,
    playlist: PlaylistPreparation,
}

impl Content {
    fn new(tab: SpaceTab, kind: ContentKind, collection: Option<(CollectionId, String)>) -> Self {
        Self {
            tab,
            kind,
            collection,
            keyword: String::new(),
            previous: Vec::new(),
            data: Read::Idle,
            playlist: PlaylistPreparation::Idle,
        }
    }

    fn upload_overview(&self) -> bool {
        self.tab == SpaceTab::Uploads && self.collection.is_none()
    }

    fn source(&self, profile: Option<&Profile>) -> ContentSource {
        if self.kind == ContentKind::AllUploads
            && let Some(profile) = profile
            && let Some(entry) = profile.tabs.iter().find(|entry| entry.kind == SpaceTab::Uploads)
        {
            let mut kinds = entry
                .sections
                .iter()
                .copied()
                .filter(|kind| matches!(kind, ContentKind::Videos | ContentKind::Articles));
            if let (Some(kind), None) = (kinds.next(), kinds.next()) {
                return ContentSource::Section { kind, keyword: self.keyword.clone() };
            }
        }
        match self.collection {
            Some((id, _)) => ContentSource::Collection(id),
            None => ContentSource::Section { kind: self.kind, keyword: self.keyword.clone() },
        }
    }

    fn queues_videos(&self) -> bool {
        self.kind == ContentKind::AllUploads || self.playlist_scope().is_some()
    }

    fn playlist_scope(&self) -> Option<&'static str> {
        match (&self.collection, self.kind) {
            (Some((CollectionId::Season(_) | CollectionId::Series(_), _)), _) => {
                Some("播放此合集中的全部视频")
            }
            (None, ContentKind::Videos | ContentKind::ChargingVideos) => {
                Some(if self.keyword.is_empty() {
                    "播放此栏目中的全部视频"
                } else {
                    "播放此搜索结果中的全部视频"
                })
            }
            _ => None,
        }
    }

    fn queue(&self, page: &ContentPage, profile: Option<&Profile>) -> (Vec<Episode>, SpacePages) {
        let mut pages = SpacePages {
            source: self.source(profile),
            next: page.next.clone(),
            offsets: self
                .previous
                .iter()
                .filter_map(|(cursor, _)| cursor.offset.clone())
                .collect(),
            number: self.previous.last().map_or(1, |(cursor, _)| cursor.page),
            seen: HashSet::new(),
        };
        let entries = self
            .previous
            .iter()
            .flat_map(|(_, entries)| entries.iter().cloned())
            .chain(video_entries(&page.items))
            .filter(|episode| pages.seen.insert((episode.link.id.clone(), episode.link.part)))
            .collect();
        (entries, pages)
    }

    fn origin(&self) -> ListOrigin {
        if self.collection.is_some() {
            ListOrigin::Collection
        } else {
            ListOrigin::Uploads
        }
    }

    fn playlist_page(&self) -> Option<&ContentPage> {
        let Read::Ready(page) = &self.data else {
            return None;
        };
        (!matches!(self.playlist, PlaylistPreparation::Loading { .. })
            && (!self.previous.is_empty()
                || page.next.is_some()
                || page.items.iter().any(|item| video_link(item).is_some())))
        .then_some(page)
    }
}

#[derive(Clone)]
enum ContentSource {
    Section { kind: ContentKind, keyword: String },
    Collection(CollectionId),
}

impl ContentSource {
    fn fetch(
        &self,
        client: &SpaceClient,
        uid: NonZeroU64,
        cursor: Option<&Cursor>,
    ) -> Result<ContentPage, RequestError> {
        match self {
            Self::Section { kind, keyword } => client.content(uid, *kind, keyword, cursor),
            Self::Collection(id) => client.collection(uid, *id, cursor),
        }
    }
}

#[derive(Clone)]
struct SpacePages {
    source: ContentSource,
    next: Option<Cursor>,
    number: u64,
    offsets: HashSet<String>,
    seen: HashSet<(VideoId, Option<std::num::NonZeroU32>)>,
}

impl SpacePages {
    fn load(&mut self, client: &SpaceClient, uid: NonZeroU64) -> Result<EpisodePage, RequestError> {
        let Some(cursor) = self.next.take() else {
            return Ok(EpisodePage { entries: Vec::new(), has_more: false });
        };
        if cursor.page <= self.number
            || cursor
                .offset
                .as_ref()
                .is_some_and(|offset| offset.is_empty() || !self.offsets.insert(offset.clone()))
        {
            return Err(RequestError::InvalidResponse("分页位置重复或无效。".into()));
        }
        let response = self.source.fetch(client, uid, Some(&cursor))?;
        self.number = cursor.page;
        self.next = response.next;
        let entries = video_entries(&response.items)
            .filter(|episode| self.seen.insert((episode.link.id.clone(), episode.link.part)))
            .collect();
        Ok(EpisodePage { entries, has_more: self.next.is_some() })
    }
}

enum PlaylistPreparation {
    Idle,
    Loading { _task: Task<()> },
    Failed(RequestError),
    Empty,
}

enum Panel {
    Home,
    Content(Box<Content>),
    Dynamics {
        feed: Entity<DynamicsView>,
        _events: Subscription,
    },
    Medals(Read<Vec<Medal>>),
    Account,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    User,
    Mine,
}

#[derive(PartialEq)]
struct Layout {
    inset: f32,
    width: f32,
    scale: f32,
    grid: CardGrid,
}

impl Layout {
    fn content_width(&self) -> f32 {
        self.width.min(SPACE_CONTENT_WIDTH * self.scale)
    }

    fn new(width: f32, mode: Mode, settings: &Settings) -> Self {
        let scale = settings.scale();
        let inset = if width / scale < 560. { INSET / 2. } else { INSET } * scale;
        let width = (width - 2. * inset).max(1.);
        let width = match mode {
            Mode::User => width.min(1200. * scale),
            Mode::Mine => width,
        };
        Self {
            inset,
            width,
            scale,
            grid: if mode == Mode::Mine {
                CardGrid::library(width, settings)
            } else {
                CardGrid::browse(width, settings)
            },
        }
    }
}

struct ProfileRelations {
    view: Entity<RelationsView>,
    _subscriptions: [Subscription; 2],
}

const REACTIONS: [ContentKind; 2] = [ContentKind::RecentCoins, ContentKind::RecentLikes];

#[derive(Default)]
struct ReactionRail {
    scroll: ScrollHandle,
    request: Read<()>,
    seen: HashSet<VideoId>,
}

impl ReactionRail {
    fn append(&mut self, current: &mut ContentPage, page: ContentPage) {
        if self.seen.is_empty() {
            self.seen
                .extend(current.items.iter().filter_map(video_link).map(|link| link.id.clone()));
        }
        let start = current.items.len();
        current.items.extend(
            page.items
                .into_iter()
                .filter(|item| video_link(item).is_none_or(|link| self.seen.insert(link.id.clone()))),
        );
        current.next = page.next.filter(|next| {
            current.items.len() > start
                && current.next.as_ref().is_some_and(|cursor| next.page > cursor.page)
        });
    }
}

enum ProfileRefresh {
    Idle,
    Notice(RequestError),
    Refreshing { _task: Task<()>, notice: Option<RequestError> },
}

enum ProfileState {
    Idle,
    Loading { _task: Task<()> },
    Failed { error: RequestError, retrying: Option<Task<()>> },
    Ready { profile: Box<Profile>, refresh: ProfileRefresh },
}

impl ProfileState {
    fn ready(&self) -> Option<&Profile> {
        match self {
            Self::Ready { profile, .. } => Some(profile),
            Self::Idle | Self::Loading { .. } | Self::Failed { .. } => None,
        }
    }

    fn ready_mut(&mut self) -> Option<&mut Profile> {
        match self {
            Self::Ready { profile, .. } => Some(profile),
            Self::Idle | Self::Loading { .. } | Self::Failed { .. } => None,
        }
    }

    fn is_refreshing(&self) -> bool {
        match self {
            Self::Loading { .. }
            | Self::Failed { retrying: Some(_), .. }
            | Self::Ready { refresh: ProfileRefresh::Refreshing { .. }, .. } => true,
            Self::Idle
            | Self::Failed { retrying: None, .. }
            | Self::Ready {
                refresh: ProfileRefresh::Idle | ProfileRefresh::Notice(_),
                ..
            } => false,
        }
    }

    fn notice(&self) -> Option<&RequestError> {
        match self {
            Self::Ready {
                refresh:
                    ProfileRefresh::Notice(error) | ProfileRefresh::Refreshing { notice: Some(error), .. },
                ..
            } => Some(error),
            Self::Idle
            | Self::Loading { .. }
            | Self::Failed { .. }
            | Self::Ready {
                refresh: ProfileRefresh::Idle | ProfileRefresh::Refreshing { notice: None, .. },
                ..
            } => None,
        }
    }

    fn clear_notice(&mut self) {
        if let Self::Ready { refresh, .. } = self {
            match refresh {
                ProfileRefresh::Notice(_) => *refresh = ProfileRefresh::Idle,
                ProfileRefresh::Refreshing { notice, .. } => *notice = None,
                ProfileRefresh::Idle => {}
            }
        }
    }

    fn start_request(&mut self, task: Task<()>) {
        *self = match std::mem::replace(self, Self::Idle) {
            Self::Idle | Self::Loading { .. } => Self::Loading { _task: task },
            Self::Failed { error, .. } => Self::Failed { error, retrying: Some(task) },
            Self::Ready { profile, .. } => Self::Ready {
                profile,
                refresh: ProfileRefresh::Refreshing { _task: task, notice: None },
            },
        };
    }

    fn install(&mut self, profile: Profile) {
        let refresh = match std::mem::replace(self, Self::Idle) {
            Self::Loading { _task }
            | Self::Failed { retrying: Some(_task), .. }
            | Self::Ready {
                refresh: ProfileRefresh::Refreshing { _task, .. }, ..
            } => ProfileRefresh::Refreshing { _task, notice: None },
            Self::Idle
            | Self::Failed { retrying: None, .. }
            | Self::Ready {
                refresh: ProfileRefresh::Idle | ProfileRefresh::Notice(_),
                ..
            } => ProfileRefresh::Idle,
        };
        *self = Self::Ready { profile: Box::new(profile), refresh };
    }

    fn fail(&mut self, error: RequestError) {
        *self = match std::mem::replace(self, Self::Idle) {
            Self::Idle => Self::Failed { error, retrying: None },
            Self::Loading { _task } => Self::Failed { error, retrying: Some(_task) },
            Self::Failed { retrying, .. } => Self::Failed { error, retrying },
            Self::Ready { profile, refresh } => {
                let refresh = match refresh {
                    ProfileRefresh::Refreshing { _task, .. } => {
                        ProfileRefresh::Refreshing { _task, notice: Some(error) }
                    }
                    ProfileRefresh::Idle | ProfileRefresh::Notice(_) => ProfileRefresh::Notice(error),
                };
                Self::Ready { profile, refresh }
            }
        };
    }

    fn finish_request(&mut self) {
        *self = match std::mem::replace(self, Self::Idle) {
            Self::Idle | Self::Loading { .. } => Self::Idle,
            Self::Failed { error, .. } => Self::Failed { error, retrying: None },
            Self::Ready { profile, refresh } => {
                let refresh = match refresh {
                    ProfileRefresh::Refreshing { notice: Some(error), .. } => {
                        ProfileRefresh::Notice(error)
                    }
                    ProfileRefresh::Refreshing { notice: None, .. } => ProfileRefresh::Idle,
                    other @ (ProfileRefresh::Idle | ProfileRefresh::Notice(_)) => other,
                };
                Self::Ready { profile, refresh }
            }
        };
    }
}

pub struct SpaceView {
    composer_chrome: ResolveComposerChrome,
    link: SpaceLink,
    mode: Mode,
    accounts: Option<(Entity<ui_account::AccountView>, Subscription)>,
    viewer: Option<NonZeroU64>,
    account_revision: u64,
    profile: ProfileState,
    dynamic_count: Option<u64>,
    emotes: Read<HashMap<String, String>>,
    mine_checked: Option<std::time::Instant>,
    panel: Panel,
    pending_subpage: Option<SpaceSubpage>,
    relations: Option<ProfileRelations>,
    account: Option<(Entity<SpaceAccountView>, Subscription)>,
    input: Entity<InputState>,
    search_trigger: gpui_kit::FocusHandle,
    search_open: bool,
    scroll: ScrollHandle,
    rails: [ReactionRail; REACTIONS.len()],
    reaction: ContentKind,
    unavailable_tab: bool,
    palette: Palette,
    layout: Layout,
    _input_events: Subscription,
}

impl EventEmitter<SpaceEvent> for SpaceView {}

impl SpaceView {
    pub fn new(
        link: SpaceLink,
        composer_chrome: ResolveComposerChrome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_mode(link, Mode::User, composer_chrome, window, cx)
    }

    pub fn for_mine(
        link: SpaceLink,
        accounts: Entity<ui_account::AccountView>,
        composer_chrome: ResolveComposerChrome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self::with_mode(link, Mode::Mine, composer_chrome, window, cx);
        let updates = cx.observe(&accounts, |_, _, cx| cx.notify());
        view.viewer = Some(view.link.uid);
        view.accounts = Some((accounts, updates));
        view
    }

    fn with_mode(
        link: SpaceLink,
        mode: Mode,
        composer_chrome: ResolveComposerChrome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_global::<ui_core::feed::WatchLater>(|_, cx| cx.notify())
            .detach();
        let input = cx.new(|cx| InputState::new(window, cx));
        let input_events = cx.subscribe_in(&input, window, |view, _, event, _, cx| {
            if matches!(event, InputEvent::Blur) && view.input.read(cx).value().trim().is_empty() {
                view.search_open = false;
                cx.notify();
            }
            if matches!(event, InputEvent::PressEnter { .. })
                || (matches!(event, InputEvent::Change)
                    && match &view.panel {
                        Panel::Content(content) => !content.keyword.is_empty(),
                        Panel::Dynamics { feed, .. } => !feed.read(cx).space_keyword().is_empty(),
                        _ => false,
                    }
                    && view.input.read(cx).value().trim().is_empty())
            {
                view.search(cx);
            }
        });
        Self {
            link,
            composer_chrome,
            mode,
            accounts: None,
            viewer: None,
            account_revision: AccountChanges::revision(cx, Purpose::Main),
            profile: ProfileState::Idle,
            dynamic_count: None,
            emotes: Read::Idle,
            mine_checked: None,
            panel: Panel::Home,
            pending_subpage: None,
            relations: None,
            account: None,
            input,
            search_trigger: cx.focus_handle().tab_stop(true),
            search_open: false,
            scroll: ScrollHandle::new(),
            rails: Default::default(),
            reaction: ContentKind::RecentCoins,
            unavailable_tab: false,
            palette: Palette::LIGHT,
            layout: Layout::new(0., mode, &cx.global::<CurrentSettings>().0),
            _input_events: input_events,
        }
    }

    pub fn link(&self) -> SpaceLink {
        self.link
    }

    pub fn subpage(&self, cx: &App) -> Option<SpaceSubpage> {
        self.profile.ready()?;
        Some(match &self.panel {
            Panel::Home => SpaceSubpage::Home,
            Panel::Dynamics { .. } => SpaceSubpage::Content {
                tab: SpaceTab::Dynamics,
                kind: ContentKind::Dynamics,
            },
            Panel::Content(content) => {
                let Content { tab, kind, collection, .. } = content.as_ref();
                if let Some((id, title)) = collection {
                    SpaceSubpage::Collection {
                        tab: *tab,
                        kind: *kind,
                        id: *id,
                        title: title.clone(),
                    }
                } else {
                    SpaceSubpage::Content { tab: *tab, kind: *kind }
                }
            }
            Panel::Medals(_) => SpaceSubpage::Medals,
            Panel::Account => SpaceSubpage::Account(self.account.as_ref()?.0.read(cx).section()),
        })
    }

    pub fn restore_subpage(
        &mut self,
        subpage: SpaceSubpage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profile.ready().is_none() {
            self.pending_subpage = Some(subpage);
        } else if !self.apply_subpage(subpage, window, cx) {
            self.apply_link(window, cx);
        }
    }

    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Panel::Dynamics { feed, .. } = &self.panel {
            feed.update(cx, |feed, cx| feed.activate(cx));
        }
        if self.mode == Mode::Mine {
            if !self.refreshing()
                && self
                    .mine_checked
                    .is_none_or(|time| time.elapsed() >= std::time::Duration::from_secs(30))
            {
                self.fetch_mine(LoadMode::Open, window, cx);
            }
            return;
        }
        let client = ui_core::services::application(cx).space_client();
        let viewer = client.as_ref().ok().and_then(|client| client.uid());
        let revision = AccountChanges::revision(cx, Purpose::Main);
        let account_changed = revision != self.account_revision;
        self.account_revision = revision;
        if viewer != self.viewer || (client.is_err() && self.profile.ready().is_some()) {
            self.viewer = viewer;
            self.panel = Panel::Home;
            self.relations = None;
            self.account = None;
            self.profile = ProfileState::Idle;
            self.scroll.set_offset(Default::default());
        } else if account_changed {
            self.load_content(cx);
        }
        if let Some(relations) = &self.relations {
            relations.view.update(cx, |view, cx| view.activate(cx));
        }
        if !self.refreshing() && self.profile.ready().is_none() {
            self.fetch_profile(client, window, cx);
        }
    }

    pub(crate) fn content_scroll(&self) -> Option<&ScrollHandle> {
        (!matches!(self.panel, Panel::Dynamics { .. })).then_some(&self.scroll)
    }

    pub fn refreshing(&self) -> bool {
        self.profile.is_refreshing()
    }

    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.refreshing() {
            return;
        }
        self.profile.clear_notice();
        self.reload_profile(window, cx);
        match self.panel {
            Panel::Content(_) => self.load_content(cx),
            Panel::Dynamics { ref feed, .. } => feed.update(cx, |view, cx| view.refresh(cx)),
            Panel::Medals(_) => self.load_medals(cx),
            Panel::Home | Panel::Account => {}
        }
    }

    pub fn deactivate(&mut self) {
        if let Panel::Content(content) = &mut self.panel {
            content.playlist = PlaylistPreparation::Idle;
        }
    }

    pub fn set_layout(
        &mut self,
        width: f32,
        palette: Palette,
        settings: &Settings,
        cx: &mut Context<Self>,
    ) {
        let layout = Layout::new(width, self.mode, settings);
        let changed = self.layout != layout || self.palette != palette;
        self.layout = layout;
        if let Panel::Dynamics { feed, .. } = &self.panel {
            feed.update(cx, |feed, cx| {
                feed.set_layout(
                    self.layout.width,
                    Some(self.layout.content_width()),
                    palette,
                    settings,
                    cx,
                )
            });
        }
        if self.palette != palette {
            self.palette = palette;
            if let Some(relations) = &self.relations {
                relations.view.update(cx, |view, cx| view.set_palette(palette, cx));
            }
            if let Some((view, _)) = &self.account {
                view.update(cx, |view, cx| view.set_palette(palette, cx));
            }
        }
        if changed {
            cx.notify();
        }
    }

    fn reload_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Mine {
            self.fetch_mine(LoadMode::Refresh, window, cx);
        } else {
            let client = current_client(ui_core::services::application(cx), self.viewer);
            self.fetch_profile(client, window, cx);
        }
    }

    fn fetch_mine(&mut self, mode: LoadMode, window: &mut Window, cx: &mut Context<Self>) {
        let uid = self.link.uid;
        let api = ui_core::services::application(cx);
        let profile = snapshots::mine_profile(uid);
        let count = snapshots::mine_dynamic_count(uid);
        let executor = cx.background_executor().clone();
        let load = cx.background_executor().spawn(async move {
            let store = api.snapshots();
            let revision = store.revision();
            let (cached, fetch) = mine_profile_plan(store, uid, mode);
            let (dynamic_count, fetch_count) = mode.plan(|| count.read(store));
            let requests = (fetch || fetch_count).then(|| {
                let client = current_client(api.clone(), Some(uid));
                let stats = fetch_count.then(|| {
                    let api = api.clone();
                    let client = client.clone();
                    executor.spawn_read(Priority::Background, async move {
                        let value = client?.mine_dynamic_count()?;
                        count.write_at(api.snapshots(), revision, &value);
                        Ok::<_, RequestError>(value)
                    })
                });
                let details = fetch.then(|| {
                    let background = executor.clone();
                    executor.spawn_read(Priority::Interactive, async move {
                        let client = client?;
                        let banner_client = client.clone();
                        let banner = background.spawn_read(Priority::Background, async move {
                            banner_client.mine_banner()
                        });
                        let value = client.mine_profile()?;
                        let mut expanded = value.clone();
                        let executor = background.clone();
                        let previews = background.spawn(async move {
                            let errors = expand_previews(&mut expanded, &client, &executor).await;
                            expanded.banner = banner.await.unwrap_or_else(|_| {
                                eprintln!("无法读取用户空间横幅（UID {uid}）");
                                None
                            });
                            if errors.is_empty() {
                                profile.write_at(api.snapshots(), revision, &expanded);
                            }
                            (expanded.previews, expanded.banner, errors)
                        });
                        Ok((value, previews))
                    })
                });
                (details, stats)
            });
            (cached, dynamic_count, requests)
        });
        let task = cx.spawn_in(window, async move |view, cx| {
            let (cached, dynamic_count, requests) = load.await;
            if cached.is_some() || dynamic_count.is_some() {
                let _ = view.update_in(cx, |view, window, cx| {
                    if let Some(value) = cached
                        && view.profile.ready().is_none()
                    {
                        view.install_profile(value, window, cx);
                    }
                    if dynamic_count.is_some() {
                        view.dynamic_count = dynamic_count;
                    }
                    cx.notify();
                });
            }
            let (details, stats) = requests.unwrap_or_default();
            let mut previews = None;
            if let Some(details) = details {
                let response = details.await.map(|(value, task)| {
                    previews = Some(task);
                    value
                });
                let _ = view.update_in(cx, |view, window, cx| {
                    let mut response = response;
                    if let (Some(current), Ok(next)) = (view.profile.ready_mut(), &mut response) {
                        std::mem::swap(&mut next.previews, &mut current.previews);
                        next.banner = current.banner.take();
                    }
                    view.finish_profile(response, window, cx);
                });
            }
            let count = if let Some(stats) = stats {
                Some(stats.await)
            } else {
                None
            };
            let _ = view.update(cx, |view, cx| {
                match count {
                    Some(Ok(value)) => view.dynamic_count = Some(value),
                    Some(Err(_)) => eprintln!("无法读取当前账号的动态数（UID {uid}）"),
                    None => {}
                }
                cx.notify();
            });
            let expanded = if let Some(task) = previews {
                Some(task.await)
            } else {
                None
            };
            let _ = view.update(cx, |view, cx| {
                view.profile.finish_request();
                if let Some(profile) = view.profile.ready_mut() {
                    if let Some((previews, banner, mut errors)) = expanded {
                        profile.banner = banner;
                        profile.previews = previews;
                        for (kind, rail) in REACTIONS.into_iter().zip(&mut view.rails) {
                            rail.seen.clear();
                            rail.request = errors.remove(&kind).map_or(Read::Idle, Read::Failed);
                        }
                    }
                    view.mine_checked = Some(std::time::Instant::now());
                }
                cx.notify();
            });
        });
        self.profile.start_request(task);
        cx.notify();
    }

    fn append_reaction(&mut self, index: usize, cx: &mut Context<Self>) {
        let kind = REACTIONS[index];
        let revision = self.account_revision;
        if self.refreshing() || revision != AccountChanges::revision(cx, Purpose::Main) {
            return;
        }
        let Some(profile) = self.profile.ready() else {
            return;
        };
        let Some((_, page)) = profile.previews.iter().find(|(key, _)| *key == kind) else {
            return;
        };
        let rail = &mut self.rails[index];
        if matches!(rail.request, Read::Loading { .. })
            || (page.next.is_none() && !matches!(rail.request, Read::Failed(_)))
        {
            return;
        }
        let uid = profile.uid;
        let cursor = page.next.clone();
        let api = ui_core::services::application(cx);
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Background, async move {
                    current_client(api, Some(uid))?.content(uid, kind, "", cursor.as_ref())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if revision != AccountChanges::revision(cx, Purpose::Main) {
                    return;
                }
                let Some(profile) = view.profile.ready_mut() else {
                    return;
                };
                let Some((_, current)) = profile.previews.iter_mut().find(|(key, _)| *key == kind)
                else {
                    return;
                };
                let rail = &mut view.rails[index];
                rail.request = match result {
                    Ok(page) => {
                        if current.next.is_some() {
                            rail.append(current, page);
                        } else {
                            *current = page;
                        }
                        Read::Idle
                    }
                    Err(error) => Read::Failed(error),
                };
                cx.notify();
            });
        });
        rail.request = Read::Loading { _task: task };
        cx.notify();
    }

    fn fetch_profile(
        &mut self,
        client: Result<SpaceClient, RequestError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let uid = self.link.uid;
        let task = cx.spawn_in(window, async move |view, cx| {
            let response = cx
                .background_executor()
                .spawn_read(Priority::Interactive, async move { client?.profile(uid) })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.profile.finish_request();
                view.finish_profile(response, window, cx);
            });
        });
        self.profile.start_request(task);
        cx.notify();
    }

    fn finish_profile(
        &mut self,
        response: Result<Profile, RequestError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match response {
            Ok(profile) => self.install_profile(profile, window, cx),
            Err(error) => self.profile.fail(error),
        }
        cx.notify();
    }

    fn install_profile(&mut self, profile: Profile, window: &mut Window, cx: &mut Context<Self>) {
        let initial = self.profile.ready().is_none();
        if self.mode == Mode::User {
            let relations = self.relations.get_or_insert_with(|| {
                let view = cx.new(|cx| {
                    let mut view = RelationsView::new(self.link.uid, self.viewer, window, cx);
                    view.set_palette(self.palette, cx);
                    view.activate(cx);
                    view
                });
                let events = cx.subscribe(&view, |_, _, event: &RelationsEvent, cx| {
                    let RelationsEvent::OpenSpace(uid) = *event;
                    cx.emit(SpaceEvent::Profile(uid));
                });
                let updates = cx.observe(&view, |_, _, cx| cx.notify());
                ProfileRelations { view, _subscriptions: [events, updates] }
            });
            relations.view.update(cx, |view, cx| {
                view.set_counts(profile.following, profile.followers, cx);
                view.set_name(&profile.name, cx);
            });
        }
        if let Some((account, _)) = &self.account {
            account.update(cx, |view, cx| view.set_avatar(profile.avatar.clone(), cx));
        }
        self.profile.install(profile);
        if initial {
            if let Some(subpage) = self.pending_subpage.take() {
                self.restore_subpage(subpage, window, cx);
            } else {
                self.apply_link(window, cx);
            }
        }
    }

    fn apply_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Mine {
            if !self.apply_subpage(SpaceSubpage::dynamics(), window, cx) {
                self.apply_subpage(SpaceSubpage::Account(AccountSection::Profile), window, cx);
            }
            return;
        }
        let preferred = match self.link.section {
            SpaceSection::Home => None,
            SpaceSection::Dynamics => Some((SpaceTab::Dynamics, ContentKind::Dynamics)),
            SpaceSection::Videos => Some((SpaceTab::Uploads, ContentKind::Videos)),
            SpaceSection::Collections => Some((SpaceTab::Uploads, ContentKind::Collections)),
            SpaceSection::Articles => Some((SpaceTab::Uploads, ContentKind::Articles)),
            SpaceSection::Favorites => Some((SpaceTab::Favorites, ContentKind::Favorites)),
            SpaceSection::Bangumi => Some((SpaceTab::Bangumi, ContentKind::Bangumi)),
            SpaceSection::Courses => Some((SpaceTab::Courses, ContentKind::Courses)),
        };
        if let Some((tab, kind)) = preferred
            && self.apply_subpage(SpaceSubpage::Content { tab, kind }, window, cx)
        {
            return;
        }
        let Some(profile) = self.profile.ready() else {
            return;
        };
        let default = profile
            .default_tab
            .and_then(|default| profile.tabs.iter().find(|tab| tab.kind == default))
            .or_else(|| profile.tabs.first())
            .map_or(SpaceSubpage::Home, |tab| SpaceSubpage::for_tab(tab.kind, &tab.sections));
        self.apply_subpage(default, window, cx);
        self.unavailable_tab = preferred.is_some();
        cx.notify();
    }

    fn apply_subpage(
        &mut self,
        subpage: SpaceSubpage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(profile) = self.profile.ready() else {
            return false;
        };
        let available = match &subpage {
            SpaceSubpage::Home => true,
            SpaceSubpage::Collection {
                tab: SpaceTab::Uploads,
                kind: ContentKind::Collections,
                id: CollectionId::Series(_),
                ..
            } => true,
            SpaceSubpage::Content { tab, kind } | SpaceSubpage::Collection { tab, kind, .. } => {
                profile.tabs.iter().any(|entry| {
                    entry.kind == *tab
                        && (entry.sections.contains(kind)
                            || (*kind == ContentKind::AllUploads
                                && *tab == SpaceTab::Uploads
                                && has_uploads(&entry.sections)))
                }) || (*tab == SpaceTab::Home
                    && profile.previews.iter().any(|(preview, _)| preview == kind))
            }
            SpaceSubpage::Medals => profile.medals_visible,
            SpaceSubpage::Account(_) => self.viewer == Some(self.link.uid),
        };
        if !available {
            return false;
        }
        self.unavailable_tab = false;
        let unchanged = self.subpage(cx).as_ref() == Some(&subpage);
        if !unchanged {
            self.scroll.set_offset(Default::default());
        }
        match subpage {
            SpaceSubpage::Account(section) => self.open_account(section, window, cx),
            _ if unchanged => {}
            SpaceSubpage::Home => self.panel = Panel::Home,
            SpaceSubpage::Content { tab, kind } => {
                self.open_content(tab, kind, None, window, cx);
            }
            SpaceSubpage::Collection { tab, kind, id, title } => {
                self.open_content(tab, kind, Some((id, title)), window, cx);
            }
            SpaceSubpage::Medals => self.load_medals(cx),
        }
        cx.notify();
        true
    }

    fn open_content(
        &mut self,
        tab: SpaceTab,
        kind: ContentKind,
        collection: Option<(CollectionId, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search_open = false;
        if collection.is_none()
            && let Some(label) = search_label(kind, self.viewer == Some(self.link.uid))
        {
            self.input.update(cx, |input, cx| {
                input.set_placeholder(label, window, cx);
                input.set_value("", window, cx);
            });
        }
        if kind == ContentKind::Dynamics
            && let Some(profile) = self.profile.ready()
        {
            let person = app_core::dynamics::Person {
                id: profile.uid,
                name: profile.name.clone(),
                avatar: profile.avatar.clone(),
            };
            let feed =
                cx.new(|cx| DynamicsView::new(Screen::User(person), self.composer_chrome, window, cx));
            let events = cx.subscribe(&feed, |_, _, event: &DynamicsEvent, cx| {
                cx.emit(SpaceEvent::Dynamic(event.clone()))
            });
            let settings = cx.global::<CurrentSettings>().0.clone();
            feed.update(cx, |view, cx| {
                view.set_layout(
                    self.layout.width,
                    Some(self.layout.content_width()),
                    self.palette,
                    &settings,
                    cx,
                );
                view.set_space_filter(FeedTab::All, String::new(), cx);
            });
            self.panel = Panel::Dynamics { feed, _events: events };
            return;
        }
        self.panel = Panel::Content(Box::new(Content::new(tab, kind, collection)));
        self.load_content(cx);
    }

    fn select_collection(
        &self,
        tab: SpaceTab,
        kind: ContentKind,
        collection: CollectionId,
        title: &str,
        cx: &mut Context<Self>,
    ) {
        let location = match collection {
            CollectionId::Favorite(id) => Some((SubscriptionId::Folder(id), DetailOrigin::Folder)),
            CollectionId::Season(_) | CollectionId::SubscribedSeason(_) | CollectionId::Series(_) => {
                cx.emit(SpaceEvent::Collection(self.link.uid, collection, title.to_owned()));
                return;
            }
            _ => None,
        };
        if let Some((id, origin)) = location {
            cx.emit(SpaceEvent::Favorites(Location::Detail {
                id,
                title: title.to_owned(),
                origin,
            }));
            return;
        }
        cx.emit(SpaceEvent::SelectSubpage(SpaceSubpage::Collection {
            tab,
            kind,
            id: collection,
            title: title.to_owned(),
        }));
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        if let Panel::Dynamics { feed, .. } = &self.panel {
            let keyword = self.input.read(cx).value().trim().to_owned();
            feed.update(cx, |view, cx| {
                view.set_space_filter(view.space_filter().unwrap_or(FeedTab::All), keyword, cx)
            });
            return;
        }
        let Panel::Content(content) = &mut self.panel else {
            return;
        };
        if content.collection.is_some()
            || search_label(content.kind, self.viewer == Some(self.link.uid)).is_none()
        {
            return;
        }
        self.input.read(cx).value().trim().clone_into(&mut content.keyword);
        content.previous.clear();
        self.load_content(cx);
    }

    fn paginate(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Panel::Content(content) = &mut self.panel else {
            return;
        };
        if forward {
            let Read::Ready(page) = &content.data else {
                return;
            };
            let Some(next) = &page.next else { return };
            let entries = if content.queues_videos() {
                video_entries(&page.items).collect()
            } else {
                Vec::new()
            };
            content.previous.push((next.clone(), entries));
        } else if !content.previous.is_empty() {
            content.previous.pop();
        } else {
            return;
        }
        self.scroll.set_offset(Default::default());
        self.load_content(cx);
    }

    fn load_content(&mut self, cx: &mut Context<Self>) {
        let Panel::Content(content) = &mut self.panel else {
            return;
        };
        let uid = self.link.uid;
        let viewer = self.viewer;
        let api = ui_core::services::application(cx);
        let source = content.source(self.profile.ready());
        let cursor = content.previous.last().map(|(cursor, _)| cursor.clone());
        content.playlist = PlaylistPreparation::Idle;
        let task = cx.spawn(async move |view, cx| {
            let response = cx
                .background_executor()
                .spawn_read(Priority::Interactive, async move {
                    let client = current_client(api, viewer)?;
                    source.fetch(&client, uid, cursor.as_ref())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if let Panel::Content(content) = &mut view.panel {
                    content.data = response.into();
                    if content.upload_overview()
                        && matches!(view.emotes, Read::Idle | Read::Failed(_))
                        && let Read::Ready(page) = &content.data
                        && page.items.iter().any(|item| ui_dynamics::has_emote_token(&item.title))
                    {
                        view.load_emotes(cx);
                    }
                    cx.notify();
                }
            });
        });
        content.data = Read::Loading { _task: task };
        cx.notify();
    }

    fn load_emotes(&mut self, cx: &mut Context<Self>) {
        let api = ui_core::services::application(cx);
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Background, async move {
                    api.comments()
                        .comment_emotes(None)
                        .map(|emotes| emotes.into_iter().map(|emote| (emote.token, emote.url)).collect())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.emotes = result.into();
                cx.notify();
            });
        });
        self.emotes = Read::Loading { _task: task };
    }

    fn video_queue(&self, kind: ContentKind, link: &VideoLink) -> Option<ListPlayback> {
        let preview;
        let (content, page) = match &self.panel {
            Panel::Content(content) if content.kind == kind => {
                let Read::Ready(page) = &content.data else {
                    return None;
                };
                (content.as_ref(), page)
            }
            Panel::Home => {
                let (_, page) = self.profile.ready()?.previews.iter().find(|(key, _)| *key == kind)?;
                preview = Content::new(SpaceTab::Home, kind, None);
                (&preview, page)
            }
            _ => return None,
        };
        if !content.queues_videos() {
            return None;
        }
        let (entries, mut pages) = content.queue(page, self.profile.ready());
        let playback = ListPlayback::from_video(content.origin(), entries, link)?;
        if pages.next.is_none() {
            return Some(playback);
        }
        let viewer = self.viewer;
        let uid = self.link.uid;
        let mut client = None;
        Some(playback.with_pages(move |api| {
            let client = match &client {
                Some(client) => client,
                None => client.insert(current_client(api.clone(), viewer)?),
            };
            pages.load(client, uid)
        }))
    }

    fn open_content_item(&self, kind: ContentKind, target: &LinkTarget, cx: &mut Context<Self>) {
        if self.account_revision != AccountChanges::revision(cx, Purpose::Main) {
            return;
        }
        if let LinkTarget::Video(link) = target
            && let Some(playback) = self.video_queue(kind, link)
        {
            cx.emit(SpaceEvent::Playlist(playback));
        } else {
            cx.emit(SpaceEvent::Content(target.clone()));
        }
    }

    fn prepare_playlist(&mut self, action: ListAction, _: &mut Window, cx: &mut Context<Self>) {
        let Panel::Content(content) = &mut self.panel else {
            return;
        };
        let revision = self.account_revision;
        if revision != AccountChanges::revision(cx, Purpose::Main) || content.playlist_scope().is_none()
        {
            return;
        }
        let Some(page) = content.playlist_page() else {
            return;
        };
        let (mut entries, mut pages) = content.queue(page, self.profile.ready());
        let origin = content.origin();
        let uid = self.link.uid;
        let viewer = self.viewer;
        let api = ui_core::services::application(cx);
        let scope = ui_core::playback::ResumeScope::read(cx);
        let continuing = action == ListAction::Continue
            && origin == ListOrigin::Collection
            && !cx.global::<ui_core::incognito::Incognito>().is_enabled();
        let history_flush = continuing.then(|| ui_core::services::LocalHistory::pending_flush(cx));
        let sync = ui_core::watch_sync::scope(cx).is_some();
        let task = cx.spawn(async move |view, cx| {
            let executor = cx.background_executor();
            let result = async {
                if pages.next.is_some() {
                    let reader = api.clone();
                    let client = executor.spawn(async move { current_client(reader, viewer) }).await?;
                    while pages.next.is_some() {
                        let client = client.clone();
                        let (next, page) = executor
                            .spawn_read(Priority::Interactive, async move {
                                let page = pages.load(&client, uid);
                                (pages, page)
                            })
                            .await;
                        pages = next;
                        entries.extend(page?.entries);
                    }
                }
                if continuing {
                    entries.reverse();
                    return executor
                        .spawn_read(Priority::Playback, async move {
                            if let Some(flush) = history_flush {
                                flush.await;
                            }
                            let identity = ui_core::services::LocalHistory::playback_identity(&api);
                            let target = api.episode_history(&entries, identity, sync)?.continuation();
                            Ok((entries, Some(target)))
                        })
                        .await;
                }
                Ok((entries, None))
            }
            .await;
            let _ = view.update(cx, |view, cx| {
                let Panel::Content(content) = &mut view.panel else {
                    return;
                };
                content.playlist = PlaylistPreparation::Idle;
                if revision == AccountChanges::revision(cx, Purpose::Main) {
                    match result {
                        Ok((entries, target)) if scope == ui_core::playback::ResumeScope::read(cx) => {
                            let playlist = match target {
                                Some(target) => ListPlayback::continuing(origin, entries, target),
                                None => ListPlayback::new(origin, entries, action, cx),
                            };
                            if let Some(playlist) = playlist {
                                cx.emit(SpaceEvent::Playlist(playlist));
                            } else {
                                content.playlist = PlaylistPreparation::Empty;
                            }
                        }
                        Ok(_) => {}
                        Err(error) => content.playlist = PlaylistPreparation::Failed(error),
                    }
                }
                cx.notify();
            });
        });
        content.playlist = PlaylistPreparation::Loading { _task: task };
        cx.notify();
    }

    fn load_medals(&mut self, cx: &mut Context<Self>) {
        let uid = self.link.uid;
        let viewer = self.viewer;
        let api = ui_core::services::application(cx);
        let task = cx.spawn(async move |view, cx| {
            let response =
                cx.background_executor()
                    .spawn_read(Priority::Interactive, async move {
                        current_client(api, viewer)?.medals(uid)
                    })
                    .await;
            let _ = view.update(cx, |view, cx| {
                if let Panel::Medals(medals) = &mut view.panel {
                    *medals = response.into();
                    cx.notify();
                }
            });
        });
        self.panel = Panel::Medals(Read::Loading { _task: task });
        cx.notify();
    }

    fn open_account(&mut self, section: AccountSection, window: &mut Window, cx: &mut Context<Self>) {
        let Some(uid) = self.viewer.filter(|uid| *uid == self.link.uid) else {
            return;
        };
        let (account, _) = self.account.get_or_insert_with(|| {
            let view = cx.new(|cx| {
                let mut view = SpaceAccountView::new(uid, section, window, cx);
                if let Some(profile) = self.profile.ready() {
                    view.set_avatar(profile.avatar.clone(), cx);
                }
                view.set_palette(self.palette, cx);
                view
            });
            let events =
                cx.subscribe_in(&view, window, |view, _, event: &SpaceAccountEvent, window, cx| {
                    match *event {
                        SpaceAccountEvent::ProfileChanged => {
                            view.reload_profile(window, cx);
                        }
                        SpaceAccountEvent::SelectSection(section) => {
                            if matches!(view.panel, Panel::Account) {
                                cx.emit(SpaceEvent::SelectSubpage(SpaceSubpage::Account(section)));
                            }
                        }
                    }
                });
            (view, events)
        });
        account.update(cx, |view, cx| view.restore_section(section, window, cx));
        self.panel = Panel::Account;
    }
}

async fn expand_previews(
    profile: &mut Profile,
    client: &SpaceClient,
    executor: &gpui_kit::BackgroundExecutor,
) -> HashMap<ContentKind, RequestError> {
    let uid = profile.uid;
    let mut requests = Vec::new();
    for (kind, preview) in &mut profile.previews {
        let kind = *kind;
        if REACTIONS.contains(&kind) {
            let client = client.clone();
            let task = executor
                .spawn_read(Priority::Background, async move { client.content(uid, kind, "", None) });
            requests.push((kind, preview, task));
        }
    }
    let mut errors = HashMap::new();
    for (kind, preview, task) in requests {
        match task.await {
            Ok(page) => *preview = page,
            Err(error) => {
                eprintln!("无法补全空间预览（UID {uid}，{}）", kind.label());
                errors.insert(kind, error);
            }
        }
    }
    errors
}

fn mine_profile_plan(
    store: &dyn SnapshotStore,
    uid: NonZeroU64,
    mode: LoadMode,
) -> (Option<Profile>, bool) {
    mode.plan(|| {
        snapshots::mine_profile(uid).read(store).and_then(|value| {
            let valid = value.uid == uid
                && value.previews.iter().all(|(kind, page)| {
                    page.next
                        .as_ref()
                        .is_none_or(|next| REACTIONS.contains(kind) && *next == Cursor::next(1, None))
                });
            valid.then_some(value)
        })
    })
}

fn current_client(api: Application, viewer: Option<NonZeroU64>) -> Result<SpaceClient, RequestError> {
    let client = api.space_client()?;
    if client.uid() != viewer {
        return Err(RequestError::Unavailable("主账号已切换，请重新打开用户空间。".into()));
    }
    Ok(client)
}

fn search_label(kind: ContentKind, own: bool) -> Option<&'static str> {
    match kind {
        ContentKind::Videos | ContentKind::Articles | ContentKind::AllUploads => Some("搜索投稿"),
        ContentKind::Dynamics => Some(if own {
            "搜索我的动态"
        } else {
            "搜索 TA 的动态"
        }),
        _ => None,
    }
}

fn video_link(item: &ContentItem) -> Option<&VideoLink> {
    match &item.target {
        ItemTarget::Link(LinkTarget::Video(link)) => Some(link),
        _ => None,
    }
}

fn video_entries(items: &[ContentItem]) -> impl Iterator<Item = Episode> + '_ {
    items.iter().filter_map(|item| {
        Some(Episode {
            cover: item.image.clone(),
            link: video_link(item)?.clone(),
            cid: None,
            title: item.title.clone(),
            duration: item.video_metadata.as_ref().and_then(|video| video.duration),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ui_core::snapshot::fixtures::Snapshots;

    #[test]
    fn space_search_uses_profile_owner_and_uploads_open_on_all() {
        assert_eq!(search_label(ContentKind::Dynamics, true), Some("搜索我的动态"));
        assert_eq!(search_label(ContentKind::Dynamics, false), Some("搜索 TA 的动态"));
        assert_eq!(
            SpaceSubpage::for_tab(SpaceTab::Uploads, &[ContentKind::Articles]),
            SpaceSubpage::Content {
                tab: SpaceTab::Uploads,
                kind: ContentKind::AllUploads
            }
        );
        assert_eq!(
            SpaceSubpage::for_tab(SpaceTab::Uploads, &[ContentKind::Videos]),
            SpaceSubpage::Content { tab: SpaceTab::Uploads, kind: ContentKind::Videos }
        );
        assert_eq!(
            SpaceSubpage::for_tab(SpaceTab::Uploads, &[ContentKind::Videos, ContentKind::Articles]),
            SpaceSubpage::Content {
                tab: SpaceTab::Uploads,
                kind: ContentKind::AllUploads
            }
        );
        assert_eq!(
            SpaceSubpage::for_tab(SpaceTab::Uploads, &[ContentKind::Collections]),
            SpaceSubpage::Content {
                tab: SpaceTab::Uploads,
                kind: ContentKind::Collections
            }
        );
    }

    #[test]
    fn only_activity_belongs_to_personal_media() {
        assert!(SpaceSubpage::Home.is_media());
        assert!(!SpaceSubpage::dynamics().is_media());
        for kind in [ContentKind::RecentCoins, ContentKind::RecentLikes] {
            assert!(SpaceSubpage::Content { tab: SpaceTab::Home, kind }.is_media());
        }
    }

    fn reaction_item(id: u64) -> ContentItem {
        ContentItem {
            article_id: None,
            title: id.to_string(),
            description: String::new(),
            image: None,
            target: ItemTarget::Link(LinkTarget::Video(VideoLink {
                id: VideoId::Av(NonZeroU64::new(id).unwrap()),
                part: None,
                start: None,
            })),
            video_metadata: None,
        }
    }

    #[test]
    fn upload_grid_keeps_mixed_items_and_the_playlist_in_the_same_order() {
        let mut video = reaction_item(2);
        video.title = "[支持] 原始投稿标题".into();
        video.video_metadata = Some(app_core::space::content::VideoMetadata {
            creator: Some("作者".into()),
            duration: Some(std::time::Duration::from_secs(61)),
            views: None,
            published_at: None,
        });
        let article = ContentItem { target: ItemTarget::None, ..reaction_item(1) };
        let page = ContentPage::numbered(vec![article, video.clone(), reaction_item(3)], 1, true);
        assert_eq!(page.next, Some(Cursor::next(1, None)));
        let playlist: Vec<_> = video_entries(&page.items).collect();
        assert_eq!(playlist.len(), 2);
        assert_eq!(playlist[0].title, video.title);
        assert_eq!(playlist[0].duration, Some(std::time::Duration::from_secs(61)));
        assert_eq!(playlist[1].title, "3");
    }

    #[test]
    fn upload_queue_starts_on_the_selected_page_and_keeps_previous_videos_once() {
        let mut content = Content::new(SpaceTab::Uploads, ContentKind::AllUploads, None);
        let first = [reaction_item(1), reaction_item(2)];
        content
            .previous
            .push((Cursor::next(1, None), video_entries(&first).collect()));
        let page =
            ContentPage::numbered(vec![reaction_item(2), reaction_item(3), reaction_item(4)], 2, true);
        let (entries, pages) = content.queue(&page, None);
        assert_eq!(pages.number, 2);
        assert_eq!(pages.next, page.next);
        let link = video_link(&page.items[1]).unwrap();
        let playback = ListPlayback::from_video(content.origin(), entries, link).unwrap();
        let open = playback.open();
        assert_eq!(open.list_origin, Some(ListOrigin::Uploads));
        let list = open.playlist.unwrap();
        assert_eq!(list.entries().len(), 4);
        assert_eq!(list.current().title, "3");
        assert_eq!(list.entries()[list.previous_index().unwrap()].title, "2");
        assert_eq!(list.entries()[list.next_index().unwrap()].title, "4");
    }

    #[test]
    fn reactions_keep_each_video_once_and_stop_on_a_repeated_page() {
        let mut rail = ReactionRail::default();
        let mut page = ContentPage::numbered((1..=20).map(reaction_item).collect(), 1, true);
        let more = |number| ContentPage::numbered((20..=39).map(reaction_item).collect(), number, true);
        rail.append(&mut page, more(2));
        assert_eq!(page.items.len(), 39);
        assert_eq!(page.items[20].title, "21");
        assert_eq!(page.next, Some(Cursor::next(2, None)));
        rail.append(&mut page, more(3));
        assert_eq!(page.items.len(), 39);
        assert!(page.next.is_none());
    }

    #[test]
    fn mine_snapshot_preserves_preview_links_and_revalidates_only_when_needed() {
        let uid = NonZeroU64::MIN;
        let other = uid.checked_add(1).unwrap();
        let item = reaction_item(other.get());
        let link = video_link(&item).unwrap().clone();
        let profile = Profile {
            uid,
            name: "昵称".into(),
            avatar: None,
            banner: None,
            description: String::new(),
            level: Some(app_core::space::UserLevel::Senior),
            following: Some(22),
            followers: Some(3),
            tabs: Vec::new(),
            default_tab: Some(SpaceTab::Home),
            previews: vec![(ContentKind::RecentCoins, ContentPage::numbered(vec![item], 1, true))],
            live: None,
            reservations: Vec::new(),
            medals_visible: false,
        };
        for (store, stale) in [(Snapshots::default(), false), (Snapshots::stale(), true)] {
            let snapshot = snapshots::mine_profile(uid);
            snapshot.write(&store, &profile);
            snapshots::mine_dynamic_count(uid).write(&store, &1);
            let (cached, fetch) = mine_profile_plan(&store, uid, LoadMode::Open);
            assert_eq!(fetch, stale);
            let cached = cached.unwrap();
            assert_eq!(cached.level, profile.level);
            assert_eq!(cached.previews[0].1.next, Some(Cursor::next(1, None)));
            assert_eq!(video_link(&cached.previews[0].1.items[0]), Some(&link));
            assert_eq!(snapshots::mine_dynamic_count(uid).read(&store).into_value(), Some(1));
            assert!(snapshots::mine_dynamic_count(other).read(&store).into_value().is_none());
            assert!(matches!(mine_profile_plan(&store, uid, LoadMode::Refresh), (None, true)));
            assert!(matches!(mine_profile_plan(&store, other, LoadMode::Open), (None, true)));
            snapshots::mine_profile(other).write(&store, &profile);
            assert!(matches!(mine_profile_plan(&store, other, LoadMode::Open), (None, true)));
        }
    }

    #[test]
    fn profile_state_recovers_from_failed_refresh_and_resets_cleanly_on_account_switch() {
        let uid = NonZeroU64::MIN;
        let sample = |name: &str| Profile {
            uid,
            name: name.into(),
            avatar: None,
            banner: None,
            description: String::new(),
            level: None,
            following: None,
            followers: None,
            tabs: Vec::new(),
            default_tab: None,
            previews: Vec::new(),
            live: None,
            reservations: Vec::new(),
            medals_visible: false,
        };

        let mut state = ProfileState::Idle;
        assert!(!state.is_refreshing());

        state.start_request(Task::ready(()));
        assert!(state.is_refreshing());
        state.fail(RequestError::Unavailable("offline".into()));
        assert!(state.is_refreshing());
        state.finish_request();
        assert!(!state.is_refreshing());
        assert!(state.ready().is_none());

        state.start_request(Task::ready(()));
        assert!(state.is_refreshing());
        state.install(sample("A"));
        assert!(state.is_refreshing());
        state.finish_request();
        assert!(!state.is_refreshing());
        assert_eq!(state.ready().map(|p| p.name.as_str()), Some("A"));

        state.start_request(Task::ready(()));
        state.fail(RequestError::Retryable("timeout".into()));
        state.finish_request();
        assert!(!state.is_refreshing());
        assert!(state.notice().is_some());
        assert_eq!(state.ready().map(|p| p.name.as_str()), Some("A"));

        state.start_request(Task::ready(()));
        state = ProfileState::Idle;
        assert!(!state.is_refreshing());
        assert!(state.ready().is_none());
        assert!(state.notice().is_none());
        state.start_request(Task::ready(()));
        state.install(sample("B"));
        state.finish_request();
        assert!(!state.is_refreshing());
        assert_eq!(state.ready().map(|p| p.name.as_str()), Some("B"));
    }
}
