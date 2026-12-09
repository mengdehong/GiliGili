use std::{
    fs, io,
    path::{Path, PathBuf},
};

use app_core::backup::UninstallData;

use crate::{
    accounts::AccountStore, backup::CUSTOM_FONT_FILENAME, error_log, history::HistoryStore,
    paths::data_root, settings::settings_path,
};

pub fn size(data: UninstallData) -> io::Result<u64> {
    let mut bytes: u64 = 0;
    visit(data, |path| {
        let metadata = fs::symlink_metadata(path)?;
        if metadata.is_file() {
            bytes = bytes.saturating_add(metadata.len());
        }
        Ok(())
    })?;
    Ok(bytes)
}

pub fn clear(data: UninstallData) -> io::Result<()> {
    visit(data, |path| fs::remove_file(path))
}

fn paths(data: UninstallData, root: &Path, settings: PathBuf) -> Vec<PathBuf> {
    match data {
        UninstallData::CacheAndLogs => vec![root.join(error_log::FILENAME)],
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
            paths
        }
    }
}

fn visit(data: UninstallData, action: impl FnMut(&Path) -> io::Result<()>) -> io::Result<()> {
    let home = dirs::home_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "找不到用户主目录"))?;
    let canonical_home = home.canonicalize()?;
    let paths = paths(
        data,
        &data_root().map_err(io::Error::other)?,
        settings_path()?,
    );
    visit_paths(&home, &canonical_home, &paths, action)
}

fn visit_paths(
    home: &Path,
    canonical_home: &Path,
    paths: &[PathBuf],
    mut action: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let mut error = None;
    for path in paths {
        if let Err(err) = check_parent(path, home, canonical_home).and_then(|()| action(path))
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
        let settings = root.join("settings.json");
        fs::create_dir_all(root.join("offline"))?;
        fs::create_dir_all(&cache)?;
        fs::write(root.join("offline/video"), b"preserve")?;
        fs::write(root.join("offline.sqlite3"), b"preserve")?;
        fs::write(root.join(error_log::FILENAME), b"log")?;
        fs::write(cache.join("download"), b"preserve custom cache path")?;
        fs::write(&settings, b"settings")?;
        fs::write(root.join(AccountStore::FILENAME), b"account")?;
        let wal = root.join(format!("{}-wal", AccountStore::FILENAME));
        fs::write(&wal, b"wal")?;
        let caches = paths(UninstallData::CacheAndLogs, &root, settings.clone());
        let configuration = paths(UninstallData::Configuration, &root, settings.clone());
        let clear =
            |paths: &[PathBuf]| visit_paths(&home, &home, paths, |path| fs::remove_file(path));
        clear(&caches)?;
        assert!(!root.join(error_log::FILENAME).exists());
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
        let files = paths(UninstallData::Configuration, &root, settings.clone());
        assert!(visit_paths(&home, &home, &files, |path| fs::remove_file(path)).is_err());
        assert_eq!(fs::read(settings)?, b"keep");
        Ok(())
    }
}
