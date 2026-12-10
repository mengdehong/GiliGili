use media_core::playlist::Playlist;
mod account_view;
mod article_view;
mod background_playback;
mod browse_nav;
mod browser;
mod comments;
mod content;
mod content_links;
mod desktop;
mod detail;
mod diagnostics;
mod download_panel;
mod downloads;
mod dynamics_view;
mod favorites_view;
mod gallery;
mod incognito;
mod keyboard_view;
mod library_view;
mod live_browse;
mod live_view;
mod media_session;
mod messages_view;
mod mine;
mod navigation;
mod offline_view;
mod pgc_browse;
mod pgc_reviews;
mod playback;
mod preferences;
mod relations_view;
mod search_view;
mod settings_view;
mod shortcuts;
mod shutdown;
mod space_account_view;
mod space_view;
mod sponsor;
mod ui;
mod watch_sync;

use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    num::NonZeroU64,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use gpui_kit::{
    AnyWindowHandle, Context, DispatchPhase, Entity, ExternalPaths, FocusHandle, Global,
    ModifiersChangedEvent, MouseButton, MouseDownEvent, NavigationDirection, PinchEvent, QuitMode,
    ScrollEvent, ScrollHandle, Subscription, Task, WeakEntity, Window, WindowVisibility, actions,
    base::input::{Escape as InputEscape, InputEvent, InputState},
    canvas,
    component::WindowExt,
    div,
    prelude::*,
    px, rgb,
};

use app_core::history::{History as HistoryRepository, ResumePoint};
use app_core::{
    Application, Episode, VideoCard,
    accounts::Identity,
    article::ArticleSource,
    comments::Source as CommentSource,
    dynamics::{DetailTarget, DynamicId},
    favorites::SubscriptionId,
    links::{Bvid, CommentAnchor, LinkTarget, SpaceLink, VideoId, VideoLink},
    messages::ShareCard,
    offline::{Key, MediaAvailability},
    pgc::Season,
};
use article_view::{ArticleEvent, ArticleView};
use background_playback::{BackgroundPlayback, Departure};
use comments::CommentsView;
use content::HomeFeeds;
use detail::{
    DanmakuPreferences, DetailView, OpenRelated, PlayerContinuation, RelatedAction, SearchText,
    SeasonEvent,
};
use dynamics_view::{DynamicsEvent, DynamicsView, Screen as DynamicsScreen};
use favorites_view::FavoritesView;
use gallery::{
    CloseGallery, CoverActivation, CoverPress, Gallery, Lightbox, OpenLightbox, PicturePresentation,
};
use incognito::Incognito;
use library_view::LibraryView;
use live_view::LiveView;
use messages_view::{MessageEvent, MessagesView};
use navigation::{
    ArchivedRoute, CommentsVisit, Destination, History, HomeTab, Library, MessageTab, MineTab,
    Page, Route, RouteEntry, RouteTransition, Subpage,
    chrome::{Sidebar, TheaterView},
    links::{LinkPlayback, PlaybackLink},
    swipe::{HistorySwipe, SwipeCue},
};
use offline_view::CachePage;
use pgc_browse::{FollowSnapshotChanged, PgcBrowse};
use pgc_reviews::PgcReviews;
use playback::SuspendedPlayback;
use preferences::AppearanceMode;
pub use preferences::Settings;
use preferences::media::MediaChange;
use search_view::{OpenContent, SearchView};
use settings_view::{OpenSettings, Section as SettingsSection};
use space_view::{SpaceEvent, SpaceView};
use ui::{Palette, player::PlaybackTitlePlacement};

use app_core::backup::{CustomFont, FontChange, FontFile, LocalData};
use media_core::playback::Backend;
use platform::APP_NAME;

const REPOSITORY_URL: &str = "https://github.com/mengdehong/GiliGili";

struct Services {
    application: Application,
    local_data: Arc<dyn LocalData<Settings>>,
    playback_backend: Arc<dyn Backend>,
}

impl Global for Services {}

fn application(cx: &gpui_kit::App) -> Application {
    cx.global::<Services>().application.clone()
}

fn local_data(cx: &gpui_kit::App) -> Arc<dyn LocalData<Settings>> {
    cx.global::<Services>().local_data.clone()
}

fn playback_backend(cx: &gpui_kit::App) -> Arc<dyn Backend> {
    cx.global::<Services>().playback_backend.clone()
}

fn video_card_preview(
    link: &VideoLink,
    title: &str,
    owner: &str,
    owner_id: Option<NonZeroU64>,
    cover: Option<&str>,
) -> Option<VideoCard> {
    let bvid = match &link.id {
        VideoId::Bv(bvid) => bvid.clone(),
        VideoId::Av(aid) => Bvid::from_aid(*aid)?,
    };
    Some(VideoCard {
        bvid,
        title: title.to_owned(),
        owner: owner.to_owned(),
        owner_id,
        cover: cover.map(str::to_owned),
        duration: None,
        views: None,
    })
}

actions!(
    giligili,
    [
        Back,
        Forward,
        Dismiss,
        Search,
        FocusSettingsSearch,
        ShowOffline,
        RefreshPage,
        OpenCommandPalette,
        ShortcutHelp,
        NewWindow,
        ToggleSidebar
    ]
);

#[derive(gpui_kit::Action, Clone, PartialEq)]
#[action(no_json)]
struct NavigatePrimary(navigation::PrimaryNavigationPosition);

#[derive(gpui_kit::Action, Clone, PartialEq)]
#[action(no_json)]
struct OpenSpace(SpaceLink);

#[derive(gpui_kit::Action, Clone, PartialEq)]
#[action(no_json)]
pub(crate) struct OpenContentLink(pub(crate) url::Url);

#[derive(gpui_kit::Action, Clone, PartialEq)]
#[action(no_json)]
pub(crate) struct ShareMessage(pub(crate) ShareCard);

#[derive(gpui_kit::Action, Clone, PartialEq)]
#[action(no_json)]
pub(crate) struct MessageUser(pub(crate) NonZeroU64, pub(crate) String);

#[derive(Clone)]
pub struct ListPlayback {
    playlist: Playlist<Episode>,
    from_beginning: bool,
}

impl ListPlayback {
    pub(crate) fn new(
        entries: Vec<Episode>,
        action: app_core::list::ListAction,
        cx: &gpui_kit::App,
    ) -> Option<Self> {
        let reverse_from_first = cx
            .global::<LocalHistory>()
            .store()
            .ok()
            .and_then(|store| store.player_options().ok())
            .unwrap_or_default()
            .reverse_from_first;
        let start = action.start(
            &entries,
            None,
            reverse_from_first,
            LocalHistory::recent_playback(cx),
        )?;
        Some(Self {
            playlist: Playlist::new(entries, start.index, start.order)?,
            from_beginning: start.from_beginning,
        })
    }
}

struct LocalHistory(Result<Box<dyn HistoryRepository>, String>);

impl Global for LocalHistory {}

struct WatchedCleared(u64);

impl Global for WatchedCleared {}

impl WatchedCleared {
    fn revision(cx: &gpui_kit::App) -> u64 {
        cx.try_global::<Self>().map_or(0, |state| state.0)
    }

    fn publish(cx: &mut gpui_kit::App) {
        cx.set_global(Self(Self::revision(cx).wrapping_add(1)));
    }
}

struct CurrentSettings(Settings);

impl Global for CurrentSettings {}

struct InterfaceFonts {
    default: String,
    installed: Vec<String>,
    loaded: Option<u64>,
    stored: Option<FontFile>,
}

impl Global for InterfaceFonts {}

impl InterfaceFonts {
    fn new(default: String, stored: Option<FontFile>, cx: &gpui_kit::App) -> Self {
        Self {
            default,
            installed: cx.text_system().all_font_names(),
            loaded: stored.as_ref().map(|file| file.content_id),
            stored,
        }
    }

    fn apply_change(change: FontChange, cx: &mut gpui_kit::App) {
        cx.global_mut::<Self>().stored = match change {
            FontChange::Installed(file) => Some(file),
            FontChange::Removed => None,
        };
    }

    fn restart_needed(&self) -> bool {
        self.loaded != self.stored.as_ref().map(|file| file.content_id)
    }

    fn selected<'a>(&'a self, settings: &'a Settings) -> Option<&'a str> {
        settings.font_family.as_deref().filter(|name| {
            self.installed
                .binary_search_by(|family| family.as_str().cmp(name))
                .is_ok()
        })
    }

    fn resolve<'a>(&'a self, settings: &'a Settings) -> &'a str {
        self.selected(settings).unwrap_or(&self.default)
    }
}

impl LocalHistory {
    fn open(application: &Application, local: &dyn LocalData<Settings>) -> Self {
        let result = application.history();
        if let Err(error) = &result {
            local.record_error("无法打开本地历史", error);
        }
        Self(result)
    }

    fn store(&self) -> Result<&dyn HistoryRepository, String> {
        self.0.as_deref().map_err(String::clone)
    }

    fn playback_identity(api: &Application) -> Identity {
        api.watch_sync_uid()
            .ok()
            .flatten()
            .map_or(Identity::Guest, Identity::Saved)
    }

    fn recent_playback(cx: &gpui_kit::App) -> impl Fn(&Bvid) -> Option<(i64, ResumePoint)> + '_ {
        let store = (!cx.global::<Incognito>().is_enabled())
            .then(|| cx.global::<LocalHistory>().store().ok())
            .flatten();
        let identity = store.map_or(Identity::Guest, |_| {
            Self::playback_identity(&application(cx))
        });
        move |bvid| {
            let store = store?;
            match identity {
                Identity::Saved(uid) => store.resume_for_account(uid, bvid),
                Identity::Guest => store.resume_with_recency(bvid),
            }
            .ok()
            .flatten()
        }
    }

    fn update_player_options(
        &self,
        edit: impl FnOnce(&mut media_core::playback::PlayerOptions),
    ) -> Result<media_core::playback::PlayerOptions, String> {
        let store = self.store()?;
        let mut options = store.player_options().map_err(|error| error.to_string())?;
        edit(&mut options);
        options.normalize();
        store
            .set_player_options(&options)
            .map_err(|error| error.to_string())?;
        Ok(options)
    }
}

pub(crate) struct PageState {
    scroll: ScrollHandle,
    chrome_hidden: Cell<bool>,
    resume_focus: RefCell<Option<FocusHandle>>,
    content: PageContent,
}

enum PageContent {
    HomeFeed(RefCell<content::HomeFeed>),
    Pgc(RefCell<PgcBrowse>),
    Live(RefCell<live_browse::LiveBrowse>),
    Search {
        view: Entity<SearchView>,
        _events: Subscription,
    },
    Messages {
        view: Entity<MessagesView>,
        _events: Subscription,
    },
    Offline(Rc<RefCell<CachePage>>),
    Library {
        view: Entity<LibraryView>,
        _events: Subscription,
    },
    Favorites {
        view: Entity<FavoritesView>,
        _events: Subscription,
    },
    MineAccount(RefCell<Option<mine::AccountPage>>),
    MineBlacklist,
    Settings {
        input: Entity<InputState>,
        sections: settings_view::Sections,
        _events: Subscription,
    },
    Plain,
}

impl PageState {
    fn list(page: Page, scroll: ScrollHandle, content: PageContent) -> Route {
        Route::List(
            page,
            Rc::new(Self {
                scroll,
                chrome_hidden: Cell::default(),
                resume_focus: RefCell::default(),
                content,
            }),
        )
    }

    fn reset_scroll(&self) {
        self.scroll.set_offset(Default::default());
        self.chrome_hidden.set(false);
    }
}

enum StartupRoute {
    Prepared(Route),
    Page(Page),
}

struct WindowStartup {
    home_tab: HomeTab,
    home_feeds: HomeFeeds,
    route: StartupRoute,
}

struct MainView {
    focus: FocusHandle,
    grid_focus: FocusHandle,
    gallery: Option<Entity<Gallery>>,
    lightbox: Option<Entity<Lightbox>>,
    cover_press: Option<CoverPress>,
    account_view: Entity<account_view::AccountView>,
    bottom_navigation_focus: FocusHandle,
    history: History,
    theater_view: Option<TheaterView>,
    playback_return: navigation::PlaybackReturn,
    history_swipe: HistorySwipe,
    swipe_cue: Entity<SwipeCue>,
    background_playback: Option<BackgroundPlayback>,
    last_home_tab: HomeTab,
    home_feeds: HomeFeeds,
    live_preview: Option<live_browse::LivePreview>,
    pgc_library: pgc_browse::PgcLibrary,
    browse_resize: content::BrowseResize,
    messages: Entity<MessagesView>,
    message_settings: Entity<settings_view::MessageSettings>,
    shortcut_editor: settings_view::ShortcutEditor,
    data_settings: settings_view::DataSettings,
    player_rate_input: Entity<InputState>,
    subtitle_fullscreen_preview: bool,
    danmaku_rule_editor: settings_view::RuleEditor,
    cdn_settings: settings_view::CdnSettings,
    maintenance: settings_view::MaintenanceSettings,
    live_input: Entity<InputState>,
    live_input_invalid: bool,
    link_request: Option<Task<()>>,
    link_status: Option<String>,
    favorite_picker: settings_view::FavoritePicker,
    blacklist: mine::Blacklist,
    comment_keywords: settings_view::PreferenceKeywords,
    dynamic_keywords: settings_view::PreferenceKeywords,
    feed_settings: settings_view::FeedSettings,
    search_settings: settings_view::SearchSettings,
    segment_settings: settings_view::SegmentSettings,
    timer: Entity<shutdown::Timer>,
    settings: Settings,
    sidebar: Sidebar,
    settings_error: Option<String>,
    appearance_observer: (AnyWindowHandle, Subscription),
    window_events: Option<[Subscription; 5]>,
    _shared_settings: Subscription,
    _follow_snapshot_changes: Subscription,
    _incognito: Subscription,
    _app_update: Subscription,
    _sponsor: Subscription,
    #[cfg(any(target_os = "linux", windows))]
    _video_association: Subscription,
    _message_events: Subscription,
    _message_settings_events: Subscription,
    _account_view_events: Subscription,
    _account_events: Subscription,
    _live_input_events: Subscription,
    _shutdown_events: Subscription,
    _quit: Subscription,
}

impl MainView {
    fn prepare(cx: &gpui_kit::App) -> WindowStartup {
        let settings = &cx.global::<CurrentSettings>().0;
        let home_tab = settings.navigation.first_home_tab();
        let home_feeds = HomeFeeds::new(cx);
        let page = Self::root_page(settings.navigation.startup, home_tab, settings);
        let route = match page {
            Page::Home(tab) => {
                let feed = content::HomeFeed::prepare(
                    tab,
                    home_feeds.recommendation_source(&settings.feed),
                    cx,
                );
                StartupRoute::Prepared(PageState::list(
                    page,
                    ScrollHandle::new(),
                    PageContent::HomeFeed(RefCell::new(feed)),
                ))
            }
            _ => StartupRoute::Page(page),
        };
        WindowStartup {
            home_tab,
            home_feeds,
            route,
        }
    }

    fn new(
        startup: WindowStartup,
        settings_error: Option<String>,
        primary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = cx.global::<CurrentSettings>().0.clone();
        let shared_settings =
            cx.observe_global_in::<CurrentSettings>(window, |view, window, cx| {
                let settings = &cx.global::<CurrentSettings>().0;
                if view.settings.webdav.prefs != settings.webdav.prefs {
                    view.data_settings.clear_webdav_check();
                }
                view.danmaku_rule_editor
                    .discard_stale(&settings.danmaku.rules);
                view.settings = settings.clone();
                if view.settings.reduce_motion {
                    view.reduce_live_preview_motion(window, cx);
                }
                if !view.settings.media.home_mini_player {
                    view.close_embedded_player(window, cx);
                }
                view.sync_recommendations(false, cx);
                view.messages.update(cx, |messages, cx| {
                    messages.set_preferences(view.settings.messages, cx)
                });
                cx.notify();
            });
        let focus = cx.focus_handle();
        let live_input = cx.new(|cx| InputState::new(window, cx).placeholder("直播间号或直播链接"));
        let live_input_events =
            cx.subscribe_in(&live_input, window, |view, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    view.submit_live_room(window, cx);
                }
            });
        let timer = shutdown::init(window, cx);
        let shutdown_events = cx.subscribe(&timer, |view, timer, event: &shutdown::Expired, cx| {
            view.on_shutdown(timer, event, cx);
        });
        let comment_keywords = settings_view::PreferenceKeywords::new(
            |settings| &mut settings.comments.keywords,
            window,
            cx,
        );
        let dynamic_keywords = settings_view::PreferenceKeywords::new(
            |settings| &mut settings.dynamics.keywords,
            window,
            cx,
        );
        let data_settings = settings_view::DataSettings::new(&settings.webdav.prefs, window, cx);
        let maintenance = settings_view::MaintenanceSettings::new(&settings, window, cx);
        let segment_settings = settings_view::SegmentSettings::new(&settings.segments, window, cx);
        let feed_settings = settings_view::FeedSettings::new(&settings.feed.filters, window, cx);
        let search_settings = settings_view::SearchSettings::new(window, cx);
        let blacklist = mine::Blacklist::new(window, cx);
        let account_view = cx.new(|cx| account_view::AccountView::new(window, cx));
        let messages =
            cx.new(|cx| MessagesView::new(settings.messages, primary, account_view.clone(), cx));
        let message_events = cx.subscribe(&messages, |_, _, event: &MessageEvent, cx| {
            if matches!(event, MessageEvent::UnreadChanged) {
                cx.notify();
            }
        });
        let message_settings = cx.new(|cx| settings_view::MessageSettings::new(window, cx));
        let message_settings_events = cx.subscribe_in(
            &message_settings,
            window,
            |view, _, event: &settings_view::EditMessagePrefs, window, cx| {
                view.edit_settings(window, cx, |settings| settings.messages = event.0);
            },
        );
        let account_view_events = cx.observe(&account_view, |_, _, cx| cx.notify());
        let account_events =
            cx.observe_global_in::<account_view::AccountChanges>(window, |view, window, cx| {
                SuspendedPlayback::release_for_account_change(cx);
                navigation::PageSnapshotCache::clear(cx);
                view.invalidate_quiet_playback(window, cx);
                view.stop_card_previews(Some(window), cx);
                view.home_accounts_changed(cx);
                view.refresh_blacklist_account(window, cx);
                view.refresh_pgc_account(cx);
                view.refresh_live_browse_account(cx);
                view.messages.update(cx, |messages, cx| {
                    messages.account_changed(false, window, cx)
                });
                view.message_settings.update(cx, |settings, cx| {
                    settings.refresh_account(window, cx);
                });
                for (_, state) in view.history.pages() {
                    if let PageContent::Messages { view: messages, .. } = &state.content {
                        let active = view.current_messages() == Some(messages);
                        messages.update(cx, |messages, cx| {
                            messages.account_changed(active, window, cx)
                        });
                    }
                }
                if let Some(search) = view.current_search() {
                    search.update(cx, SearchView::refresh_account);
                }
                view.refresh_mine_account(false, window, cx);
                if let Some(PageContent::Library { view: list, .. }) =
                    view.current_page().map(|page| &page.content)
                {
                    list.update(cx, |list, cx| list.refresh_account(cx));
                }
                if let Some(favorites) = view.current_favorites() {
                    favorites.update(cx, |favorites, cx| favorites.refresh_account(cx));
                }
                let quiet = view.history_activation_pending(cx);
                match view.history.current() {
                    Route::Comments { view, .. } => {
                        view.update(cx, |comments, cx| comments.activate(cx))
                    }
                    Route::Detail { view, .. } if !quiet => {
                        view.update(cx, |detail, cx| detail.video_account_changed(window, cx))
                    }
                    Route::Live { view, .. } if !quiet => {
                        view.update(cx, |live, cx| live.accounts_changed(window, cx))
                    }
                    Route::PgcReviews(view) => view.update(cx, |reviews, cx| reviews.activate(cx)),
                    Route::Dynamics { view, .. } => {
                        view.update(cx, |dynamics, cx| dynamics.account_changed(true, cx))
                    }
                    Route::Space { view, .. } => {
                        view.update(cx, |space, cx| space.activate(window, cx))
                    }
                    Route::Article { view, .. } => {
                        view.update(cx, |article, cx| article.account_changed(cx))
                    }
                    _ => {}
                }
                if let Some(Subpage::Space(subpage)) = view.history.subpage() {
                    view.restore_space_subpage(subpage, window, cx);
                }
            });
        let quit = cx.on_app_quit(|view, cx| {
            view.stop_card_previews(None, cx);
            SuspendedPlayback::release(cx);
            view.close_gallery(None, cx);
            view.stop_background_playback(None, cx);
            match view.history.current() {
                Route::Detail { view, .. } => view.update(cx, |view, cx| view.stop(None, cx)),
                Route::Live { view, .. } => view.update(cx, |view, cx| view.stop(None, cx)),
                _ => {}
            }
            let backend = playback_backend(cx);
            cx.background_executor().spawn(async move {
                backend.wait_for_stopped_players();
            })
        });
        let initial_route = match startup.route {
            StartupRoute::Prepared(route) => route,
            StartupRoute::Page(Page::Section(Destination::Dynamics)) => {
                Self::dynamics_route(DynamicsScreen::Feed, window, cx)
            }
            StartupRoute::Page(page) => Self::list_route(
                page,
                &settings,
                startup.home_feeds.recommendation_source(&settings.feed),
                &account_view,
                window,
                cx,
            ),
        };
        let mut view = Self {
            focus,
            grid_focus: cx.focus_handle().tab_stop(true),
            gallery: None,
            lightbox: None,
            cover_press: None,
            account_view,
            bottom_navigation_focus: cx.focus_handle(),
            history: History::new(initial_route),
            theater_view: None,
            playback_return: navigation::PlaybackReturn::default(),
            history_swipe: HistorySwipe::default(),
            swipe_cue: cx.new(|_| SwipeCue::default()),
            background_playback: None,
            last_home_tab: startup.home_tab,
            home_feeds: startup.home_feeds,
            live_preview: None,
            pgc_library: pgc_browse::PgcLibrary::default(),
            browse_resize: content::BrowseResize::default(),
            messages,
            message_settings,
            shortcut_editor: settings_view::ShortcutEditor::new(window, cx),
            data_settings,
            player_rate_input: cx.new(|cx| InputState::new(window, cx).placeholder("如 1.3")),
            subtitle_fullscreen_preview: false,
            danmaku_rule_editor: settings_view::RuleEditor::new(window, cx),
            cdn_settings: settings_view::CdnSettings::new(window, cx),
            maintenance,
            live_input,
            live_input_invalid: false,
            link_request: None,
            link_status: None,
            favorite_picker: settings_view::FavoritePicker::default(),
            blacklist,
            comment_keywords,
            dynamic_keywords,
            feed_settings,
            search_settings,
            segment_settings,
            timer,
            sidebar: Sidebar::default(),
            settings,
            settings_error,
            appearance_observer: Self::observe_appearance(window, cx),
            window_events: None,
            _shared_settings: shared_settings,
            _follow_snapshot_changes: cx
                .observe_global::<FollowSnapshotChanged>(Self::follow_snapshot_changed),
            _incognito: cx.observe_global::<Incognito>(|view, cx| {
                view.refresh_pgc_privacy(cx);
                cx.notify();
            }),
            _app_update: cx.observe_global::<settings_view::AppUpdate>(|_, cx| cx.notify()),
            _sponsor: cx.observe(&sponsor::connection(cx), |_, _, cx| cx.notify()),
            #[cfg(any(target_os = "linux", windows))]
            _video_association: cx.observe_global::<desktop::VideoAssociation>(|_, cx| cx.notify()),
            _message_events: message_events,
            _message_settings_events: message_settings_events,
            _account_view_events: account_view_events,
            _account_events: account_events,
            _live_input_events: live_input_events,
            _shutdown_events: shutdown_events,
            _quit: quit,
        };
        view.apply_theme(window, cx);
        view.show_current(window, cx);
        view
    }

    fn observe_appearance(
        window: &mut Window,
        cx: &Context<Self>,
    ) -> (AnyWindowHandle, Subscription) {
        let observer = cx.observe_window_appearance(window, |view, window, cx| {
            if view.settings.theme.mode() == AppearanceMode::System {
                view.apply_theme(window, cx);
            }
        });
        (window.window_handle(), observer)
    }

    fn apply_theme(&self, window: &Window, cx: &mut Context<Self>) {
        let family = cx
            .global::<InterfaceFonts>()
            .resolve(&self.settings)
            .to_owned();
        ui::theme::apply(self.settings.theme, window, &family, cx);
        #[cfg(target_os = "macos")]
        {
            use gpui_kit::component::{TITLE_BAR_HEIGHT, TitleBar};

            if let Some(mut position) = TitleBar::title_bar_options().traffic_light_position {
                let height = px(navigation::chrome::TOP_HEIGHT * self.settings.scale());
                position.y += (height - TITLE_BAR_HEIGHT) / 2.;
                window.set_traffic_light_position(position);
            }
        }
    }

    fn palette(&self, window: &Window) -> Palette {
        Palette::for_theme(self.settings.theme, window)
    }

    fn edit_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Settings),
    ) {
        if let Err(error) = self.try_edit_settings(window, cx, edit) {
            self.settings_error = Some(error);
        }
        cx.notify();
    }

    fn try_edit_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Settings),
    ) -> Result<(), String> {
        if settings_view::DataSettings::busy(cx) {
            return Err("应用数据操作正在进行，请稍候。".into());
        }
        let mut next = cx.global::<CurrentSettings>().0.clone();
        edit(&mut next);
        next.normalize();
        match local_data(cx).save_settings(&next) {
            Ok(()) => {
                let window_style_changed = self.settings.theme != next.theme
                    || self.settings.scale != next.scale
                    || self.settings.font_family != next.font_family;
                Self::publish_settings(next.clone(), cx);
                self.settings = next;
                self.settings_error = None;
                if window_style_changed {
                    self.apply_theme(window, cx);
                }
                Ok(())
            }
            Err(error) => {
                local_data(cx).record_error("无法保存设置", &error.kind().to_string());
                Err(format!("无法保存设置：{error}"))
            }
        }
    }

    fn publish_settings(next: Settings, cx: &mut gpui_kit::App) {
        let current = &cx.global::<CurrentSettings>().0;
        let motion_changed = current.reduce_motion != next.reduce_motion;
        let close_changed = current.window.close != next.window.close;
        let tray_changed = current.window.tray != next.window.tray;
        let cache_path_changed = current.offline_cache_path != next.offline_cache_path;
        let window_audio_changed = current.media.window_audio != next.media.window_audio;
        let system_media_changed = current.media.system_media != next.media.system_media;
        let cache_limit_changed = current.network.cache_max_bytes != next.network.cache_max_bytes;
        let shortcuts_changed = next.shortcuts != current.shortcuts;
        let watch_sync_changed = next.watch_sync_enabled() != current.watch_sync_enabled();
        #[cfg(windows)]
        let system_titlebar_changed = current.window.system_titlebar != next.window.system_titlebar;
        let sponsor_changed = next.segments.enabled != current.segments.enabled
            || next.segments.server != current.segments.server;
        if motion_changed {
            ui::theme::reduce_motion(next.reduce_motion, cx);
        }
        if close_changed {
            desktop::Desktop::set_close_behavior(next.window.close, cx);
        }
        #[cfg(windows)]
        if system_titlebar_changed {
            desktop::Desktop::set_system_titlebar(next.window.system_titlebar, cx);
        }
        if tray_changed {
            desktop::Desktop::set_tray_enabled(next.window.tray, cx);
        }
        if cache_path_changed {
            let root = downloads::cache_path(next.offline_cache_path.as_ref(), cx);
            downloads::global(cx).update(cx, |queue, cx| queue.set_root(root, cx));
        }
        if window_audio_changed {
            media_session::set_window_audio(next.media.window_audio, cx);
        }
        if system_media_changed {
            media_session::set_preferences(next.media.system_media, cx);
        }
        if cache_limit_changed {
            crate::application(cx)
                .catalog()
                .set_cache_max_bytes(next.network.cache_max_bytes);
        }
        if sponsor_changed {
            sponsor::set_preferences(&next.segments, cx);
        }
        cx.global_mut::<CurrentSettings>().0 = next;
        if watch_sync_changed {
            watch_sync::reconcile(cx);
        }
        if shortcuts_changed {
            shortcuts::bind_application_keys(cx);
        }
    }

    fn reload_restored_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = cx.global::<CurrentSettings>().0.clone();
        self.settings_error = None;
        self.danmaku_rule_editor = settings_view::RuleEditor::new(window, cx);
        let settings = &self.settings;
        self.data_settings.sync(&settings.webdav.prefs, window, cx);
        self.maintenance = settings_view::MaintenanceSettings::new(settings, window, cx);
        self.segment_settings = settings_view::SegmentSettings::new(&settings.segments, window, cx);
        self.feed_settings = settings_view::FeedSettings::new(&settings.feed.filters, window, cx);
        self.comment_keywords.clear(window, cx);
        self.dynamic_keywords.clear(window, cx);
        let incognito = match (
            Incognito::from_settings(settings),
            *cx.global::<Incognito>(),
        ) {
            (Incognito::Off, Incognito::Temporary) => Incognito::Temporary,
            (mode, _) => mode,
        };
        self.set_incognito(incognito, window, cx);
        self.apply_theme(window, cx);
    }

    fn open_window(&mut self, cx: &mut Context<Self>) {
        let opening = desktop::open_browser(cx);
        cx.spawn(async move |view, cx| {
            if let Err(error) = opening.await {
                let _ = view.update(cx, |view, cx| {
                    view.link_status = Some(format!("无法打开新窗口。{error}"));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn navigate_sidebar(
        &mut self,
        destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if destination == Destination::Dynamics
            && let Route::Dynamics { view, .. } = self.history.current()
            && view.read(cx).feed_tab().is_some()
        {
            view.update(cx, |feed, cx| feed.reselect_feed(cx));
            return;
        }
        self.navigate(destination, window, cx);
    }

    fn navigate(&mut self, destination: Destination, window: &mut Window, cx: &mut Context<Self>) {
        match destination {
            Destination::Me if self.history.current().mine_tab().is_some() => return,
            Destination::Messages if self.current_messages().is_some() => return,
            Destination::Settings
                if matches!(self.history.current(), Route::List(Page::Settings(_), _)) =>
            {
                return;
            }
            _ => {}
        }
        self.open_page(
            Self::root_page(destination, self.last_home_tab, &self.settings),
            window,
            cx,
        );
    }

    fn root_page(destination: Destination, home_tab: HomeTab, settings: &Settings) -> Page {
        match destination {
            Destination::Home => Page::Home(home_tab),
            Destination::Me => Page::Mine(settings.mine_start()),
            Destination::Messages => Page::Messages(MessageTab::Inbox),
            Destination::Settings => Page::Settings(SettingsSection::default()),
            _ => Page::Section(destination),
        }
    }

    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let visit = self.history.current_visit_id();
        self.navigate(Destination::Search, window, cx);
        if self.history.current_visit_id() == visit {
            self.cancel_pending_link(cx);
        }
        if let Some(search) = self.current_search() {
            search.update(cx, |search, cx| search.focus(window, cx));
        }
    }

    fn open_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if page == Page::Section(Destination::Dynamics) {
            self.open_dynamics(DynamicsScreen::Feed, window, cx);
            return;
        }
        self.open_page_at(page, None, window, cx);
    }

    fn open_page_with_subpage(
        &mut self,
        page: Page,
        subpage: Subpage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_page_at(page, Some(subpage), window, cx);
    }

    fn open_page_at(
        &mut self,
        page: Page,
        subpage: Option<Subpage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.history.current(), Route::List(current, _) if *current == page) {
            if let Some(subpage) = subpage {
                self.open_subpage(subpage, window, cx);
            }
            return;
        }
        let subpage = subpage.or_else(|| match page {
            Page::Mine(tab) => mine::MineSubpage::default_for(tab).map(Subpage::Mine),
            _ => None,
        });
        let departure = Departure::to_page(page, self.settings.media.home_mini_player);
        let cached = match (page, self.history.current()) {
            (Page::Settings(_), Route::List(Page::Settings(_), state)) => Some(state.clone()),
            _ => self.history.retained_page(page).cloned(),
        };
        let departure = if matches!((self.history.current(), &cached),
            (Route::List(_, active), Some(state)) if Rc::ptr_eq(active, state))
        {
            Departure::SameView
        } else {
            departure
        };
        self.push_route(departure, window, cx, |view, window, cx| {
            let route = match cached {
                Some(state) => Route::List(page, state),
                None => Self::list_route(
                    page,
                    &view.settings,
                    view.home_feeds.recommendation_source(&view.settings.feed),
                    &view.account_view,
                    window,
                    cx,
                ),
            };
            (route, subpage)
        });
    }

    fn list_route(
        page: Page,
        settings: &Settings,
        recommendation_source: app_core::feed::Source,
        account_view: &Entity<account_view::AccountView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Route {
        let scroll = ScrollHandle::new();
        let content = match page {
            Page::Home(_) => {
                PageContent::HomeFeed(RefCell::new(content::HomeFeed::new(recommendation_source)))
            }
            Page::Section(Destination::Anime | Destination::Film) => {
                PageContent::Pgc(RefCell::default())
            }
            Page::Section(Destination::Live) => {
                PageContent::Live(RefCell::new(live_browse::LiveBrowse::new(cx)))
            }
            Page::Section(Destination::Search) => {
                let search = cx.new(|cx| SearchView::new(window, settings, cx));
                let events = cx.subscribe_in(
                    &search,
                    window,
                    |view, search, event: &OpenContent, window, cx| {
                        if view.current_search() != Some(&search) {
                            return;
                        }
                        match event {
                            OpenContent::Video {
                                link,
                                card,
                                playlist,
                                anchor,
                                play_now,
                            } => {
                                view.open_detail(
                                    link.clone(),
                                    card.clone().map(Into::into),
                                    playlist.clone(),
                                    *anchor,
                                    *play_now,
                                    window,
                                    cx,
                                );
                            }
                            OpenContent::Link { target, play_now } => {
                                view.open_link_target_with_playback(
                                    target,
                                    LinkPlayback {
                                        play_now: *play_now,
                                        ..Default::default()
                                    },
                                    window,
                                    cx,
                                );
                            }
                            OpenContent::NewWindow(target) => {
                                view.cancel_pending_link(cx);
                                view.open_link_in_new_window(target.clone(), window, cx);
                            }
                            OpenContent::Category(category) => {
                                view.open_subpage(Subpage::Search(*category), window, cx);
                            }
                            OpenContent::CancelPendingLink => view.cancel_pending_link(cx),
                        }
                    },
                );
                PageContent::Search {
                    view: search,
                    _events: events,
                }
            }
            Page::Messages(_) => {
                let messages = cx.new(|cx| {
                    MessagesView::new(settings.messages, false, account_view.clone(), cx)
                });
                let events = cx.subscribe_in(
                    &messages,
                    window,
                    |view, messages, event: &MessageEvent, window, cx| match event {
                        MessageEvent::UnreadChanged => {
                            if let Some(counts) = messages.read(cx).unread_counts() {
                                view.messages
                                    .update(cx, |monitor, cx| monitor.set_unread(counts, cx));
                            }
                        }
                        _ if view.current_messages() != Some(&messages) => {}
                        MessageEvent::Open(url) => view.open_content_url(url, window, cx),
                        MessageEvent::SelectTab(tab) => {
                            view.open_message_tab(*tab, &messages, window, cx)
                        }
                    },
                );
                PageContent::Messages {
                    view: messages,
                    _events: events,
                }
            }
            Page::Settings(section) => {
                let input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索设置"));
                let scroll = scroll.clone();
                let events = cx.subscribe(&input, move |_, _, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        scroll.set_offset(Default::default());
                        cx.notify();
                    }
                });
                PageContent::Settings {
                    input,
                    sections: settings_view::Sections::new(section, window, cx),
                    _events: events,
                }
            }
            Page::Mine(tab) => Self::mine_content(tab, window, cx),
            _ => PageContent::Plain,
        };
        PageState::list(page, scroll, content)
    }

    fn current_page(&self) -> Option<&Rc<PageState>> {
        match self.history.current() {
            Route::List(_, state) => Some(state),
            _ => None,
        }
    }

    fn current_search(&self) -> Option<&Entity<SearchView>> {
        match &self.current_page()?.content {
            PageContent::Search { view: search, .. } => Some(search),
            _ => None,
        }
    }

    fn current_messages(&self) -> Option<&Entity<MessagesView>> {
        match &self.current_page()?.content {
            PageContent::Messages { view: messages, .. } => Some(messages),
            _ => None,
        }
    }

    fn open_message_tab(
        &mut self,
        tab: MessageTab,
        messages: &Entity<MessagesView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Route::List(Page::Messages(current), state) = self.history.current() else {
            return;
        };
        if *current == tab {
            messages.update(cx, |messages, cx| messages.select_tab(tab, cx));
            return;
        }
        let route = Route::List(Page::Messages(tab), state.clone());
        self.push_route(Departure::SameView, window, cx, |_, _, _| (route, None));
    }

    fn open_article(
        &mut self,
        source: ArticleSource,
        anchor: Option<CommentAnchor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.push_route(Departure::Other, window, cx, |_, window, cx| {
            (Self::article_route(source, anchor, window, cx), None)
        });
    }

    fn article_route(
        source: ArticleSource,
        anchor: Option<CommentAnchor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Route {
        let article = cx.new(|cx| ArticleView::new(source, anchor, cx));
        let events = cx.subscribe_in(&article, window, |view, article, event: &ArticleEvent, window, cx| {
            if !matches!(view.history.current(), Route::Article { view: current, .. } if current == article) {
                return;
            }
            match event {
                ArticleEvent::Comments(source, content, url) => {
                    view.push_route(Departure::Other, window, cx, |_, window, cx| {
                        let route = Self::comments_route(Rc::new(CommentsVisit {
                            source: *source,
                            url: url.clone(),
                            article: Some(article.downgrade()),
                        }), Some(content.clone()), window, cx);
                        (route, None)
                    });
                }
                ArticleEvent::Dynamic(id) => {
                    view.open_dynamics(DynamicsScreen::Post(DetailTarget::Dynamic(*id)), window, cx)
                }
                ArticleEvent::SignIn => {
                    view.open_settings(OpenSettings::Section(SettingsSection::Accounts), window, cx)
                }
            }
        });
        Route::Article {
            view: article,
            _events: Rc::new(events),
        }
    }

    fn open_comments(
        &mut self,
        source: CommentSource,
        url: url::Url,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let CommentSource::Dynamic(id) = source
            && CommentAnchor::parse(&url).is_none()
        {
            self.open_dynamics(
                DynamicsScreen::Post(DetailTarget::Dynamic(DynamicId(id))),
                window,
                cx,
            );
            return;
        }
        self.push_route(Departure::Other, window, cx, |_, window, cx| {
            let route = Self::comments_route(
                Rc::new(CommentsVisit {
                    source,
                    url,
                    article: None,
                }),
                None,
                window,
                cx,
            );
            (route, None)
        });
    }

    fn comments_route(
        visit: Rc<CommentsVisit>,
        content: Option<app_core::comments::Content>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Route {
        let article = visit.article.as_ref().and_then(WeakEntity::upgrade);
        let content = content.or_else(|| article.as_ref()?.read(cx).comment_content());
        let view = cx.new(|cx| match content {
            Some(content) => {
                CommentsView::page_with_content(content, visit.url.clone(), window, cx)
            }
            None => CommentsView::page(visit.source, visit.url.clone(), window, cx),
        });
        if let Some(article) = article {
            article.update(cx, |article, cx| article.track_comments(&view, cx));
        }
        Route::Comments { view, visit }
    }

    fn open_dynamics(
        &mut self,
        screen: DynamicsScreen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.history.current(), Route::Dynamics { view, .. } if view.read(cx).is_screen(&screen))
        {
            return;
        }
        self.push_route(Departure::Other, window, cx, |view, window, cx| {
            let subpage = if matches!(screen, DynamicsScreen::Feed) {
                view.history.dynamics_tab()
            } else {
                None
            };
            (Self::dynamics_route(screen, window, cx), subpage)
        });
    }

    fn dynamics_route(
        screen: DynamicsScreen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Route {
        let dynamics = cx.new(|cx| DynamicsView::new(screen, window, cx));
        let events = cx.subscribe_in(&dynamics, window, |view, dynamics, event: &DynamicsEvent, window, cx| {
            if !matches!(view.history.current(), Route::Dynamics { view: current, .. } if current == dynamics) {
                return;
            }
            match event {
                DynamicsEvent::Open(screen) => view.open_dynamics(screen.clone(), window, cx),
                DynamicsEvent::SelectFeed(tab) => {
                    let subpage = Subpage::Dynamics(*tab);
                    if view.history.subpage().as_ref() == Some(&subpage) {
                        dynamics.update(cx, |view, cx| view.select_feed_tab(*tab, cx));
                    } else {
                        view.open_subpage(subpage, window, cx);
                    }
                }
                DynamicsEvent::SignIn => {
                    view.open_settings(OpenSettings::Section(SettingsSection::Accounts), window, cx)
                }
                DynamicsEvent::User(uid) => view.open_space(SpaceLink::home(*uid), window, cx),
                DynamicsEvent::Search(query) => {
                    view.navigate(Destination::Search, window, cx);
                    if let Some(search) = view.current_search() {
                        search.update(cx, |search, cx| search.search_text(query, window, cx));
                    }
                }
                DynamicsEvent::Link(url) => {
                    view.open_content_url(url.as_str(), window, cx)
                }
                DynamicsEvent::Share(card) => view.share_message(card.clone(), window, cx),
                DynamicsEvent::Playlist(playback) => view.open_list_playback(playback, window, cx),
            }
        });
        let toolbar = cx.observe_in(&dynamics, window, |view, dynamics, _, cx| {
            if matches!(view.history.current(), Route::Dynamics { view: current, .. } if *current == dynamics) {
                cx.notify();
            }
        });
        Route::Dynamics {
            view: dynamics,
            _subscriptions: Rc::new([events, toolbar]),
        }
    }

    fn share_message(&mut self, card: ShareCard, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate(Destination::Messages, window, cx);
        if let Some(messages) = self.current_messages() {
            messages.update(cx, |messages, cx| messages.share(card, window, cx));
        }
    }

    fn space_view(
        link: SpaceLink,
        mine: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<SpaceView>, Subscription) {
        let space = cx.new(|cx| {
            if mine {
                SpaceView::for_mine(link, window, cx)
            } else {
                SpaceView::new(link, window, cx)
            }
        });
        let events = cx.subscribe_in(
            &space,
            window,
            |view, space, event: &SpaceEvent, window, cx| {
                let active = match view.history.current() {
                    Route::Space { view, .. } => view == space,
                    _ => view.mine_profile().as_ref() == Some(space),
                };
                if !active {
                    return;
                }
                match event {
                    SpaceEvent::SignIn => view.open_settings(
                        OpenSettings::Section(SettingsSection::Accounts),
                        window,
                        cx,
                    ),
                    SpaceEvent::Profile(uid) => view.open_space(SpaceLink::home(*uid), window, cx),
                    SpaceEvent::Content(target) => view.open_link_target(target, window, cx),
                    SpaceEvent::Playlist(playback) => view.open_list_playback(playback, window, cx),
                    SpaceEvent::Favorites(location) => {
                        view.open_favorites(location.clone(), window, cx)
                    }
                    SpaceEvent::Relations(tab) => view.open_mine_connections(*tab, window, cx),
                    SpaceEvent::SelectSubpage(tab) => {
                        view.open_subpage(Subpage::Space(tab.clone()), window, cx);
                    }
                }
            },
        );
        (space, events)
    }

    fn open_list_playback(
        &mut self,
        playback: &ListPlayback,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_detail(
            playback.playlist.current().playback_link(playback.from_beginning),
            None,
            Some(playback.playlist.clone()),
            None,
            true,
            window,
            cx,
        );
    }

    fn open_detail(
        &mut self,
        link: VideoLink,
        preview: Option<detail::DetailPreview>,
        playlist: Option<Playlist<Episode>>,
        anchor: Option<CommentAnchor>,
        play_now: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_detail_with_presentation(
            link, preview, playlist, anchor, play_now, None, window, cx,
        );
    }

    fn open_detail_with_presentation(
        &mut self,
        link: VideoLink,
        preview: Option<detail::DetailPreview>,
        playlist: Option<Playlist<Episode>>,
        anchor: Option<CommentAnchor>,
        play_now: bool,
        continuation: Option<PlayerContinuation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let departure = if continuation
            .as_ref()
            .is_some_and(PlayerContinuation::keeps_fullscreen)
        {
            Departure::FullscreenPlayback
        } else {
            Departure::Playback
        };
        let detail = self.push_detail(departure, window, cx, |view, window, cx| {
            cx.new(|cx| {
                let mut detail = DetailView::new(
                    link,
                    preview,
                    playlist,
                    anchor,
                    play_now,
                    view.timer.clone(),
                    window,
                    cx,
                );
                detail.set_danmaku_preferences(view.settings.danmaku.clone(), None, cx);
                detail
            })
        });
        if let Some(continuation) = continuation {
            detail.update(cx, |detail, cx| {
                detail.continue_expanded_player(continuation, window, cx)
            });
        }
    }

    fn open_season(
        &mut self,
        season: Season,
        start: Option<Duration>,
        open: navigation::links::SeasonOpen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = season.title.clone();
        let Some(playback) = detail::SeasonPlayback::new(season) else {
            self.link_status = Some(format!("{title} 暂无可播放分集。"));
            cx.notify();
            return;
        };
        self.push_detail(Departure::Playback, window, cx, |view, window, cx| {
            cx.new(|cx| {
                let mut detail =
                    DetailView::season(playback, start, open, view.timer.clone(), window, cx);
                detail.set_danmaku_preferences(view.settings.danmaku.clone(), None, cx);
                detail
            })
        });
    }

    fn open_pgc_url(&mut self, url: &url::Url, window: &mut Window, cx: &mut Context<Self>) {
        self.open_link_target(&LinkTarget::Page(url.clone()), window, cx);
    }

    fn open_live(&mut self, room: NonZeroU64, window: &mut Window, cx: &mut Context<Self>) {
        self.push_route_on_entry(
            RouteTransition::new_live(),
            window,
            cx,
            |view, window, cx| (view.live_route(room, None, window, cx), None, ()),
        );
    }

    fn live_route(
        &self,
        room: NonZeroU64,
        snapshot: Option<&live_view::LiveSnapshot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Route {
        let live = cx.new(|cx| {
            LiveView::restore_with_snapshot(
                room,
                snapshot,
                self.settings.media.clone(),
                self.timer.clone(),
                window,
                cx,
            )
        });
        let volume = cx.subscribe_in(&live, window, |view, live, change: &MediaChange, window, cx| {
            if matches!(view.playback_route(), Some(Route::Live { view: active, .. }) if active == live) {
                view.edit_settings(window, cx, |settings| change.apply(&mut settings.media));
                if matches!(change, MediaChange::PreferredCdn(..)) {
                    let error = view.settings_error.clone();
                    live.update(cx, |live, cx| match error {
                        Some(error) => live.player_hint(error, window, cx),
                        None => cx.notify(),
                    });
                }
            }
        });
        let mut last_title = live.read(cx).playback_title();
        let mut last_chat = live.read(cx).expanded_chat_state(window);
        let mut last_pinned = live.read(cx).player_pinned();
        let presentation = cx.observe_in(&live, window, move |owner, live, window, cx| {
            if matches!(owner.history.current(), Route::Live { view, .. } if *view == live) {
                let current = live.read(cx);
                let theater_changed = matches!(&owner.theater_view, Some(TheaterView::Live(view)) if *view == live)
                    != current.is_theater(window);
                let title = current.playback_title();
                let chat = current.expanded_chat_state(window);
                let pinned = current.player_pinned();
                if theater_changed || title != last_title || chat != last_chat || pinned != last_pinned {
                    last_title = title;
                    last_chat = chat;
                    last_pinned = pinned;
                    cx.notify();
                }
            }
        });
        Route::Live {
            view: live,
            _subscriptions: Rc::new([volume, presentation]),
        }
    }

    fn open_local_video(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(error) = platform::desktop::video::validate_path(&path) {
            window.push_notification(format!("无法打开本地视频：{error}"), cx);
            return;
        }
        self.push_detail(Departure::Playback, window, cx, |view, window, cx| {
            cx.new(|cx| DetailView::local(path, view.timer.clone(), window, cx))
        });
    }

    fn open_cached(
        &mut self,
        key: Key,
        mut entries: Vec<Key>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let queue = downloads::global(cx);
        let queue = queue.read(cx);
        entries.retain(|key| {
            matches!(
                queue.media_availability(key),
                Some(MediaAvailability::Available { .. })
            )
        });
        let Some(index) = entries.iter().position(|entry| entry == &key) else {
            return;
        };
        let Some(playlist) = Playlist::new(entries, index, media_core::playlist::Order::Forward)
        else {
            return;
        };
        self.push_detail(Departure::Playback, window, cx, |view, window, cx| {
            cx.new(|cx| {
                let mut detail = DetailView::offline(playlist, view.timer.clone(), window, cx);
                detail.set_danmaku_preferences(view.settings.danmaku.clone(), None, cx);
                detail
            })
        });
    }

    fn push_detail(
        &mut self,
        departure: Departure,
        window: &mut Window,
        cx: &mut Context<Self>,
        build: impl FnOnce(&Self, &mut Window, &mut Context<Self>) -> Entity<DetailView>,
    ) -> Entity<DetailView> {
        self.push_route_on_entry(
            RouteTransition::new_detail(departure),
            window,
            cx,
            |view, window, cx| {
                let detail = build(view, window, cx);
                let route = view.detail_route(detail.clone(), window, cx);
                (route, None, detail)
            },
        )
    }

    fn detail_route(
        &mut self,
        detail: Entity<DetailView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Route {
        detail.update(cx, |detail, cx| {
            detail.set_accounts(self.account_view.clone(), cx);
            detail.set_related_filters(&self.settings.feed.filters);
            detail.set_media_preferences(self.settings.media.clone(), window, cx);
            detail.set_segment_preferences(&self.settings.segments, cx);
        });
        let media = cx.subscribe_in(&detail, window, |view, detail, change: &MediaChange, window, cx| {
            if matches!(view.playback_route(), Some(Route::Detail { view: active, .. }) if active == detail) {
                view.edit_settings(window, cx, |settings| change.apply(&mut settings.media));
                if matches!(change, MediaChange::PreferredCdn(..) | MediaChange::PlayerSidebarWidth(_)) {
                    let error = view.settings_error.clone();
                    detail.update(cx, |detail, cx| match error {
                        Some(error) => detail.player_hint(error, window, cx),
                        None => cx.notify(),
                    });
                }
            }
        });
        let search_text = cx.subscribe_in(
            &detail,
            window,
            |view, detail, event: &SearchText, window, cx| {
                if matches!(view.history.current(), Route::Detail { view: current, .. } if current == detail)
                {
                    view.navigate(Destination::Search, window, cx);
                    if let Some(search) = view.current_search() {
                        search.update(cx, |search, cx| search.search_text(&event.0, window, cx));
                    }
                }
            },
        );
        let danmaku_preferences = cx.subscribe_in(
            &detail,
            window,
            |view, detail, event: &DanmakuPreferences, window, cx| {
                if matches!(view.history.current(), Route::Detail { view: current, .. } if current == detail) {
                    let already_blocked = if let DanmakuPreferences::AddKeyword(keyword) = event {
                        cx.global::<CurrentSettings>().0.danmaku.has_keyword(keyword)
                    } else {
                        false
                    };
                    view.edit_settings(window, cx, |settings| event.apply(&mut settings.danmaku));
                    detail.update(cx, |detail, cx| {
                        detail.set_danmaku_preferences(view.settings.danmaku.clone(), view.settings_error.clone(), cx);
                        if matches!(event, DanmakuPreferences::ToggleWithHint)
                            && detail.is_player_fullscreen(window)
                        {
                            let message = view.settings_error.as_deref().unwrap_or_else(|| {
                                ui::player::danmaku_hint(view.settings.danmaku.enabled)
                            });
                            detail.player_hint(message, window, cx);
                        }
                    });
                    if let DanmakuPreferences::AddKeyword(keyword) = event
                        && view.settings_error.is_none()
                        && view.settings.danmaku.has_keyword(keyword)
                    {
                        let message = if already_blocked {
                            "该内容已在全局弹幕屏蔽词中。"
                        } else {
                            "已加入全局屏蔽词，将屏蔽包含该词的弹幕。"
                        };
                        window.push_notification(message, cx);
                    }
                }
            },
        );
        let related = cx.subscribe_in(
            &detail,
            window,
            |view, detail, event: &OpenRelated, window, cx| {
                if matches!(view.history.current(), Route::Detail { view: current, .. } if current == detail) {
                    let card = event.card.clone();
                    let link = VideoLink {
                        id: VideoId::Bv(card.bvid.clone()),
                        part: None,
                        start: None,
                    };
                    let continuation = match event.action {
                        RelatedAction::PlayInExpandedPlayer => detail.read(cx).expanded_player_continuation(window),
                        _ => None,
                    };
                    let play_now = !matches!(event.action, RelatedAction::Open);
                    view.open_detail_with_presentation(
                        link, Some(card.into()), None, None, play_now, continuation, window, cx,
                    );
                }
            },
        );
        let season_event = cx.subscribe_in(&detail, window, |view, detail, event: &SeasonEvent, window, cx| {
            if !matches!(view.history.current(), Route::Detail { view: current, .. } if current == detail) {
                return;
            }
            match event {
                SeasonEvent::Open(link) => view.open_playback_link(PlaybackLink::Season(*link, None), None, window, cx),
                SeasonEvent::Reviews { media, title } => {
                    view.push_route(Departure::Other, window, cx, |_, window, cx| {
                        let reviews = cx.new(|cx| PgcReviews::new(*media, title.clone(), window, cx));
                        (Route::PgcReviews(reviews), None)
                    });
                }
                SeasonEvent::SignIn => {
                    view.open_settings(OpenSettings::Section(SettingsSection::Accounts), window, cx)
                }
                SeasonEvent::Collection { id, owner, title } => view.open_favorites(
                    favorites_view::Location::Detail {
                        id: SubscriptionId::Season(*id),
                        title: title.clone(),
                        origin: owner.map_or(favorites_view::DetailOrigin::Subscription, favorites_view::DetailOrigin::Member),
                    },
                    window, cx,
                ),
            }
        });
        let mut last_title = detail.read(cx).playback_title();
        let presentation = cx.observe_in(&detail, window, move |owner, detail, window, cx| {
            if matches!(owner.history.current(), Route::Detail { view, .. } if *view == detail) {
                let current = detail.read(cx);
                let theater_changed =
                    matches!(&owner.theater_view, Some(TheaterView::Detail(view)) if *view == detail)
                        != current.is_theater(window);
                let title = current.playback_title();
                if theater_changed || title != last_title {
                    last_title = title;
                    cx.notify();
                }
            }
            if owner.background_playback.as_ref().is_some_and(|background| {
                background.is_external()
                    && matches!(&background.route, Route::Detail { view, .. } if *view == detail)
            }) && !detail.read(cx).has_external_presentation() {
                owner.stop_background_playback(Some(window), cx);
                cx.notify();
            }
        });
        Route::Detail {
            view: detail,
            _subscriptions: Rc::new([
                search_text,
                danmaku_preferences,
                related,
                media,
                season_event,
                presentation,
            ]),
        }
    }

    fn push_route(
        &mut self,
        departure: Departure,
        window: &mut Window,
        cx: &mut Context<Self>,
        build: impl FnOnce(&Self, &mut Window, &mut Context<Self>) -> (Route, Option<Subpage>),
    ) {
        self.push_route_on_entry(
            RouteTransition::open(departure),
            window,
            cx,
            |view, window, cx| {
                let (route, subpage) = build(view, window, cx);
                (route, subpage, ())
            },
        );
    }

    fn push_route_on_entry<R>(
        &mut self,
        transition: RouteTransition,
        window: &mut Window,
        cx: &mut Context<Self>,
        build: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> (Route, Option<Subpage>, R),
    ) -> R {
        self.transition_route(transition, window, cx, |view, window, cx| {
            let (route, subpage, value) = build(view, window, cx);
            view.history.push_at(route, subpage);
            value
        })
    }

    fn transition_route<R>(
        &mut self,
        transition: RouteTransition,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> R,
    ) -> R {
        transition.run(
            &mut (self, window, cx),
            |(view, window, cx), departure, entry| {
                let new_playback = matches!(entry, RouteEntry::NewLive | RouteEntry::NewDetail);
                if new_playback {
                    SuspendedPlayback::release(cx);
                }
                view.prepare_route_transition(departure, window, cx);
                if new_playback {
                    view.stop_background_playback(Some(window), cx);
                }
            },
            |(view, window, cx)| change(view, window, cx),
            |(view, window, cx), entry| match entry {
                RouteEntry::Open | RouteEntry::NewLive => view.show_current(window, cx),
                RouteEntry::History => view.show_current_on_entry(true, window, cx),
                RouteEntry::NewDetail => {
                    view.prune_history_snapshots(window, cx);
                    view.enter_playback_history(window, cx);
                    cx.notify();
                }
            },
        )
    }

    fn leave_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_current_for(Departure::Other, window, cx);
    }

    fn leave_current_for(
        &mut self,
        departure: Departure,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare_route_transition(departure, window, cx);
    }

    fn prepare_route_transition(
        &mut self,
        departure: Departure,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_theater_view(None, window, cx);
        self.playback_return.cancel();
        self.remember_current_subpage(cx);
        self.shortcut_editor.cancel_capture();
        self.settings.scale = cx.global::<CurrentSettings>().0.scale;
        self.cancel_browse_resize();
        self.cancel_mini_player_resize();
        self.clear_history_swipe_for_page_change(cx);
        self.cover_press.take();
        self.stop_card_previews(Some(window), cx);
        self.close_gallery(Some(window), cx);
        match self.history.current() {
            Route::Article { view, .. } => view.update(cx, |article, _| article.deactivate()),
            Route::Space { view, .. } => view.update(cx, |space, _| space.deactivate()),
            _ => {
                if let Some(view) = self.mine_profile() {
                    view.update(cx, |space, _| space.deactivate());
                }
            }
        }
        self.cancel_pending_link(cx);
        self.timer.update(cx, |timer, cx| timer.cancel_waiting(cx));
        let visit_id = self.history.current_visit_id();
        let route = self.history.current().clone();
        let background = match &route {
            Route::Detail { view, .. } => {
                if let Some(sample) = view.read(cx).cdn_sample() {
                    self.cdn_settings.sample(sample);
                }
                self.archive_detail(visit_id, view, window, cx);
                let can_suspend = departure.allows_suspend() && SuspendedPlayback::can_retain(cx);
                match view.update(cx, |view, cx| {
                    view.deactivate(departure, can_suspend, window, cx)
                }) {
                    detail::Deactivation::Continued(presentation) => Some(presentation),
                    detail::Deactivation::Suspended => {
                        SuspendedPlayback::retain(
                            navigation::VisitKey::new(window, visit_id),
                            route.clone(),
                            cx,
                        );
                        None
                    }
                    detail::Deactivation::Stopped => None,
                }
            }
            Route::Live { view, .. } => {
                self.archive_live(visit_id, view, window, cx);
                view.update(cx, |view, cx| view.deactivate(departure, window, cx))
            }
            Route::Comments { visit, .. } => {
                self.history
                    .archive(visit_id, ArchivedRoute::Comments(visit.clone()));
                None
            }
            _ => {
                if departure != Departure::SameView {
                    self.history.archive_inactive(&route, cx);
                }
                None
            }
        };
        if let Some(presentation) = background {
            self.stop_background_playback(Some(window), cx);
            self.background_playback = Some(BackgroundPlayback::new(
                visit_id,
                route.clone(),
                presentation,
                window,
                cx,
            ));
        }
        if departure != Departure::FullscreenPlayback
            && window.is_fullscreen()
            && route.is_playback()
        {
            window.toggle_fullscreen();
        }
    }

    fn playback_route(&self) -> Option<&Route> {
        match self.history.current() {
            route @ (Route::Detail { .. } | Route::Live { .. }) => Some(route),
            _ => self
                .background_playback
                .as_ref()
                .map(|playback| &playback.route),
        }
    }

    fn stop_background_playback(
        &mut self,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if let Some(playback) = self.background_playback.take() {
            match playback.route {
                Route::Detail { view, .. } => {
                    if let Some(window) = window.as_deref_mut() {
                        self.archive_detail(playback.visit_id, &view, window, cx);
                    }
                    view.update(cx, |view, cx| view.stop_background(window, cx));
                }
                Route::Live { view, .. } => {
                    if let Some(window) = window.as_deref_mut() {
                        self.archive_live(playback.visit_id, &view, window, cx);
                    }
                    view.update(cx, |view, cx| view.stop(window, cx));
                }
                _ => unreachable!(),
            }
        }
    }

    fn enter_playback_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.history.home_depth().is_some_and(|depth| depth >= 2) {
            ui::release_home_covers(window, cx);
        }
    }

    fn close_gallery(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) -> bool {
        if let Some(lightbox) = self.lightbox.take() {
            lightbox.update(cx, |lightbox, cx| lightbox.close(window, cx));
            cx.notify();
            return true;
        }
        let Some(gallery) = self.gallery.take() else {
            return false;
        };
        gallery.update(cx, |gallery, cx| gallery.close(window, cx));
        cx.notify();
        true
    }

    fn on_shutdown(
        &self,
        timer: Entity<shutdown::Timer>,
        event: &shutdown::Expired,
        cx: &mut Context<Self>,
    ) {
        if event.wait
            && let Some(Route::Detail { view, .. }) = self.playback_route()
            && view.read(cx).playing_vod()
        {
            timer.update(cx, |timer, cx| timer.wait_for_end(event.action, cx));
            return;
        }
        match event.action {
            shutdown::Action::Quit => cx.defer(|cx| cx.quit()),
            shutdown::Action::Pause => match self.playback_route() {
                Some(Route::Detail { view, .. }) => {
                    view.update(cx, |view, cx| view.pause_for_timer(cx));
                }
                Some(Route::Live { view, .. }) => {
                    view.update(cx, |view, cx| view.pause_for_timer(cx));
                }
                _ => {}
            },
        }
    }

    pub(crate) fn stop_card_previews(
        &mut self,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.clear_feed_preview(window.as_deref_mut(), cx);
        self.stop_live_preview(window, cx);
    }

    pub(crate) fn prepare_window_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_current_for(Departure::Closing, window, cx);
        self.stop_background_playback(Some(window), cx);
        let id = window.window_handle().window_id();
        SuspendedPlayback::release_for_window(id, cx);
        navigation::PageSnapshotCache::retain_for_window(id, |_| false, cx);
    }

    pub(crate) fn attach_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.focused(cx).is_none() {
            window.focus(self.page_focus(), cx);
        }
        self.window_events = Some([
            cx.on_focus_lost(window, |view, window, cx| {
                if let Some(focus) = window.focus_lost_restore_target(cx) {
                    window.focus(&focus, cx);
                } else {
                    view.restore_page_focus(window, cx);
                }
            }),
            cx.on_focus_out(&self.focus, window, |view, _, _, cx| {
                view.cancel_history_swipe(cx);
            }),
            cx.observe_global_in::<settings_view::DataRestored>(window, |view, window, cx| {
                let restored = *cx.global::<settings_view::DataRestored>();
                if restored.settings {
                    view.reload_restored_settings(window, cx);
                }
                if restored.accounts {
                    view.favorite_picker = Default::default();
                }
                view.refresh_local_blocks(cx);
                cx.notify();
            }),
            cx.observe_window_visibility(window, |view, visibility, window, cx| {
                if !visibility.is_visible() {
                    view.cancel_sidebar_drag(cx);
                    view.cancel_history_swipe(cx);
                    let mini_player_resize_cancelled = view.cancel_mini_player_resize();
                    if view.cancel_browse_resize() || mini_player_resize_cancelled {
                        cx.notify();
                    }
                    view.stop_card_previews(Some(window), cx);
                }
                view.visibility_changed(visibility, cx);
            }),
            cx.observe_window_activation(window, |view, window, cx| {
                cx.notify();
                if !window.is_window_active() {
                    view.cancel_sidebar_drag(cx);
                    view.cancel_history_swipe(cx);
                    view.cancel_browse_resize();
                    view.cancel_mini_player_resize();
                    view.stop_card_previews(Some(window), cx);
                    return;
                }
                if let Route::Dynamics { view, .. } = view.history.current()
                    && view.read(cx).feed_tab().is_some()
                {
                    view.update(cx, |feed, cx| feed.activate(cx));
                }
                match view.playback_route() {
                    Some(Route::Detail { view, .. }) => {
                        view.update(cx, |player, cx| player.focus_player(window, cx));
                    }
                    Some(Route::Live { view, .. }) => {
                        view.update(cx, |player, cx| player.focus_player(window, cx));
                    }
                    _ => {}
                }
            }),
        ]);
    }

    pub(crate) fn visibility_changed(&self, visibility: WindowVisibility, cx: &mut Context<Self>) {
        let route = self
            .embedded_player()
            .map_or_else(|| self.history.current(), |playback| &playback.route);
        match route {
            Route::Detail { view, .. } => {
                view.update(cx, |detail, cx| detail.visibility_changed(visibility, cx))
            }
            Route::Live { view, .. } if !visibility.is_visible() => {
                view.update(cx, |live, cx| live.hide_overlay(cx))
            }
            _ => {}
        }
    }

    fn dismiss_route_panel(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.history.current() {
            Route::Article { view, .. } => {
                view.update(cx, |article, cx| article.dismiss_editor(cx))
            }
            Route::Dynamics { view, .. } => {
                view.update(cx, |dynamics, cx| dynamics.dismiss(window, cx))
            }
            _ => false,
        }
    }

    fn travel(&mut self, direction: isize, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_history_swipe(cx);
        let dismissed = self.close_gallery(Some(window), cx)
            || (direction < 0 && self.dismiss_route_panel(window, cx));
        let transition = if dismissed {
            None
        } else {
            RouteTransition::travel(
                &self.history,
                direction,
                self.settings.media.home_mini_player,
            )
        };
        let Some(transition) = transition else {
            self.cancel_pending_link(cx);
            return;
        };
        self.transition_route(transition, window, cx, |view, _, _| {
            view.history.travel(direction);
        });
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cover_press.take();
        if self.cancel_mini_player_resize() {
            cx.notify();
            return;
        }
        if self.browse_resize.pressed() {
            self.cancel_browse_resize();
            cx.notify();
            return;
        }
        if self.close_gallery(Some(window), cx) {
            return;
        }
        let dismissed = match self.history.current() {
            Route::Detail { view, .. } => {
                view.update(cx, |view, cx| view.dismiss_player(window, cx))
            }
            Route::Live { view, .. } => view.update(cx, |view, cx| view.dismiss_player(window, cx)),
            Route::Comments { view, .. } => {
                view.update(cx, |view, cx| view.dismiss_panel(window, cx))
            }
            _ => self
                .current_favorites()
                .is_some_and(|view| view.update(cx, FavoritesView::dismiss_panel)),
        };
        if dismissed {
            return;
        }
        if self
            .current_search()
            .is_some_and(|search| search.read(cx).back_on_escape())
            && !window.has_active_dialog(cx)
        {
            self.travel(-1, window, cx);
        } else if self.focus.contains_focused(window, cx) && shortcuts::has_context(window, "Input")
        {
            self.restore_page_focus(window, cx);
        } else {
            self.cancel_history_swipe(cx);
            self.dismiss_route_panel(window, cx);
        }
    }

    fn show_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_current_on_entry(false, window, cx);
    }

    fn show_current_on_entry(
        &mut self,
        from_history: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prune_history_snapshots(window, cx);
        let key = navigation::VisitKey::new(window, self.history.current_visit_id());
        let mut delayed = false;
        if self.history.current().is_playback() {
            self.enter_playback_history(window, cx);
            if self.background_playback.as_ref().is_some_and(|playback| {
                playback.visit_id == key.id || playback.route.same_player(self.history.current())
            }) {
                let playback = self.background_playback.take().unwrap();
                self.history.replace_current(playback.route);
            } else {
                self.stop_background_playback(Some(window), cx);
            }
            if let Route::Archived(ArchivedRoute::Detail(_)) = self.history.current() {
                if let Some(route) = SuspendedPlayback::take(key, cx) {
                    if let Route::Detail { view, .. } = &route {
                        let snapshot = navigation::PageSnapshotCache::get(key, cx);
                        view.update(cx, |view, cx| {
                            if let Some(navigation::PageSnapshot::Detail(snapshot)) =
                                snapshot.as_deref()
                            {
                                view.seed_history_poster(snapshot);
                            }
                            view.resume_suspended(window, cx);
                        });
                    }
                    self.history.replace_current(route);
                }
            } else {
                SuspendedPlayback::release(cx);
            }
        }
        if let Route::Archived(route) = self.history.current().clone() {
            let snapshot = navigation::PageSnapshotCache::get(key, cx);
            let route = match route {
                ArchivedRoute::Detail(visit) => {
                    let snapshot = match snapshot.as_deref() {
                        Some(navigation::PageSnapshot::Detail(snapshot)) => Some(snapshot.as_ref()),
                        _ => None,
                    };
                    delayed = from_history;
                    let detail = cx.new(|cx| {
                        DetailView::restore_with_snapshot(
                            &visit,
                            snapshot,
                            self.timer.clone(),
                            window,
                            cx,
                        )
                    });
                    self.detail_route(detail, window, cx)
                }
                ArchivedRoute::Live(room) => {
                    let snapshot = match snapshot.as_deref() {
                        Some(navigation::PageSnapshot::Live(snapshot)) => Some(snapshot.as_ref()),
                        _ => None,
                    };
                    delayed = from_history;
                    self.live_route(room, snapshot, window, cx)
                }
                ArchivedRoute::Comments(visit) => Self::comments_route(visit, None, window, cx),
                ArchivedRoute::Inactive(visit) => {
                    if let Some(page) = visit.page()
                        && let Some(home) = self.history.retained_page(page)
                    {
                        Route::List(page, home.clone())
                    } else {
                        self.restore_inactive((*visit).clone(), window, cx)
                    }
                }
            };
            self.history.replace_current(route);
        }
        if delayed {
            if let Route::Detail { view, .. } = self.history.current() {
                let focus = view.read(cx).keyboard_focus().clone();
                window.focus(&focus, cx);
            } else {
                window.focus(&self.focus, cx);
            }
            self.schedule_history_activation(window, cx);
            cx.notify();
            return;
        }
        let subpage = self.history.subpage();
        match self.history.current() {
            Route::List(page, _) => {
                let page = *page;
                if let Page::Home(tab) = page {
                    self.last_home_tab = tab;
                }
                self.enter_browse_subpage(
                    match &subpage {
                        Some(Subpage::Browse(tab)) => Some(*tab),
                        _ => None,
                    },
                    cx,
                );
                if let Some(Subpage::Search(category)) = subpage
                    && let Some(search) = self.current_search()
                {
                    search.update(cx, |search, cx| search.restore_category(category, cx));
                }
                match page {
                    Page::Home(tab) => self.enter_home_tab(tab, cx),
                    Page::Mine(MineTab::Library(Library::Offline)) => {
                        downloads::global(cx).update(cx, |queue, cx| queue.check_media(cx));
                    }
                    Page::Mine(MineTab::Blacklist) => self.refresh_local_blocks(cx),
                    Page::Mine(MineTab::Profile | MineTab::Connections) => {
                        self.refresh_mine_account(true, window, cx);
                    }
                    _ => {}
                }
                match self.current_page().map(|page| &page.content) {
                    Some(PageContent::Library { view, .. }) => {
                        view.update(cx, |list, cx| list.refresh_account(cx));
                    }
                    Some(PageContent::Favorites { view, .. }) => {
                        view.update(cx, |favorites, cx| favorites.activate(cx));
                    }
                    _ => {}
                }
                if let Page::Settings(section) = page {
                    self.activate_settings_section(section, window, cx);
                    if section == SettingsSection::Playback {
                        self.recheck_sponsor_server(cx);
                    }
                    #[cfg(any(target_os = "linux", windows))]
                    if desktop::can_register_associations() {
                        desktop::VideoAssociation::ensure_loaded(cx);
                    }
                    self.refresh_local_blocks(cx);
                }
                if let Page::Messages(tab) = page
                    && let Some(messages) = self.current_messages()
                {
                    messages.update(cx, |messages, cx| {
                        messages.activate_tab(tab, self.settings.messages, cx)
                    });
                }
                if let Some(focus) = self
                    .current_page()
                    .and_then(|state| state.resume_focus.borrow_mut().take())
                {
                    window.focus(&focus, cx);
                } else if let Some(search) = self.current_search() {
                    search.update(cx, |search, cx| search.focus(window, cx));
                } else {
                    window.focus(self.page_focus(), cx);
                }
                match subpage {
                    Some(Subpage::Mine(tab)) => self.restore_mine_subpage(tab, window, cx),
                    Some(Subpage::Space(tab)) => self.restore_space_subpage(tab, window, cx),
                    _ => {}
                }
            }
            Route::Detail { view: detail, .. } => detail.update(cx, |detail, cx| {
                detail.set_danmaku_preferences(self.settings.danmaku.clone(), None, cx);
                detail.set_related_filters(&self.settings.feed.filters);
                detail.set_media_preferences(self.settings.media.clone(), window, cx);
                detail.set_segment_preferences(&self.settings.segments, cx);
                detail.activate(window, cx);
            }),
            Route::Live { view, .. } => view.update(cx, |live, cx| {
                live.activate(self.settings.media.clone(), window, cx)
            }),
            Route::Comments { view: comments, .. } => {
                window.focus(&self.focus, cx);
                comments.update(cx, |comments, cx| comments.activate(cx));
            }
            Route::Article { view, .. } => {
                window.focus(&self.focus, cx);
                view.update(cx, |article, cx| article.activate(cx));
            }
            Route::PgcReviews(view) => {
                window.focus(&self.focus, cx);
                view.update(cx, |reviews, cx| reviews.activate(cx));
            }
            Route::Dynamics { view, .. } => {
                window.focus(&self.focus, cx);
                let target = match subpage {
                    Some(Subpage::Dynamics(tab)) => Some(tab),
                    _ => None,
                };
                view.update(cx, |dynamics, cx| dynamics.enter(target, cx));
            }
            Route::Space { view, .. } => {
                window.focus(&self.focus, cx);
                view.update(cx, |space, cx| {
                    space.activate(window, cx);
                    if let Some(Subpage::Space(tab)) = subpage {
                        space.restore_subpage(tab, window, cx);
                    }
                });
            }
            Route::Favorites { view, .. } => {
                window.focus(&self.focus, cx);
                view.update(cx, |favorites, cx| favorites.activate(cx));
            }
            Route::Archived(_) => unreachable!(),
        }
        self.remember_current_subpage(cx);
        cx.notify();
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let image_scope = ui::ImageClaimScope::for_route(self.history.current());
        ui::begin_image_cache_frame(window, self.history.current_visit_id(), image_scope, cx);
        let feed_cover_frame = match self.history.current() {
            Route::List(Page::Home(_), _) => ui::FeedCoverFrame::Home,
            Route::List(Page::Section(Destination::Search), _) => ui::FeedCoverFrame::Search,
            Route::Detail { .. } | Route::Live { .. }
                if matches!(
                    self.history.route_at_offset(-1).and_then(Route::list_page),
                    Some(Page::Home(_) | Page::Section(Destination::Search))
                ) =>
            {
                ui::FeedCoverFrame::AdjacentPlayback
            }
            _ => ui::FeedCoverFrame::Other,
        };
        ui::begin_feed_cover_frame(window, feed_cover_frame, cx);
        let viewport = f32::from(window.viewport_size().width);
        let (player_fullscreen, theater_view) = match self.history.current() {
            Route::Detail { view, .. } => {
                let detail = view.read(cx);
                (
                    detail.is_player_fullscreen(window),
                    detail
                        .is_theater(window)
                        .then(|| TheaterView::Detail(view.clone())),
                )
            }
            Route::Live { view, .. } => {
                let live = view.read(cx);
                (
                    live.is_player_fullscreen(window),
                    live.is_theater(window)
                        .then(|| TheaterView::Live(view.clone())),
                )
            }
            _ => (false, None),
        };
        let theater = theater_view.is_some();
        self.set_theater_view(theater_view, window, cx);
        self.cancel_unavailable_history_swipe(window, cx);
        let sidebar = self.sidebar_layout(!player_fullscreen && !theater, viewport, window, cx);
        let sidebar_width = sidebar.as_ref().map(|layout| layout.width);
        let width = viewport - sidebar_width.unwrap_or(0.);
        let scale = self.settings.scale();
        let chrome = if player_fullscreen {
            0.
        } else {
            navigation::chrome::TOP_HEIGHT
                + if sidebar.is_none() && !theater {
                    navigation::chrome::BOTTOM_HEIGHT
                } else {
                    0.
                }
        };
        let height = (f32::from(window.viewport_size().height) - chrome * scale).max(1.);
        let mini_player = self.mini_player([width, height], window, cx);
        let palette = self.palette(window);
        if let Route::List(Page::Settings(section), state) = self.history.current()
            && let PageContent::Settings { sections, .. } = &state.content
        {
            sections.update_layout(
                *section,
                navigation::chrome::content_width(width, scale),
                window,
                cx,
            );
        }
        window.set_rem_size(ui::BASE_REM_SIZE * scale);
        if self.appearance_observer.0 != window.window_handle() {
            self.appearance_observer = Self::observe_appearance(window, cx);
            cx.defer_in(window, |view, window, cx| view.apply_theme(window, cx));
        }

        let mine = self
            .history
            .current()
            .mine_tab()
            .map(|tab| mine::Layout::new(tab, width, scale));
        let width = mine
            .as_ref()
            .map_or(width, |layout| layout.detail_width(width));
        let titlebar = (!player_fullscreen)
            .then(|| desktop::titlebar(window, cx))
            .flatten();
        let (playback_toolbar, title_placement) = if !player_fullscreen
            && matches!(
                self.history.current(),
                Route::Detail { .. } | Route::Live { .. }
            ) {
            let (toolbar, title_placement) =
                self.toolbar(sidebar_width, titlebar.is_some(), palette, window, cx);
            (Some(toolbar), title_placement)
        } else {
            (None, PlaybackTitlePlacement::Page)
        };
        let content = match self.history.current().clone() {
            Route::List(Page::Section(Destination::Search), state) => {
                let PageContent::Search { view: search, .. } = &state.content else {
                    unreachable!()
                };
                let scroll = search.read(cx).results_scroll().cloned();
                let pane = scroll.as_ref().map(|_| self.grid_pane(width, window, cx));
                let grid = search.update(cx, |search, cx| {
                    search.set_layout(
                        width,
                        pane.map(|pane| pane.width()),
                        palette,
                        &self.settings,
                        cx,
                    )
                });
                if let (Some(pane), Some(scroll)) = (pane, scroll) {
                    self.grid_surface(pane, grid, &scroll, search.clone(), palette, window, cx)
                        .into_any_element()
                } else {
                    self.cancel_browse_resize();
                    search.clone().into_any_element()
                }
            }
            Route::List(Page::Messages(_), state) => {
                let PageContent::Messages { view: messages, .. } = &state.content else {
                    unreachable!()
                };
                messages.update(cx, |messages, cx| {
                    messages.set_layout(width, scale, palette, self.settings.messages, cx)
                });
                messages.clone().into_any_element()
            }
            Route::List(page, state) => self
                .page_view(page, &state, width, palette, window, cx)
                .into_any_element(),
            Route::Detail { view: detail, .. } => {
                detail.update(cx, |detail, cx| {
                    detail.set_layout(width, height, title_placement, palette, &self.settings, cx)
                });
                detail.into_any_element()
            }
            Route::Live { view, .. } => {
                view.update(cx, |live, cx| {
                    live.set_layout(width, height, title_placement, palette, cx)
                });
                view.into_any_element()
            }
            Route::Comments { view: comments, .. } => {
                comments.update(cx, |comments, cx| {
                    comments.set_layout(
                        width,
                        palette,
                        &self.settings.comments,
                        self.settings.interactions,
                        cx,
                    )
                });
                comments.into_any_element()
            }
            Route::Article { view, .. } => {
                view.update(cx, |article, cx| article.set_layout(width, palette, cx));
                view.into_any_element()
            }
            Route::PgcReviews(view) => {
                view.update(cx, |reviews, cx| reviews.set_palette(palette, cx));
                view.into_any_element()
            }
            Route::Dynamics { view, .. } => {
                let reading = view.read(cx).reading_resize();
                let (column_width, rails) = if let Some((page, scroll)) = reading {
                    let (width, rails) = self.reading_width_and_rails(
                        page,
                        width,
                        scroll.as_ref(),
                        palette,
                        window,
                        cx,
                    );
                    (Some(width), Some(rails))
                } else {
                    self.cancel_browse_resize();
                    (None, None)
                };
                view.update(cx, |dynamics, cx| {
                    dynamics.set_layout(width, column_width, palette, &self.settings, cx)
                });
                match rails {
                    Some(rails) => div()
                        .relative()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .size_full()
                        .child(view)
                        .child(rails)
                        .into_any_element(),
                    None => view.into_any_element(),
                }
            }
            Route::Space { view, .. } => {
                view.update(cx, |space, cx| {
                    space.set_layout(width, palette, &self.settings, cx)
                });
                view.into_any_element()
            }
            Route::Favorites { view, .. } => {
                self.favorites_surface(view, width, palette, window, cx)
            }
            Route::Archived(_) => unreachable!(),
        };
        let content = match mine {
            Some(layout) => self
                .mine_workspace(layout, content, palette, cx)
                .into_any_element(),
            None => content,
        };
        let active = self.history.destination();
        let hide_chrome = self
            .current_page()
            .is_some_and(|state| state.chrome_hidden.get());
        let bar = (!player_fullscreen
            && !theater
            && sidebar.is_none()
            && (!hide_chrome
                || !self.settings.hide_bottom_on_scroll
                || self.bottom_navigation_focus.contains_focused(window, cx)))
        .then(|| self.bottom_navigation_bar(active, palette, cx));
        let sidebar_bar = sidebar.map(|layout| self.sidebar_bar(active, layout, palette, cx));
        let toolbar = playback_toolbar.or_else(|| {
            (!player_fullscreen).then(|| {
                self.toolbar(sidebar_width, titlebar.is_some(), palette, window, cx)
                    .0
            })
        });
        let (titlebar, toolbar) = if let Some(titlebar) = titlebar {
            let titlebar = self
                .style_toolbar_titlebar(titlebar, palette, cx)
                .children(toolbar);
            (Some(titlebar), None)
        } else {
            (None, toolbar)
        };
        let view = cx.weak_entity();
        let pointer_navigation = canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                let scroll_view = view.clone();
                window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture
                        && scroll_view
                            .update(cx, |view, cx| view.capture_history_swipe(event, cx))
                            .unwrap_or(false)
                    {
                        cx.stop_propagation();
                    }
                });
                let pinch_view = view.clone();
                window.on_mouse_event(move |_: &PinchEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = pinch_view.update(cx, |view, cx| view.cancel_history_swipe(cx));
                    }
                });
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let MouseButton::Navigate(direction) = event.button else {
                        let _ = view.update(cx, |view, cx| view.cancel_history_swipe(cx));
                        return;
                    };
                    let direction = match direction {
                        NavigationDirection::Back => -1,
                        NavigationDirection::Forward => 1,
                    };
                    cx.stop_propagation();
                    let _ = view.update(cx, |view, cx| view.travel(direction, window, cx));
                });
            },
        )
        .absolute()
        .inset_0();
        let content = div()
            .id("workspace-content")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .relative()
            .when(self.keyboard_grid_route(), |content| {
                content.key_context("Grid").track_focus(&self.grid_focus)
            })
            .on_scroll(cx.listener(Self::swipe_history))
            .child(content)
            .child(self.swipe_cue.clone());
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(palette.background))
            .text_color(rgb(palette.ink))
            .text_base()
            .font_family(
                cx.global::<InterfaceFonts>()
                    .resolve(&self.settings)
                    .to_owned(),
            )
            .line_height(px(22. * self.settings.scale()))
            .key_context(self.shortcut_context())
            .track_focus(&self.focus)
            .on_drop(cx.listener(|view, paths: &ExternalPaths, window, cx| {
                if let [path] = paths.paths() {
                    view.open_local_video(path.clone(), window, cx);
                } else {
                    window.push_notification("请一次拖入一个本地视频文件", cx);
                }
            }))
            .capture_any_mouse_up(cx.listener(
                |view, event: &gpui_kit::MouseUpEvent, window, cx| {
                    if event.button == gpui_kit::MouseButton::Left {
                        view.finish_sidebar_drag(event, window, cx);
                        view.cover_press.take();
                    }
                },
            ))
            .on_mouse_up_out(
                gpui_kit::MouseButton::Left,
                cx.listener(|view, event, window, cx| {
                    view.finish_sidebar_drag(event, window, cx);
                    view.cover_press.take();
                }),
            )
            .on_mouse_move(cx.listener(|view, event, _, _| view.move_cover_press(event)))
            .on_mouse_exit(cx.listener(|view, _, window, cx| {
                view.cancel_history_swipe(cx);
                view.cover_press.take();
                view.stop_card_previews(Some(window), cx);
            }))
            .on_modifiers_changed(cx.listener(|view, event: &ModifiersChangedEvent, _, cx| {
                if event.modifiers.modified() {
                    view.cancel_history_swipe(cx);
                }
            }))
            .on_scroll(cx.listener(|view, _, window, cx| {
                view.cover_press.take();
                view.stop_card_previews(Some(window), cx);
            }))
            .on_action(cx.listener(|view, _: &Back, window, cx| view.travel(-1, window, cx)))
            .on_action(cx.listener(|view, _: &Forward, window, cx| view.travel(1, window, cx)))
            .on_action(cx.listener(|view, action: &NavigatePrimary, window, cx| {
                if let Some(destination) = action.0.destination(&view.settings.navigation) {
                    view.navigate(destination, window, cx);
                }
            }))
            .on_action(cx.listener(|view, _: &NewWindow, _, cx| view.open_window(cx)))
            .on_action(cx.listener(
                |view, action: &shortcuts::AdjustInterfaceScale, window, cx| {
                    let current = cx.global::<CurrentSettings>().0.scale;
                    let scale = action.value(current);
                    if scale != current {
                        view.edit_settings(window, cx, |settings| settings.scale = scale);
                    }
                },
            ))
            .on_action(cx.listener(|view, _: &ToggleSidebar, _, cx| view.toggle_sidebar(cx)))
            .on_action(cx.listener(|view, _: &RefreshPage, window, cx| {
                view.refresh_page(window, cx);
            }))
            .on_action(cx.listener(|view, _: &OpenCommandPalette, window, cx| {
                view.open_command_palette(window, cx);
            }))
            .on_action(cx.listener(|view, _: &ShortcutHelp, window, cx| {
                view.open_shortcut_help(window, cx);
            }))
            .on_action(
                cx.listener(|view, action: &shortcuts::CyclePlayerRegion, window, cx| {
                    view.cycle_player_region(action.0, window, cx);
                }),
            )
            .on_action(
                cx.listener(|view, action: &shortcuts::NavigateToolbar, window, cx| {
                    view.navigate_toolbar(action.0, window, cx);
                }),
            )
            .on_action(
                cx.listener(|view, action: &shortcuts::NavigateGrid, window, cx| {
                    let native_activation = action.0 == shortcuts::GridCommand::Open
                        && !view.grid_owns_focus(window, cx);
                    if native_activation
                        || !view.grid_focused(window, cx)
                        || !view.navigate_browse_grid(action.0, window, cx)
                    {
                        cx.propagate();
                    }
                }),
            )
            .on_action(cx.listener(|view, action: &OpenContentLink, window, cx| {
                view.open_content_url(action.0.as_str(), window, cx);
            }))
            .on_action(cx.listener(|view, action: &OpenSpace, window, cx| {
                view.open_space(action.0, window, cx)
            }))
            .on_action(cx.listener(|view, action: &OpenLightbox, window, cx| {
                if action.pictures.get(action.index).is_none() {
                    return;
                }
                view.close_gallery(Some(window), cx);
                match action.presentation {
                    PicturePresentation::Overlay => {
                        view.lightbox =
                            Some(cx.new(|cx| Lightbox::new(action.clone(), window, cx)));
                    }
                    PicturePresentation::Window => {
                        let opening = Lightbox::open_native(action.clone(), window, cx);
                        cx.spawn_in(window, async move |view, cx| {
                            if let Err(error) = opening.await {
                                let _ = view.update_in(cx, |_, window, cx| {
                                    window
                                        .push_notification(format!("无法打开看图器。{error}"), cx);
                                });
                            }
                        })
                        .detach();
                    }
                }
                cx.notify();
            }))
            .on_action(cx.listener(|view, _: &CloseGallery, window, cx| {
                view.close_gallery(Some(window), cx);
            }))
            .on_action(
                cx.listener(|view, activation: &CoverActivation, window, cx| {
                    view.activate_cover(activation, window, cx);
                }),
            )
            .on_action(
                cx.listener(|view, action: &gallery::VideoCardAction, window, cx| {
                    view.run_video_card_action(action, window, cx);
                }),
            )
            .on_action(cx.listener(|view, action: &ShareMessage, window, cx| {
                view.share_message(action.0.clone(), window, cx);
            }))
            .on_action(cx.listener(|view, action: &MessageUser, window, cx| {
                view.navigate(Destination::Messages, window, cx);
                if let Some(messages) = view.current_messages() {
                    messages.update(cx, |messages, cx| {
                        messages.message_user(action.0, action.1.clone(), window, cx)
                    });
                }
            }))
            .capture_action(cx.listener(|view, _: &InputEscape, window, cx| {
                if let Some(search) = view.current_search()
                    && search.update(cx, |search, cx| search.dismiss_composition(window, cx))
                {
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|view, _: &Dismiss, window, cx| view.dismiss(window, cx)))
            .on_action(cx.listener(|view, action: &OpenSettings, window, cx| {
                view.open_settings(*action, window, cx);
            }))
            .on_action(cx.listener(|view, _: &FocusSettingsSearch, window, cx| {
                view.focus_settings_search(window, cx);
            }))
            .on_action(cx.listener(|view, _: &Search, window, cx| {
                view.focus_page_search(window, cx);
            }))
            .on_action(cx.listener(|view, _: &ShowOffline, window, cx| {
                view.open_offline_queue(window, cx);
            }))
            .child(pointer_navigation)
            .children(titlebar)
            .children(toolbar)
            .child(
                div().flex().flex_1().min_h_0().children(sidebar_bar).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .relative()
                        .flex()
                        .flex_col()
                        .children(self.link_status.as_ref().map(|status| {
                            div()
                                .px_4()
                                .py_2()
                                .text_sm()
                                .text_color(rgb(palette.muted))
                                .child(status.clone())
                        }))
                        .child(content)
                        .children(mini_player),
                ),
            )
            .children(bar)
            .children(self.gallery.clone())
            .children(self.lightbox.clone())
    }
}

fn register_local_font(
    local: &dyn LocalData<Settings>,
    cx: &mut gpui_kit::App,
) -> Result<(), String> {
    let mut default = ui::theme::font_family(cx);
    let mut stored = None;
    let result = local.load_font().and_then(|font| {
        if let Some(CustomFont {
            file,
            bytes,
            family,
        }) = font
        {
            stored = Some(file);
            cx.text_system()
                .add_fonts(vec![Cow::Owned(bytes)])
                .map_err(|_| "无法加载自定义字体。".to_owned())?;
            default = family;
        }
        Ok(())
    });
    cx.set_global(InterfaceFonts::new(default, stored, cx));
    result
}

pub fn run(
    local: impl LocalData<Settings> + 'static,
    playback_backend: impl Backend + 'static,
    connect: impl FnOnce(&app_core::NetworkPrefs) -> Result<Application, String> + Send + 'static,
) {
    #[cfg(any(target_os = "linux", windows))]
    let activations = match platform::desktop::links::start() {
        Ok(platform::desktop::links::Startup::Primary(receiver)) => receiver,
        Ok(platform::desktop::links::Startup::Forwarded) => return,
        Err(error) => {
            #[cfg(windows)]
            local.record_error("无法启动 GiliGili", &error.kind().to_string());
            eprintln!("无法启动 GiliGili：{error}");
            std::process::exit(1);
        }
    };
    let local: Arc<dyn LocalData<Settings>> = Arc::new(local);
    diagnostics::install_panic_hook(local.clone());
    let reset_error = local.run_pending_reset().err().map(|error| {
        local.record_error("应用数据重置未完成", &error);
        format!("应用数据重置未完成。{error}")
    });
    let prepare = {
        let local = local.clone();
        move || {
            let (mut settings, settings_error) = match local.load_settings() {
                Ok(mut settings) => {
                    settings.normalize();
                    (settings, reset_error)
                }
                Err(error) => {
                    local.record_error("无法读取设置", &error.kind().to_string());
                    (
                        Settings {
                            watch_sync_enabled: Some(false),
                            ..Settings::default()
                        },
                        Some(format!("无法读取设置：{error}")),
                    )
                }
            };
            let api = connect(&settings.network)?;
            if settings.watch_sync_enabled.is_none() {
                let accounts = api.accounts().and_then(|store| store.accounts());
                if accounts
                    .as_ref()
                    .map_or(true, |accounts| !accounts.is_empty())
                {
                    settings.watch_sync_enabled = Some(false);
                    if settings_error.is_none()
                        && accounts.is_ok()
                        && let Err(error) = local.save_settings(&settings)
                    {
                        local.record_error("无法保存观看同步设置", &error.kind().to_string());
                    }
                }
            }
            let history = LocalHistory::open(&api, local.as_ref());
            Ok((settings, settings_error, api, history))
        }
    };
    #[cfg(target_os = "linux")]
    let (app, prepare) = {
        let (platform, prepare) = gpui_platform_linux::current_platform_with_startup(false, || {
            std::thread::spawn(prepare)
        });
        (gpui_kit::Application::with_platform(platform), prepare)
    };
    #[cfg(not(target_os = "linux"))]
    let (app, prepare) = (gpui_kit::application(), std::thread::spawn(prepare));
    let app = app
        .with_assets(ui::icons::Icons)
        .with_quit_mode(QuitMode::Explicit);
    app.on_reopen(desktop::Desktop::show);
    #[cfg(target_os = "macos")]
    let activations = {
        use platform::desktop::links::Activation;

        let (sender, receiver) = async_channel::unbounded();
        if let Some(activation) = std::env::args_os()
            .nth(1)
            .and_then(|arg| Activation::from_url(arg.to_str()?))
        {
            let _ = sender.try_send(activation);
        }
        app.on_open_urls(move |urls| {
            for activation in urls.iter().filter_map(|url| Activation::from_url(url)) {
                let _ = sender.try_send(activation);
            }
        });
        receiver
    };
    app.run(move |cx| {
        gpui_kit::init(cx);
        ui::icons::install(cx);
        let (settings, mut settings_error, api, history) = prepare
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            .unwrap_or_else(|error: String| {
                local.record_error("无法初始化网络", &error);
                eprintln!("无法初始化网络。{error}");
                std::process::exit(1);
            });
        if let Err(error) = register_local_font(local.as_ref(), cx) {
            local.record_error("自定义字体加载失败", &error);
            settings_error.get_or_insert(error);
        }
        cx.set_global(history);
        cx.set_global(Services {
            application: api,
            local_data: local.clone(),
            playback_backend: Arc::new(playback_backend),
        });
        media_session::init(&settings.media, cx);
        let incognito = Incognito::from_settings(&settings);
        application(cx)
            .catalog()
            .set_persist_enabled(!incognito.is_enabled());
        application(cx)
            .snapshots()
            .set_persist_enabled(!incognito.is_enabled());
        cx.set_global(incognito);
        SuspendedPlayback::init(cx);
        let offline_root = downloads::cache_path(settings.offline_cache_path.as_ref(), cx);
        ui::theme::reduce_motion(settings.reduce_motion, cx);
        let window_prefs = settings.window;
        sponsor::init(&settings.segments, cx);
        cx.set_global(CurrentSettings(settings));
        watch_sync::init(cx);
        downloads::init(offline_root, cx);
        cx.set_global(settings_view::AppUpdate::default());
        desktop::shell::init(cx);
        #[cfg(target_os = "macos")]
        desktop::app_menu::init(cx);
        let startup = MainView::prepare(cx);
        let opening = desktop::Desktop::open(cx, window_prefs, move |window, cx| {
            cx.new(|cx| MainView::new(startup, settings_error, true, window, cx))
        });
        shortcuts::bind_application_keys(cx);
        ui::player::input::bind_fullscreen_tabs(cx);
        gallery::bind_lightbox_keys(cx);
        cx.spawn(async move |cx| {
            if let Err(error) = opening.await {
                local.record_error("无法打开主窗口", &error.to_string());
                eprintln!("Could not open the {APP_NAME} window: {error:#}");
                std::process::exit(1);
            }
            cx.update(|cx| {
                desktop::Desktop::listen(activations, cx);
                cx.activate(true);
            });
        })
        .detach();
    });
}
