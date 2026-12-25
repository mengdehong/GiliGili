#[path = "cards.rs"]
mod cards;
use super::{host, OwnRelationsTab};
use ui_nsh_widgets::relations::{self as widgets, RelationAction as A, ConnectionAction as C, Filter};

use std::num::NonZeroU64;

use chrono::{DateTime, Local};
use gpui_kit::{
    Context, Div, Entity, Window,
    component::{
        Disableable, Sizable,
        button::Button,
        input::Input,
        menu::{PopupMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px,
};

use app_core::space::relations::{
    FollowOrder, GroupId, RelationEdit, RelationUser, RelationshipChange, ReportContent, ReportReason,
};

use ui_core::snapshot::Read;
use ui_kit::{
    ui::{
        self,
        page::{PaginationTrigger, on_list_near_bottom, banner_metric},
    },
};

use super::{
    Editor, Following, Panel, Presentation, RelationsEvent, RelationsView,
    feed::{FeedLoad, FeedRequest},
};

#[derive(PartialEq, Eq)]
enum EditorLocation {
    Profile,
    Connections,
    Groups,
    Group(GroupId),
    User(NonZeroU64),
}

impl Render for RelationsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.presentation {
            Presentation::Blacklist => {
                return column()
                    .when(!self.selection.is_active(), |body| body.children(self.feedback()))
                    .child(self.render_feed(Panel::Blacklist, window, cx));
            }
            Presentation::Connections(scroll) => {
                return self.connections_page(scroll, window, cx);
            }
            Presentation::Profile => {}
        }
        let status = self.profile_status(cx);
        let editor = self.editor_at(EditorLocation::Profile, cx);
        let feedback = self.editor.is_none().then(|| self.feedback()).flatten();
        let panel = self.panel.map(|panel| self.render_panel(panel, cx));
        column()
            .when(
                status.is_some() || editor.is_some() || feedback.is_some() || panel.is_some(),
                |body| body.mt_3(),
            )
            .children(status)
            .children(editor)
            .children(feedback)
            .children(panel)
    }
}

impl RelationsView {
    fn group_load_error(&self, _: &Context<Self>) -> Option<Div> {
        let Read::Failed(error) = &self.groups else {
            return None;
        };
        Some(self.message("groups-error", error.to_string(), vec![("重试分组", A::RetryGroups)]))
    }
    fn message(&self, id: &'static str, message: String, actions: Vec<(&'static str, A)>) -> Div {
        div().w_full().child(host::panel(
            id,
            self.palette,
            (message, actions, self.editing),
            &self.events,
            vec![],
            |(message, actions, busy), ctx, _, tx| {
                widgets::feedback(ctx, message.clone(), actions, *busy, move |action| tx.send(action))
            },
        ))
    }
    fn muted(&self, message: &str) -> Div {
        self.message("relations-message", message.into(), vec![])
    }
    pub fn profile_metrics(
        &self,
        entity: &Entity<Self>,
        window: &Window,
        cx: &gpui_kit::App,
    ) -> impl Iterator<Item = Button> {
        [
            (Panel::Following, "space-followings", "关注", self.counts.0),
            (Panel::Fans, "space-fans", "粉丝", self.counts.1),
            (Panel::Mutual, "space-mutual", "共同关注", None),
        ]
        .into_iter()
        .filter(|(panel, _, _, _)| *panel != Panel::Mutual || (self.viewer.is_some() && !self.is_own()))
        .map(move |(panel, id, label, count)| {
            banner_metric(id, label, count, cx)
                .disabled(self.editing)
                .on_click(window.listener_for(entity, move |view, _, _, cx| {
                    view.select_panel(panel, cx);
                }))
        })
    }

    pub fn profile_controls(&self, _: &Entity<Self>, _: &Window) -> Option<Div> {
        self.viewer.filter(|_| !self.is_own())?;
        let follow = match &self.status {
            Read::Ready(status) if !status.relationship.blocked() => Some(status.relationship.follows()),
            _ => None,
        };
        let width = if follow.is_some() { 172. } else { 72. };
        Some(div().w(ui::rem(width)).child(host::panel(
            "profile-controls",
            self.palette,
            (self.uid, follow, self.editing),
            &self.events,
            vec![],
            |&(uid, follow, busy), ctx, scale, tx| {
                use nsh_core::prelude::*;
                view()
                    .flex_row()
                    .gap(px(4. * scale))
                    .child(follow.map(|follow| {
                        widgets::follow_button(
                            ctx,
                            move || follow,
                            move || busy,
                            || true,
                            move |a| tx.send(A::User(uid, a)),
                        )
                    }))
                    .child(ui_nsh_widgets::controls::button(
                        ctx,
                        None,
                        C::Whisper.label(),
                        ui_nsh_widgets::controls::ButtonVariant::Outlined,
                        || false,
                        || false,
                        move || !busy,
                        move || tx.send(A::User(uid, C::Whisper)),
                    ))
            },
        )))
    }
    pub fn profile_menu(
        &self,
        mut menu: PopupMenu,
        entity: &Entity<Self>,
        window: &Window,
    ) -> PopupMenu {
        use RelationshipChange::{Block, RemoveFan, Unblock};

        let disabled = self.editing;
        let list_item = |panel, label| {
            PopupMenuItem::new(label)
                .checked(self.panel == Some(panel))
                .disabled(disabled)
                .on_click(window.listener_for(entity, move |view, _, _, cx| {
                    view.select_panel(panel, cx);
                }))
        };
        if self.is_own() {
            return menu
                .separator()
                .item(list_item(Panel::Blacklist, "平台黑名单"))
                .item(list_item(Panel::Hidden, "本地屏蔽名单"));
        }

        let relationship_item = |label, change| {
            PopupMenuItem::new(label)
                .disabled(disabled)
                .on_click(window.listener_for(entity, move |view, _, window, cx| {
                    view.change_relationship(label, change, window, cx);
                }))
        };
        if let Read::Ready(status) = &self.status {
            let relation = &status.relationship;
            if !relation.blocked() && relation.follows() {
                let special = relation.special();
                menu = menu
                    .separator()
                    .item(
                        PopupMenuItem::new(if special {
                            "移除特别关注"
                        } else {
                            "加入特别关注"
                        })
                        .disabled(disabled)
                        .on_click(window.listener_for(
                            entity,
                            move |view, _, window, cx| {
                                view.run_edit(RelationEdit::Special(view.uid, !special), window, cx);
                            },
                        )),
                    )
                    .item(PopupMenuItem::new("设置分组").disabled(disabled).on_click(
                        window.listener_for(entity, |view, _, _, cx| {
                            view.open_assignment(view.uid, view.name.clone(), cx);
                        }),
                    ))
                    .item(PopupMenuItem::new("关注时间").disabled(disabled).on_click(
                        window.listener_for(entity, |view, _, _, cx| {
                            view.open_editor(Editor::FollowTime, cx);
                        }),
                    ));
            }
        }

        menu = menu.separator();
        if let Read::Ready(status) = &self.status {
            menu = menu.item(if status.relationship.blocked() {
                relationship_item("解除拉黑", Unblock)
            } else {
                relationship_item("拉黑", Block).danger()
            });
            if matches!(status.followed_by, Ok(true)) {
                menu = menu.item(relationship_item("移除粉丝", RemoveFan));
            }
        }
        let hidden = self.has_hidden(self.uid);
        menu = menu.item(
            PopupMenuItem::new(if hidden {
                "解除本地屏蔽"
            } else {
                "本地屏蔽"
            })
            .disabled(disabled)
            .on_click(window.listener_for(entity, move |view, _, window, cx| {
                let name = view.name.clone();
                view.set_hidden(view.uid, &name, !hidden, window, cx);
            })),
        );
        if self.viewer.is_some() {
            menu.item(
                PopupMenuItem::new("举报")
                    .disabled(disabled)
                    .on_click(window.listener_for(entity, |view, _, _, cx| {
                        view.open_editor(
                            Editor::Report { content: Default::default(), reason: None },
                            cx,
                        );
                    })),
            )
        } else {
            menu.item(list_item(Panel::Hidden, "本地屏蔽名单"))
        }
    }

    fn profile_status(&self, _: &Context<Self>) -> Option<Div> {
        self.viewer.filter(|_| !self.is_own())?;
        match &self.status {
            Read::Idle | Read::Loading { .. } => Some(self.muted("正在读取关注关系…")),
            Read::Failed(error) => Some(self.message(
                "profile-error",
                error.to_string(),
                vec![("重试关注关系", A::RetryStatus)],
            )),
            Read::Ready(status) => status.followed_by.as_ref().err().map(|error| {
                self.message(
                    "follower-error",
                    format!("粉丝关系：{error}"),
                    vec![("重试", A::RetryStatus)],
                )
            }),
        }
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
        let options = if let Read::Ready(groups) = &self.groups {
            groups
                .iter()
                .map(|g| (g.id.0, format!("{} {}", g.name, g.count)))
                .collect()
        } else {
            vec![]
        };
        let data = widgets::Groups {
            options,
            selected: match self.following {
                Following::Group(id) => Some(id.0),
                _ => None,
            },
            search: match &self.following {
                Following::Search(name) => Some(name.clone()),
                _ => None,
            },
            frequent: self.order == FollowOrder::Frequent,
            managing: self.managing_groups,
            busy: self.editing,
        };
        column()
            .child(host::panel(
                "space-following",
                self.palette,
                data,
                &self.events,
                vec![Input::new(&self.search_input).cleanable(true).into_any_element()],
                |data, ctx, s, tx| {
                    use nsh_core::prelude::*;
                    data.render(
                        ctx,
                        ui::nsh_host::slot(0).w(px(220. * s)).max_w_full().h(px(34. * s)),
                        move |a| tx.send(a),
                    )
                },
            ))
            .children(self.group_load_error(cx))
            .when(matches!(self.groups, Read::Loading { .. } | Read::Idle), |body| {
                body.child(self.muted("正在读取分组…"))
            })
    }

    fn group_management(&self, cx: &Context<Self>) -> Div {
        let panel = self
            .boxed()
            .child(host::panel(
                "new-group",
                self.palette,
                self.editing,
                &self.events,
                vec![],
                |&busy, ctx, _, tx| {
                    ui_nsh_widgets::controls::button(
                        ctx,
                        None,
                        "新建分组",
                        ui_nsh_widgets::controls::ButtonVariant::Outlined,
                        || false,
                        || false,
                        move || !busy,
                        move || tx.send(A::NewGroup),
                    )
                },
            ))
            .children(self.editor_at(EditorLocation::Groups, cx));
        let Read::Ready(groups) = &self.groups else {
            return panel;
        };
        let groups = groups.iter().filter(|g| g.id.is_custom()).collect::<Vec<_>>();
        panel.children(groups.iter().enumerate().map(|(i, g)| {
            let data = (g.id.0, g.name.clone(), [i > 0, i + 1 < groups.len()], self.editing);
            column()
                .child(host::panel(
                    ("follow-group", i),
                    self.palette,
                    data,
                    &self.events,
                    vec![],
                    |(id, name, allowed, busy), ctx, _, tx| {
                        widgets::group_row(ctx, *id, name.clone(), *allowed, *busy, move |a| tx.send(a))
                    },
                ))
                .children(self.editor_at(EditorLocation::Group(g.id), cx))
        }))
    }
    fn render_feed(&self, panel: Panel, window: &Window, cx: &Context<Self>) -> Div {
        let Some(feed) = &self.feed else {
            return div();
        };
        let count = feed.users.len() + feed.unfollowed.len();
        let mut body = column().when(count > 0, |body| {
            body.child(self.user_card_grid(panel, feed, count, window, cx))
        });
        if !self.editing
            && let Some(request) = feed.next_request()
        {
            let scope = feed.scope.clone();
            let view = cx.weak_entity();
            body = on_list_near_bottom(
                body,
                PaginationTrigger::HalfViewportBeforeBottom,
                px(0.),
                move |cx| {
                    let _ = view.update(cx, |view, cx| view.append_relation_feed(&scope, request, cx));
                },
            );
        }
        match &feed.load {
            FeedLoad::Loading { request: FeedRequest::Append(_), .. } => {
                body.child(self.muted("正在加载更多…"))
            }
            FeedLoad::Loading { .. } if count == 0 => body.child(self.muted("正在读取列表…")),
            FeedLoad::Failed { error, .. } => {
                body.child(self.message("feed-error", error.to_string(), vec![("重试", A::Retry)]))
            }
            FeedLoad::Idle if count == 0 && feed.loaded() && feed.next_request().is_none() => {
                body.child(self.empty_list(panel))
            }
            _ => body,
        }
    }

    fn render_list(&self, panel: Panel, cx: &Context<Self>) -> Div {
        let Some(list) = &self.listing else {
            return div();
        };
        let page = list.page.get();
        let mut actions = vec![];
        if let Some(previous) = NonZeroU64::new(page - 1) {
            actions.push(("上一页", A::Page(previous)));
        }
        match &list.data {
            Read::Idle | Read::Loading { .. } => self.muted("正在读取列表…"),
            Read::Failed(error) => {
                actions.push(("重试", A::RetryPage));
                self.message("page-error", error.to_string(), actions)
            }
            Read::Ready(list) => {
                if list.has_more {
                    actions.push(("下一页", A::Page(self.current_page().saturating_add(1))));
                }
                column()
                    .when(list.users.is_empty(), |body| body.child(self.empty_list(panel)))
                    .children(list.users.iter().map(|user| self.list_user(panel, user, cx)))
                    .when(!actions.is_empty(), |body| {
                        body.child(self.message("relation-pages", format!("第 {page} 页"), actions))
                    })
            }
        }
    }
    fn empty_list(&self, panel: Panel) -> Div {
        let title = match self.presentation {
            Presentation::Profile => "此列表暂无用户。",
            Presentation::Blacklist => "平台黑名单为空",
            Presentation::Connections(_) => match (&self.following, panel) {
                (_, Panel::Fans) if self.connections.mutual_only => "暂无互相关注的粉丝",
                (_, Panel::Fans) => "暂无粉丝",
                (Following::Search(_), _) => "没有匹配的关注",
                (Following::Quiet, _) => "暂无悄悄关注",
                (Following::Group(_), _) => "此分组暂无用户",
                _ => "暂无关注",
            },
        };
        div().w_full().child(host::panel(
            "relation-empty",
            self.palette,
            title,
            &self.events,
            vec![],
            |title, ctx, s, _| {
                use nsh_core::prelude::*;
                ui_nsh_widgets::status::Notice::Empty
                    .panel(ctx, *title, None)
                    .flex_none()
                    .min_h(px(148. * s))
            },
        ))
    }
    fn list_user(&self, panel: Panel, user: &RelationUser, cx: &Context<Self>) -> Div {
        let uid = user.uid;
        let actions = match panel {
            Panel::Following if self.is_own() => vec![C::Group],
            Panel::Fans if self.is_own() => vec![C::RemoveFan],
            Panel::Blacklist => vec![C::Unblock],
            _ => vec![],
        };
        let data = widgets::ConnectionRow {
            name: user.name.clone(),
            avatar: user.avatar.clone(),
            signature: user.signature.clone(),
            actions,
            busy: self.editing,
        };
        column()
            .child(host::panel(
                ("relation-user", uid.get()),
                self.palette,
                (uid, data),
                &self.events,
                vec![],
                |(uid, row), ctx, _, tx| {
                    let uid = *uid;
                    row.render(ctx, move |a| tx.send(A::User(uid, a)))
                },
            ))
            .children(self.editor_at(EditorLocation::User(uid), cx))
    }
    fn hidden_users(&self, _: &Context<Self>) -> Div {
        match &self.hidden {
            Ok(users) if users.is_empty() => self.muted("本地屏蔽名单为空。"),
            Ok(users) => column().children(users.iter().map(|user| {
                let data = widgets::ConnectionRow {
                    name: user.label(),
                    avatar: None,
                    signature: None,
                    actions: vec![C::Unhide],
                    busy: self.editing,
                };
                host::panel(
                    ("hidden", user.uid.get()),
                    self.palette,
                    (user.uid, data),
                    &self.events,
                    vec![],
                    |(uid, data), ctx, _, tx| {
                        let uid = *uid;
                        data.render(ctx, move |action| tx.send(A::User(uid, action)))
                    },
                )
            })),
            Err(error) => self.muted(error),
        }
    }
    fn editor_at(&self, location: EditorLocation, cx: &Context<Self>) -> Option<Div> {
        let editor = self.editor.as_ref()?;
        let anchor = match editor {
            Editor::GroupName(None) if matches!(self.presentation, Presentation::Connections(_)) => {
                EditorLocation::Connections
            }
            Editor::GroupName(None) => EditorLocation::Groups,
            Editor::GroupName(Some(group))
            | Editor::Confirm { change: RelationEdit::DeleteGroup(group), .. } => {
                EditorLocation::Group(*group)
            }
            Editor::Assign { uid, .. }
            | Editor::Confirm { change: RelationEdit::Relationship(uid, _), .. }
                if *uid != self.uid =>
            {
                EditorLocation::User(*uid)
            }
            _ => EditorLocation::Profile,
        };
        (anchor == location).then(|| self.render_editor(editor, cx).children(self.feedback()))
    }

    fn feedback(&self) -> Option<Div> {
        if let Some(count) = self.batch_size {
            Some(self.muted(&format!("正在排队提交 {count} 项操作…")))
        } else if self.editing {
            Some(self.muted("正在提交操作…"))
        } else {
            self.notice.as_ref().map(|notice| self.muted(notice))
        }
    }

    fn render_editor(&self, editor: &Editor, _: &Context<Self>) -> Div {
        let mut data = widgets::RelationEditor {
            title: String::new(),
            hint: None,
            groups: vec![],
            report: vec![],
            reasons: vec![],
            hide: false,
            save: None,
            busy: self.editing,
        };
        let mut slots = vec![];
        match editor {
            Editor::GroupName(group) => {
                data.title = if group.is_some() {
                    "重命名分组"
                } else {
                    "新建分组"
                }
                .into();
                slots.push(Input::new(&self.name_input).small().into_any_element());
                data.save = Some(("保存", true));
            }
            Editor::Assign { name, choices, .. } => {
                data.title = format!("设置 {name} 的关注分组");
                match (choices, &self.groups) {
                    (Read::Ready(selected), Read::Ready(groups)) => {
                        let valid = selected.iter().all(|id| groups.iter().any(|g| g.id == *id));
                        data.groups = groups
                            .iter()
                            .filter(|g| g.id.is_custom())
                            .map(|g| (g.id.0, g.name.clone(), selected.contains(&g.id)))
                            .collect();
                        data.hint = if !valid {
                            Some("分组已变更，请重新打开设置。".into())
                        } else {
                            selected.is_empty().then(|| "将保存至默认分组。".into())
                        };
                        data.save = Some(("保存分组", valid));
                    }
                    (Read::Failed(error), _) | (_, Read::Failed(error)) => {
                        data.hint = Some(error.to_string())
                    }
                    _ => data.hint = Some("正在读取关注分组…".into()),
                }
            }
            Editor::Report { content, reason } => {
                data.title = format!("举报 {}", self.name);
                data.report = ReportContent::ALL
                    .into_iter()
                    .map(|c| (c.label(), content.contains(&c)))
                    .collect();
                data.reasons = ReportReason::ALL
                    .into_iter()
                    .map(|c| (c.label(), *reason == Some(c)))
                    .collect();
                data.hide = !self.has_hidden(self.uid);
                data.save = Some(("提交举报", !content.is_empty()));
            }
            Editor::Confirm { action, subject, .. } => {
                data.title = format!("确认{action}");
                data.hint = Some(subject.clone());
                data.save = Some(("确认", true));
            }
            Editor::FollowTime => {
                data.title = "关注时间".into();
                let time = match &self.status {
                    Read::Ready(status) => status.relationship.followed_at.filter(|v| *v > 0),
                    _ => None,
                };
                data.hint = Some(time.and_then(|time| DateTime::from_timestamp(time, 0)).map_or_else(
                    || "哔哩哔哩未返回关注时间。".into(),
                    |t| t.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string(),
                ));
            }
        }
        div().w_full().child(host::panel(
            "relation-editor",
            self.palette,
            (data, !slots.is_empty()),
            &self.events,
            slots,
            |(data, field), ctx, s, tx| {
                use nsh_core::prelude::*;
                data.render(
                    ctx,
                    view().child(
                        field.then(|| ui::nsh_host::slot(0).w(px(220. * s)).max_w_full().h(px(32. * s))),
                    ),
                    move |a| tx.send(a),
                )
            },
        ))
    }
    fn boxed(&self) -> Div {
        column()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(self.palette.panel_border())
            .bg(self.palette.surface_fill())
    }
}

fn column() -> Div {
    div().min_w_0().flex().flex_col().gap_2()
}

impl RelationsView {
    pub(super) fn dispatch(&mut self, event: A, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            A::User(uid, C::Open) => cx.emit(RelationsEvent::OpenSpace(uid)),
            _ if self.editing => (),
            A::Tab(fans) => {
                let tab = if fans {
                    OwnRelationsTab::Fans
                } else {
                    OwnRelationsTab::Following
                };
                if self.own_tab() != Some(tab) {
                    cx.emit(tab);
                }
            }
            A::Filter(Filter::Following(frequent)) => self.change_order(
                if frequent {
                    FollowOrder::Frequent
                } else {
                    FollowOrder::Recent
                },
                cx,
            ),
            A::Filter(Filter::Fans(mutual)) => self.set_mutual_filter(mutual, cx),
            A::Search => self.search_following(cx),
            A::Manage => self.toggle_group_management(cx),
            A::NewGroup => self.edit_name(None, "", window, cx),
            A::Group(group) => {
                if group.is_none() {
                    self.search_input
                        .update(cx, |input, cx| input.set_value("", window, cx));
                }
                self.set_following(group.map_or(Following::All, |id| Following::Group(GroupId(id))), cx)
            }
            A::Move(id, _) | A::Rename(id) | A::Delete(id) => {
                let Read::Ready(groups) = &self.groups else { return };
                let id = GroupId(id);
                let Some(group) = groups.iter().find(|g| g.id == id && id.is_custom()) else {
                    return;
                };
                let name = group.name.clone();
                match event {
                    A::Move(_, down) => {
                        let mut order = groups
                            .iter()
                            .filter(|g| g.id.is_custom())
                            .map(|g| g.id)
                            .collect::<Vec<_>>();
                        let Some(i) = order.iter().position(|&g| g == id) else {
                            return;
                        };
                        if let Some(j) = i.checked_add_signed(if down { 1 } else { -1 })
                            && j < order.len()
                        {
                            order.swap(i, j);
                            self.run_edit(RelationEdit::SortGroups(order), window, cx);
                        }
                    }
                    A::Rename(_) => self.edit_name(Some(id), &name, window, cx),
                    _ => self.open_editor(
                        Editor::Confirm {
                            action: "删除分组",
                            subject: name,
                            change: RelationEdit::DeleteGroup(id),
                        },
                        cx,
                    ),
                }
            }
            A::User(uid, action)
                if uid == self.uid
                    && !self.is_own()
                    && matches!(action, C::Whisper | C::Follow | C::Unfollow) =>
            {
                match action {
                    C::Whisper => window.dispatch_action(
                        Box::new(ui_core::actions::MessageUser(uid, self.name.clone())),
                        cx,
                    ),
                    _ => self.change_relationship(
                        action.label(),
                        if action == C::Follow {
                            RelationshipChange::Follow
                        } else {
                            RelationshipChange::Unfollow
                        },
                        window,
                        cx,
                    ),
                }
            }
            A::User(uid, C::Unhide) => self.set_hidden(uid, "", false, window, cx),
            A::User(uid, action) => {
                let Some(super::Listing { data: Read::Ready(page), .. }) = &self.listing else {
                    return;
                };
                let Some(user) = page.users.iter().find(|u| u.uid == uid) else {
                    return;
                };
                let name = user.name.clone();
                match action {
                    C::Group => self.open_assignment(uid, name, cx),
                    C::RemoveFan | C::Unblock => self.open_editor(
                        Editor::Confirm {
                            action: action.label(),
                            subject: name,
                            change: RelationEdit::Relationship(
                                uid,
                                if action == C::RemoveFan {
                                    RelationshipChange::RemoveFan
                                } else {
                                    RelationshipChange::Unblock
                                },
                            ),
                        },
                        cx,
                    ),
                    _ => (),
                }
            }
            A::RetryPage => self.load_page(self.current_page(), cx),
            A::RetryStatus => self.load_status(cx),
            A::Page(page) => self.go_to_page(page, cx),
            A::Retry => self.retry_relation_feed(cx),
            A::RetryGroups => self.load_groups(cx),
            A::Cancel => self.close_editor(cx),
            A::Save => match &self.editor {
                Some(Editor::GroupName(_)) => self.save_group_name(window, cx),
                Some(Editor::Assign { uid, choices: Read::Ready(choices), .. }) => {
                    self.run_edit(RelationEdit::AssignGroups(*uid, choices.clone()), window, cx)
                }
                Some(Editor::Confirm { change, .. }) => self.run_edit(change.clone(), window, cx),
                Some(Editor::Report { content, reason }) if !content.is_empty() => self.run_edit(
                    RelationEdit::Report {
                        target: self.uid,
                        content: content.clone(),
                        reason: *reason,
                    },
                    window,
                    cx,
                ),
                _ => (),
            },
            A::Hide => {
                self.set_hidden(self.uid, &self.name.clone(), true, window, cx);
                if self.has_hidden(self.uid) {
                    self.close_editor(cx)
                }
            }
            A::Assign(id) => {
                if let Some(Editor::Assign { choices: Read::Ready(choices), .. }) = &mut self.editor {
                    if !choices.remove(&GroupId(id)) {
                        choices.insert(GroupId(id));
                    }
                    cx.notify();
                }
            }
            A::Content(index) => {
                if let Some(Editor::Report { content, .. }) = &mut self.editor
                    && let Some(choice) = ReportContent::ALL.get(index)
                {
                    if !content.remove(choice) {
                        content.insert(*choice);
                    }
                    cx.notify();
                }
            }
            A::Reason(index) => {
                if let Some(Editor::Report { reason, .. }) = &mut self.editor
                    && let Some(choice) = ReportReason::ALL.get(index)
                {
                    *reason = (*reason != Some(*choice)).then_some(*choice);
                    cx.notify();
                }
            }
        }
    }
}
