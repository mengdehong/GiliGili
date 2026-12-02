use giligili::bilibili::accounts::{AccountStore, Identity, Purpose};
use gpui_kit::{
    Context, Div, Global, Window,
    assets::IconName,
    component::{
        Sizable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    rgb,
};

use crate::{MainView, data_dir, navigation::Route, preferences::Settings, ui::Palette};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Incognito {
    Off,
    Temporary,
    Persistent,
}

impl Global for Incognito {}

impl Incognito {
    pub(crate) fn from_settings(settings: &Settings) -> Self {
        if settings.persistent_incognito {
            Self::Persistent
        } else {
            Self::Off
        }
    }

    pub(crate) fn is_enabled(self) -> bool {
        self != Self::Off
    }

    fn label(self) -> &'static str {
        match self {
            Self::Off => "进入无痕模式",
            Self::Temporary => "临时无痕",
            Self::Persistent => "永久无痕",
        }
    }
}

struct IncognitoAccounts {
    history: String,
    main: String,
    playback: String,
}

impl IncognitoAccounts {
    fn load() -> Result<Self, String> {
        let store = AccountStore::open(data_dir()?.join(AccountStore::FILENAME))
            .map_err(|error| error.to_string())?;
        let accounts = store.accounts().map_err(|error| error.to_string())?;
        let label = |purpose| {
            let account = match store.selected(purpose).map_err(|error| error.to_string())? {
                Identity::Guest => "匿名".into(),
                Identity::Saved(mid) => accounts
                    .iter()
                    .find(|account| account.mid == mid)
                    .map_or_else(
                        || format!("UID {mid}"),
                        |account| format!("{}（UID {mid}）", account.name),
                    ),
            };
            Ok::<_, String>(format!("{} · {account}", purpose.label()))
        };
        Ok(Self {
            history: label(Purpose::History)?,
            main: label(Purpose::Main)?,
            playback: label(Purpose::Playback)?,
        })
    }
}

pub(crate) struct IncognitoHint {
    accounts: Result<IncognitoAccounts, String>,
    save_error: Option<String>,
}

impl MainView {
    pub(crate) fn toggle_incognito(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = if cx.global::<Incognito>().is_enabled() {
            Incognito::Off
        } else {
            Incognito::Temporary
        };
        self.set_incognito(mode, window, cx);
    }

    pub(crate) fn set_incognito(&mut self, mode: Incognito, window: &mut Window, cx: &mut Context<Self>) {
        let previous = *cx.global::<Incognito>();
        let persistent = mode == Incognito::Persistent;
        if persistent != self.settings.persistent_incognito {
            self.edit_settings(window, cx, |settings| {
                settings.persistent_incognito = persistent
            });
            if let Some(error) = &self.settings_error {
                self.incognito_hint = Some(IncognitoHint {
                    accounts: IncognitoAccounts::load(),
                    save_error: Some(error.clone()),
                });
                cx.notify();
                return;
            }
        }
        cx.set_global(mode);
        self.incognito_hint = mode.is_enabled().then(|| IncognitoHint {
            accounts: IncognitoAccounts::load(),
            save_error: None,
        });
        if mode.is_enabled() != previous.is_enabled() {
            if let Route::Detail { view, .. } = self.history.current() {
                view.update(cx, |detail, cx| detail.incognito_changed(cx));
            }
            for (_, page) in self.history.pages() {
                if let crate::PageContent::Search { view, .. } = &page.content {
                    view.update(cx, |search, cx| search.incognito_changed(cx));
                }
            }
        }
        cx.notify();
    }

    pub(super) fn refresh_incognito_hint(&mut self, cx: &mut Context<Self>) {
        if let Some(hint) = &mut self.incognito_hint {
            hint.accounts = IncognitoAccounts::load();
            cx.notify();
        }
    }

    pub(super) fn incognito_button(&self, width: f32, cx: &Context<Self>) -> Button {
        let mode = *cx.global::<Incognito>();
        let button = Button::new("incognito")
            .small()
            .ghost()
            .icon(IconName::EyeOff)
            .tooltip(mode.label())
            .accessibility_label(mode.label())
            .on_click(cx.listener(|view, _, window, cx| {
                if !cx.global::<Incognito>().is_enabled() {
                    view.set_incognito(Incognito::Temporary, window, cx);
                    return;
                }
                view.incognito_hint = view.incognito_hint.is_none().then(|| IncognitoHint {
                    accounts: IncognitoAccounts::load(),
                    save_error: None,
                });
                cx.notify();
            }));
        if width >= 480. {
            button.label(mode.label())
        } else {
            button
        }
    }

    pub(super) fn render_incognito_hint(
        &self,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let hint = self.incognito_hint.as_ref()?;
        let mode = *cx.global::<Incognito>();
        let row = |name, account| {
            div()
                .flex()
                .gap_3()
                .child(div().w_24().flex_none().child(name))
                .child(div().text_color(rgb(palette.muted)).child(account))
        };
        let accounts = match &hint.accounts {
            Ok(accounts) => div()
                .flex()
                .flex_col()
                .gap_1()
                .child(row(
                    "观看记录",
                    format!("已暂停记录 · 历史列表仍使用 {}", accounts.history),
                ))
                .child(row("点赞", accounts.main.clone()))
                .child(row("播放进度", accounts.playback.clone()))
                .child(row("上次观看分 P", accounts.main.clone())),
            Err(error) => div().child(format!("无法读取账号用途。{error}")),
        };
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap_2()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(rgb(palette.border))
                .bg(rgb(palette.surface))
                .text_sm()
                .child(
                    div()
                        .text_color(rgb(palette.muted))
                        .child("以匿名身份搜索，暂停记录搜索与本地播放进度。"),
                )
                .child(accounts)
                .children(
                    hint.save_error
                        .as_ref()
                        .map(|error| div().child(error.clone())),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .when(mode == Incognito::Temporary, |row| {
                            row.child(
                                Button::new("persist-incognito")
                                    .small()
                                    .label("保存为永久")
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.set_incognito(Incognito::Persistent, window, cx);
                                    })),
                            )
                        })
                        .child(
                            Button::new("exit-incognito")
                                .small()
                                .label("退出无痕模式")
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.set_incognito(Incognito::Off, window, cx);
                                })),
                        )
                        .child(
                            Button::new("close-incognito-hint")
                                .small()
                                .ghost()
                                .label("收起提示")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.incognito_hint = None;
                                    cx.notify();
                                })),
                        ),
                ),
        )
    }
}
