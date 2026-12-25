use nsh_core::element::Interactive as _;
use super::*;
use crate::favorites_view::directory::Group;

use ui_core::snapshot::AppendPage;

impl FavoritesView {
    fn sidebar_width(&self, cx: &Context<Self>) -> f32 {
        let scale = cx.global::<CurrentSettings>().0.scale();
        if self.directory.is_none() {
            return 0.;
        }
        widgets::sidebar_width(self.width, scale)
    }

    pub(super) fn detail_width(&self, cx: &Context<Self>) -> f32 {
        self.width - self.sidebar_width(cx)
    }

    pub(super) fn with_directory(&self, detail: Div, cx: &Context<Self>) -> Div {
        let Some(directory) = &self.directory else {
            return detail;
        };
        let width = self.sidebar_width(cx);
        let narrow = width == 0.;
        let expanded = narrow && directory.expanded && self.panel.is_none();
        let frame = div().flex().flex_1().min_w_0().min_h_0().when(narrow, |frame| {
            frame.flex_col().child(div().px_3().pt_2().child(host::panel(
                "toggle-directory",
                self.palette,
                (expanded, self.panel.is_none()),
                &self.events,
                vec![],
                |&(expanded, enabled), ctx, _, tx| {
                    use ui_nsh_widgets::controls::*;
                    button(
                        ctx,
                        None,
                        if expanded { "返回内容" } else { "收藏目录" },
                        ButtonVariant::Ghost,
                        || false,
                        || false,
                        move || enabled,
                        move || tx.send(Action::Toggle),
                    )
                },
            )))
        });
        if narrow && !expanded {
            return frame.child(detail);
        }
        let scale = cx.global::<CurrentSettings>().0.scale();
        let grid = CardGrid::fit(if narrow { self.width } else { width } - 20. * scale, 0., 1);
        let folders = grid.items(self.folders.len(), px(32. * scale), cx, |view, index, cx| {
            let folder = view.folders.get(index)?;
            let id = SubscriptionId::Folder(folder.id);
            Some(
                view.directory_row(
                    ("owned", index),
                    Some(folder.media_count),
                    Location::Detail {
                        id,
                        title: folder.title.clone(),
                        origin: DetailOrigin::Folder,
                    },
                    FavoritesTab::Videos,
                    cx,
                )
                .into_any_element(),
            )
        });
        let subscriptions =
            grid.items(directory.subscriptions.len(), px(32. * scale), cx, |view, index, cx| {
                let item = view.directory.as_ref()?.subscriptions.get(index)?;
                if !item.available {
                    let id = item.id;
                    return Some(
                        div()
                            .pl_5()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(view.caption("已失效").truncate())
                            .child(
                                Button::new(("unsubscribe", index))
                                    .ghost()
                                    .small()
                                    .label("取消订阅")
                                    .disabled(view.busy())
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.set_subscription(id, false, window, cx)
                                    })),
                            )
                            .into_any_element(),
                    );
                }
                let title = &item.folder.title;
                Some(
                    view.directory_row(
                        ("subscription", index),
                        Some(item.folder.media_count),
                        Location::Detail {
                            id: item.id,
                            title: title.clone(),
                            origin: DetailOrigin::Subscription,
                        },
                        FavoritesTab::Videos,
                        cx,
                    )
                    .into_any_element(),
                )
            });
        let open = |group| directory.collapsed.is_open(group);
        let heading = |group: Group, title: String| {
            let data = widgets::DirectoryRow {
                title,
                count: None,
                expanded: Some(open(group)),
                selected: false,
                enabled: true,
            };
            div().flex_1().min_w_0().child(host::panel(
                ("favorites-group", group as usize),
                self.palette,
                (data, group),
                &self.events,
                vec![],
                |(row, group), ctx, s, tx| {
                    let group = *group;
                    row.render(ctx, 32. * s, || false, move || tx.send(Action::Group(group)))
                },
            ))
        };
        let count = directory.subscriptions.len();
        let subscription_count = match directory.next {
            AppendPage::Finished => Some(count.to_string()),
            _ if count > 0 => Some(format!("{count}+")),
            _ => None,
        };
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(heading(Group::Folders, "我的收藏夹".into()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().w(ui::rem(30.)).child(host::panel(
                        "new-folder",
                        self.palette,
                        !self.busy() && self.panel.is_none() && self.uid.is_some(),
                        &self.events,
                        vec![],
                        |&enabled, ctx, s, tx| {
                            ui_nsh_widgets::controls::sized_icon_button(
                                ctx,
                                ui_nsh_widgets::icons::PLUS,
                                "新建收藏夹",
                                28. * s,
                                || false,
                                || false,
                                move || {
                                    if enabled {
                                        tx.send(Action::New)
                                    }
                                },
                            )
                            .disabled(!enabled)
                        },
                    )))
                    .child(self.favorite_menu(cx)),
            );
        let content = div()
            .id("favorites-directory")
            .px_2()
            .py_3()
            .child(header)
            .when(open(Group::Folders), |list| list.child(folders))
            .child(
                div()
                    .flex()
                    .mt_3()
                    .mb_1()
                    .items_center()
                    .justify_between()
                    .child(heading(Group::Subscriptions, "订阅合集".into()))
                    .children(subscription_count.map(|count| self.caption(count).text_xs().pr_2())),
            )
            .when(open(Group::Subscriptions), |list| {
                list.child(subscriptions).child(match &directory.next {
                    AppendPage::Loading { .. } => ui::append_loading(cx),
                    AppendPage::Finished if directory.subscriptions.is_empty() => {
                        self.caption("暂无订阅").text_xs().pl_5()
                    }
                    AppendPage::Finished => div(),
                    next => div().child(
                        Button::new("more-subscriptions")
                            .ghost()
                            .small()
                            .label(if matches!(next, AppendPage::Failed { .. }) {
                                "加载失败，重试"
                            } else {
                                "加载更多"
                            })
                            .on_click(cx.listener(|view, _, _, cx| view.load_subscriptions(false, cx))),
                    ),
                })
            })
            .child(
                div()
                    .flex()
                    .mt_3()
                    .mb_1()
                    .child(heading(Group::Other, "其他收藏".into())),
            )
            .when(open(Group::Other), |list| {
                list.children(FavoritesTab::ALL.into_iter().skip(1).map(|tab| {
                    self.directory_row(("category", tab as usize), None, Location::Favorites, tab, cx)
                }))
            });
        let sidebar = ui::scroll_area(&directory.scroll, content);
        if expanded {
            return frame.child(sidebar);
        }
        frame
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .w(px(width))
                    .border_r_1()
                    .border_color(self.palette.panel_border())
                    .child(sidebar),
            )
            .child(detail)
    }

    fn directory_row(
        &self,
        id: impl Into<ElementId>,
        count: Option<u64>,
        location: Location,
        tab: FavoritesTab,
        _: &Context<Self>,
    ) -> AnyElement {
        let (title, item) = match &location {
            Location::Detail { id, origin, title } => (title.clone(), Some((*id, *origin))),
            Location::Favorites => (tab.label().into(), None),
        };
        let data = widgets::DirectoryRow {
            title,
            count,
            selected: self.tab == tab && self.same_location(&location),
            expanded: None,
            enabled: self.work.is_none() && self.panel.is_none(),
        };
        host::panel(
            id,
            self.palette,
            (data, Action::Select(item, tab)),
            &self.events,
            vec![],
            |(row, event), ctx, s, tx| {
                let event = *event;
                row.render(ctx, 32. * s, || false, move || tx.send(event))
            },
        )
    }
}
