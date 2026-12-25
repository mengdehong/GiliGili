use std::rc::Rc;

use gpui_kit::{App, ClickEvent, Context, Window};
pub(crate) use ui_core::navigation::{BrowseSubpage, FilmTab, LiveTab, PgcCardList, PgcMode};

use crate::{
    MainView, PageContent, PageState,
    navigation::{Destination, Page, Route, Subpage},
};

impl Route {
    fn scroll_reselected_browse_tab(&self, tab: BrowseSubpage, click_count: usize) -> bool {
        let Route::List(_, page) = self else {
            return false;
        };
        if !ui_nsh_widgets::nav_shell::reselected(self.browse_subpage(), tab, click_count) {
            return false;
        }
        page.reset_scroll();
        true
    }

    pub(crate) fn browse_subpage(&self) -> Option<BrowseSubpage> {
        let Route::List(page, state) = self else {
            return None;
        };
        match (page, &state.content) {
            (Page::Section(Destination::Live), PageContent::Live(state)) => {
                Some(BrowseSubpage::Live(state.borrow().tab()))
            }
            (Page::Section(Destination::Anime), PageContent::Pgc(state)) => {
                Some(BrowseSubpage::Anime(state.borrow().mode()))
            }
            (Page::Section(Destination::Film), PageContent::Pgc(state)) => {
                Some(BrowseSubpage::Film(state.borrow().film_tab()))
            }
            _ => None,
        }
    }
}

impl MainView {
    pub(crate) fn browse_subpage(&self) -> Option<BrowseSubpage> {
        self.history.current().browse_subpage()
    }

    pub(crate) fn select_browse_tab(
        page: &Rc<PageState>,
        tab: BrowseSubpage,
        cx: &Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let visit = Rc::downgrade(page);
        cx.listener(move |view, event: &ClickEvent, window, cx| {
            if view.active_page(&visit).is_none() {
                return;
            }
            if view
                .history
                .current()
                .scroll_reselected_browse_tab(tab, event.click_count())
            {
                cx.stop_propagation();
                cx.notify();
            } else {
                view.open_subpage(Subpage::Browse(tab), window, cx);
            }
        })
    }

    pub(crate) fn enter_browse_subpage(
        &mut self,
        target: Option<BrowseSubpage>,
        cx: &mut Context<Self>,
    ) {
        match target.or_else(|| self.browse_subpage()) {
            Some(BrowseSubpage::Live(tab)) => self.enter_live_browse(tab, cx),
            Some(BrowseSubpage::Anime(mode)) => self.enter_anime(mode, cx),
            Some(BrowseSubpage::Film(tab)) => self.enter_film(tab, cx),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::pgc_browse::FilmCategory;

    use crate::navigation::HomeTab;
    use gpui_kit::{ScrollHandle, point, px};

    #[test]
    fn film_subpages_stay_with_the_film_destination_in_history() {
        use crate::{navigation::History, pgc_browse::BrowseKind};

        let home =
            PageState::list(Page::Home(HomeTab::Recommend), ScrollHandle::new(), PageContent::Plain);
        let page = Page::Section(Destination::Film);
        let film = PageState::list(page, ScrollHandle::new(), PageContent::Pgc(Default::default()));
        let featured_tab = BrowseSubpage::Film(FilmTab::Featured);
        let featured = Subpage::Browse(featured_tab);
        let movies = Subpage::Browse(BrowseSubpage::Film(FilmTab::Category(FilmCategory::Movie)));
        let series = Subpage::Browse(BrowseSubpage::Film(FilmTab::Category(FilmCategory::Series)));
        assert_eq!(film.list_page(), Some(featured_tab.page()));
        assert_ne!(home.list_page(), Some(featured_tab.page()));
        assert_eq!(film.pgc_kind(), Some(BrowseKind::Film));
        assert_eq!(film.browse_subpage(), Some(featured_tab));

        let mut history = History::new(home);
        history.push_at(film.clone(), Some(featured.clone()));
        history.push_at(film.clone(), Some(movies.clone()));
        history.push_at(film, Some(series.clone()));
        assert_eq!(history.destination(), Some(Destination::Film));
        assert_eq!(history.home_depth(), Some(3));
        assert!(history.travel(-1));
        assert!(history.subpage() == Some(movies));
        assert!(history.travel(-1));
        assert!(history.subpage() == Some(featured));
        assert!(history.travel(-1));
        assert_eq!(history.destination(), Some(Destination::Home));
        assert!(history.travel(3));
        assert!(history.subpage() == Some(series));
    }

    #[test]
    fn only_the_current_browse_tab_scrolls_its_page_on_double_click() {
        for (tab, other, content) in [
            (
                BrowseSubpage::Live(LiveTab::Area),
                BrowseSubpage::Live(LiveTab::Hot),
                PageContent::Live(Default::default()),
            ),
            (
                BrowseSubpage::Anime(PgcMode::default()),
                BrowseSubpage::Anime(PgcMode::Schedule),
                PageContent::Pgc(Default::default()),
            ),
            (
                BrowseSubpage::Film(FilmTab::Featured),
                BrowseSubpage::Film(FilmTab::Following),
                PageContent::Pgc(Default::default()),
            ),
        ] {
            let scroll = ScrollHandle::new();
            let offset = point(px(0.), px(-400.));
            scroll.set_offset(offset);
            let route = PageState::list(tab.page(), scroll.clone(), content);
            assert!(!route.scroll_reselected_browse_tab(tab, 1));
            assert!(!route.scroll_reselected_browse_tab(other, 2));
            assert_eq!(scroll.offset(), offset);
            assert!(route.scroll_reselected_browse_tab(tab, 2));
            assert_eq!(scroll.offset(), Default::default());
            assert_eq!(route.browse_subpage(), Some(tab));
        }
    }

    #[test]
    fn home_feeds_have_no_browse_subpage() {
        for tab in HomeTab::ALL {
            let route = PageState::list(
                Page::Home(tab),
                ScrollHandle::new(),
                PageContent::HomeFeed(crate::content::HomeFeed::new(app_core::feed::Source::Web).into()),
            );
            assert_eq!(route.browse_subpage(), None);
        }
    }
}
