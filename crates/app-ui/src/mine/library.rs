use std::{rc::Rc, time::Duration};

use app_core::{links::LinkTarget, list::Progress};
use gpui_kit::{AnyElement, Context, Entity, Subscription, Window, prelude::*};
use ui_core::{
    actions::OpenSettings, content_links::LinkPlayback, incognito::Incognito,
    navigation::SettingsSection as Section, watch_sync,
};
use ui_kit::ui::{Palette, grid::CardGrid};
use ui_library::{
    favorites_view::{FavoritesEvent, FavoritesView, FavoritesVisit, Location},
    library_view::{LibraryEvent, LibraryList, LibraryView, LibraryVisit},
};

use crate::{
    MainView, PageContent,
    mine::MineSubpage,
    navigation::{Route, Subpage},
};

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
        let events =
            cx.subscribe_in(&favorites, window, |view, entity, event: &FavoritesEvent, window, cx| {
                if view.current_favorites() != Some(&entity) {
                    return;
                }
                match event {
                    FavoritesEvent::Open(target) => view.open_link_target(target, window, cx),
                    FavoritesEvent::Video { link, card, play_now } => {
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
                    FavoritesEvent::Show(location) => view.open_favorites(location.clone(), window, cx),
                    FavoritesEvent::SelectTab(tab) => {
                        view.open_subpage(Subpage::Mine(MineSubpage::Favorites(*tab)), window, cx);
                    }
                    FavoritesEvent::Playlist(playback) => {
                        view.open_list_playback(playback, window, cx);
                    }
                    FavoritesEvent::CloseFolder => view.travel(-1, window, cx),
                    FavoritesEvent::SignIn => {
                        view.open_settings(OpenSettings::Section(Section::Accounts), window, cx)
                    }
                }
            });
        (favorites, events)
    }

    pub(crate) fn library_content(
        list: LibraryList,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PageContent {
        Self::restore_library_content(LibraryVisit::new(list), window, cx)
    }

    pub(crate) fn restore_library_content(
        visit: LibraryVisit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PageContent {
        let history = visit.is_history();
        let library = cx.new(|cx| LibraryView::restore(visit, window, cx));
        let events = cx.subscribe_in(&library, window, move |view, library, event, window, cx| {
            if !matches!(view.current_page().map(|page| &page.content), Some(PageContent::Library { view: current, .. }) if current == library) {
                return;
            }
            match event {
                LibraryEvent::WatchSync(enabled) => {
                    if cx.global::<Incognito>().is_enabled() {
                        return;
                    }
                    let saved = watch_sync::set_enabled(*enabled, cx);
                    library.update(cx, |library, cx| library.set_watch_sync_error(saved.err(), cx));
                }
                LibraryEvent::Playlist(playback) => {
                    view.open_list_playback(playback, window, cx);
                }
                LibraryEvent::Open { target, progress, play_now } => match target {
                    LinkTarget::Video(link) => {
                        view.open_detail(link.clone(), None, None, None, history || *play_now, window, cx);
                    }
                    LinkTarget::VideoComment(link, anchor) => {
                        view.open_detail(link.clone(), None, None, Some(*anchor), *play_now, window, cx);
                    }
                    LinkTarget::Page(_) | LinkTarget::Short(_) => {
                        view.open_link_target_with_playback(
                            target,
                            LinkPlayback {
                                play_now: *play_now,
                                history_start: history.then(|| progress.map_or(Duration::ZERO, Progress::start)),
                            },
                            window,
                            cx,
                        );
                    }
                },
            }
        });
        PageContent::Library { view: library, _events: events }
    }
}
