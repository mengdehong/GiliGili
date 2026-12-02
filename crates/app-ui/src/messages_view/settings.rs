use app_core::messages::{MessageSetting, MessagesClient, NoticeKind, SettingOption, UnreadCounts};
use gpui_kit::{
    Context, Div, Entity, Subscription, Window,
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

use super::{Load, MessageEvent, MessagePrefs, MessagesView, Screen, input};

pub(super) struct SettingsPage {
    options: Load<Vec<MessageSetting>>,
    words: Load<Vec<String>>,
    input: Entity<InputState>,
    _input_events: Subscription,
}

#[derive(Clone, Copy)]
enum BadgeSource {
    Private,
    Notice(NoticeKind),
}

impl BadgeSource {
    const ALL: [Self; 5] = [
        Self::Private,
        Self::Notice(NoticeKind::Reply),
        Self::Notice(NoticeKind::Mention),
        Self::Notice(NoticeKind::Like),
        Self::Notice(NoticeKind::System),
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Private => "私信",
            Self::Notice(kind) => kind.label(),
        }
    }

    fn flag(self, prefs: &mut MessagePrefs) -> &mut bool {
        match self {
            Self::Private => &mut prefs.private,
            Self::Notice(NoticeKind::Reply) => &mut prefs.reply,
            Self::Notice(NoticeKind::Mention) => &mut prefs.mention,
            Self::Notice(NoticeKind::Like) => &mut prefs.like,
            Self::Notice(NoticeKind::System) => &mut prefs.system,
        }
    }

    fn count(self, counts: &UnreadCounts) -> u64 {
        match self {
            Self::Private => counts.conversations,
            Self::Notice(kind) => counts.for_notice(kind),
        }
    }
}

pub(super) fn shown_count(counts: &UnreadCounts, mut prefs: MessagePrefs) -> u64 {
    BadgeSource::ALL
        .into_iter()
        .filter_map(|source| {
            let visible =
                !(matches!(source, BadgeSource::Notice(NoticeKind::Like)) && prefs.hide_likes);
            (visible && *source.flag(&mut prefs)).then(|| source.count(counts))
        })
        .fold(0, u64::saturating_add)
}

impl MessagesView {
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = input("输入消息屏蔽词", window, cx);
        let field_events =
            cx.subscribe_in(&field, window, |view, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => view.add_keyword(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            });
        self.change_screen(
            Screen::Settings(SettingsPage {
                options: Load::Loading,
                words: Load::Loading,
                input: field,
                _input_events: field_events,
            }),
            cx,
        );
        self.load_settings(cx);
    }

    fn load_settings(&mut self, cx: &mut Context<Self>) {
        let (Screen::Settings(settings), Ok(client)) =
            (&mut self.screen, self.client.as_ref().cloned())
        else {
            return;
        };
        settings.options = Load::Loading;
        settings.words = Load::Loading;
        self.page_request = Some(Self::fetch(
            cx,
            client,
            |client| Ok((client.settings(), client.keywords())),
            |view, result, cx| {
                view.page_request = None;
                if let (Screen::Settings(settings), Ok((options, words))) =
                    (&mut view.screen, result)
                {
                    settings.options = options.into();
                    settings.words = words.into();
                    cx.notify();
                }
            },
        ));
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
        let Screen::Settings(settings) = &self.screen else {
            return;
        };
        let keyword = settings.input.read(cx).value().trim().to_owned();
        if keyword.is_empty() {
            return;
        }
        let request = keyword.clone();
        self.run(
            window,
            cx,
            move |client| client.add_keyword(&request),
            move |view, window, cx| {
                if let Screen::Settings(settings) = &view.screen
                    && settings.input.read(cx).value().trim() == keyword
                {
                    settings
                        .input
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

    pub(super) fn settings_view(&self, settings: &SettingsPage, cx: &Context<Self>) -> Div {
        let prefs = self.prefs;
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
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(MessageEvent::Preferences(next))
                                }))
                        }),
                ),
            )
            .child(
                Button::new("hide-like-category")
                    .label("隐藏“收到的赞”入口")
                    .selected(prefs.hide_likes)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(MessageEvent::Preferences(MessagePrefs {
                            hide_likes: !prefs.hide_likes,
                            ..prefs
                        }));
                    })),
            );
        #[cfg(target_os = "linux")]
        let local = local
            .child(self.divider())
            .child(self.title("系统通知"))
            .child(
                gpui_kit::component::checkbox::Checkbox::new("message-notification-preview")
                    .label("预览消息正文")
                    .checked(prefs.notification_preview)
                    .on_click(cx.listener(|view, checked: &bool, _, cx| {
                        cx.emit(MessageEvent::Preferences(MessagePrefs {
                            notification_preview: *checked,
                            ..view.prefs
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
                    self.header_button("sign-in-message-settings", "账号与登录", IconName::User)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(MessageEvent::SignIn))),
                )
        } else {
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(self.server_settings(settings, cx))
                .child(self.keyword_settings(settings, cx))
        };
        div().flex_1().min_h_0().flex().flex_col().child(self.scroll_panel(
            "message-settings-options",
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(local)
                .child(remote),
        ))
    }

    fn server_settings(&self, settings: &SettingsPage, cx: &Context<Self>) -> Div {
        let options = match &settings.options {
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
                                    self.write_button(("message-option", index), &option.label)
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

    fn keyword_settings(&self, settings: &SettingsPage, cx: &Context<Self>) -> Div {
        let words = match &settings.words {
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
                        self.write_button(("remove-keyword", index), &label)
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
                    .child(div().flex_1().min_w_0().child(Input::new(&settings.input)))
                    .child(
                        self.write_button("add-keyword", "添加")
                            .primary()
                            .disabled(
                                settings.input.read(cx).value().trim().is_empty()
                                    || self.work.is_some(),
                            )
                            .on_click(
                                cx.listener(|view, _, window, cx| view.add_keyword(window, cx)),
                            ),
                    ),
            )
            .child(words)
    }

    fn settings_failure(&self, message: String, id: &'static str, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(self.caption(message))
            .child(
                self.refresh_button(id, "重试")
                    .on_click(cx.listener(|view, _, _, cx| view.load_settings(cx))),
            )
    }
}
