use std::rc::{Rc, Weak};

mod feed;
mod grid;
mod resize;

pub(crate) use feed::{HomeFeed, HomeFeeds, local_blocks, related_videos};
pub(crate) use grid::{BrowseCardLayout, CardGrid, GridSelection};
pub(crate) use resize::{BrowseResize, ReadingPage};

use gpui_kit::{
    App, Context, Div, ScrollEvent, Window, assets::IconName, component::menu::PopupMenu, div,
    prelude::*, px, rgb,
};

use crate::{
    MainView, PageContent, PageState,
    navigation::{Destination, HomeTab, Page, Route, chrome::INSET},
    pgc_browse::BrowseKind,
    shortcuts::GridCommand,
    ui::{self, Palette},
};

pub(crate) fn adjacent_category<T: Copy + Eq>(
    categories: &[T],
    active: T,
    next: bool,
) -> Option<T> {
    let index = categories.iter().position(|category| *category == active)?;
    let target = if next {
        index + 1
    } else {
        index.checked_sub(1)?
    };
    categories.get(target).copied()
}

pub(crate) fn selection_outline(palette: Palette) -> Div {
    div()
        .absolute()
        .inset_0()
        .border_2()
        .border_color(rgb(palette.accent))
        .rounded(px(4.))
}

pub(crate) fn plain_browse_grid(scale: f32) -> Div {
    div().flex().flex_col().pt(px(INSET * scale))
}

pub(crate) fn copy_link_menu(
    link: String,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu {
    move |menu, _, _| {
        let link = link.clone();
        menu.item(ui::feedback::copy_text_item("复制链接", link))
    }
}

pub(crate) enum PaginationTrigger {
    AtBottom,
    HalfViewportBeforeBottom,
    OneViewportBeforeBottom,
}

impl MainView {
    pub(crate) fn browse_grid_available(&self, command: GridCommand, cx: &App) -> bool {
        match self.history.current() {
            Route::List(Page::Home(tab), _) if tab.has_feed() => {
                self.home_grid_available(*tab, command)
            }
            Route::List(Page::Home(HomeTab::Film), _) => {
                self.pgc_grid_available(BrowseKind::Film, command)
            }
            Route::List(Page::Section(Destination::Anime), _) => {
                self.pgc_grid_available(BrowseKind::Anime, command)
            }
            Route::List(Page::Section(Destination::Live), _) => self.live_grid_available(command),
            Route::List(Page::Section(Destination::Search), page) => {
                matches!(&page.content, PageContent::Search { view, .. } if view.read(cx).grid_available(command, cx))
            }
            _ => false,
        }
    }

    pub(crate) fn navigate_browse_grid(
        &mut self,
        command: GridCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.history.current() {
            Route::List(Page::Home(tab), _) if tab.has_feed() => {
                self.navigate_home_feed(*tab, command, window, cx)
            }
            Route::List(Page::Home(HomeTab::Film), _) => {
                self.navigate_pgc_grid(BrowseKind::Film, command, window, cx)
            }
            Route::List(Page::Section(Destination::Anime), _) => {
                self.navigate_pgc_grid(BrowseKind::Anime, command, window, cx)
            }
            Route::List(Page::Section(Destination::Live), _) => {
                self.navigate_live_grid(command, window, cx)
            }
            Route::List(Page::Section(Destination::Search), page) => {
                let PageContent::Search { view, .. } = &page.content else {
                    return false;
                };
                view.update(cx, |view, cx| view.navigate_grid(command, window, cx))
            }
            _ => false,
        }
    }

    pub(crate) fn active_page(&self, visit: &Weak<PageState>) -> Option<Rc<PageState>> {
        visit.upgrade().filter(|page| {
            self.current_page()
                .is_some_and(|active| Rc::ptr_eq(active, page))
        })
    }

    pub(crate) fn on_list_near_bottom(
        &self,
        list: Div,
        trigger: PaginationTrigger,
        cx: &Context<Self>,
        append: impl FnOnce(&mut Self, &Rc<PageState>, &mut Context<Self>) + Clone + 'static,
    ) -> Div {
        let Some(page) = self.current_page() else {
            return list;
        };
        let visit = Rc::downgrade(page);
        let view = cx.weak_entity();
        let bottom_threshold = px(24. * self.settings.scale());
        list.on_children_prepainted(move |children, window, cx| {
            let viewport = window.content_mask().bounds;
            let threshold = match trigger {
                PaginationTrigger::AtBottom => bottom_threshold,
                PaginationTrigger::HalfViewportBeforeBottom => {
                    (viewport.size.height / 2.).max(bottom_threshold)
                }
                PaginationTrigger::OneViewportBeforeBottom => viewport.size.height,
            };
            if viewport.size.height <= px(0.)
                || children
                    .last()
                    .is_some_and(|bounds| bounds.bottom() > viewport.bottom() + threshold)
            {
                return;
            }
            let append = append.clone();
            let visit = visit.clone();
            let view = view.clone();
            window.defer(cx, move |_, cx| {
                let _ = view.update(cx, |view, cx| {
                    if let Some(page) = view.active_page(&visit) {
                        append(view, &page, cx);
                    }
                });
            });
        })
    }

    pub fn page_view(
        &mut self,
        page: Page,
        state: &PageState,
        width: f32,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if let Page::Mine(tab) = page {
            return self.mine_page(tab, state, width, palette, window, cx);
        }
        if let Page::Settings(section) = page {
            return self
                .settings_page(section, state, width, palette, window, cx)
                .into_any_element();
        }
        if !matches!(
            page,
            Page::Home(_) | Page::Section(Destination::Anime | Destination::Live)
        ) {
            return div().into_any_element();
        }

        let inset = px(INSET * self.settings.scale());
        let pane = self.grid_pane(width, window, cx);
        let inner = pane.width();
        let grid = match (page, &state.content) {
            (Page::Home(HomeTab::Film) | Page::Section(Destination::Anime), _) => {
                CardGrid::pgc(inner, &self.settings)
            }
            (_, PageContent::HomeFeed(feed)) => feed.borrow_mut().grid(inner, &self.settings),
            _ => CardGrid::browse(inner, &self.settings),
        };
        let body = match page {
            Page::Home(tab) => self.home(tab, grid, palette, window, cx),
            Page::Section(Destination::Anime) => self
                .pgc_contents(BrowseKind::Anime, grid, palette, window, cx)
                .into_any_element(),
            Page::Section(Destination::Live) => self
                .live_browse_contents(grid, palette, window, cx)
                .into_any_element(),
            _ => unreachable!(),
        };
        let recommended = page == Page::Home(HomeTab::Recommend);
        let scroll = div()
            .id(format!("{page:?}"))
            .pb(inset)
            .when(matches!(page, Page::Home(_)), |scroll| {
                scroll.on_scroll(cx.listener(move |view, event: &ScrollEvent, _, cx| {
                    let delta = event.delta.pixel_delta(px(24.)).y;
                    let Some(state) = view.current_page() else {
                        return;
                    };
                    let hide = state.scroll.max_offset().y > px(16.) && delta <= px(-2.);
                    if (hide || delta >= px(2.)) && state.chrome_hidden.get() != hide {
                        state.chrome_hidden.set(hide);
                        cx.notify();
                    }
                }))
            })
            .child(
                pane.column()
                    .when(recommended, |column| {
                        column.relative().child(ui::browse::section_divider(
                            div().absolute().top(inset / 2.).left_0().right_0(),
                            palette,
                        ))
                    })
                    .child(body),
            );
        let show_actions = recommended && ui::browse::scroll_actions_visible(&state.scroll);
        let scroll_area = ui::scroll_area(&state.scroll, scroll).when(recommended, |scroll_area| {
            let scroll = state.scroll.clone();
            let view = cx.entity_id();
            scroll_area.on_children_prepainted(move |_, window, _| {
                if ui::browse::scroll_actions_visible(&scroll) != show_actions {
                    window.on_next_frame(move |_, cx| cx.notify(view));
                }
            })
        });
        let content = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .children(match page {
                Page::Home(tab) => self
                    .feed_status_bar(tab, palette, cx)
                    .map(|bar| pane.column().child(bar)),
                _ => None,
            })
            .child(scroll_area)
            .when(show_actions, |content| {
                content.child(ui::browse::scroll_actions(
                    palette,
                    Some(
                        ui::page::icon_button("refresh-recommendations", IconName::RefreshCw, "换一批")
                            .label("换一批")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.refresh_home_tab(HomeTab::Recommend, cx)
                            })),
                    ),
                    ui::page::icon_button("feed-scroll-top", IconName::ArrowUp, "回到顶部")
                        .on_click(cx.listener(|view, _, _, cx| {
                            if let Some(page) = view.current_page() {
                                page.reset_scroll();
                            }
                            cx.notify();
                        })),
                    cx,
                ))
            })
            .children(match page {
                Page::Section(Destination::Anime) => self.follow_feedback(palette, cx),
                _ => None,
            });
        self.grid_surface(pane, grid, &state.scroll, content, palette, window, cx)
            .into_any_element()
    }

    fn home(
        &self,
        tab: HomeTab,
        grid: CardGrid,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> gpui_kit::AnyElement {
        match tab {
            HomeTab::Recommend | HomeTab::Popular => self
                .feed_contents(tab, grid, palette, window, cx)
                .into_any_element(),
            HomeTab::Film => self
                .pgc_contents(BrowseKind::Film, grid, palette, window, cx)
                .into_any_element(),
        }
    }
}
