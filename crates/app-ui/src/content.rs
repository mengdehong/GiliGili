use std::rc::{Rc, Weak};

use app_core::list::ListAction;
mod feed;
mod grid;

pub(crate) use feed::{HomeFeed, HomeFeeds, local_blocks, related_videos};
pub(crate) use grid::{BrowseCardLayout, CardGrid};


use gpui_kit::{
    Context, Div, ScrollEvent, Window,
    assets::IconName,
    component::button::{Button, ButtonVariants},
    div,
    prelude::*,
    px, rgb,
};

use crate::{
    MainView, PageContent, PageState, account_view,
    library_view::LibraryList,
    navigation::{
        Destination, HomeTab, Library, Page,
        chrome::INSET,
    },
    pgc_browse::BrowseKind,
    ui::{self, Palette},
};

const MAX_BROWSE_WIDTH: f32 = 1280.;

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
        &self,
        page: Page,
        state: &PageState,
        width: f32,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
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
        let body_width = match page {
            Page::Home(_) | Page::Section(Destination::Anime | Destination::Live) => {
                inner.min(MAX_BROWSE_WIDTH * scale)
            }
            _ => inner,
        };
        let body = match page {
            Page::Home(tab) => self
                .home(tab, body_width, palette, window, cx)
                .into_any_element(),
            Page::Section(Destination::Me) => self.me(inner, palette, cx).into_any_element(),
            Page::Section(Destination::Anime) => self
                .pgc_contents(BrowseKind::Anime, body_width, palette, window, cx)
                .into_any_element(),
            Page::Section(Destination::Live) => self
                .live_browse_contents(body_width, palette, window, cx)
                .into_any_element(),
            Page::Section(_) => div().into_any_element(),
            Page::Offline => self.offline_page(palette, cx),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .children(match page {
                Page::Home(tab) => self.feed_status_bar(tab, palette, cx),
                _ => None,
            })
            .child(ui::scroll_area(
                &state.scroll,
                div()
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
                    .child(div().w_full().max_w(px(body_width)).mx_auto().child(body)),
            ))
            .into_any_element()
    }

    fn home(
        &self,
        tab: HomeTab,
        width: f32,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> gpui_kit::AnyElement {
        match tab {
            HomeTab::Recommend | HomeTab::Popular | HomeTab::Ranking => self
                .feed_contents(tab, width, palette, window, cx)
                .into_any_element(),
            HomeTab::Live => self
                .live_browse_contents(width, palette, window, cx)
                .into_any_element(),
            HomeTab::Anime => self
                .pgc_contents(BrowseKind::Anime, width, palette, window, cx)
                .into_any_element(),
            HomeTab::Film => self
                .pgc_contents(BrowseKind::Film, width, palette, window, cx)
                .into_any_element(),
        }
    }

    fn account_button(&self, cx: &Context<Self>) -> Button {
        Button::new("accounts")
            .label("账号与登录")
            .icon(IconName::CircleUser)
            .on_click(cx.listener(|view, _, _, cx| {
                account_view::open_or_focus(&mut view.account_window, cx)
            }))
    }

    fn me(&self, width: f32, palette: Palette, cx: &Context<Self>) -> impl IntoElement {
        let grid = CardGrid::list(width, &self.settings);
        div().flex().flex_col().gap_3()
            .child(div().flex().flex_wrap().gap_2()
                .child(Button::new("my-space").icon(IconName::CircleUser).label("我的主页")
                    .on_click(cx.listener(|view, _, window, cx| view.open_own_space(window, cx))))
                .child(self.account_button(cx))
                .child(Button::new("me-settings").icon(IconName::Settings).label("设置")
                    .on_click(cx.listener(|view, _, window, cx| view.navigate(Destination::Settings, window, cx)))))
            .child(grid.container().gap_y(px(grid.gap)).children(self.settings.library.iter().filter(|entry| entry.visible).map(|entry| {
                let item = entry.item;
                div().w_full().min_w_0().p_2().rounded_lg().border_1().border_color(rgb(palette.border)).bg(rgb(palette.surface))
                    .child(Button::new(("library", item as usize)).ghost().icon(item.icon()).label(item.label())
                        .w_full().justify_start()
                        .on_click(cx.listener(move |view, _, window, cx| {
                            match item {
                                Library::Offline => view.open_page(Page::Offline, window, cx),
                                Library::History => view.open_library(LibraryList::History, window, cx),
                                Library::WatchLater => view.open_library(LibraryList::WatchLater, window, cx),
                                Library::Favorites => view.open_favorites(crate::favorites_view::Location::Favorites, window, cx),
                                Library::Subscriptions => view.open_favorites(crate::favorites_view::Location::Subscriptions, window, cx),
                            }
                        })))
            })))
    }
}
