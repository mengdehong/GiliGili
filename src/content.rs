use media_core::playlist::Order;
mod feed;

pub(crate) use feed::{HomeFeed, HomeFeeds, local_blocks, related_videos};

use std::time::Duration;

use giligili::{
    bilibili::{
        Episode,
        links::{VideoId, VideoLink},
    },
    history::HistoryStore,
};
use gpui_kit::{
    Context, Div, ScrollEvent, Stateful, Window,
    assets::IconName,
    component::{
        Selectable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    px, rgb,
};

use crate::{
    MainView, PageContent, PageState, account_view,
    library_view::LibraryList,
    navigation::{Destination, HomeTab, Library, Page},
    pgc_browse::BrowseKind,
    ui::{self, Palette},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ListAction {
    All,
    Continue,
    Reverse,
}

impl ListAction {
    pub(crate) fn start(
        self,
        entries: &[Episode],
        selected: Option<usize>,
        reverse_from_first: bool,
        history: Option<&HistoryStore>,
    ) -> Option<(usize, Order, bool)> {
        let last = entries.len().checked_sub(1)?;
        let recent = || {
            let history = history?;
            entries
                .iter()
                .enumerate()
                .filter_map(|(index, episode)| {
                    let VideoId::Bv(bvid) = &episode.link.id else {
                        return None;
                    };
                    let (recency, point) = history.resume_with_recency(bvid).ok()??;
                    episode
                        .link
                        .part
                        .is_none_or(|part| part == point.part)
                        .then_some((recency, episode.link.part.is_some(), index))
                })
                .max_by_key(|&(recency, exact_part, _)| (recency, exact_part))
                .map(|(_, _, index)| index)
        };
        Some(match self {
            Self::All => (0, Order::Forward, true),
            Self::Continue => recent()
                .map(|index| (index, Order::Forward, false))
                .unwrap_or((0, Order::Forward, true)),
            Self::Reverse if reverse_from_first => (last, Order::Reverse, true),
            Self::Reverse => selected
                .or_else(recent)
                .map(|index| (index, Order::Reverse, false))
                .unwrap_or((last, Order::Reverse, true)),
        })
    }
}

pub(crate) fn list_playback_buttons<T: 'static>(
    palette: Palette,
    reverse: bool,
    on_click: impl Fn(&mut T, ListAction, &mut Window, &mut Context<T>) + Copy + 'static,
    cx: &Context<T>,
) -> [Stateful<Div>; 3] {
    [
        (ListAction::All, "list-play-all", "播放全部"),
        (ListAction::Continue, "list-continue", "继续播放"),
        (ListAction::Reverse, "list-reverse", "倒序播放"),
    ]
    .map(|(action, id, label)| {
        ui::button(palette, id, label, reverse && action == ListAction::Reverse)
            .on_click(cx.listener(move |view, _, window, cx| on_click(view, action, window, cx)))
    })
}

pub(crate) fn playback_link(episode: &Episode, from_beginning: bool) -> VideoLink {
    let mut link = episode.link.clone();
    if from_beginning {
        link.start = Some(Duration::ZERO);
    }
    link
}

impl MainView {
    pub fn page_view(
        &self,
        page: Page,
        state: &PageState,
        width: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let scale = self.settings.scale();
        let inset = if width / scale < 580. {
            12.
        } else {
            24. * scale
        };
        let inner = (width - 2. * inset).clamp(1., 1280. * scale);
        let body = match page {
            Page::Home(tab) => self.home(tab, inner, palette, cx).into_any_element(),
            Page::Section(Destination::Settings) => {
                let PageContent::Settings { input, .. } = &state.content else { unreachable!() };
                self.settings_page(input, palette, cx).into_any_element()
            }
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
            .children(match &state.content {
                PageContent::Settings { input, .. } => Some(self.settings_header(input, palette)),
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
                    .py_3()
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
                    .child(div().w_full().max_w(px(inner)).mx_auto().child(body)),
            )
    }

    fn home(
        &self,
        tab: HomeTab,
        width: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let tabs = div().flex().flex_wrap().gap_1().children(
            self.launch_navigation
                .home_tabs
                .iter()
                .filter(|entry| entry.visible)
                .map(|entry| {
                    let item = entry.item;
                    Button::new(("home-tab", item as usize))
                        .ghost()
                        .label(item.label())
                        .selected(tab == item)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.open_page(Page::Home(item), window, cx)
                        }))
                }),
        );
        let content = match tab {
            HomeTab::Recommend | HomeTab::Popular | HomeTab::Ranking => self
                .feed_contents(tab, width, palette, cx)
                .into_any_element(),
            HomeTab::Live => self.live_browse_contents(width, palette, cx).into_any_element(),
            HomeTab::Anime => self
                .pgc_contents(BrowseKind::Anime, width, palette, cx)
                .into_any_element(),
            HomeTab::Film => self
                .pgc_contents(BrowseKind::Film, width, palette, cx)
                .into_any_element(),
        };
        div().flex().flex_col().gap_3().child(tabs).child(content)
    }

    fn card_dimensions(&self, width: f32, home: bool) -> (f32, f32) {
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
        let (gap, card_width) = self.card_dimensions(width, false);
        div().flex().flex_col().gap_3()
            .child(div().flex().flex_wrap().gap_2()
                .child(Button::new("my-space").icon(IconName::CircleUser).label("我的主页")
                    .on_click(cx.listener(|view, _, window, cx| view.open_own_space(window, cx))))
                .child(self.account_button(cx))
                .child(Button::new("me-settings").icon(IconName::Settings).label("设置")
                    .on_click(cx.listener(|view, _, window, cx| view.navigate(Destination::Settings, window, cx)))))
            .child(div().flex().flex_wrap().gap(px(gap)).children(self.settings.library.iter().filter(|entry| entry.visible).map(|entry| {
                let item = entry.item;
                div().w(px(card_width)).p_2().rounded_lg().border_1().border_color(rgb(palette.border)).bg(rgb(palette.surface))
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

pub(crate) fn card_dimensions(
    width: f32,
    settings: &crate::preferences::Settings,
    home: bool,
) -> (f32, f32) {
    let minimum = if home {
        settings.home_card_width
    } else {
        settings.list_card_width
    };
    let scale = settings.scale();
    let gap = 12. * scale;
    let columns = if settings.wide_layout {
        ((width + gap) / (f32::from(minimum) * scale + gap))
            .floor()
            .max(1.)
    } else {
        1.
    };
    (
        gap,
        ((width - gap * (columns - 1.)) / columns).floor().max(1.),
    )
}
