mod render;
mod reorder;

use std::{collections::BTreeSet, num::NonZeroU64, path::PathBuf, rc::Rc, sync::Arc};

use app_core::{
    Application, RequestError, VideoCard,
    accounts::Purpose,
    favorites::{
        FavoriteCategory, FavoriteEntryPage, FavoriteOrder, FavoritePage, FavoriteResource,
        FavoriteScope, Folder, FolderChange, FolderDraft, MANUAL_SORT_LIMIT, NoteKind, PAGE_SIZE,
        ResourceId, SubscriptionId, SubscriptionPage, Transfer,
    },
    links::{LinkTarget, VideoLink},
    list::ListAction,
    pgc::FollowStatus,
    pgc_browse::{BrowseKind, FollowChange},
    snapshots::{self, SnapshotStore},
    video::VideoAccount,
};
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, PathPromptOptions, ScrollHandle, Subscription,
    Task, Window,
    base::input::{InputEvent, InputState, TextareaState},
    component::WindowExt,
    prelude::*,
};
use http::HeaderValue;
use reorder::OrderList;

use crate::{
    MainView, PageContent,
    account_view::AccountChanges,
    content::CardGrid,
    detail::VideoIdentity,
    incognito::Incognito,
    mine::MineSubpage,
    navigation::{Route, Subpage},
    pgc_browse::publish_follow_change,
    settings_view::{OpenSettings, Section},
    ui::{Palette, Read, snapshot::LoadMode},
};

#[derive(Clone)]
pub(crate) enum Location {
    Favorites,
    Subscriptions,
    Detail {
        id: SubscriptionId,
        title: String,
        origin: DetailOrigin,
    },
}

#[derive(Clone, Copy)]
pub(crate) enum DetailOrigin {
    Folder,
    Subscription,
    Member(NonZeroU64),
}

#[derive(Clone)]
pub(crate) struct FavoritesVisit {
    pub location: Location,
    options: FavoriteOptions,
}

#[derive(Clone)]
struct FavoriteOptions {
    tab: FavoritesTab,
    follow: FollowStatus,
    notes: NoteKind,
    page: u64,
    last_page: Option<u64>,
    reverse: bool,
    order: FavoriteOrder,
    keyword: String,
    input: String,
    revision: u64,
}

impl Location {
    fn public(&self) -> bool {
        matches!(self, Self::Detail { .. })
    }
}

#[derive(Clone)]
enum Event {
    Open(LinkTarget),
    Video {
        link: VideoLink,
        card: VideoCard,
        play_now: bool,
    },
    Show(Location),
    SelectTab(FavoritesTab),
    Playlist(crate::ListPlayback),
    SignIn,
    CloseFolder,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FavoritesTab {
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

struct Resources {
    items: Vec<FavoriteResource>,
    info: Option<Folder>,
    subscribed: Option<bool>,
    server_page: u64,
    has_more: bool,
}

impl Resources {
    fn empty(page: u64) -> Self {
        Self {
            items: Vec::new(),
            info: None,
            subscribed: None,
            server_page: page,
            has_more: false,
        }
    }
}

enum Page {
    Guest,
    Resources(Resources),
    Entries(FavoriteEntryPage),
    Subscriptions(SubscriptionPage),
}

impl Page {
    fn has_more(&self) -> bool {
        match self {
            Self::Guest => false,
            Self::Resources(page) => page.has_more,
            Self::Entries(page) => page.has_more,
            Self::Subscriptions(page) => page.has_more,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Source {
    Favorites(FavoriteScope, String, FavoriteOrder),
    SubscribedSeason(NonZeroU64),
    MemberSeason { owner: NonZeroU64, id: NonZeroU64 },
}

impl Source {
    fn fetch(
        &self,
        api: &Application,
        page: u64,
        cookie: Option<&HeaderValue>,
    ) -> Result<FavoritePage, RequestError> {
        match self {
            Self::Favorites(scope, keyword, order) => api
                .favorites()
                .favorite_page(*scope, keyword, *order, page, cookie),
            Self::SubscribedSeason(id) => api.favorites().subscribed_season_page(*id, page, cookie),
            Self::MemberSeason { owner, id } => {
                api.space_client()?.favorite_season(*owner, *id, page)
            }
        }
    }

    fn has_filtered_count(&self) -> bool {
        matches!(self, Self::Favorites(FavoriteScope::All(_), ..))
            || matches!(self, Self::Favorites(_, keyword, _) if !keyword.is_empty())
    }

    fn fetch_display(
        &self,
        api: &Application,
        page: u64,
        reverse: bool,
        last_page: Option<u64>,
        cookie: Option<&HeaderValue>,
    ) -> Result<(FavoritePage, u64, u64), RequestError> {
        if !reverse {
            return Ok((self.fetch(api, page, cookie)?.page(page), page, 1));
        }
        let fetch = |page| self.fetch(api, page, cookie);
        let (last, end) = match last_page {
            Some(last) => (last, None),
            None => {
                let (last, result) = self.fetch_end(fetch)?;
                (last, Some(result))
            }
        };
        let server = last.saturating_sub(page).saturating_add(1);
        let mut result = match end {
            Some(result) if server == last || result.complete() => result,
            _ => fetch(server)?,
        }
        .page(server);
        result.items.reverse();
        result.has_more = server > 1;
        Ok((result, server, last))
    }

    fn fetch_end(
        &self,
        fetch: impl Fn(u64) -> Result<FavoritePage, RequestError>,
    ) -> Result<(u64, FavoritePage), RequestError> {
        let first = fetch(1)?;
        if !first.has_more {
            return Ok((1, first));
        }
        if first.complete() {
            return Ok(((first.items.len() as u64).div_ceil(PAGE_SIZE), first));
        }
        let mut low = 1;
        let mut high = if self.has_filtered_count() {
            2
        } else {
            first.total.unwrap_or(0).div_ceil(PAGE_SIZE).max(2)
        };
        let mut end = fetch(high)?;
        while end.has_more {
            low = high;
            high = high
                .checked_mul(2)
                .ok_or_else(|| RequestError::Retryable("收藏页数超出范围。".into()))?;
            end = fetch(high)?;
        }
        while end.items.is_empty() && high - low > 1 {
            let middle = low + (high - low) / 2;
            let result = fetch(middle)?;
            if result.has_more {
                low = middle;
            } else {
                high = middle;
                end = result;
            }
        }
        if !end.items.is_empty() {
            return Ok((high, end));
        }
        for page in (2..=low).rev() {
            let result = fetch(page)?;
            if !result.items.is_empty() {
                return Ok((page, result));
            }
        }
        Ok((1, first))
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
                return Err(RequestError::Unavailable(format!(
                    "最多可以手动排序 {limit} 个内容。"
                )));
            }
            let end = result.complete() || !result.has_more;
            items.extend(result.items);
            if end {
                return Ok(items);
            }
        }
        unreachable!()
    }
}

struct Selection {
    position: (u64, usize),
    id: ResourceId,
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
    Confirm(Confirmation),
}

#[derive(Clone)]
enum Confirmation {
    Delete(NonZeroU64),
    Clean(NonZeroU64),
    Remove {
        folder: NonZeroU64,
        resources: Vec<ResourceId>,
    },
    DeleteNotes {
        kind: NoteKind,
        ids: Vec<NonZeroU64>,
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

impl Confirmation {
    fn title(&self) -> &'static str {
        match self {
            Self::Delete(_) => "删除这个收藏夹？",
            Self::Clean(_) => "清除收藏夹内的失效内容？",
            Self::Remove { .. } => "移除所选收藏？",
            Self::DeleteNotes { ids, .. } if ids.len() == 1 => "删除这条笔记？",
            Self::DeleteNotes { .. } => "删除所选笔记？",
        }
    }
}

pub(crate) struct FavoritesView {
    location: Location,
    tab: FavoritesTab,
    follow: FollowStatus,
    notes: NoteKind,
    page: u64,
    last_page: Option<u64>,
    reverse: bool,
    order: FavoriteOrder,
    keyword: String,
    input: Entity<InputState>,
    _input_event: Subscription,
    folders: Vec<Folder>,
    folder_refresh: Option<Task<()>>,
    selected: Vec<Selection>,
    selected_notes: BTreeSet<NonZeroU64>,
    uid: Option<NonZeroU64>,
    revision: u64,
    work: Option<Task<()>>,
    data: Read<Page>,
    panel: Option<Panel>,
    notice: Option<String>,
    palette: Palette,
    width: f32,
    grid_width: Option<f32>,
    scroll: ScrollHandle,
}

impl EventEmitter<Event> for FavoritesView {}

impl FavoritesView {
    fn new(location: Location, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let reverse = matches!(
            location,
            Location::Detail {
                id: SubscriptionId::Season(_),
                ..
            }
        );
        Self::restore(
            FavoritesVisit {
                location,
                options: FavoriteOptions {
                    tab: FavoritesTab::default(),
                    follow: FollowStatus::Watching,
                    notes: NoteKind::Private,
                    page: 1,
                    last_page: None,
                    reverse,
                    order: FavoriteOrder::Added,
                    keyword: String::new(),
                    input: String::new(),
                    revision: AccountChanges::revision(cx, Purpose::Main),
                },
            },
            window,
            cx,
        )
    }

    fn restore(visit: FavoritesVisit, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let FavoritesVisit { location, options } = visit;
        let revision = AccountChanges::revision(cx, Purpose::Main);
        let same_account = revision == options.revision;
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(match location {
                    Location::Favorites => "搜索全部视频收藏",
                    _ => "搜索此收藏夹",
                })
                .default_value(options.input)
        });
        let input_event = cx.subscribe(&input, |view, _, event, cx| match event {
            InputEvent::PressEnter { .. } => view.search(cx),
            InputEvent::Change
                if matches!(view.location, Location::Favorites)
                    && !view.keyword.is_empty()
                    && view.input.read(cx).value().is_empty() =>
            {
                view.search(cx);
            }
            _ => {}
        });
        let mut view = Self {
            location,
            tab: options.tab,
            follow: options.follow,
            notes: options.notes,
            page: if same_account { options.page } else { 1 },
            last_page: if same_account {
                options.last_page
            } else {
                None
            },
            reverse: options.reverse,
            order: options.order,
            keyword: options.keyword,
            input,
            _input_event: input_event,
            folders: Vec::new(),
            folder_refresh: None,
            selected: Vec::new(),
            selected_notes: BTreeSet::new(),
            uid: None,
            revision,
            work: None,
            data: Read::Idle,
            panel: None,
            notice: None,
            palette: Palette::LIGHT,
            width: 720.,
            grid_width: None,
            scroll: ScrollHandle::new(),
        };
        view.load(cx);
        view
    }

    pub(crate) fn visit(&self, cx: &App) -> FavoritesVisit {
        FavoritesVisit {
            location: self.location.clone(),
            options: FavoriteOptions {
                tab: self.tab,
                follow: self.follow,
                notes: self.notes,
                page: self.page,
                last_page: self.last_page,
                reverse: self.reverse,
                order: self.order,
                keyword: self.keyword.clone(),
                input: self.input.read(cx).value().to_string(),
                revision: self.revision,
            },
        }
    }

    fn set_layout(
        &mut self,
        width: f32,
        grid_width: Option<f32>,
        palette: Palette,
        cx: &mut Context<Self>,
    ) {
        if (self.palette, self.width, self.grid_width) != (palette, width, grid_width) {
            self.palette = palette;
            self.width = width;
            self.grid_width = grid_width;
            cx.notify();
        }
    }

    fn shows_folder_grid(&self) -> bool {
        matches!(self.location, Location::Favorites)
            && self.keyword.is_empty()
            && self.page == 1
            && !self.folders.is_empty()
    }

    fn grid_scroll(&self) -> Option<&ScrollHandle> {
        let grid = self.panel.is_none()
            && match &self.data {
                Read::Ready(Page::Resources(_)) => self.shows_folder_grid(),
                Read::Ready(Page::Subscriptions(page)) => !page.items.is_empty(),
                _ => false,
            };
        grid.then_some(&self.scroll)
    }

    pub(crate) fn activate(&mut self, cx: &mut Context<Self>) {
        self.refresh_account(cx);
    }

    pub(crate) fn tab(&self) -> FavoritesTab {
        self.tab
    }

    pub(crate) fn set_tab(&mut self, tab: FavoritesTab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            self.panel = None;
            self.notice = None;
            self.first(cx);
        }
    }

    pub(crate) fn refresh_account(&mut self, cx: &mut Context<Self>) -> bool {
        let revision = AccountChanges::revision(cx, Purpose::Main);
        if self.revision == revision {
            return false;
        }
        self.revision = revision;
        self.work = None;
        self.folder_refresh = None;
        self.folders.clear();
        self.panel = None;
        self.notice = None;
        if self.uid.is_some_and(|uid| {
            VideoIdentity::selected(&crate::application(cx))
                .ok()
                .flatten()
                .is_some_and(|identity| identity.mid() == uid)
        }) {
            self.load(cx);
        } else {
            self.uid = None;
            self.first(cx);
        }
        true
    }

    fn busy(&self) -> bool {
        matches!(self.data, Read::Loading { .. }) || self.work.is_some()
    }

    pub(crate) fn dismiss_panel(&mut self, cx: &mut Context<Self>) -> bool {
        if self.panel.is_none() {
            return false;
        }
        if !self.busy() {
            self.panel = None;
            self.notice = None;
            cx.notify();
        }
        true
    }

    pub(crate) fn can_refresh(&self) -> bool {
        self.panel.is_none() && !self.busy()
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.notice = None;
        self.first_with_folders(LoadMode::Refresh, cx);
    }

    fn first(&mut self, cx: &mut Context<Self>) {
        self.first_with_folders(LoadMode::Open, cx);
    }

    fn first_with_folders(&mut self, mode: LoadMode, cx: &mut Context<Self>) {
        self.page = 1;
        self.last_page = None;
        self.selected.clear();
        self.selected_notes.clear();
        self.load_with_folders(mode, cx);
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        if self.work.is_none() && self.searchable() {
            self.keyword = self.input.read(cx).value().trim().to_owned();
            self.first(cx);
        }
    }

    fn searchable(&self) -> bool {
        matches!(self.location, Location::Favorites) && self.tab == FavoritesTab::Videos
            || self.folder_id().is_some()
    }

    fn folder_id(&self) -> Option<NonZeroU64> {
        match self.location {
            Location::Detail {
                id: SubscriptionId::Folder(id),
                ..
            } => Some(id),
            _ => None,
        }
    }

    fn source(&self) -> Option<Source> {
        source(&self.location, &self.folders, &self.keyword, self.order)
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.load_with_folders(LoadMode::Open, cx);
    }

    fn owns_directory(&self) -> bool {
        matches!(self.location, Location::Favorites) && self.tab == FavoritesTab::Videos
    }

    fn load_with_folders(&mut self, mode: LoadMode, cx: &mut Context<Self>) {
        self.scroll.set_offset(Default::default());
        self.folder_refresh = None;
        let api = crate::application(cx);
        let snapshot_revision = api.snapshots().revision();
        let identity = match VideoIdentity::selected(&api) {
            Ok(identity) => identity,
            Err(error) => {
                self.uid = None;
                self.folders.clear();
                self.data = Read::Failed(error);
                cx.notify();
                return;
            }
        };
        let uid = identity.as_ref().map(VideoIdentity::mid);
        if self.uid != uid {
            self.folders.clear();
            self.uid = uid;
        }
        match identity.map(Arc::new) {
            Some(identity) if self.owns_directory() => {
                self.load_directory(mode, api, identity, snapshot_revision, cx);
            }
            identity => self.load_page(api, identity, cx),
        }
    }

    fn load_directory(
        &mut self,
        mode: LoadMode,
        api: Application,
        identity: Arc<VideoIdentity>,
        snapshot_revision: u64,
        cx: &mut Context<Self>,
    ) {
        let uid = identity.mid();
        let snapshot = snapshots::favorite_folders(uid);
        let store = api.snapshots();
        let (cached, fetch) = mode.plan(|| snapshot.read(store));
        let silent = cached.is_some() && fetch;
        let initial = fetch
            .then(|| match mode {
                LoadMode::Open => cached.clone(),
                LoadMode::Refresh => snapshot.read(store).into_value(),
            })
            .flatten();
        if let Some(folders) = cached {
            self.folders = folders;
        }
        if !fetch {
            self.load_page(api, Some(identity), cx);
            return;
        }
        if silent {
            self.load_page(api.clone(), Some(identity.clone()), cx);
        }

        let revision = self.revision;
        let cookie = identity.account().cookie.clone();
        let request = api.clone();
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { request.favorites().owned_favorite_folders(uid, &cookie) })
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
                        view.folders = folders;
                        if !silent || view.source() != source {
                            view.load_page(api, Some(identity), cx);
                        } else if changed {
                            cx.notify();
                        }
                    }
                    Err(error) if !silent => {
                        view.data = Read::Failed(error);
                        cx.notify();
                    }
                    Err(_) => {}
                }
            });
        });
        if silent {
            self.folder_refresh = Some(task);
        } else {
            self.data = Read::Loading { _task: task };
            cx.notify();
        }
    }

    fn load_page(
        &mut self,
        api: Application,
        identity: Option<Arc<VideoIdentity>>,
        cx: &mut Context<Self>,
    ) {
        let location = self.location.clone();
        let category = self.tab.category(self.follow, self.notes);
        let source = self.source();
        let owns_directory = self.owns_directory();
        if owns_directory && identity.is_some() && source.is_none() {
            self.data = Read::Ready(Page::Resources(Resources::empty(self.page)));
            cx.notify();
            return;
        }
        let revision = self.revision;
        let page = self.page;
        let last = self.last_page;
        let reverse = self.reverse;
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let account = identity.as_deref().map(VideoIdentity::account);
                    let cookie = account.as_ref().map(|account| account.cookie);
                    let mut folders = Vec::new();
                    let mut last = last;
                    let loaded = match (&location, account.as_ref()) {
                        (_, None) if !location.public() => Page::Guest,
                        (Location::Subscriptions, Some(account)) => {
                            Page::Subscriptions(api.favorites().favorite_subscriptions(
                                account.mid,
                                page,
                                account.cookie,
                            )?)
                        }
                        (Location::Favorites, Some(account)) if category.is_some() => {
                            Page::Entries(api.favorite_categories().favorite_entries(
                                category.expect("selected favorite category"),
                                page,
                                account.mid,
                                account.cookie,
                                account.csrf,
                            )?)
                        }
                        _ => {
                            let mut resources = Resources::empty(page);
                            if let Some(source) = source {
                                let (data, actual, end) =
                                    source.fetch_display(&api, page, reverse, last, cookie)?;
                                last = reverse.then_some(end);
                                let subscribed = match (&location, account.as_ref()) {
                                    (Location::Detail { id, .. }, Some(account))
                                        if data.info.as_ref().and_then(|info| info.owner)
                                            != Some(account.mid) =>
                                    {
                                        match (
                                            id,
                                            data.info.as_ref().and_then(|info| info.subscribed),
                                        ) {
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
                                resources = Resources {
                                    items: data.items,
                                    info: data.info,
                                    subscribed,
                                    server_page: actual,
                                    has_more: data.has_more,
                                };
                            }
                            if let (
                                Location::Detail {
                                    id: SubscriptionId::Folder(_),
                                    ..
                                },
                                Some(account),
                            ) = (&location, &account)
                            {
                                folders = api
                                    .favorites()
                                    .favorite_folders(account.mid, account.cookie)?;
                            }
                            Page::Resources(resources)
                        }
                    };
                    Ok((folders, last, loaded))
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if revision != AccountChanges::revision(cx, Purpose::Main) {
                    view.refresh_account(cx);
                    return;
                }
                view.data = result
                    .map(|(folders, last, data)| {
                        if !owns_directory {
                            view.folders = folders;
                        }
                        view.last_page = last;
                        if let Some(last) = last {
                            view.page = view.page.min(last);
                        }
                        data
                    })
                    .into();
                cx.notify();
            });
        });
        self.data = Read::Loading { _task: task };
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
        let api = crate::application(cx);
        let uid = self.uid;
        let revision = self.revision;
        self.notice = None;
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
                    Err(error) => view.notice = Some(error.to_string()),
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
        receipt: Option<String>,
        request: impl FnOnce(&Application, &VideoAccount<'_>) -> Result<(), RequestError>
        + Send
        + 'static,
    ) {
        if self.uid.is_none() {
            cx.emit(Event::SignIn);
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
                if let Some(receipt) = receipt {
                    window.push_notification(receipt, cx);
                }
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
            cx.emit(Event::SignIn);
            return;
        };
        if self.busy() || self.refresh_account(cx) {
            return;
        }
        self.folder_refresh = None;
        let revision = crate::application(cx).snapshots().revision();
        let persist = cx
            .try_global::<Incognito>()
            .is_none_or(|mode| !mode.is_enabled());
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
                    && snapshots::favorite_folders(uid)
                        .read(store)
                        .into_value()
                        .is_none()
                {
                    api.favorites()
                        .owned_favorite_folders(uid, account.cookie)
                        .ok()
                } else {
                    None
                };
                Ok((change, fallback))
            },
            move |view, (change, fallback), window, cx| {
                if persist {
                    write_folder_change(
                        crate::application(cx).snapshots(),
                        uid,
                        revision,
                        &change,
                        fallback,
                    );
                }
                change.apply(&mut view.folders);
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
            cx.emit(Event::SignIn);
            return;
        }
        let tab = self.tab;
        let kind = match tab {
            FavoritesTab::Anime => Some(BrowseKind::Anime),
            FavoritesTab::Films => Some(BrowseKind::Film),
            _ => None,
        };
        let revision = crate::application(cx).snapshots().revision();
        self.run(
            window,
            cx,
            move |api, account| {
                let account =
                    account.ok_or_else(|| RequestError::Unavailable("请先登录主账号。".into()))?;
                api.seasons()
                    .set_season_follow(season, previous, next, account)?;
                Ok(FollowChange::new(account.mid, season, next, kind))
            },
            move |view, change, _, cx| {
                publish_follow_change(cx, change, revision);
                if view.tab == tab {
                    view.panel = None;
                    view.first(cx);
                }
            },
        );
    }

    fn play_list(&mut self, action: ListAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.source() else {
            return;
        };
        let tab = self.tab;
        let reverse = self.reverse;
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
                Ok(episodes)
            },
            move |view, episodes, _, cx| {
                if view.tab != tab {
                    return;
                }
                match crate::ListPlayback::new(episodes, action, cx) {
                    Some(playback) => cx.emit(Event::Playlist(playback)),
                    None => view.notice = Some("暂无可连续播放的视频。".into()),
                }
            },
        );
    }

    fn toggle_resource(&mut self, index: usize, id: ResourceId, cx: &mut Context<Self>) {
        if let Some(position) = self.selected.iter().position(|item| item.id == id) {
            self.selected.remove(position);
        } else {
            self.selected.push(Selection {
                position: (self.page, index),
                id,
            });
            self.selected.sort_by_key(|item| item.position);
        }
        cx.notify();
    }

    fn selected_resources(&self) -> Vec<ResourceId> {
        self.selected.iter().map(|selection| selection.id).collect()
    }

    fn toggle_note(&mut self, id: NonZeroU64, cx: &mut Context<Self>) {
        if !self.selected_notes.remove(&id) {
            self.selected_notes.insert(id);
        }
        cx.notify();
    }

    fn confirm_note_deletion(
        &mut self,
        kind: NoteKind,
        ids: Vec<NonZeroU64>,
        cx: &mut Context<Self>,
    ) {
        self.panel = Some(Panel::Confirm(Confirmation::DeleteNotes { kind, ids }));
        self.notice = None;
        cx.notify();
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
        let action = match operation {
            Transfer::Copy => "复制",
            Transfer::Move => "移动",
        };
        let receipt = format!("已{action} {} 项到「{}」", resources.len(), target.title);
        let to = target.id;
        self.change(window, cx, Some(receipt), move |api, account| {
            api.favorites()
                .transfer_favorite_resources(account, operation, from, to, &resources)
        });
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
        let public = folder.as_ref().is_none_or(Folder::is_public);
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

    fn choose_cover(&mut self, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择收藏夹封面".into()),
        });
        self.work = Some(cx.spawn(async move |view, cx| {
            let result = prompt.await;
            let _ = view.update(cx, |view, cx| {
                view.work = None;
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(Panel::Editor(editor)) = &mut view.panel {
                            editor.local_cover = paths.into_iter().next();
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => view.notice = Some("无法打开文件选择器。".into()),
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
            self.notice = Some("名称须为 1–20 个字符，简介最多 200 个字符。".into());
            cx.notify();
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

    fn start_resource_order(
        &mut self,
        folder: NonZeroU64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = self.tab;
        let source = Source::Favorites(
            FavoriteScope::Folder(folder),
            String::new(),
            FavoriteOrder::Added,
        );
        self.run(
            window,
            cx,
            move |api, account| {
                source.all(
                    api,
                    account.map(|account| account.cookie),
                    Some(MANUAL_SORT_LIMIT),
                )
            },
            move |view, items, _, cx| {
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
                    view.notice = Some("至少需要两项可排序内容。".into());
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
        self.change(window, cx, None, move |api, account| {
            api.favorites()
                .sort_favorite_resources(account, folder, &desired)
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

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Panel::Confirm(confirm)) = &self.panel else {
            return;
        };
        let confirm = confirm.clone();
        if let Confirmation::Delete(id) = confirm {
            self.change_directory(
                window,
                cx,
                move |api, account| {
                    api.favorites().delete_favorite_folder(account, id)?;
                    Ok(FolderChange::Delete(id))
                },
                |view, window, cx| {
                    window.push_notification("已删除收藏夹", cx);
                    view.panel = None;
                    cx.emit(Event::CloseFolder);
                },
            );
            return;
        }
        let receipt = match &confirm {
            Confirmation::Clean(_) => Some("已清除收藏夹中的失效内容".into()),
            Confirmation::Remove { resources, .. } if resources.len() > 1 => {
                Some(format!("已移除 {} 项收藏", resources.len()))
            }
            Confirmation::DeleteNotes { ids, .. } if ids.len() > 1 => {
                Some(format!("已删除 {} 条笔记", ids.len()))
            }
            _ => None,
        };
        self.change(window, cx, receipt, move |api, account| match confirm {
            Confirmation::Clean(id) => api.favorites().clean_favorite_folder(account, id),
            Confirmation::Remove { folder, resources } => {
                api.favorites()
                    .set_favorite_resources(account, &resources, &[], &[folder])
            }
            Confirmation::DeleteNotes { kind, ids } => {
                api.favorite_categories().delete_notes(account, kind, &ids)
            }
            Confirmation::Delete(_) => unreachable!(),
        });
    }
}

fn source(
    location: &Location,
    folders: &[Folder],
    keyword: &str,
    order: FavoriteOrder,
) -> Option<Source> {
    match location {
        Location::Favorites if keyword.is_empty() => None,
        Location::Favorites => {
            let default = folders
                .iter()
                .find(|folder| folder.is_default())
                .or_else(|| folders.first())?;
            Some(Source::Favorites(
                FavoriteScope::All(default.id),
                keyword.into(),
                order,
            ))
        }
        Location::Detail {
            id: SubscriptionId::Folder(id),
            ..
        } => Some(Source::Favorites(
            FavoriteScope::Folder(*id),
            keyword.into(),
            order,
        )),
        Location::Detail {
            id: SubscriptionId::Season(id),
            origin: DetailOrigin::Member(owner),
            ..
        } => Some(Source::MemberSeason {
            owner: *owner,
            id: *id,
        }),
        Location::Detail {
            id: SubscriptionId::Season(id),
            ..
        } => Some(Source::SubscribedSeason(*id)),
        Location::Subscriptions => None,
    }
}

impl MainView {
    pub(crate) fn favorites_surface(
        &mut self,
        view: Entity<FavoritesView>,
        width: f32,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let scroll = view.read(cx).grid_scroll().cloned();
        let pane = scroll.as_ref().map(|_| self.grid_pane(width, window, cx));
        view.update(cx, |view, cx| {
            view.set_layout(width, pane.map(|pane| pane.width()), palette, cx);
        });
        if let (Some(pane), Some(scroll)) = (pane, scroll) {
            let grid = CardGrid::browse(pane.width(), &self.settings);
            self.grid_surface(pane, grid, &scroll, view, palette, window, cx)
                .into_any_element()
        } else {
            self.cancel_browse_resize();
            view.into_any_element()
        }
    }

    pub(crate) fn open_favorites(
        &mut self,
        location: Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_current(window, cx);
        let (view, events) = Self::favorites_view(location, window, cx);
        self.history.push(Route::Favorites {
            view,
            _events: Rc::new(events),
            mine: self.history.current().mine_tab(),
        });
        self.show_current(window, cx);
    }

    pub(crate) fn current_favorites(&self) -> Option<&Entity<FavoritesView>> {
        match self.history.current() {
            Route::Favorites { view, .. } => Some(view),
            Route::List(_, page) => match &page.content {
                PageContent::Favorites { view, .. } => Some(view),
                _ => None,
            },
            _ => None,
        }
    }

    pub(crate) fn favorites_view(
        location: Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<FavoritesView>, Subscription) {
        let favorites = cx.new(|cx| FavoritesView::new(location, window, cx));
        Self::subscribe_favorites(favorites, window, cx)
    }

    pub(crate) fn restore_favorites(
        visit: FavoritesVisit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<FavoritesView>, Subscription) {
        let favorites = cx.new(|cx| FavoritesView::restore(visit, window, cx));
        Self::subscribe_favorites(favorites, window, cx)
    }

    fn subscribe_favorites(
        favorites: Entity<FavoritesView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<FavoritesView>, Subscription) {
        let events = cx.subscribe_in(
            &favorites,
            window,
            |view, entity, event: &Event, window, cx| {
                if view.current_favorites() != Some(&entity) {
                    return;
                }
                match event {
                    Event::Open(target) => view.open_link_target(target, window, cx),
                    Event::Video {
                        link,
                        card,
                        play_now,
                    } => {
                        view.open_detail(
                            link.clone(),
                            Some(card.clone().into()),
                            None,
                            None,
                            *play_now,
                            window,
                            cx,
                        );
                    }
                    Event::Show(location) => view.open_favorites(location.clone(), window, cx),
                    Event::SelectTab(tab) => {
                        view.open_subpage(Subpage::Mine(MineSubpage::Favorites(*tab)), window, cx);
                    }
                    Event::Playlist(playback) => {
                        view.open_list_playback(playback, window, cx);
                    }
                    Event::CloseFolder => view.travel(-1, window, cx),
                    Event::SignIn => {
                        view.open_settings(OpenSettings::Section(Section::Accounts), window, cx)
                    }
                }
            },
        );
        (favorites, events)
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::snapshot::tests::Snapshots;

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
            matches!(source(&Location::Favorites, &cached.unwrap(), "query", FavoriteOrder::Added),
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
            &FolderChange::Save(Folder {
                media_count: 999,
                ..renamed.clone()
            }),
            None,
        );
        assert_eq!(
            snapshot.read(&store).into_value(),
            Some(vec![default.clone(), renamed])
        );

        let delete = FolderChange::Delete(created.id);
        write_folder_change(&store, uid, 1, &delete, None);
        assert_eq!(snapshot.read(&store).into_value().unwrap().len(), 2);
        write_folder_change(&store, uid, 0, &delete, None);
        assert_eq!(snapshot.read(&store).into_value(), Some(vec![default]));
        assert_eq!(
            other_snapshot.read(&store).into_value(),
            Some(other_folders)
        );
    }
}
