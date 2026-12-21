use gpui_kit::{
    App, Context, Result, Task, Window,
    component::{TitleBar, WindowExt},
    prelude::*,
};

use crate::{MainView, Route, Page, detail, live_view, navigation::RouteTransition};
use ui_core::{
    actions::WindowMode,
    content_links::{NativePageLink, PlaybackLink, SeasonOpen},
    playback::{Departure, VideoOpen},
};
use app_core::links::{LinkTarget, VideoLink};

#[cfg(target_os = "macos")]
pub(crate) mod app_menu;
pub(crate) mod shell;

pub(crate) type Desktop = platform::desktop::Desktop<MainView>;

#[cfg(target_os = "linux")]
impl MainView {
    fn set_wayland_window(&self, window: Option<&Window>, cx: &mut Context<Self>) {
        match self.playback_route() {
            Some(crate::Route::Detail { view, .. }) => view.read(cx).set_video_window(window, cx),
            Some(crate::Route::Live { view, .. }) => view.read(cx).set_video_window(window, cx),
            _ => return,
        }
        self.visibility_changed(
            window.map_or(gpui_kit::WindowVisibility::Hidden, Window::visibility),
            cx,
        );
    }
}

impl platform::desktop::DesktopView for MainView {
    type TrayAction = shell::ShellAction;

    fn tray_content(main_frontmost: bool, cx: &App) -> platform::desktop::TrayContent<Self::TrayAction> {
        shell::tray_content(main_frontmost, cx)
    }

    #[cfg(windows)]
    fn tray_menu_is_dark(cx: &App) -> bool {
        use gpui_kit::component::ThemeMode;

        let theme = &cx.global::<crate::CurrentSettings>().0.theme;
        theme.effective_mode(cx.window_appearance()) == ThemeMode::Dark
    }

    fn on_tray_action(action: Self::TrayAction, cx: &mut App) {
        shell::dispatch(action, cx);
    }

    fn attach_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        Self::attach_window(self, window, cx);
        #[cfg(target_os = "linux")]
        if ui_core::window::is_wayland(cx) {
            self.set_wayland_window(Some(window), cx);
        }
    }

    fn prepare_window_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        Self::prepare_window_close(self, window, cx);
    }

    fn in_pip(&self, cx: &App) -> bool {
        use ui_kit::ui::player::pip::PipSource;
        match self.playback_route() {
            Some(crate::Route::Detail { view, .. }) => view.read(cx).pip_window().in_pip(),
            Some(crate::Route::Live { view, .. }) => view.read(cx).pip_window().in_pip(),
            _ => false,
        }
    }

    fn window_hidden(&mut self, window: &Window, cx: &mut Context<Self>) {
        let id = window.window_handle().window_id();
        ui_core::playback::SuspendedPlayback::release_for_window(id, cx);
        #[cfg(target_os = "linux")]
        if ui_core::window::is_wayland(cx) {
            self.set_wayland_window(None, cx);
            crate::navigation::PageSnapshotCache::retain_for_window(id, |_| false, cx);
        }
    }

    fn all_windows_hidden(cx: &mut App) {
        cx.set_global(ui_core::services::ReclaimCaches);
    }

    fn open_target(
        &mut self,
        target: platform::desktop::links::Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use platform::desktop::links::Target;

        match target {
            Target::Link(target) => {
                self.open_link_target(&target, window, cx);
            }
            Target::LocalVideo(path) => self.open_local_video(path, window, cx),
        }
    }
}

fn open_browser_with(
    origin: &Window,
    mode: WindowMode,
    open: impl FnOnce(&mut MainView, &mut Window, &mut Context<MainView>) + 'static,
    cx: &mut App,
) -> Task<Result<()>> {
    let accounts = crate::application(cx)
        .accounts()
        .and_then(|store| ui_account::SavedAccounts::read(store.as_ref()));
    let startup = MainView::prepare(None, accounts, cx);
    Desktop::open_browser(origin, mode, cx, move |window, cx| {
        cx.new(|cx| {
            let view = MainView::new(startup, None, false, window, cx);
            cx.defer_in(window, open);
            view
        })
    })
}

pub(crate) fn titlebar(window: &Window, cx: &App) -> Option<TitleBar> {
    if window.is_fullscreen() || !Desktop::draws_custom_titlebar(window, cx) {
        return None;
    }
    let bar = cx.global::<crate::CurrentSettings>().0.window.titlebar();
    #[cfg(target_os = "linux")]
    let bar = bar.on_minimize_window(Desktop::minimize_window);
    Some(bar.on_close_window(|_, window, cx| Desktop::close_window(window, cx)))
}

impl MainView {
    pub(crate) fn sync_window_title(&self, window: &mut Window, cx: &App) {
        let title = match self.history.current() {
            Route::Detail { view, .. } => view.read(cx).playback_title(),
            Route::Live { view, .. } => view.read(cx).playback_title().0,
            Route::List(Page::Home(tab), _) => tab.label().to_owned(),
            Route::List(Page::Mine(tab), _) => tab.label().to_owned(),
            Route::List(Page::Settings(section), _) => section.label().to_owned(),
            Route::List(page, _) => page.destination().label().to_owned(),
            Route::Space { .. } => "个人空间".into(),
            Route::Article { .. } => "专栏".into(),
            Route::Dynamics { .. } => "动态".into(),
            Route::Favorites { .. } => "收藏".into(),
            Route::Comments { .. } => "评论".into(),
            Route::PgcReviews(_) => "点评".into(),
            Route::Archived(_) => return,
        };
        let title = if title.is_empty() {
            crate::APP_NAME.to_owned()
        } else {
            format!("{} · {}", title.replace(['\n', '\r'], " "), crate::APP_NAME)
        };
        if window.window_title() != title {
            window.set_window_title(&title);
        }
    }

    pub(crate) fn duplicate_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::navigation::{ArchivedRoute, InactiveRoute};
        self.remember_current_subpage(cx);
        let subpage = self.history.subpage();
        match self.history.current() {
            Route::Detail { view, .. } => {
                let detail = view.read(cx);
                let visit = detail.visit(cx);
                let snapshot = detail.snapshot(cx);
                self.launch_window(WindowMode::Browser, window, cx, move |view, window, cx| {
                    view.restore_video_window(window, cx, move |timer, window, cx| {
                        detail::DetailView::restore_with_snapshot(
                            &visit,
                            snapshot.as_ref(),
                            timer,
                            window,
                            cx,
                        )
                    });
                });
            }
            Route::Live { view, .. } => {
                let live = view.read(cx);
                let visit = live.visit();
                let snapshot = live.snapshot();
                self.launch_window(WindowMode::Browser, window, cx, move |view, window, cx| {
                    view.open_live_window(visit, snapshot, window, cx);
                });
            }
            Route::Comments { visit, .. } => {
                let visit = visit.clone();
                self.launch_window(WindowMode::Browser, window, cx, move |view, window, cx| {
                    view.push_route(Departure::Other, window, cx, |_, _, _| {
                        (Route::Archived(ArchivedRoute::Comments(visit)), None)
                    });
                });
            }
            route => {
                let Some(visit) = InactiveRoute::capture(route, cx)
                    .or_else(|| route.list_page().map(InactiveRoute::List))
                else {
                    return;
                };
                self.launch_window(WindowMode::Browser, window, cx, move |view, window, cx| {
                    view.push_route(Departure::Other, window, cx, |view, window, cx| {
                        (view.restore_inactive(visit, window, cx), subpage)
                    });
                });
            }
        }
    }

    fn restore_video_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        build: impl FnOnce(
            gpui_kit::Entity<ui_kit::ui::player::shutdown::Timer>,
            &mut Window,
            &mut Context<detail::DetailView>,
        ) -> detail::DetailView,
    ) {
        self.push_route_on_entry(
            RouteTransition::open(Departure::Playback),
            window,
            cx,
            |view, window, cx| {
                let detail = cx.new(|cx| build(view.timer.clone(), window, cx));
                (view.detail_route(detail, window, cx), None, ())
            },
        );
    }

    pub(crate) fn launch_window(
        &self,
        mode: WindowMode,
        window: &mut Window,
        cx: &mut Context<Self>,
        open: impl FnOnce(&mut MainView, &mut Window, &mut Context<MainView>) + 'static,
    ) {
        let opening = open_browser_with(window, mode, open, cx);
        cx.spawn_in(window, async move |view, cx| {
            if let Err(error) = opening.await {
                let _ = view.update_in(cx, |_, window, cx| {
                    window.push_notification(format!("无法打开新窗口。{error}"), cx);
                });
            }
        })
        .detach();
    }

    pub(crate) fn open_video_window(
        &self,
        link: VideoLink,
        mut open: VideoOpen,
        mode: WindowMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        open.play_now |= mode == WindowMode::Player;
        self.launch_window(mode, window, cx, move |view, window, cx| {
            view.open_detail(link, open, window, cx);
            if mode == WindowMode::Player
                && let Route::Detail { view, .. } = view.history.current()
            {
                view.update(cx, |detail, cx| {
                    detail.use_player_window_layout();
                    cx.notify();
                });
            }
        });
    }

    pub(crate) fn open_link_in_new_window(
        &self,
        target: LinkTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_content_window(target, WindowMode::Browser, window, cx);
    }

    pub(crate) fn open_content_window(
        &self,
        target: LinkTarget,
        mode: WindowMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            LinkTarget::Video(link) => {
                self.open_video_window(link, VideoOpen::default(), mode, window, cx)
            }
            LinkTarget::VideoComment(link, anchor) => self.open_video_window(
                link,
                VideoOpen { anchor: Some(anchor), ..Default::default() },
                mode,
                window,
                cx,
            ),
            _ => self.launch_window(mode, window, cx, move |view, window, cx| {
                if mode == WindowMode::Player
                    && let LinkTarget::Page(url) = &target
                    && let Some(NativePageLink::Playback(playback)) = NativePageLink::from_url(url)
                {
                    match playback {
                        PlaybackLink::Live(room) => view.open_live_window(
                            live_view::LiveVisit::Restore { room, theater: true },
                            None,
                            window,
                            cx,
                        ),
                        PlaybackLink::Season(source, start) => {
                            view.load_season(source, start, SeasonOpen::PlayerWindow, window, cx)
                        }
                    }
                } else {
                    view.open_link_target(&target, window, cx);
                }
            }),
        }
    }

    pub(crate) fn open_live_window(
        &mut self,
        visit: live_view::LiveVisit,
        snapshot: Option<live_view::LiveSnapshot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.push_route_on_entry(RouteTransition::new_live(), window, cx, |view, window, cx| {
            (view.live_route(visit, snapshot.as_ref(), window, cx), None, ())
        });
    }

    pub(crate) fn detach_player(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.history.current() {
            Route::Detail { view, .. } if view.read(cx).can_detach(cx) => {}
            Route::Live { view, .. } if view.read(cx).can_detach() => {}
            _ => return,
        }
        let source = cx.weak_entity();
        let handle = window.window_handle();
        let id = self.history.current_visit_id();
        self.launch_window(WindowMode::Player, window, cx, move |destination, window, cx| {
            let moved = handle
                .update(cx, |_, origin, cx| {
                    source
                        .update(cx, |owner, cx| owner.take_player(id, origin, cx))
                        .ok()
                        .flatten()
                })
                .ok()
                .flatten();
            match moved {
                Some(Detached::Video(detached)) => {
                    destination.restore_video_window(window, cx, move |timer, window, cx| {
                        detail::DetailView::from_detached(detached, timer, window, cx)
                    });
                }
                Some(Detached::Live(visit, snapshot)) => {
                    destination.open_live_window(visit, Some(*snapshot), window, cx)
                }
                None => Desktop::close_window(window, cx),
            }
        });
    }

    fn take_player(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> Option<Detached> {
        if self.history.current_visit_id() != id {
            return None;
        }
        let playback = match self.history.current() {
            Route::Detail { view, .. } => {
                Detached::Video(view.update(cx, |detail, cx| detail.take_detached(cx))?)
            }
            Route::Live { view, .. } => {
                let (visit, snapshot) = view.read(cx).detach()?;
                Detached::Live(visit, Box::new(snapshot))
            }
            _ => return None,
        };
        if let Some(offset) = self.history.previous_browse_offset() {
            self.transition_route(RouteTransition::detached(), window, cx, |view, _, _| {
                view.history.travel(offset);
            });
        } else {
            self.push_route(Departure::Playback, window, cx, |view, window, cx| {
                (
                    Self::list_route(
                        Page::Home(view.last_home_tab),
                        &view.settings,
                        view.home_feeds.recommendation_source(&view.settings.feed),
                        &view.account_view,
                        window,
                        cx,
                    ),
                    None,
                )
            });
        }
        Some(playback)
    }
}

enum Detached {
    Video(Box<detail::DetachedDetail>),
    Live(live_view::LiveVisit, Box<live_view::LiveSnapshot>),
}
