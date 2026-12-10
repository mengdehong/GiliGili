use app_core::{RequestError, snapshots::SnapshotLookup};
use gpui_kit::Task;

use super::Read;

pub(crate) use app_core::snapshots::SnapshotLoad as LoadMode;

pub(crate) struct SnapshotRead<T> {
    pub(crate) read: Read<T>,
    refresh: Option<Task<()>>,
}

impl<T> Default for SnapshotRead<T> {
    fn default() -> Self {
        Self {
            read: Read::Idle,
            refresh: None,
        }
    }
}

impl<T> SnapshotRead<T> {
    pub(crate) fn ready(&self) -> Option<&T> {
        match &self.read {
            Read::Ready(value) => Some(value),
            _ => None,
        }
    }

    pub(crate) fn begin<V>(
        &mut self,
        mode: LoadMode,
        lookup: impl FnOnce() -> SnapshotLookup<V>,
        hydrate: impl FnOnce(V) -> T,
    ) -> (bool, bool) {
        if mode == LoadMode::Open
            && (self.refresh.is_some() || matches!(self.read, Read::Loading { .. }))
        {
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

    pub(crate) fn track(&mut self, task: Task<()>) -> bool {
        if self.ready().is_some() {
            self.refresh = Some(task);
            false
        } else {
            self.read = Read::Loading { _task: task };
            true
        }
    }
}

impl<T: PartialEq> SnapshotRead<T> {
    pub(crate) fn finish(&mut self, result: Result<T, RequestError>) -> bool {
        self.refresh = None;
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

#[cfg(test)]
pub(crate) mod tests {
    use std::{collections::HashMap, num::NonZeroU64, sync::Mutex, time::Duration};

    use app_core::snapshots::{
        SnapshotLookup, SnapshotPolicy, SnapshotScope, SnapshotStats, SnapshotStore, SnapshotWrite,
    };

    type Entries = HashMap<(SnapshotScope, String, u32), Vec<u8>>;

    #[derive(Default)]
    pub(crate) struct Snapshots {
        entries: Mutex<Entries>,
        stale: bool,
    }

    impl Snapshots {
        pub(crate) fn stale() -> Self {
            Self {
                stale: true,
                ..Self::default()
            }
        }
    }

    impl SnapshotStore for Snapshots {
        fn read(
            &self,
            scope: SnapshotScope,
            key: &str,
            schema: u32,
            _: SnapshotPolicy,
        ) -> SnapshotLookup<Vec<u8>> {
            match self
                .entries
                .lock()
                .unwrap()
                .get(&(scope, key.to_owned(), schema))
                .cloned()
            {
                Some(value) if self.stale => SnapshotLookup::Stale(value),
                Some(value) => SnapshotLookup::Fresh(value),
                None => SnapshotLookup::Miss,
            }
        }

        fn write(
            &self,
            scope: SnapshotScope,
            key: &str,
            schema: u32,
            bytes: &[u8],
            _: Duration,
        ) -> SnapshotWrite {
            let mut entries = self.entries.lock().unwrap();
            let entry = entries.entry((scope, key.to_owned(), schema)).or_default();
            if entry == bytes {
                SnapshotWrite::Unchanged
            } else {
                *entry = bytes.to_vec();
                SnapshotWrite::Updated
            }
        }

        fn remove_account(&self, _: NonZeroU64) {}
        fn clear(&self) {}
        fn stats(&self) -> SnapshotStats {
            SnapshotStats::default()
        }
        fn set_persist_enabled(&self, _: bool) {}
        fn revision(&self) -> u64 {
            0
        }
    }
}
