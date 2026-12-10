use gpui_kit::{Context, Global, Window, component::WindowExt};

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

    pub(crate) fn toggled(self) -> Self {
        if self.is_enabled() {
            Self::Off
        } else {
            Self::Temporary
        }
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
        crate::application(cx)
            .catalog()
            .set_persist_enabled(!mode.is_enabled());
        crate::application(cx)
            .snapshots()
            .set_persist_enabled(!mode.is_enabled());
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
        cx.notify();
    }
}
