use std::time::{Duration, Instant};

use app_core::accounts::Purpose;
use gpui_kit::{App, EntityId, Global, Task, WindowId};

use crate::{
    Incognito,
    account_view::AccountChanges,
    navigation::{Route, VisitKey},
    ui, watch_sync,
};

const RETENTION: Duration = Duration::from_secs(28);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResumeScope {
    playback: u64,
    history: u64,
    sync: Option<watch_sync::Scope>,
    private: bool,
}

impl ResumeScope {
    pub(crate) fn read(cx: &App) -> Self {
        Self {
            playback: AccountChanges::revision(cx, Purpose::Playback),
            history: AccountChanges::revision(cx, Purpose::History),
            sync: watch_sync::scope(cx),
            private: cx.global::<Incognito>().is_enabled(),
        }
    }
}

#[derive(Default)]
pub(crate) struct SuspendedPlayback {
    entry: Option<Entry>,
    pressured: bool,
    #[cfg(target_os = "macos")]
    _pressure_monitor: Option<Task<()>>,
}

struct Entry {
    key: VisitKey,
    route: Route,
    deadline: Instant,
    scope: ResumeScope,
    _expiry: Task<()>,
}

impl Global for SuspendedPlayback {}

impl Entry {
    fn release(self, reclaim: bool, cx: &mut App) {
        if let Route::Detail { view, .. } = self.route {
            view.update(cx, |view, cx| view.stop(None, cx));
        }
        if reclaim {
            ui::release_visit_images(self.key, cx);
        }
    }
}

impl SuspendedPlayback {
    pub(crate) fn init(cx: &mut App) {
        #[cfg(target_os = "macos")]
        {
            use platform::memory_pressure::{Monitor, Pressure};
            let monitor = cx.spawn(async move |cx| {
                let monitor = Monitor::start();
                while let Ok(pressure) = monitor.recv().await {
                    let _ = cx.update(|cx| {
                        let pressured = pressure == Pressure::Elevated;
                        cx.global_mut::<Self>().pressured = pressured;
                        if pressured {
                            Self::release_if(true, |_| true, cx);
                        }
                    });
                }
            });
            cx.set_global(Self {
                _pressure_monitor: Some(monitor),
                ..Self::default()
            });
        }
        #[cfg(not(target_os = "macos"))]
        cx.set_global(Self::default());
    }

    pub(crate) fn can_retain(cx: &App) -> bool {
        cx.try_global::<Self>().is_none_or(|state| !state.pressured)
    }

    pub(crate) fn has_entry(cx: &App) -> bool {
        cx.try_global::<Self>()
            .is_some_and(|state| state.entry.is_some())
    }

    pub(crate) fn retain(key: VisitKey, route: Route, cx: &mut App) {
        debug_assert!(matches!(route, Route::Detail { .. }));
        Self::release(cx);
        let deadline = Instant::now() + RETENTION;
        let expiry = cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(deadline.saturating_duration_since(Instant::now()))
                .await;
            let _ = cx.update(|cx| {
                Self::release_if(
                    true,
                    |entry| entry.key == key && entry.deadline == deadline,
                    cx,
                )
            });
        });
        let scope = ResumeScope::read(cx);
        cx.default_global::<Self>().entry = Some(Entry {
            key,
            route,
            deadline,
            scope,
            _expiry: expiry,
        });
    }

    pub(crate) fn take(key: VisitKey, cx: &mut App) -> Option<Route> {
        let entry = Self::take_if(|_| true, cx)?;
        if entry.key == key
            && Instant::now() < entry.deadline
            && entry.scope == ResumeScope::read(cx)
            && matches!(&entry.route, Route::Detail { view, .. } if view.read(cx).is_suspended_for_history())
        {
            Some(entry.route)
        } else {
            let reclaim = Instant::now() >= entry.deadline;
            entry.release(reclaim, cx);
            None
        }
    }

    pub(crate) fn release(cx: &mut App) {
        Self::release_if(false, |_| true, cx);
    }

    pub(crate) fn release_for_window(window: WindowId, cx: &mut App) {
        Self::release_if(true, |entry| entry.key.window == window, cx);
    }

    pub(crate) fn release_for_account_change(cx: &mut App) {
        let scope = ResumeScope::read(cx);
        Self::release_if(true, |entry| entry.scope != scope, cx);
    }

    pub(crate) fn forget(view: EntityId, cx: &mut App) {
        Self::take_if(
            |entry| {
                matches!(&entry.route, Route::Detail { view: detail, .. }
            if detail.entity_id() == view)
            },
            cx,
        );
    }

    fn release_if(reclaim: bool, predicate: impl FnOnce(&Entry) -> bool, cx: &mut App) {
        if let Some(entry) = Self::take_if(predicate, cx) {
            entry.release(reclaim, cx);
        }
    }

    fn take_if(predicate: impl FnOnce(&Entry) -> bool, cx: &mut App) -> Option<Entry> {
        cx.try_global::<Self>()?
            .entry
            .as_ref()
            .filter(|entry| predicate(entry))?;
        cx.global_mut::<Self>().entry.take()
    }
}
