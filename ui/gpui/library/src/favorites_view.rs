mod directory;
mod paging;
mod render;
mod reorder;

use ui_core::network::{Priority, ReadExecutor};
use directory::{CollapsedGroups, Directory};
use paging::{Append, Page, Resources};

use std::{
    cell::Cell,
    collections::{BTreeSet, HashMap},
    num::NonZeroU64,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use app_core::{
    Application, RequestError, VideoCard,
    accounts::Purpose,
    favorites::{
        FavoriteCategory, FavoriteEntryTarget, FavoriteOrder, FavoritePage, FavoriteResource,
        FavoriteScope, Folder, FolderChange, FolderDraft, MANUAL_SORT_LIMIT, NoteKind, PAGE_SIZE,
        ResourceId, SubscriptionId, Transfer, default_folder,
    },
    links::{LinkTarget, VideoLink},
    list::ListAction,
    pgc::FollowStatus,
    pgc_browse::{BrowseKind, FollowChange},
    snapshots::{self, SnapshotStore},
    video::VideoAccount,
};
use gpui_kit::{
    App, Context, Entity, EventEmitter, PathPromptOptions, ScrollHandle, Subscription, Task, Window,
    base::input::{InputEvent, InputState, TextareaState},
    component::{
        Disableable, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        notification::{Notification, NotificationDelivery},
    },
    prelude::*,
};
use http::HeaderValue;
use reorder::OrderList;

use ui_core::accounts::VideoIdentity;
use ui_core::playback::{EpisodePage, ListOrigin, ListPlayback};

use ui_core::snapshot::{LoadMode, publish_follow_change};
use ui_core::accounts::AccountChanges;
use ui_core::incognito::Incognito;
use ui_kit::ui::{self, ConfirmAction, Palette, page::MediaLayout};

const SEARCH_DELAY: Duration = Duration::from_millis(300);

#[derive(Clone)]
pub enum Location {
    Favorites,
    Detail {
        id: SubscriptionId,
        title: String,
        origin: DetailOrigin,
    },
}

#[derive(Clone, Copy)]
pub enum DetailOrigin {
    Folder,
    Subscription,
    Member(NonZeroU64),
}

#[derive(Clone)]
pub struct FavoritesVisit {
    pub location: Location,
    options: FavoriteOptions,
}

#[derive(Clone)]
struct FavoriteOptions {
    directory: Option<CollapsedGroups>,
    tab: FavoritesTab,
    follow: FollowStatus,
    notes: NoteKind,
    scope: SearchScope,
    reverse: bool,
    order: FavoriteOrder,
    keyword: String,
    input: String,
    layout: MediaLayout,
    revision: u64,
}

impl Location {
    fn public(&self) -> bool {
        matches!(self, Self::Detail { .. })
    }
}

#[derive(Clone)]
pub enum FavoritesEvent {
    RefreshFailed(&'static str),
    Open(LinkTarget),
    Video {
        link: VideoLink,
        card: Option<VideoCard>,
        play_now: bool,
    },
    Show(Location),
    Playlist(ui_core::playback::ListPlayback),
    SignIn,
    CloseFolder,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum FavoritesTab {
    #[default]
    Videos,
    Anime,
    Films,
    Articles,
    Notes,
    Topics,
    Courses,
}

impl FavoritesTab {
    const ALL: [Self; 7] = [
        Self::Videos,
        Self::Anime,
        Self::Films,
        Self::Articles,
        Self::Notes,
        Self::Topics,
        Self::Courses,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Videos => "视频",
            Self::Anime => "追番",
            Self::Films => "追剧",
            Self::Articles => "专栏",
            Self::Notes => "笔记",
            Self::Topics => "话题",
            Self::Courses => "课堂",
        }
    }

    fn category(self, follow: FollowStatus, notes: NoteKind) -> Option<FavoriteCategory> {
        Some(match self {
            Self::Videos => return None,
            Self::Anime => FavoriteCategory::Pgc(BrowseKind::Anime, follow),
            Self::Films => FavoriteCategory::Pgc(BrowseKind::Film, follow),
            Self::Articles => FavoriteCategory::Articles,
            Self::Notes => FavoriteCategory::Notes(notes),
            Self::Topics => FavoriteCategory::Topics,
            Self::Courses => FavoriteCategory::Courses,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchScope {
    Current,
    All,
}

#[derive(Default)]
struct CollectionDetails {
    continuation: Option<(ui_core::playback::ResumeScope, app_core::list::Continuation)>,
    info: Option<Folder>,
    subscribed: Option<bool>,
}

#[derive(Clone, PartialEq, Eq)]
enum Source {
    Favorites(FavoriteScope, String, FavoriteOrder),
    SubscribedSeason(NonZeroU64, String),
    MemberSeason { owner: NonZeroU64, id: NonZeroU64 },
}

impl Source {
    fn origin(&self) -> ListOrigin {
        match self {
            Self::Favorites(..) => ListOrigin::Favorites,
            Self::SubscribedSeason(..) => ListOrigin::Subscription,
            Self::MemberSeason { .. } => ListOrigin::Collection,
        }
    }

    fn fetch(
        &self,
        api: &Application,
        page: u64,
        cookie: Option<&HeaderValue>,
    ) -> Result<FavoritePage, RequestError> {
        match self {
            Self::Favorites(scope, keyword, order) => {
                api.favorites().favorite_page(*scope, keyword, *order, page, cookie)
            }
            Self::SubscribedSeason(id, _) => api.favorites().subscribed_season_page(*id, page, cookie),
            Self::MemberSeason { owner, id } => api.space_client()?.favorite_season(*owner, *id, page),
        }
    }

    fn has_filtered_count(&self) -> bool {
        matches!(self, Self::Favorites(FavoriteScope::All(_), ..))
            || matches!(self, Self::Favorites(_, keyword, _) if !keyword.is_empty())
    }

    fn filter_season(&self, items: &mut Vec<FavoriteResource>) {
        if let Self::SubscribedSeason(_, term) = self
            && !term.is_empty()
        {
            items.retain(|item| item.title.to_lowercase().contains(term));
        }
    }

    fn all(
        &self,
        api: &Application,
        cookie: Option<&HeaderValue>,
        limit: Option<u64>,
    ) -> Result<Vec<FavoriteResource>, RequestError> {
        let mut items = Vec::new();
        for page in 1.. {
            let result = self.fetch(api, page, cookie)?;
            if let Some(limit) = limit
                && (items.len() as u64 + result.items.len() as u64 > limit
                    || result.total.is_some_and(|total| total > limit))
            {
                return Err(RequestError::Unavailable(format!("最多可以手动排序 {limit} 个内容。")));
            }
            let end = result.complete || !result.has_more;
            items.extend(result.items);
            if end {
                self.filter_season(&mut items);
                return Ok(items);
            }
        }
        unreachable!()
    }
}

struct Editor {
    folder: Option<Folder>,
    title: Entity<InputState>,
    intro: Entity<TextareaState>,
    public: bool,
    cover: Option<String>,
    local_cover: Option<PathBuf>,
}

enum Panel {
    Editor(Editor),
    FolderOrder(OrderList<Folder>),
    ResourceOrder {
        folder: NonZeroU64,
        order: OrderList<(ResourceId, FavoriteResource)>,
    },
    Share {
        folder: NonZeroU64,
        text: Entity<InputState>,
    },
}

fn write_folder_change(
    store: &dyn SnapshotStore,
    uid: NonZeroU64,
    revision: u64,
    change: &FolderChange,
    fallback: Option<Vec<Folder>>,
) {
    if store.revision() != revision {
        return;
    }
    let snapshot = snapshots::favorite_folders(uid);
    if let Some(mut folders) = snapshot.read(store).into_value().or(fallback) {
        change.apply(&mut folders);
        snapshot.write_at(store, revision, &folders);
    }
}

struct RemovedResource {
    uid: NonZeroU64,
    folder: NonZeroU64,
    id: ResourceId,
    item: FavoriteResource,
    index: usize,
    keyword: String,
    order: FavoriteOrder,
    reverse: bool,
    undone: Cell<bool>,
}

#[derive(Default)]
enum PageState {
    #[default]
    Idle,
    Loading {
        _task: Task<()>,
    },
    Ready {
        page: Page,
        refresh: Option<Task<()>>,
    },
    Failed(RequestError),
}

impl PageState {
    fn ready(page: Page) -> Self {
        Self::Ready { page, refresh: None }
    }

    fn from_result(result: Result<Page, RequestError>) -> Self {
        match result {
            Ok(page) => Self::ready(page),
            Err(error) => Self::Failed(error),
        }
    }

    fn page(&self) -> Option<&Page> {
        match self {
            Self::Ready { page, .. } => Some(page),
            Self::Idle | Self::Loading { .. } | Self::Failed(_) => None,
        }
    }

    fn page_mut(&mut self) -> Option<&mut Page> {
        match self {
            Self::Ready { page, .. } => Some(page),
            Self::Idle | Self::Loading { .. } | Self::Failed(_) => None,
        }
    }

    fn is_loading(&self) -> bool {
        matches!(self, Self::Loading { .. })
    }

    fn is_refreshing(&self) -> bool {
        matches!(self, Self::Ready { refresh: Some(_), .. })
    }

    fn cancel_refresh(&mut self) {
        if let Self::Ready { refresh, .. } = self {
            *refresh = None;
        }
    }
}

pub struct FavoritesView {
    directory: Option<Directory>,
    reset_input: bool,
    location: Location,
    tab: FavoritesTab,
    follow: FollowStatus,
    notes: NoteKind,
    scope: SearchScope,
    reverse: bool,
    order: FavoriteOrder,
    keyword: String,
    input: Entity<InputState>,
    _input_event: Subscription,
    search_delay: Option<Task<()>>,
    folders: Vec<Folder>,
    folder_refresh: Option<Task<()>>,
    content_revision: u64,
    details: CollectionDetails,
    layout: MediaLayout,
    batch_selection: Option<HashMap<ResourceId, usize>>,
    selected_notes: BTreeSet<NonZeroU64>,
    uid: Option<NonZeroU64>,
    revision: u64,
    work: Option<Task<()>>,
    pending_removals: HashMap<(NonZeroU64, ResourceId), Task<()>>,
    pending_undos: HashMap<(NonZeroU64, ResourceId), Task<()>>,
    data: PageState,
    panel: Option<Panel>,
    palette: Palette,
    width: f32,
    content_width: Option<f32>,
    scroll: ScrollHandle,
}

impl EventEmitter<FavoritesEvent> for FavoritesView {}

impl FavoritesView {
    pub fn new(location: Location, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::open(location, false, window, cx)
    }

    pub fn current_folder(&self) -> Option<NonZeroU64> {
        match self.location {
            Location::Detail {
                id: SubscriptionId::Folder(id),
                origin: DetailOrigin::Folder,
                ..
            } if self.directory.is_some() => Some(id),
            _ => None,
        }
    }

    pub fn session_offset(&self) -> f32 {
        self.scroll.offset().y.into()
    }

    pub fn restore_offset(&mut self, offset: f32) {
        if let Some(id) = self.current_folder()
            && let Some(directory) = &mut self.directory
        {
            directory.restore_offset = (offset < 0.).then_some((id, offset));
        }
    }

    pub fn resume_folder(id: NonZeroU64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::open(
            Location::Detail {
                id: SubscriptionId::Folder(id),
                title: String::new(),
                origin: DetailOrigin::Folder,
            },
            true,
            window,
            cx,
        )
    }

    fn open(location: Location, resume: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let directory =
            (resume || matches!(location, Location::Favorites)).then(CollapsedGroups::default);
        let reverse = matches!(location, Location::Detail { id: SubscriptionId::Season(_), .. });
        Self::restore(
            FavoritesVisit {
                location,
                options: FavoriteOptions {
                    directory,
                    tab: FavoritesTab::default(),
                    follow: FollowStatus::Watching,
                    notes: NoteKind::Private,
                    scope: SearchScope::Current,
                    reverse,
                    order: FavoriteOrder::Added,
                    keyword: String::new(),
                    input: String::new(),
                    layout: MediaLayout::default(),
                    revision: AccountChanges::revision(cx, Purpose::Main),
                },
            },
            window,
            cx,
        )
    }

    pub fn restore(visit: FavoritesVisit, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_global::<ui_core::feed::WatchLater>(|_, cx| cx.notify())
            .detach();
        let FavoritesVisit { mut location, mut options } = visit;
        let revision = AccountChanges::revision(cx, Purpose::Main);
        let same_account = revision == options.revision;
        if options.directory.is_some() && !same_account {
            options.directory = Some(CollapsedGroups::default());
            options.scope = SearchScope::Current;
            location = Location::Favorites;
            options.tab = FavoritesTab::Videos;
            options.keyword.clear();
            options.input.clear();
            options.reverse = false;
            options.order = FavoriteOrder::Added;
        }
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(if options.directory.is_some() {
                    "搜索收藏"
                } else {
                    "搜索此收藏夹"
                })
                .default_value(options.input)
        });
        let input_event = cx.subscribe(&input, |view, _, event, cx| match event {
            InputEvent::PressEnter { .. } => view.search(cx),
            InputEvent::Change if view.searchable() => {
                if view.input.read(cx).value().trim().is_empty() {
                    view.scope = SearchScope::Current;
                    view.search(cx);
                } else {
                    view.schedule_search(cx);
                }
                cx.notify();
            }
            _ => {}
        });
        if options.directory.is_some() {
            cx.observe_global::<ui_core::services::ReclaimCaches>(|view, _| {
                if let Some(directory) = &mut view.directory {
                    directory.recent.clear();
                }
            })
            .detach();
        }
        let mut view = Self {
            directory: options
                .directory
                .map(|collapsed| Directory { collapsed, ..Default::default() }),
            reset_input: false,
            location,
            tab: options.tab,
            follow: options.follow,
            notes: options.notes,
            scope: options.scope,
            reverse: options.reverse,
            order: options.order,
            keyword: options.keyword,
            input,
            _input_event: input_event,
            search_delay: None,
            folders: Vec::new(),
            folder_refresh: None,
            content_revision: 0,
            details: CollectionDetails::default(),
            layout: options.layout,
            batch_selection: None,
            selected_notes: BTreeSet::new(),
            uid: None,
            revision,
            work: None,
            pending_removals: HashMap::new(),
            pending_undos: HashMap::new(),
            data: PageState::Idle,
            panel: None,
            palette: Palette::LIGHT,
            width: 720.,
            content_width: None,
            scroll: ScrollHandle::new(),
        };
        if view.searchable() && view.input.read(cx).value().trim() != view.keyword {
            view.search(cx);
        } else {
            view.load(cx);
        }
        view
    }

    pub fn visit(&self, cx: &App) -> FavoritesVisit {
        FavoritesVisit {
            location: self.location.clone(),
            options: FavoriteOptions {
                directory: self.directory.as_ref().map(|directory| directory.collapsed.clone()),
                tab: self.tab,
                follow: self.follow,
                notes: self.notes,
                scope: self.scope,
                reverse: self.reverse,
                order: self.order,
                keyword: self.keyword.clone(),
                input: self.input.read(cx).value().to_string(),
                layout: self.layout,
                revision: self.revision,
            },
        }
    }

    pub fn set_layout(
        &mut self,
        width: f32,
        content_width: Option<f32>,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> ui_kit::ui::grid::CardGrid {
        if (self.palette, self.width, self.content_width) != (palette, width, content_width) {
            self.palette = palette;
            self.width = width;
            self.content_width = content_width;
            cx.notify();
        }
        let settings = &cx.global::<ui_core::services::CurrentSettings>().0;
        let width = content_width.unwrap_or_else(|| (width - self.directory_width(width, cx)).max(1.));
        self.layout.row_grid(width, settings)
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        if self.refresh_account(cx)
            || self.busy()
            || self.panel.is_some()
            || self.batch_selection.is_some()
        {
            return;
        }
        let api = ui_core::services::application(cx);
        if self.content_revision != api.favorites_revision()
            || matches!(&self.data, PageState::Failed(error) if self.directory.is_some() && error.can_retry())
        {
            self.first(cx);
        }
        self.refresh_on_entry(cx);
    }

    fn refresh_on_entry(&mut self, cx: &mut Context<Self>) {
        let Some(directory) = &self.directory else { return };
        if self.busy() || !self.pending_removals.is_empty() || !self.pending_undos.is_empty() {
            return;
        }
        let refresh_directory = self.folder_refresh.is_none()
            && directory
                .last_checked
                .is_none_or(|at| at.elapsed() >= crate::REENTRY_INTERVAL);
        let folder = self.current_folder().filter(|_| {
            !self.data.is_refreshing()
                && directory.loaded.is_some_and(|at| at.elapsed() >= crate::REENTRY_INTERVAL)
                && matches!(self.data.page(), Some(Page::Resources(resources)) if !matches!(resources.next, Append::Loading { .. }))
        });
        if !refresh_directory && folder.is_none() {
            return;
        }
        let api = ui_core::services::application(cx);
        let Ok(Some(identity)) = VideoIdentity::selected(&api) else {
            return;
        };
        if self.uid != Some(identity.mid()) {
            return;
        }
        let identity = Arc::new(identity);
        if refresh_directory {
            self.load_directory(LoadMode::Revalidate, api, identity.clone(), cx);
        }
        if let Some(id) = folder {
            self.load_folder_head(id, identity, LoadMode::Refresh, true, cx);
        }
    }

    pub fn refresh_account(&mut self, cx: &mut Context<Self>) -> bool {
        let revision = AccountChanges::revision(cx, Purpose::Main);
        if self.revision == revision {
            return false;
        }
        self.revision = revision;
        self.work = None;
        self.pending_removals.clear();
        self.pending_undos.clear();
        self.folder_refresh = None;
        self.folders.clear();
        if self.directory.is_some() {
            self.directory = Some(Directory::default());
        }
        self.details = CollectionDetails::default();
        self.batch_selection = None;
        self.panel = None;
        if self.uid.is_some_and(|uid| {
            VideoIdentity::selected(&ui_core::services::application(cx))
                .ok()
                .flatten()
                .is_some_and(|identity| identity.mid() == uid)
        }) {
            self.load(cx);
        } else {
            self.uid = None;
            if self.directory.is_some() {
                self.reset_location(Location::Favorites, FavoritesTab::Videos);
            }
            self.first(cx);
        }
        true
    }

    fn busy(&self) -> bool {
        self.data.is_loading() || self.work.is_some()
    }

    pub(super) fn is_resource_pending(&self, folder: NonZeroU64, id: ResourceId) -> bool {
        self.pending_removals.contains_key(&(folder, id))
            || self.pending_undos.contains_key(&(folder, id))
    }

    fn adjust_folder_count(&mut self, folder: NonZeroU64, delta: i64, cx: &mut Context<Self>) {
        if delta == 0 {
            return;
        }
        if let Some(entry) = self.folders.iter_mut().find(|entry| entry.id == folder) {
            entry.media_count = entry.media_count.saturating_add_signed(delta);
        }
        if let Some(info) = &mut self.details.info
            && info.id == folder
        {
            info.media_count = info.media_count.saturating_add_signed(delta);
        }
        if let Some(directory) = &mut self.directory {
            directory.invalidate_recent(&[folder]);
        }
        let persist = cx.try_global::<Incognito>().is_none_or(|mode| !mode.is_enabled());
        if persist && let Some(uid) = self.uid {
            let api = ui_core::services::application(cx);
            let store = api.snapshots();
            let revision = store.revision();
            let snapshot = snapshots::favorite_folders(uid);
            if let Some(mut folders) = snapshot.read(store).into_value()
                && let Some(entry) = folders.iter_mut().find(|entry| entry.id == folder)
            {
                entry.media_count = entry.media_count.saturating_add_signed(delta);
                snapshot.write_at(store, revision, &folders);
            }
        }
    }

    fn refresh_folder_counts_silently(&mut self, cx: &mut Context<Self>) {
        let Some(uid) = self.uid else {
            return;
        };
        if self.directory.is_none() {
            return;
        }
        let api = ui_core::services::application(cx);
        let Ok(Some(identity)) = VideoIdentity::selected(&api) else {
            return;
        };
        if identity.mid() != uid {
            return;
        }
        let revision = self.revision;
        let snapshot_revision = api.snapshots().revision();
        let persist = cx.try_global::<Incognito>().is_none_or(|mode| !mode.is_enabled());
        let cookie = identity.account().cookie.clone();
        self.folder_refresh = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Background, async move {
                    api.favorites().owned_favorite_folders(uid, &cookie)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if revision != AccountChanges::revision(cx, Purpose::Main) {
                    view.refresh_account(cx);
                    return;
                }
                view.folder_refresh = None;
                if let Ok(folders) = result {
                    if persist {
                        let api = ui_core::services::application(cx);
                        let store = api.snapshots();
                        snapshots::favorite_folders(uid).write_at(store, snapshot_revision, &folders);
                    }
                    if let Some(info) = &mut view.details.info
                        && let Some(updated) = folders.iter().find(|folder| folder.id == info.id)
                    {
                        info.media_count = updated.media_count;
                    }
                    view.install_folders(folders);
                    cx.notify();
                }
            });
        }));
    }

    fn apply_in_place_resource_removal(
        &mut self,
        folder: NonZeroU64,
        ids: &[ResourceId],
        cx: &mut Context<Self>,
    ) -> Vec<(usize, FavoriteResource)> {
        self.content_revision = self.content_revision.saturating_add(1);
        let reverse = self.reversed();
        let viewing = self.folder_id() == Some(folder) && !self.searching_all();
        let removed = if viewing && let Some(Page::Resources(resources)) = self.data.page_mut() {
            let removed = resources.remove(ids, reverse);
            if let Some(selection) = &mut self.batch_selection {
                for id in ids {
                    selection.remove(id);
                }
                for (id, position) in selection.iter_mut() {
                    if let Some(&new_index) = resources.positions.get(id) {
                        *position = new_index;
                    }
                }
                if resources.items.is_empty() && matches!(resources.next, Append::Finished) {
                    self.batch_selection = None;
                }
            }
            removed
        } else {
            Vec::new()
        };
        let delta = if removed.is_empty() {
            ids.len()
        } else {
            removed.len()
        };
        self.adjust_folder_count(folder, -(delta as i64), cx);
        removed
    }

    fn remove_entries_in_place(
        &mut self,
        tab: FavoritesTab,
        predicate: impl Fn(&FavoriteEntryTarget) -> bool,
    ) {
        if self.tab != tab {
            return;
        }
        if let Some(Page::Entries { items, .. }) = self.data.page_mut() {
            items.retain(|entry| !entry.action.as_ref().is_some_and(&predicate));
        }
    }

    pub fn dismiss_panel(&mut self, cx: &mut Context<Self>) -> bool {
        if self.panel.is_none() {
            return self.dismiss_management(cx);
        }
        if !self.busy() {
            self.panel = None;
            if self.search_delay.is_some() {
                self.search(cx);
            }
            cx.notify();
        }
        true
    }

    pub fn content_scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    pub fn refreshing(&self) -> bool {
        self.data.is_loading() || self.data.is_refreshing()
    }

    pub fn can_refresh(&self) -> bool {
        self.panel.is_none() && !self.busy()
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.refreshing() {
            self.first_with_folders(LoadMode::Refresh, cx);
        }
    }

    fn first(&mut self, cx: &mut Context<Self>) {
        self.first_with_folders(LoadMode::Open, cx);
    }

    fn first_with_folders(&mut self, mode: LoadMode, cx: &mut Context<Self>) {
        if let Some(selection) = &mut self.batch_selection {
            selection.clear();
        }
        self.selected_notes.clear();
        self.load_with_folders(mode, cx);
    }

    fn schedule_search(&mut self, cx: &mut Context<Self>) {
        self.search_delay = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(SEARCH_DELAY).await;
            let _ = view.update(cx, Self::search);
        }));
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        if self.work.is_some() || self.panel.is_some() || !self.searchable() {
            return;
        }
        self.search_delay = None;
        let keyword = self.input.read(cx).value().trim().to_owned();
        if self.keyword != keyword {
            self.batch_selection = None;
            self.keyword = keyword;
            self.first(cx);
        }
    }

    fn searchable(&self) -> bool {
        self.folder_id().is_some()
            || self.directory.is_some() && matches!(self.location, Location::Detail { .. })
    }

    fn searching_all(&self) -> bool {
        self.scope == SearchScope::All && !self.keyword.is_empty()
    }

    fn reversed(&self) -> bool {
        self.reverse && (!self.searching_all() || self.folder_id().is_some())
    }

    fn change_scope(&mut self, scope: SearchScope, cx: &mut Context<Self>) {
        if self.scope == scope || self.work.is_some() || self.panel.is_some() || self.directory.is_none()
        {
            return;
        }
        self.search_delay = None;
        self.scope = scope;
        let keyword = self.input.read(cx).value().trim().to_owned();
        if !keyword.is_empty() || !self.keyword.is_empty() {
            self.keyword = keyword;
            self.batch_selection = None;
            self.first(cx);
        } else {
            cx.notify();
        }
    }

    fn folder_id(&self) -> Option<NonZeroU64> {
        match self.location {
            Location::Detail { id: SubscriptionId::Folder(id), .. } => Some(id),
            _ => None,
        }
    }

    fn owned_folder(&self) -> Option<&Folder> {
        if self.searching_all() {
            return None;
        }
        let uid = self.uid?;
        self.details.info.as_ref().filter(|info| info.owner == Some(uid))
    }

    fn can_select_resources(&self) -> bool {
        !self.searching_all()
            && self.folder_id().is_some()
            && self.uid.is_some()
            && self.details.info.as_ref().is_some_and(|info| info.owner.is_some())
    }

    pub fn dismiss_management(&mut self, cx: &mut Context<Self>) -> bool {
        if self.panel.is_some() || self.batch_selection.is_none() {
            return false;
        }
        if self.work.is_none() {
            self.batch_selection = None;
            cx.notify();
        }
        true
    }

    fn source(&self) -> Option<Source> {
        source(&self.location, &self.folders, self.scope, &self.keyword, self.order)
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.load_with_folders(LoadMode::Open, cx);
    }

    fn load_with_folders(&mut self, mode: LoadMode, cx: &mut Context<Self>) {
        self.data.cancel_refresh();
        self.scroll.set_offset(Default::default());
        let api = ui_core::services::application(cx);
        if let Some(directory) = &mut self.directory {
            directory.loaded = None;
            if self.content_revision != api.favorites_revision() || mode == LoadMode::Refresh {
                directory.recent.clear();
            }
        }
        self.content_revision = api.favorites_revision();
        let identity = match VideoIdentity::selected(&api) {
            Ok(identity) => identity,
            Err(error) => {
                self.uid = None;
                self.folders.clear();
                self.details = CollectionDetails::default();
                self.data = PageState::Failed(error);
                cx.notify();
                return;
            }
        };
        let uid = identity.as_ref().map(VideoIdentity::mid);
        if self.uid != uid {
            self.folders.clear();
            self.details = CollectionDetails::default();
            self.uid = uid;
        }
        match identity.map(Arc::new) {
            Some(identity) if self.directory.is_some() => {
                let initial = self.directory.as_ref().is_some_and(|directory| !directory.started);
                if initial || mode == LoadMode::Refresh {
                    self.load_subscriptions(true, cx);
                }
                if initial || mode == LoadMode::Refresh || self.folders.is_empty() {
                    self.load_directory(mode, api, identity, cx);
                } else {
                    self.load_page(mode, api, Some(identity), cx);
                }
            }
            identity => self.load_page(mode, api, identity, cx),
        }
    }

    fn load_directory(
        &mut self,
        mode: LoadMode,
        api: Application,
        identity: Arc<VideoIdentity>,
        cx: &mut Context<Self>,
    ) {
        self.folder_refresh = None;
        if let Some(directory) = &mut self.directory {
            directory.last_checked = Some(ui_core::time::Instant::now());
        }
        let uid = identity.mid();
        let snapshot = snapshots::favorite_folders(uid);
        let store = api.snapshots();
        let snapshot_revision = store.revision();
        let initial = snapshot.read(store).into_value();
        let retain = mode == LoadMode::Revalidate;
        let independent = self.tab != FavoritesTab::Videos
            || (!self.searching_all()
                && matches!(self.location, Location::Detail { origin: DetailOrigin::Subscription, .. }));
        let cached = mode == LoadMode::Open && initial.is_some();
        let silent = retain || cached || independent;
        if mode == LoadMode::Open
            && let Some(folders) = &initial
        {
            self.install_folders(folders.clone());
        }
        if silent && !retain {
            self.load_page(mode, api.clone(), Some(identity.clone()), cx);
        }

        let revision = self.revision;
        let cookie = identity.account().cookie.clone();
        let request = api.clone();
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::page(silent), async move {
                    request.favorites().owned_favorite_folders(uid, &cookie)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if revision != AccountChanges::revision(cx, Purpose::Main) {
                    view.refresh_account(cx);
                    return;
                }
                view.folder_refresh = None;
                match result {
                    Ok(folders) => {
                        let store = api.snapshots();
                        let folders = match snapshot.read(store).into_value() {
                            Some(latest) if initial.as_ref() != Some(&latest) => latest,
                            _ => {
                                snapshot.write_at(store, snapshot_revision, &folders);
                                folders
                            }
                        };
                        let source = view.source();
                        let changed = view.folders != folders;
                        view.install_folders(folders);
                        if !silent || view.source() != source {
                            view.scroll.set_offset(Default::default());
                            view.load_page(mode, api, Some(identity), cx);
                        } else if changed {
                            cx.notify();
                        }
                    }
                    Err(error) if !silent => {
                        view.data = PageState::Failed(error);
                        cx.notify();
                    }
                    Err(_) => {
                        cx.emit(FavoritesEvent::RefreshFailed("未能更新收藏夹目录"));
                    }
                }
            });
        });
        if silent {
            self.folder_refresh = Some(task);
        } else {
            self.data = PageState::Loading { _task: task };
            cx.notify();
        }
    }

    fn load_page(
        &mut self,
        mode: LoadMode,
        api: Application,
        identity: Option<Arc<VideoIdentity>>,
        cx: &mut Context<Self>,
    ) {
        self.data.cancel_refresh();
        let location = self.location.clone();
        let category = self.tab.category(self.follow, self.notes);
        let source = self.source();
        let directory = self.directory.is_some();
        let all = self.searching_all();
        let scope = ui_core::playback::ResumeScope::read(cx);
        let history = (!cx.global::<ui_core::incognito::Incognito>().is_enabled()
            && self.keyword.is_empty()
            && matches!(location, Location::Detail { id: SubscriptionId::Season(_), .. }))
        .then(|| ui_core::services::LocalHistory::playback_identity(&api));
        let cloud = ui_core::watch_sync::recent_watch_history(cx)
            .filter(|snapshot| history == Some(app_core::accounts::Identity::Saved(snapshot.uid)))
            .map(|snapshot| snapshot.entries.clone());
        let known_subscription = mode == LoadMode::Open && self.directory.as_ref().is_some_and(|directory| {
            matches!(location, Location::Detail { id, origin: DetailOrigin::Subscription, .. } if directory.subscriptions.iter().any(|entry| entry.id == id))
        });
        if directory && category.is_none() && identity.is_some() && source.is_none() {
            self.data = PageState::ready(Page::Resources(Resources::default()));
            cx.notify();
            return;
        }
        let revision = self.revision;
        let reverse = self.reversed();
        if directory
            && !reverse
            && category.is_none()
            && let Location::Detail { origin: DetailOrigin::Folder, .. } = location
            && let Some(Source::Favorites(FavoriteScope::Folder(id), keyword, FavoriteOrder::Added)) =
                &source
            && keyword.is_empty()
            && let Some(identity) = &identity
        {
            let mode = if mode == LoadMode::Open {
                LoadMode::Revalidate
            } else {
                mode
            };
            self.load_folder_head(*id, identity.clone(), mode, false, cx);
            return;
        }
        let fetch_folders = !directory
            && self.folder_id().is_some()
            && (self.folders.is_empty() || mode == LoadMode::Refresh);
        let history_flush = ui_core::services::LocalHistory::pending_flush(cx);
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Interactive, async move {
                    let account = identity.as_deref().map(VideoIdentity::account);
                    let cookie = account.as_ref().map(|account| account.cookie);
                    let mut folders = None;
                    let mut details = CollectionDetails::default();
                    let loaded = match (&location, account.as_ref(), category) {
                        (_, None, _) if directory || !location.public() => Page::Guest,
                        (Location::Favorites, Some(account), Some(category)) => {
                            Page::category(&api, account, category, NonZeroU64::MIN)?
                        }
                        _ => {
                            let mut resources = Resources::default();
                            if let Some(source) = source {
                                let (batch, info) = source.resources(&api, None, reverse, cookie)?;
                                resources = batch;
                                let subscribed = match (&location, account.as_ref()) {
                                    _ if all => None,
                                    _ if known_subscription => Some(true),
                                    (Location::Detail { origin: DetailOrigin::Folder, .. }, _)
                                        if directory =>
                                    {
                                        None
                                    }
                                    (Location::Detail { id, .. }, Some(account))
                                        if info.as_ref().and_then(|info| info.owner)
                                            != Some(account.mid) =>
                                    {
                                        match (id, info.as_ref().and_then(|info| info.subscribed)) {
                                            (SubscriptionId::Folder(_), Some(state)) => Some(state),
                                            _ => Some(
                                                api.favorites()
                                                    .is_favorite_subscription(account, *id)?,
                                            ),
                                        }
                                    }
                                    (Location::Detail { .. }, None) => Some(false),
                                    _ => None,
                                };
                                if !all {
                                    if history.is_some() {
                                        history_flush.await;
                                    }
                                    let continuation = history.and_then(|identity| {
                                        let episodes: Vec<_> = resources
                                            .items
                                            .iter()
                                            .cloned()
                                            .filter_map(FavoriteResource::episode)
                                            .collect();
                                        let store = api.playback_reader().ok()?;
                                        let target = app_core::list::EpisodeHistory::load(
                                            &episodes,
                                            identity,
                                            store.as_ref(),
                                            cloud.as_ref().map_or(&[], |w| w.videos.as_slice()),
                                        )
                                        .ok()?
                                        .continuation();
                                        if target == app_core::list::Continuation::Replay
                                            && !matches!(resources.next, paging::Append::Finished)
                                        {
                                            return Some((
                                                scope,
                                                app_core::list::Continuation::Next(episodes.len()),
                                            ));
                                        }
                                        Some((scope, target))
                                    });
                                    details = CollectionDetails { info, subscribed, continuation };
                                }
                            }
                            if fetch_folders && let Some(account) = &account {
                                folders =
                                    Some(api.favorites().favorite_folders(account.mid, account.cookie)?);
                            }
                            Page::Resources(resources)
                        }
                    };
                    Ok((folders, details, loaded))
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if revision != AccountChanges::revision(cx, Purpose::Main) {
                    view.refresh_account(cx);
                    return;
                }
                view.data = PageState::from_result(result.map(|(folders, details, data)| {
                    if let Some(folders) = folders {
                        view.folders = folders;
                    }
                    view.details = details;
                    data
                }));
                cx.notify();
            });
        });
        self.data = PageState::Loading { _task: task };
        cx.notify();
    }

    fn run<T: Send + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        request: impl FnOnce(&Application, Option<&VideoAccount<'_>>) -> Result<T, RequestError>
        + Send
        + 'static,
        finish: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.busy() || self.refresh_account(cx) {
            return;
        }
        let api = ui_core::services::application(cx);
        let uid = self.uid;
        let revision = self.revision;
        self.work = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let identity = VideoIdentity::selected(&api)?;
                    if identity.as_ref().map(VideoIdentity::mid) != uid {
                        return Err(RequestError::Retryable("主账号已切换，请重新操作。".into()));
                    }
                    request(&api, identity.as_ref().map(VideoIdentity::account).as_ref())
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                if revision != AccountChanges::revision(cx, Purpose::Main) {
                    view.refresh_account(cx);
                    return;
                }
                view.work = None;
                match result {
                    Ok(value) => finish(view, value, window, cx),
                    Err(error) => window.push_notification(error.to_string(), cx),
                }
                if view.search_delay.is_some() {
                    view.search(cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        receipt: String,
        request: impl FnOnce(&Application, &VideoAccount<'_>) -> Result<(), RequestError> + Send + 'static,
    ) {
        if self.uid.is_none() {
            cx.emit(FavoritesEvent::SignIn);
            return;
        }
        let tab = self.tab;
        self.run(
            window,
            cx,
            move |api, account| {
                let account =
                    account.ok_or_else(|| RequestError::Unavailable("请先登录主账号。".into()))?;
                request(api, account)
            },
            move |view, (), window, cx| {
                window.push_notification(receipt, cx);
                if view.tab == tab {
                    view.panel = None;
                    view.first_with_folders(LoadMode::Refresh, cx);
                }
            },
        );
    }

    fn change_directory(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        request: impl FnOnce(&Application, &VideoAccount<'_>) -> Result<FolderChange, RequestError>
        + Send
        + 'static,
        finish: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(uid) = self.uid else {
            cx.emit(FavoritesEvent::SignIn);
            return;
        };
        if self.busy() || self.refresh_account(cx) {
            return;
        }
        self.folder_refresh = None;
        let revision = ui_core::services::application(cx).snapshots().revision();
        let persist = cx.try_global::<Incognito>().is_none_or(|mode| !mode.is_enabled());
        self.run(
            window,
            cx,
            move |api, account| {
                let account =
                    account.ok_or_else(|| RequestError::Unavailable("请先登录主账号。".into()))?;
                let change = request(api, account)?;
                let store = api.snapshots();
                let fallback = if persist
                    && store.revision() == revision
                    && snapshots::favorite_folders(uid).read(store).into_value().is_none()
                {
                    api.favorites().owned_favorite_folders(uid, account.cookie).ok()
                } else {
                    None
                };
                Ok((change, fallback))
            },
            move |view, (change, fallback), window, cx| {
                if persist {
                    write_folder_change(
                        ui_core::services::application(cx).snapshots(),
                        uid,
                        revision,
                        &change,
                        fallback,
                    );
                }
                let receipt = match &change {
                    FolderChange::Save(_) => "已保存收藏夹",
                    FolderChange::Delete(_) => "已删除收藏夹",
                    FolderChange::Sort(_) => "已保存收藏夹排序",
                };
                window.push_notification(receipt, cx);
                change.apply(&mut view.folders);
                if view.directory.is_some() {
                    view.select_default_folder();
                }
                finish(view, window, cx);
            },
        );
    }

    fn set_pgc_follow(
        &mut self,
        season: NonZeroU64,
        previous: FollowStatus,
        next: FollowStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.uid.is_none() {
            cx.emit(FavoritesEvent::SignIn);
            return;
        }
        let tab = self.tab;
        let kind = match tab {
            FavoritesTab::Anime => Some(BrowseKind::Anime),
            FavoritesTab::Films => Some(BrowseKind::Film),
            _ => None,
        };
        let revision = ui_core::services::application(cx).snapshots().revision();
        self.run(
            window,
            cx,
            move |api, account| {
                let account =
                    account.ok_or_else(|| RequestError::Unavailable("请先登录主账号。".into()))?;
                api.seasons().set_season_follow(season, previous, next, account)?;
                Ok(FollowChange::new(account.mid, season, next, kind))
            },
            move |view, change, window, cx| {
                window.push_notification(
                    if next == FollowStatus::Unfollowed {
                        "已取消追更"
                    } else {
                        "已更新追更状态"
                    },
                    cx,
                );
                publish_follow_change(cx, change, revision);
                if view.tab == tab {
                    view.panel = None;
                    if next != view.follow {
                        view.remove_entries_in_place(tab, |action| {
                            matches!(action, FavoriteEntryTarget::Pgc { season: id, .. } if *id == season)
                        });
                    }
                }
            },
        );
    }

    pub fn playback_for(&self, link: &VideoLink, cx: &App) -> Option<ListPlayback> {
        if self.batch_selection.is_some() || self.revision != AccountChanges::revision(cx, Purpose::Main)
        {
            return None;
        }
        let Page::Resources(resources) = self.data.page()? else {
            return None;
        };
        resources.playback_for(link, self.source()?, self.reversed(), self.uid)
    }

    fn play_list(&mut self, action: ListAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.source() else {
            return;
        };
        let tab = self.tab;
        let origin = source.origin();
        let reverse = self.reversed();
        let scope = ui_core::playback::ResumeScope::read(cx);
        let continuation = action == ListAction::Continue
            && !cx.global::<ui_core::incognito::Incognito>().is_enabled()
            && matches!(source, Source::MemberSeason { .. } | Source::SubscribedSeason(..));
        let sync = ui_core::watch_sync::scope(cx).is_some();
        let history_wait = continuation.then(|| ui_core::services::LocalHistory::pending_wait(cx));
        self.run(
            window,
            cx,
            move |api, account| {
                let mut episodes: Vec<_> = source
                    .all(api, account.map(|account| account.cookie), None)?
                    .into_iter()
                    .filter_map(FavoriteResource::episode)
                    .collect();
                if reverse {
                    episodes.reverse();
                }
                let target = if let Some(wait) = history_wait {
                    wait();
                    let identity = ui_core::services::LocalHistory::playback_identity(api);
                    Some(api.episode_history(&episodes, identity, sync)?.continuation())
                } else {
                    None
                };
                Ok((episodes, target))
            },
            move |view, (episodes, target), window, cx| {
                if view.tab != tab || scope != ui_core::playback::ResumeScope::read(cx) {
                    return;
                }
                let playback = match target {
                    Some(target) => ListPlayback::continuing(origin, episodes, target),
                    None => ListPlayback::new(origin, episodes, action, cx),
                };
                match playback {
                    Some(playback) => cx.emit(FavoritesEvent::Playlist(playback)),
                    None => window.push_notification("暂无可连续播放的视频。", cx),
                }
            },
        );
    }

    fn set_resource_selection(&mut self, id: ResourceId, checked: bool, cx: &mut Context<Self>) {
        let (Some(selection), Some(Page::Resources(resources))) =
            (&mut self.batch_selection, self.data.page())
        else {
            return;
        };
        if checked {
            if let Some(&index) = resources.positions.get(&id) {
                selection.insert(id, index);
            }
        } else {
            selection.remove(&id);
        }
        cx.notify();
    }

    fn selected_resources(&self) -> Vec<ResourceId> {
        let mut selected = self.batch_selection.iter().flatten().collect::<Vec<_>>();
        selected.sort_by_key(|(_, position)| **position);
        selected.into_iter().map(|(id, _)| *id).collect()
    }

    fn confirm_removal(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        title: impl Into<gpui_kit::SharedString>,
        detail: Option<&'static str>,
        label: &'static str,
        submit: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.busy() {
            return;
        }
        let revision = self.revision;
        let folder = self.folder_id();
        let tab = self.tab;
        let notes = self.notes;
        let answer =
            ui::confirm(window, cx, title, detail.map(Into::into), ConfirmAction::Danger(label));
        cx.spawn_in(window, async move |view, cx| {
            if answer.recv().await != Ok(true) {
                return;
            }
            let _ = view.update_in(cx, |view, window, cx| {
                if view.revision == revision
                    && revision == AccountChanges::revision(cx, Purpose::Main)
                    && view.folder_id() == folder
                    && view.tab == tab
                    && view.notes == notes
                {
                    submit(view, window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn remove_single_resource(
        &mut self,
        folder: NonZeroU64,
        id: ResourceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy()
            || self.refresh_account(cx)
            || self.folder_id() != Some(folder)
            || self.owned_folder().is_none()
            || self.is_resource_pending(folder, id)
        {
            return;
        }
        let Some(uid) = self.uid else {
            cx.emit(FavoritesEvent::SignIn);
            return;
        };
        let api = ui_core::services::application(cx);
        let revision = self.revision;
        let keyword = self.keyword.clone();
        let order = self.order;
        let reverse = self.reversed();
        let task = cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let identity = VideoIdentity::selected(&api)?;
                    let Some(identity) = identity.filter(|identity| identity.mid() == uid) else {
                        return Err(RequestError::Retryable("主账号已切换，请重新操作。".into()));
                    };
                    let account = identity.account();
                    api.favorites()
                        .set_favorite_resources(&account, &[id], &[], &[folder])?;
                    api.invalidate_folders(account.mid, &[folder]);
                    Ok(())
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.pending_removals.remove(&(folder, id));
                if revision != AccountChanges::revision(cx, Purpose::Main) {
                    view.refresh_account(cx);
                    return;
                }
                match result {
                    Ok(()) => {
                        let removed = view.apply_in_place_resource_removal(folder, &[id], cx);
                        if let Some((index, item)) = removed.into_iter().next()
                            && item.target.is_some()
                        {
                            let receipt = Rc::new(RemovedResource {
                                uid,
                                folder,
                                id,
                                item,
                                index,
                                keyword,
                                order,
                                reverse,
                                undone: Cell::new(false),
                            });
                            let owner = cx.weak_entity();
                            window.push_notification(
                                Notification::success("已移出收藏夹")
                                    .id::<RemovedResource>()
                                    .delivery(NotificationDelivery::InApp)
                                    .action(move |_, _, cx| {
                                        let owner = owner.clone();
                                        let receipt = receipt.clone();
                                        Button::new("undo-favorite-removal-toast")
                                            .small()
                                            .ghost()
                                            .label("撤销")
                                            .disabled(
                                                receipt.undone.get()
                                                    || owner.upgrade().is_none_or(|view| {
                                                        let view = view.read(cx);
                                                        view.busy()
                                                            || view.is_resource_pending(
                                                                receipt.folder,
                                                                receipt.id,
                                                            )
                                                    }),
                                            )
                                            .on_click(cx.listener(move |note, _, window, cx| {
                                                let started = owner.update(cx, |view, cx| {
                                                    view.undo_resource_removal(&receipt, window, cx)
                                                });
                                                if matches!(started, Ok(true)) {
                                                    note.dismiss(window, cx);
                                                }
                                            }))
                                    })
                                    .autohide(true),
                                cx,
                            );
                        } else {
                            window.push_notification("已移出收藏夹", cx);
                        }
                    }
                    Err(error) => window.push_notification(error.to_string(), cx),
                }
                cx.notify();
            });
        });
        self.pending_removals.insert((folder, id), task);
        cx.notify();
    }

    fn undo_resource_removal(
        &mut self,
        receipt: &Rc<RemovedResource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if receipt.undone.get() || self.busy() || self.is_resource_pending(receipt.folder, receipt.id) {
            return false;
        }
        if self.refresh_account(cx) || self.uid != Some(receipt.uid) {
            window.push_notification("请切回移除时使用的账号。", cx);
            return false;
        }
        receipt.undone.set(true);
        let api = ui_core::services::application(cx);
        let revision = self.revision;
        let receipt = receipt.clone();
        let key = (receipt.folder, receipt.id);
        let uid = receipt.uid;
        let folder = receipt.folder;
        let id = receipt.id;
        let task = cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let identity = VideoIdentity::selected(&api)?;
                    let Some(identity) = identity.filter(|identity| identity.mid() == uid) else {
                        return Err(RequestError::Unavailable("请切回移除时使用的账号。".into()));
                    };
                    let account = identity.account();
                    api.favorites()
                        .set_favorite_resources(&account, &[id], &[folder], &[])?;
                    api.invalidate_folders(account.mid, &[folder]);
                    Ok(())
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.pending_undos.remove(&key);
                if revision != AccountChanges::revision(cx, Purpose::Main) {
                    view.refresh_account(cx);
                    return;
                }
                match result {
                    Ok(()) => {
                        view.content_revision = view.content_revision.saturating_add(1);
                        view.adjust_folder_count(folder, 1, cx);
                        let same_view = view.folder_id() == Some(folder)
                            && !view.searching_all()
                            && view.keyword == receipt.keyword
                            && view.order == receipt.order
                            && view.reversed() == receipt.reverse;
                        if same_view && let Some(Page::Resources(resources)) = view.data.page_mut() {
                            resources.restore(receipt.index, receipt.item.clone());
                            if let Some(selection) = &mut view.batch_selection {
                                for (selected_id, position) in selection.iter_mut() {
                                    if let Some(&new_index) = resources.positions.get(selected_id) {
                                        *position = new_index;
                                    }
                                }
                            }
                        }
                        let message = if receipt.order == FavoriteOrder::Added {
                            "已重新收藏（刷新后将位于收藏夹顶部）"
                        } else {
                            "已撤销，已重新加入收藏夹"
                        };
                        window.push_notification(message, cx);
                    }
                    Err(error) => {
                        receipt.undone.set(false);
                        window.push_notification(format!("撤销失败。{error}"), cx);
                    }
                }
                cx.notify();
            });
        });
        self.pending_undos.insert(key, task);
        cx.notify();
        true
    }

    pub(super) fn confirm_invalid_resource_removal(
        &self,
        folder: NonZeroU64,
        id: ResourceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.folder_id() != Some(folder)
            || self.owned_folder().is_none()
            || self.is_resource_pending(folder, id)
        {
            return;
        }
        self.confirm_removal(
            window,
            cx,
            "移出这条已失效内容？",
            Some("失效内容移出后无法通过撤销重新收藏。"),
            "移除",
            move |view, window, cx| {
                view.submit_resource_removal(folder, vec![id], "已移出失效内容".into(), window, cx);
            },
        );
    }

    fn confirm_resource_removal(
        &self,
        folder: NonZeroU64,
        resources: Vec<ResourceId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = resources.len();
        if count == 0 || self.folder_id() != Some(folder) || self.owned_folder().is_none() {
            return;
        }
        self.confirm_removal(
            window,
            cx,
            format!("从收藏夹移除 {count} 项内容？"),
            Some("其他收藏夹中的收藏会保留。"),
            "移除",
            move |view, window, cx| {
                view.submit_resource_removal(
                    folder,
                    resources,
                    format!("已移除 {count} 项收藏"),
                    window,
                    cx,
                );
            },
        );
    }

    fn submit_resource_removal(
        &mut self,
        folder: NonZeroU64,
        resources: Vec<ResourceId>,
        receipt: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.uid.is_none() {
            cx.emit(FavoritesEvent::SignIn);
            return;
        }
        let ids = resources.clone();
        self.run(
            window,
            cx,
            move |api, account| {
                let account =
                    account.ok_or_else(|| RequestError::Unavailable("请先登录主账号。".into()))?;
                api.favorites()
                    .set_favorite_resources(account, &resources, &[], &[folder])?;
                api.invalidate_folders(account.mid, &[folder]);
                Ok(())
            },
            move |view, (), window, cx| {
                view.apply_in_place_resource_removal(folder, &ids, cx);
                window.push_notification(receipt, cx);
            },
        );
    }

    pub(super) fn confirm_entry_removal(
        &self,
        action: FavoriteEntryTarget,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = self.tab;
        self.confirm_removal(
            window,
            cx,
            "取消收藏这项内容？",
            None,
            label,
            move |view, window, cx| {
                if view.uid.is_none() {
                    cx.emit(FavoritesEvent::SignIn);
                    return;
                }
                view.run(
                    window,
                    cx,
                    move |api, account| {
                        let account = account
                            .ok_or_else(|| RequestError::Unavailable("请先登录主账号。".into()))?;
                        api.favorite_categories().remove_favorite_entry(account, action)
                    },
                    move |view, (), window, cx| {
                        window.push_notification("已取消收藏", cx);
                        view.remove_entries_in_place(tab, |entry| *entry == action);
                    },
                );
            },
        );
    }

    fn toggle_note(&mut self, id: NonZeroU64, cx: &mut Context<Self>) {
        if !self.selected_notes.remove(&id) {
            self.selected_notes.insert(id);
        }
        cx.notify();
    }

    fn confirm_note_deletion(
        &self,
        kind: NoteKind,
        ids: Vec<NonZeroU64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = ids.len();
        if count == 0 {
            return;
        }
        let tab = self.tab;
        self.confirm_removal(
            window,
            cx,
            format!("删除 {count} 条笔记？"),
            Some("此操作无法撤销。"),
            "删除",
            move |view, window, cx| {
                if view.uid.is_none() {
                    cx.emit(FavoritesEvent::SignIn);
                    return;
                }
                let deleted = ids.clone();
                view.run(
                    window,
                    cx,
                    move |api, account| {
                        let account = account
                            .ok_or_else(|| RequestError::Unavailable("请先登录主账号。".into()))?;
                        api.favorite_categories().delete_notes(account, kind, &ids)
                    },
                    move |view, (), window, cx| {
                        for id in &deleted {
                            view.selected_notes.remove(id);
                        }
                        view.remove_entries_in_place(tab, |entry| {
                            matches!(entry, FavoriteEntryTarget::Note { kind: k, id } if *k == kind && deleted.contains(id))
                        });
                        window.push_notification(format!("已删除 {count} 条笔记"), cx);
                    },
                );
            },
        );
    }

    fn transfer(
        &mut self,
        from: NonZeroU64,
        target: &Folder,
        operation: Transfer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let resources = self.selected_resources();
        if resources.is_empty() || from == target.id {
            return;
        }
        if self.uid.is_none() {
            cx.emit(FavoritesEvent::SignIn);
            return;
        }
        let action = match operation {
            Transfer::Copy => "复制",
            Transfer::Move => "移动",
        };
        let receipt = format!("已{action} {} 项到「{}」", resources.len(), target.title);
        let to = target.id;
        let ids = resources.clone();
        self.run(
            window,
            cx,
            move |api, account| {
                let account =
                    account.ok_or_else(|| RequestError::Unavailable("请先登录主账号。".into()))?;
                api.favorites()
                    .transfer_favorite_resources(account, operation, from, to, &resources)?;
                api.invalidate_folders(account.mid, &[from, to]);
                Ok(())
            },
            move |view, (), window, cx| {
                match operation {
                    Transfer::Copy => {
                        view.content_revision = view.content_revision.saturating_add(1);
                        if let Some(selection) = &mut view.batch_selection {
                            selection.clear();
                        }
                        if let Some(directory) = &mut view.directory {
                            directory.invalidate_recent(&[to]);
                        }
                    }
                    Transfer::Move => {
                        view.apply_in_place_resource_removal(from, &ids, cx);
                        if let Some(directory) = &mut view.directory {
                            directory.invalidate_recent(&[from, to]);
                        }
                    }
                }
                view.refresh_folder_counts_silently(cx);
                window.push_notification(receipt, cx);
            },
        );
    }

    fn edit_folder(&mut self, folder: Option<Folder>, window: &mut Window, cx: &mut Context<Self>) {
        let title = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("收藏夹名称");
            if let Some(folder) = &folder {
                input.set_value(folder.title.clone(), window, cx);
            }
            input
        });
        let intro = cx.new(|cx| {
            let mut input = TextareaState::new(window, cx).placeholder("简介");
            if let Some(folder) = &folder {
                input.set_value(folder.intro.clone(), window, cx);
            }
            input
        });
        let public = folder.as_ref().is_none_or(|folder| folder.public);
        let cover = folder.as_ref().and_then(|folder| folder.cover.clone());
        self.panel = Some(Panel::Editor(Editor {
            folder,
            title,
            intro,
            public,
            cover,
            local_cover: None,
        }));
        cx.notify();
    }

    fn choose_cover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择收藏夹封面".into()),
        });
        self.work = Some(cx.spawn_in(window, async move |view, cx| {
            let result = prompt.await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.work = None;
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(Panel::Editor(editor)) = &mut view.panel {
                            editor.local_cover = paths.into_iter().next();
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => window.push_notification("无法打开文件选择器。", cx),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn save_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Panel::Editor(editor)) = &self.panel else {
            return;
        };
        let folder = editor.folder.clone();
        let local = editor.local_cover.clone();
        let mut draft = FolderDraft {
            title: editor.title.read(cx).value().trim().into(),
            intro: editor.intro.read(cx).value().trim().into(),
            public: editor.public,
            cover: editor.cover.clone(),
        };
        if draft.title.is_empty()
            || draft.title.chars().count() > 20
            || draft.intro.chars().count() > 200
        {
            window.push_notification("名称须为 1–20 个字符，简介最多 200 个字符。", cx);
            return;
        }
        self.change_directory(
            window,
            cx,
            move |api, account| {
                if let Some(path) = local {
                    draft.cover = Some(api.favorites().upload_favorite_cover(account, &path)?);
                }
                api.favorites()
                    .save_favorite_folder(account, folder.as_ref(), draft)
                    .map(FolderChange::Save)
            },
            |view, _, cx| {
                view.panel = None;
                view.first(cx);
            },
        );
    }

    fn start_resource_order(&mut self, folder: NonZeroU64, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.tab;
        let source =
            Source::Favorites(FavoriteScope::Folder(folder), String::new(), FavoriteOrder::Added);
        self.run(
            window,
            cx,
            move |api, account| {
                source.all(api, account.map(|account| account.cookie), Some(MANUAL_SORT_LIMIT))
            },
            move |view, items, window, cx| {
                if view.tab != tab {
                    return;
                }
                let order = OrderList::new(
                    items
                        .into_iter()
                        .filter_map(|item| item.id.map(|id| (id, item)))
                        .collect(),
                );
                if order.items.len() < 2 {
                    window.push_notification("至少需要两项可排序内容。", cx);
                    return;
                }
                view.panel = Some(Panel::ResourceOrder { folder, order });
                view.scroll.set_offset(Default::default());
                cx.notify();
            },
        );
    }

    fn save_resource_order(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Panel::ResourceOrder { folder, order }) = &self.panel else {
            return;
        };
        let folder = *folder;
        let desired: Vec<_> = order.items.iter().map(|(id, _)| *id).collect();
        self.change(window, cx, "已保存收藏内容排序".into(), move |api, account| {
            api.favorites().sort_favorite_resources(account, folder, &desired)?;
            api.invalidate_folders(account.mid, &[folder]);
            Ok(())
        });
    }

    fn save_folder_order(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Panel::FolderOrder(order)) = &self.panel else {
            return;
        };
        let ids: Vec<_> = order.items.iter().map(|folder| folder.id).collect();
        self.change_directory(
            window,
            cx,
            move |api, account| {
                api.favorites().sort_favorite_folders(account, &ids)?;
                Ok(FolderChange::Sort(ids))
            },
            |view, _, cx| {
                view.panel = None;
                view.first(cx);
            },
        );
    }

    fn confirm_folder_deletion(&self, id: NonZeroU64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self
            .owned_folder()
            .filter(|folder| self.folder_id() == Some(id) && folder.id == id && !folder.default_folder)
        else {
            return;
        };
        self.confirm_removal(
            window,
            cx,
            format!("删除收藏夹「{}」？", folder.title),
            Some("此操作无法撤销。"),
            "删除",
            move |view, window, cx| {
                view.change_directory(
                    window,
                    cx,
                    move |api, account| {
                        api.favorites().delete_favorite_folder(account, id)?;
                        api.invalidate_folders(account.mid, &[id]);
                        Ok(FolderChange::Delete(id))
                    },
                    |view, _, cx| {
                        view.panel = None;
                        if view.directory.is_some() {
                            view.reset_location(Location::Favorites, FavoritesTab::Videos);
                            view.select_default_folder();
                            view.first(cx);
                        } else {
                            cx.emit(FavoritesEvent::CloseFolder);
                        }
                    },
                );
            },
        );
    }

    fn confirm_cleanup(&self, folder: NonZeroU64, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder_id() != Some(folder) || self.owned_folder().is_none() {
            return;
        }
        self.confirm_removal(
            window,
            cx,
            "清除当前收藏夹中的所有失效内容？",
            Some("包括未加载和被搜索条件隐藏的失效内容。"),
            "清除",
            move |view, window, cx| {
                view.change(
                    window,
                    cx,
                    "已清除收藏夹中的失效内容".into(),
                    move |api, account| {
                        api.favorites().clean_favorite_folder(account, folder)?;
                        api.invalidate_folders(account.mid, &[folder]);
                        Ok(())
                    },
                );
            },
        );
    }
}

fn source(
    location: &Location,
    folders: &[Folder],
    scope: SearchScope,
    keyword: &str,
    order: FavoriteOrder,
) -> Option<Source> {
    if scope == SearchScope::All && !keyword.is_empty() {
        let default = default_folder(folders)?;
        return Some(Source::Favorites(FavoriteScope::All(default.id), keyword.into(), order));
    }
    match location {
        Location::Detail { id: SubscriptionId::Folder(id), .. } => {
            Some(Source::Favorites(FavoriteScope::Folder(*id), keyword.into(), order))
        }
        Location::Detail {
            id: SubscriptionId::Season(id),
            origin: DetailOrigin::Member(owner),
            ..
        } => Some(Source::MemberSeason { owner: *owner, id: *id }),
        Location::Detail { id: SubscriptionId::Season(id), .. } => {
            Some(Source::SubscribedSeason(*id, keyword.to_lowercase()))
        }
        Location::Favorites => None,
    }
}

#[cfg(test)]
mod tests {
    use ui_core::snapshot::fixtures::Snapshots;

    use super::*;

    fn folder(owner: NonZeroU64, id: u64, title: &str) -> Folder {
        Folder {
            id: NonZeroU64::new(id).unwrap(),
            owner: Some(owner),
            title: title.into(),
            intro: "intro".into(),
            cover: Some("https://i0.hdslb.com/folder.jpg".into()),
            media_count: 4,
            contains_video: false,
            subscribed: None,
            default_folder: id == 1,
            public: false,
        }
    }

    #[test]
    fn directory_prefers_default_and_keeps_folder_and_season_sources_distinct() {
        let uid = NonZeroU64::MIN;
        let folders = [folder(uid, 9, "custom"), folder(uid, 1, "default")];
        assert_eq!(default_folder(&folders), Some(&folders[1]));
        assert_eq!(default_folder(&folders[..1]), Some(&folders[0]));
        assert!(default_folder(&[]).is_none());
        let subscription = |id| Location::Detail {
            id,
            title: String::new(),
            origin: DetailOrigin::Subscription,
        };
        let resource = |id| {
            source(
                &subscription(id),
                &folders,
                SearchScope::Current,
                "query",
                FavoriteOrder::Added,
            )
        };
        let second = subscription(SubscriptionId::Folder(folders[0].id));
        assert!(
            matches!(source(&second, &folders, SearchScope::All, "rust", FavoriteOrder::Views),
            Some(Source::Favorites(FavoriteScope::All(id), keyword, FavoriteOrder::Views))
            if id == uid && keyword == "rust")
        );
        assert!(
            matches!(source(&second, &folders, SearchScope::All, "", FavoriteOrder::Added),
            Some(Source::Favorites(FavoriteScope::Folder(id), keyword, _))
            if id == folders[0].id && keyword.is_empty())
        );
        assert!(
            matches!(resource(SubscriptionId::Folder(uid)), Some(Source::Favorites(FavoriteScope::Folder(id), term, _)) if id == uid && term == "query")
        );
        assert!(
            matches!(resource(SubscriptionId::Season(uid)), Some(Source::SubscribedSeason(id, term)) if id == uid && term == "query")
        );
    }

    #[test]
    fn stale_directory_can_start_search_without_waiting_for_refresh() {
        let uid = NonZeroU64::MIN;
        let store = Snapshots::stale();
        let snapshot = snapshots::favorite_folders(uid);
        let folders = vec![folder(uid, 9, "later"), folder(uid, 1, "default")];
        snapshot.write(&store, &folders);
        let (cached, fetch) = LoadMode::Open.plan(|| snapshot.read(&store));
        assert!(fetch);
        assert_eq!(cached.as_ref(), Some(&folders));
        assert!(
            matches!(source(&Location::Favorites, &cached.unwrap(), SearchScope::All, "query", FavoriteOrder::Added),
            Some(Source::Favorites(FavoriteScope::All(id), keyword, _)) if id == NonZeroU64::MIN && keyword == "query")
        );
    }

    #[test]
    fn folder_changes_write_through_without_touching_another_accounts_directory() {
        let store = Snapshots::default();
        let uid = NonZeroU64::MIN;
        let other = NonZeroU64::new(2).unwrap();
        let snapshot = snapshots::favorite_folders(uid);
        let other_snapshot = snapshots::favorite_folders(other);
        let default = folder(uid, 1, "default");
        let created = folder(uid, 3, "created");
        let other_folders = vec![folder(other, 3, "private")];
        other_snapshot.write(&store, &other_folders);

        write_folder_change(
            &store,
            uid,
            0,
            &FolderChange::Save(created.clone()),
            Some(vec![default.clone(), created.clone()]),
        );
        assert_eq!(
            snapshot.read(&store).into_value(),
            Some(vec![default.clone(), created.clone()])
        );

        let renamed = Folder {
            title: "renamed".into(),
            public: true,
            ..created.clone()
        };
        write_folder_change(
            &store,
            uid,
            0,
            &FolderChange::Save(Folder { media_count: 999, ..renamed.clone() }),
            None,
        );
        assert_eq!(snapshot.read(&store).into_value(), Some(vec![default.clone(), renamed]));

        let delete = FolderChange::Delete(created.id);
        write_folder_change(&store, uid, 1, &delete, None);
        assert_eq!(snapshot.read(&store).into_value().unwrap().len(), 2);
        write_folder_change(&store, uid, 0, &delete, None);
        assert_eq!(snapshot.read(&store).into_value(), Some(vec![default]));
        assert_eq!(other_snapshot.read(&store).into_value(), Some(other_folders));
    }
}
