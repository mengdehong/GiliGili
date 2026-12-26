use std::{rc::Rc, time::Duration};

use gpui_kit::{Context, Entity, Task, Window};

use crate::{
    MainView,
    background_playback::BackgroundPlayback,
    detail::DetailView,
    live_view::LiveView,
    navigation::{
        ArchivedRoute, PageSnapshot, PageSnapshotCache, VisitKey, snapshots::SnapshotRevision,
    },
};

const SETTLE: Duration = Duration::from_millis(190);

#[derive(Default)]
pub(crate) enum PlaybackCoordinator {
    #[default]
    Idle,
    Background(BackgroundPlayback),
    SettlingHistory {
        visit_id: u64,
        _task: Task<()>,
    },
}

impl PlaybackCoordinator {
    pub(crate) fn background(&self) -> Option<&BackgroundPlayback> {
        match self {
            Self::Background(playback) => Some(playback),
            Self::Idle | Self::SettlingHistory { .. } => None,
        }
    }

    pub(crate) fn background_mut(&mut self) -> Option<&mut BackgroundPlayback> {
        match self {
            Self::Background(playback) => Some(playback),
            Self::Idle | Self::SettlingHistory { .. } => None,
        }
    }

    pub(crate) fn take_background(&mut self) -> Option<BackgroundPlayback> {
        if !matches!(self, Self::Background(_)) {
            return None;
        }
        match std::mem::replace(self, Self::Idle) {
            Self::Background(playback) => Some(playback),
            Self::Idle | Self::SettlingHistory { .. } => unreachable!(),
        }
    }

    pub(crate) fn take_background_if(
        &mut self,
        predicate: impl FnOnce(&BackgroundPlayback) -> bool,
    ) -> Option<BackgroundPlayback> {
        match self {
            Self::Background(playback) if predicate(playback) => self.take_background(),
            Self::Idle | Self::Background(_) | Self::SettlingHistory { .. } => None,
        }
    }

    pub(crate) fn set_background(&mut self, playback: BackgroundPlayback) {
        *self = Self::Background(playback);
    }

    pub(crate) fn is_settling(&self) -> bool {
        match self {
            Self::SettlingHistory { .. } => true,
            Self::Idle | Self::Background(_) => false,
        }
    }

    pub(crate) fn cancel_settling(&mut self) {
        if matches!(self, Self::SettlingHistory { .. }) {
            *self = Self::Idle;
        }
    }

    pub(crate) fn start_settling(&mut self, visit_id: u64, task: Task<()>) {
        *self = Self::SettlingHistory { visit_id, _task: task };
    }

    pub(crate) fn finish_settling(&mut self, visit_id: u64, current_visit_id: u64) -> bool {
        match self {
            Self::SettlingHistory { visit_id: pending, .. }
                if *pending == visit_id && current_visit_id == visit_id =>
            {
                *self = Self::Idle;
                true
            }
            Self::Idle | Self::Background(_) | Self::SettlingHistory { .. } => false,
        }
    }
}

#[derive(Default)]
pub(crate) enum PosterCapture {
    #[default]
    Idle,
    Capturing {
        key: VisitKey,
        revision: SnapshotRevision,
        _task: Task<()>,
    },
}

impl PosterCapture {
    fn start(&mut self, key: VisitKey, revision: SnapshotRevision, task: Task<()>) {
        *self = Self::Capturing { key, revision, _task: task };
    }

    fn finish(&mut self, key: VisitKey, revision: SnapshotRevision) -> bool {
        match self {
            Self::Capturing { key: active_key, revision: active_revision, .. }
                if *active_key == key && *active_revision == revision =>
            {
                *self = Self::Idle;
                true
            }
            Self::Idle | Self::Capturing { .. } => false,
        }
    }
}

impl MainView {
    pub(crate) fn history_activation_pending(&self, cx: &gpui_kit::App) -> bool {
        self.playback.is_settling() && self.current_waits_for_history(cx)
    }

    fn current_waits_for_history(&self, cx: &gpui_kit::App) -> bool {
        match self.history.current() {
            crate::navigation::Route::Detail { view, .. } => view.read(cx).awaits_history_activation(),
            crate::navigation::Route::Live { view, .. } => view.read(cx).awaits_history_activation(),
            _ => false,
        }
    }

    pub(crate) fn invalidate_quiet_playback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.history_activation_pending(cx) {
            return;
        }
        let archived = match self.history.current() {
            crate::navigation::Route::Detail { view, .. } => {
                ArchivedRoute::Detail(Rc::new(view.read(cx).visit(cx)))
            }
            crate::navigation::Route::Live { view, .. } => ArchivedRoute::Live(view.read(cx).visit()),
            _ => return,
        };
        self.playback.cancel_settling();
        self.history
            .replace_current(crate::navigation::Route::Archived(archived));
        self.show_current_on_entry(true, window, cx);
    }

    pub(crate) fn archive_detail(
        &mut self,
        id: u64,
        view: &Entity<DetailView>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.history.contains_visit(id) {
            return;
        }
        let key = VisitKey::new(window, id);
        let detail = view.read(cx);
        let visit = detail.visit(cx);
        let snapshot = detail.snapshot(cx);
        let capture = snapshot.as_ref().and_then(|_| detail.capture_history_frame(cx));
        self.history.archive(id, ArchivedRoute::Detail(Rc::new(visit)));
        if let Some(snapshot) = snapshot
            && let Some(revision) =
                PageSnapshotCache::new_snapshot(key, PageSnapshot::Detail(Box::new(snapshot)), cx)
            && let Some(capture) = capture
        {
            let capture = cx.background_executor().spawn(capture);
            let task = cx.spawn(async move |view, cx| {
                let jpeg = capture.await;
                let _ = view.update(cx, |view, cx| {
                    if view.poster_capture.finish(key, revision)
                        && let Some(jpeg) = jpeg
                        && view.history.contains_visit(id)
                    {
                        PageSnapshotCache::attach_poster(key, revision, jpeg, cx);
                    }
                });
            });
            self.poster_capture.start(key, revision, task);
        }
    }

    pub(crate) fn archive_live(
        &mut self,
        id: u64,
        view: &Entity<LiveView>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.history.contains_visit(id) {
            return;
        }
        let live = view.read(cx);
        let visit = live.visit();
        if let Some(snapshot) = live.snapshot() {
            PageSnapshotCache::new_snapshot(
                VisitKey::new(window, id),
                PageSnapshot::Live(Box::new(snapshot)),
                cx,
            );
        }
        self.history.archive(id, ArchivedRoute::Live(visit));
    }

    pub(crate) fn schedule_history_activation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.history.current_visit_id();
        let task = cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = view.update_in(cx, |view, window, cx| {
                let current = view.history.current_visit_id();
                if view.playback.finish_settling(id, current) && view.current_waits_for_history(cx) {
                    view.show_current(window, cx);
                }
            });
        });
        self.playback.start_settling(id, task);
    }

    pub(crate) fn prune_history_snapshots(&self, window: &Window, cx: &mut Context<Self>) {
        PageSnapshotCache::retain_for_window(
            window.window_handle().window_id(),
            |id| self.history.contains_visit(id),
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancelled_travel_cannot_activate_even_if_its_visit_is_current_again() {
        let mut coordinator = PlaybackCoordinator::default();
        coordinator.start_settling(4, Task::ready(()));
        assert!(coordinator.is_settling());
        assert!(!coordinator.finish_settling(4, 3));
        assert!(coordinator.is_settling());
        coordinator.cancel_settling();
        assert!(!coordinator.is_settling());
        assert!(!coordinator.finish_settling(4, 4));
        coordinator.start_settling(4, Task::ready(()));
        assert!(coordinator.finish_settling(4, 4));
        assert!(!coordinator.is_settling());
    }

    #[test]
    fn poster_capture_replaces_stale_capture_and_checks_key_and_revision() {
        let key_a = VisitKey { window: gpui_kit::WindowId::from(1), id: 10 };
        let key_b = VisitKey { window: gpui_kit::WindowId::from(1), id: 11 };
        let rev_1 = SnapshotRevision::test(1);
        let rev_2 = SnapshotRevision::test(2);
        let mut capture = PosterCapture::default();
        capture.start(key_a, rev_1, Task::ready(()));
        capture.start(key_b, rev_2, Task::ready(()));
        assert!(!capture.finish(key_a, rev_1));
        assert!(!capture.finish(key_b, rev_1));
        assert!(capture.finish(key_b, rev_2));
        assert!(!capture.finish(key_b, rev_2));
    }
}
