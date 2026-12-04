use std::rc::{Rc, Weak};

use app_core::list::ListAction;
mod feed;
mod grid;
mod resize;

pub(crate) use feed::{HomeFeed, HomeFeeds, local_blocks, related_videos};
pub(crate) use grid::{BrowseCardLayout, CardGrid};
pub(crate) use resize::{BrowseResize, ReadingPage};

use resize::BrowsePane;


use gpui_kit::{
    Context, Div, ScrollEvent, Window,
    component::button::Button,
    div,
    prelude::*,
    px,
};

use crate::{
    MainView, PageContent, PageState,
    navigation::{
        Destination, HomeTab, Page,
        chrome::INSET,
    },
    pgc_browse::BrowseKind,
    ui::{self, Palette},
};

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
        if let PageContent::Settings {
            input, sections, ..
        } = &state.content
        {
            return self
                .settings_page(input, sections, state, width, palette, window, cx)
                .into_any_element();
        }
        let browse = matches!(
            page,
            Page::Home(_) | Page::Section(Destination::Anime | Destination::Live)
        );
        let pane = browse.then(|| BrowsePane::new(width, &self.settings));
        let can_resize = pane.is_some_and(BrowsePane::can_resize)
            && self.browse_resize_available(window, cx);
        if !can_resize {
            self.cancel_browse_resize();
        }
        let inner = pane.map_or(inner, |pane| self.browse_resize.width(pane, &self.settings));
        let grid = browse.then(|| CardGrid::browse(inner, &self.settings));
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
            .py(px(inset))
            .when(matches!(page, Page::Home(_)), |scroll| {
                scroll.on_scroll(cx.listener(move |view, event: &ScrollEvent, _, cx| {
                    let delta = event.delta.pixel_delta(px(24.)).y;
                    let Some(state) = view.current_page() else { return };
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
            .child(
                ui::scroll_area(&state.scroll, scroll)
                    .children(overlay),
            )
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
            HomeTab::Recommend | HomeTab::Popular | HomeTab::Ranking => self
                .feed_contents(tab, grid, palette, window, cx)
                .into_any_element(),
            HomeTab::Film => self
                .pgc_contents(BrowseKind::Film, grid, palette, window, cx)
                .into_any_element(),
        }
    }

}
