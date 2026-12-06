use std::time::Instant;

use app_core::segments::{Attempt, Connection, ConnectionError, Preferences};
use gpui_kit::{App, AppContext, Entity, Global};

struct SponsorConnection(Entity<Connection>);

impl Global for SponsorConnection {}

pub(crate) fn init(prefs: &Preferences, cx: &mut App) {
    let state = cx.new(|_| {
        let mut state = Connection::default();
        state.set_server(active_server(prefs));
        state
    });
    cx.set_global(SponsorConnection(state));
}

fn active_server(prefs: &Preferences) -> Option<url::Url> {
    prefs.enabled.then(|| prefs.configured_server()).flatten()
}

pub(crate) fn connection(cx: &App) -> Entity<Connection> {
    cx.global::<SponsorConnection>().0.clone()
}

pub(crate) fn set_preferences(prefs: &Preferences, cx: &mut App) {
    connection(cx).update(cx, |state, cx| {
        state.set_server(active_server(prefs));
        cx.notify();
    });
}

pub(crate) fn finish(attempt: Attempt, result: Result<(), ConnectionError>, cx: &mut App) {
    connection(cx).update(cx, |state, cx| {
        let before = state.issue();
        state.finish(attempt, result, Instant::now());
        if state.issue() != before {
            cx.notify();
        }
    });
}

#[derive(Clone, Copy)]
pub(crate) enum Notice {
    NotConfigured,
    ConnectionFailed,
}

impl Notice {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::NotConfigured => "未配置",
            Self::ConnectionFailed => "连接失败",
        }
    }

    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::NotConfigured => "尚未配置空降助手服务器地址。",
            Self::ConnectionFailed => "当前服务器连接失败，可在设置中测试连接或更换地址。",
        }
    }
}

pub(crate) fn notice(prefs: &Preferences, cx: &App) -> Option<Notice> {
    if !prefs.enabled {
        return None;
    }
    let connection = connection(cx);
    let state = connection.read(cx);
    if !state.is_configured() {
        Some(Notice::NotConfigured)
    } else {
        state.issue().map(|_| Notice::ConnectionFailed)
    }
}
