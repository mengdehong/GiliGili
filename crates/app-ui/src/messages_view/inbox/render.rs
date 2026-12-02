use app_core::{
    links::LinkTarget,
    messages::{InboxEntry, InboxLink, MessageBody, NoticeKind, SessionGroup},
};
use gpui_kit::{
    Context, Div, FontWeight, ObjectFit, Window,
    assets::IconName,
    component::{
        Disableable, Selectable,
        button::{Button, ButtonVariants},
        input::Input,
        menu::{ContextMenuExt, DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};
use std::sync::LazyLock;

use crate::{
    messages_view::MessageEvent,
    ui::{
        self,
        split::{HandleEdge, horizontal_split_handle},
    },
};

use super::{
    Chat, ChatAction, ChatPane, Conversation, Load, Message, MessagesView, Peer, ReportReason,
};

impl MessagesView {
    pub(in crate::messages_view) fn inbox_view(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let chat = self.inbox.chat.as_ref();
        let narrow = self.layout.narrow();
        let list_width = self.layout.inbox_width();
        let compact_rows = list_width < 300.;
        let width = px(list_width * self.layout.scale);
        div()
            .flex_1()
            .flex()
            .min_h_0()
            .min_w_0()
            .when(!narrow || chat.is_none(), |row| {
                let sessions = self.scroll_panel(
                    "session-list",
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(self.inbox.entries.items.iter().enumerate().map(
                            |(index, entry)| self.inbox_row(index, entry, compact_rows, cx),
                        ))
                        .child(self.list_status(
                            &self.inbox.entries,
                            "暂无会话",
                            "加载更多会话",
                            "more-sessions",
                            Self::load_inbox,
                            cx,
                        )),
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
                        .child(self.inbox_toolbar(cx))
                        .child(self.divider())
                        .child(sessions.when(!narrow, |list| list.mr(px(5.))))
                        .when(!narrow, |column| {
                            column.child(horizontal_split_handle(
                                "inbox-divider",
                                width,
                                HandleEdge::Trailing,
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
            .children(chat.map(|chat| self.chat_view(chat, cx)))
            .when(!narrow && chat.is_none(), |row| {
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

    fn inbox_toolbar(&self, cx: &Context<Self>) -> Div {
        let menu = self.inbox.menu.as_ref();
        div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_1()
            .px_3()
            .py_2()
            .child(
                div()
                    .flex()
                    .gap_1()
                    .items_center()
                    .children((self.inbox.group != SessionGroup::MAIN).then(|| {
                        Button::new("return-to-main-inbox")
                            .icon(IconName::ArrowLeft)
                            .ghost()
                            .tooltip("返回会话")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.open_group(SessionGroup::MAIN, "会话".into(), cx)
                            }))
                    }))
                    .child(self.title(self.inbox.title.clone())),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        Button::new("refresh-sessions")
                            .icon(IconName::RefreshCw)
                            .ghost()
                            .tooltip("刷新会话")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.load_inbox(true, cx);
                                view.refresh_unread(cx);
                            })),
                    )
                    .children(menu.filter(|menu| menu.read_all).map(|_| {
                        self.write_button("mark-group-read", "一键已读").on_click(
                            cx.listener(|view, _, window, cx| view.act_on_group(false, window, cx)),
                        )
                    }))
                    .children(menu.filter(|menu| menu.clear).map(|_| {
                        self.write_button("clear-group", "清空会话").on_click(
                            cx.listener(|view, _, window, cx| view.act_on_group(true, window, cx)),
                        )
                    })),
            )
    }

    fn inbox_row(
        &self,
        index: usize,
        entry: &InboxEntry,
        compact: bool,
        cx: &Context<Self>,
    ) -> Div {
        let (name, avatar, preview, count, selected) = match entry {
            InboxEntry::Conversation(conversation) => (
                &conversation.name,
                conversation.avatar.as_ref(),
                &conversation.preview,
                conversation.unread,
                self.inbox
                    .chat
                    .as_ref()
                    .is_some_and(|chat| chat.peer.id == conversation.id),
            ),
            InboxEntry::Group {
                title,
                preview,
                avatar,
                unread,
                ..
            } => (title, avatar.as_ref(), preview, *unread, false),
            InboxEntry::Link {
                title,
                preview,
                avatar,
                unread,
                target,
            } => {
                let unread = match target {
                    InboxLink::SystemNotices => {
                        self.unread_counts().map_or(*unread, |counts| counts.system)
                    }
                    InboxLink::Url(_) => *unread,
                };
                (title, avatar.as_ref(), preview, unread, false)
            }
        };
        let time = match entry {
            InboxEntry::Conversation(conversation) if conversation.timestamp > 0 => {
                Some(timestamp(conversation.timestamp))
            }
            _ => None,
        };
        let actions = match entry {
            InboxEntry::Conversation(conversation) => {
                Some(self.conversation_menu(index, conversation, cx))
            }
            _ => None,
        };
        let metadata = (time.is_some() || count > 0).then(|| {
            div()
                .flex()
                .flex_none()
                .gap_1()
                .when(compact, |row| row.flex_wrap().items_center())
                .when(!compact, |column| column.flex_col().items_end())
                .children(time.map(|time| self.caption(time).whitespace_nowrap()))
                .children((count > 0).then(|| {
                    ui::badge(
                        self.palette,
                        if count > 99 {
                            "99+ 未读".into()
                        } else {
                            format!("{count} 未读")
                        },
                        Some(self.palette.info),
                        false,
                    )
                    .whitespace_nowrap()
                }))
        });
        let (below_preview, trailing) = if compact {
            (metadata, None)
        } else {
            (None, metadata)
        };
        let scale = self.layout.scale;
        let avatar_size = px(if compact { 32. } else { 36. } * scale);
        let entry = entry.clone();
        let row = div()
            .id(("session-row", index))
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .min_w_0()
            .flex_1()
            .flex()
            .gap_2()
            .items_center()
            .p_2()
            .when(compact, |row| row.px_1().gap_1())
            .rounded_md()
            .min_h(px(64. * scale))
            .when(selected, |row| row.bg(rgb(self.palette.selection)))
            .hover(|style| style.bg(rgb(self.palette.hover)))
            .child(self.avatar(avatar, name).size(avatar_size))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .when(compact, |details| details.gap(px(2. * scale)))
                    .child(self.title(name.clone()).truncate())
                    .child(self.caption(preview.clone()).truncate())
                    .children(below_preview),
            )
            .children(trailing)
            .on_click(cx.listener(move |view, _, window, cx| match &entry {
                InboxEntry::Conversation(conversation) => {
                    view.open_chat(Peer::from(conversation), window, cx);
                }
                InboxEntry::Group { group, title, .. } => {
                    view.open_group(*group, title.clone(), cx)
                }
                InboxEntry::Link { target, .. } => match target {
                    InboxLink::SystemNotices => view.open_notices(NoticeKind::System, cx),
                    InboxLink::Url(url) => cx.emit(MessageEvent::Open(url.clone())),
                },
            }));
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(row)
            .children(actions)
    }

    fn conversation_menu(
        &self,
        index: usize,
        conversation: &Conversation,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let id = conversation.id;
        let view = cx.weak_entity();
        let actions = [
            ("标记已读", ChatAction::Read),
            (
                if conversation.pinned {
                    "取消置顶"
                } else {
                    "置顶"
                },
                ChatAction::Pin(!conversation.pinned),
            ),
            (
                if conversation.muted {
                    "取消免打扰"
                } else {
                    "设为免打扰"
                },
                ChatAction::Mute(!conversation.muted),
            ),
            ("删除会话", ChatAction::Remove),
        ];
        Button::new(("session-actions", index))
            .ghost()
            .icon(IconName::Ellipsis)
            .tooltip("会话操作")
            .accessibility_label("会话操作")
            .disabled(self.work.is_some())
            .dropdown_menu(move |mut menu, _, _| {
                for (label, action) in actions {
                    if !id.is_direct() && matches!(action, ChatAction::Mute(_)) {
                        continue;
                    }
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        let _ =
                            view.update(cx, |view, cx| view.act_on_chat(id, action, window, cx));
                    }));
                }
                menu
            })
    }

    fn chat_view(&self, chat: &Chat, cx: &Context<Self>) -> Div {
        let profile = app_core::links::LinkTarget::user_home(chat.peer.id.uid()).to_string();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px_3()
            .py_2()
            .flex_none()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(self.layout.narrow().then(|| {
                        Button::new("close-chat")
                            .ghost()
                            .icon(IconName::ArrowLeft)
                            .tooltip("返回会话")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.inbox.chat = None;
                                cx.notify();
                            }))
                    }))
                    .child(self.avatar(chat.peer.avatar.as_ref(), &chat.peer.name))
                    .when(chat.peer.id.is_direct(), |info| {
                        info.child(
                            Button::new("chat-peer")
                                .ghost()
                                .min_w_0()
                                .flex_shrink(1.)
                                .label(chat.peer.name.clone())
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(MessageEvent::Open(profile.clone()))
                                })),
                        )
                    })
                    .when(!chat.peer.id.is_direct(), |info| {
                        info.child(self.title(chat.peer.name.clone()).truncate())
                    }),
            )
            .child(match chat.pane {
                ChatPane::Messages => self
                    .header_button("chat-settings", "聊天设置", IconName::Settings)
                    .on_click(cx.listener(|view, _, _, cx| view.load_chat_settings(cx))),
                _ => self
                    .header_button("return-to-chat", "返回聊天", IconName::ArrowLeft)
                    .on_click(cx.listener(|view, _, _, cx| view.close_chat_pane(cx))),
            });
        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(rgb(self.palette.surface))
            .child(header)
            .child(self.divider())
            .child(match &chat.pane {
                ChatPane::Messages => self.chat_history(chat, cx),
                ChatPane::Settings(settings) => self.chat_settings_view(chat, settings, cx),
                ChatPane::Report {
                    message,
                    reason,
                    details,
                } => {
                    let kind = if message.is_some() {
                        "举报消息"
                    } else {
                        "举报聊天对象"
                    };
                    div()
                        .flex_1()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(self.title(kind))
                        .child(
                            div().flex().flex_wrap().gap_1().children(
                                ReportReason::ALL
                                    .into_iter()
                                    .enumerate()
                                    .map(|(index, option)| {
                                        Button::new(("chat-report-reason", index))
                                            .label(option.label())
                                            .selected(*reason == option)
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                if let Some(Chat {
                                                    pane: ChatPane::Report { reason, .. },
                                                    ..
                                                }) = &mut view.inbox.chat
                                                {
                                                    *reason = option;
                                                    cx.notify();
                                                }
                                            }))
                                    }),
                            ),
                        )
                        .child(Input::new(details))
                        .child(
                            self.write_button("submit-chat-report", "提交举报")
                                .primary()
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.submit_report(window, cx)
                                })),
                        )
                }
            })
    }

    fn chat_history(&self, chat: &Chat, cx: &Context<Self>) -> Div {
        let account = self
            .client
            .as_ref()
            .expect("chat requires an account")
            .account();
        let owner = account.mid;
        let can_send = chat.picture.is_some() || !chat.composer.read(cx).value().trim().is_empty();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(ui::scroll_area(
                &chat.scroll,
                div()
                    .id("conversation-history")
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().flex().justify_center().child(self.list_status(
                        &chat.messages,
                        "暂无私信",
                        "更早的消息",
                        "older-messages",
                        Self::load_history,
                        cx,
                    )))
                    .children(
                        chat.messages
                            .items
                            .iter()
                            .enumerate()
                            .map(|(index, message)| {
                                self.message_row(index, owner, chat, message, cx)
                            }),
                    ),
            ))
            .child(self.divider())
            .child(
                div()
                    .flex_none()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(chat.emoji_open.then(|| self.emote_picker(chat, cx)))
                    .children(chat.picture.as_ref().map(|path| {
                        let name = path
                            .file_name()
                            .unwrap_or(path.as_os_str())
                            .to_string_lossy()
                            .into_owned();
                        div()
                            .flex()
                            .gap_2()
                            .items_center()
                            .child(self.caption(name))
                            .child(
                                self.header_button(
                                    "remove-message-picture",
                                    "移除图片",
                                    IconName::X,
                                )
                                .on_click(cx.listener(
                                    |view, _, _, cx| {
                                        if let Some(chat) = &mut view.inbox.chat {
                                            chat.picture = None;
                                            cx.notify();
                                        }
                                    },
                                )),
                            )
                    }))
                    .child(self.caption(crate::account_view::composer_account(Some(account))))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("message-picture")
                                    .ghost()
                                    .icon(IconName::Image)
                                    .tooltip("添加图片")
                                    .accessibility_label("添加图片")
                                    .disabled(self.work.is_some() || chat.picture_prompt.is_some())
                                    .on_click(
                                        cx.listener(|view, _, _, cx| view.choose_picture(cx)),
                                    ),
                            )
                            .child(
                                Button::new("message-emoji")
                                    .ghost()
                                    .label("表情")
                                    .selected(chat.emoji_open)
                                    .on_click(cx.listener(|view, _, _, cx| view.toggle_emotes(cx))),
                            )
                            .child(div().flex_1().min_w_0().child(Input::new(&chat.composer)))
                            .child(
                                Button::new("send-message")
                                    .primary()
                                    .label(if chat.picture.is_some() {
                                        "发送图片"
                                    } else {
                                        "发送"
                                    })
                                    .disabled(!can_send || self.work.is_some())
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.send_chat(window, cx)
                                    })),
                            ),
                    ),
            )
    }

    fn emote_picker(&self, chat: &Chat, cx: &Context<Self>) -> Div {
        match chat.emotes.as_ref() {
            Some(Load::Ready(emotes)) if emotes.is_empty() => self.caption("暂无表情"),
            Some(Load::Ready(emotes)) => div().child(
                div()
                    .id("message-emotes")
                    .max_h(px(152.))
                    .overflow_y_scroll()
                    .child(div().flex().flex_wrap().gap_2().children(
                        emotes.iter().enumerate().map(|(index, emote)| {
                            let token = emote.token.clone();
                            div()
                                .id(("chat-emote", index))
                                .focusable()
                                .tab_stop(true)
                                .cursor_pointer()
                                .size(px(40.))
                                .rounded_md()
                                .p_1()
                                .hover(|style| style.bg(rgb(self.palette.hover)))
                                .child(ui::cover(Some(&emote.url), ObjectFit::Contain))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    if let Some(chat) = &view.inbox.chat {
                                        chat.composer.update(cx, |input, cx| {
                                            input.insert(token.clone(), window, cx);
                                            input.focus(window, cx);
                                        });
                                        cx.notify();
                                    }
                                }))
                        }),
                    )),
            ),
            Some(Load::Failed(error)) => div()
                .flex()
                .items_center()
                .gap_2()
                .child(self.caption(error.to_string()))
                .child(
                    self.refresh_button("retry-message-emotes", "重试")
                        .on_click(cx.listener(|view, _, _, cx| view.load_emotes(cx))),
                ),
            _ => self.caption("正在加载表情…"),
        }
    }

    fn message_row(
        &self,
        index: usize,
        owner: std::num::NonZeroU64,
        chat: &Chat,
        message: &Message,
        cx: &Context<Self>,
    ) -> Div {
        let own = message.sender == Some(owner);
        let id = chat.peer.id;
        let recall = message.can_recall(owner);
        let report = message.can_report(owner);
        let target = message.clone();
        let view = cx.weak_entity();
        let menu =
            move |mut menu: gpui_kit::component::menu::PopupMenu,
                  _: &mut gpui_kit::Window,
                  _: &mut gpui_kit::Context<gpui_kit::component::menu::PopupMenu>| {
                if recall {
                    let view = view.clone();
                    let message = target.clone();
                    menu = menu.item(PopupMenuItem::new("撤回").on_click(move |_, window, cx| {
                        let _ = view.update(cx, |view, cx| {
                            view.recall_message(id, message.clone(), window, cx)
                        });
                    }));
                }
                if report {
                    let view = view.clone();
                    let message = target.clone();
                    menu = menu.item(PopupMenuItem::new("举报消息").on_click(
                        move |_, window, cx| {
                            let _ = view.update(cx, |view, cx| {
                                view.open_report(Some(message.clone()), window, cx)
                            });
                        },
                    ));
                }
                menu
            };
        let bubble = div()
            .id(("chat-message", index))
            .max_w(px(510.))
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .py_2()
            .rounded_lg()
            .bg(rgb(if own {
                self.palette.hover
            } else {
                self.palette.background
            }))
            .child(self.message_body(chat, &message.body, cx));
        let bubble = if (recall || report) && self.work.is_none() {
            bubble.context_menu(menu.clone()).into_any_element()
        } else {
            bubble.into_any_element()
        };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .when(own, |row| row.items_end())
            .when(!own, |row| row.items_start())
            .child(self.caption(timestamp(message.timestamp)))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_1()
                    .min_w_0()
                    .max_w_full()
                    .children((own && (recall || report)).then(|| {
                        Button::new(("chat-message-menu", index))
                            .ghost()
                            .icon(IconName::Ellipsis)
                            .tooltip("消息操作")
                            .disabled(self.work.is_some())
                            .dropdown_menu(menu.clone())
                    }))
                    .child(bubble)
                    .children((!own && (recall || report)).then(|| {
                        Button::new(("chat-message-menu", index))
                            .ghost()
                            .icon(IconName::Ellipsis)
                            .tooltip("消息操作")
                            .disabled(self.work.is_some())
                            .dropdown_menu(menu.clone())
                    })),
            )
    }

    fn message_text(&self, chat: &Chat, text: &str) -> Div {
        static TOKENS: LazyLock<regex::Regex> =
            LazyLock::new(|| regex::Regex::new(r"\[[^\[\]\r\n]+\]").expect("emote token"));
        let mut row = div().flex().flex_wrap().items_center();
        let mut end = 0;
        for token in TOKENS.find_iter(text) {
            let url = chat.history_emotes.get(token.as_str()).or_else(|| {
                let Some(Load::Ready(emotes)) = &chat.emotes else {
                    return None;
                };
                emotes
                    .iter()
                    .find(|emote| emote.token == token.as_str())
                    .map(|emote| &emote.url)
            });
            if let Some(url) = url {
                row = row
                    .children((end < token.start()).then(|| text[end..token.start()].to_owned()))
                    .child(
                        div()
                            .size(px(24.))
                            .flex_none()
                            .child(ui::cover(Some(url), ObjectFit::Contain)),
                    );
                end = token.end();
            }
        }
        row.children((end < text.len()).then(|| text[end..].to_owned()))
    }

    fn message_body(&self, chat: &Chat, body: &MessageBody, cx: &Context<Self>) -> Div {
        match body {
            MessageBody::Text(text) => div()
                .text_sm()
                .child(self.message_text(chat, text))
                .children(
                    LinkTarget::parse(text)
                        .map(|_| self.content_button(text.clone(), "打开链接", cx)),
                ),
            MessageBody::Image { url, width, height } => {
                let ratio = (*width as f32 / (*height).max(1) as f32).clamp(0.45, 2.5);
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .w(px((200. * ratio).min(320.)))
                            .h(px((200. / ratio).min(224.)))
                            .max_w_full()
                            .rounded_md()
                            .overflow_hidden()
                            .child(ui::original_image(url, ObjectFit::Contain)),
                    )
                    .child(self.content_button(url.clone(), "查看原图", cx))
            }
            MessageBody::Card {
                title,
                description,
                cover,
                url,
                expired,
            } => div()
                .flex()
                .gap_3()
                .items_start()
                .min_w_0()
                .children(cover.as_ref().map(|cover| {
                    div()
                        .w(px(92.))
                        .h(px(56.))
                        .flex_none()
                        .rounded_md()
                        .overflow_hidden()
                        .child(ui::cover(Some(cover), ObjectFit::Cover))
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(self.title(title.clone()))
                        .children(
                            (!description.is_empty()).then(|| self.caption(description.clone())),
                        )
                        .children((*expired).then(|| self.caption("该内容已失效")))
                        .children(
                            url.as_ref()
                                .filter(|_| !*expired)
                                .map(|url| self.content_button(url.clone(), "打开内容", cx)),
                        ),
                ),
            MessageBody::Recalled => self.caption("消息已撤回"),
            MessageBody::Unsupported => self.caption("暂不支持显示此消息"),
        }
    }

    fn chat_settings_view(
        &self,
        chat: &Chat,
        settings: &Load<app_core::messages::ChatSettings>,
        cx: &Context<Self>,
    ) -> Div {
        let id = chat.peer.id;
        let list = match settings {
            Load::Loading => self.caption("正在加载聊天设置…"),
            Load::Failed(error) => div()
                .flex()
                .items_center()
                .gap_2()
                .child(self.caption(error.to_string()))
                .child(
                    self.refresh_button("retry-chat-settings", "重试")
                        .on_click(cx.listener(|view, _, _, cx| view.load_chat_settings(cx))),
                ),
            Load::Ready(settings) => {
                let options = [
                    (
                        "内容推送",
                        settings.push.map(|push| (push, ChatAction::Push(!push))),
                    ),
                    (
                        "免打扰",
                        id.is_direct()
                            .then_some((settings.muted, ChatAction::Mute(!settings.muted))),
                    ),
                    (
                        "置顶会话",
                        Some((settings.pinned, ChatAction::Pin(!settings.pinned))),
                    ),
                    (
                        "拉黑聊天对象",
                        id.is_direct()
                            .then_some((settings.blocked, ChatAction::Block(!settings.blocked))),
                    ),
                ];
                div().flex().flex_col().gap_2().children(
                    options
                        .into_iter()
                        .enumerate()
                        .filter_map(|(index, (label, state))| {
                            let (enabled, action) = state?;
                            Some(
                                div()
                                    .flex()
                                    .gap_4()
                                    .items_center()
                                    .justify_between()
                                    .p_2()
                                    .child(label)
                                    .child(
                                        self.write_button(
                                            ("chat-setting", index),
                                            if enabled { "已开启" } else { "已关闭" },
                                        )
                                        .selected(enabled)
                                        .on_click(
                                            cx.listener(move |view, _, window, cx| {
                                                view.act_on_chat(id, action, window, cx)
                                            }),
                                        ),
                                    ),
                            )
                        }),
                )
            }
        };
        div().flex_1().min_h_0().flex().flex_col().child(self.scroll_panel(
            "conversation-settings",
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    self.title("聊天设置")
                        .text_lg()
                        .font_weight(FontWeight::BOLD),
                )
                .child(list)
                .child(self.divider())
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .when(id.is_direct(), |row| {
                            row.child(
                                self.write_button("report-chat-peer", "举报聊天对象")
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.open_report(None, window, cx)
                                    })),
                            )
                        })
                        .child(self.write_button("delete-open-chat", "删除会话").on_click(
                            cx.listener(move |view, _, window, cx| {
                                view.act_on_chat(id, ChatAction::Remove, window, cx)
                            }),
                        )),
                ),
        ))
    }
}

fn timestamp(seconds: u64) -> String {
    i64::try_from(seconds)
        .ok()
        .and_then(|seconds| chrono::DateTime::from_timestamp_secs(seconds))
        .map(|time| {
            time.with_timezone(&chrono::Local)
                .format("%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}
