mod render;

use std::{
    collections::{BTreeMap, HashSet},
    num::NonZeroU64,
    path::PathBuf,
};

use app_core::{
    RequestError,
    comments::Emote,
    messages::{
        ChatSettings, Conversation, ConversationId, HistoryCursor, InboxCursor, InboxEntry,
        InboxMenu, Message, MessagesClient, Outgoing, ReadReceipt, ReportReason, SessionGroup,
    },
};
use gpui_kit::{
    AppContext, Context, Entity, PathPromptOptions, ScrollHandle, Subscription, Task, Window,
    base::input::{InputEvent, InputState, TextareaState},
    component::WindowExt,
};

use super::{Load, MessagesView, Paged, input};

pub(super) struct InboxState {
    group: SessionGroup,
    title: String,
    entries: Paged<InboxEntry, InboxCursor>,
    filter: Option<(Entity<InputState>, Subscription)>,
    menu: Option<InboxMenu>,
    request: Option<Task<()>>,
    read_request: Option<Task<()>>,
    loaded: bool,
    chat: Option<Chat>,
}

impl Default for InboxState {
    fn default() -> Self {
        Self {
            group: SessionGroup::MAIN,
            title: "会话".into(),
            entries: Paged::default(),
            filter: None,
            menu: None,
            request: None,
            read_request: None,
            loaded: false,
            chat: None,
        }
    }
}

impl InboxState {
    pub(super) fn needs_load(&self) -> bool {
        !self.loaded && self.request.is_none()
    }
}

#[derive(Clone)]
pub(super) struct Peer {
    id: ConversationId,
    name: String,
    avatar: Option<String>,
}

impl Peer {
    pub(super) fn direct(uid: NonZeroU64, name: String, avatar: Option<String>) -> Self {
        Self {
            id: ConversationId::direct(uid),
            name,
            avatar,
        }
    }

    pub(super) fn id(&self) -> ConversationId {
        self.id
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }
}

impl From<&Conversation> for Peer {
    fn from(conversation: &Conversation) -> Self {
        Self {
            id: conversation.id,
            name: conversation.name.clone(),
            avatar: conversation.avatar.clone(),
        }
    }
}

enum ChatPane {
    Messages,
    Settings(Load<ChatSettings>),
    Report {
        message: Option<Message>,
        reason: ReportReason,
        details: Entity<InputState>,
    },
}

struct Chat {
    peer: Peer,
    messages: Paged<Message, HistoryCursor>,
    scroll: ScrollHandle,
    history_request: Option<Task<()>>,
    receipt: Option<ReadReceipt>,
    history_emotes: BTreeMap<String, String>,
    deleted_messages: HashSet<NonZeroU64>,
    pane: ChatPane,
    settings_request: Option<Task<()>>,
    composer: Entity<TextareaState>,
    _composer_events: Subscription,
    picture: Option<PathBuf>,
    picture_prompt: Option<Task<()>>,
    emoji_open: bool,
    emotes: Option<Load<Vec<Emote>>>,
    emote_request: Option<Task<()>>,
}

#[derive(Clone, Copy)]
enum ChatAction {
    Read,
    Pin(bool),
    Mute(bool),
    Push(bool),
    Block(bool),
    Remove,
}

impl MessagesView {
    pub(super) fn load_inbox(&mut self, reset: bool, cx: &mut Context<Self>) {
        let Ok(Some(client)) = self.client.as_ref().cloned() else {
            return;
        };
        if !reset && self.inbox.request.is_some() {
            return;
        }
        let group = self.inbox.group;
        let cursor = self.inbox.entries.begin(reset);
        let first_page = cursor.is_none();
        self.inbox.request = Some(Self::fetch(
            cx,
            client,
            move |client| client.inbox(group, cursor.as_ref()),
            move |view, result, cx| {
                view.inbox.request = None;
                view.inbox.loaded = true;
                view.inbox.entries.complete(
                    result.map(|page| {
                        if first_page {
                            view.inbox.menu = Some(page.menu);
                        }
                        (page.entries, page.next)
                    }),
                    false,
                );
                cx.notify();
            },
        ));
        cx.notify();
    }

    fn open_group(&mut self, group: SessionGroup, title: String, cx: &mut Context<Self>) {
        self.inbox.group = group;
        self.inbox.title = title;
        self.inbox.menu = None;
        self.inbox.chat = None;
        self.load_inbox(true, cx);
    }

    pub(crate) fn message_user(
        &mut self,
        uid: NonZeroU64,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.inbox.group != SessionGroup::MAIN {
            self.open_group(SessionGroup::MAIN, "会话".into(), cx);
        }
        self.open_chat(Peer::direct(uid, name, None), window, cx);
    }

    pub(super) fn open_chat(&mut self, peer: Peer, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.screen, super::Screen::Contacts(_))
            && self.inbox.group != SessionGroup::MAIN
        {
            self.open_group(SessionGroup::MAIN, "会话".into(), cx);
        }
        self.open_inbox(cx);
        if let Some(chat) = self
            .inbox
            .chat
            .as_ref()
            .filter(|chat| chat.peer.id == peer.id)
        {
            if !matches!(chat.pane, ChatPane::Messages) {
                self.close_chat_pane(cx);
            }
            self.load_history(true, cx);
            return;
        }
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .submit_on_enter(true)
                .placeholder("输入私信…")
        });
        let composer_events =
            cx.subscribe_in(
                &composer,
                window,
                |view, _, event, window, cx| match event {
                    InputEvent::PressEnter { shift: false, .. } => view.send_chat(window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            );
        self.inbox.chat = Some(Chat {
            peer,
            messages: Paged::default(),
            scroll: ScrollHandle::new(),
            history_request: None,
            receipt: None,
            history_emotes: BTreeMap::new(),
            deleted_messages: HashSet::new(),
            pane: ChatPane::Messages,
            settings_request: None,
            composer,
            _composer_events: composer_events,
            picture: None,
            picture_prompt: None,
            emoji_open: false,
            emotes: None,
            emote_request: None,
        });
        self.load_history(true, cx);
    }

    pub(super) fn load_history(&mut self, reset: bool, cx: &mut Context<Self>) {
        let (Some(chat), Ok(Some(client))) =
            (self.inbox.chat.as_mut(), self.client.as_ref().cloned())
        else {
            return;
        };
        if !reset && chat.history_request.is_some() {
            return;
        }
        let id = chat.peer.id;
        if reset {
            chat.receipt = None;
        }
        let api = crate::application(cx);
        let cursor = chat.messages.begin(reset);
        let older = cursor.is_some();
        chat.history_request = Some(Self::fetch(
            cx,
            client,
            move |client| api.message_history(client, id, cursor.as_ref()),
            move |view, result, cx| {
                let Some(chat) = view.inbox.chat.as_mut() else {
                    return;
                };
                chat.history_request = None;
                let result = result.map(|mut history| {
                    history.messages.retain(|message| {
                        message
                            .key
                            .is_none_or(|key| !chat.deleted_messages.contains(&key))
                    });
                    if let Some(receipt) = history.receipt {
                        chat.receipt = Some(receipt);
                    }
                    chat.history_emotes.extend(history.emotes);
                    (history.messages, history.next)
                });
                let added = older
                    .then(|| result.as_ref().ok().map(|(rows, _)| rows.len()))
                    .flatten();
                if chat.messages.complete(result, true) {
                    if let Some(added) = added {
                        chat.scroll.scroll_to_top_of_item(added + 1);
                    } else {
                        chat.scroll.scroll_to_bottom();
                    }
                }
                cx.notify();
            },
        ));
        cx.notify();
    }

    pub(super) fn acknowledge_displayed_chat(&mut self, cx: &mut Context<Self>) {
        let (Some(chat), Ok(Some(client)), None) = (
            &mut self.inbox.chat,
            self.client.as_ref(),
            &self.inbox.read_request,
        ) else {
            return;
        };
        if !matches!(chat.pane, ChatPane::Messages) {
            return;
        }
        let Some(receipt) = chat.receipt.take() else {
            return;
        };
        let id = chat.peer.id;
        let group = self.inbox.group;
        self.inbox.read_request = Some(Self::fetch(
            cx,
            client.clone(),
            move |client| {
                client.mark_history_read(receipt)?;
                Ok(client.conversation_unread(id))
            },
            move |view, result, cx| {
                view.inbox.read_request = None;
                if result.is_ok() {
                    if view.inbox.group == group && view.inbox.request.take().is_some() {
                        view.load_inbox(false, cx);
                    }
                    view.refresh_unread(cx);
                }
                match result {
                    Ok(Ok(unread)) => {
                        for entry in &mut view.inbox.entries.items {
                            if let InboxEntry::Conversation(conversation) = entry
                                && conversation.id == id
                            {
                                conversation.unread = unread;
                            }
                        }
                    }
                    Ok(Err(error)) => {
                        view.feedback = Some(format!("刷新会话未读数失败。{error}"));
                    }
                    Err(error) => view.feedback = Some(format!("标记已读失败。{error}")),
                }
                cx.notify();
            },
        ));
    }

    fn choose_picture(&mut self, cx: &mut Context<Self>) {
        let Some(chat) = self.inbox.chat.as_mut() else {
            return;
        };
        if self.work.is_some() || chat.picture_prompt.is_some() {
            return;
        }
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择要发送的图片".into()),
        });
        chat.picture_prompt = Some(cx.spawn(async move |view, cx| {
            let paths = response.await;
            let _ = view.update(cx, |view, cx| {
                let Some(chat) = &mut view.inbox.chat else {
                    return;
                };
                chat.picture_prompt = None;
                match paths {
                    Ok(Ok(Some(paths))) => chat.picture = paths.into_iter().next(),
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => view.feedback = Some(error.to_string()),
                    Err(_) => view.feedback = Some("无法打开文件选择器。".into()),
                }
                cx.notify();
            });
        }));
    }

    fn toggle_emotes(&mut self, cx: &mut Context<Self>) {
        let Some(chat) = self.inbox.chat.as_mut() else {
            return;
        };
        chat.emoji_open = !chat.emoji_open;
        if chat.emoji_open && !matches!(chat.emotes, Some(Load::Ready(_) | Load::Loading)) {
            self.load_emotes(cx);
        }
        cx.notify();
    }

    fn load_emotes(&mut self, cx: &mut Context<Self>) {
        let (Some(chat), Ok(Some(client))) =
            (self.inbox.chat.as_mut(), self.client.as_ref().cloned())
        else {
            return;
        };
        chat.emotes = Some(Load::Loading);
        chat.emote_request = Some(Self::fetch(
            cx,
            client,
            |client| client.emotes(),
            |view, result, cx| {
                if let Some(chat) = &mut view.inbox.chat {
                    chat.emote_request = None;
                    chat.emotes = Some(result.into());
                    cx.notify();
                }
            },
        ));
        cx.notify();
    }

    fn send_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = &self.inbox.chat else { return };
        if !matches!(chat.pane, ChatPane::Messages) {
            return;
        }
        let id = chat.peer.id;
        let text = chat.composer.read(cx).value();
        let picture = chat.picture.clone();
        let outgoing = if let Some(path) = picture.as_ref() {
            Outgoing::Image(path.clone())
        } else if !text.trim().is_empty() {
            Outgoing::Text(text.trim().to_owned())
        } else {
            return;
        };
        self.run(
            window,
            cx,
            move |client| client.send(id, outgoing),
            move |view, window, cx| {
                if let Some(chat) = &mut view.inbox.chat
                    && chat.peer.id == id
                {
                    if let Some(picture) = picture {
                        if chat.picture.as_ref() == Some(&picture) {
                            chat.picture = None;
                        }
                    } else if chat.composer.read(cx).value() == text {
                        chat.composer
                            .update(cx, |input, cx| input.set_value("", window, cx));
                    }
                    chat.emoji_open = false;
                    view.load_history(true, cx);
                }
                view.load_inbox(true, cx);
            },
        );
    }

    fn act_on_chat(
        &mut self,
        id: ConversationId,
        action: ChatAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let request = move |client: &MessagesClient| match action {
            ChatAction::Read => client.mark_read(id),
            ChatAction::Pin(pinned) => client.set_pinned(id, pinned),
            ChatAction::Mute(muted) => client.set_muted(id, muted),
            ChatAction::Push(push) => client.set_push(id, push),
            ChatAction::Block(blocked) => client.set_blocked(id, blocked),
            ChatAction::Remove => client.delete_conversation(id),
        };
        let finish = move |view: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if let Some(chat) = &view.inbox.chat
                && chat.peer.id == id
            {
                if matches!(action, ChatAction::Remove) {
                    view.inbox.chat = None;
                } else if matches!(chat.pane, ChatPane::Settings(_)) {
                    view.load_chat_settings(cx);
                }
            }
            view.load_inbox(true, cx);
            view.refresh_unread(cx);
        };
        match action {
            ChatAction::Remove => self.confirm(
                ("删除这条会话？", None),
                "删除会话",
                window,
                cx,
                request,
                finish,
            ),
            ChatAction::Block(true) => self.confirm(
                ("拉黑这个聊天对象？", None),
                "拉黑",
                window,
                cx,
                request,
                finish,
            ),
            _ => self.run(window, cx, request, finish),
        }
    }

    fn act_on_group(&mut self, clear: bool, window: &mut Window, cx: &mut Context<Self>) {
        let group = self.inbox.group;
        let finish = move |view: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if view.inbox.group == group {
                if clear {
                    view.inbox.chat = None;
                }
                view.load_inbox(true, cx);
            }
            view.refresh_unread(cx);
        };
        if clear {
            self.confirm(
                ("清空此列表的所有会话？", None),
                "清空会话",
                window,
                cx,
                move |client| client.clear_inbox(group),
                finish,
            );
        } else {
            self.run(
                window,
                cx,
                move |client| client.mark_all_read(group),
                finish,
            );
        }
    }

    fn load_chat_settings(&mut self, cx: &mut Context<Self>) {
        let (Some(chat), Ok(Some(client))) =
            (self.inbox.chat.as_mut(), self.client.as_ref().cloned())
        else {
            return;
        };
        let id = chat.peer.id;
        chat.pane = ChatPane::Settings(Load::Loading);
        chat.settings_request = Some(Self::fetch(
            cx,
            client,
            move |client| client.chat_settings(id),
            |view, result, cx| {
                if let Some(chat) = &mut view.inbox.chat
                    && matches!(chat.pane, ChatPane::Settings(_))
                {
                    chat.settings_request = None;
                    chat.pane = ChatPane::Settings(result.into());
                    cx.notify();
                }
            },
        ));
        cx.notify();
    }

    fn close_chat_pane(&mut self, cx: &mut Context<Self>) {
        if let Some(chat) = &mut self.inbox.chat {
            chat.settings_request = None;
            chat.pane = ChatPane::Messages;
            chat.scroll.scroll_to_bottom();
            cx.notify();
        }
    }

    fn delete_local_message(
        &mut self,
        owner: NonZeroU64,
        id: ConversationId,
        key: NonZeroU64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let api = crate::application(cx);
        self.confirm(
            (
                "删除这条私信？",
                Some("这条消息将从此设备的聊天记录中移除。B 站及其他设备仍可查看。"),
            ),
            "删除",
            window,
            cx,
            move |client| {
                if client.owner() != owner {
                    return Err(RequestError::Unavailable("当前账号已切换。".into()));
                }
                api.delete_local_message(owner, id, key)
            },
            move |view, _, _| {
                if let Some(chat) = view.inbox.chat.as_mut().filter(|chat| chat.peer.id == id) {
                    chat.deleted_messages.insert(key);
                    chat.messages
                        .items
                        .retain(|message| message.key != Some(key));
                }
            },
        );
    }

    fn recall_message(
        &mut self,
        id: ConversationId,
        message: Message,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm(
            ("撤回这条私信？", None),
            "撤回",
            window,
            cx,
            move |client| client.recall(id, &message),
            move |view, _, cx| {
                if view
                    .inbox
                    .chat
                    .as_ref()
                    .is_some_and(|chat| chat.peer.id == id)
                {
                    view.load_history(true, cx);
                }
                view.load_inbox(true, cx);
            },
        );
    }

    fn open_report(
        &mut self,
        message: Option<Message>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(chat) = &mut self.inbox.chat {
            chat.settings_request = None;
            chat.pane = ChatPane::Report {
                message,
                reason: ReportReason::Spam,
                details: input("补充说明", window, cx),
            };
            cx.notify();
        }
    }

    fn submit_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Chat {
            peer,
            pane:
                ChatPane::Report {
                    message,
                    reason,
                    details,
                },
            ..
        }) = &self.inbox.chat
        else {
            return;
        };
        let id = peer.id;
        let message = message.clone();
        let reason = *reason;
        let details = details.read(cx).value().trim().to_owned();
        if reason == ReportReason::Other && details.is_empty() {
            self.set_feedback(Some("请填写举报说明。".into()), cx);
            return;
        }
        self.run(
            window,
            cx,
            move |client| client.report(id, message.as_ref(), reason, &details),
            move |view, window, cx| {
                if view.inbox.chat.as_ref().is_some_and(|chat| {
                    chat.peer.id == id && matches!(chat.pane, ChatPane::Report { .. })
                }) {
                    view.close_chat_pane(cx);
                }
                window.push_notification("已提交举报", cx);
            },
        );
    }
}
