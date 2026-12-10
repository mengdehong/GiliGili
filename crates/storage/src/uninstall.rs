use std::{
    fs, io,
    path::{Path, PathBuf},
};

use app_core::backup::UninstallData;

use crate::{
    accounts::AccountStore,
    backup::CUSTOM_FONT_FILENAME,
    cache, error_log,
    history::HistoryStore,
    paths::{data_root, http_cache_dir},
    settings::settings_path,
    snapshots,
};

pub fn size(data: UninstallData) -> io::Result<u64> {
    let mut bytes: u64 = 0;
    visit(data, |target| {
        bytes = bytes.saturating_add(target.size()?);
        Ok(())
    })?;
    Ok(bytes)
}

pub fn clear(data: UninstallData) -> io::Result<()> {
    visit(data, Target::remove)
}

enum Target {
    File(PathBuf),
    HttpCache(PathBuf),
}

impl Target {
    fn path(&self) -> &Path {
        match self {
            Self::File(path) | Self::HttpCache(path) => path,
        }
    }

    fn size(&self) -> io::Result<u64> {
        match self {
            Self::File(path) => {
                let metadata = fs::symlink_metadata(path)?;
                Ok(if metadata.is_file() {
                    metadata.len()
                } else {
                    0
                })
            }
            Self::HttpCache(path) => cache::directory_size(path),
        }
    }

    fn remove(&self) -> io::Result<()> {
        match self {
            Self::File(path) => fs::remove_file(path),
            Self::HttpCache(path) => cache::remove_directory(path),
        }
    }
}

fn paths(data: UninstallData, root: &Path, settings: PathBuf, cache: PathBuf) -> Vec<Target> {
    match data {
        UninstallData::CacheAndLogs => snapshots::files(cache.parent().expect("HTTP cache parent"))
            .into_iter()
            .map(Target::File)
            .chain([
                Target::File(root.join(error_log::FILENAME)),
                Target::HttpCache(cache),
            ])
            .collect(),
        UninstallData::Configuration => {
            let mut paths = vec![settings, root.join(CUSTOM_FONT_FILENAME)];
            paths.extend(
                [AccountStore::FILENAME, HistoryStore::FILENAME]
                    .into_iter()
                    .flat_map(|name| {
                        ["", "-wal", "-shm", "-journal"]
                            .map(move |suffix| root.join(format!("{name}{suffix}")))
                    }),
            );
            paths.into_iter().map(Target::File).collect()
        }
    }
}

fn visit(data: UninstallData, action: impl FnMut(&Target) -> io::Result<()>) -> io::Result<()> {
    let home = dirs::home_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "找不到用户主目录"))?;
    let canonical_home = home.canonicalize()?;
    let paths = paths(
        data,
        &data_root().map_err(io::Error::other)?,
        settings_path()?,
        http_cache_dir().map_err(io::Error::other)?,
    );
    visit_paths(&home, &canonical_home, &paths, action)
}

fn visit_paths(
    home: &Path,
    canonical_home: &Path,
    paths: &[Target],
    mut action: impl FnMut(&Target) -> io::Result<()>,
) -> io::Result<()> {
    let mut error = None;
    for target in paths {
        if let Err(err) =
            check_parent(target.path(), home, canonical_home).and_then(|()| action(target))
            && err.kind() != io::ErrorKind::NotFound
        {
            error.get_or_insert(err);
        }
    }
    error.map_or(Ok(()), Err)
}

fn check_parent(path: &Path, home: &Path, canonical_home: &Path) -> io::Result<()> {
    let error = || io::Error::other("应用数据目录已被重定向，已跳过");
    let parent = path.parent().ok_or_else(error)?;
    let relative = parent.strip_prefix(home).map_err(|_| error())?;
    if parent.canonicalize()? != canonical_home.join(relative) {
        return Err(error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_separates_data_and_preserves_downloads() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let home = home.path().canonicalize()?;
        let root = home.join("support");
        let cache = home.join("Library/Caches/giligili");
        let http = cache.join("http-cache");
        let settings = root.join("settings.json");
        fs::create_dir_all(root.join("offline"))?;
        fs::create_dir_all(&cache)?;
        fs::create_dir_all(http.join("blobs/ab"))?;
        fs::write(http.join("index.sqlite3"), b"index")?;
        fs::write(http.join("blobs/ab/image"), b"picture")?;
        fs::write(root.join("offline/video"), b"preserve")?;
        fs::write(root.join("offline.sqlite3"), b"preserve")?;
        fs::write(root.join(error_log::FILENAME), b"log")?;
        fs::write(cache.join("download"), b"preserve custom cache path")?;
        let snapshots = snapshots::files(&cache);
        for file in &snapshots {
            fs::write(file, b"page")?;
        }
        fs::write(&settings, b"settings")?;
        fs::write(root.join(AccountStore::FILENAME), b"account")?;
        let wal = root.join(format!("{}-wal", AccountStore::FILENAME));
        fs::write(&wal, b"wal")?;
        let caches = paths(
            UninstallData::CacheAndLogs,
            &root,
            settings.clone(),
            http.clone(),
        );
        let configuration = paths(
            UninstallData::Configuration,
            &root,
            settings.clone(),
            http.clone(),
        );
        let clear = |paths: &[Target]| visit_paths(&home, &home, paths, Target::remove);
        let mut bytes = 0;
        visit_paths(&home, &home, &caches, |target| {
            bytes += target.size()?;
            Ok(())
        })?;
        assert_eq!(bytes, 31);
        clear(&caches)?;
        assert!(!root.join(error_log::FILENAME).exists());
        assert!(!http.exists());
        assert!(snapshots.iter().all(|file| !file.exists()));
        assert!(settings.exists());
        assert!(root.join(AccountStore::FILENAME).exists());
        clear(&configuration)?;
        clear(&configuration)?;
        assert!(!settings.exists());
        assert!(!root.join(AccountStore::FILENAME).exists());
        assert!(!wal.exists());
        assert!(root.join("offline/video").exists());
        assert!(root.join("offline.sqlite3").exists());
        assert!(cache.join("download").exists());
        let legacy = http.join("blobs/ab/giligili-cache");
        fs::create_dir_all(&legacy)?;
        fs::write(legacy.join("video"), b"preserve nested custom download")?;
        fs::write(http.join("blobs/ab/image"), b"picture")?;
        clear(&caches)?;
        assert!(!http.join("blobs/ab/image").exists());
        assert!(legacy.join("video").exists());
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn cleanup_skips_redirected_data_directory() -> io::Result<()> {
        use std::os::unix::fs::symlink;

        let home = tempfile::tempdir()?;
        let home = home.path().canonicalize()?;
        let other = tempfile::tempdir()?;
        let root = home.join("support");
        symlink(other.path(), &root)?;
        let settings = root.join("settings.json");
        fs::write(&settings, b"keep")?;
        let files = paths(
            UninstallData::Configuration,
            &root,
            settings.clone(),
            home.join("http-cache"),
        );
        assert!(visit_paths(&home, &home, &files, Target::remove).is_err());
        assert_eq!(fs::read(settings)?, b"keep");
        Ok(())
    }
}
