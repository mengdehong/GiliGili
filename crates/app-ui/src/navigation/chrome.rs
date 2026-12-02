use app_core::accounts::{Identity, Purpose};
use gpui_kit::{
    Anchor, Context, Div, ElementId, FontWeight, Stateful,
    assets::IconName,
    component::{
        Disableable, Icon, Selectable, Sizable, Size,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
        popover::Popover,
    },
    div,
    prelude::*,
    px, rgb,
};

use super::{Destination, HomeTab, Page, Route};
use crate::{
    APP_NAME, MainView, account_view, application,
    incognito::Incognito,
    messages_view,
    preferences::NavigationLayout,
    ui::{self, Palette},
};

pub(crate) const INSET: f32 = 24.;
pub(crate) const CARD_GAP: f32 = 16.;
pub(crate) const TOP_HEIGHT: f32 = 48.;
pub(crate) const BOTTOM_HEIGHT: f32 = 56.;
const SIDEBAR: f32 = 160.;
const COMPACT_SIDEBAR: f32 = 52.;

pub(crate) fn content_width(width: f32, scale: f32) -> f32 {
    (width / scale - 2. * INSET).max(1.)
}

#[derive(Clone)]
struct IdentityLabel {
    identity: Identity,
    name: String,
}

pub(crate) struct AccountLabels([IdentityLabel; 4]);

impl AccountLabels {
    pub(crate) fn read(cx: &gpui_kit::App) -> Self {
        let store = application(cx).accounts().ok();
        let accounts = store.as_ref().and_then(|store| store.accounts().ok());
        Self(Purpose::ALL.map(|purpose| {
            let identity = store
                .as_ref()
                .and_then(|store| store.selected(purpose).ok())
                .unwrap_or_default();
            let name = match identity {
                Identity::Guest if purpose == Purpose::Main => "游客".to_owned(),
                Identity::Guest => "匿名".to_owned(),
                Identity::Saved(uid) => accounts
                    .as_ref()
                    .and_then(|accounts| accounts.iter().find(|account| account.mid == uid))
                    .map_or_else(|| format!("UID {uid}"), |account| account.name.clone()),
            };
            IdentityLabel { identity, name }
        }))
    }

    fn label(&self, purpose: Purpose) -> &IdentityLabel {
        &self.0[Purpose::ALL
            .iter()
            .position(|item| *item == purpose)
            .unwrap()]
    }

    pub(crate) fn distinct(&self, purpose: Purpose) -> Option<&str> {
        let current = self.label(purpose);
        (current.identity != self.label(Purpose::Main).identity
            || current.identity == Identity::Guest)
            .then_some(current.name.as_str())
    }
}

impl MainView {
    pub(crate) fn sidebar_width(&self, viewport: f32) -> Option<f32> {
        if self.settings.navigation.layout == NavigationLayout::Bottom {
            return None;
        }
        let scale = self.settings.scale();
        let expanded_at =
            SIDEBAR + 2. * INSET + 3. * f32::from(self.settings.home_card_width) + 2. * CARD_GAP;
        let width = if self.launch_navigation.sidebar_icons_only || viewport < expanded_at * scale {
            COMPACT_SIDEBAR
        } else {
            SIDEBAR
        };
        Some(width * scale)
    }

    pub(crate) fn navigation_bar(
        &self,
        active: Option<Destination>,
        sidebar: Option<f32>,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let scale = self.settings.scale();
        let mut destinations: Vec<_> = self
            .launch_navigation
            .destinations
            .iter()
            .filter(|entry| entry.visible)
            .map(|entry| entry.item)
            .collect();
        let chrome = div()
            .flex()
            .flex_none()
            .bg(rgb(palette.chrome))
            .border_color(rgb(palette.border));
        if let Some(width) = sidebar {
            let compact = width < SIDEBAR * scale;
            destinations.retain(|destination| *destination != Destination::Settings);
            return chrome
                .w(px(width))
                .border_r_1()
                .flex_col()
                .min_h_0()
                .gap(px(4. * scale))
                .p(px(8. * scale))
                .child(
                    div()
                        .id("sidebar-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(4. * scale))
                        .children(destinations.into_iter().map(|destination| {
                            self.navigation_item(destination, active, compact, false, palette, cx)
                        })),
                )
                .child(self.navigation_item(
                    Destination::Settings,
                    active,
                    compact,
                    false,
                    palette,
                    cx,
                ));
        }

        let overflow = if destinations.len() > 5 {
            destinations.split_off(4)
        } else {
            Vec::new()
        };
        let overflow_selected = active.is_some_and(|active| overflow.contains(&active));
        let weak = cx.weak_entity();
        chrome
            .w_full()
            .h(px(BOTTOM_HEIGHT * scale))
            .border_t_1()
            .track_focus(&self.bottom_navigation_focus)
            .children(destinations.into_iter().map(|destination| {
                self.navigation_item(destination, active, false, true, palette, cx)
            }))
            .when(!overflow.is_empty(), |bar| {
                bar.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .relative()
                        .child(
                            nav_button(
                                "navigation-more",
                                IconName::Ellipsis,
                                "更多",
                                overflow_selected,
                                false,
                                true,
                                scale,
                                palette,
                            )
                            .dropdown_menu_with_anchor(
                                Anchor::BottomRight,
                                move |mut menu, _, _| {
                                    for &destination in &overflow {
                                        let weak = weak.clone();
                                        menu = menu.item(
                                            PopupMenuItem::new(destination.label())
                                                .icon(destination.icon())
                                                .on_click(move |_, window, cx| {
                                                    let _ = weak.update(cx, |view, cx| {
                                                        view.navigate(destination, window, cx)
                                                    });
                                                }),
                                        );
                                    }
                                    menu
                                },
                            ),
                        )
                        .children(overflow_selected.then(|| marker(true, scale, palette))),
                )
            })
    }

    fn navigation_item(
        &self,
        destination: Destination,
        active: Option<Destination>,
        compact: bool,
        bottom: bool,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let scale = self.settings.scale();
        let selected = active == Some(destination);
        let unread = if destination == Destination::Messages {
            self.messages.read(cx).badge(self.settings.messages)
        } else {
            0
        };
        let label = messages_view::count_label(destination.label(), unread);
        div()
            .relative()
            .when(bottom, |item| item.flex_1().min_w_0().h_full())
            .when(!bottom, |item| item.w_full().flex_none())
            .child(
                nav_button(
                    ("navigate", destination as usize),
                    destination.icon(),
                    destination.label(),
                    selected,
                    compact,
                    bottom,
                    scale,
                    palette,
                )
                .accessibility_label(label)
                .on_click(
                    cx.listener(move |view, _, window, cx| view.navigate(destination, window, cx)),
                ),
            )
            .children(selected.then(|| marker(bottom, scale, palette)))
            .children((unread > 0).then(|| Self::message_badge(unread)))
    }

    pub(crate) fn toolbar(
        &self,
        page: Option<Page>,
        viewport: f32,
        fused: bool,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let scale = self.settings.scale();
        let size = 32. * scale;
        let narrow = viewport < 760. * scale;
        let show_title = !narrow || !fused;
        let section = match page {
            Some(Page::Home(_)) => APP_NAME,
            Some(page) => page.title(),
            None => match self.history.current() {
                Route::Comments(_) => "内容详情",
                Route::Article { .. } => "图文阅读",
                Route::PgcReviews(_) => "作品评价",
                Route::Dynamics { .. } => Destination::Dynamics.label(),
                Route::Detail { view, .. } => view.read(cx).page_title(),
                Route::Live { .. } => "直播间",
                Route::Space { .. } => "用户空间",
                Route::Library { view, .. } => view.read(cx).title(),
                Route::Favorites { view, .. } => view.read(cx).title(),
                _ => APP_NAME,
            },
        };
        let history = div()
            .flex()
            .items_center()
            .gap(px(4. * scale))
            .when(show_title, |row| {
                row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .mr(px(8. * scale))
                        .font_weight(FontWeight::MEDIUM)
                        .child(section),
                )
            })
            .child(
                Self::icon_button("go-back", IconName::ArrowLeft, "后退", size)
                    .disabled(!self.history.can_go(-1))
                    .on_click(cx.listener(|view, _, window, cx| view.travel(-1, window, cx))),
            )
            .child(
                Self::icon_button("go-forward", IconName::ArrowRight, "前进", size)
                    .disabled(!self.history.can_go(1))
                    .on_click(cx.listener(|view, _, window, cx| view.travel(1, window, cx))),
            );

        let search = if narrow || page == Some(Page::Section(Destination::Search)) {
            Self::icon_button("global-search", IconName::Search, "搜索", size)
                .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::Search), cx))
                .into_any_element()
        } else {
            div()
                .w(px((viewport * 0.34).min(360. * scale)))
                .flex_none()
                .child(
                    ui::input(&self.toolbar_search, palette)
                        .prefix(Icon::new(IconName::Search).size(px(16. * scale)))
                        .h(px(32. * scale))
                        .accessibility_id("global-search"),
                )
                .into_any_element()
        };

        let weak = cx.weak_entity();
        let actions = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(4. * scale))
            .when_some(
                page.and_then(|page| match page {
                    Page::Home(tab) if tab.has_feed() && self.settings.home_refresh => Some(tab),
                    _ => None,
                }),
                |actions, tab| {
                    actions.child(
                        Self::icon_button("home-refresh", IconName::RefreshCw, "刷新首页", size)
                            .on_click(
                                cx.listener(move |view, _, _, cx| view.refresh_home_tab(tab, cx)),
                            ),
                    )
                },
            )
            .when(
                cx.global::<Incognito>().is_enabled()
                    || page == Some(Page::Section(Destination::Me)),
                |actions| actions.child(self.incognito_button(viewport, cx)),
            )
            .child(
                Self::icon_button("window-actions", IconName::Ellipsis, "窗口操作", size)
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        let for_file = weak.clone();
                        let for_window = weak.clone();
                        menu.item(
                            PopupMenuItem::new("打开本地视频")
                                .icon(IconName::FolderOpen)
                                .on_click(move |_, window, cx| {
                                    let _ = for_file
                                        .update(cx, |view, cx| view.open_local_file(window, cx));
                                }),
                        )
                        .item(
                            PopupMenuItem::new("新窗口").icon(IconName::Plus).on_click(
                                move |_, _, cx| {
                                    let _ = for_window.update(cx, |view, cx| view.open_window(cx));
                                },
                            ),
                        )
                    }),
            )
            .child(self.account_status(page, narrow, palette, cx));

        div()
            .id("page-toolbar")
            .w_full()
            .h(px(TOP_HEIGHT * scale))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8. * scale))
            .px(px(8. * scale))
            .when(!fused, |row| {
                row.bg(rgb(palette.chrome))
                    .border_b_1()
                    .border_color(rgb(palette.border))
            })
            .child(div().flex_1().min_w_0().child(history))
            .when(fused, |row| {
                row.child(div().w(px(48.)).h(px(32.)).flex_none())
            })
            .child(search)
            .child(div().flex_1().min_w_0().child(actions))
    }

    fn account_status(
        &self,
        page: Option<Page>,
        narrow: bool,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Popover {
        let main = self.account_labels.label(Purpose::Main);
        let purpose = match self.history.current() {
            Route::Detail { .. } | Route::Live { .. } => Some(Purpose::Playback),
            Route::Library { view, .. }
                if view.read(cx).title() == super::Library::History.label() =>
            {
                Some(Purpose::History)
            }
            _ if matches!(
                page,
                Some(Page::Home(HomeTab::Recommend) | Page::Section(Destination::Search))
            ) =>
            {
                Some(Purpose::Recommendations)
            }
            _ => None,
        };
        let use_label = purpose.and_then(|purpose| {
            let label = self.account_labels.distinct(purpose)?;
            let name = if purpose == Purpose::Recommendations {
                "推荐"
            } else {
                purpose.label()
            };
            Some(if narrow && label != "匿名" {
                name.to_owned()
            } else {
                format!("{name} · {label}")
            })
        });
        let account = main.name.clone();
        let size = 32. * self.settings.scale();
        let trigger = Button::new("toolbar-account-trigger")
            .ghost()
            .icon(Icon::new(IconName::CircleUser).size(px(16. * self.settings.scale())))
            .with_size(Size::Size(px(size)))
            .accessibility_label(format!("账号与登录，{account}"))
            .tooltip(format!("账号与登录 · {account}"))
            .when(!narrow || main.identity == Identity::Guest, |button| {
                button.child(div().max_w(px(88.)).truncate().child(account))
            })
            .children(use_label.map(|text| ui::badge(palette, text, None, true)));
        let labels = self.account_labels.0.clone();
        let weak = cx.weak_entity();
        Popover::new("toolbar-account")
            .anchor(Anchor::TopRight)
            .rounded(px(6.))
            .content(move |_, _, _| {
                let weak = weak.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .w(px(264.))
                    .p_1()
                    .child(
                        div()
                            .text_size(px(16.))
                            .line_height(px(24.))
                            .font_weight(FontWeight::MEDIUM)
                            .child("当前身份"),
                    )
                    .children(
                        Purpose::ALL
                            .into_iter()
                            .zip(&labels)
                            .map(|(purpose, label)| {
                                div()
                                    .flex()
                                    .justify_between()
                                    .items_center()
                                    .gap_2()
                                    .min_h(px(28.))
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(rgb(palette.muted))
                                            .flex_none()
                                            .child(purpose.label()),
                                    )
                                    .child(div().truncate().child(label.name.clone()))
                            }),
                    )
                    .child(
                        Button::new("manage-toolbar-accounts")
                            .primary()
                            .label(if labels[0].identity == Identity::Guest {
                                "登录或管理账号"
                            } else {
                                "管理账号用途"
                            })
                            .on_click(move |_, _, cx| {
                                let _ = weak.update(cx, |view, cx| {
                                    account_view::open_or_focus(&mut view.account_window, cx)
                                });
                            }),
                    )
            })
            .trigger(trigger)
    }

    pub(crate) fn icon_button(
        id: impl Into<ElementId>,
        icon: IconName,
        label: &'static str,
        size: f32,
    ) -> Button {
        Button::new(id)
            .ghost()
            .with_size(Size::Size(px(size)))
            .icon(Icon::new(icon).size(px(size * 0.5)))
            .tooltip(label)
            .accessibility_label(label)
    }

    fn message_badge(count: u64) -> Div {
        div()
            .absolute()
            .top_0()
            .right_0()
            .min_w(px(16.))
            .px_1()
            .rounded(px(4.))
            .bg(rgb(ui::ACCENT))
            .text_size(px(11.))
            .line_height(px(16.))
            .text_center()
            .text_color(rgb(ui::ACCENT_INK))
            .child(if count > 99 {
                "99+".into()
            } else {
                count.to_string()
            })
    }
}

fn nav_button(
    id: impl Into<ElementId>,
    icon: IconName,
    label: &'static str,
    selected: bool,
    compact: bool,
    bottom: bool,
    scale: f32,
    palette: Palette,
) -> Button {
    let content = div()
        .flex()
        .items_center()
        .gap(px(if bottom { 2. } else { 8. } * scale))
        .when(bottom, |content| content.flex_col())
        .when(!compact && !bottom, |content| content.w_full())
        .child(Icon::new(icon).with_size(Size::Size(px(16. * scale))))
        .when(!compact, |content| {
            content.child(
                div()
                    .text_size(px(13. * scale))
                    .line_height(px(18. * scale))
                    .whitespace_nowrap()
                    .child(label),
            )
        });
    Button::new(id)
        .ghost()
        .selected(selected)
        .w_full()
        .h(px(if bottom { BOTTOM_HEIGHT } else { 36. } * scale))
        .px(px(if compact || bottom { 0. } else { 12. } * scale))
        .rounded(px(if bottom { 0. } else { 4. }))
        .when(!compact && !bottom, |button| button.justify_start())
        .when(selected, |button| {
            button
                .bg(rgb(palette.selection))
                .text_color(rgb(palette.accent))
        })
        .tooltip(label)
        .tooltip_show_delay(std::time::Duration::from_millis(400))
        .accessibility_label(label)
        .child(content)
}

fn marker(bottom: bool, scale: f32, palette: Palette) -> Div {
    div()
        .absolute()
        .bg(rgb(palette.accent))
        .when(bottom, |mark| {
            mark.top(px(4. * scale))
                .left_1_2()
                .ml(px(-12. * scale))
                .w(px(24. * scale))
                .h(px(2. * scale))
        })
        .when(!bottom, |mark| {
            mark.left_0()
                .top(px(6. * scale))
                .bottom(px(6. * scale))
                .w(px(2. * scale))
        })
}
