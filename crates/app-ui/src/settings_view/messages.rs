use app_core::{
    RequestError,
    accounts::{LoginTarget, Purpose},
    messages::{MessageAudience, MessagePreference, MessageSetting, MessagesClient},
};
use gpui_kit::{
    Context, Div, Entity, EventEmitter, IntoElement, Subscription, Task, Window,
    assets::IconName,
    base::input::{InputEvent, InputState},
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    rgb,
};

use crate::{
    CurrentSettings,
    account_view::{AccountChanges, offer_login},
    messages_view::badge::BadgeSource,
    preferences::MessagePrefs,
    settings_view::{OpenSettings, Section},
    ui::{Load, Palette},
};

use super::{
    controls::{inset_input, segmented_control, settings_switch},
    layout::{SECTION_GAP, hint, row_inset, section, setting_row},
};

const AUDIENCES: [(MessageAudience, &str); 3] = [
    (MessageAudience::Everyone, "所有人"),
    (MessageAudience::Followed, "关注的人"),
    (MessageAudience::Nobody, "不提醒"),
];

pub(crate) struct MessageSettings {
    client: Result<MessagesClient, RequestError>,
    revision: u64,
    started: bool,
    options: Load<Vec<MessageSetting>>,
    words: Load<Vec<String>>,
    input: Entity<InputState>,
    _input_events: Subscription,
    _preferences: Subscription,
    request: Option<Task<()>>,
    work: Option<Task<()>>,
    feedback: Option<String>,
    palette: Palette,
}

pub(crate) struct EditMessagePrefs(pub(crate) MessagePrefs);

impl EventEmitter<EditMessagePrefs> for MessageSettings {}

impl MessageSettings {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("输入消息屏蔽词"));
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
            feedback: None,
            palette: Palette::LIGHT,
        }
    }

    pub(crate) fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            cx.notify();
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
        self.feedback = None;
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    fn load_settings(&mut self, cx: &mut Context<Self>) {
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
        self.request = Some(cx.spawn(async move |view, cx| {
            let (options, words) = cx
                .background_executor()
                .spawn(async move { (client.settings(), client.keywords()) })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.request = None;
                view.options = options.into();
                view.words = words.into();
                cx.notify();
            });
        }));
        cx.notify();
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
        self.feedback = None;
        self.work = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { request(&client) })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.work = None;
                if view.revision != AccountChanges::revision(cx, Purpose::Main) {
                    view.refresh_account(window, cx);
                    view.load_settings(cx);
                    cx.notify();
                    return;
                }
                match result {
                    Ok(()) => finish(view, window, cx),
                    Err(RequestError::SignIn(message)) => {
                        view.feedback = Some(message);
                        offer_login(target, window, cx, move |view, window, cx| {
                            view.run(window, cx, retry, finish);
                        });
                    }
                    Err(error) => view.feedback = Some(error.to_string()),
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
            |view, _, cx| view.load_settings(cx),
        );
    }

    fn add_keyword(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keyword = self.input.read(cx).value().trim().to_owned();
        if keyword.is_empty() {
            return;
        }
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
                view.load_settings(cx);
            },
        );
    }

    fn remove_keyword(&mut self, keyword: String, window: &mut Window, cx: &mut Context<Self>) {
        self.run(
            window,
            cx,
            move |client: &MessagesClient| client.delete_keyword(&keyword),
            |view, _, cx| view.load_settings(cx),
        );
    }

    fn busy(&self) -> bool {
        self.work.is_some() || self.request.is_some()
    }

    fn controls(&self, cx: &Context<Self>) -> Div {
        let prefs = cx.global::<CurrentSettings>().0.messages;
        let badges = BadgeSource::ALL
            .into_iter()
            .enumerate()
            .map(|(index, source)| {
                let mut current = prefs;
                let checked = *source.flag(&mut current);
                setting_row(
                    source.label(),
                    None,
                    settings_switch(("toggle-message-badge", index), source.label(), checked, cx)
                        .on_change(cx.listener(move |_, &checked, _, cx| {
                            let mut next = cx.global::<CurrentSettings>().0.messages;
                            *source.flag(&mut next) = checked;
                            cx.emit(EditMessagePrefs(next));
                        })),
                    false,
                    cx,
                )
            });
        let likes = "隐藏“收到的赞”入口";
        let root =
            div()
                .flex()
                .flex_col()
                .gap(SECTION_GAP)
                .children(self.feedback.as_ref().map(|message| {
                    hint(message.clone(), cx).text_color(rgb(self.palette.danger.ink))
                }))
                .child(section("消息入口的未读标记", None, badges, cx))
                .child(section(
                    "消息列表",
                    None,
                    [setting_row(
                        likes,
                        None,
                        settings_switch("hide-like-category", likes, prefs.hide_likes, cx)
                            .on_change(cx.listener(|_, &checked, _, cx| {
                                cx.emit(EditMessagePrefs(MessagePrefs {
                                    hide_likes: checked,
                                    ..cx.global::<CurrentSettings>().0.messages
                                }));
                            })),
                        false,
                        cx,
                    )],
                    cx,
                ));
        #[cfg(target_os = "linux")]
        let root = {
            let label = "预览消息正文";
            root.child(section(
                "系统通知",
                None,
                [setting_row(
                    label,
                    None,
                    settings_switch(
                        "message-notification-preview",
                        label,
                        prefs.notification_preview,
                        cx,
                    )
                    .on_change(cx.listener(|_, &checked, _, cx| {
                        cx.emit(EditMessagePrefs(MessagePrefs {
                            notification_preview: checked,
                            ..cx.global::<CurrentSettings>().0.messages
                        }));
                    })),
                    false,
                    cx,
                )],
                cx,
            ))
        };
        match &self.client {
            Err(error) => root.child(section(
                "账号消息设置",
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
                            .label("账号与登录")
                            .secondary()
                            .outline()
                            .small()
                            .on_click(|_, window, cx| {
                                window
                                    .dispatch_action(Box::new(OpenSettings(Section::Accounts)), cx)
                            }),
                    )],
                cx,
            )),
            Ok(_) => root
                .child(self.server_settings(cx))
                .child(self.keyword_settings(cx)),
        }
    }

    fn server_settings(&self, cx: &Context<Self>) -> Div {
        let rows = match &self.options {
            Load::Loading => vec![row_inset().child(hint("正在加载消息设置…", cx))],
            Load::Failed(error) => vec![row_inset().child(self.settings_failure(
                error.to_string(),
                "retry-message-options",
                cx,
            ))],
            Load::Ready(items) if items.is_empty() => {
                vec![row_inset().child(hint("当前账号没有可修改的消息设置", cx))]
            }
            Load::Ready(items) => items
                .iter()
                .enumerate()
                .map(|(index, setting)| {
                    let control = match setting.preference {
                        MessagePreference::Toggle(key, enabled) => settings_switch(
                            ("message-switch", index),
                            setting.title.clone(),
                            enabled,
                            cx,
                        )
                        .disabled(self.busy())
                        .on_change(cx.listener(move |view, &checked, window, cx| {
                            view.edit_setting(MessagePreference::Toggle(key, checked), window, cx)
                        }))
                        .into_any_element(),
                        MessagePreference::Audience(key, selected) => segmented_control(
                            ("message-audience", index),
                            AUDIENCES.map(|(_, label)| label),
                            AUDIENCES.iter().position(|(option, _)| *option == selected),
                            self.busy(),
                            cx.listener(move |view, &index: &usize, window, cx| {
                                let next = AUDIENCES[index].0;
                                if next != selected {
                                    view.edit_setting(
                                        MessagePreference::Audience(key, next),
                                        window,
                                        cx,
                                    );
                                }
                            }),
                            cx,
                        )
                        .into_any_element(),
                    };
                    setting_row(
                        setting.title.clone(),
                        Some(setting.description.clone().into_any_element()),
                        control,
                        false,
                        cx,
                    )
                })
                .collect(),
        };
        let status = if self.work.is_some() {
            Some("正在保存…")
        } else if self.request.is_some() && matches!(self.options, Load::Ready(_)) {
            Some("正在同步…")
        } else {
            None
        };
        section(
            "账号消息设置",
            status.map(|status| hint(status, cx).into_any_element()),
            rows,
            cx,
        )
    }

    fn keyword_settings(&self, cx: &Context<Self>) -> Div {
        let words = match &self.words {
            Load::Loading => hint("正在加载消息屏蔽词…", cx),
            Load::Failed(error) => {
                self.settings_failure(error.to_string(), "retry-message-words", cx)
            }
            Load::Ready(words) if words.is_empty() => hint("暂无消息屏蔽词", cx),
            Load::Ready(words) => {
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(words.iter().enumerate().map(|(index, word)| {
                        let label = format!("移除 {word}");
                        let word = word.clone();
                        Button::new(("remove-keyword", index))
                            .label(word.clone())
                            .accessibility_label(label)
                            .secondary()
                            .outline()
                            .small()
                            .disabled(self.busy())
                            .icon(IconName::X)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.remove_keyword(word.clone(), window, cx)
                            }))
                    }))
            }
        };
        let entry = row_inset()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(inset_input(&self.input, cx).accessibility_id("message-keyword")),
            )
            .child(
                Button::new("add-keyword")
                    .label("添加")
                    .secondary()
                    .outline()
                    .small()
                    .disabled(self.input.read(cx).value().trim().is_empty() || self.busy())
                    .on_click(cx.listener(|view, _, window, cx| view.add_keyword(window, cx))),
            );
        section("消息屏蔽词", None, [entry, row_inset().child(words)], cx)
    }

    fn settings_failure(&self, message: String, id: &'static str, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(hint(message, cx))
            .child(
                Button::new(id)
                    .label("重试")
                    .secondary()
                    .outline()
                    .small()
                    .on_click(cx.listener(|view, _, _, cx| view.load_settings(cx))),
            )
    }
}

impl gpui_kit::Render for MessageSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_account(window, cx);
        if !self.started {
            self.load_settings(cx);
        }
        self.controls(cx)
    }
}
