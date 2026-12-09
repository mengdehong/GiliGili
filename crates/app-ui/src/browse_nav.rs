use std::rc::Rc;

use app_core::pgc_browse::FilmCategory;
use gpui_kit::{App, ClickEvent, Context, Window, assets::IconName};

use crate::{
    MainView, PageContent, PageState,
    navigation::{Destination, HomeTab, Page, Route, Subpage},
    ui::browse::scroll_reselected_tab,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BrowseSubpage {
    Live(LiveTab),
    Anime(PgcMode),
    Film(FilmTab),
    Popular(PopularTab),
}

impl BrowseSubpage {
    pub(crate) fn page(self) -> Page {
        match self {
            Self::Live(_) => Page::Section(Destination::Live),
            Self::Anime(_) => Page::Section(Destination::Anime),
            Self::Film(_) => Page::Section(Destination::Film),
            Self::Popular(_) => Page::Home(HomeTab::Popular),
        }
    }

    fn scroll_reselected(self, route: &Route, click_count: usize) -> bool {
        let Route::List(_, page) = route else {
            return false;
        };
        scroll_reselected_tab(Self::selected_in(route) == Some(self), click_count, || {
            page.reset_scroll()
        })
    }

    pub(crate) fn selected_in(route: &Route) -> Option<Self> {
        let Route::List(page, state) = route else {
            return None;
        };
        match (page, &state.content) {
            (Page::Section(Destination::Live), PageContent::Live(state)) => {
                Some(Self::Live(state.borrow().tab()))
            }
            (Page::Section(Destination::Anime), PageContent::Pgc(state)) => {
                Some(Self::Anime(state.borrow().mode()))
            }
            (Page::Section(Destination::Film), PageContent::Pgc(state)) => {
                Some(Self::Film(state.borrow().film_tab()))
            }
            (Page::Home(HomeTab::Popular), PageContent::HomeFeed(state)) => {
                Some(Self::Popular(state.borrow().popular_tab()))
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LiveTab {
    #[default]
    Area,
    Hot,
    Following,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PgcMode {
    Cards(PgcCardList),
    Schedule,
}

impl Default for PgcMode {
    fn default() -> Self {
        Self::Cards(PgcCardList::Recommendations)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PgcCardList {
    Recommendations,
    Follows,
    Index,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FilmTab {
    Featured,
    Following,
    Category(FilmCategory),
}

impl FilmTab {
    pub(crate) const CATEGORIES: [FilmCategory; 4] = [
        FilmCategory::Movie,
        FilmCategory::Series,
        FilmCategory::Documentary,
        FilmCategory::Variety,
    ];

    pub(crate) fn entries() -> impl Iterator<Item = Self> {
        [Self::Featured, Self::Following]
            .into_iter()
            .chain(Self::CATEGORIES.map(Self::Category))
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Featured => "精选",
            Self::Following => "我的追剧",
            Self::Category(category) => category.label(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PopularTab {
    #[default]
    Videos,
    Ranking,
    Weekly,
    Classics,
}

impl PopularTab {
    pub(crate) const ENTRIES: [(Self, &'static str, IconName); 4] = [
        (Self::Videos, "综合热门", IconName::Activity),
        (Self::Ranking, "排行榜", IconName::SortDescending),
        (Self::Weekly, "每周必看", IconName::Calendar),
        (Self::Classics, "入站必刷", IconName::Star),
    ];
}

impl MainView {
    pub(crate) fn browse_subpage(&self) -> Option<BrowseSubpage> {
        BrowseSubpage::selected_in(self.history.current())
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
            if tab.scroll_reselected(view.history.current(), event.click_count()) {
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
            Some(BrowseSubpage::Popular(tab)) => self.enter_popular(tab, cx),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{ScrollHandle, point, px};

    #[test]
    fn film_subpages_stay_with_the_film_destination_in_history() {
        use crate::{navigation::History, pgc_browse::BrowseKind};

        let home = PageState::list(
            Page::Home(HomeTab::Recommend),
            ScrollHandle::new(),
            PageContent::Plain,
        );
        let page = Page::Section(Destination::Film);
        let film = PageState::list(page, ScrollHandle::new(), PageContent::Pgc(Default::default()));
        let featured_tab = BrowseSubpage::Film(FilmTab::Featured);
        let featured = Subpage::Browse(featured_tab);
        let movies = Subpage::Browse(BrowseSubpage::Film(FilmTab::Category(FilmCategory::Movie)));
        assert_eq!(film.list_page(), Some(featured_tab.page()));
        assert_ne!(home.list_page(), Some(featured_tab.page()));
        assert_eq!(film.pgc_kind(), Some(BrowseKind::Film));
        assert_eq!(BrowseSubpage::selected_in(&film), Some(featured_tab));

        let mut history = History::new(home);
        history.push_at(film.clone(), Some(featured.clone()));
        history.push_at(film, Some(movies.clone()));
        assert_eq!(history.destination(), Some(Destination::Film));
        assert_eq!(history.home_depth(), Some(2));
        assert!(history.travel(-1));
        assert!(history.subpage() == Some(featured));
        assert!(history.travel(-1));
        assert_eq!(history.destination(), Some(Destination::Home));
        assert!(history.travel(2));
        assert!(history.subpage() == Some(movies));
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
            (
                BrowseSubpage::Popular(PopularTab::Videos),
                BrowseSubpage::Popular(PopularTab::Ranking),
                PageContent::HomeFeed(
                    crate::content::HomeFeed::new(app_core::feed::Source::Web).into(),
                ),
            ),
        ] {
            let scroll = ScrollHandle::new();
            let offset = point(px(0.), px(-400.));
            scroll.set_offset(offset);
            let route = PageState::list(tab.page(), scroll.clone(), content);
            assert!(!tab.scroll_reselected(&route, 1));
            assert!(!other.scroll_reselected(&route, 2));
            assert_eq!(scroll.offset(), offset);
            assert!(tab.scroll_reselected(&route, 2));
            assert_eq!(scroll.offset(), Default::default());
            assert_eq!(BrowseSubpage::selected_in(&route), Some(tab));
        }
    }
}
