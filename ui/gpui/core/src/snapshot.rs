use std::num::NonZeroU32;

use app_core::{RequestError, pgc_browse::FollowChange, snapshots::SnapshotLookup};
use gpui_kit::{App, Global, Task};

use crate::services::application;

#[cfg(feature = "test-support")]
pub mod fixtures;

pub use app_core::snapshots::SnapshotLoad as LoadMode;

pub struct FollowSnapshotChanged {
    pub change: FollowChange,
    pub revision: u64,
}

impl Global for FollowSnapshotChanged {}

pub fn publish_follow_change(cx: &mut App, change: FollowChange, snapshot_revision: u64) {
    let api = application(cx);
    change.write_through(api.snapshots(), snapshot_revision);
    cx.set_global(FollowSnapshotChanged { change, revision: snapshot_revision });
}

#[derive(Default)]
enum Revalidate {
    #[default]
    Fresh,
    Retained,
    RefreshingFresh {
        _task: Task<()>,
    },
    RefreshingRetained {
        _task: Task<()>,
    },
}

pub struct SnapshotRead<T> {
    pub read: Read<T>,
    revalidate: Revalidate,
}

impl<T> Default for SnapshotRead<T> {
    fn default() -> Self {
        Self { read: Read::Idle, revalidate: Revalidate::Fresh }
    }
}

impl<T> SnapshotRead<T> {
    pub fn loading(&self) -> bool {
        match (&self.read, &self.revalidate) {
            (Read::Loading { .. }, _)
            | (_, Revalidate::RefreshingFresh { .. } | Revalidate::RefreshingRetained { .. }) => true,
            (
                Read::Idle | Read::Ready(_) | Read::Failed(_),
                Revalidate::Fresh | Revalidate::Retained,
            ) => false,
        }
    }

    pub fn ready(&self) -> Option<&T> {
        match &self.read {
            Read::Ready(value) => Some(value),
            Read::Idle | Read::Loading { .. } | Read::Failed(_) => None,
        }
    }

    pub fn begin<V>(
        &mut self,
        mode: LoadMode,
        lookup: impl FnOnce() -> SnapshotLookup<V>,
        hydrate: impl FnOnce(V) -> T,
    ) -> (bool, bool) {
        let retained_ready = mode == LoadMode::Open
            && matches!(self.revalidate, Revalidate::Retained)
            && self.ready().is_some();
        if self.loading() || retained_ready {
            return (false, false);
        }
        let (value, fetch) = mode.plan(lookup);
        let cached = value.filter(|_| self.ready().is_none());
        let hydrated = cached.is_some();
        if let Some(value) = cached {
            self.read = Read::Ready(hydrate(value));
        }
        (hydrated, fetch)
    }

    pub fn retain_until_refresh(&mut self) {
        self.cancel();
        self.revalidate = if self.ready().is_some() {
            Revalidate::Retained
        } else {
            Revalidate::Fresh
        };
    }

    pub fn cancel(&mut self) {
        self.revalidate = match std::mem::take(&mut self.revalidate) {
            Revalidate::Fresh | Revalidate::RefreshingFresh { .. } => Revalidate::Fresh,
            Revalidate::Retained | Revalidate::RefreshingRetained { .. } => Revalidate::Retained,
        };
        if matches!(self.read, Read::Loading { .. }) {
            self.read = Read::Idle;
        }
    }

    pub fn track(&mut self, task: Task<()>) -> bool {
        if self.ready().is_some() {
            self.revalidate = match std::mem::take(&mut self.revalidate) {
                Revalidate::Fresh | Revalidate::RefreshingFresh { .. } => {
                    Revalidate::RefreshingFresh { _task: task }
                }
                Revalidate::Retained | Revalidate::RefreshingRetained { .. } => {
                    Revalidate::RefreshingRetained { _task: task }
                }
            };
            false
        } else {
            self.revalidate = Revalidate::Fresh;
            self.read = Read::Loading { _task: task };
            true
        }
    }
}

impl<T: PartialEq> SnapshotRead<T> {
    pub fn finish(&mut self, result: Result<T, RequestError>) -> bool {
        self.revalidate = match (std::mem::take(&mut self.revalidate), result.is_ok()) {
            (_, true) => Revalidate::Fresh,
            (Revalidate::Fresh | Revalidate::RefreshingFresh { .. }, false) => Revalidate::Fresh,
            (Revalidate::Retained | Revalidate::RefreshingRetained { .. }, false) => {
                Revalidate::Retained
            }
        };
        match result {
            Ok(value) if self.ready() == Some(&value) => false,
            Err(_) if self.ready().is_some() => false,
            result => {
                self.read = result.into();
                true
            }
        }
    }
}

pub enum Load<T> {
    Loading,
    Ready(T),
    Failed(RequestError),
}

impl<T> From<Result<T, RequestError>> for Load<T> {
    fn from(result: Result<T, RequestError>) -> Self {
        match result {
            Ok(value) => Self::Ready(value),
            Err(error) => Self::Failed(error),
        }
    }
}

#[derive(Default)]
pub enum Read<T> {
    #[default]
    Idle,
    Loading {
        _task: Task<()>,
    },
    Ready(T),
    Failed(RequestError),
}

impl<T> From<Result<T, RequestError>> for Read<T> {
    fn from(result: Result<T, RequestError>) -> Self {
        match result {
            Ok(value) => Self::Ready(value),
            Err(error) => Self::Failed(error),
        }
    }
}

pub enum AppendPage {
    Available(NonZeroU32),
    Loading { page: NonZeroU32, _task: Task<()> },
    Failed { page: NonZeroU32, error: RequestError },
    LoginRequired,
    Finished,
}

impl Default for AppendPage {
    fn default() -> Self {
        Self::Available(NonZeroU32::MIN)
    }
}

impl AppendPage {
    pub fn cancel(&mut self) {
        if let Self::Loading { page, .. } = self {
            *self = Self::Available(*page);
        }
    }

    pub fn available(&self) -> Option<NonZeroU32> {
        match self {
            Self::Available(page) => Some(*page),
            Self::Loading { .. } | Self::Failed { .. } | Self::LoginRequired | Self::Finished => None,
        }
    }

    pub fn page_to_load(&self) -> Option<NonZeroU32> {
        match self {
            Self::Available(page) | Self::Failed { page, .. } => Some(*page),
            Self::Loading { .. } | Self::LoginRequired | Self::Finished => None,
        }
    }

    pub fn after(page: NonZeroU32, has_next: bool) -> Self {
        page.checked_add(1)
            .filter(|_| has_next)
            .map_or(Self::Finished, Self::Available)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retained_snapshot_survives_failed_refresh_and_clears_on_success() {
        let mut snapshot = SnapshotRead::<u32>::default();
        assert!(snapshot.finish(Ok(1)));
        snapshot.retain_until_refresh();

        assert_eq!(
            snapshot.begin(LoadMode::Open, || SnapshotLookup::Miss, |v: u32| v),
            (false, false)
        );

        assert_eq!(
            snapshot.begin(LoadMode::Refresh, || SnapshotLookup::Miss, |v: u32| v),
            (false, true)
        );
        assert!(!snapshot.track(Task::ready(())));
        assert!(snapshot.loading());

        assert!(!snapshot.finish(Err(RequestError::Unavailable("offline".into()))));
        assert!(!snapshot.loading());
        assert_eq!(snapshot.ready(), Some(&1));
        assert_eq!(
            snapshot.begin(LoadMode::Open, || SnapshotLookup::Miss, |v: u32| v),
            (false, false)
        );

        assert!(!snapshot.track(Task::ready(())));
        assert!(snapshot.finish(Ok(2)));
        assert_eq!(snapshot.ready(), Some(&2));
        assert_eq!(
            snapshot.begin(LoadMode::Open, || SnapshotLookup::Miss, |v: u32| v),
            (false, true)
        );
    }

    #[test]
    fn snapshot_read_account_switches_and_rapid_double_refresh_never_wedge_or_swallow_loads() {
        let mut snapshot = SnapshotRead::<u32>::default();

        assert_eq!(
            snapshot.begin(LoadMode::Open, || SnapshotLookup::Miss, |v: u32| v),
            (false, true)
        );
        assert!(snapshot.track(Task::ready(())));
        assert!(snapshot.loading());
        assert_eq!(
            snapshot.begin(LoadMode::Refresh, || SnapshotLookup::Miss, |v: u32| v),
            (false, false)
        );

        snapshot = SnapshotRead::default();
        assert!(!snapshot.loading());
        assert_eq!(
            snapshot.begin(LoadMode::Open, || SnapshotLookup::Miss, |v: u32| v),
            (false, true)
        );
        assert!(snapshot.track(Task::ready(())));
        assert!(snapshot.finish(Ok(200)));
        assert!(!snapshot.loading());
        assert_eq!(snapshot.ready(), Some(&200));

        snapshot.cancel();
        assert_eq!(
            snapshot.begin(LoadMode::Refresh, || SnapshotLookup::Miss, |v: u32| v),
            (false, true)
        );
        assert!(!snapshot.track(Task::ready(())));
        assert!(snapshot.loading());
        snapshot.cancel();
        assert!(!snapshot.loading());
        assert_eq!(
            snapshot.begin(LoadMode::Refresh, || SnapshotLookup::Miss, |v: u32| v),
            (false, true)
        );
        assert!(!snapshot.track(Task::ready(())));
        assert!(snapshot.finish(Ok(201)));
        assert!(!snapshot.loading());
        assert_eq!(snapshot.ready(), Some(&201));

        for expected in [300u32, 100u32, 0u32, 300u32] {
            snapshot = SnapshotRead::default();
            assert_eq!(
                snapshot.begin(LoadMode::Open, || SnapshotLookup::Miss, |v: u32| v),
                (false, true)
            );
            assert!(snapshot.track(Task::ready(())));
            assert!(snapshot.finish(Ok(expected)));
            assert!(!snapshot.loading());
            assert_eq!(snapshot.ready(), Some(&expected));
        }
    }
}
