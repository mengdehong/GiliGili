use std::time::{Duration, Instant};

use app_core::accounts::Purpose;
use gpui_kit::{AnyWindowHandle, App, Entity, EntityId, Global, Task, WeakEntity};

use crate::{account_view::AccountChanges, detail::DetailView, watch_sync};

const RETENTION: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResumeScope {
    playback: u64,
    history: u64,
    sync: Option<watch_sync::Scope>,
}

impl ResumeScope {
    pub(crate) fn read(cx: &App) -> Self {
        Self {
            playback: AccountChanges::revision(cx, Purpose::Playback),
            history: AccountChanges::revision(cx, Purpose::History),
            sync: watch_sync::scope(cx),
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
    view: WeakEntity<DetailView>,
    window: AnyWindowHandle,
    expires_at: Instant,
    scope: ResumeScope,
    _expiry: Task<()>,
}

impl Global for SuspendedPlayback {}

impl Entry {
    fn release(self, cx: &mut App) {
        let _ = self.view.update(cx, DetailView::release_suspended);
    }
}

impl SuspendedPlayback {
    pub(crate) fn init(cx: &mut App) {
        let state = Self::default();
        #[cfg(target_os = "macos")]
        let state = Self {
            _pressure_monitor: Some(cx.spawn(async move |cx| {
                use platform::memory_pressure::{Monitor, Pressure};

                let monitor = Monitor::start();
                while let Ok(pressure) = monitor.recv().await {
                    cx.update(|cx| {
                        let pressured = pressure == Pressure::Elevated;
                        cx.global_mut::<Self>().pressured = pressured;
                        if pressured {
                            Self::release(cx);
                        }
                    });
                }
            })),
            ..state
        };
        cx.set_global(state);
    }

    pub(crate) fn can_retain(cx: &App) -> bool {
        cx.try_global::<Self>().is_none_or(|state| !state.pressured)
    }

    pub(crate) fn retain(view: &Entity<DetailView>, window: AnyWindowHandle, cx: &mut App) {
        Self::release(cx);
        let expires_at = Instant::now() + RETENTION;
        let expiry = cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(expires_at.saturating_duration_since(Instant::now()))
                .await;
            cx.update(|cx| {
                if let Some(entry) = Self::take_if(cx, |entry| Instant::now() >= entry.expires_at) {
                    entry.release(cx);
                }
            });
        });
        cx.default_global::<Self>().entry = Some(Entry {
            view: view.downgrade(),
            window,
            expires_at,
            scope: ResumeScope::read(cx),
            _expiry: expiry,
        });
    }

    pub(crate) fn returning_to(view: &Entity<DetailView>, cx: &mut App) {
        let Some(entry) = Self::take_if(cx, |entry| entry.view == *view) else {
            return;
        };
        if Instant::now() >= entry.expires_at || entry.scope != ResumeScope::read(cx) {
            entry.release(cx);
        }
    }

    pub(crate) fn release(cx: &mut App) {
        if let Some(entry) = Self::take_if(cx, |_| true) {
            entry.release(cx);
        }
    }

    pub(crate) fn release_for_window(window: AnyWindowHandle, cx: &mut App) {
        if let Some(entry) = Self::take_if(cx, |entry| entry.window == window) {
            entry.release(cx);
        }
    }

    pub(crate) fn release_for_account_change(cx: &mut App) {
        let scope = ResumeScope::read(cx);
        if let Some(entry) = Self::take_if(cx, |entry| entry.scope != scope) {
            entry.release(cx);
        }
    }

    pub(crate) fn forget(view: EntityId, cx: &mut App) {
        Self::take_if(cx, |entry| entry.view.entity_id() == view);
    }

    fn take_if(cx: &mut App, predicate: impl FnOnce(&Entry) -> bool) -> Option<Entry> {
        if !cx
            .try_global::<Self>()?
            .entry
            .as_ref()
            .is_some_and(predicate)
        {
            return None;
        }
        cx.global_mut::<Self>().entry.take()
    }
}
