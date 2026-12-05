use app_core::{
    RequestError,
    accounts::{LoginTarget, Purpose},
    messages::{
        KeywordInputError, MessageAudience, MessageAudienceSetting, MessageKeywords,
        MessagePreference, MessageToggle, MessagesClient, NoticeKind,
    },
};
use gpui_kit::{
    AnyElement, Context, Div, Entity, EventEmitter, IntoElement, Subscription, Task, Window,
    assets::IconName,
    base::{
        Toggle,
        input::{InputEvent, InputState},
    },
    component::{
        ActiveTheme, Disableable, Icon, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        input::{Input, InputGroup, InputGroupAddon, InputGroupAddonAlignment, InputGroupButton},
        notification::{Notification, NotificationDelivery},
    },
    div,
    prelude::*,
    rems,
};

use crate::{
    CurrentSettings,
    account_view::{AccountChanges, login_button, offer_login},
    messages_view::badge::BadgeSource,
    preferences::MessagePrefs,
    settings_view::{OpenSettings, Section},
    ui::{
        Load,
        settings::{
            CONTROL_HEIGHT, CONTROL_RADIUS, RowLayout, SECTION_GAP, SettingRow, control_border,
            hint, row_inset, section, settings_switch,
        },
    },
};

use super::{controls::segmented_control, keywords::keyword_chip};

const AUDIENCES: [(MessageAudience, &str); 3] = [
    (MessageAudience::Everyone, "所有人"),
    (MessageAudience::Followed, "关注的人"),
    (MessageAudience::Nobody, "不提醒"),
];

const CLIENT_ENTRANCE: &str = "客户端消息入口";
const UNREAD_BADGES: &str = "未读红点标记";
const HIDE_LIKES: &str = "隐藏「收到的赞」入口";
const ACCOUNT_SETTINGS: &str = "账号消息设置";
const INTERACTION_REMINDERS: &str = "互动提醒";
const DIRECT_MESSAGES: &str = "私信与拦截";
const KEYWORDS: &str = "消息屏蔽词";
const ACCOUNT_SYNC: &str = "同步至账号";
#[cfg(target_os = "linux")]
const NOTIFICATION_PREVIEW: &str = "预览消息正文";

const PRIVATE_ALERTS: (MessageToggle, &str, &str) =
    (MessageToggle::PrivateAlerts, "私信提醒", "收到新私信时提醒");
const LIKE_ALERTS: (MessageToggle, &str, &str) =
    (MessageToggle::LikeAlerts, "点赞提醒", "收到点赞时提醒");
const AUDIENCE_REMINDERS: [(MessageAudienceSetting, NoticeKind, &str); 2] = [
    (
        MessageAudienceSetting::Reply,
        NoticeKind::Reply,
        "接收谁的评论消息提醒",
    ),
    (
        MessageAudienceSetting::Mention,
        NoticeKind::Mention,
        "接收谁的提及消息提醒",
    ),
];
const INBOX_TOGGLES: [(MessageToggle, &str, &str); 5] = [
    (
        MessageToggle::InterceptSuspicious,
        "疑似不良消息拦截",
        "将疑似不良消息移至单独的列表",
    ),
    (
        MessageToggle::ReceiveGroup,
        "接收应援团消息",
        "接收已加入的应援团的消息",
    ),
    (
        MessageToggle::FoldGroup,
        "收起应援团消息",
        "将应援团消息折叠到我的应援团",
    ),
    (
        MessageToggle::ReceiveUnfollowed,
        "接收未关注人消息",
        "允许未关注的用户发送私信",
    ),
    (
        MessageToggle::FoldUnfollowed,
        "折叠未关注人消息",
        "在单独的分组中查看未关注人消息",
    ),
];

pub(crate) struct MessageSettings {
    client: Result<MessagesClient, RequestError>,
    revision: u64,
    started: bool,
    options: Load<Vec<MessagePreference>>,
    words: Load<MessageKeywords>,
    input: Entity<InputState>,
    _input_events: Subscription,
    _preferences: Subscription,
    request: Option<Task<()>>,
    work: Option<Task<()>>,
}

pub(crate) struct EditMessagePrefs(pub(crate) MessagePrefs);

impl EventEmitter<EditMessagePrefs> for MessageSettings {}

impl MessageSettings {
    pub(super) fn matches(query: &str) -> bool {
        let labels = [
            CLIENT_ENTRANCE,
            UNREAD_BADGES,
            HIDE_LIKES,
            ACCOUNT_SETTINGS,
            INTERACTION_REMINDERS,
            DIRECT_MESSAGES,
            KEYWORDS,
            ACCOUNT_SYNC,
            #[cfg(target_os = "linux")]
            NOTIFICATION_PREVIEW,
        ];
        labels
            .into_iter()
            .chain(BadgeSource::ALL.map(BadgeSource::label))
            .chain(
                [PRIVATE_ALERTS, LIKE_ALERTS]
                    .into_iter()
                    .chain(INBOX_TOGGLES)
                    .flat_map(|(_, title, description)| [title, description]),
            )
            .chain(AUDIENCE_REMINDERS.map(|(_, _, description)| description))
            .any(|label| label.contains(query))
    }

    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入消息屏蔽词，回车添加"));
        let events = cx.subscribe_in(&input, window, |view, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => view.add_keyword(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        Self {
            client: crate::application(cx).messages_client(),
            revision: AccountChanges::revision(cx, Purpose::Main),
            started: false,
            options: Load::Loading,
            words: Load::Loading,
            input,
            _input_events: events,
            _preferences: cx.observe_global::<CurrentSettings>(|_, cx| cx.notify()),
            request: None,
            work: None,
        }
    }

    pub(crate) fn refresh_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let revision = AccountChanges::revision(cx, Purpose::Main);
        if self.revision == revision {
            return;
        }
        self.revision = revision;
        self.client = crate::application(cx).messages_client();
        self.started = false;
        self.options = Load::Loading;
        self.words = Load::Loading;
        self.request = None;
        self.work = None;
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    fn load_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.started = true;
        let Ok(client) = self.client.as_ref().cloned() else {
            return;
        };
        if !matches!(self.options, Load::Ready(_)) {
            self.options = Load::Loading;
        }
        if !matches!(self.words, Load::Ready(_)) {
            self.words = Load::Loading;
        }
        let target = LoginTarget::for_account(Purpose::Main, Some(client.owner()));
        self.request = Some(cx.spawn_in(window, async move |view, cx| {
            let (options, words) = cx
                .background_executor()
                .spawn(async move { (client.settings(), client.keywords()) })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.request = None;
                for (error, title) in [
                    (options.as_ref().err(), "无法加载账号消息设置"),
                    (words.as_ref().err(), "无法加载消息屏蔽词"),
                ] {
                    if let Some(error) = error.filter(|error| !error.needs_sign_in()) {
                        window.push_notification(
                            Notification::error(error.to_string())
                                .title(title)
                                .delivery(NotificationDelivery::InApp),
                            cx,
                        );
                    }
                }
                view.options = options.into();
                view.words = words.into();
                if view.needs_login() {
                    offer_login(target, window, cx, Self::reload_after_login);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn needs_login(&self) -> bool {
        matches!(&self.options, Load::Failed(error) if error.needs_sign_in())
            || matches!(&self.words, Load::Failed(error) if error.needs_sign_in())
    }

    fn reload_after_login(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_account(window, cx);
        if !self.started {
            self.load_settings(window, cx);
        }
    }

    fn run(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        request: impl FnOnce(&MessagesClient) -> Result<(), RequestError> + Clone + Send + 'static,
        finish: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.refresh_account(window, cx);
        if self.busy() {
            return;
        }
        let Ok(client) = self.client.as_ref().cloned() else {
            return;
        };
        let target = LoginTarget::for_account(Purpose::Main, Some(client.owner()));
        let retry = request.clone();
        self.work = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { request(&client) })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.work = None;
                if view.revision != AccountChanges::revision(cx, Purpose::Main) {
                    view.refresh_account(window, cx);
                    view.load_settings(window, cx);
                    cx.notify();
                    return;
                }
                match result {
                    Ok(()) => finish(view, window, cx),
                    Err(RequestError::SignIn(_)) => {
                        offer_login(target, window, cx, move |view, window, cx| {
                            view.run(window, cx, retry, finish);
                        });
                    }
                    Err(error) => window.push_notification(
                        Notification::error(error.to_string())
                            .delivery(NotificationDelivery::InApp),
                        cx,
                    ),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn edit_setting(
        &mut self,
        preference: MessagePreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run(
            window,
            cx,
            move |client| client.set_setting(preference),
            Self::load_settings,
        );
    }

    fn add_keyword(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Load::Ready(keywords) = &self.words else {
            return;
        };
        let value = self.input.read(cx).value();
        let Ok(keyword) = keywords.candidate(&value).map(str::to_owned) else {
            return;
        };
        let request = keyword.clone();
        self.run(
            window,
            cx,
            move |client| client.add_keyword(&request),
            move |view, window, cx| {
                if view.input.read(cx).value().trim() == keyword {
                    view.input
                        .update(cx, |input, cx| input.set_value("", window, cx));
                }
                view.load_settings(window, cx);
            },
        );
    }

    fn remove_keyword(&mut self, keyword: String, window: &mut Window, cx: &mut Context<Self>) {
        self.run(
            window,
            cx,
            move |client: &MessagesClient| client.delete_keyword(&keyword),
            Self::load_settings,
        );
    }

    fn busy(&self) -> bool {
        self.work.is_some() || self.request.is_some()
    }

    fn controls(&self, cx: &Context<Self>) -> Div {
        let prefs = cx.global::<CurrentSettings>().0.messages;
        let theme = cx.theme();
        let ring = theme.ring;
        let tint = theme.foreground.alpha(0.06);
        let border = control_border(cx);
        let badges = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(BadgeSource::ALL.map(|source| {
                let mut current = prefs;
                let checked = *source.flag(&mut current);
                let label = source.label();
                let change = cx.listener(move |_, &checked: &bool, _, cx| {
                    let mut next = cx.global::<CurrentSettings>().0.messages;
                    *source.flag(&mut next) = checked;
                    cx.emit(EditMessagePrefs(next));
                });
                Toggle::new(label)
                    .accessibility_label(label)
                    .pressed(checked)
                    .cursor_pointer()
                    .h(rems(24. / 14.))
                    .px_2()
                    .gap_1()
                    .rounded_full()
                    .border_1()
                    .border_color(border)
                    .text_size(rems(12. / 14.))
                    .text_color(theme.foreground)
                    .styles(|styles| {
                        styles.pressed(|style| {
                            style.bg(ring.alpha(0.12)).border_color(if theme.is_dark() {
                                ring.alpha(0.3)
                            } else {
                                border
                            })
                        })
                    })
                    .hover(move |chip| chip.bg(if checked { ring.alpha(0.2) } else { tint }))
                    .focus_visible(move |chip| chip.border_color(ring))
                    .child(
                        Icon::new(IconName::Check)
                            .size(rems(12. / 14.))
                            .opacity(if checked { 1. } else { 0. }),
                    )
                    .child(label)
                    .on_change(move |checked, _, window, cx| change(&checked, window, cx))
            }));
        let root = div().flex().flex_col().gap(SECTION_GAP).child(section(
            CLIENT_ENTRANCE,
            None,
            [
                SettingRow::new(UNREAD_BADGES, badges)
                    .layout(RowLayout::Stacked)
                    .render(cx),
                SettingRow::new(
                    HIDE_LIKES,
                    settings_switch("hide-like-category", HIDE_LIKES, prefs.hide_likes, cx)
                        .on_change(cx.listener(|_, &checked, _, cx| {
                            cx.emit(EditMessagePrefs(MessagePrefs {
                                hide_likes: checked,
                                ..cx.global::<CurrentSettings>().0.messages
                            }));
                        })),
                )
                .render(cx),
            ],
            cx,
        ));
        #[cfg(target_os = "linux")]
        let root = {
            root.child(section(
                NoticeKind::System.label(),
                None,
                [SettingRow::new(
                    NOTIFICATION_PREVIEW,
                    settings_switch(
                        "message-notification-preview",
                        NOTIFICATION_PREVIEW,
                        prefs.notification_preview,
                        cx,
                    )
                    .on_change(cx.listener(|_, &checked, _, cx| {
                        cx.emit(EditMessagePrefs(MessagePrefs {
                            notification_preview: checked,
                            ..cx.global::<CurrentSettings>().0.messages
                        }));
                    })),
                )
                .render(cx)],
                cx,
            ))
        };
        match &self.client {
            Err(error) => root.child(section(
                ACCOUNT_SETTINGS,
                None,
                [row_inset()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(hint(error.to_string(), cx))
                    .child(
                        Button::new("sign-in-message-settings")
                            .label(Section::Accounts.label())
                            .secondary()
                            .outline()
                            .small()
                            .on_click(|_, window, cx| {
                                window.dispatch_action(
                                    Box::new(OpenSettings::Section(Section::Accounts)),
                                    cx,
                                )
                            }),
                    )],
                cx,
            )),
            Ok(_) if self.needs_login() => root.child(section(
                ACCOUNT_SETTINGS,
                None,
                [row_inset()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(hint("主账号登录已过期", cx))
                    .child(login_button(
                        "renew-message-account",
                        Purpose::Main,
                        cx,
                        Self::reload_after_login,
                    ))],
                cx,
            )),
            Ok(_) => root
                .children(self.sync_status(cx))
                .child(self.server_settings(cx))
                .child(self.keyword_settings(cx)),
        }
    }

    fn sync_status(&self, cx: &Context<Self>) -> Option<Div> {
        if self.work.is_some() {
            Some(hint("正在保存…", cx))
        } else if self.request.is_some() && matches!(self.options, Load::Ready(_)) {
            Some(hint("正在同步…", cx))
        } else {
            None
        }
    }

    fn account_aside(cx: &Context<Self>) -> Option<AnyElement> {
        Some(hint(ACCOUNT_SYNC, cx).into_any_element())
    }

    fn server_settings(&self, cx: &Context<Self>) -> Div {
        let status = match &self.options {
            Load::Loading => hint("正在加载消息设置…", cx),
            Load::Failed(_) => self.settings_retry("retry-message-options", cx),
            Load::Ready(items) if items.is_empty() => hint("当前账号没有可修改的消息设置", cx),
            Load::Ready(items) => {
                let reminders =
                    self.toggle_row(items, PRIVATE_ALERTS, cx)
                        .into_iter()
                        .chain(AUDIENCE_REMINDERS.into_iter().filter_map(
                            |(key, kind, description)| {
                                self.audience_row(items, key, kind.label(), description, cx)
                            },
                        ))
                        .chain(self.toggle_row(items, LIKE_ALERTS, cx))
                        .collect::<Vec<_>>();
                let inbox = INBOX_TOGGLES
                    .into_iter()
                    .filter_map(|option| self.toggle_row(items, option, cx))
                    .collect::<Vec<_>>();
                return div().flex().flex_col().gap(SECTION_GAP).children(
                    [(INTERACTION_REMINDERS, reminders), (DIRECT_MESSAGES, inbox)]
                        .into_iter()
                        .filter(|(_, rows)| !rows.is_empty())
                        .map(|(title, rows)| section(title, Self::account_aside(cx), rows, cx)),
                );
            }
        };
        section(
            ACCOUNT_SETTINGS,
            Self::account_aside(cx),
            [row_inset().child(status)],
            cx,
        )
    }

    fn toggle_row(
        &self,
        items: &[MessagePreference],
        (key, title, description): (MessageToggle, &'static str, &'static str),
        cx: &Context<Self>,
    ) -> Option<Div> {
        let enabled = items.iter().find_map(|item| match item {
            MessagePreference::Toggle(setting, enabled) if *setting == key => Some(*enabled),
            _ => None,
        })?;
        let receive = match key {
            MessageToggle::FoldGroup => Some(MessageToggle::ReceiveGroup),
            MessageToggle::FoldUnfollowed => Some(MessageToggle::ReceiveUnfollowed),
            _ => None,
        };
        let disabled = self.busy()
            || receive.is_some_and(|key| items.contains(&MessagePreference::Toggle(key, false)));
        let control = settings_switch(("message-switch", key as usize), title, enabled, cx)
            .disabled(disabled)
            .on_change(cx.listener(move |view, &checked, window, cx| {
                view.edit_setting(MessagePreference::Toggle(key, checked), window, cx);
            }));
        Some(
            SettingRow::new(title, control)
                .description(Some(description.into_any_element()))
                .render(cx),
        )
    }

    fn audience_row(
        &self,
        items: &[MessagePreference],
        key: MessageAudienceSetting,
        title: &'static str,
        description: &'static str,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let selected = items.iter().find_map(|item| match item {
            MessagePreference::Audience(setting, audience) if *setting == key => Some(*audience),
            _ => None,
        })?;
        let control = segmented_control(
            ("message-audience", key as usize),
            AUDIENCES.map(|(_, label)| label),
            AUDIENCES.iter().position(|(option, _)| *option == selected),
            self.busy(),
            cx.listener(move |view, &index: &usize, window, cx| {
                let next = AUDIENCES[index].0;
                if next != selected {
                    view.edit_setting(MessagePreference::Audience(key, next), window, cx);
                }
            }),
            cx,
        );
        Some(
            SettingRow::new(title, control)
                .description(Some(description.into_any_element()))
                .render(cx),
        )
    }

    fn keyword_settings(&self, cx: &Context<Self>) -> Div {
        let words = match &self.words {
            Load::Loading => hint("正在加载消息屏蔽词…", cx),
            Load::Failed(_) => self.settings_retry("retry-message-words", cx),
            Load::Ready(keywords) if keywords.words.is_empty() => hint("暂无消息屏蔽词", cx),
            Load::Ready(keywords) => {
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(keywords.words.iter().map(|word| {
                        let word = word.clone();
                        keyword_chip(format!("remove-keyword-{word}"), &word, self.busy()).on_click(
                            cx.listener(move |view, _, window, cx| {
                                view.remove_keyword(word.clone(), window, cx)
                            }),
                        )
                    }))
            }
        };
        let value = self.input.read(cx).value();
        let candidate = match &self.words {
            Load::Ready(keywords) => Some(keywords.candidate(&value)),
            _ => None,
        };
        let add_disabled = !matches!(candidate, Some(Ok(_))) || self.busy();
        let validation_message = match candidate {
            Some(Err(KeywordInputError::TooLong { max })) => {
                Some(format!("每条屏蔽词最多 {max} 个字符。"))
            }
            Some(Err(KeywordInputError::TooMany { max })) => {
                Some(format!("已达到 {max} 条屏蔽词上限。"))
            }
            _ => None,
        };
        let add_button = InputGroupButton::new("add-keyword")
            .label("添加")
            .secondary()
            .outline()
            .xsmall()
            .disabled(add_disabled)
            .on_click(cx.listener(|view, _, window, cx| view.add_keyword(window, cx)));
        let entry = row_inset()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                InputGroup::new("message-keyword-group")
                    .small()
                    .h(CONTROL_HEIGHT)
                    .rounded(CONTROL_RADIUS)
                    .border_color(control_border(cx))
                    .bg(cx.theme().background)
                    .input(Input::new(&self.input).accessibility_id("message-keyword"))
                    .addon(
                        InputGroupAddon::new("message-keyword-actions")
                            .align(InputGroupAddonAlignment::InlineEnd)
                            .child(add_button),
                    ),
            )
            .children(validation_message.map(|message| hint(message, cx)));
        section(
            KEYWORDS,
            Self::account_aside(cx),
            [entry, row_inset().child(words)],
            cx,
        )
    }

    fn settings_retry(&self, id: &'static str, cx: &Context<Self>) -> Div {
        div().child(
            Button::new(id)
                .label("重试加载")
                .secondary()
                .outline()
                .small()
                .disabled(self.busy())
                .on_click(cx.listener(|view, _, window, cx| view.load_settings(window, cx))),
        )
    }
}

impl gpui_kit::Render for MessageSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_account(window, cx);
        if !self.started {
            self.load_settings(window, cx);
        }
        self.controls(cx)
    }
}
