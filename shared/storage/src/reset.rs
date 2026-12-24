use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use tempfile::NamedTempFile;

use crate::paths::{config_dir, data_root, http_cache_dir};
use crate::{cache, snapshots};

use crate::offline::{Queue, default_path};

pub fn schedule() -> io::Result<()> {
    let marker = marker(&config_dir()?);
    let parent = marker.parent().ok_or_else(|| io::Error::other("找不到重置标记目录"))?;
    fs::create_dir_all(parent)?;
    let file = NamedTempFile::new_in(parent)?;
    file.as_file().sync_all()?;
    file.persist(marker).map_err(|error| error.error)?;
    Ok(())
}

pub fn run_pending() -> Result<bool, String> {
    let config = config_dir().map_err(|error| error.to_string())?;
    let marker = marker(&config);
    match File::open(&marker) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.to_string()),
        Ok(_) => {}
    }

    let result = data_root().and_then(|data| purge(&config, &data, &http_cache_dir()?));
    fs::remove_file(marker).map_err(|error| format!("无法清除重置标记。{error}"))?;
    result.map(|()| true)
}

fn marker(config: &Path) -> PathBuf {
    config.with_file_name("giligili-reset-pending")
}

fn purge(config: &Path, data: &Path, http_cache: &Path) -> Result<(), String> {
    let cache_directory = http_cache.parent().ok_or("HTTP 缓存路径没有父目录。")?;
    let mut failures = Vec::new();
    if let Err(error) = snapshots::remove_files(cache_directory) {
        failures.push(format!("页面快照清理失败。{error}"));
    }
    if let Err(error) = cache::remove_directory(http_cache) {
        failures.push(format!("HTTP 缓存清理失败。{error}"));
    }
    if data.try_exists().map_err(|error| error.to_string())? {
        let downloads = Queue::reset_downloads(data)?;
        let default_download_path = default_path(data);
        if let Some(error) = &downloads.error {
            failures.push(format!("离线下载清理失败，已保留下载索引。{error}"));
        }
        match clear_local_data(data, |entry| {
            downloads.keeps(&entry.file_name())
                || http_cache.starts_with(entry.path())
                || downloads.error.is_some() && entry.path() == default_download_path
        }) {
            Ok(()) => {}
            Err(error) => failures.push(format!("应用数据清理失败。{error}")),
        }
    }
    if config != data
        && let Err(error) = remove_tree(config)
    {
        failures.push(format!("应用配置清理失败。{error}"));
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

fn clear_local_data(data: &Path, keep: impl Fn(&fs::DirEntry) -> bool) -> io::Result<()> {
    let mut failure = None;
    for entry in fs::read_dir(data)? {
        let result = entry.and_then(|entry| {
            if keep(&entry) {
                return Ok(());
            }
            if entry.file_type()?.is_dir() {
                remove_tree(&entry.path())
            } else {
                fs::remove_file(entry.path())
            }
        });
        if let Err(error) = result
            && error.kind() != io::ErrorKind::NotFound
        {
            failure.get_or_insert(error);
        }
    }
    failure.map_or(Ok(()), Err)
}

fn remove_tree(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_removes_http_and_page_caches_without_removing_download_siblings() {
        let directory = tempfile::tempdir().unwrap();
        let config = directory.path().join("config");
        let data = directory.path().join("data");
        let cache = directory.path().join("cache");
        for cache in [cache, data.join("cache")] {
            let http = cache.join("http-cache");
            fs::create_dir_all(&config).unwrap();
            fs::create_dir_all(http.join("blobs/ab")).unwrap();
            fs::write(http.join("blobs/ab/image"), b"image").unwrap();
            fs::write(cache.join("download"), b"keep").unwrap();
            let snapshots = snapshots::files(&cache);
            for file in &snapshots {
                fs::write(file, b"snapshot").unwrap();
            }
            purge(&config, &data, &http).unwrap();
            assert!(!http.exists());
            assert!(snapshots.iter().all(|file| !file.exists()));
            assert!(!config.exists());
            assert_eq!(fs::read(cache.join("download")).unwrap(), b"keep");
        }
    }
}
