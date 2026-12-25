use nsh_core::prelude::{Stored, stored};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoadPhase {
    #[default]
    Idle,
    Loading,
    Failed,
}

impl LoadPhase {
    pub fn is_loading(self) -> bool {
        matches!(self, Self::Loading)
    }

    pub fn is_failed(self) -> bool {
        matches!(self, Self::Failed)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TailState<C> {
    #[default]
    Exhausted,
    Ready(C),
    Paused(C),
    LoadingMore(C),
    LoadMoreFailed {
        cursor: C,
        message: String,
    },
}

impl<C> TailState<C> {
    pub fn cursor(&self) -> Option<&C> {
        match self {
            Self::Exhausted => None,
            Self::Ready(cursor)
            | Self::Paused(cursor)
            | Self::LoadingMore(cursor)
            | Self::LoadMoreFailed { cursor, .. } => Some(cursor),
        }
    }

    pub fn cursor_mut(&mut self) -> Option<&mut C> {
        match self {
            Self::Exhausted => None,
            Self::Ready(cursor)
            | Self::Paused(cursor)
            | Self::LoadingMore(cursor)
            | Self::LoadMoreFailed { cursor, .. } => Some(cursor),
        }
    }

    pub fn has_more(&self) -> bool {
        self.cursor().is_some()
    }

    pub fn is_loading(&self) -> bool {
        matches!(self, Self::LoadingMore(_))
    }

    pub fn is_paused(&self) -> bool {
        matches!(self, Self::Paused(_))
    }

    pub fn error(&self) -> Option<&str> {
        match self {
            Self::LoadMoreFailed { message, .. } => Some(message.as_str()),
            Self::Exhausted | Self::Ready(_) | Self::Paused(_) | Self::LoadingMore(_) => None,
        }
    }

    pub fn is_failed(&self) -> bool {
        matches!(self, Self::LoadMoreFailed { .. })
    }

    pub fn begin_append(&mut self) -> Option<C>
    where
        C: Clone,
    {
        match std::mem::replace(self, Self::Exhausted) {
            Self::Exhausted => None,
            Self::LoadingMore(cursor) => {
                *self = Self::LoadingMore(cursor);
                None
            }
            Self::Ready(cursor) | Self::Paused(cursor) | Self::LoadMoreFailed { cursor, .. } => {
                *self = Self::LoadingMore(cursor.clone());
                Some(cursor)
            }
        }
    }

    pub fn finish_append(&mut self, next: Option<C>, paused: bool) {
        *self = match next {
            Some(cursor) if paused => Self::Paused(cursor),
            Some(cursor) => Self::Ready(cursor),
            None => Self::Exhausted,
        };
    }

    pub fn fail_append(&mut self, message: String) {
        if let Some(cursor) = match std::mem::replace(self, Self::Exhausted) {
            Self::Exhausted => None,
            Self::Ready(cursor)
            | Self::Paused(cursor)
            | Self::LoadingMore(cursor)
            | Self::LoadMoreFailed { cursor, .. } => Some(cursor),
        } {
            *self = Self::LoadMoreFailed { cursor, message };
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PageState<T, C> {
    #[default]
    Idle,
    LoadingInitial,
    Loaded {
        items: Vec<T>,
        tail: TailState<C>,
    },
    Refreshing {
        items: Vec<T>,
        tail: TailState<C>,
    },
    Failed {
        message: String,
        needs_sign_in: bool,
    },
}

impl<T, C> PageState<T, C> {
    pub fn is_loading(&self) -> bool {
        match self {
            Self::LoadingInitial | Self::Refreshing { .. } => true,
            Self::Loaded { tail, .. } => tail.is_loading(),
            Self::Idle | Self::Failed { .. } => false,
        }
    }

    pub fn is_refreshing(&self) -> bool {
        matches!(self, Self::Refreshing { .. })
    }

    pub fn is_paused(&self) -> bool {
        match self {
            Self::Loaded { tail, .. } | Self::Refreshing { tail, .. } => tail.is_paused(),
            Self::Idle | Self::LoadingInitial | Self::Failed { .. } => false,
        }
    }

    pub fn items(&self) -> &[T] {
        match self {
            Self::Loaded { items, .. } | Self::Refreshing { items, .. } => items,
            Self::Idle | Self::LoadingInitial | Self::Failed { .. } => &[],
        }
    }

    pub fn tail(&self) -> Option<&TailState<C>> {
        match self {
            Self::Loaded { tail, .. } | Self::Refreshing { tail, .. } => Some(tail),
            Self::Idle | Self::LoadingInitial | Self::Failed { .. } => None,
        }
    }

    pub fn error(&self) -> Option<&str> {
        match self {
            Self::Failed { message, .. } => Some(message.as_str()),
            Self::Loaded { tail, .. } => tail.error(),
            Self::Idle | Self::LoadingInitial | Self::Refreshing { .. } => None,
        }
    }

    pub fn needs_sign_in(&self) -> bool {
        match self {
            Self::Failed { needs_sign_in, .. } => *needs_sign_in,
            Self::Idle | Self::LoadingInitial | Self::Loaded { .. } | Self::Refreshing { .. } => {
                false
            }
        }
    }

    pub fn begin_refresh(&mut self) {
        match std::mem::replace(self, Self::LoadingInitial) {
            Self::Loaded { items, tail } | Self::Refreshing { items, tail }
                if !items.is_empty() =>
            {
                *self = Self::Refreshing { items, tail };
            }
            Self::Idle
            | Self::LoadingInitial
            | Self::Loaded { .. }
            | Self::Refreshing { .. }
            | Self::Failed { .. } => {
                *self = Self::LoadingInitial;
            }
        }
    }

    pub fn begin_append(&mut self) -> Option<C>
    where
        C: Clone,
    {
        match self {
            Self::Loaded { tail, .. } => tail.begin_append(),
            Self::Idle | Self::LoadingInitial | Self::Refreshing { .. } | Self::Failed { .. } => {
                None
            }
        }
    }

    pub fn complete_replace(&mut self, items: Vec<T>, next: Option<C>, paused: bool) {
        let mut tail = TailState::Exhausted;
        tail.finish_append(next, paused);
        *self = Self::Loaded { items, tail };
    }

    pub fn complete_append(&mut self, more: Vec<T>, next: Option<C>, paused: bool) {
        match self {
            Self::Loaded { items, tail } | Self::Refreshing { items, tail } => {
                items.extend(more);
                tail.finish_append(next, paused);
                let items = std::mem::take(items);
                let tail = std::mem::replace(tail, TailState::Exhausted);
                *self = Self::Loaded { items, tail };
            }
            Self::Idle | Self::LoadingInitial | Self::Failed { .. } => {
                self.complete_replace(more, next, paused);
            }
        }
    }

    pub fn fail(&mut self, message: String, needs_sign_in: bool) {
        if needs_sign_in {
            *self = Self::Failed {
                message,
                needs_sign_in: true,
            };
            return;
        }
        match self {
            Self::Loaded { tail, .. } if tail.is_loading() => tail.fail_append(message),
            Self::Refreshing { items, tail } => {
                let items = std::mem::take(items);
                let mut tail = std::mem::replace(tail, TailState::Exhausted);
                if tail.is_loading() {
                    tail.fail_append(message);
                    *self = Self::Loaded { items, tail };
                } else {
                    *self = Self::Failed {
                        message,
                        needs_sign_in: false,
                    };
                }
            }
            Self::Idle | Self::LoadingInitial | Self::Loaded { .. } | Self::Failed { .. } => {
                *self = Self::Failed {
                    message,
                    needs_sign_in: false,
                };
            }
        }
    }
}

#[derive(Clone, Copy)]
pub struct EpochGate {
    epoch: Stored<u64>,
}

impl EpochGate {
    pub fn new(initial: u64) -> Self {
        Self {
            epoch: stored(initial),
        }
    }

    pub fn current(self) -> u64 {
        self.epoch.get()
    }

    pub fn matches(self, observed: u64) -> bool {
        self.epoch.get() == observed
    }

    pub fn observe(self, next: u64) -> bool {
        self.epoch.replace(next) != next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_state_transitions_enforce_cursor_ownership_and_retry() {
        let mut tail: TailState<u32> = TailState::Exhausted;
        assert_eq!(tail.begin_append(), None);
        assert!(!tail.has_more());

        tail.finish_append(Some(2), true);
        assert!(tail.is_paused());
        assert_eq!(tail.cursor(), Some(&2));

        assert_eq!(tail.begin_append(), Some(2));
        assert!(tail.is_loading());
        assert_eq!(tail.begin_append(), None);

        tail.fail_append("network".into());
        assert!(tail.is_failed());
        assert_eq!(tail.error(), Some("network"));
        assert_eq!(tail.cursor(), Some(&2));

        assert_eq!(tail.begin_append(), Some(2));
        tail.finish_append(None, false);
        assert_eq!(tail, TailState::Exhausted);
        assert_eq!(tail.error(), None);
    }

    #[test]
    fn page_state_handles_initial_refresh_append_and_sign_in_failures() {
        let mut page: PageState<u32, u32> = PageState::Idle;
        assert!(!page.is_loading());
        assert_eq!(page.begin_append(), None);

        page.begin_refresh();
        assert_eq!(page, PageState::LoadingInitial);
        assert!(page.is_loading());

        page.complete_replace(vec![1, 2], Some(2), false);
        assert!(!page.is_loading());
        assert_eq!(page.items(), &[1, 2]);
        assert_eq!(page.tail(), Some(&TailState::Ready(2)));

        assert_eq!(page.begin_append(), Some(2));
        assert!(page.is_loading());
        page.fail("timeout".into(), false);
        assert_eq!(page.items(), &[1, 2]);
        assert_eq!(page.error(), Some("timeout"));

        assert_eq!(page.begin_append(), Some(2));
        page.complete_append(vec![3], None, false);
        assert_eq!(page.items(), &[1, 2, 3]);
        assert_eq!(page.tail(), Some(&TailState::Exhausted));

        page.begin_refresh();
        assert!(page.is_refreshing());
        assert_eq!(page.items(), &[1, 2, 3]);

        page.fail("sign in".into(), true);
        assert!(page.needs_sign_in());
        assert!(page.items().is_empty());
        assert_eq!(page.error(), Some("sign in"));
    }

    #[test]
    fn page_state_double_refresh_and_account_reset_never_wedge_or_swallow_reloads() {
        let mut page: PageState<u32, u32> = PageState::Idle;
        page.begin_refresh();
        assert!(page.is_loading());
        page.complete_replace(vec![10, 20], Some(2), false);
        assert_eq!(page.items(), &[10, 20]);

        page.begin_refresh();
        assert!(page.is_refreshing());
        page.begin_refresh();
        assert!(page.is_refreshing());
        page.complete_replace(vec![30, 40], None, false);
        assert!(!page.is_loading());
        assert!(!page.is_refreshing());
        assert_eq!(page.items(), &[30, 40]);

        for epoch in 1..=4u32 {
            page = PageState::Idle;
            page.begin_refresh();
            assert!(page.is_loading());
            page.complete_replace(vec![epoch], None, false);
            assert!(!page.is_loading());
            assert_eq!(page.items(), &[epoch]);
        }
    }
}
