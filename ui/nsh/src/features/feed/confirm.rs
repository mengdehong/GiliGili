//! A short confirm opens the pinned card on release. A held confirm opens its
//! menu. A different key, window loss or a recycled card cancels both.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Confirm {
    pending: Stored<Option<(usize, Rc<Card>)>>,
    timer: Task,
}

impl Confirm {
    pub(super) fn new() -> Self {
        Self {
            pending: stored(None),
            timer: Task::new(),
        }
    }

    pub(super) fn cancel(self) {
        if self.pending.replace(None).is_some() {
            self.timer.cancel();
        }
    }

    pub(super) fn listen(self, b: Browser) {
        on_host_event("giligili.keyUp", move |e| match e.as_str() {
            Some("ok") => {
                if let Some(index) = self.take_current(b) {
                    b.show(index);
                }
                self.timer.cancel();
            }
            Some("cancel") => self.cancel(),
            _ => {}
        });
        effect(move || {
            if lifecycle() == Lifecycle::Background
                || b.search.get()
                || b.sheet.get().is_some()
                || b.detail.current.get().is_some()
                || b.gallery.visible()
                || !b.shell.keys.get()
            {
                self.cancel();
            }
        });
    }

    pub(super) fn down(self, b: Browser, i: usize) {
        let card = b.rows.with(|rows| rows.items.get(i).cloned());
        let Some(card) = card.filter(|c| {
            matches!(c.target, Target::Online(_)) && !b.history.editing.get_untracked()
        }) else {
            b.show(i);
            return;
        };
        if self.pending.with(|held| held.is_some()) {
            return;
        }
        self.pending.replace(Some((i, card)));
        self.timer.start(async move {
            timer(std::time::Duration::from_millis(480)).await;
            if let Some(index) = self.take_current(b) {
                b.options(index);
            }
        });
    }

    fn take_current(self, b: Browser) -> Option<usize> {
        let (i, pinned) = self.pending.replace(None)?;
        (b.focus.get_untracked() == Focus::Card(i)
            && b.shell.keys.get_untracked()
            && !b.search.get_untracked()
            && b.sheet.get_untracked().is_none()
            && b.detail.current.get_untracked().is_none()
            && untracked(lifecycle) != Lifecycle::Background
            && b.rows
                .with(|r| r.items.get(i).is_some_and(|card| Rc::ptr_eq(&pinned, card))))
        .then_some(i)
    }
}
