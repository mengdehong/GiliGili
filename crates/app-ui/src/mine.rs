mod blacklist;

pub(crate) use blacklist::Blacklist;

use app_core::{RequestError, accounts::Purpose, links::SpaceLink};
use gpui_kit::{
    Anchor, AnyElement, Context, Div, Entity, FontWeight, Subscription, Window,
    assets::IconName,
    component::{
        Icon,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};

use crate::{
    MainView, PageContent, PageState, Settings,
    account_view::{self, AccountChanges},
    favorites_view::Location,
    library_view::LibraryList,
    navigation::{
        Library, MineTab, Page, Route,
        chrome::{INSET, content_width},
    },
    offline_view::CachePage,
    relations_view::{OwnRelationsTab, RelationsEvent, RelationsView},
    space_view::SpaceView,
    ui::{self, Notice, Palette, secondary_sidebar},
};

pub(crate) struct Layout {
    tab: MineTab,
    sidebar: Option<f32>,
    scale: f32,
}

impl Layout {
    pub(crate) fn new(tab: MineTab, width: f32, scale: f32) -> Self {
        Self {
            tab,
            sidebar: secondary_sidebar::width(content_width(width, scale), None),
            scale,
        }
    }

    pub(crate) fn detail_width(&self, width: f32) -> f32 {
        self.sidebar
            .map_or(width, |sidebar| width - (sidebar + INSET) * self.scale)
    }
}

pub(crate) struct AccountPage {
    revision: u64,
    view: Result<Option<AccountPageView>, RequestError>,
}

enum AccountPageView {
    Profile {
        view: Entity<SpaceView>,
        _events: Subscription,
    },
    Connections {
        view: Entity<RelationsView>,
        _events: Subscription,
    },
}

impl Settings {
    pub(crate) fn mine_library(&self) -> impl Iterator<Item = MineTab> + '_ {
        self.library
            .iter()
            .filter(|entry| entry.visible)
            .map(|entry| MineTab::Library(entry.item))
    }

    pub(crate) fn mine_tabs(&self) -> impl Iterator<Item = MineTab> + '_ {
        self.mine_library().chain(MineTab::PERSONAL_SPACE)
    }

    pub(crate) fn mine_start(&self) -> MineTab {
        let preferred = self.navigation.mine_start;
        if self.mine_tabs().any(|tab| tab == preferred) {
            preferred
        } else {
            self.mine_library().next().unwrap_or(MineTab::Profile)
        }
    }
}

impl MainView {
    pub(crate) fn mine_content(
        tab: MineTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PageContent {
        match tab {
            MineTab::Library(Library::History) => {
                Self::library_content(LibraryList::History, window, cx)
            }
            MineTab::Library(Library::WatchLater) => {
                Self::library_content(LibraryList::WatchLater, window, cx)
            }
            MineTab::Library(Library::Favorites | Library::Subscriptions) => {
                let location = if tab == MineTab::Library(Library::Favorites) {
                    Location::Favorites
                } else {
                    Location::Subscriptions
                };
                let (view, events) = Self::favorites_view(location, window, cx);
                PageContent::Favorites {
                    view,
                    _events: events,
                }
            }
            MineTab::Library(Library::Offline) => PageContent::Offline(CachePage::new(window, cx)),
            MineTab::Profile | MineTab::Connections => PageContent::MineAccount(Default::default()),
            MineTab::Blacklist => PageContent::MineBlacklist,
        }
    }

    pub(crate) fn refresh_mine_account(
        &self,
        entering: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Route::List(Page::Mine(tab), page) = self.history.current() else {
            return;
        };
        let PageContent::MineAccount(account) = &page.content else {
            return;
        };
        let revision = AccountChanges::revision(cx, Purpose::Main);
        let mut account = account.borrow_mut();
        let replace = account
            .as_ref()
            .is_none_or(|page| page.revision != revision || (entering && page.view.is_err()));
        if replace {
            let view = crate::application(cx).space_client().map(|client| {
                client.uid().map(|uid| match tab {
                    MineTab::Profile => {
                        let (view, events) =
                            Self::space_view(SpaceLink::home(uid), true, window, cx);
                        AccountPageView::Profile {
                            view,
                            _events: events,
                        }
                    }
                    _ => {
                        let view = cx.new(|cx| {
                            RelationsView::for_connections(
                                uid,
                                OwnRelationsTab::Following,
                                window,
                                cx,
                            )
                        });
                        let events =
                            cx.subscribe_in(&view, window, |view, sender, event, window, cx| {
                                if view.mine_connections().as_ref() == Some(sender) {
                                    let RelationsEvent::OpenSpace(uid) = *event;
                                    view.open_space(SpaceLink::home(uid), window, cx);
                                }
                            });
                        AccountPageView::Connections {
                            view,
                            _events: events,
                        }
                    }
                })
            });
            *account = Some(AccountPage { revision, view });
            page.reset_scroll();
            cx.notify();
        }
        if (replace || entering)
            && let Some(Ok(Some(view))) = account.as_ref().map(|page| &page.view)
        {
            match view {
                AccountPageView::Profile { view, .. } => {
                    view.update(cx, |view, cx| view.activate(window, cx));
                }
                AccountPageView::Connections { view, .. } => {
                    view.update(cx, |view, cx| view.activate(cx));
                }
            }
        }
    }

    fn mine_account(&self) -> Option<std::cell::Ref<'_, AccountPageView>> {
        let PageContent::MineAccount(account) = &self.current_page()?.content else {
            return None;
        };
        std::cell::Ref::filter_map(account.borrow(), |page| {
            page.as_ref()?.view.as_ref().ok()?.as_ref()
        })
        .ok()
    }

    pub(crate) fn mine_profile(&self) -> Option<Entity<SpaceView>> {
        match &*self.mine_account()? {
            AccountPageView::Profile { view, .. } => Some(view.clone()),
            _ => None,
        }
    }

    fn mine_connections(&self) -> Option<Entity<RelationsView>> {
        match &*self.mine_account()? {
            AccountPageView::Connections { view, .. } => Some(view.clone()),
            _ => None,
        }
    }

    pub(crate) fn open_mine_connections(
        &mut self,
        tab: OwnRelationsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_page(Page::Mine(MineTab::Connections), window, cx);
        if let Some(connections) = self.mine_connections() {
            connections.update(cx, |view, cx| view.select_own_tab(tab, cx));
        }
    }

    pub(crate) fn mine_page(
        &self,
        tab: MineTab,
        page: &PageState,
        width: f32,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let body = match &page.content {
            PageContent::Library { view, .. } => {
                view.update(cx, |list, cx| list.set_layout(width, palette, cx));
                return view.clone().into_any_element();
            }
            PageContent::Favorites { view, .. } => {
                view.update(cx, |favorites, cx| favorites.set_layout(width, palette, cx));
                return view.clone().into_any_element();
            }
            PageContent::MineAccount(account) => {
                let account = account.borrow();
                match account.as_ref().map(|page| &page.view) {
                    Some(Ok(Some(AccountPageView::Profile { view, .. }))) => {
                        view.update(cx, |view, cx| {
                            view.set_layout(width, palette, &self.settings, cx)
                        });
                        return view.clone().into_any_element();
                    }
                    Some(Ok(Some(AccountPageView::Connections { view, .. }))) => {
                        view.update(cx, |view, cx| view.set_palette(palette, cx));
                        div().child(view.clone())
                    }
                    Some(Ok(None)) => ui::status(palette, Notice::SignIn, "请先登录主账号", None)
                        .child(
                            Button::new("mine-sign-in")
                                .primary()
                                .label("账号与登录")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    account_view::open_or_focus(&mut view.account_window, cx);
                                })),
                        ),
                    Some(Err(error)) => {
                        ui::notice(palette, "无法读取主账号", Some(&error.to_string())).child(
                            Button::new("mine-retry-account")
                                .label("重试")
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.refresh_mine_account(true, window, cx);
                                })),
                        )
                    }
                    None => ui::notice(palette, "正在读取主账号…", None),
                }
                .into_any_element()
            }
            PageContent::Offline(_) => self.offline_page(palette, cx),
            PageContent::MineBlacklist => self.blacklist_controls(palette, cx).into_any_element(),
            _ => unreachable!(),
        };
        let scale = self.settings.scale();
        ui::scroll_area(
            &page.scroll,
            div().id(tab.label()).p(px(INSET * scale)).child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tab.label()),
                    )
                    .child(body),
            ),
        )
        .into_any_element()
    }

    pub(crate) fn mine_workspace(
        &self,
        layout: Layout,
        content: AnyElement,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let scale = layout.scale;
        let inset = px(INSET * scale);
        let account = self.mine_account_card(scale, palette, cx);
        let navigation = if let Some(width) = layout.sidebar {
            secondary_sidebar::panel(width, scale, cx)
                .mt(inset)
                .child(account)
                .child(
                    div()
                        .id("mine-sections")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .pb(inset)
                        .when(self.settings.mine_library().next().is_some(), |nav| {
                            nav.child(self.mine_nav_group(
                                "个人片库",
                                self.settings.mine_library(),
                                layout.tab,
                                palette,
                                cx,
                            ))
                        })
                        .child(self.mine_nav_group(
                            "个人空间",
                            MineTab::PERSONAL_SPACE,
                            layout.tab,
                            palette,
                            cx,
                        )),
                )
        } else {
            let weak = cx.weak_entity();
            let tabs = self.settings.mine_tabs().collect::<Vec<_>>();
            div()
                .flex()
                .flex_col()
                .px(inset)
                .pt_3()
                .gap_2()
                .flex_none()
                .child(account)
                .child(
                    Button::new("mine-tab-picker")
                        .secondary()
                        .outline()
                        .label(layout.tab.label())
                        .icon(IconName::ChevronDown)
                        .accessibility_label("我的页面")
                        .w_full()
                        .justify_between()
                        .dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, _| {
                            tabs.iter().fold(menu, |menu, &tab| {
                                let weak = weak.clone();
                                menu.item(
                                    PopupMenuItem::new(tab.label())
                                        .checked(tab == layout.tab)
                                        .icon(tab.icon())
                                        .on_click(move |_, window, cx| {
                                            let _ = weak.update(cx, |view, cx| {
                                                view.open_page(Page::Mine(tab), window, cx);
                                            });
                                        }),
                                )
                            })
                        }),
                )
        };
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .when(layout.sidebar.is_some(), |pane| pane.pl(inset))
            .when(layout.sidebar.is_none(), |pane| pane.flex_col())
            .child(navigation)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(content),
            )
    }

    fn mine_nav_group(
        &self,
        label: &'static str,
        tabs: impl IntoIterator<Item = MineTab>,
        current: MineTab,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let scale = self.settings.scale();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .pt_3()
            .border_t_1()
            .border_color(rgb(palette.border))
            .child(
                div()
                    .px(px(9. * scale))
                    .text_xs()
                    .text_color(rgb(palette.muted))
                    .child(label),
            )
            .children(tabs.into_iter().map(|tab| {
                secondary_sidebar::item(
                    tab.label(),
                    tab.icon(),
                    tab.label(),
                    tab == current,
                    palette,
                    scale,
                    cx,
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.open_page(Page::Mine(tab), window, cx);
                }))
            }))
    }

    fn mine_account_card(&self, scale: f32, palette: Palette, cx: &Context<Self>) -> Button {
        let account = &self.navigation_account;
        let status = account.purpose_status();
        let tooltip = status.as_ref().map_or_else(
            || format!("账号与登录 · {}", account.name()),
            |(_, details)| details.clone(),
        );
        Button::new("mine-account")
            .ghost()
            .w_full()
            .h(px(if status.is_some() { 62. } else { 46. } * scale))
            .px_2()
            .rounded_md()
            .bg(rgb(palette.surface))
            .accessibility_label("账号与登录")
            .tooltip(tooltip)
            .on_click(cx.listener(|view, _, _, cx| {
                account_view::open_or_focus(&mut view.account_window, cx);
            }))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(account_view::avatar(
                                account.avatar(),
                                px(28. * scale),
                                palette,
                            ))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(account.name()),
                            )
                            .children(account.level().map(|level| {
                                div()
                                    .text_xs()
                                    .text_color(rgb(palette.accent))
                                    .child(format!("LV{level}"))
                            }))
                            .child(
                                Icon::new(IconName::Repeat)
                                    .size(px(14. * scale))
                                    .text_color(rgb(palette.muted))
                                    .flex_none(),
                            ),
                    )
                    .children(status.map(|(summary, _)| {
                        div()
                            .text_xs()
                            .text_color(rgb(palette.muted))
                            .truncate()
                            .child(summary)
                    })),
            )
    }
}
