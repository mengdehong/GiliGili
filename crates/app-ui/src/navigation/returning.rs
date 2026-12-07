use std::{rc::Rc, time::Duration};

use gpui_kit::{Context, Entity, Task, Window};

use crate::{
    MainView,
    detail::DetailView,
    live_view::LiveView,
    navigation::{ArchivedRoute, PageSnapshot, PageSnapshotCache, VisitKey},
};

const SETTLE: Duration = Duration::from_millis(190);

#[derive(Default)]
pub(crate) struct PlaybackReturn {
    generation: u64,
    resume: Option<Task<()>>,
    capture: Option<Task<()>>,
}

impl PlaybackReturn {
    pub(crate) fn cancel(&mut self) {
        self.resume.take();
        self.generation = self
            .generation
            .checked_add(1)
            .expect("return generation exhausted");
    }

    pub(crate) fn pending(&self) -> bool {
        self.resume.is_some()
    }

    fn matches(&self, generation: u64, current: u64, visit: u64) -> bool {
        self.generation == generation && current == visit
    }
}

impl MainView {
    pub(crate) fn history_activation_pending(&self, cx: &gpui_kit::App) -> bool {
        self.playback_return.pending() && self.current_waits_for_history(cx)
    }

    fn current_waits_for_history(&self, cx: &gpui_kit::App) -> bool {
        match self.history.current() {
            crate::navigation::Route::Detail { view, .. } => {
                view.read(cx).awaits_history_activation()
            }
            crate::navigation::Route::Live { view, .. } => {
                view.read(cx).awaits_history_activation()
            }
            _ => false,
        }
    }

    pub(crate) fn invalidate_quiet_playback(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.history_activation_pending(cx) {
            return;
        }
        let archived = match self.history.current() {
            crate::navigation::Route::Detail { view, .. } => {
                ArchivedRoute::Detail(Rc::new(view.read(cx).visit(cx)))
            }
            crate::navigation::Route::Live { view, .. } => {
                ArchivedRoute::Live(view.read(cx).room_id())
            }
            _ => return,
        };
        self.playback_return.cancel();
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
        let capture = if snapshot.is_some() && self.playback_return.capture.is_none() {
            detail.capture_history_frame(cx)
        } else {
            None
        };
        self.history
            .archive(id, ArchivedRoute::Detail(Rc::new(visit)));
        if let Some(snapshot) = snapshot
            && let Some(revision) =
                PageSnapshotCache::new_snapshot(key, PageSnapshot::Detail(Box::new(snapshot)), cx)
            && let Some(capture) = capture
        {
            let capture = cx.background_executor().spawn(capture);
            self.playback_return.capture = Some(cx.spawn(async move |view, cx| {
                let jpeg = capture.await;
                let _ = view.update(cx, |view, cx| {
                    view.playback_return.capture.take();
                    if let Some(jpeg) = jpeg
                        && view.history.contains_visit(id)
                    {
                        PageSnapshotCache::attach_poster(key, revision, jpeg, cx);
                    }
                });
            }));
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
        let room = live.room_id();
        if let Some(snapshot) = live.snapshot() {
            PageSnapshotCache::new_snapshot(
                VisitKey::new(window, id),
                PageSnapshot::Live(Box::new(snapshot)),
                cx,
            );
        }
        self.history.archive(id, ArchivedRoute::Live(room));
    }

    pub(crate) fn schedule_history_activation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.history.current_visit_id();
        let generation = self.playback_return.generation;
        self.playback_return.resume = Some(cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = view.update_in(cx, |view, window, cx| {
                if view
                    .playback_return
                    .matches(generation, view.history.current_visit_id(), id)
                {
                    view.playback_return.resume.take();
                    if view.current_waits_for_history(cx) {
                        view.show_current(window, cx);
                    }
                }
            });
        }));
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
        let mut entry = PlaybackReturn::default();
        let initial = entry.generation;
        assert!(entry.matches(initial, 4, 4));
        assert!(!entry.matches(initial, 3, 4));
        entry.cancel();
        assert!(!entry.matches(initial, 4, 4));
        assert!(entry.matches(entry.generation, 4, 4));
    }
}
