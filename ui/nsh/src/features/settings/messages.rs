use super::*;
use crate::{
    kit::sheet::{confirmation_dialog, confirmation_key},
    picker::{Choice, Picker},
};
use app_core::messages::{
    MessageAudienceSetting as Audience, MessagePreference, MessageToggle as Toggle,
};
use mobile_client::account::notifications::{self, Edit, Options, Section, Snapshot};
use std::sync::Arc;
use ui_model::messages as labels;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Item {
    SystemNotifications,
    NotificationPreview,
    Refresh,
    RefreshWords,
    Toggle(Toggle),
    Audience(Audience),
    Add,
    Words,
}

use Setting::Message;
pub(super) const INBOX: &[Group] = &[
    (
        "本机系统通知",
        &[
            Message(Item::SystemNotifications),
            Message(Item::NotificationPreview),
        ],
    ),
    ("主账号", &[Message(Item::Refresh)]),
    (
        labels::INTERACTION_REMINDERS,
        &[
            Message(Item::Toggle(Toggle::PrivateAlerts)),
            Message(Item::Audience(Audience::Reply)),
            Message(Item::Audience(Audience::Mention)),
            Message(Item::Toggle(Toggle::LikeAlerts)),
        ],
    ),
    (
        labels::DIRECT_MESSAGES,
        &[
            Message(Item::Toggle(Toggle::InterceptSuspicious)),
            Message(Item::Toggle(Toggle::ReceiveGroup)),
            Message(Item::Toggle(Toggle::FoldGroup)),
            Message(Item::Toggle(Toggle::ReceiveUnfollowed)),
            Message(Item::Toggle(Toggle::FoldUnfollowed)),
        ],
    ),
];
pub(super) const WORDS: &[Group] = &[
    ("主账号", &[Message(Item::RefreshWords)]),
    ("屏蔽词", &[Message(Item::Add), Message(Item::Words)]),
];

impl Item {
    pub(super) fn info(self) -> (&'static str, &'static str) {
        match self {
            Self::SystemNotifications => ("settings-system-notifications", "开启系统消息通知"),
            Self::NotificationPreview => ("settings-notification-preview", "通知显示消息正文"),
            Self::Refresh => ("settings-inbox-refresh", "刷新消息设置"),
            Self::RefreshWords => ("settings-words-refresh", "刷新消息屏蔽词"),
            Self::Add => ("settings-inbox-add", "添加消息屏蔽词"),
            Self::Words => ("settings-inbox-words", "查看与删除屏蔽词"),
            Self::Audience(key) => (
                match key {
                    Audience::Reply => "settings-inbox-reply",
                    Audience::Mention => "settings-inbox-mention",
                },
                labels::AUDIENCE_REMINDERS
                    .iter()
                    .find(|v| v.0 == key)
                    .map_or("", |v| v.2),
            ),
            Self::Toggle(key) => (
                match key {
                    Toggle::PrivateAlerts => "settings-inbox-alerts",
                    Toggle::LikeAlerts => "settings-inbox-likes",
                    Toggle::InterceptSuspicious => "settings-inbox-intercept",
                    Toggle::ReceiveGroup => "settings-inbox-groups",
                    Toggle::FoldGroup => "settings-inbox-fold-groups",
                    Toggle::ReceiveUnfollowed => "settings-inbox-unfollowed",
                    Toggle::FoldUnfollowed => "settings-inbox-fold-unfollowed",
                },
                Self::label(key).0,
            ),
        }
    }

    fn label(key: Toggle) -> (&'static str, &'static str) {
        [labels::PRIVATE_ALERTS, labels::LIKE_ALERTS]
            .into_iter()
            .chain(labels::INBOX_TOGGLES)
            .find(|item| item.0 == key)
            .map_or(("", ""), |(_, title, hint)| (title, hint))
    }

    pub(super) fn help(self) -> &'static str {
        match self {
            Self::SystemNotifications => "有新私信、回复、@、点赞或系统通知时推送系统提醒。",
            Self::NotificationPreview => "关闭后系统通知仅提示消息类型，不显示正文内容。",
            Self::Toggle(key) => Self::label(key).1,
            Self::Refresh => "设置保存在哔哩哔哩主账号，其他设备也会生效。",
            Self::RefreshWords => "屏蔽词保存在哔哩哔哩主账号，与本机评论和动态过滤相互独立。",
            _ => "",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Panel {
    data: Signal<Option<Result<Arc<Snapshot>, RequestError>>>,
    load: Task,
    pub(super) picker: Picker,
    remove: Signal<Option<String>>,
    yes: Signal<bool>,
}

impl Panel {
    pub(super) fn new(shell: Shell) -> Self {
        Self {
            data: signal_with(None, SignalEquals::Never),
            load: Task::new(),
            picker: Picker::for_shell(shell),
            remove: signal(None),
            yes: signal(false),
        }
    }

    fn current(self) -> Option<Arc<Snapshot>> {
        self.data.with(|s| s.as_ref()?.as_ref().ok().cloned())
    }

    pub(super) fn available(self, item: Item, tv: bool) -> bool {
        match item {
            Item::SystemNotifications | Item::NotificationPreview => !tv,
            Item::Refresh | Item::RefreshWords => true,
            Item::Toggle(key) => self.current().is_some_and(|s| s.toggle(key).is_some()),
            Item::Audience(key) => self.current().is_some_and(|s| s.audience(key).is_some()),
            Item::Words | Item::Add => self.current().is_some_and(|s| s.keywords().is_some()),
        }
    }

    pub(super) fn checked(self, key: Toggle) -> bool {
        self.current().and_then(|s| s.toggle(key)).unwrap_or(false)
    }

    pub(super) fn summary(self, item: Item) -> String {
        self.data.with(|data| match data {
            None => "正在读取".into(),
            Some(Err(e)) if e.needs_sign_in() => "登录主账号".into(),
            Some(Err(_)) => "读取失败，点击重试".into(),
            Some(Ok(snapshot)) => match item {
                Item::Refresh => match &snapshot.options {
                    Options::Inbox(items) if items.is_empty() => "暂无可修改的设置".into(),
                    Options::Inbox(items) => labels::inbox_summary(items),
                    _ => String::new(),
                },
                Item::Audience(key) => labels::AUDIENCES
                    .into_iter()
                    .find(|(value, _)| snapshot.audience(key) == Some(*value))
                    .map_or("", |(_, label)| label)
                    .into(),
                Item::RefreshWords | Item::Words => {
                    snapshot.keywords().map_or_else(String::new, |words| {
                        labels::keyword_summary(words.words.len())
                    })
                }
                _ => String::new(),
            },
        })
    }

    pub(super) fn limit(self) -> u32 {
        self.current()
            .and_then(|s| s.keywords()?.max_length.try_into().ok())
            .unwrap_or(0)
    }

    pub(super) fn reset(self) {
        self.remove.set(None);
        self.picker.set("", Vec::new(), None);
    }
}

impl Editor {
    pub(super) fn observe_messages(self) {
        effect(move || {
            let category = self.category.get();
            self.shell.identity_epoch.get();
            untracked(|| self.load_messages(category));
        });
    }

    fn load_messages(self, category: Category) {
        let panel = self.messages;
        panel.load.cancel();
        panel.reset();
        match self.overlay.get_untracked() {
            Some(Overlay::Messages(_) | Overlay::Text(Setting::Message(Item::Add))) => {
                self.close_overlay();
            }
            Some(
                Overlay::Picker(_)
                | Overlay::Navigation
                | Overlay::Confirm(_)
                | Overlay::Folders
                | Overlay::Cloud
                | Overlay::Shortcuts
                | Overlay::Account(_)
                | Overlay::AccountAction
                | Overlay::AccountPurpose
                | Overlay::AccountRemove
                | Overlay::Text(_)
                | Overlay::Search
                | Overlay::Rules
                | Overlay::Feed
                | Overlay::ErrorLog,
            )
            | None => {}
        }
        panel.data.set(None);
        let (section, fallback) = match category {
            Category::Detail(Detail::Inbox) => (Section::Inbox, Item::Refresh),
            Category::Detail(Detail::Keywords) => (Section::Keywords, Item::RefreshWords),
            _ => return,
        };
        let epoch = self.shell.identity_epoch.get_untracked();
        self.shell.load(
            panel.load,
            Priority::Interactive,
            move |app| notifications::read(app, section).map(Arc::new),
            move |result| {
                if epoch != self.shell.identity_epoch.get_untracked()
                    || self.category.get_untracked() != category
                {
                    return;
                }
                panel.data.set(Some(result));
                if let FocusArea::Item(Message(item)) = self.focus.get_untracked() {
                    let target = Message(if panel.available(item, self.shell.tv) {
                        item
                    } else {
                        fallback
                    });
                    self.focus_item(target);
                    self.highlight.set(Some(target));
                }
            },
        );
    }

    pub(super) fn message_item(self, item: Item) {
        if item == Item::NotificationPreview {
            let mut prefs = self.shell.preferences.get_untracked();
            prefs.badges.notification_preview = !prefs.badges.notification_preview;
            self.persist(prefs);
            return;
        }
        if item == Item::SystemNotifications {
            let mut prefs = self.shell.preferences.get_untracked();
            if prefs.system_notifications {
                prefs.system_notifications = false;
                close_all_notifications();
                set_badge(0);
                self.persist(prefs);
            } else {
                if self.busy.get_untracked() {
                    return;
                }
                self.busy.set(true);
                self.message.set(String::new());
                self.save.start(async move {
                    let permission = request_notification_permission().await;
                    self.busy.set(false);
                    match permission {
                        nsh_core::notifications::NotificationPermission::Granted
                        | nsh_core::notifications::NotificationPermission::Default => {
                            let mut next = self.shell.preferences.get_untracked();
                            next.system_notifications = true;
                            self.persist(next);
                        }
                        nsh_core::notifications::NotificationPermission::Denied => {
                            self.message.set("请在系统设置中开启通知权限".into());
                        }
                        nsh_core::notifications::NotificationPermission::Unavailable => {
                            self.message.set("当前设备不支持系统通知".into());
                        }
                    }
                });
            }
            return;
        }
        let panel = self.messages;
        if matches!(item, Item::Refresh | Item::RefreshWords) {
            if panel
                .data
                .with_untracked(|data| matches!(data, Some(Err(e)) if e.needs_sign_in()))
            {
                self.open_overlay(Overlay::Account(account::Entry::Directory));
            } else {
                self.message.set(String::new());
                self.load_messages(self.category.get_untracked());
            }
            return;
        }
        let Some(state) = panel.current() else { return };
        match item {
            Item::Toggle(key) => {
                if let Some(enabled) = state.toggle(key) {
                    self.write_message(state, Edit::Set(MessagePreference::Toggle(key, !enabled)));
                }
            }
            Item::Audience(key) => {
                let Some(chosen) = state.audience(key) else {
                    return;
                };
                let entries = labels::AUDIENCES
                    .into_iter()
                    .map(|(value, label)| Choice::new(label, "", chosen == value))
                    .collect();
                self.close_overlay();
                panel.picker.set(item.info().1, entries, None);
                self.open_overlay(Overlay::Messages(item));
            }
            Item::Words => {
                let Some(words) = state.keywords() else {
                    return;
                };
                if words.words.is_empty() {
                    self.message.set("暂无消息屏蔽词".into());
                    return;
                }
                self.close_overlay();
                panel.picker.set(
                    item.info().1,
                    words
                        .words
                        .iter()
                        .map(|text| Choice::new(text.clone(), "删除", false))
                        .collect(),
                    None,
                );
                self.open_overlay(Overlay::Messages(item));
            }
            Item::Add => self.edit_text(Message(item)),
            _ => {}
        }
    }

    pub(super) fn add_word(self, text: &str) {
        let Some(snapshot) = self.messages.current() else {
            return;
        };
        match snapshot.add(text) {
            Ok(edit) => self.write_message(snapshot, edit),
            Err(error) => self.text.error.set(error),
        }
    }

    fn write_message(self, snapshot: Arc<Snapshot>, edit: Edit) {
        if self.busy.get_untracked() {
            return;
        }
        let panel = self.messages;
        panel.reset();
        if matches!(self.overlay.get_untracked(), Some(Overlay::Messages(_))) {
            self.close_overlay();
        }
        self.busy.set(true);
        self.message.set(String::new());
        self.text.error.set(String::new());
        let client = self.shell.client.get();
        let epoch = self.shell.identity_epoch.get_untracked();
        let page = self.category.get_untracked();
        self.save.start(async move {
            let result = client.write(move |app| snapshot.apply(app, edit)).await;
            self.busy.set(false);
            if epoch != self.shell.identity_epoch.get_untracked()
                || page != self.category.get_untracked()
            {
                if self.overlay.get_untracked() == Some(Overlay::Text(Message(Item::Add))) {
                    self.close_overlay();
                }
                return;
            }
            match result {
                Ok(()) => {
                    self.message.set("已保存".into());
                    self.load_messages(page);
                }
                Err(error) => {
                    let reason = if error.needs_sign_in() {
                        "请重新登录主账号"
                    } else {
                        "保存失败，请刷新后重试"
                    };
                    if matches!(self.overlay.get_untracked(), Some(Overlay::Text(_))) {
                        self.text.error.set(reason.into());
                    } else {
                        self.message.set(reason.into());
                    }
                }
            }
        });
    }

    fn choose_message(self, index: usize) {
        if self.busy.get_untracked() {
            return;
        }
        let panel = self.messages;
        let Some(snapshot) = panel.current() else {
            return;
        };
        let Some(Overlay::Messages(item)) = self.overlay.get_untracked() else {
            return;
        };
        match item {
            Item::Audience(key) => {
                let Some(&(value, _)) = labels::AUDIENCES.get(index) else {
                    return;
                };
                if snapshot.audience(key) == Some(value) {
                    self.close_overlay();
                } else {
                    self.write_message(
                        snapshot,
                        Edit::Set(MessagePreference::Audience(key, value)),
                    );
                }
            }
            Item::Words => {
                if let Some(text) = snapshot.keywords().and_then(|w| w.words.get(index)) {
                    panel.yes.set(false);
                    panel.remove.set(Some(text.clone()));
                }
            }
            Item::SystemNotifications
            | Item::NotificationPreview
            | Item::Toggle(_)
            | Item::Add
            | Item::Refresh
            | Item::RefreshWords => {}
        }
    }

    fn remove_word(self, yes: bool) {
        if self.busy.get_untracked() {
            return;
        }
        let word = self.messages.remove.get_untracked();
        self.messages.remove.set(None);
        if yes
            && let Some(word) = word
            && let Some(state) = self.messages.current()
        {
            self.write_message(state, Edit::Delete(word));
        }
    }

    pub(super) fn message_back(self) {
        if self.busy.get_untracked() {
            return;
        }
        if self.messages.remove.get_untracked().is_some() {
            self.remove_word(false);
        } else {
            self.close_overlay();
        }
    }

    pub(super) fn message_key(self, key: &str) {
        if self.messages.remove.get_untracked().is_some() {
            confirmation_key(key, self.messages.yes, |yes| self.remove_word(yes));
        } else {
            self.messages.picker.key(
                key,
                || self.message_back(),
                |index| self.choose_message(index),
            );
        }
    }

    pub(super) fn message_picker(self) -> View {
        let panel = self.messages;
        view().absolute().inset_0().child(dynamic(move || {
            if let Some(word) = panel.remove.get() {
                confirmation_dialog(
                    self.shell,
                    "删除消息屏蔽词？",
                    Some(format!("从哔哩哔哩主账号中删除“{word}”。").into()),
                    "删除",
                    true,
                    panel.yes,
                    move || !self.busy.get(),
                    move |yes| self.remove_word(yes),
                )
            } else {
                panel.picker.view(
                    move || self.message_back(),
                    move |index| self.choose_message(index),
                )
            }
        }))
    }
}
