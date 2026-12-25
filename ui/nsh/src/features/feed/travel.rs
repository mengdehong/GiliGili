use super::*;

fn push(stack: &mut VecDeque<Origin>, entry: Origin) {
    stack.push_front(entry);
    stack.truncate(24);
    let mut remaining = MAX_CARDS;
    for (i, page) in stack.iter_mut().enumerate() {
        let count = page.grid.rows.items.len();
        if i >= 3 || count > remaining {
            page.grid.rows = Rows::default();
            page.video = None;
        } else {
            remaining -= count;
        }
    }
}

impl Browser {
    pub(super) fn remember_visit(self, old: Browse, video: Option<detail::ReturnPath>) {
        let entry = Origin {
            grid: self.capture(old),
            video: video.or_else(|| self.departed.replace(None)),
        };
        self.forward.with(VecDeque::clear);
        self.previous.with(|stack| push(stack, entry));
    }
    pub(super) fn can_travel(self, forward: bool) -> bool {
        self.route.get();
        self.shell.identity_epoch.get();
        self.chrome.get();
        let stack = if forward { self.forward } else { self.previous };
        stack.with(|s| !s.is_empty())
    }
    pub(super) fn travel(self, forward: bool) -> bool {
        self.travel_with(forward, None)
    }

    pub(super) fn travel_with(self, forward: bool, video: Option<detail::ReturnPath>) -> bool {
        let (from, to) = if forward {
            (self.forward, self.previous)
        } else {
            (self.previous, self.forward)
        };
        let Some(entry) = from.with(VecDeque::pop_front) else {
            return false;
        };
        if self.shell.family == UiFamily::LargeScreen {
            let current = self.capture(self.route.get_untracked());
            to.with(|stack| {
                push(
                    stack,
                    Origin {
                        grid: current,
                        video: video.or_else(|| self.departed.replace(None)),
                    },
                )
            });
        }
        self.reset();
        let route = &entry.grid.route;
        self.route.set(route.clone());
        self.tabs.with(|tabs| tabs.enter(route, self.shell.family));
        if entry.grid.rows.items.is_empty() {
            self.fetch(Load::Open);
        } else {
            self.load_header(route, false);
            self.recall(entry.grid);
        }
        if let Some(path) = entry.video {
            self.detail.restore(path);
        }
        true
    }
}
