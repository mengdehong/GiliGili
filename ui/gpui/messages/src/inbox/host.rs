use app_core::{
    accounts::{Account, Identity},
    messages::{InboxEntry, MessageTarget, MessageBody, SessionGroup},
};
use gpui_kit::{
    Context, Div, Window,
    assets::IconName,
    base::input::InputEvent,
    component::{
        button::{Button, ButtonVariants},
        input::{Input, Textarea},
    },
    div,
    prelude::*,
    px,
};
use crate::{
    Screen, Command, Content,
    surface::{ChatCommand as ChatOp, system_runs},
};
use ui_kit::ui::{
    self,
    split::{HandleEdge, horizontal_split_handle},
};
use ui_nsh_widgets::{
    dynamics::Tool,
    messages::{self as m, SessionAction},
    rich_text::Run,
};
use super::{Chat, ChatAction, ChatPane, Load, Message, MessagesView, Peer, ReportReason};

const CHAT_WIDTH: f32 = 800.;
fn chat_column() -> Div {
    div().w_full().max_w(ui::rem(CHAT_WIDTH)).mx_auto().px_3()
}

impl MessagesView {
    pub(crate) fn inbox_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (filter, _) = self.inbox.filter.get_or_insert_with(|| {
            let input = super::input("筛选会话…", window, cx);
            let events = cx.subscribe(&input, |view, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    view.inbox.matches = None;
                    view.inbox.entries.rows.reset(1);
                    cx.notify();
                }
            });
            (input, events)
        });
        let filter = filter.clone();
        let query = filter.read(cx).value().trim().to_lowercase();
        let matches = self.inbox.matches.get_or_insert_with(|| {
            self.inbox
                .entries
                .items
                .iter()
                .enumerate()
                .filter(|(_, entry)| matches_session(entry, &query))
                .map(|(index, _)| index)
                .collect()
        });
        let count = matches.len();
        if self.inbox.entries.rows.item_count() != count + 1 {
            let top = self.inbox.entries.rows.logical_scroll_top();
            self.inbox.entries.rows.reset(count + 1);
            self.inbox.entries.rows.scroll_to(top);
        }
        let assistant = self.assistant_view(cx);
        let chat = self.inbox.chat.as_ref().filter(|_| assistant.is_none());
        let has_detail = assistant.is_some() || chat.is_some();
        let narrow = self.layout.narrow();
        let list_width = self.layout.inbox_width();

        let width = px(list_width * self.layout.scale);
        div()
            .flex_1()
            .flex()
            .min_h_0()
            .min_w_0()
            .when(!narrow || !has_detail, |row| {
                let no_matches = count == 0 && !query.is_empty() && !self.inbox.entries.items.is_empty();
                let sessions = ui::virtual_list(
                    "session-list",
                    &self.inbox.entries.rows,
                    cx,
                    move |view, row, cx| {
                        let body = if row == count {
                            div()
                                .children(no_matches.then(|| view.caption("没有匹配的会话").px_2()))
                                .child(view.list_status(
                                    &view.inbox.entries,
                                    "暂无会话",
                                    "加载更多会话",
                                    "more-sessions",
                                    Self::load_inbox,
                                    cx,
                                ))
                        } else {
                            let index = *view.inbox.matches.as_ref()?.get(row)?;
                            view.inbox_row(index, view.inbox.entries.items.get(index)?)
                        };
                        Some(
                            div()
                                .px_3()
                                .pb_1()
                                .when(row == 0, |row| row.pt_3())
                                .child(body)
                                .into_any_element(),
                        )
                    },
                );
                row.child(
                    div()
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .min_w_0()
                        .relative()
                        .when(narrow, |column| column.flex_1())
                        .when(!narrow, |column| column.w(width).flex_none())
                        .child(div().px_3().pt_3().child(ui::page::search_input(&filter, cx).w_full()))
                        .child(sessions.when(!narrow, |list| list.mr(px(5.))))
                        .when(!narrow, |column| {
                            column.child(horizontal_split_handle(
                                "inbox-divider",
                                width,
                                HandleEdge::Trailing,
                                self.palette,
                                window,
                                cx,
                                |view, width, _, cx| {
                                    if view.layout.resize_inbox(*width) {
                                        cx.notify();
                                    }
                                },
                            ))
                        }),
                )
            })
            .children(assistant)
            .children(chat.map(|chat| self.chat_view(chat, cx)))
            .when(!narrow && !has_detail, |row| {
                row.child(
                    div()
                        .flex_1()
                        .flex()
                        .justify_center()
                        .items_center()
                        .child(self.caption("选择会话或在通讯录中发起私信")),
                )
            })
    }

    pub(crate) fn inbox_group_controls(&self, cx: &Context<Self>) -> Option<Div> {
        let in_group = self.inbox.group != SessionGroup::MAIN;
        let menu = self.inbox.menu.as_ref();
        (in_group || menu.is_some_and(|menu| menu.clear)).then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .when(in_group, |controls| {
                    controls
                        .child(
                            Button::new("return-to-main-inbox")
                                .icon(IconName::ArrowLeft)
                                .ghost()
                                .tooltip("返回会话")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.open_group(SessionGroup::MAIN, "会话".into(), cx)
                                })),
                        )
                        .child(self.title(self.inbox.title.clone()))
                })
                .children(menu.filter(|menu| menu.clear).map(|_| {
                    self.write_button("clear-group", "清空会话")
                        .on_click(cx.listener(|view, _, window, cx| view.act_on_group(true, window, cx)))
                }))
        })
    }

    pub(crate) fn mark_group_read_button(&self, cx: &Context<Self>) -> Option<Button> {
        self.inbox.menu.as_ref().filter(|menu| menu.read_all).map(|_| {
            self.write_button("mark-group-read", "一键已读")
                .ghost()
                .icon(IconName::CheckCheck)
                .on_click(cx.listener(|view, _, window, cx| view.act_on_group(false, window, cx)))
        })
    }

    pub(crate) fn inbox_command(&mut self, cmd: Command, window: &mut Window, cx: &mut Context<Self>) {
        match cmd {
            Command::Peer(id, name, avatar) => self.open_chat(Peer { id, name, avatar }, window, cx),
            Command::Group(group, title) => self.open_group(group, title, cx),
            Command::Session(id, action) => {
                let action = match action {
                    SessionAction::Read => ChatAction::Read,
                    SessionAction::Pin(v) => ChatAction::Pin(v),
                    SessionAction::Mute(v) => ChatAction::Mute(v),
                    SessionAction::Delete => ChatAction::Remove,
                };
                self.act_on_chat(id, action, window, cx)
            }
            Command::Chat(id, op) => {
                let Some(chat) = self.inbox.chat.as_mut().filter(|c| c.peer.id == id) else {
                    return;
                };
                match op {
                    ChatOp::Back => {
                        self.inbox.chat = None;
                        cx.notify();
                    }
                    ChatOp::Settings => self.load_chat_settings(cx),
                    ChatOp::History => self.close_chat_pane(cx),
                    ChatOp::Picture => self.choose_picture(cx),
                    ChatOp::Send => self.send_chat(window, cx),
                    ChatOp::Emotes => self.toggle_emotes(cx),
                    ChatOp::RetryEmotes => self.load_emotes(cx),
                    ChatOp::Remove => {
                        chat.picture = None;
                        cx.notify();
                    }
                    ChatOp::Insert(token) => {
                        chat.composer.update(cx, |input, cx| {
                            input.insert(token, window, cx);
                            input.focus(window, cx);
                        });
                        cx.notify();
                    }
                    ChatOp::Details(key) => {
                        if !chat.expanded.remove(&key) {
                            chat.expanded.insert(key);
                        }
                        cx.notify();
                    }
                    ChatOp::Push(v) => self.act_on_chat(id, ChatAction::Push(v), window, cx),
                    ChatOp::Block(v) => self.act_on_chat(id, ChatAction::Block(v), window, cx),
                    ChatOp::Reason(i) => {
                        if let ChatPane::Report { reason, .. } = &mut chat.pane
                            && let Some(option) = ReportReason::ALL.get(i)
                        {
                            *reason = *option;
                            cx.notify()
                        }
                    }
                    ChatOp::SubmitReport => self.submit_report(window, cx),
                    ChatOp::Report(None) => self.open_report(None, window, cx),
                    ChatOp::Delete(key) | ChatOp::Recall(key) | ChatOp::Report(Some(key)) => {
                        let Ok(Some(client)) = &self.client else {
                            return;
                        };
                        let owner = client.owner();
                        let Some(message) = chat
                            .messages
                            .items
                            .iter()
                            .find(|m| m.owner == owner && m.key == Some(key))
                            .cloned()
                        else {
                            return;
                        };
                        match op {
                            ChatOp::Delete(_) => self.delete_local_message(owner, id, key, window, cx),
                            ChatOp::Recall(_) if message.can_recall(owner) => {
                                self.recall_message(id, message, window, cx)
                            }
                            ChatOp::Report(_) if message.can_report(owner) => {
                                self.open_report(Some(message), window, cx)
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn inbox_row(&self, index: usize, entry: &InboxEntry) -> Div {
        let (name, avatar, preview, count, selected) = match entry {
            InboxEntry::Conversation(conversation) => (
                &conversation.name,
                conversation.avatar.as_ref(),
                &conversation.preview,
                conversation.unread,
                matches!(self.screen, Screen::Inbox)
                    && self
                        .inbox
                        .chat
                        .as_ref()
                        .is_some_and(|chat| chat.peer.id == conversation.id),
            ),
            InboxEntry::Group { title, preview, avatar, unread, .. } => {
                (title, avatar.as_ref(), preview, *unread, false)
            }
            InboxEntry::Link { title, preview, avatar, unread, target } => {
                let unread = match target {
                    MessageTarget::Notices(kind) => {
                        self.unread_counts().map_or(*unread, |counts| counts.for_notice(*kind))
                    }
                    _ => *unread,
                };
                (title, avatar.as_ref(), preview, unread, false)
            }
        };
        let time = match entry {
            InboxEntry::Conversation(conversation) if conversation.timestamp > 0 => {
                local_time(conversation.timestamp).map(|time| {
                    if time.date_naive() == chrono::Local::now().date_naive() {
                        time.format("%H:%M").to_string()
                    } else {
                        time.format("%m-%d").to_string()
                    }
                })
            }
            _ => None,
        };
        let mut row = m::Conversation {
            name: name.clone(),
            avatar: avatar.cloned(),
            preview: preview.clone(),
            timestamp: time.unwrap_or_default(),
            unread: count,
            selected,
            ..Default::default()
        };
        let mut actions = vec![];
        let target = match entry {
            InboxEntry::Conversation(c) => {
                row.pinned = c.pinned;
                row.muted = c.muted;
                actions = m::session_actions(c.pinned, c.muted, c.id.is_direct())
                    .into_iter()
                    .map(|(title, op)| {
                        Tool::new(title, Command::Session(c.id, op)).enabled(self.work.is_none())
                    })
                    .collect();
                Command::Peer(c.id, c.name.clone(), c.avatar.clone())
            }
            InboxEntry::Group { group, title, .. } => Command::Group(*group, title.clone()),
            InboxEntry::Link { target, .. } => Command::Open(target.clone()),
        };
        div().w_full().child(
            self.surface(("session-row", index), Content::Conversation(row, Some(target), actions)),
        )
    }

    fn chat_view(&self, chat: &Chat, cx: &Context<Self>) -> Div {
        let id = chat.peer.id;
        let action = |label: &str, op| Tool::new(label, Command::Chat(id, op));
        let mut tools = vec![];
        if self.layout.narrow() {
            tools.push(action("返回会话", ChatOp::Back));
        }
        tools.push(if matches!(chat.pane, ChatPane::Messages) {
            action("聊天设置", ChatOp::Settings)
        } else {
            action("返回聊天", ChatOp::History)
        });
        let profile = id
            .is_direct()
            .then(|| Command::Url(app_core::links::LinkTarget::user_home(id.uid()).to_string()));
        let header = chat_column().py_2().child(self.surface(
            "chat-header",
            Content::Header(chat.peer.name.clone(), chat.peer.avatar.clone(), profile, tools),
        ));
        let ready = self.work.is_none();
        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(self.palette.surface_fill())
            .child(header)
            .child(self.divider())
            .child(match &chat.pane {
                ChatPane::Messages => self.chat_history(chat, cx),
                ChatPane::Report { message, reason, details } => {
                    let reasons = ReportReason::ALL
                        .into_iter()
                        .enumerate()
                        .map(|(i, r)| Tool {
                            label: r.label().into(),
                            active: r == *reason,
                            glyph: None,
                            action: Some(Command::Chat(id, ChatOp::Reason(i))),
                        })
                        .collect();
                    div()
                        .flex_1()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(self.title(if message.is_some() {
                            "举报消息"
                        } else {
                            "举报聊天对象"
                        }))
                        .child(self.surface("chat-reasons", Content::Tools(reasons)))
                        .child(Input::new(details))
                        .child(self.surface(
                            "chat-submit",
                            Content::Tools(vec![
                                action("提交举报", ChatOp::SubmitReport).enabled(ready),
                            ]),
                        ))
                }
                ChatPane::Settings(state) => {
                    let mut tools = vec![];
                    let title = match state {
                        Load::Loading => "正在加载聊天设置…".into(),
                        Load::Failed(err) => {
                            tools.push(action("重试", ChatOp::Settings));
                            err.to_string()
                        }
                        Load::Ready(settings) => {
                            let mut toggle = |label: &str, value: bool, command| {
                                tools.push(Tool {
                                    label: format!(
                                        "{label} · {}",
                                        if value { "已开启" } else { "已关闭" }
                                    ),
                                    active: value,
                                    glyph: None,
                                    action: ready.then_some(command),
                                })
                            };
                            if let Some(push) = settings.push {
                                toggle("内容推送", push, Command::Chat(id, ChatOp::Push(!push)));
                            }
                            toggle(
                                "置顶会话",
                                settings.pinned,
                                Command::Session(id, SessionAction::Pin(!settings.pinned)),
                            );
                            if id.is_direct() {
                                toggle(
                                    "免打扰",
                                    settings.muted,
                                    Command::Session(id, SessionAction::Mute(!settings.muted)),
                                );
                                toggle(
                                    "拉黑聊天对象",
                                    settings.blocked,
                                    Command::Chat(id, ChatOp::Block(!settings.blocked)),
                                );
                            }
                            "聊天设置".into()
                        }
                    };
                    if id.is_direct() {
                        tools.push(action("举报聊天对象", ChatOp::Report(None)).enabled(ready));
                    }
                    tools.push(
                        Tool::new("删除会话", Command::Session(id, SessionAction::Delete))
                            .enabled(ready),
                    );
                    self.scroll_panel(
                        "conversation-settings",
                        div()
                            .p_3()
                            .child(self.title(title))
                            .child(self.surface("chat-settings", Content::Tools(tools))),
                    )
                }
            })
    }
    fn chat_history(&self, chat: &Chat, cx: &Context<Self>) -> Div {
        let Some(client) = self.client.as_ref().ok().and_then(Option::as_ref) else {
            return ui::notice(self.palette, "无法读取聊天记录", Some("请先登录主账号。"));
        };
        let account = client.account();
        let own_avatar = self
            .accounts
            .read(cx)
            .summary(Identity::Saved(account.mid))
            .and_then(|profile| profile.avatar.as_ref());
        let own_avatar = own_avatar.cloned();
        let account = account.clone();
        let can_send = chat.picture.is_some() || !chat.composer.read(cx).value().trim().is_empty();
        let id = chat.peer.id;
        let ready = self.work.is_none();
        let mut actions = vec![
            Tool::new("添加图片", Command::Chat(id, ChatOp::Picture))
                .enabled(ready && chat.picture_prompt.is_none()),
            Tool::new("表情", Command::Chat(id, ChatOp::Emotes)),
        ];
        if let Some(path) = &chat.picture {
            let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
            actions.push(
                Tool::new(format!("移除 {name}"), Command::Chat(id, ChatOp::Remove)).enabled(ready),
            );
        }
        actions.push(
            Tool::new(
                if chat.picture.is_some() {
                    "发送图片"
                } else {
                    "发送"
                },
                Command::Chat(id, ChatOp::Send),
            )
            .enabled(can_send && ready),
        );
        let mut composer = self
            .surface(
                "chat-composer",
                Content::Composer(
                    (self.layout.chat_width().min(CHAT_WIDTH) - 21.).max(100.) * self.layout.scale,
                    self.palette.interface_alpha(),
                    [0.; 2],
                ),
            )
            .0;
        composer.slots.push(
            Textarea::new(&chat.composer)
                .appearance(false)
                .accessibility_id("message-editor")
                .into_any_element(),
        );
        composer.slots.push(
            self.surface("message-tools", Content::Tools(actions))
                .into_any_element(),
        );
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(ui::virtual_list(
                "conversation-history",
                &chat.messages.rows,
                cx,
                move |view, row, cx| {
                    let chat = view.inbox.chat.as_ref()?;
                    let wrap = chat_column().pb_3();
                    if row == 0 {
                        return Some(
                            wrap.pt_3()
                                .flex()
                                .justify_center()
                                .child(view.list_status(
                                    &chat.messages,
                                    "暂无私信",
                                    "更早的消息",
                                    "older-messages",
                                    Self::load_history,
                                    cx,
                                ))
                                .into_any_element(),
                        );
                    }
                    let index = row - 1;
                    let message = chat.messages.items.get(index)?;
                    let previous = index.checked_sub(1).map(|i| chat.messages.items[i].timestamp);
                    Some(
                        wrap.child(view.message_row(
                            index,
                            (&account, own_avatar.as_ref()),
                            chat,
                            message,
                            previous,
                        ))
                        .into_any_element(),
                    )
                },
            ))
            .child(
                chat_column()
                    .flex_none()
                    .pt_1()
                    .pb_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(chat.emoji_open.then(|| match &chat.emotes {
                        Some(Load::Ready(emotes)) => div().child(self.surface(
                            "chat-emotes",
                            Content::Emotes(
                                id,
                                emotes.iter().map(|e| (e.token.clone(), e.url.clone())).collect(),
                            ),
                        )),
                        Some(Load::Failed(error)) => {
                            div().child(self.caption(error.to_string())).child(self.surface(
                                "retry-emotes",
                                Content::Tools(vec![Tool::new(
                                    "重试",
                                    Command::Chat(id, ChatOp::RetryEmotes),
                                )]),
                            ))
                        }
                        _ => self.caption("正在加载表情…"),
                    }))
                    .child(composer),
            )
    }

    fn message_row(
        &self,
        index: usize,
        (account, own_avatar): (&Account, Option<&String>),
        chat: &Chat,
        message: &Message,
        previous: Option<u64>,
    ) -> Div {
        let owner = account.mid;
        let id = chat.peer.id;
        let mut bubble = body(&message.body, Some((chat, message)));
        bubble.outgoing = message.sender == Some(owner);
        bubble.avatar = if bubble.outgoing {
            own_avatar.cloned()
        } else {
            chat.peer.avatar.clone()
        };
        bubble.timestamp = time_separator(
            if matches!(message.body, MessageBody::Service(_) | MessageBody::System(_)) {
                None
            } else {
                previous
            },
            message.timestamp,
        );
        let mut actions = vec![];
        if let Some(key) = message.key.filter(|_| message.owner == owner && self.work.is_none()) {
            actions.push(Tool::new("删除", Command::Chat(id, ChatOp::Delete(key))));
            if message.can_recall(owner) {
                actions.push(Tool::new("撤回", Command::Chat(id, ChatOp::Recall(key))));
            }
            if message.can_report(owner) {
                actions.push(Tool::new("举报消息", Command::Chat(id, ChatOp::Report(Some(key)))));
            }
        }
        div().w_full().child(self.surface(
            ("chat-message", index),
            Content::Bubble(Box::new(bubble), actions, self.layout.chat_width() * self.layout.scale),
        ))
    }
    pub(super) fn assistant_body(&self, row: usize, item: &MessageBody) -> Div {
        div().w_full().child(self.surface(
            ("assistant-message", row),
            Content::Bubble(
                Box::new(body(item, None)),
                vec![],
                self.layout.chat_width() * self.layout.scale,
            ),
        ))
    }
}

fn body(item: &MessageBody, context: Option<(&Chat, &Message)>) -> m::Bubble<Command> {
    let mut bubble = m::Bubble {
        outgoing: false,
        name: None,
        timestamp: None,
        avatar: None,
        body: vec![],
        cover: None,
        image: None,
        heading: String::new(),
        details: vec![],
        actions: vec![],
        target: None,
        hint: String::new(),
    };
    match item {
        MessageBody::Text(text) => {
            bubble.body = super::text::runs(text, |token| context?.0.emote_url(token))
        }
        MessageBody::System(parts) => bubble.body = system_runs(parts),
        MessageBody::Image { url, .. } => {
            bubble.image = Some(url.clone());
            bubble.target = Some(Command::Url(url.clone()));
            bubble.hint = "查看原图".into();
        }
        MessageBody::Card { title, description, cover, target, expired } => {
            bubble.cover = cover.clone();
            bubble.heading = title.clone();
            if !description.is_empty() {
                bubble.body.push(Run::Plain(description.clone()));
            }
            bubble.target = target.clone().map(Command::Open);
            bubble.hint = if *expired {
                "该内容已失效"
            } else if target.is_none() {
                "链接不可用"
            } else if matches!(target, Some(MessageTarget::Web(_))) {
                "在浏览器打开 ↗"
            } else {
                ""
            }
            .into();
        }
        MessageBody::Service(n) => {
            bubble.heading = n.title.clone();
            if !n.text.is_empty() {
                bubble.body.push(Run::Plain(n.text.clone()));
            }
            if !n.details.is_empty() {
                let expanded =
                    if let Some((chat, key)) = context.and_then(|(chat, msg)| Some((chat, msg.key?))) {
                        let shown = chat.expanded.contains(&key);
                        bubble.actions.push(Tool::new(
                            if shown { "收起明细" } else { "展开明细" },
                            Command::Chat(chat.peer.id, ChatOp::Details(key)),
                        ));
                        shown
                    } else {
                        true
                    };
                if expanded {
                    bubble.details = n.details.clone();
                }
            }
            bubble.actions.extend(
                n.actions
                    .iter()
                    .map(|a| Tool::new(a.label.clone(), Command::Open(a.target.clone()))),
            );
            if n.unavailable {
                bubble.hint = "链接不可用".into();
            }
        }
        MessageBody::Recalled => bubble.hint = "消息已撤回".into(),
        MessageBody::Unsupported => bubble.hint = "暂不支持显示此消息".into(),
    }
    bubble
}
fn matches_session(entry: &InboxEntry, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let (name, preview) = match entry {
        InboxEntry::Conversation(conversation) => (&conversation.name, &conversation.preview),
        InboxEntry::Group { title, preview, .. } | InboxEntry::Link { title, preview, .. } => {
            (title, preview)
        }
    };
    name.to_lowercase().contains(query) || preview.to_lowercase().contains(query)
}

fn local_time(seconds: u64) -> Option<chrono::DateTime<chrono::Local>> {
    chrono::DateTime::from_timestamp_secs(i64::try_from(seconds).ok()?)
        .map(|time| time.with_timezone(&chrono::Local))
}

pub(super) fn time_separator(previous: Option<u64>, timestamp: u64) -> Option<String> {
    const GROUP_INTERVAL_SECONDS: u64 = 5 * 60;
    let time = local_time(timestamp).filter(|_| timestamp > 0)?;
    if let Some(previous) = previous
        && timestamp.saturating_sub(previous) <= GROUP_INTERVAL_SECONDS
        && local_time(previous).is_some_and(|previous| previous.date_naive() == time.date_naive())
    {
        return None;
    }
    use chrono::Datelike;
    let today = chrono::Local::now().date_naive();
    let format = if time.date_naive() == today {
        "今天 %H:%M"
    } else if time.year() == today.year() {
        "%-m月%-d日 %H:%M"
    } else {
        "%Y年%-m月%-d日 %H:%M"
    };
    Some(time.format(format).to_string())
}
