use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use app_core::{
    Application,
    updates::{DownloadProgress, Package},
};
use futures_channel::oneshot;

pub trait StagedFile: Send + Sync {
    fn path(&self) -> &Path;
}

pub struct StagedPackage(Arc<dyn StagedFile>);

impl StagedPackage {
    pub fn new(file: impl StagedFile + 'static) -> Self {
        Self(Arc::new(file))
    }

    pub fn path(&self) -> &Path {
        self.0.path()
    }
}

#[derive(Clone)]
pub struct CancelHandle(Arc<AtomicBool>);

impl CancelHandle {
    pub fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

impl Default for CancelHandle {
    fn default() -> Self {
        Self::new()
    }
}

pub struct DownloadTransfer {
    pub cancel: CancelHandle,
    pub progress: async_channel::Receiver<DownloadProgress>,
    pub result: oneshot::Receiver<Result<Option<StagedPackage>, String>>,
}

pub trait UpdateInstaller: Send + Sync {
    fn start_download(
        &self,
        app: Application,
        package: Package,
    ) -> Result<DownloadTransfer, String>;
}
