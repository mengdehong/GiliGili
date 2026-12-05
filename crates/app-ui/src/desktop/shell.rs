use app_core::accounts::{Identity, Purpose};
use gpui_kit::{App, Global, Subscription, Task};
use platform::desktop::{TrayCommand, TrayItem};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::{
    CurrentSettings,
    account_view::{AccountChanges, SavedAccounts},
    media_session::{self, MenuAction, MenuItemState, Playback},
    navigation::{Destination, Library, MineTab, Page},
    settings_view::{OpenSettings, Section},
};

use super::Desktop;

#[derive(Clone, PartialEq, Eq, gpui_kit::Action)]
#[action(no_json)]
pub(crate) enum ShellAction {
    Go(Destination),
    Library(Library),
    RecommendAnonymous,
    Player(u64, MenuAction),
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct AccountsMenu {
    pub main: Option<String>,
    pub guest: Option<bool>,
}

struct Shell {
    accounts: AccountsMenu,
    restore_recommendations: Option<Identity>,
    _subscriptions: Vec<Subscription>,
    _media: Task<()>,
}

impl Global for Shell {}

pub(crate) fn init(cx: &mut App) {
    let changes = media_session::menu_changes(cx);
    let subscriptions = vec![
        cx.observe_global::<AccountChanges>(|cx| {
            let accounts = read_accounts(cx);
            if accounts != cx.global::<Shell>().accounts {
                cx.global_mut::<Shell>().accounts = accounts;
                update(cx);
            }
        }),
        cx.observe_global::<CurrentSettings>(|cx| {
            #[cfg(target_os = "macos")]
            super::app_menu::refresh(cx);
            #[cfg(not(target_os = "macos"))]
            let _ = cx;
        }),
    ];
    let media = cx.spawn(async move |cx| {
        while changes.recv().await.is_ok() {
            cx.update(update);
        }
    });
    cx.set_global(Shell {
        accounts: read_accounts(cx),
        restore_recommendations: None,
        _subscriptions: subscriptions,
        _media: media,
    });
    cx.on_action(|action: &ShellAction, cx| {
        let action = action.clone();
        cx.defer(move |cx| dispatch(action, cx));
    });
    #[cfg(target_os = "macos")]
    cx.on_action(|action: &OpenSettings, cx| {
        let action = *action;
        cx.defer(move |cx| open_settings(action, cx));
    });
}

fn read_accounts(cx: &App) -> AccountsMenu {
    crate::application(cx)
        .accounts()
        .ok()
        .and_then(|store| SavedAccounts::read(store.as_ref()).ok())
        .map_or_else(AccountsMenu::default, |accounts| AccountsMenu {
            main: Some(accounts.label(accounts.selected(Purpose::Main))),
            guest: Some(accounts.selected(Purpose::Recommendations) == Identity::Guest),
        })
}

#[cfg(target_os = "macos")]
pub(super) fn accounts(cx: &App) -> AccountsMenu {
    cx.global::<Shell>().accounts.clone()
}

fn update(cx: &mut App) {
    Desktop::refresh_tray(cx);
    #[cfg(target_os = "macos")]
    super::app_menu::refresh(cx);
}

pub(super) fn dispatch(action: ShellAction, cx: &mut App) {
    match action {
        ShellAction::Player(id, action) => media_session::run_menu_action(id, action, cx),
        ShellAction::RecommendAnonymous => toggle_recommendations(cx),
        ShellAction::Go(destination) => Desktop::present(cx, move |view, window, cx| {
            view.navigate(destination, window, cx);
        }),
        ShellAction::Library(page) => Desktop::present(cx, move |view, window, cx| {
            view.open_page(Page::Mine(MineTab::Library(page)), window, cx);
        }),
    }
}

fn open_settings(action: OpenSettings, cx: &mut App) {
    Desktop::present(cx, move |view, window, cx| {
        view.open_settings(action, window, cx);
    });
}

fn toggle_recommendations(cx: &mut App) {
    let result = (|| {
        let store = crate::application(cx).accounts()?;
        let accounts = SavedAccounts::read(store.as_ref())?;
        let previous = accounts.selected(Purpose::Recommendations);
        let next = match previous {
            Identity::Guest => cx.global::<Shell>().restore_recommendations.filter(|identity| {
                matches!(identity, Identity::Saved(uid) if accounts.accounts.iter().any(|account| account.mid == *uid))
            }),
            Identity::Saved(_) => Some(Identity::Guest),
        };
        let Some(next) = next else {
            return Ok(false);
        };
        AccountChanges::switch(store.as_ref(), Some(Purpose::Recommendations), next, cx)?;
        cx.global_mut::<Shell>().restore_recommendations =
            (previous != Identity::Guest).then_some(previous);
        Ok::<_, String>(true)
    })();
    match result {
        Ok(true) => {}
        Ok(false) => open_settings(OpenSettings::Section(Section::Accounts), cx),
        Err(error) => {
            eprintln!("无法切换推荐与搜索账号：{error}");
            open_settings(OpenSettings::Section(Section::Accounts), cx);
        }
    }
}

fn item(
    label: impl Into<String>,
    action: ShellAction,
    checked: Option<bool>,
) -> TrayItem<ShellAction> {
    TrayItem::Item {
        label: label.into(),
        command: TrayCommand::Run(action),
        checked,
    }
}

fn tray_title(title: &str) -> std::borrow::Cow<'_, str> {
    const TITLE_COLUMNS: usize = 36;

    let mut width = 0;
    for (index, cluster) in title.grapheme_indices(true) {
        width += cluster.width();
        if width > TITLE_COLUMNS {
            return format!("{}…", &title[..index]).into();
        }
    }
    title.into()
}

pub(super) fn tray_items(frontmost: bool, cx: &App) -> Vec<TrayItem<ShellAction>> {
    let mut items = Vec::new();
    if let Some(playback) = media_session::menu_playback(cx) {
        let title = tray_title(&playback.title);
        let (status, toggle) = match playback.playback {
            Playback::Playing => ("正在播放", "暂停播放"),
            Playback::Paused => ("已暂停", "继续播放"),
            Playback::Ended => ("播放已结束", "重新播放"),
        };
        items.extend([
            TrayItem::Status(format!("{status} · {title}")),
            item(
                toggle,
                ShellAction::Player(playback.id, MenuAction::PlayPause),
                None,
            ),
            item(
                "静音",
                ShellAction::Player(playback.id, MenuAction::Mute),
                Some(playback.controls.muted),
            ),
        ]);
        if let MenuItemState::Toggle(in_pip) = playback.controls.item(MenuAction::PictureInPicture) {
            items.push(item(
                if in_pip { "退出画中画" } else { "开启画中画" },
                ShellAction::Player(playback.id, MenuAction::PictureInPicture),
                Some(in_pip),
            ));
        }
        items.push(TrayItem::Separator);
    }
    let (label, command) = if frontmost {
        ("隐藏窗口", TrayCommand::HideWindow)
    } else {
        ("显示 GiliGili", TrayCommand::ShowWindow)
    };
    items.extend([
        TrayItem::Item {
            label: label.into(),
            command,
            checked: None,
        },
        TrayItem::Submenu {
            label: "快速前往".into(),
            items: vec![
                item("首页", ShellAction::Go(Destination::Home), None),
                item("动态", ShellAction::Go(Destination::Dynamics), None),
                item("直播", ShellAction::Go(Destination::Live), None),
                item("稍后再看", ShellAction::Library(Library::WatchLater), None),
                item("离线缓存", ShellAction::Library(Library::Offline), None),
            ],
        },
    ]);
    if let Some(guest) = cx.global::<Shell>().accounts.guest {
        items.push(TrayItem::Separator);
        items.push(item(
            "匿名推荐与搜索",
            ShellAction::RecommendAnonymous,
            Some(guest),
        ));
    }
    items.extend([
        TrayItem::Separator,
        TrayItem::Item {
            label: "退出 GiliGili".into(),
            command: TrayCommand::Quit,
            checked: None,
        },
    ]);
    items
}


#[cfg(test)]
mod tests {
    use super::tray_title;

    #[test]
    fn tray_titles_fit_by_display_width_without_splitting_graphemes() {
        let cjk = "片".repeat(18);
        assert_eq!(tray_title(&cjk), cjk);
        assert_eq!(tray_title(&format!("{cjk}段")), format!("{cjk}…"));

        let mixed = format!("{}abc", "片".repeat(16));
        assert_eq!(tray_title(&format!("{mixed}é")), format!("{mixed}é"));
        assert_eq!(tray_title(&format!("{mixed}👩‍🚀")), format!("{mixed}…"));
        assert_eq!(tray_title(&"a".repeat(37)), format!("{}…", "a".repeat(36)));
    }
}
