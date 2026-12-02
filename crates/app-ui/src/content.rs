use app_core::list::ListAction;
mod feed;

pub(crate) use feed::{HomeFeed, HomeFeeds, local_blocks, related_videos};


use gpui_kit::{
    Context, Div, ScrollEvent, Window,
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
        scroll::ScrollableElement,
        tab::{Tab, TabBar},
    },
    div,
    prelude::*,
    px, rgb,
};

use crate::{
    MainView, PageContent, PageState, account_view,
    library_view::LibraryList,
    navigation::{
        Destination, HomeTab, Library, Page,
        chrome::{CARD_GAP, INSET},
    },
    pgc_browse::BrowseKind,
    ui::{self, Palette},
};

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
    pub fn page_view(
        &self,
        page: Page,
        state: &PageState,
        width: f32,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let scale = self.settings.scale();
        let inset = INSET * scale;
        let inner = (width - 2. * inset).max(1.);
        if let PageContent::Settings {
            input, sections, ..
        } = &state.content
        {
            return self
                .settings_page(input, sections, state, width, palette, cx)
                .into_any_element();
        }
        let body = match page {
            Page::Home(tab) => self
                .home(tab, inner, palette, window, cx)
                .into_any_element(),
            Page::Section(Destination::Me) => self.me(inner, palette, cx).into_any_element(),
            Page::Section(Destination::Anime) => self.pgc_contents(BrowseKind::Anime, inner, palette, cx).into_any_element(),
            Page::Section(Destination::Live) => self.live_browse_contents(inner, palette, cx).into_any_element(),
            Page::Section(_) => div().into_any_element(),
            Page::Offline => self.offline_page(palette, cx),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .children(match page {
                Page::Home(tab) => Some(self.home_tabs(tab, inner, palette, cx)),
                _ => None,
            })
            .children(match page {
                Page::Home(tab) => self.feed_status_bar(tab, palette, cx),
                _ => None,
            })
            .child(
                div()
                    .id(format!("{page:?}"))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&state.scroll)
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
                    .child(div().w_full().max_w(px(inner)).mx_auto().child(body))
                    .vertical_scrollbar(&state.scroll),
            )
            .into_any_element()
    }

    fn home_tabs(
        &self,
        tab: HomeTab,
        width: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> gpui_kit::Div {
        let items: Vec<_> = self
            .launch_navigation
            .home_tabs
            .iter()
            .filter(|entry| entry.visible)
            .map(|entry| entry.item)
            .collect();
        let selected = items
            .iter()
            .position(|item| *item == tab)
            .unwrap_or_default();
        let scale = self.settings.scale();
        div()
            .flex_none()
            .min_w_0()
            .px(px(INSET * scale))
            .border_b_1()
            .border_color(rgb(palette.border))
            .child(
                TabBar::new("home-tabs")
                    .underline()
                    .w_full()
                    .h(px(36. * scale))
                    .menu(width < 380. * scale)
                    .selected_index(selected)
                    .children(items.iter().map(|item| Tab::new().label(item.label())))
                    .suffix(self.home_feed_actions(tab, cx))
                    .on_click(cx.listener(move |view, index: &usize, window, cx| {
                        if let Some(tab) = items.get(*index) {
                            view.open_page(Page::Home(*tab), window, cx);
                        }
                    })),
            )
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
            HomeTab::Live => self.live_browse_contents(width, palette, cx).into_any_element(),
            HomeTab::Anime => self
                .pgc_contents(BrowseKind::Anime, width, palette, cx)
                .into_any_element(),
            HomeTab::Film => self
                .pgc_contents(BrowseKind::Film, width, palette, cx)
                .into_any_element(),
        }
    }

    fn card_dimensions(&self, width: f32, home: bool) -> CardGrid {
        card_dimensions(width, &self.settings, home)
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
        let grid = self.card_dimensions(width, false);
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

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct CardGrid {
    pub(crate) columns: u16,
    pub(crate) gap: f32,
    pub(crate) width: f32,
}

impl CardGrid {
    pub(crate) fn container(self) -> Div {
        div().grid().grid_cols(self.columns).w_full().gap_x(px(self.gap))
    }
}

pub(crate) fn card_dimensions(
    width: f32,
    settings: &crate::preferences::Settings,
    home: bool,
) -> CardGrid {
    let minimum = if home {
        settings.home_card_width
    } else {
        settings.list_card_width
    };
    let scale = settings.scale();
    let gap = CARD_GAP * scale;
    let columns = if settings.wide_layout {
        ((width + gap) / (f32::from(minimum) * scale + gap))
            .floor()
            .max(1.)
    } else {
        1.
    };
    CardGrid {
        columns: columns as u16,
        gap,
        width: ((width - gap * (columns - 1.)) / columns).max(1.),
    }
}
