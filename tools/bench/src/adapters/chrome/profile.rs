use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

const DEFAULT: &str = "Default";
const LOCAL_STATE: &str = "Local State";
const PREFERENCES: &str = "Preferences";
const STORAGE: &[&str] = &["Local Storage", "Session Storage", "IndexedDB"];

pub struct Source {
    root: PathBuf,
    name: String,
}

impl Source {
    pub fn resolve(reuse: bool, path: Option<&Path>, name: Option<&str>) -> Result<Option<Self>> {
        let path = if reuse {
            std::env::home_dir()
                .context("cannot locate Chrome user data")?
                .join("Library/Application Support/Google/Chrome")
        } else if let Some(path) = path {
            path.to_owned()
        } else {
            return Ok(None);
        };
        let path = path
            .canonicalize()
            .map_err(|_| anyhow::anyhow!("cannot resolve Chrome profile source"))?;
        let (root, name) = if !reuse && regular(&path.join(PREFERENCES))?.is_some() {
            ensure!(
                name.is_none(),
                "--chrome-profile-name selects a child of a user-data directory, not a profile directory"
            );
            let parent = path.parent().context("Chrome profile has no parent directory")?;
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .context("invalid Chrome profile name")?;
            (parent.to_owned(), name.to_owned())
        } else {
            (path, name.unwrap_or(DEFAULT).to_owned())
        };
        ensure!(valid_name(&name), "invalid Chrome profile directory name");
        let profile = root.join(&name);
        ensure!(
            directory(&profile)? && regular(&profile.join(PREFERENCES))?.is_some(),
            "Chrome profile directory is missing Preferences"
        );
        Ok(Some(Self { root, name }))
    }

    fn copy_into(&self, destination: &Path) -> Result<()> {
        copy_optional(&self.root.join(LOCAL_STATE), &destination.join(LOCAL_STATE))?;
        let from = self.root.join(&self.name);
        let to = destination.join(&self.name);
        fs::create_dir(&to)?;
        copy_optional(&from.join(PREFERENCES), &to.join(PREFERENCES))?;
        copy_cookie_store(&from, &to)?;
        if directory(&from.join("Network"))? {
            fs::create_dir(to.join("Network"))?;
            copy_cookie_store(&from.join("Network"), &to.join("Network"))?;
        }
        for name in STORAGE {
            let source = from.join(name);
            if directory(&source)? {
                copy_storage(&source, &to.join(name), *name == "IndexedDB")?;
            }
        }
        Ok(())
    }
}

fn valid_name(name: &str) -> bool {
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(component)) if component == name)
        && components.next().is_none()
        && !name.starts_with('.')
        && !name.contains(['\\', '\0'])
}

pub struct Profile {
    storage: Storage,
    name: String,
}

enum Storage {
    Fresh(TempDir),
    Sealed(Sealed),
}

impl Profile {
    pub fn new(directory: &Path, source: Option<&Source>) -> Result<Self> {
        if let Some(source) = source {
            let storage = Sealed::new(directory)?;
            source
                .copy_into(storage.path())
                .map_err(|_| anyhow::anyhow!("cannot copy a consistent Chrome login snapshot"))?;
            Ok(Self {
                storage: Storage::Sealed(storage),
                name: source.name.clone(),
            })
        } else {
            let dir = tempfile::Builder::new()
                .prefix("chrome-profile-")
                .tempdir_in(directory)?;
            Ok(Self { storage: Storage::Fresh(dir), name: DEFAULT.into() })
        }
    }

    pub fn path(&self) -> &Path {
        match &self.storage {
            Storage::Fresh(dir) => dir.path(),
            Storage::Sealed(volume) => volume.path(),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn close(self) -> Result<()> {
        match self.storage {
            Storage::Fresh(dir) => dir.close().context("remove temporary Chrome profile"),
            Storage::Sealed(volume) => volume.close(),
        }
    }
}

struct Sealed {
    dir: Option<TempDir>,
    profile: Option<TempDir>,
    mount: PathBuf,
    mounted: bool,
}

impl Sealed {
    fn new(directory: &Path) -> Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix("chrome-profile-")
            .tempdir_in(directory)?;
        let mount = dir.path().join("volume");
        let image = dir.path().join("login.sparseimage");
        fs::create_dir(&mount)?;
        let mut storage = Self {
            dir: Some(dir),
            profile: None,
            mount,
            mounted: false,
        };
        let mut random = [0u8; 32];
        ensure!(
            unsafe { libc::getentropy(random.as_mut_ptr().cast(), random.len()) } == 0,
            "cannot generate temporary Chrome profile encryption key"
        );
        let mut key = [0u8; 65];
        for (i, byte) in random.into_iter().enumerate() {
            const HEX: &[u8] = b"0123456789abcdef";
            key[i * 2] = HEX[usize::from(byte >> 4)];
            key[i * 2 + 1] = HEX[usize::from(byte & 15)];
        }
        image_command(
            Command::new("/usr/bin/hdiutil")
                .args([
                    "create",
                    "-quiet",
                    "-type",
                    "SPARSE",
                    "-size",
                    "1024m",
                    "-fs",
                    "HFS+",
                    "-volname",
                    "GiliGiliBench",
                    "-encryption",
                    "AES-256",
                    "-stdinpass",
                ])
                .arg(&image),
            Some(&key),
        )
        .context("create encrypted temporary Chrome profile")?;
        let parent_device = fs::metadata(&storage.mount)?.dev();
        let attached = image_command(
            Command::new("/usr/bin/hdiutil")
                .args([
                    "attach",
                    "-quiet",
                    "-nobrowse",
                    "-noautoopen",
                    "-stdinpass",
                    "-mountpoint",
                ])
                .arg(&storage.mount)
                .arg(&image),
            Some(&key),
        );
        storage.mounted =
            fs::metadata(&storage.mount).is_ok_and(|metadata| metadata.dev() != parent_device);
        attached.context("attach encrypted temporary Chrome profile")?;
        ensure!(storage.mounted, "encrypted Chrome profile volume is not mounted");
        File::create(storage.mount.join(".metadata_never_index"))?;
        storage.profile = Some(
            tempfile::Builder::new()
                .prefix("user-data-")
                .tempdir_in(&storage.mount)?,
        );
        Ok(storage)
    }

    fn path(&self) -> &Path {
        self.profile.as_ref().map_or(self.mount.as_path(), TempDir::path)
    }

    fn detach(&mut self) -> Result<()> {
        if self.mounted {
            let mut command = Command::new("/usr/bin/hdiutil");
            command.args(["detach", "-quiet"]).arg(&self.mount);
            if image_command(&mut command, None).is_err() {
                command.arg("-force");
                image_command(&mut command, None)
                    .context("detach encrypted temporary Chrome profile")?;
            }
            self.mounted = false;
        }
        Ok(())
    }

    fn close(mut self) -> Result<()> {
        drop(self.profile.take());
        self.detach()?;
        if let Some(dir) = self.dir.take() {
            dir.close().context("remove encrypted temporary Chrome profile")?;
        }
        Ok(())
    }
}

impl Drop for Sealed {
    fn drop(&mut self) {
        drop(self.profile.take());
        if self.detach().is_err()
            && let Some(dir) = self.dir.take()
        {
            let _ = fs::remove_file(dir.path().join("login.sparseimage"));
            let _ = dir.keep();
        }
    }
}

fn image_command(command: &mut Command, input: Option<&[u8]>) -> Result<()> {
    let mut child = command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    if let Some(input) = input {
        let sent = child
            .stdin
            .take()
            .context("missing private disk-image input")?
            .write_all(input);
        if let Err(error) = sent {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error.into());
        }
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "private disk-image operation failed ({status})");
            return Ok(());
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("private disk-image operation timed out");
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn metadata(path: &Path) -> io::Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn regular(path: &Path) -> io::Result<Option<Metadata>> {
    Ok(metadata(path)?.filter(Metadata::is_file))
}

fn directory(path: &Path) -> io::Result<bool> {
    Ok(metadata(path)?.is_some_and(|metadata| metadata.is_dir()))
}

fn copy_optional(from: &Path, to: &Path) -> io::Result<()> {
    if regular(from)?.is_none() {
        return Ok(());
    }
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(from)?;
    if file.metadata()?.is_file() {
        let mut contents = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(to)?;
        io::copy(&mut file, &mut contents)?;
    }
    Ok(())
}

fn copy_cookie_store(source: &Path, target: &Path) -> Result<()> {
    const FILES: [&str; 3] = ["Cookies", "Cookies-wal", "Cookies-journal"];
    let signature = || -> io::Result<Vec<_>> {
        FILES
            .iter()
            .map(|name| {
                Ok(regular(&source.join(name))?
                    .map(|m| (m.ino(), m.size(), m.mtime(), m.mtime_nsec(), m.ctime_nsec())))
            })
            .collect()
    };
    for _ in 0..3 {
        let before = signature()?;
        let copied = FILES
            .iter()
            .try_for_each(|name| copy_optional(&source.join(name), &target.join(name)));
        if copied.is_ok() && before == signature()? {
            return Ok(());
        }
        for name in FILES {
            let _ = fs::remove_file(target.join(name));
        }
    }
    anyhow::bail!("Chrome cookie database was changing during the copy")
}

fn copy_storage(source: &Path, target: &Path, restrict_origins: bool) -> io::Result<()> {
    fs::create_dir(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let name = entry.file_name();
        let name_text = name.to_string_lossy();
        if name_text.starts_with("Singleton")
            || matches!(
                name_text.as_ref(),
                "LOCK" | "LOG" | "LOG.old" | "Cache" | "Code Cache" | "GPUCache" | "GrShaderCache"
            )
        {
            continue;
        }
        if restrict_origins
            && !matches!(
                name_text.as_ref(),
                "https_www.bilibili.com_0.indexeddb.leveldb"
                    | "https_www.bilibili.com_0.indexeddb.blob"
                    | "https_bilibili.com_0.indexeddb.leveldb"
                    | "https_bilibili.com_0.indexeddb.blob"
            )
        {
            continue;
        }
        let target = target.join(name);
        if entry.file_type()?.is_dir() {
            copy_storage(&entry.path(), &target, false)?;
        } else if let Err(error) = copy_optional(&entry.path(), &target)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn only_copies_selected_profile_state_opaquely() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let from = tmp.path().join("Profile 2");
        let destination = tmp.path().join("out");
        fs::create_dir_all(from.join("Local Storage/leveldb"))?;
        fs::create_dir_all(from.join("IndexedDB/https_www.bilibili.com_0.indexeddb.leveldb"))?;
        fs::create_dir_all(from.join("IndexedDB/https_example.org_0.indexeddb.leveldb"))?;
        fs::create_dir(&destination)?;
        for name in [
            "Preferences",
            "Cookies",
            "Cookies-wal",
            "Login Data",
            "History",
            "SingletonLock",
            "Local Storage/leveldb/LOCK",
            "Local Storage/leveldb/0001.ldb",
        ] {
            fs::write(from.join(name), b"fixture")?;
        }
        fs::write(tmp.path().join(LOCAL_STATE), b"opaque local state")?;
        symlink(from.join("History"), from.join("Local Storage/secret-link"))?;
        let source = Source::resolve(false, Some(&from), None)?.context("missing source")?;
        source.copy_into(&destination)?;
        let profile = destination.join("Profile 2");
        for name in [
            "Preferences",
            "Cookies",
            "Cookies-wal",
            "Local Storage/leveldb/0001.ldb",
            "IndexedDB/https_www.bilibili.com_0.indexeddb.leveldb",
        ] {
            assert!(profile.join(name).exists(), "{name}");
        }
        for name in [
            "Login Data",
            "History",
            "SingletonLock",
            "Local Storage/leveldb/LOCK",
            "Local Storage/secret-link",
            "IndexedDB/https_example.org_0.indexeddb.leveldb",
        ] {
            assert!(!profile.join(name).exists(), "{name}");
        }
        assert!(destination.join(LOCAL_STATE).exists());
        assert_eq!(fs::read(from.join("Cookies"))?, b"fixture");
        for invalid in ["..", "../Default", "Default/", "", "/Default", "A\\B"] {
            assert!(!valid_name(invalid));
        }
        Ok(())
    }
}
