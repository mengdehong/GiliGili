use app_core::accounts::{Account, Identity, Purpose};
use gpui_kit::{
    App, Div, RenderOnce, Window,
    component::{
        Sizable,
        alert::Alert,
        button::ButtonVariants,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, relative,
};

use ui_core::{
    accounts::AccountChanges, actions::OpenSettings, navigation::SettingsSection, services::application,
};

use crate::ui::{
    self, Palette,
    nsh_host::{Widget, Surface, desktop_scale},
};
use ui_nsh_widgets::{icons, status, tokens as tones};

#[derive(PartialEq)]
struct Prompt(&'static str, &'static str, &'static str);
impl Widget for Prompt {
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        let (glyph, title, detail) = (self.0, self.1, self.2);
        let scale = desktop_scale();
        view().w_full().h(px(136. * scale)).child(status::notice_panel(
            move || icons::icon(glyph, 20. * scale, || tones::MUTED.rgba()),
            title,
            Some(detail.into()),
            [tones::INK, tones::MUTED],
            move || [15. * scale, 13. * scale],
        ))
    }
}

#[derive(Clone, Copy)]
pub enum AuthGateEmptyState {
    Dynamics,
    Messages,
    Mine,
    History,
    WatchLater,
    Favorites,
    Subscriptions,
}

impl AuthGateEmptyState {
    pub fn render(
        self,
        palette: Palette,
        cx: &App,
        open_login: fn(Purpose, &mut Window, &mut App),
    ) -> Div {
        let accounts = application(cx).accounts().and_then(|store| store.accounts());
        let scope = match self {
            Self::History => Purpose::History,
            _ => Purpose::Main,
        };
        let (icon, title, subtitle) = match self {
            Self::Dynamics => (
                icons::ACTIVITY,
                "登录以查看动态",
                "查看已关注 UP 主的投稿、图文动态与番剧更新。",
            ),
            Self::Messages => (icons::CHAT, "登录以查看消息", "接收私信、评论回复、@提及与点赞提醒。"),
            Self::Mine => (
                icons::PROFILE,
                "登录以管理个人内容",
                "同步你的观看记录、稍后再看、收藏夹与订阅。",
            ),
            Self::History if accounts.as_ref().is_ok_and(|accounts| !accounts.is_empty()) => (
                icons::LIST,
                "观看记录正在使用游客模式",
                "切换到已登录账号即可查看 B 站观看记录。",
            ),
            Self::History => (
                icons::LIST,
                "登录以管理个人内容",
                "同步你的观看记录、稍后再看、收藏夹与订阅。",
            ),
            Self::WatchLater => (icons::CLOCK, "登录以查看稍后再看", "同步你添加到稍后再看的视频。"),
            Self::Favorites => (icons::SAVE, "登录以查看收藏", "同步你的收藏夹和收藏的内容。"),
            Self::Subscriptions => (icons::SAVE, "登录以查看订阅", "查看你订阅的收藏夹及其更新。"),
        };
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .max_w_full()
                    .text_center()
                    .w(ui::rem(380.))
                    .child(Surface {
                        id: "auth-notice".into(),
                        model: Prompt(icon, title, subtitle),
                        palette,
                        slots: vec![],
                    })
                    .child(AuthGateActions { page: self, scope, accounts, open_login }),
            )
            .child(div().h(relative(0.14)).flex_none())
    }
}

#[derive(IntoElement)]
struct AuthGateActions {
    page: AuthGateEmptyState,
    scope: Purpose,
    accounts: Result<Vec<Account>, String>,
    open_login: fn(Purpose, &mut Window, &mut App),
}

impl RenderOnce for AuthGateActions {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scope = self.scope;
        let open_login = self.open_login;
        let switch_error =
            window.use_keyed_state(("auth-gate", self.page as usize), cx, |_, _| None::<String>);
        let settings =
            ui::button("auth-gate-settings", "账号设置", false)
                .ghost()
                .on_click(|_, window, cx| {
                    window
                        .dispatch_action(Box::new(OpenSettings::Section(SettingsSection::Accounts)), cx);
                });
        let buttons = div().flex().flex_wrap().justify_center().gap_2();
        let (buttons, error) = match self.accounts {
            Ok(accounts) if accounts.is_empty() => (
                buttons.child(
                    ui::button("auth-gate-login", "登录哔哩哔哩", true)
                        .on_click(move |_, window, cx| open_login(scope, window, cx)),
                ),
                None,
            ),
            Ok(accounts) => {
                let notice = switch_error.read(cx).clone().map(|error| ("无法切换账号", error));
                let switch = ui::button("auth-gate-switch", "切换已保存账号", true)
                    .dropdown_menu_with_anchor(gpui_kit::Anchor::TopCenter, move |menu, _, _| {
                        accounts.iter().fold(menu, |menu, account| {
                            let uid = account.mid;
                            let switch_error = switch_error.clone();
                            menu.item(PopupMenuItem::new(account.name.clone()).on_click(
                                move |_, _, cx| {
                                    let result = application(cx).accounts().and_then(|store| {
                                        AccountChanges::switch(
                                            store.as_ref(),
                                            Some(scope),
                                            Identity::Saved(uid),
                                            cx,
                                        )
                                    });
                                    switch_error.update(cx, |error, cx| {
                                        *error = result.err();
                                        cx.notify();
                                    });
                                },
                            ))
                        })
                    });
                (buttons.child(switch).child(settings), notice)
            }
            Err(error) => (
                buttons
                    .child(
                        ui::button("auth-gate-retry", "重试", true)
                            .on_click(|_, window, _| window.refresh()),
                    )
                    .child(settings),
                Some(("无法读取已保存账号", error)),
            ),
        };

        div()
            .mt(ui::rem(20.))
            .flex()
            .flex_col()
            .items_center()
            .max_w_full()
            .gap_2()
            .child(buttons)
            .children(error.map(|(title, error)| {
                Alert::error("auth-gate-error", error)
                    .title(title)
                    .small()
                    .max_w(ui::rem(360.))
                    .text_left()
            }))
    }
}
