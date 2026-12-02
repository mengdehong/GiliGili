use media_core::playlist::Playlist;
mod account_view;
mod article_view;
mod comments;
mod content;
mod desktop;
mod detail;
mod diagnostics;
mod download_panel;
mod downloads;
mod dynamics_view;
mod favorites_view;
mod gallery;
mod incognito;
mod library_view;
mod live_browse;
mod live_view;
mod media_session;
mod messages_view;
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
mod ui;
mod volume_control;
mod webview;

use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    num::NonZeroU64,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use gpui_kit::{
    AnyWindowHandle, Context, Div, Entity, FocusHandle, FontWeight, Global, PathPromptOptions,
    QuitMode, ScrollHandle, Subscription, Task, Window, WindowVisibility, actions,
    assets::{AllAssets, IconName},
    base::input::{InputEvent, InputState},
    component::{
        Disableable, Selectable, Sizable, Size, Theme, ThemeMode,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    px, rgb,
};

use app_core::history::History as HistoryRepository;
use app_core::{
    Application, Episode, VideoCard,
    article::ArticleSource,
    comments::Source as CommentSource,
    dynamics::DynamicId,
    favorites::SubscriptionId,
    links::{CommentAnchor, FavoriteFolderLink, LinkTarget, SpaceLink, VideoId, VideoLink},
    messages::ShareCard,
    offline::Key,
    pgc::{Season, SeasonLink},
};
use article_view::{ArticleEvent, ArticleView, OpenArticleLink};
use comments::CommentsView;
use content::HomeFeeds;
use detail::{DanmakuPreferences, DetailView, OpenRelated, SearchText, SeasonEvent};
use dynamics_view::{DynamicsEvent, DynamicsView, Screen as DynamicsScreen};
use gallery::{CloseGallery, CoverActivation, CoverPress, Gallery, OpenGallery};
use incognito::{Incognito, IncognitoHint};
use live_view::LiveView;
use messages_view::{MessageEvent, MessagesView};
use navigation::{Destination, History, HomeTab, Page, Route};
use offline_view::CachePage;
use pgc_browse::{BrowseKind, PgcBrowse};
use pgc_reviews::PgcReviews;
pub use preferences::Settings;
use preferences::media::MediaChange;
use preferences::{Appearance, NavigationLayout, NavigationPrefs};
use search_view::{OpenContent, SearchView};
use space_view::{SpaceEvent, SpaceView};
use ui::Palette;

use app_core::backup::LocalData;
use media_core::playback::Backend;
use platform::{APP_NAME, web_login};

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

actions!(
    giligili,
    [
        Quit,
        Back,
        Forward,
        Dismiss,
        Search,
        ShowOffline,
        RefreshRecommendations,
        NewWindow
    ]
);

#[derive(gpui_kit::Action, Clone, PartialEq)]
#[action(no_json)]
struct OpenSpace(SpaceLink);

#[derive(gpui_kit::Action, Clone, PartialEq)]
#[action(no_json)]
pub(crate) struct ShareMessage(pub(crate) ShareCard);

#[derive(gpui_kit::Action, Clone, PartialEq)]
#[action(no_json)]
pub(crate) struct MessageUser(pub(crate) NonZeroU64, pub(crate) String);

#[derive(Clone)]
pub(crate) enum PlaybackLink {
    Live(NonZeroU64),
    Season(SeasonLink, Option<Duration>),
}

impl PlaybackLink {
    fn from_url(url: &url::Url) -> Option<Self> {
        live_view::room_from_url(url).map(Self::Live).or_else(|| {
            SeasonLink::from_url(url)
                .map(|link| Self::Season(link, VideoLink::playback_offset(url)))
        })
    }
}

struct LocalHistory(Result<Box<dyn HistoryRepository>, String>);

impl Global for LocalHistory {}

struct CurrentSettings(Settings);

impl Global for CurrentSettings {}

struct LocalFont(String);

impl Global for LocalFont {}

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
}

pub(crate) struct PageState {
    scroll: ScrollHandle,
    chrome_hidden: Cell<bool>,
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
    Settings {
        input: Entity<InputState>,
        _events: Subscription,
    },
    Plain,
}

impl PageState {
    fn reset_scroll(&self) {
        self.scroll.set_offset(Default::default());
        self.chrome_hidden.set(false);
    }
}

struct MainView {
    focus: FocusHandle,
    gallery: Option<Entity<Gallery>>,
    cover_press: Option<CoverPress>,
    account_window: Option<AnyWindowHandle>,
    history: History,
    last_home_tab: HomeTab,
    home_feeds: HomeFeeds,
    messages: Entity<MessagesView>,
    shortcut_editor: settings_view::ShortcutEditor,
    data_settings: settings_view::DataSettings,
    maintenance: settings_view::MaintenanceSettings,
    live_input: Entity<InputState>,
    live_input_invalid: bool,
    season_request: Option<Task<()>>,
    playback_link_status: Option<String>,
    local_file_prompt: Option<Task<()>>,
    favorite_picker: settings_view::FavoritePicker,
    blacklist: settings_view::BlacklistSettings,
    comment_keywords: Entity<InputState>,
    dynamic_keywords: Entity<InputState>,
    feed_settings: settings_view::FeedSettings,
    segment_settings: settings_view::SegmentSettings,
    timer: Entity<shutdown::Timer>,
    settings: Settings,
    incognito_hint: Option<IncognitoHint>,
    launch_navigation: NavigationPrefs,
    settings_error: Option<String>,
    appearance_observer: (AnyWindowHandle, Subscription),
    window_events: Option<[Subscription; 3]>,
    _shared_settings: Subscription,
    _message_events: Subscription,
    _account_events: Subscription,
    _live_input_events: Subscription,
    _shutdown_events: Subscription,
    _quit: Subscription,
}

impl MainView {
    fn new(
        settings_error: Option<String>,
        primary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = cx.global::<CurrentSettings>().0.clone();
        let shared_settings = cx.observe_global::<CurrentSettings>(|view, cx| {
            view.settings = cx.global::<CurrentSettings>().0.clone();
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
        let mut keyword_input = |words: &[String]| {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx).placeholder("关键词，用逗号分隔");
                input.set_value(words.join("，"), window, cx);
                input
            })
        };
        let comment_keywords = keyword_input(&settings.comments.keywords);
        let dynamic_keywords = keyword_input(&settings.dynamics.keywords);
        let data_settings = settings_view::DataSettings::new(&settings.webdav, window, cx);
        let maintenance = settings_view::MaintenanceSettings::new(&settings, window, cx);
        let segment_settings = settings_view::SegmentSettings::new(&settings.segments, window, cx);
        let feed_settings = settings_view::FeedSettings::new(&settings.feed.filters, window, cx);
        let blacklist = settings_view::BlacklistSettings::new(window, cx);
        let messages = cx.new(|cx| MessagesView::new(settings.messages, primary, cx));
        let message_events = cx.subscribe(&messages, |_, _, event: &MessageEvent, cx| {
            if matches!(event, MessageEvent::UnreadChanged) {
                cx.notify();
            }
        });
        let account_events =
            cx.observe_global_in::<account_view::AccountChanges>(window, |view, window, cx| {
                view.home_accounts_changed(cx);
                view.refresh_blacklist_account(window, cx);
                view.refresh_incognito_hint(cx);
                view.refresh_pgc_account(cx);
                view.refresh_live_browse_account(cx);
                view.messages.update(cx, |messages, cx| {
                    messages.account_changed(false, window, cx)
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
                    search.update(cx, |search, cx| search.refresh_account(window, cx));
                }
                match view.history.current() {
                    Route::Library { view, .. } => {
                        view.update(cx, |list, cx| list.refresh_account(cx))
                    }
                    Route::Favorites { view, .. } => view.update(cx, |favorites, cx| {
                        favorites.refresh_account(cx);
                    }),
                    Route::Comments(view) => view.update(cx, |comments, cx| comments.activate(cx)),
                    Route::Detail { view, .. } => {
                        view.update(cx, |detail, cx| detail.video_account_changed(cx))
                    }
                    Route::Live { view, .. } => {
                        view.update(cx, |live, cx| live.accounts_changed(window, cx))
                    }
                    Route::PgcReviews(view) => view.update(cx, |reviews, cx| reviews.activate(cx)),
                    Route::Dynamics { view, .. } => {
                        view.update(cx, |dynamics, cx| dynamics.account_changed(cx))
                    }
                    Route::Article { view, .. } => {
                        view.update(cx, |article, cx| article.account_changed(cx))
                    }
                    _ => {}
                }
            });
        let quit = cx.on_app_quit(|view, cx| {
            view.close_gallery(None, cx);
            view.stop_playback(None, cx);
            playback_backend(cx).wait_for_stopped_players();
            async {}
        });
        let last_home_tab = settings.navigation.first_home_tab();
        let initial_page = if settings.navigation.startup == Destination::Home {
            Page::Home(last_home_tab)
        } else {
            Page::Section(settings.navigation.startup)
        };
        let initial_route = if initial_page == Page::Section(Destination::Dynamics) {
            Self::dynamics_route(DynamicsScreen::Feed, window, cx)
        } else {
            Self::list_route(initial_page, &settings, window, cx)
        };
        let mut view = Self {
            focus,
            gallery: None,
            cover_press: None,
            account_window: None,
            history: History::new(initial_route),
            last_home_tab,
            home_feeds: HomeFeeds::default(),
            messages,
            shortcut_editor: Default::default(),
            data_settings,
            maintenance,
            live_input,
            live_input_invalid: false,
            season_request: None,
            playback_link_status: None,
            local_file_prompt: None,
            favorite_picker: settings_view::FavoritePicker::default(),
            blacklist,
            comment_keywords,
            dynamic_keywords,
            feed_settings,
            segment_settings,
            timer,
            incognito_hint: None,
            launch_navigation: settings.navigation.clone(),
            settings,
            settings_error,
            appearance_observer: Self::observe_appearance(window, cx),
            window_events: None,
            _shared_settings: shared_settings,
            _message_events: message_events,
            _account_events: account_events,
            _live_input_events: live_input_events,
            _shutdown_events: shutdown_events,
            _quit: quit,
        };
        view.apply_theme(window, cx);
        view.show_current(window, cx);
        if primary && view.settings.updates.check_at_startup {
            view.check_for_updates(true, window, cx);
        }
        view
    }

    fn observe_appearance(
        window: &mut Window,
        cx: &Context<Self>,
    ) -> (AnyWindowHandle, Subscription) {
        let observer = cx.observe_window_appearance(window, |view, window, cx| {
            if view.settings.appearance == Appearance::System {
                view.apply_theme(window, cx);
            }
        });
        (window.window_handle(), observer)
    }

    fn apply_theme(&self, window: &Window, cx: &mut Context<Self>) {
        let mode = self.settings.appearance.mode(window);
        if Theme::global(cx).mode != mode {
            Theme::change(mode, None, cx);
        }
        if let Some(font) = cx.try_global::<LocalFont>()
            && Theme::global(cx).font_family.as_str() != font.0
        {
            let family = font.0.clone();
            Theme::update(cx, |theme| theme.font_family = family.into());
        }
        cx.notify();
    }

    fn palette(&self, window: &Window) -> Palette {
        match self.settings.appearance.mode(window) {
            ThemeMode::Light => Palette::LIGHT,
            ThemeMode::Dark if self.settings.appearance == Appearance::Black => Palette::BLACK,
            ThemeMode::Dark => Palette::DARK,
        }
    }

    fn edit_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Settings),
    ) {
        if settings_view::DataSettings::busy(cx) {
            self.settings_error = Some("应用数据操作正在进行，请稍候。".into());
            cx.notify();
            return;
        }
        let mut next = cx.global::<CurrentSettings>().0.clone();
        edit(&mut next);
        next.normalize();
        match local_data(cx).save_settings(&next) {
            Ok(()) => {
                let appearance_changed = self.settings.appearance != next.appearance;
                Self::publish_settings(next.clone(), cx);
                self.settings = next;
                self.settings_error = None;
                if appearance_changed {
                    self.apply_theme(window, cx);
                }
            }
            Err(error) => {
                local_data(cx).record_error("无法保存设置", &error.kind().to_string());
                self.settings_error = Some(format!("无法保存设置：{error}"));
            }
        }
        cx.notify();
    }

    fn publish_settings(next: Settings, cx: &mut gpui_kit::App) {
        let current = &cx.global::<CurrentSettings>().0;
        let minimize_changed = current.window.minimize_on_close != next.window.minimize_on_close;
        let cache_path_changed = current.offline_cache_path != next.offline_cache_path;
        let window_audio_changed = current.media.window_audio != next.media.window_audio;
        let cache_limit_changed = current.network.cache_max_bytes != next.network.cache_max_bytes;
        let application_keys_changed = next.shortcuts.application_changed(&current.shortcuts);
        if minimize_changed {
            desktop::Desktop::set_minimize_on_close(next.window.minimize_on_close, cx);
        }
        if cache_path_changed {
            let root = downloads::cache_path(next.offline_cache_path.as_ref(), cx);
            downloads::global(cx).update(cx, |queue, cx| queue.set_root(root, cx));
        }
        if window_audio_changed {
            media_session::set_window_audio(next.media.window_audio, cx);
        }
        if cache_limit_changed {
            crate::application(cx)
                .catalog()
                .set_cache_max_bytes(next.network.cache_max_bytes);
        }
        cx.global_mut::<CurrentSettings>().0 = next;
        if application_keys_changed {
            shortcuts::bind_application_keys(cx);
        }
    }

    fn reload_restored_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = cx.global::<CurrentSettings>().0.clone();
        self.settings_error = None;
        let settings = &self.settings;
        self.data_settings.sync(&settings.webdav, window, cx);
        self.maintenance = settings_view::MaintenanceSettings::new(settings, window, cx);
        self.segment_settings = settings_view::SegmentSettings::new(&settings.segments, window, cx);
        self.feed_settings = settings_view::FeedSettings::new(&settings.feed.filters, window, cx);
        self.comment_keywords.update(cx, |input, cx| {
            input.set_value(settings.comments.keywords.join("，"), window, cx);
        });
        self.dynamic_keywords.update(cx, |input, cx| {
            input.set_value(settings.dynamics.keywords.join("，"), window, cx);
        });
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
        if let Err(error) = desktop::open_browser(cx) {
            self.playback_link_status = Some(format!("无法打开新窗口。{error}"));
            cx.notify();
        }
    }

    fn navigate(&mut self, destination: Destination, window: &mut Window, cx: &mut Context<Self>) {
        let page = if destination == Destination::Home {
            Page::Home(self.last_home_tab)
        } else {
            Page::Section(destination)
        };
        self.open_page(page, window, cx);
    }

    fn open_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if page == Page::Section(Destination::Dynamics) {
            self.open_dynamics(DynamicsScreen::Feed, window, cx);
            return;
        }
        if matches!(self.history.current(), Route::List(current, _) if *current == page) {
            return;
        }
        self.leave_current(window, cx);
        self.history
            .push(Self::list_route(page, &self.settings, window, cx));
        self.show_current(window, cx);
    }

    fn list_route(
        page: Page,
        settings: &Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Route {
        let scroll = ScrollHandle::new();
        let content = match page {
            Page::Home(tab) if tab.has_feed() => {
                PageContent::HomeFeed(RefCell::new(content::HomeFeed::new(settings.feed.source)))
            }
            Page::Home(HomeTab::Anime | HomeTab::Film) | Page::Section(Destination::Anime) => {
                PageContent::Pgc(RefCell::default())
            }
            Page::Home(HomeTab::Live) | Page::Section(Destination::Live) => {
                PageContent::Live(RefCell::new(live_browse::LiveBrowse::new(cx)))
            }
            Page::Section(Destination::Search) => {
                let search = cx.new(|cx| SearchView::new(window, cx));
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
                                playlist,
                                anchor,
                                play_now,
                            } => {
                                view.open_detail(
                                    link.clone(),
                                    None,
                                    playlist.clone(),
                                    *anchor,
                                    *play_now,
                                    window,
                                    cx,
                                );
                            }
                            OpenContent::Page(url) => {
                                view.open_link_target(&LinkTarget::Page(url.clone()), window, cx)
                            }
                            OpenContent::CancelPendingPlayback => {
                                view.season_request.take();
                                if view.playback_link_status.take().is_some() {
                                    cx.notify();
                                }
                            }
                        }
                    },
                );
                PageContent::Search {
                    view: search,
                    _events: events,
                }
            }
            Page::Section(Destination::Messages) => {
                let messages = cx.new(|cx| MessagesView::new(settings.messages, false, cx));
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
                        MessageEvent::SignIn => {
                            account_view::open_or_focus(&mut view.account_window, cx)
                        }
                        MessageEvent::Open(url) => view.open_content_url(url, window, cx),
                        MessageEvent::Preferences(prefs) => {
                            view.edit_settings(window, cx, |settings| settings.messages = *prefs);
                            messages.update(cx, |messages, cx| {
                                messages.set_feedback(view.settings_error.clone(), cx)
                            });
                        }
                    },
                );
                PageContent::Messages {
                    view: messages,
                    _events: events,
                }
            }
            Page::Section(Destination::Settings) => {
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
                    _events: events,
                }
            }
            Page::Offline => PageContent::Offline(CachePage::new(window, cx)),
            _ => PageContent::Plain,
        };
        Route::List(
            page,
            Rc::new(PageState {
                scroll,
                chrome_hidden: Cell::default(),
                content,
            }),
        )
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

    fn open_article(
        &mut self,
        source: ArticleSource,
        anchor: Option<CommentAnchor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_current(window, cx);
        let article = cx.new(|cx| ArticleView::new(source, anchor, cx));
        let events = cx.subscribe_in(&article, window, |view, article, event: &ArticleEvent, window, cx| {
            if !matches!(view.history.current(), Route::Article { view: current, .. } if current == article) {
                return;
            }
            match event {
                ArticleEvent::Comments(content, url) => {
                    view.leave_current(window, cx);
                    let comments = cx.new(|cx| CommentsView::page_with_content(content.clone(), url.clone(), window, cx));
                    view.history.push(Route::Comments(comments));
                    view.show_current(window, cx);
                }
                ArticleEvent::Dynamic(id) => view.open_dynamics(DynamicsScreen::Post(*id), window, cx),
                ArticleEvent::SignIn => account_view::open_or_focus(&mut view.account_window, cx),
            }
        });
        self.history.push(Route::Article {
            view: article,
            _events: Rc::new(events),
        });
        self.show_current(window, cx);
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
            self.open_dynamics(DynamicsScreen::Post(DynamicId(id)), window, cx);
            return;
        }
        self.leave_current(window, cx);
        let page = cx.new(|cx| CommentsView::page(source, url, window, cx));
        self.history.push(Route::Comments(page));
        self.show_current(window, cx);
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
        self.leave_current(window, cx);
        self.history.push(Self::dynamics_route(screen, window, cx));
        self.show_current(window, cx);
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
                DynamicsEvent::SignIn => account_view::open_or_focus(&mut view.account_window, cx),
                DynamicsEvent::User(uid) => view.open_space(SpaceLink::home(*uid), window, cx),
                DynamicsEvent::Link(url) => view.open_content_url(url.as_str(), window, cx),
                DynamicsEvent::Share(card) => view.share_message(card.clone(), window, cx),
                DynamicsEvent::Comments(content, url) => {
                    view.leave_current(window, cx);
                    let comments = cx.new(|cx| CommentsView::page_with_content(content.clone(), url.clone(), window, cx));
                    view.history.push(Route::Comments(comments));
                    view.show_current(window, cx);
                }
            }
        });
        Route::Dynamics {
            view: dynamics,
            _events: Rc::new(events),
        }
    }

    fn share_message(&mut self, card: ShareCard, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate(Destination::Messages, window, cx);
        if let Some(messages) = self.current_messages() {
            messages.update(cx, |messages, cx| messages.share(card, window, cx));
        }
    }

    fn open_own_space(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(uid) = crate::application(cx)
            .space_client()
            .ok()
            .and_then(|client| client.uid())
        {
            self.open_space(SpaceLink::home(uid), window, cx);
        } else {
            account_view::open_or_focus(&mut self.account_window, cx);
        }
    }

    fn open_content_url(&mut self, address: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(target) = LinkTarget::parse(address) {
            self.open_link_target(&target, window, cx);
        } else {
            self.open_web_page(address, window, cx);
        }
    }

    fn open_link_target(
        &mut self,
        target: &LinkTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            LinkTarget::Video(link) => {
                self.open_detail(link.clone(), None, None, None, false, window, cx)
            }
            LinkTarget::VideoComment(link, anchor) => {
                self.open_detail(link.clone(), None, None, Some(*anchor), false, window, cx)
            }
            LinkTarget::Page(url) => {
                if let Some(link) = PlaybackLink::from_url(url) {
                    self.open_playback_link(link, None, window, cx);
                } else if let Some(FavoriteFolderLink(id)) = FavoriteFolderLink::from_url(url) {
                    self.open_favorites(
                        favorites_view::Location::Detail {
                            id: SubscriptionId::Folder(id),
                            title: "收藏夹".into(),
                            origin: favorites_view::DetailOrigin::Folder,
                        },
                        window,
                        cx,
                    );
                } else if let Some(space) = SpaceLink::from_url(url) {
                    self.open_space(space, window, cx);
                } else if let Some(source) = ArticleSource::from_url(url) {
                    self.open_article(source, CommentAnchor::parse(url), window, cx);
                } else if let Some(source) = CommentSource::from_url(url) {
                    self.open_comments(source, url.clone(), window, cx);
                } else {
                    self.open_web_page(url.as_str(), window, cx);
                }
            }
            LinkTarget::Short(url) => self.open_web_page(url.as_str(), window, cx),
        }
    }

    fn open_web_page(&self, address: &str, window: &Window, cx: &gpui_kit::App) {
        if let Some(address) = webview::WebAddress::parse(address) {
            self.settings.browser.open(&address, window, cx);
        }
    }

    fn open_space(&mut self, link: SpaceLink, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.history.current(), Route::Space { view, .. } if view.read(cx).link() == link)
        {
            return;
        }
        self.leave_current(window, cx);
        let space = cx.new(|cx| SpaceView::new(link, window, cx));
        let events = cx.subscribe_in(&space, window, |view, space, event: &SpaceEvent, window, cx| {
            if !matches!(view.history.current(), Route::Space { view: active, .. } if active == space) {
                return;
            }
            match event {
                SpaceEvent::SignIn => account_view::open_or_focus(&mut view.account_window, cx),
                SpaceEvent::Profile(uid) => view.open_space(SpaceLink::home(*uid), window, cx),
                SpaceEvent::Content(target) => view.open_link_target(target, window, cx),
                SpaceEvent::Favorites(location) => view.open_favorites(location.clone(), window, cx),
            }
        });
        self.history.push(Route::Space {
            view: space,
            _events: Rc::new(events),
        });
        self.show_current(window, cx);
    }

    fn open_detail(
        &mut self,
        link: VideoLink,
        card: Option<VideoCard>,
        playlist: Option<Playlist<Episode>>,
        anchor: Option<CommentAnchor>,
        play_now: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_current(window, cx);
        let detail = cx.new(|cx| {
            let mut detail = DetailView::new(
                link,
                card,
                playlist,
                anchor,
                play_now,
                self.timer.clone(),
                window,
                cx,
            );
            detail.set_danmaku_preferences(self.settings.danmaku.clone(), None, cx);
            detail
        });
        self.push_detail(detail, window, cx);
    }

    fn open_season(
        &mut self,
        season: Season,
        start: Option<Duration>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !season
            .selected
            .is_some_and(|(section, index)| season.sections[section].episodes[index].bvid.is_some())
        {
            self.playback_link_status = Some(format!("{} 暂无可播放分集。", season.title));
            cx.notify();
            return;
        }
        self.leave_current(window, cx);
        let detail = cx.new(|cx| {
            let mut detail = DetailView::season(season, start, self.timer.clone(), window, cx);
            detail.set_danmaku_preferences(self.settings.danmaku.clone(), None, cx);
            detail
        });
        self.push_detail(detail, window, cx);
    }

    fn open_pgc_url(&mut self, url: &url::Url, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(link @ PlaybackLink::Season(..)) = PlaybackLink::from_url(url) {
            self.open_playback_link(link, None, window, cx);
        }
    }

    fn open_playback_link(
        &mut self,
        link: PlaybackLink,
        start: Option<Duration>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (source, offset) = match link {
            PlaybackLink::Live(room) => {
                self.open_live(room, window, cx);
                return;
            }
            PlaybackLink::Season(source, offset) => (source, offset),
        };
        let name = if source.is_course() {
            "课堂"
        } else {
            "作品"
        };
        self.playback_link_status = Some(format!("正在打开{name}…"));
        let api = crate::application(cx);
        self.season_request = Some(cx.spawn_in(window, async move |view, cx| {
            let season = cx
                .background_executor()
                .spawn(async move {
                    let account = api.playback_account()?;
                    api.seasons().season(source, account.cookie.as_ref())
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.season_request.take();
                match season {
                    Ok(season) => view.open_season(season, start.or(offset), window, cx),
                    Err(error) => {
                        view.playback_link_status = Some(format!("无法打开{name}。{error}"));
                        cx.notify();
                    }
                }
            });
        }));
        cx.notify();
    }

    fn open_live(&mut self, room: NonZeroU64, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_current(window, cx);
        let live = cx.new(|cx| {
            LiveView::new(
                room,
                self.settings.media.clone(),
                self.timer.clone(),
                window,
                cx,
            )
        });
        let volume = cx.subscribe_in(&live, window, |view, live, change: &MediaChange, window, cx| {
            if matches!(view.history.current(), Route::Live { view: active, .. } if active == live) {
                view.edit_settings(window, cx, |settings| change.apply(&mut settings.media));
            }
        });
        self.history.push(Route::Live {
            view: live,
            _volume: Rc::new(volume),
        });
        self.show_current(window, cx);
    }

    fn open_local_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.local_file_prompt.is_some() {
            return;
        }
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("打开本地视频".into()),
        });
        self.local_file_prompt = Some(cx.spawn_in(window, async move |view, cx| {
            let result = match prompt.await {
                Ok(Ok(paths)) => Ok(paths.and_then(|paths| paths.into_iter().next())),
                Ok(Err(error)) => Err(format!("无法打开文件选择器。{error}")),
                Err(_) => Err("文件选择器已关闭。".into()),
            };
            let _ = view.update_in(cx, |view, window, cx| {
                view.local_file_prompt = None;
                match result {
                    Ok(Some(path)) => {
                        view.leave_current(window, cx);
                        let detail =
                            cx.new(|cx| DetailView::local(path, view.timer.clone(), window, cx));
                        view.push_detail(detail, window, cx);
                    }
                    Ok(None) => {}
                    Err(error) => view.playback_link_status = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn open_cached(
        &mut self,
        key: Key,
        entries: Vec<Key>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = entries.iter().position(|entry| entry == &key) else {
            return;
        };
        let Some(playlist) = Playlist::new(entries, index, media_core::playlist::Order::Forward)
        else {
            return;
        };
        self.leave_current(window, cx);
        let detail = cx.new(|cx| {
            let mut detail = DetailView::offline(playlist, self.timer.clone(), window, cx);
            detail.set_danmaku_preferences(self.settings.danmaku.clone(), None, cx);
            detail
        });
        self.push_detail(detail, window, cx);
    }

    fn push_detail(
        &mut self,
        detail: Entity<DetailView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        detail.update(cx, |detail, cx| {
            detail.set_related_filters(&self.settings.feed.filters);
            detail.set_media_preferences(self.settings.media.clone(), window, cx);
            detail.set_segment_preferences(&self.settings.segments, cx);
        });
        let media = cx.subscribe_in(&detail, window, |view, detail, change: &MediaChange, window, cx| {
            if matches!(view.history.current(), Route::Detail { view: active, .. } if active == detail) {
                view.edit_settings(window, cx, |settings| change.apply(&mut settings.media));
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
                    view.edit_settings(window, cx, |settings| settings.danmaku = event.0.clone());
                    detail.update(cx, |detail, cx| {
                        detail.set_danmaku_preferences(view.settings.danmaku.clone(), view.settings_error.clone(), cx);
                    });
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
                    view.open_detail(link, Some(card), None, None, event.play_now, window, cx);
                }
            },
        );
        let season_event = cx.subscribe_in(&detail, window, |view, detail, event: &SeasonEvent, window, cx| {
            if matches!(event, SeasonEvent::FollowChanged) {
                view.refresh_pgc_account(cx);
            }
            if !matches!(view.history.current(), Route::Detail { view: current, .. } if current == detail) {
                return;
            }
            match event {
                SeasonEvent::Open(link) => view.open_playback_link(PlaybackLink::Season(*link, None), None, window, cx),
                SeasonEvent::Reviews { media, title } => {
                    view.leave_current(window, cx);
                    let reviews = cx.new(|cx| PgcReviews::new(*media, title.clone(), window, cx));
                    view.history.push(Route::PgcReviews(reviews));
                    view.show_current(window, cx);
                }
                SeasonEvent::SignIn => account_view::open_or_focus(&mut view.account_window, cx),
                SeasonEvent::FollowChanged => {}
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
        self.history.push(Route::Detail {
            view: detail,
            _subscriptions: Rc::new([
                search_text,
                danmaku_preferences,
                related,
                media,
                season_event,
            ]),
        });
        cx.notify();
    }

    fn leave_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cover_press.take();
        self.close_gallery(Some(window), cx);
        if let Route::Article { view, .. } = self.history.current() {
            view.update(cx, |article, _| article.deactivate());
        }
        self.season_request.take();
        self.playback_link_status = None;
        self.timer.update(cx, |timer, cx| timer.finish_waiting(cx));
        self.stop_playback(Some(window), cx);
        if window.is_fullscreen()
            && matches!(
                self.history.current(),
                Route::Detail { .. } | Route::Live { .. }
            )
        {
            window.toggle_fullscreen();
        }
        if let Some(search) = self.current_search() {
            search.update(cx, |search, _| search.cancel_link_request());
        }
    }

    fn stop_playback(&self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        match self.history.current() {
            Route::Detail { view, .. } => view.update(cx, |view, cx| view.stop(window, cx)),
            Route::Live { view, .. } => view.update(cx, |view, cx| view.stop(window, cx)),
            _ => {}
        }
    }

    fn close_gallery(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) -> bool {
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
            && let Route::Detail { view, .. } = self.history.current()
            && view.read(cx).playing_vod()
        {
            timer.update(cx, |timer, cx| timer.wait_for_end(event.action, cx));
            return;
        }
        match event.action {
            shutdown::Action::Quit => cx.defer(|cx| cx.quit()),
            shutdown::Action::Pause => match self.history.current() {
                Route::Detail { view, .. } => view.update(cx, |view, cx| view.pause_for_timer(cx)),
                Route::Live { view, .. } => view.update(cx, |view, cx| view.pause_for_timer(cx)),
                _ => {}
            },
        }
    }

    pub(crate) fn prepare_window_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_current(window, cx);
    }

    pub(crate) fn attach_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.window_events = Some([
            cx.observe_global_in::<settings_view::DataRestored>(window, |view, window, cx| {
                let restored = *cx.global::<settings_view::DataRestored>();
                if restored.settings {
                    view.reload_restored_settings(window, cx);
                }
                if restored.accounts {
                    if let Some(handle) = view.account_window.take() {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                    view.favorite_picker = Default::default();
                }
                view.refresh_local_blocks(cx);
                cx.notify();
            }),
            cx.observe_window_visibility(window, |view, visibility, _, cx| {
                view.visibility_changed(visibility, cx);
            }),
            cx.observe_window_activation(window, |view, window, cx| {
                if !window.is_window_active() {
                    return;
                }
                match view.history.current() {
                    Route::Detail { view, .. } => {
                        view.update(cx, |player, cx| player.focus_player(window, cx))
                    }
                    Route::Live { view, .. } => {
                        view.update(cx, |player, cx| player.focus_player(window, cx))
                    }
                    _ => {}
                }
            }),
        ]);
    }

    pub(crate) fn visibility_changed(&self, visibility: WindowVisibility, cx: &mut Context<Self>) {
        if let Route::Detail { view: detail, .. } = self.history.current() {
            detail.update(cx, |detail, cx| detail.visibility_changed(visibility, cx));
        }
    }

    fn travel(&mut self, direction: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_gallery(Some(window), cx) {
            return;
        }
        if direction < 0
            && let Route::Article { view, .. } = self.history.current()
            && view.update(cx, |article, cx| article.dismiss_editor(cx))
        {
            return;
        }
        if direction < 0
            && let Route::Dynamics { view, .. } = self.history.current()
            && view.update(cx, |dynamics, cx| dynamics.dismiss(cx))
        {
            return;
        }
        if !self.history.can_go(direction) {
            return;
        }
        self.leave_current(window, cx);
        self.history.travel(direction);
        self.show_current(window, cx);
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cover_press.take();
        if self.close_gallery(Some(window), cx) {
            return;
        }
        let dismissed = match self.history.current() {
            Route::Detail { view, .. } => {
                view.update(cx, |view, cx| view.dismiss_player(window, cx))
            }
            Route::Live { view, .. } => view.update(cx, |view, cx| view.dismiss_player(window, cx)),
            Route::Comments(view) => view.update(cx, |view, cx| view.dismiss_panel(window, cx)),
            Route::Favorites { view, .. } => {
                view.update(cx, favorites_view::FavoritesView::dismiss_panel)
            }
            _ => false,
        };
        if !dismissed {
            self.travel(-1, window, cx);
        }
    }

    fn show_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.history.current() {
            Route::List(page, _) => {
                let page = *page;
                if let Page::Home(tab) = page {
                    self.last_home_tab = tab;
                    self.enter_home_tab(tab, cx);
                }
                match page {
                    Page::Home(HomeTab::Anime) | Page::Section(Destination::Anime) => {
                        self.enter_pgc(BrowseKind::Anime, cx)
                    }
                    Page::Home(HomeTab::Film) => self.enter_pgc(BrowseKind::Film, cx),
                    Page::Home(HomeTab::Live) | Page::Section(Destination::Live) => {
                        self.enter_live_browse(cx)
                    }
                    _ => {}
                }
                if page == Page::Section(Destination::Settings) {
                    self.refresh_local_blocks(cx);
                }
                if let Some(messages) = self.current_messages() {
                    messages.update(cx, |messages, cx| messages.activate(cx));
                }
                if let Some(search) = self.current_search() {
                    search.update(cx, |search, cx| search.focus(window, cx));
                } else {
                    window.focus(&self.focus, cx);
                }
            }
            Route::Detail { view: detail, .. } => detail.update(cx, |detail, cx| {
                detail.set_danmaku_preferences(self.settings.danmaku.clone(), None, cx);
                detail.set_related_filters(&self.settings.feed.filters);
                detail.set_media_preferences(self.settings.media.clone(), window, cx);
                detail.set_segment_preferences(&self.settings.segments, cx);
                detail.focus(window, cx);
            }),
            Route::Live { view, .. } => view.update(cx, |live, cx| {
                live.activate(self.settings.media.clone(), window, cx)
            }),
            Route::Comments(comments) => {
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
                view.update(cx, |dynamics, cx| dynamics.activate(cx));
            }
            Route::Space { view, .. } => {
                window.focus(&self.focus, cx);
                view.update(cx, |space, cx| space.activate(window, cx));
            }
            Route::Library { view, .. } => {
                window.focus(&self.focus, cx);
                view.update(cx, |list, cx| list.refresh_account(cx));
            }
            Route::Favorites { view, .. } => {
                window.focus(&self.focus, cx);
                view.update(cx, |favorites, cx| favorites.activate(cx));
            }
        }
        cx.notify();
    }

    fn sidebar_width(&self, width: f32) -> Option<f32> {
        if self.settings.navigation.layout == NavigationLayout::Bottom {
            return None;
        }
        let scale = self.settings.scale();
        Some(
            if self.launch_navigation.sidebar_icons_only || width / scale < 680. {
                (52. * scale).clamp(46., 62.)
            } else {
                148. * scale
            },
        )
    }

    fn navigation_bar(
        &self,
        active: Option<Destination>,
        sidebar_width: Option<f32>,
        viewport: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let entries = self
            .launch_navigation
            .destinations
            .iter()
            .filter(|entry| entry.visible);
        let entry_width = (viewport - 12.) / entries.clone().count() as f32;
        let icons_only = match sidebar_width {
            Some(width) => width <= 62.,
            None => entry_width < 86. * self.settings.scale(),
        };
        let button_size = if let Some(width) = sidebar_width {
            (width - 12.).clamp(28., 34.)
        } else {
            (entry_width - 2.).clamp(30., 45.)
        };
        let unread = self.messages.read(cx).badge(self.settings.messages);
        div()
            .id("global-navigation")
            .flex_none()
            .flex()
            .bg(rgb(palette.surface))
            .border_color(rgb(palette.border))
            .when_some(sidebar_width, |bar, width| {
                bar.w(px(width))
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex_col()
                    .items_center()
                    .gap(px(3.))
                    .border_r_1()
                    .py(px(4.))
                    .px(px(5.))
            })
            .when(sidebar_width.is_none(), |bar| {
                bar.justify_center()
                    .items_center()
                    .gap(px(2.))
                    .py(px(4.))
                    .border_t_1()
            })
            .children(entries.map(|entry| {
                let destination = entry.item;
                let count = if destination == Destination::Messages {
                    unread
                } else {
                    0
                };
                let label = messages_view::count_label(destination.label(), count);
                let button = Button::new(("navigate", destination as usize))
                    .ghost()
                    .icon(destination.icon())
                    .selected(active == Some(destination))
                    .when(icons_only, |button| {
                        button
                            .with_size(Size::Size(px(button_size)))
                            .tooltip(label.clone())
                            .accessibility_label(label.clone())
                    })
                    .when(!icons_only, |button| {
                        button
                            .label(label.clone())
                            .when(sidebar_width.is_some(), |button| button.w_full())
                    })
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.navigate(destination, window, cx);
                    }));
                div()
                    .relative()
                    .when(sidebar_width.is_some() && !icons_only, |item| item.w_full())
                    .child(button)
                    .children((icons_only && count > 0).then(|| Self::message_badge(count)))
            }))
    }

    fn toolbar(
        &self,
        page: Option<Page>,
        width: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let available = (width - 32.) / 7.;
        let size = (30. * self.settings.scale()).min(available).clamp(24., 44.);
        let history = div()
            .flex()
            .items_center()
            .gap(px(3.))
            .child(
                Self::icon_button("go-back", IconName::ArrowLeft, "后退", size)
                    .disabled(!self.history.can_go(-1))
                    .on_click(cx.listener(|view, _, window, cx| view.travel(-1, window, cx))),
            )
            .child(
                Self::icon_button("go-forward", IconName::ArrowRight, "前进", size)
                    .disabled(!self.history.can_go(1))
                    .on_click(cx.listener(|view, _, window, cx| view.travel(1, window, cx))),
            )
            .child(
                Self::icon_button("new-browser-window", IconName::Plus, "新窗口", size)
                    .on_click(cx.listener(|view, _, _, cx| view.open_window(cx))),
            )
            .when(
                !matches!(page, Some(Page::Home(_))) || width >= size * 9.,
                |bar| {
                    bar.child(
                        div().ml_2().font_weight(FontWeight::SEMIBOLD).child(
                            page.map(Page::title)
                                .unwrap_or_else(|| match self.history.current() {
                                    Route::Comments(_) => "内容详情",
                                    Route::Article { .. } => "图文阅读",
                                    Route::PgcReviews(_) => "作品评价",
                                    Route::Dynamics { .. } => Destination::Dynamics.label(),
                                    Route::Detail { view, .. } => view.read(cx).page_title(),
                                    Route::Live { .. } => "直播间",
                                    Route::Space { .. } => "用户空间",
                                    Route::Library { view, .. } => view.read(cx).title(),
                                    Route::Favorites { view, .. } => view.read(cx).title(),
                                    _ => "视频详情",
                                }),
                        ),
                    )
                },
            );
        div()
            .id("page-toolbar")
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(5.))
            .px(px(6.))
            .py(px(4.))
            .border_b_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .child(history)
            .child(
                Self::icon_button(
                    "open-local-file",
                    IconName::FolderOpen,
                    "打开本地视频",
                    size,
                )
                .disabled(self.local_file_prompt.is_some())
                .on_click(cx.listener(|view, _, window, cx| view.open_local_file(window, cx))),
            )
            .when(
                cx.global::<Incognito>().is_enabled()
                    || page == Some(Page::Section(Destination::Me)),
                |bar| bar.child(self.incognito_button(width, cx)),
            )
            .when_some(
                page.and_then(|page| match page {
                    Page::Home(tab) => Some(tab),
                    _ => None,
                }),
                |bar, tab| {
                    bar.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(3.))
                            .when(self.settings.home_refresh && tab.has_feed(), |actions| {
                                actions.child(
                                    Self::icon_button(
                                        "home-refresh",
                                        IconName::RefreshCw,
                                        "刷新首页",
                                        size,
                                    )
                                    .on_click(cx.listener(
                                        move |view, _, _, cx| view.refresh_home_tab(tab, cx),
                                    )),
                                )
                            })
                            .children(
                                [Destination::Search, Destination::Messages, Destination::Me].map(
                                    |destination| {
                                        let count = if destination == Destination::Messages {
                                            self.messages.read(cx).badge(self.settings.messages)
                                        } else {
                                            0
                                        };
                                        let label =
                                            messages_view::count_label(destination.label(), count);
                                        let button = Self::icon_button(
                                            ("home-shortcut", destination as usize),
                                            destination.icon(),
                                            destination.label(),
                                            size,
                                        )
                                        .tooltip(label.clone())
                                        .accessibility_label(label)
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.navigate(destination, window, cx)
                                        }));
                                        div().relative().child(button).children(
                                            (count > 0).then(|| Self::message_badge(count)),
                                        )
                                    },
                                ),
                            ),
                    )
                },
            )
    }

    fn icon_button(
        id: impl Into<gpui_kit::ElementId>,
        icon: IconName,
        label: &'static str,
        size: f32,
    ) -> Button {
        Button::new(id)
            .ghost()
            .with_size(Size::Size(px(size)))
            .icon(icon)
            .tooltip(label)
            .accessibility_label(label)
    }

    fn message_badge(count: u64) -> Div {
        div()
            .absolute()
            .top_0()
            .right_0()
            .min_w(px(14.))
            .px_1()
            .rounded_full()
            .bg(rgb(ui::ACCENT))
            .text_xs()
            .text_center()
            .text_color(rgb(0xffffff))
            .child(if count > 99 {
                "99+".into()
            } else {
                count.to_string()
            })
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = f32::from(window.viewport_size().width);
        let player_fullscreen = match self.history.current() {
            Route::Detail { view, .. } => view.read(cx).is_player_fullscreen(window),
            Route::Live { view, .. } => view.read(cx).is_player_fullscreen(window),
            _ => false,
        };
        let sidebar = if player_fullscreen {
            None
        } else {
            self.sidebar_width(viewport)
        };
        let width = viewport - sidebar.unwrap_or(0.);
        let palette = self.palette(window);
        window.set_rem_size(px(16. * self.settings.scale()));
        if self.appearance_observer.0 != window.window_handle() {
            self.appearance_observer = Self::observe_appearance(window, cx);
            cx.defer_in(window, |view, window, cx| view.apply_theme(window, cx));
        }

        let (page, content) = match self.history.current().clone() {
            Route::List(Page::Section(Destination::Search), state) => {
                let PageContent::Search { view: search, .. } = &state.content else {
                    unreachable!()
                };
                let scale = self.settings.scale();
                let inset = if width / scale < 560. {
                    12.
                } else {
                    24. * scale
                };
                let grid = content::card_dimensions(
                    (width - 2. * inset).clamp(1., 1280. * scale),
                    &self.settings,
                    false,
                );
                search.update(cx, |search, cx| search.set_layout(width, palette, grid, cx));
                (
                    Some(Page::Section(Destination::Search)),
                    search.clone().into_any_element(),
                )
            }
            Route::List(page @ Page::Section(Destination::Messages), state) => {
                let PageContent::Messages { view: messages, .. } = &state.content else {
                    unreachable!()
                };
                messages.update(cx, |messages, cx| {
                    messages.set_layout(width, palette, self.settings.messages, cx)
                });
                (Some(page), messages.clone().into_any_element())
            }
            Route::List(page, state) => (
                Some(page),
                self.page_view(page, &state, width, palette, cx)
                    .into_any_element(),
            ),
            Route::Detail { view: detail, .. } => {
                detail.update(cx, |detail, cx| {
                    detail.set_layout(
                        width,
                        palette,
                        &self.settings.comments,
                        &self.settings.video,
                        cx,
                    )
                });
                (None, detail.into_any_element())
            }
            Route::Live { view, .. } => {
                view.update(cx, |live, cx| live.set_layout(width, palette, cx));
                (None, view.into_any_element())
            }
            Route::Comments(comments) => {
                comments.update(cx, |comments, cx| {
                    comments.set_layout(width, palette, &self.settings.comments, cx)
                });
                (None, comments.into_any_element())
            }
            Route::Article { view, .. } => {
                view.update(cx, |article, cx| article.set_layout(width, palette, cx));
                (None, view.into_any_element())
            }
            Route::PgcReviews(view) => {
                view.update(cx, |reviews, cx| reviews.set_palette(palette, cx));
                (None, view.into_any_element())
            }
            Route::Dynamics { view, .. } => {
                view.update(cx, |dynamics, cx| {
                    dynamics.set_layout(
                        width,
                        palette,
                        &self.settings.dynamics,
                        self.settings.comments.emote_hints,
                        cx,
                    )
                });
                (None, view.into_any_element())
            }
            Route::Space { view, .. } => {
                view.update(cx, |space, cx| space.set_layout(width, palette, cx));
                (None, view.into_any_element())
            }
            Route::Library { view, .. } => {
                view.update(cx, |list, cx| list.set_palette(palette, cx));
                (None, view.into_any_element())
            }
            Route::Favorites { view, .. } => {
                view.update(cx, |favorites, cx| favorites.set_palette(palette, cx));
                (None, view.into_any_element())
            }
        };
        let active = self.history.destination();
        let hide_chrome = self
            .current_page()
            .is_some_and(|state| state.chrome_hidden.get());
        let bar = (!player_fullscreen
            && sidebar.is_none()
            && !(hide_chrome && self.settings.hide_bottom_on_scroll))
            .then(|| self.navigation_bar(active, None, viewport, palette, cx));
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(palette.background))
            .text_color(rgb(palette.ink))
            .text_base()
            .key_context("GiliGili")
            .track_focus(&self.focus)
            .capture_any_mouse_up(cx.listener(|view, event: &gpui_kit::MouseUpEvent, _, _| {
                if event.button == gpui_kit::MouseButton::Left {
                    view.cover_press.take();
                }
            }))
            .on_mouse_up_out(
                gpui_kit::MouseButton::Left,
                cx.listener(|view, _, _, _| {
                    view.cover_press.take();
                }),
            )
            .on_mouse_move(cx.listener(|view, event, _, _| view.move_cover_press(event)))
            .on_mouse_exit(cx.listener(|view, _, _, _| {
                view.cover_press.take();
            }))
            .on_scroll(cx.listener(|view, _, _, _| {
                view.cover_press.take();
            }))
            .on_action(cx.listener(|view, _: &Back, window, cx| view.travel(-1, window, cx)))
            .on_action(cx.listener(|view, _: &Forward, window, cx| view.travel(1, window, cx)))
            .on_action(cx.listener(|view, _: &NewWindow, _, cx| view.open_window(cx)))
            .on_action(cx.listener(|view, _: &RefreshRecommendations, _, cx| {
                if matches!(
                    view.history.current(),
                    Route::List(Page::Home(HomeTab::Recommend), _)
                ) {
                    view.refresh_home_tab(HomeTab::Recommend, cx);
                }
            }))
            .on_action(
                cx.listener(|view, action: &webview::OpenWebPage, window, cx| {
                    view.settings.browser.open(&action.0, window, cx);
                }),
            )
            .on_action(cx.listener(|view, action: &OpenArticleLink, window, cx| {
                view.open_content_url(action.0.as_str(), window, cx);
            }))
            .on_action(cx.listener(|view, action: &OpenSpace, window, cx| {
                view.open_space(action.0, window, cx)
            }))
            .on_action(cx.listener(|view, action: &OpenGallery, window, cx| {
                if action.photos.get(action.index).is_none() {
                    return;
                }
                view.close_gallery(Some(window), cx);
                view.gallery =
                    Some(cx.new(|cx| {
                        Gallery::new(action.clone(), view.settings.live_photo, window, cx)
                    }));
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
            .on_action(cx.listener(|view, _: &Dismiss, window, cx| view.dismiss(window, cx)))
            .on_action(cx.listener(|view, _: &Search, window, cx| {
                view.navigate(Destination::Search, window, cx);
                if let Some(search) = view.current_search() {
                    search.update(cx, |search, cx| search.focus(window, cx));
                }
            }))
            .on_action(cx.listener(|view, _: &ShowOffline, window, cx| {
                view.open_page(Page::Offline, window, cx);
                view.offline().borrow_mut().show_queue();
                cx.notify();
            }))
            .when(!player_fullscreen, |root| {
                root.children(desktop::titlebar(window, cx))
            })
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .children(sidebar.map(|width| {
                        self.navigation_bar(active, Some(width), viewport, palette, cx)
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .when(
                                !player_fullscreen
                                    && !(hide_chrome && self.settings.hide_top_on_scroll),
                                |column| column.child(self.toolbar(page, width, palette, cx)),
                            )
                            .when(!player_fullscreen, |column| {
                                column.children(self.render_incognito_hint(palette, cx))
                            })
                            .children(self.playback_link_status.as_ref().map(|status| {
                                div()
                                    .px_4()
                                    .py_2()
                                    .text_sm()
                                    .text_color(rgb(palette.muted))
                                    .child(status.clone())
                            }))
                            .child(content),
                    ),
            )
            .children(bar)
            .children(self.gallery.clone())
    }
}

fn register_local_font(
    local: &dyn LocalData<Settings>,
    cx: &mut gpui_kit::App,
) -> Result<(), String> {
    if let Some(font) = local.load_font()? {
        cx.text_system()
            .add_fonts(vec![Cow::Owned(font.bytes)])
            .map_err(|_| "无法加载自定义字体。".to_owned())?;
        cx.set_global(LocalFont(font.family));
    }
    Ok(())
}

pub fn run(
    local: impl LocalData<Settings> + 'static,
    playback_backend: impl Backend + 'static,
    connect: impl FnOnce(&app_core::NetworkPrefs) -> Result<Application, String> + 'static,
) {
    if let Some(entry) = web_login::window_entry() {
        std::process::exit(web_login::run_window(entry));
    }
    #[cfg(target_os = "linux")]
    if let Some(address) = platform::webview::window_entry() {
        let result = address
            .ok_or("无效的网页地址")
            .map_err(Into::into)
            .and_then(platform::webview::run_window);
        if let Err(error) = result {
            eprintln!("无法打开内嵌网页：{error}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(any(target_os = "linux", windows))]
    let activations = match platform::desktop::links::start() {
        Ok(platform::desktop::links::Startup::Primary(receiver)) => receiver,
        Ok(platform::desktop::links::Startup::Forwarded) => return,
        Err(error) => {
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
    let app = gpui_kit::application()
        .with_assets(AllAssets)
        .with_quit_mode(QuitMode::Explicit);
    app.on_reopen(desktop::Desktop::show);
    app.run(move |cx| {
        gpui_kit::init(cx);
        let (settings, mut settings_error) = match local.load_settings() {
            Ok(mut settings) => {
                settings.normalize();
                (settings, reset_error)
            }
            Err(error) => {
                local.record_error("无法读取设置", &error.kind().to_string());
                (Settings::default(), Some(format!("无法读取设置：{error}")))
            }
        };
        let api = match connect(&settings.network) {
            Ok(api) => api,
            Err(error) => {
                local.record_error("无法初始化网络", &error);
                eprintln!("无法初始化网络。{error}");
                std::process::exit(1);
            }
        };
        if let Err(error) = register_local_font(local.as_ref(), cx) {
            local.record_error("自定义字体加载失败", &error);
            settings_error.get_or_insert(error);
        }
        cx.set_global(LocalHistory::open(&api, local.as_ref()));
        cx.set_global(Services {
            application: api,
            local_data: local.clone(),
            playback_backend: Arc::new(playback_backend),
        });
        media_session::init(settings.media.window_audio, cx);
        cx.set_global(Incognito::from_settings(&settings));
        downloads::init(
            downloads::cache_path(settings.offline_cache_path.as_ref(), cx),
            cx,
        );
        let window_prefs = settings.window;
        cx.set_global(CurrentSettings(settings));
        if let Err(error) = desktop::Desktop::open(cx, window_prefs, |window, cx| {
            cx.new(|cx| MainView::new(settings_error, true, window, cx))
        }) {
            local.record_error("无法打开主窗口", &error.to_string());
            eprintln!("Could not open the {APP_NAME} window: {error:#}");
            std::process::exit(1);
        }

        #[cfg(any(target_os = "linux", windows))]
        desktop::Desktop::listen(activations, cx);
        shortcuts::init(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.activate(true);
    });
}
