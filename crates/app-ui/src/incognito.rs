use gpui_kit::{
    App, Context, Global, WeakEntity, Window,
    assets::IconName,
    component::{
        WindowExt,
        menu::{PopupMenu, PopupMenuItem},
    },
};

use crate::{MainView, navigation::Route, preferences::Settings};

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

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Off => "无痕模式",
            Self::Temporary => "临时无痕模式",
            Self::Persistent => "永久无痕模式",
        }
    }
}

impl MainView {
    pub(crate) fn incognito_menu(menu: PopupMenu, view: &WeakEntity<Self>, cx: &App) -> PopupMenu {
        let mode = *cx.global::<Incognito>();
        let enabled = mode.is_enabled();
        let toggle = view.clone();
        let next = if enabled {
            Incognito::Off
        } else {
            Incognito::Temporary
        };
        let menu = menu.item(
            PopupMenuItem::new(mode.label())
                .icon(if enabled {
                    IconName::EyeOff
                } else {
                    IconName::Eye
                })
                .checked(enabled)
                .on_click(move |_, window, cx| {
                    let _ = toggle.update(cx, |view, cx| view.set_incognito(next, window, cx));
                }),
        );
        if mode == Incognito::Temporary {
            let view = view.clone();
            menu.item(
                PopupMenuItem::new("保存为永久无痕").on_click(move |_, window, cx| {
                    let _ = view.update(cx, |view, cx| {
                        view.set_incognito(Incognito::Persistent, window, cx)
                    });
                }),
            )
        } else {
            menu
        }
    }

    pub(crate) fn set_incognito(
        &mut self,
        mode: Incognito,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = *cx.global::<Incognito>();
        let persistent = mode == Incognito::Persistent;
        if persistent != self.settings.persistent_incognito {
            self.edit_settings(window, cx, |settings| {
                settings.persistent_incognito = persistent
            });
            if let Some(error) = &self.settings_error {
                window.push_notification(error.clone(), cx);
                return;
            }
        }
        if mode == previous {
            return;
        }
        cx.set_global(mode);
        crate::watch_sync::reconcile(cx);
        if mode.is_enabled() != previous.is_enabled() {
            crate::playback::SuspendedPlayback::release_for_account_change(cx);
            crate::navigation::PageSnapshotCache::clear(cx);
            self.invalidate_quiet_playback(window, cx);
            if let Some(Route::Detail { view, .. }) = self.playback_route() {
                view.update(cx, |detail, cx| detail.incognito_changed(cx));
            }
            for (_, page) in self.history.pages() {
                if let crate::PageContent::Search { view, .. } = &page.content {
                    view.update(cx, |search, cx| search.incognito_changed(cx));
                }
            }
        }
        window.push_notification(
            match mode {
                Incognito::Off => "已退出无痕模式",
                Incognito::Temporary => "已进入无痕模式",
                Incognito::Persistent => "已保存为永久无痕",
            },
            cx,
        );
        cx.notify();
    }
}
