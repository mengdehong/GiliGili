use app_core::{
    RequestError,
    accounts::{LoginTarget, Purpose},
    messages::{MessageSetting, MessagesClient, SettingOption},
};
use gpui_kit::{
    Context, Div, Entity, EventEmitter, FontWeight, SharedString, Subscription, Task, Window,
    assets::IconName,
    base::input::{InputEvent, InputState},
    component::{
        Disableable, Selectable,
        button::{Button, ButtonVariants},
        input::Input,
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
        self.options = Load::Loading;
        self.words = Load::Loading;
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
        if self.work.is_some() {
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
        setting: MessageSetting,
        option: SettingOption,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run(
            window,
            cx,
            move |client| client.set_setting(&setting, &option),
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

    fn controls(&self, cx: &Context<Self>) -> Div {
        let prefs = cx.global::<CurrentSettings>().0.messages;
        let local = div()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(rgb(self.palette.border))
            .bg(rgb(self.palette.surface))
            .flex()
            .flex_col()
            .gap_3()
            .child(self.title("消息入口的未读标记"))
            .child(
                div().flex().flex_wrap().gap_2().children(
                    BadgeSource::ALL
                        .into_iter()
                        .enumerate()
                        .map(|(index, source)| {
                            let mut next = prefs;
                            let flag = source.flag(&mut next);
                            let selected = *flag;
                            *flag = !selected;
                            Button::new(("toggle-message-badge", index))
                                .label(source.label())
                                .selected(selected)
                                .on_click(
                                    cx.listener(move |_, _, _, cx| cx.emit(EditMessagePrefs(next))),
                                )
                        }),
                ),
            )
            .child(
                Button::new("hide-like-category")
                    .label("隐藏“收到的赞”入口")
                    .selected(prefs.hide_likes)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(EditMessagePrefs(MessagePrefs {
                            hide_likes: !prefs.hide_likes,
                            ..prefs
                        }));
                    })),
            );
        #[cfg(target_os = "linux")]
        let local = local
            .child(div().border_b_1().border_color(rgb(self.palette.border)))
            .child(self.title("系统通知"))
            .child(
                gpui_kit::component::checkbox::Checkbox::new("message-notification-preview")
                    .label("预览消息正文")
                    .checked(prefs.notification_preview)
                    .on_click(cx.listener(|_, checked: &bool, _, cx| {
                        cx.emit(EditMessagePrefs(MessagePrefs {
                            notification_preview: *checked,
                            ..cx.global::<CurrentSettings>().0.messages
                        }));
                    })),
            );
        let remote = if let Err(error) = &self.client {
            div()
                .p_4()
                .flex()
                .flex_col()
                .gap_2()
                .child(self.caption(error.to_string()))
                .child(
                    Button::new("sign-in-message-settings")
                        .label("账号与登录")
                        .icon(IconName::User)
                        .ghost()
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(OpenSettings(Section::Accounts)), cx)
                        }),
                )
        } else {
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(self.server_settings(cx))
                .child(self.keyword_settings(cx))
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .children(self.feedback.as_ref().map(|message| {
                div()
                    .text_sm()
                    .text_color(rgb(self.palette.danger.ink))
                    .child(message.clone())
            }))
            .child(local)
            .child(remote)
    }

    fn server_settings(&self, cx: &Context<Self>) -> Div {
        let options = match &self.options {
            Load::Loading => self.caption("正在加载消息设置…"),
            Load::Failed(error) => {
                self.settings_failure(error.to_string(), "retry-message-options", cx)
            }
            Load::Ready(items) if items.is_empty() => self.caption("当前账号没有可修改的消息设置"),
            Load::Ready(items) => {
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(items.iter().enumerate().map(|(index, setting)| {
                        div()
                            .id(("message-setting", index))
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .min_w_0()
                                    .child(self.title(setting.title.clone()))
                                    .children(
                                        (!setting.description.is_empty())
                                            .then(|| self.caption(setting.description.clone())),
                                    ),
                            )
                            .child(div().flex().flex_wrap().gap_1().children(
                                setting.options.iter().enumerate().map(|(index, option)| {
                                    let setting = setting.clone();
                                    let option = option.clone();
                                    Button::new(("message-option", index))
                                        .label(option.label.clone())
                                        .selected(option.selected)
                                        .disabled(option.selected || self.work.is_some())
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.edit_setting(
                                                setting.clone(),
                                                option.clone(),
                                                window,
                                                cx,
                                            );
                                        }))
                                }),
                            ))
                    }))
            }
        };
        div()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(rgb(self.palette.border))
            .bg(rgb(self.palette.surface))
            .flex()
            .flex_col()
            .gap_3()
            .child(self.title("账号消息设置"))
            .child(options)
    }

    fn keyword_settings(&self, cx: &Context<Self>) -> Div {
        let words = match &self.words {
            Load::Loading => self.caption("正在加载消息屏蔽词…"),
            Load::Failed(error) => {
                self.settings_failure(error.to_string(), "retry-message-words", cx)
            }
            Load::Ready(words) if words.is_empty() => self.caption("暂无消息屏蔽词"),
            Load::Ready(words) => {
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(words.iter().enumerate().map(|(index, word)| {
                        let label = format!("移除 {word}");
                        let word = word.clone();
                        Button::new(("remove-keyword", index))
                            .label(label)
                            .disabled(self.work.is_some())
                            .icon(IconName::X)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.remove_keyword(word.clone(), window, cx)
                            }))
                    }))
            }
        };
        div()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(rgb(self.palette.border))
            .bg(rgb(self.palette.surface))
            .flex()
            .flex_col()
            .gap_3()
            .child(self.title("消息屏蔽词"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&self.input)))
                    .child(
                        Button::new("add-keyword")
                            .label("添加")
                            .primary()
                            .disabled(
                                self.input.read(cx).value().trim().is_empty()
                                    || self.work.is_some(),
                            )
                            .on_click(
                                cx.listener(|view, _, window, cx| view.add_keyword(window, cx)),
                            ),
                    ),
            )
            .child(words)
    }

    fn caption(&self, text: impl Into<SharedString>) -> Div {
        div()
            .text_sm()
            .text_color(rgb(self.palette.muted))
            .child(text.into())
    }

    fn title(&self, text: impl Into<SharedString>) -> Div {
        div().font_weight(FontWeight::SEMIBOLD).child(text.into())
    }

    fn settings_failure(&self, message: String, id: &'static str, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(self.caption(message))
            .child(
                Button::new(id)
                    .label("重试")
                    .icon(IconName::RefreshCw)
                    .ghost()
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
