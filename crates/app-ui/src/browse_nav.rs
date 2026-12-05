use app_core::pgc_browse::FilmCategory;
use gpui_kit::{Context, assets::IconName};

use crate::{
    MainView, PageContent,
    navigation::{Destination, HomeTab, Page, Route},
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
            Self::Film(_) => Page::Home(HomeTab::Film),
            Self::Popular(_) => Page::Home(HomeTab::Popular),
        }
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
            (Page::Home(HomeTab::Film), PageContent::Pgc(state)) => {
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
    Hot,
    Following,
    Area,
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
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Featured => "精选",
            Self::Following => "最近追剧",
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

    pub(crate) fn restore_browse_subpage(&mut self, tab: BrowseSubpage, cx: &mut Context<Self>) {
        let Route::List(page, state) = self.history.current() else {
            return;
        };
        if *page != tab.page() {
            return;
        }
        match (tab, &state.content) {
            (BrowseSubpage::Live(tab), PageContent::Live(state)) => {
                state.borrow_mut().select_tab(tab);
            }
            (BrowseSubpage::Anime(mode), PageContent::Pgc(state)) => {
                state.borrow_mut().select_mode(mode);
            }
            (BrowseSubpage::Film(tab), PageContent::Pgc(state)) => {
                state.borrow_mut().select_film_tab(tab);
            }
            (BrowseSubpage::Popular(tab), PageContent::HomeFeed(state)) => {
                state.borrow_mut().select_popular_tab(tab);
            }
            _ => return,
        }
        cx.notify();
    }
}
