use app_core::accounts::{Account, Identity, Purpose};
use gpui_kit::{
    AnyElement, App, Div, FontWeight, PromptLevel, Window,
    assets::IconName,
    component::{
        Icon,
        button::ButtonVariants,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, relative, rgb,
};

use crate::{
    account_view::{AccountChanges, open_guest_login},
    settings_view::{OpenSettings, Section},
    ui::{self, Palette},
};

pub(crate) enum AuthGateEmptyState {
    Dynamics,
    Messages,
    Mine,
    History,
    WatchLater,
    Favorites,
    Subscriptions,
}

impl AuthGateEmptyState {
    pub(crate) fn render(self, palette: Palette, cx: &App) -> Div {
        let accounts = crate::application(cx)
            .accounts()
            .and_then(|store| store.accounts());
        let scope = match self {
            Self::History => Purpose::History,
            _ => Purpose::Main,
        };
        let (icon, title, subtitle) = match self {
            Self::Dynamics => (
                IconName::Activity,
                "登录以查看动态",
                "查看已关注 UP 主的投稿、图文动态与番剧更新。",
            ),
            Self::Messages => (
                IconName::MessagesSquare,
                "登录以查看消息",
                "接收私信、评论回复、@提及与点赞提醒。",
            ),
            Self::Mine => (
                IconName::CircleUser,
                "登录以管理个人内容",
                "同步你的观看记录、稍后再看、收藏夹与订阅。",
            ),
            Self::History if accounts.as_ref().is_ok_and(|accounts| !accounts.is_empty()) => (
                IconName::ListVideo,
                "观看记录当前为匿名",
                "「观看记录」用途已设为匿名，切换账号即可同步平台历史。",
            ),
            Self::History => (
                IconName::ListVideo,
                "登录以管理个人内容",
                "同步你的观看记录、稍后再看、收藏夹与订阅。",
            ),
            Self::WatchLater => (
                IconName::Clock,
                "登录以查看稍后再看",
                "同步你添加到稍后再看的视频。",
            ),
            Self::Favorites => (
                IconName::Bookmark,
                "登录以查看收藏",
                "同步你的收藏夹和收藏的内容。",
            ),
            Self::Subscriptions => (
                IconName::Bookmark,
                "登录以查看订阅",
                "查看你订阅的收藏夹及其更新。",
            ),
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
                    .child(
                        div()
                            .size(px(44.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_lg()
                            .bg(rgb(palette.surface))
                            .border_1()
                            .border_color(rgb(palette.border))
                            .child(Icon::new(icon).size(px(20.)).text_color(rgb(palette.muted))),
                    )
                    .child(
                        div()
                            .mt(px(16.))
                            .text_size(px(15.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(palette.ink))
                            .child(title),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .max_w(px(320.))
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .line_clamp(2)
                            .text_color(rgb(palette.muted))
                            .child(subtitle),
                    )
                    .child(
                        div()
                            .mt(px(20.))
                            .flex()
                            .flex_wrap()
                            .justify_center()
                            .gap_2()
                            .children(actions(scope, accounts)),
                    ),
            )
            .child(div().h(relative(0.14)).flex_none())
    }
}

fn actions(scope: Purpose, accounts: Result<Vec<Account>, String>) -> Vec<AnyElement> {
    let settings = || {
        ui::button("auth-gate-settings", "账号设置", false)
            .ghost()
            .on_click(|_, window, cx| {
                window.dispatch_action(Box::new(OpenSettings::Section(Section::Accounts)), cx);
            })
            .into_any_element()
    };
    match accounts {
        Ok(accounts) if accounts.is_empty() => {
            vec![
                ui::button("auth-gate-login", "登录哔哩哔哩", true)
                    .on_click(move |_, window, cx| open_guest_login(scope, window, cx))
                    .into_any_element(),
            ]
        }
        Ok(accounts) => vec![
            ui::button("auth-gate-switch", "切换已保存账号", true)
                .dropdown_menu(move |menu, _, _| {
                    accounts.iter().fold(menu, |menu, account| {
                        let uid = account.mid;
                        menu.item(PopupMenuItem::new(account.name.clone()).on_click(
                            move |_, window, cx| {
                                let result = crate::application(cx).accounts().and_then(|store| {
                                    AccountChanges::switch(
                                        store.as_ref(),
                                        Some(scope),
                                        Identity::Saved(uid),
                                        cx,
                                    )
                                });
                                if let Err(error) = result {
                                    account_error("无法切换账号", &error, window, cx);
                                }
                            },
                        ))
                    })
                })
                .into_any_element(),
            settings(),
        ],
        Err(error) => vec![
            ui::button("auth-gate-switch", "切换已保存账号", true)
                .on_click(move |_, window, cx| {
                    account_error("无法读取已保存账号", &error, window, cx)
                })
                .into_any_element(),
            settings(),
        ],
    }
}

fn account_error(title: &str, error: &str, window: &mut Window, cx: &mut App) {
    let _ = window.prompt(PromptLevel::Warning, title, Some(error), &["关闭"], cx);
}
