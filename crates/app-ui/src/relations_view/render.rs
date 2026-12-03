use gpui_kit::component::Disableable;
use gpui_kit::component::button::Button;
use std::num::NonZeroU64;

use chrono::{DateTime, Local};
use gpui_kit::{
    Context, Div, ElementId, FontWeight, ObjectFit, Stateful, Window, component::input::Input, div,
    prelude::*, px, rgb,
};

use app_core::space::relations::{
    FollowGroup, FollowOrder, GroupId, RelationEdit, RelationUser, RelationshipChange,
    ReportContent, ReportReason,
};

use crate::ui::{self, Read};

use super::{
    Editor, Following, OwnRelationsTab, Panel, Presentation, RelationsEvent, RelationsView,
};

#[derive(PartialEq, Eq)]
enum EditorLocation {
    Profile,
    Groups,
    Group(GroupId),
    User(NonZeroU64),
}

impl Render for RelationsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.presentation {
            Presentation::Blacklist => {
                return column()
                    .when(self.editor.is_none(), |body| body.children(self.feedback()))
                    .child(self.render_panel(Panel::Blacklist, cx));
            }
            Presentation::Connections => {
                let tabs = [
                    (OwnRelationsTab::Following, "my-following", "关注"),
                    (OwnRelationsTab::Fans, "my-fans", "粉丝"),
                ];
                return column()
                    .child(row().children(tabs.map(|(tab, id, label)| {
                        self.action(
                            id,
                            label,
                            self.panel == Some(tab.into()),
                            cx,
                            move |view, _, cx| view.select_own_tab(tab, cx),
                        )
                    })))
                    .when(self.editor.is_none(), |body| body.children(self.feedback()))
                    .children(self.panel.map(|panel| self.render_panel(panel, cx)));
            }
            Presentation::Profile => {}
        }
        let mut controls = row();
        for (panel, id, label) in [
            (
                Panel::Following,
                "space-followings",
                count_label("关注", self.counts.0),
            ),
            (
                Panel::Fans,
                "space-fans",
                count_label("粉丝", self.counts.1),
            ),
            (Panel::Mutual, "space-mutual", "共同关注".into()),
            (Panel::Blacklist, "space-blacklist", "平台黑名单".into()),
            (Panel::Hidden, "space-hidden", "本地屏蔽名单".into()),
        ] {
            let visible = match panel {
                Panel::Mutual => self.viewer.is_some() && !self.is_own(),
                Panel::Blacklist => self.is_own(),
                Panel::Hidden => self.is_own() || self.viewer.is_none(),
                _ => true,
            };
            if visible {
                controls = controls.child(self.action(
                    id,
                    &label,
                    self.panel == Some(panel),
                    cx,
                    move |view, _, cx| {
                        view.select_panel(panel, cx);
                    },
                ));
            }
        }
        column()
            .child(controls)
            .when(!self.is_own(), |body| body.child(self.profile_actions(cx)))
            .children(self.editor_at(EditorLocation::Profile, cx))
            .when(self.editor.is_none(), |body| body.children(self.feedback()))
            .children(self.panel.map(|panel| self.render_panel(panel, cx)))
    }
}

impl RelationsView {
    fn action(
        &self,
        id: impl Into<ElementId>,
        label: &str,
        primary: bool,
        cx: &Context<Self>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Button {
        self.control(id, label, primary, true, cx, run)
    }

    fn control(
        &self,
        id: impl Into<ElementId>,
        label: &str,
        primary: bool,
        enabled: bool,
        cx: &Context<Self>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Button {
        let button = ui::button(id, label, primary);
        if enabled && self.pending.is_none() {
            button.on_click(cx.listener(move |view, _, window, cx| run(view, window, cx)))
        } else {
            button.disabled(true)
        }
    }

    fn muted(&self, message: &str) -> Div {
        div()
            .text_sm()
            .text_color(rgb(self.palette.muted))
            .child(message.to_owned())
    }

    fn profile_actions(&self, cx: &Context<Self>) -> Div {
        let hidden = self.has_hidden(self.uid);
        let hide = self.action(
            "space-hide-user",
            if hidden {
                "解除本地屏蔽"
            } else {
                "本地屏蔽"
            },
            false,
            cx,
            move |view, _, cx| {
                let name = view.name.clone();
                view.set_hidden(view.uid, &name, !hidden, cx);
            },
        );
        if self.viewer.is_none() {
            return row().child(hide);
        }

        let actions = row();
        let extra = [
            self.action("space-message", "私信", false, cx, |view, window, cx| {
                window.dispatch_action(
                    Box::new(crate::MessageUser(view.uid, view.name.clone())),
                    cx,
                );
            }),
            hide,
            self.action("space-report", "举报", false, cx, |view, _, cx| {
                view.open_editor(
                    Editor::Report {
                        content: Default::default(),
                        reason: None,
                    },
                    cx,
                );
            }),
        ];

        match &self.status {
            Read::Idle | Read::Loading { .. } => column()
                .child(actions.children(extra))
                .child(self.muted("正在读取关注关系…")),
            Read::Failed(error) => column()
                .child(actions.children(extra))
                .child(self.muted(&error.to_string()))
                .child(row().child(self.action(
                    "space-retry-status",
                    "重试关注关系",
                    false,
                    cx,
                    |view, _, cx| view.load_status(cx),
                ))),
            Read::Ready(status) => {
                let mut actions = actions;
                use RelationshipChange::{Block, Follow, RemoveFan, Unblock, Unfollow};

                let relation = &status.relationship;
                if relation.blocked() {
                    actions = actions.child(self.relationship_action(
                        "space-unblock",
                        "解除拉黑",
                        Unblock,
                        false,
                        cx,
                    ));
                } else {
                    if relation.follows() {
                        let special = relation.special();
                        actions = actions
                            .child(self.relationship_action(
                                "space-unfollow",
                                "取消关注",
                                Unfollow,
                                false,
                                cx,
                            ))
                            .child(self.action(
                                "space-special",
                                if special {
                                    "移除特别关注"
                                } else {
                                    "加入特别关注"
                                },
                                false,
                                cx,
                                move |view, _, cx| {
                                    view.run_edit(RelationEdit::Special(view.uid, !special), cx)
                                },
                            ))
                            .child(self.action(
                                "space-assign-groups",
                                "设置分组",
                                false,
                                cx,
                                |view, _, cx| {
                                    view.open_assignment(view.uid, view.name.clone(), cx);
                                },
                            ))
                            .child(self.action(
                                "space-follow-time",
                                "关注时间",
                                false,
                                cx,
                                |view, _, cx| {
                                    view.open_editor(Editor::FollowTime, cx);
                                },
                            ));
                    } else {
                        actions = actions.child(self.relationship_action(
                            "space-follow",
                            "关注",
                            Follow,
                            true,
                            cx,
                        ));
                    }
                    actions = actions.child(self.relationship_action(
                        "space-block",
                        "拉黑",
                        Block,
                        false,
                        cx,
                    ));
                }
                if matches!(status.followed_by, Ok(true)) {
                    actions = actions.child(self.relationship_action(
                        "space-remove-fan",
                        "移除粉丝",
                        RemoveFan,
                        false,
                        cx,
                    ));
                }
                column().child(actions.children(extra)).children(
                    status.followed_by.as_ref().err().map(|error| {
                        row()
                            .child(self.muted(&format!("粉丝关系：{error}")))
                            .child(self.action(
                                "space-retry-inbound",
                                "重试",
                                false,
                                cx,
                                |view, _, cx| view.load_status(cx),
                            ))
                    }),
                )
            }
        }
    }

    fn relationship_action(
        &self,
        id: &'static str,
        label: &'static str,
        change: RelationshipChange,
        primary: bool,
        cx: &Context<Self>,
    ) -> Button {
        self.action(id, label, primary, cx, move |view, _, cx| {
            let change_edit = RelationEdit::Relationship(view.uid, change);
            match change {
                RelationshipChange::Block | RelationshipChange::RemoveFan => view.open_editor(
                    Editor::Confirm {
                        action: label,
                        subject: view.name.clone(),
                        change: change_edit,
                    },
                    cx,
                ),
                _ => view.run_edit(change_edit, cx),
            }
        })
    }

    fn render_panel(&self, panel: Panel, cx: &Context<Self>) -> Div {
        let body = self.boxed();
        if panel == Panel::Hidden {
            return body.child(self.hidden_users(cx));
        }
        body.when(panel == Panel::Following && self.is_own(), |body| {
            body.child(self.following_controls(cx))
        })
        .when(self.managing_groups && panel == Panel::Following, |body| {
            body.child(self.group_management(cx))
        })
        .child(self.render_list(panel, cx))
    }

    fn following_controls(&self, cx: &Context<Self>) -> Div {
        let search = row()
            .child(
                div()
                    .w(px(220.))
                    .max_w_full()
                    .child(Input::new(&self.search_input).cleanable(true)),
            )
            .child(self.action(
                "space-search-following",
                "搜索",
                false,
                cx,
                |view, _, cx| view.search_following(cx),
            ))
            .child(self.action(
                "space-manage-groups",
                "管理分组",
                self.managing_groups,
                cx,
                |view, _, cx| {
                    view.close_editor(cx);
                    view.managing_groups = !view.managing_groups;
                },
            ));
        let filters = row().child(self.action(
            "space-following-all",
            "全部关注",
            matches!(self.following, Following::All),
            cx,
            |view, window, cx| {
                view.search_input
                    .update(cx, |input, cx| input.set_value("", window, cx));
                view.set_following(Following::All, cx);
            },
        ));
        let filters = match &self.groups {
            Read::Ready(groups) => {
                filters.children(groups.iter().enumerate().map(|(index, group)| {
                    let id = group.id;
                    self.action(
                        ("space-group-tab", index),
                        &format!("{} {}", group.name, group.count),
                        matches!(self.following, Following::Group(selected) if selected == id),
                        cx,
                        move |view, _, cx| view.set_following(Following::Group(id), cx),
                    )
                }))
            }
            Read::Failed(error) => {
                filters
                    .child(self.muted(&error.to_string()))
                    .child(self.action(
                        "space-retry-groups",
                        "重试分组",
                        false,
                        cx,
                        |view, _, cx| view.load_groups(cx),
                    ))
            }
            _ => filters.child(self.muted("正在读取分组…")),
        };
        let ordering = row().children(
            [
                (FollowOrder::Recent, "最近关注"),
                (FollowOrder::Frequent, "最常访问"),
            ]
            .into_iter()
            .map(|(order, label)| {
                self.action(label, label, self.order == order, cx, move |view, _, cx| {
                    view.change_order(order, cx);
                })
            }),
        );
        let controls = column().child(search).child(filters);
        match &self.following {
            Following::Search(name) => controls.child(self.muted(&format!("“{name}”的搜索结果"))),
            _ => controls.child(ordering),
        }
    }

    fn group_management(&self, cx: &Context<Self>) -> Div {
        let panel = self
            .boxed()
            .child(row().child(self.action(
                "space-create-group",
                "新建分组",
                true,
                cx,
                |view, window, cx| view.edit_name(None, "", window, cx),
            )))
            .children(self.editor_at(EditorLocation::Groups, cx));
        let Read::Ready(groups) = &self.groups else {
            return panel;
        };
        let groups: Vec<_> = groups.iter().filter(|group| group.id.is_custom()).collect();
        panel.children(groups.iter().enumerate().map(|(index, group)| {
            let id = group.id;
            let name = group.name.clone();
            let remove_name = name.clone();
            let actions = row()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name.clone()),
                )
                .children(
                    [
                        ("上移", index.checked_sub(1)),
                        ("下移", (index + 1 < groups.len()).then_some(index + 1)),
                    ]
                    .into_iter()
                    .map(|(label, destination)| {
                        let mut order: Vec<_> = groups.iter().map(|group| group.id).collect();
                        if let Some(destination) = destination {
                            order.swap(index, destination);
                        }
                        self.control(
                            (label, index),
                            label,
                            false,
                            destination.is_some(),
                            cx,
                            move |view, _, cx| {
                                view.run_edit(RelationEdit::SortGroups(order.clone()), cx);
                            },
                        )
                    }),
                )
                .child(self.action(
                    ("space-rename-group", index),
                    "重命名",
                    false,
                    cx,
                    move |view, window, cx| {
                        view.edit_name(Some(id), &name, window, cx);
                    },
                ))
                .child(self.action(
                    ("space-delete-group", index),
                    "删除",
                    false,
                    cx,
                    move |view, _, cx| {
                        view.open_editor(
                            Editor::Confirm {
                                action: "删除分组",
                                subject: remove_name.clone(),
                                change: RelationEdit::DeleteGroup(id),
                            },
                            cx,
                        );
                    },
                ));
            column()
                .child(actions)
                .children(self.editor_at(EditorLocation::Group(id), cx))
        }))
    }

    fn render_list(&self, panel: Panel, cx: &Context<Self>) -> Div {
        let Some(list) = &self.listing else {
            return div();
        };
        let page = list.page.get();
        match &list.data {
            Read::Idle | Read::Loading { .. } => self.muted("正在读取列表…"),
            Read::Failed(error) => column().child(self.muted(&error.to_string())).child(
                row()
                    .children((page > 1).then(|| self.page_button("上一页", page - 1, cx)))
                    .child(
                        self.action("space-retry-list", "重试", false, cx, |view, _, cx| {
                            view.load_page(view.current_page(), cx);
                        }),
                    ),
            ),
            Read::Ready(list) => column()
                .when(list.users.is_empty(), |body| {
                    body.child(self.muted("此列表暂无用户。"))
                })
                .children(
                    list.users
                        .iter()
                        .enumerate()
                        .map(|(index, user)| self.list_user(panel, index, user, cx)),
                )
                .when(page > 1 || list.has_more, |body| {
                    body.child(
                        row()
                            .children((page > 1).then(|| self.page_button("上一页", page - 1, cx)))
                            .child(self.muted(&format!("第 {page} 页")))
                            .children(
                                list.has_more.then(|| {
                                    self.page_button("下一页", page.saturating_add(1), cx)
                                }),
                            ),
                    )
                }),
        }
    }

    fn page_button(&self, label: &'static str, page: u64, cx: &Context<Self>) -> Button {
        let page = NonZeroU64::new(page).expect("page number is positive");
        self.action(label, label, false, cx, move |view, _, cx| {
            view.close_editor(cx);
            view.load_page(page, cx);
        })
    }

    fn list_user(
        &self,
        panel: Panel,
        index: usize,
        user: &RelationUser,
        cx: &Context<Self>,
    ) -> Div {
        let uid = user.uid;
        let name = user.name.clone();
        let opens = self.user_link(index, uid, &user.name, cx);
        let entry = row()
            .child(
                div()
                    .size(px(36.))
                    .flex_none()
                    .rounded_full()
                    .overflow_hidden()
                    .child(ui::cover(user.avatar.as_ref(), ObjectFit::Cover)),
            )
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .gap_0()
                    .items_start()
                    .child(opens)
                    .children(
                        user.signature
                            .as_ref()
                            .map(|signature| self.muted(signature).line_clamp(1).text_ellipsis()),
                    ),
            );
        let entry = match panel {
            Panel::Following if self.is_own() => entry.child(self.action(
                ("space-assign-user", index),
                "设置分组",
                false,
                cx,
                move |view, _, cx| view.open_assignment(uid, name.clone(), cx),
            )),
            Panel::Fans if self.is_own() => entry.child(self.action(
                ("space-remove-fan-user", index),
                "移除粉丝",
                false,
                cx,
                move |view, _, cx| {
                    view.open_editor(
                        Editor::Confirm {
                            action: "移除粉丝",
                            subject: name.clone(),
                            change: RelationEdit::Relationship(uid, RelationshipChange::RemoveFan),
                        },
                        cx,
                    )
                },
            )),
            Panel::Blacklist => entry.child(self.action(
                ("space-unblock-user", index),
                "解除拉黑",
                false,
                cx,
                move |view, _, cx| {
                    view.open_editor(
                        Editor::Confirm {
                            action: "解除拉黑",
                            subject: name.clone(),
                            change: RelationEdit::Relationship(uid, RelationshipChange::Unblock),
                        },
                        cx,
                    )
                },
            )),
            _ => entry,
        };
        column()
            .child(entry)
            .children(self.editor_at(EditorLocation::User(uid), cx))
    }

    fn hidden_users(&self, cx: &Context<Self>) -> Div {
        match &self.hidden {
            Ok(users) if users.is_empty() => self.muted("本地屏蔽名单为空。"),
            Ok(users) => column().children(users.iter().enumerate().map(|(index, user)| {
                let uid = user.uid;
                row()
                    .child(self.user_link(index, uid, &user.label(), cx))
                    .child(self.action(
                        ("space-unhide-user", index),
                        "解除本地屏蔽",
                        false,
                        cx,
                        move |view, _, cx| view.set_hidden(uid, "", false, cx),
                    ))
            })),
            Err(error) => self.muted(error),
        }
    }

    fn user_link(
        &self,
        index: usize,
        uid: NonZeroU64,
        name: &str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let palette = self.palette;
        div()
            .id(("space-relation-user", index))
            .max_w_full()
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .text_color(rgb(palette.accent))
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|style| style.underline())
            .focus(move |style| style.bg(rgb(palette.hover)))
            .child(
                div()
                    .text_ellipsis()
                    .overflow_hidden()
                    .child(name.to_owned()),
            )
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(RelationsEvent::OpenSpace(uid))))
    }

    fn editor_at(&self, location: EditorLocation, cx: &Context<Self>) -> Option<Div> {
        let editor = self.editor.as_ref()?;
        let anchor = match editor {
            Editor::GroupName(None) => EditorLocation::Groups,
            Editor::GroupName(Some(group))
            | Editor::Confirm {
                change: RelationEdit::DeleteGroup(group),
                ..
            } => EditorLocation::Group(*group),
            Editor::Assign { uid, .. }
            | Editor::Confirm {
                change: RelationEdit::Relationship(uid, _),
                ..
            } if *uid != self.uid => EditorLocation::User(*uid),
            _ => EditorLocation::Profile,
        };
        (anchor == location).then(|| self.render_editor(editor, cx).children(self.feedback()))
    }

    fn feedback(&self) -> Option<Div> {
        if self.pending.is_some() {
            Some(self.muted("正在提交操作…"))
        } else {
            self.notice.as_ref().map(|notice| self.muted(notice))
        }
    }

    fn render_editor(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let panel = self.boxed();
        let cancel = self.action(
            "space-relation-cancel",
            "取消",
            false,
            cx,
            |view, _, cx| view.close_editor(cx),
        );
        match editor {
            Editor::GroupName(group) => panel
                .child(title(if group.is_some() {
                    "重命名分组"
                } else {
                    "新建分组"
                }))
                .child(
                    row()
                        .child(
                            div()
                                .w(px(250.))
                                .max_w_full()
                                .child(Input::new(&self.name_input)),
                        )
                        .child(self.action(
                            "space-save-group-name",
                            "保存",
                            true,
                            cx,
                            |view, _, cx| view.save_group_name(cx),
                        ))
                        .child(cancel),
                ),
            Editor::Assign { uid, name, choices } => {
                let uid = *uid;
                let content = match (choices, &self.groups) {
                    (Read::Ready(choices), Read::Ready(groups)) => {
                        let enabled = choices
                            .iter()
                            .all(|id| groups.iter().any(|group| group.id == *id));
                        column()
                            .child(
                                row().children(
                                    groups
                                        .iter()
                                        .enumerate()
                                        .filter(|(_, group)| group.id.is_custom())
                                        .map(|(index, group)| {
                                            self.assign_option(
                                                index,
                                                group,
                                                choices.contains(&group.id),
                                                cx,
                                            )
                                        }),
                                ),
                            )
                            .when(choices.is_empty(), |body| {
                                body.child(self.muted("将保存至默认分组。"))
                            })
                            .when(!enabled, |body| {
                                body.child(self.muted("分组已变更，请重新打开设置。"))
                            })
                            .child(
                                row()
                                    .child(self.control(
                                        "space-save-assignment",
                                        "保存分组",
                                        true,
                                        enabled,
                                        cx,
                                        move |view, _, cx| {
                                            if let Some(Editor::Assign {
                                                choices: Read::Ready(choices),
                                                ..
                                            }) = &view.editor
                                            {
                                                view.run_edit(
                                                    RelationEdit::AssignGroups(
                                                        uid,
                                                        choices.clone(),
                                                    ),
                                                    cx,
                                                );
                                            }
                                        },
                                    ))
                                    .child(cancel),
                            )
                    }
                    (Read::Failed(error), _) | (_, Read::Failed(error)) => column()
                        .child(self.muted(&error.to_string()))
                        .child(row().child(cancel)),
                    _ => column()
                        .child(self.muted("正在读取关注分组…"))
                        .child(row().child(cancel)),
                };
                panel
                    .child(title(&format!("设置 {name} 的关注分组")))
                    .child(content)
            }
            Editor::Report { content, reason } => panel
                .child(title(&format!("举报 {}", self.name)))
                .child(self.muted("举报内容（必选，可多选）"))
                .child(row().children(ReportContent::ALL.into_iter().map(|choice| {
                    self.action(
                        choice.label(),
                        choice.label(),
                        content.contains(&choice),
                        cx,
                        move |view, _, cx| {
                            if let Some(Editor::Report { content, .. }) = &mut view.editor {
                                if !content.remove(&choice) {
                                    content.insert(choice);
                                }
                                cx.notify();
                            }
                        },
                    )
                })))
                .child(self.muted("举报理由（可选）"))
                .child(row().children(ReportReason::ALL.into_iter().map(|choice| {
                    self.action(
                        choice.label(),
                        choice.label(),
                        *reason == Some(choice),
                        cx,
                        move |view, _, cx| {
                            if let Some(Editor::Report { reason, .. }) = &mut view.editor {
                                *reason = (*reason != Some(choice)).then_some(choice);
                                cx.notify();
                            }
                        },
                    )
                })))
                .child(
                    row()
                        .when(!self.has_hidden(self.uid), |row| {
                            row.child(self.action(
                                "space-report-hide",
                                "本地屏蔽",
                                false,
                                cx,
                                |view, _, cx| {
                                    let name = view.name.clone();
                                    view.set_hidden(view.uid, &name, true, cx);
                                    if view.has_hidden(view.uid) {
                                        view.close_editor(cx);
                                    }
                                },
                            ))
                        })
                        .child(self.control(
                            "space-save-report",
                            "提交举报",
                            true,
                            !content.is_empty(),
                            cx,
                            |view, _, cx| {
                                if let Some(Editor::Report { content, reason }) = &view.editor {
                                    view.run_edit(
                                        RelationEdit::Report {
                                            target: view.uid,
                                            content: content.clone(),
                                            reason: *reason,
                                        },
                                        cx,
                                    );
                                }
                            },
                        ))
                        .child(cancel),
                ),
            Editor::Confirm {
                action, subject, ..
            } => panel
                .child(title(&format!("确认{action}")))
                .child(self.muted(subject))
                .child(
                    row()
                        .child(self.action(
                            "space-confirm-relation",
                            "确认",
                            true,
                            cx,
                            |view, _, cx| {
                                if let Some(Editor::Confirm { change, .. }) = &view.editor {
                                    view.run_edit(change.clone(), cx);
                                }
                            },
                        ))
                        .child(cancel),
                ),
            Editor::FollowTime => {
                let time = match &self.status {
                    Read::Ready(status) => {
                        status.relationship.followed_at.filter(|value| *value > 0)
                    }
                    _ => None,
                };
                let label = time
                    .and_then(|time| DateTime::from_timestamp(time, 0))
                    .map(|time| {
                        time.with_timezone(&Local)
                            .format("%Y-%m-%d %H:%M")
                            .to_string()
                    });
                panel
                    .child(title("关注时间"))
                    .child(self.muted(label.as_deref().unwrap_or("哔哩哔哩未返回关注时间。")))
                    .child(row().child(self.action(
                        "space-close-follow-time",
                        "关闭",
                        false,
                        cx,
                        |view, _, cx| view.close_editor(cx),
                    )))
            }
        }
    }

    fn assign_option(
        &self,
        index: usize,
        group: &FollowGroup,
        selected: bool,
        cx: &Context<Self>,
    ) -> Button {
        let id = group.id;
        self.action(
            ("space-assign-option", index),
            &group.name,
            selected,
            cx,
            move |view, _, cx| {
                if let Some(Editor::Assign {
                    choices: Read::Ready(choices),
                    ..
                }) = &mut view.editor
                {
                    if !choices.remove(&id) {
                        choices.insert(id);
                    }
                    cx.notify();
                }
            },
        )
    }

    fn boxed(&self) -> Div {
        column()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(rgb(self.palette.border))
            .bg(rgb(self.palette.surface))
    }
}

fn column() -> Div {
    div().min_w_0().flex().flex_col().gap_2()
}

fn row() -> Div {
    div().min_w_0().flex().flex_wrap().items_center().gap_2()
}

fn title(label: &str) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.to_owned())
}

fn count_label(label: &str, count: Option<u64>) -> String {
    count.map_or_else(|| label.into(), |count| format!("{label} {count}"))
}
