pub use nsh_client::updates::*;

use std::{
    fs,
    path::{Path, PathBuf},
    thread,
};

use app_core::{
    Application,
    updates::{DownloadOutcome, Package},
};
use futures_channel::oneshot;
use tempfile::{Builder, NamedTempFile};

const PACKAGE_PREFIX: &str = "giligili-update-";
const PACKAGE_SUFFIX: &str = ".apk";

struct NativeStagedFile {
    file: NamedTempFile,
}

impl StagedFile for NativeStagedFile {
    fn path(&self) -> &Path {
        self.file.path()
    }
}

pub struct NativeUpdateInstaller;

impl UpdateInstaller for NativeUpdateInstaller {
    fn start_download(
        &self,
        app: Application,
        package: Package,
    ) -> Result<DownloadTransfer, String> {
        start_download(app, package)
    }
}

pub fn update_dir() -> Result<PathBuf, String> {
    let dir = storage::cache_dir()?.join("updates");
    fs::create_dir_all(&dir).map_err(|error| format!("无法准备更新目录。{error}"))?;
    Ok(dir)
}

fn cleanup_stale_packages(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.starts_with(PACKAGE_PREFIX) && name.ends_with(PACKAGE_SUFFIX) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn stage_in(dir: &Path) -> Result<NamedTempFile, String> {
    Builder::new()
        .prefix(PACKAGE_PREFIX)
        .suffix(PACKAGE_SUFFIX)
        .tempfile_in(dir)
        .map_err(|error| format!("无法准备更新安装包。{error}"))
}

pub(crate) fn start_download(
    app: Application,
    package: Package,
) -> Result<DownloadTransfer, String> {
    let dir = update_dir()?;
    cleanup_stale_packages(&dir);
    let cancel = CancelHandle::new();
    let worker_cancel = cancel.clone();
    let (progress_tx, progress_rx) = async_channel::bounded(1);
    let (result_tx, result_rx) = oneshot::channel();
    thread::Builder::new()
        .name("giligili-update-download".to_owned())
        .spawn(move || {
            let outcome = (|| {
                let mut file = stage_in(&dir)?;
                let result = app.updates().download_update(
                    &package,
                    file.as_file_mut(),
                    &dir,
                    &|| worker_cancel.is_cancelled() || progress_tx.is_closed(),
                    &mut |progress| {
                        let _ = progress_tx.force_send(progress);
                    },
                )?;
                match result {
                    DownloadOutcome::Verified => {
                        file.as_file()
                            .sync_all()
                            .map_err(|error| format!("无法保存安装包。{error}"))?;
                        Ok(Some(StagedPackage::new(NativeStagedFile { file })))
                    }
                    DownloadOutcome::Cancelled => Ok(None),
                }
            })();
            drop(progress_tx);
            let _ = result_tx.send(outcome);
        })
        .map_err(|error| format!("无法启动下载线程。{error}"))?;
    Ok(DownloadTransfer {
        cancel,
        progress: progress_rx,
        result: result_rx,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_removes_only_stale_apk_files_and_keeps_cache_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let stale = dir.path().join("giligili-update-old.apk");
        let lock = dir.path().join("download.lock");
        let parts = dir.path().join("parts");
        fs::write(&stale, b"old").unwrap();
        fs::write(&lock, b"").unwrap();
        fs::create_dir(&parts).unwrap();

        cleanup_stale_packages(dir.path());

        assert!(!stale.exists());
        assert!(lock.exists());
        assert!(parts.is_dir());
    }

    #[test]
    fn staged_package_is_removed_when_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let staged = StagedPackage::new(NativeStagedFile {
            file: stage_in(dir.path()).unwrap(),
        });
        let path = staged.path().to_path_buf();
        assert!(path.is_file());
        assert!(
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(
                    |name| name.starts_with(PACKAGE_PREFIX) && name.ends_with(PACKAGE_SUFFIX)
                )
        );
        drop(staged);
        assert!(!path.exists());
    }
}
