use std::rc::{Rc, Weak};

use app_core::list::ListAction;
mod feed;
mod grid;
mod resize;

pub(crate) use feed::{HomeFeed, HomeFeeds, local_blocks, related_videos};
pub(crate) use grid::{BrowseCardLayout, CardGrid, GridSelection};
pub(crate) use resize::{BrowseResize, ReadingPage};

use resize::BrowsePane;

use gpui_kit::{
    App, ClipboardItem, Context, Div, ScrollEvent, Window,
    component::{
        button::Button,
        menu::{PopupMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rems, rgb,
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

pub(crate) fn browse_sections(controls: Option<impl IntoElement>, scale: f32) -> Div {
    let body = div().flex().flex_col();
    match controls {
        Some(controls) => {
            let spacing = rems(1.25);
            body.pt(spacing).gap(spacing).child(controls)
        }
        None => body.pt(px(INSET * scale)),
    }
}

pub(crate) fn copy_link_menu(
    link: String,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu {
    move |menu, _, _| {
        let link = link.clone();
        menu.item(PopupMenuItem::new("复制链接").on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
        }))
    }
}

pub(crate) enum PaginationTrigger {
    AtBottom,
    HalfViewportBeforeBottom,
}

pub(crate) fn list_playback_buttons<T: 'static>(
    reverse: bool,
    on_click: impl Fn(&mut T, ListAction, &mut Window, &mut Context<T>) + Copy + 'static,
    cx: &Context<T>,
) -> [Button; 3] {
    [
        (ListAction::All, "list-play-all", "播放全部"),
        (ListAction::Continue, "list-continue", "继续播放"),
        (ListAction::Reverse, "list-reverse", "倒序播放"),
    ]
    .map(|(action, id, label)| {
        ui::button(id, label, reverse && action == ListAction::Reverse)
            .on_click(cx.listener(move |view, _, window, cx| on_click(view, action, window, cx)))
    })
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
            return self.mine_page(tab, state, width, palette, cx);
        }
        let scale = self.settings.scale();
        let inset = INSET * scale;
        let inner = (width - 2. * inset).max(1.);
        if let Page::Settings(section) = page {
            return self
                .settings_page(section, state, width, palette, window, cx)
                .into_any_element();
        }
        let browse = matches!(
            page,
            Page::Home(_) | Page::Section(Destination::Anime | Destination::Live)
        );
        let pgc = matches!(
            page,
            Page::Home(HomeTab::Film) | Page::Section(Destination::Anime)
        );
        let pane = (browse && !pgc).then(|| BrowsePane::new(width, &self.settings));
        let can_resize =
            pane.is_some_and(BrowsePane::can_resize) && self.browse_resize_available(window, cx);
        if !can_resize {
            self.cancel_browse_resize();
        }
        let inner = pane.map_or(inner, |pane| self.browse_resize.width(pane, &self.settings));
        let grid = browse.then(|| {
            if pgc {
                CardGrid::pgc(inner, &self.settings)
            } else if let PageContent::HomeFeed(feed) = &state.content {
                feed.borrow_mut().grid(inner, &self.settings)
            } else {
                CardGrid::browse(inner, &self.settings)
            }
        });
        let body = match (page, grid) {
            (Page::Home(tab), Some(grid)) => {
                self.home(tab, grid, palette, window, cx).into_any_element()
            }
            (Page::Section(Destination::Anime), Some(grid)) => self
                .pgc_contents(BrowseKind::Anime, grid, palette, window, cx)
                .into_any_element(),
            (Page::Section(Destination::Live), Some(grid)) => self
                .live_browse_contents(grid, palette, window, cx)
                .into_any_element(),
            _ => div().into_any_element(),
        };
        let overlay = match (pane, grid) {
            (Some(pane), Some(grid)) if pane.can_resize() => Some(self.browse_resize_overlay(
                pane,
                inner,
                grid,
                can_resize,
                &state.scroll,
                palette,
                window,
                cx,
            )),
            _ => None,
        };
        let scroll = div()
            .id(format!("{page:?}"))
            .px(px(inset))
            .pb(px(inset))
            .when(!browse, |scroll| scroll.pt(px(inset)))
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
            .child(div().w_full().max_w(px(inner)).mx_auto().child(body));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .children(match page {
                Page::Home(tab) => self
                    .feed_status_bar(tab, palette, cx)
                    .map(|bar| bar.w_full().max_w(px(inner)).mx_auto()),
                _ => None,
            })
            .child(ui::scroll_area(&state.scroll, scroll).children(overlay))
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
