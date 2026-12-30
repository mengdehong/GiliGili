use std::{
    env, fs, io,
    os::unix::fs::{PermissionsExt as _, symlink},
    path::{Path, PathBuf},
};

const COMMANDS: [&str; 2] = ["gili", "giligili"];
const OWNER: &str = ".giligili-launcher";

fn target() -> Option<PathBuf> {
    let path = crate::updates::installed_path()?;
    #[cfg(target_os = "macos")]
    let path = path.join("Contents/MacOS/giligili");
    Some(path)
}

#[cfg(target_os = "macos")]
pub(crate) fn homebrew_manages(bundle: &Path) -> bool {
    let prefixes = env::var_os("HOMEBREW_PREFIX")
        .map(PathBuf::from)
        .into_iter()
        .chain([PathBuf::from("/opt/homebrew"), PathBuf::from("/usr/local")]);
    prefixes
        .filter(|prefix| prefix.is_absolute())
        .any(|prefix| cask_contains(&prefix.join("Caskroom/giligili"), bundle))
}

#[cfg(target_os = "macos")]
fn cask_contains(room: &Path, bundle: &Path) -> bool {
    let Ok(versions) = fs::read_dir(room) else {
        return false;
    };
    versions.flatten().any(|entry| {
        let app = entry.path().join("GiliGili.app");
        app.is_symlink() && app.canonicalize().is_ok_and(|path| path == bundle)
    })
}

#[cfg(target_os = "macos")]
pub fn open_from_terminal(target: Option<&app_core::cli::LaunchTarget>) -> io::Result<()> {
    use std::{os::unix::process::CommandExt, process::Command};

    if !env::current_exe()?.is_symlink() {
        return Ok(());
    }
    let Some(bundle) = crate::updates::installed_path() else {
        return Ok(());
    };
    let mut open = Command::new("/usr/bin/open");
    open.arg("-a").arg(bundle);
    if let Some(target) = target {
        match target {
            app_core::cli::LaunchTarget::LocalVideo(path) => {
                open.arg(path);
            }
            _ => {
                if let Some(url) = target.to_url_string() {
                    open.arg("-u").arg(url);
                }
            }
        }
    }
    Err(open.exec())
}

pub fn available() -> bool {
    #[cfg(target_os = "macos")]
    {
        crate::updates::installed_path().is_some_and(|bundle| !homebrew_manages(&bundle))
    }
    #[cfg(target_os = "linux")]
    {
        crate::flatpak_id().is_none() && crate::uninstall::Target::detect().is_some()
    }
}

struct Links {
    bin: PathBuf,
    target: PathBuf,
}

impl Links {
    fn current() -> io::Result<Self> {
        let home = dirs::home_dir().ok_or_else(|| io::Error::other("找不到用户主目录"))?;
        let target = target().ok_or_else(|| io::Error::other("找不到当前应用"))?;
        Ok(Self { bin: home.join(".local/bin"), target })
    }

    fn owned(&self) -> io::Result<bool> {
        points_to(&self.bin.join(OWNER), &self.target)
    }

    fn complete(&self) -> io::Result<bool> {
        if !self.owned()? {
            return Ok(false);
        }
        for name in COMMANDS {
            if !points_to(&self.bin.join(name), Path::new(OWNER))? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn install(&self, paths: impl Iterator<Item = PathBuf>) -> io::Result<()> {
        let owner = self.bin.join(OWNER);
        let previous = match fs::read_link(&owner) {
            Ok(path) if path == self.target => Some(path),
            Ok(path)
                if path.is_absolute()
                    && !path.try_exists()?
                    && COMMANDS.iter().any(|name| {
                        points_to(&self.bin.join(name), Path::new(OWNER)).unwrap_or(false)
                    }) =>
            {
                Some(path)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            _ => return Err(conflict(&owner)),
        };
        let mut missing = Vec::new();
        for name in COMMANDS {
            let path = self.bin.join(name);
            if points_to(&path, Path::new(OWNER))? {
                continue;
            }
            if path.is_symlink() || path.try_exists()? {
                return Err(conflict(&path));
            }
            missing.push(path);
        }
        for bin in paths.filter(|path| path.is_absolute() && *path != self.bin) {
            for name in COMMANDS {
                let path = bin.join(name);
                if fs::metadata(&path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                {
                    return Err(conflict(&path));
                }
            }
        }
        fs::create_dir_all(&self.bin)?;
        for (index, path) in missing.iter().enumerate() {
            if let Err(error) = link(Path::new(OWNER), path) {
                for created in &missing[..index] {
                    remove_link(created, Path::new(OWNER))?;
                }
                return Err(error);
            }
        }
        if previous.as_ref() == Some(&self.target) {
            return Ok(());
        }
        let update = previous
            .as_ref()
            .map_or(Ok(()), |old| remove_link(&owner, old))
            .and_then(|()| link(&self.target, &owner));
        if update.is_err() {
            for path in missing {
                remove_link(&path, Path::new(OWNER))?;
            }
        }
        update
    }

    fn remove(&self) -> io::Result<()> {
        if self.owned()? {
            for name in COMMANDS {
                remove_link(&self.bin.join(name), Path::new(OWNER))?;
            }
            remove_link(&self.bin.join(OWNER), &self.target)?;
        }
        Ok(())
    }
}

fn conflict(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("{} 已存在，请先移走或重命名", path.display()),
    )
}

fn link(source: &Path, path: &Path) -> io::Result<()> {
    match symlink(source, path) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(conflict(path)),
        result => result,
    }
}

fn points_to(path: &Path, target: &Path) -> io::Result<bool> {
    match fs::read_link(path) {
        Ok(destination) => Ok(destination == target),
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::InvalidInput) => Ok(false),
        Err(e) => Err(e),
    }
}

fn remove_link(path: &Path, target: &Path) -> io::Result<()> {
    if points_to(path, target)? {
        fs::remove_file(path)?;
    }
    Ok(())
}

pub fn present() -> io::Result<bool> {
    Links::current()?.complete()
}

pub fn set_present(enabled: bool) -> io::Result<bool> {
    let links = Links::current()?;
    if enabled {
        #[cfg(target_os = "macos")]
        if links.target.starts_with("/Volumes/GiliGili")
            || links
                .target
                .components()
                .any(|part| part.as_os_str() == "AppTranslocation")
        {
            return Err(io::Error::other("请先把 GiliGili 拖到「应用程序」并重新打开"));
        }
        links.install(env::split_paths(&env::var_os("PATH").unwrap_or_default()))?;
    } else {
        links.remove()?;
    }
    Ok(enabled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repairs_missing_alias_and_retargets_only_a_missing_installation() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut links = Links {
            bin: dir.path().join("bin"),
            target: dir.path().join("app"),
        };
        fs::write(&links.target, "old")?;
        links.install(std::iter::empty())?;
        fs::remove_file(links.bin.join("gili"))?;
        assert!(!links.complete()?);
        links.install(std::iter::once(links.bin.clone()))?;
        assert!(links.complete()?);
        let old = links.target.clone();
        links.target = dir.path().join("moved");
        fs::write(&links.target, "new")?;
        assert!(links.install(std::iter::empty()).is_err());
        assert_eq!(fs::read_to_string(links.bin.join("gili"))?, "old");
        fs::remove_file(old)?;
        links.install(std::iter::empty())?;
        assert!(links.complete()?);
        for name in COMMANDS {
            assert_eq!(fs::read_to_string(links.bin.join(name))?, "new");
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn cask_ownership_follows_the_app_instead_of_the_command() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let bundle = root.join("GiliGili.app");
        let room = root.join("Caskroom/giligili");
        fs::create_dir_all(room.join("0.1.25"))?;
        fs::create_dir(&bundle)?;
        symlink(&bundle, room.join("0.1.25/GiliGili.app"))?;
        assert!(cask_contains(&room, &bundle));
        assert!(!cask_contains(&room, &root.join("other.app")));
        Ok(())
    }

    #[test]
    fn follows_updates_and_preserves_replaced_commands() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let links = Links {
            bin: dir.path().join("bin"),
            target: dir.path().join("Gili Gili"),
        };
        fs::write(&links.target, "old")?;
        links.install(std::iter::empty())?;
        fs::write(dir.path().join("new"), "new")?;
        fs::rename(dir.path().join("new"), &links.target)?;
        for name in COMMANDS {
            assert_eq!(fs::read_to_string(links.bin.join(name))?, "new");
        }
        let short = links.bin.join("gili");
        fs::remove_file(&short)?;
        symlink("other", &short)?;
        links.remove()?;
        assert_eq!(fs::read_link(short)?, Path::new("other"));
        assert!(!links.bin.join("giligili").is_symlink());
        assert!(!links.bin.join(OWNER).is_symlink());
        Ok(())
    }

    #[test]
    fn does_not_repurpose_an_unrelated_broken_link() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let links = Links {
            bin: dir.path().to_owned(),
            target: dir.path().join("app"),
        };
        let other = dir.path().join("other");
        symlink(&other, links.bin.join(OWNER))?;
        assert!(links.install(std::iter::empty()).is_err());
        assert_eq!(fs::read_link(links.bin.join(OWNER))?, other);
        assert!(!links.bin.join("gili").is_symlink());
        Ok(())
    }

    #[test]
    fn existing_command_elsewhere_in_path_is_not_shadowed() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let links = Links {
            bin: dir.path().join("bin"),
            target: dir.path().join("app"),
        };
        let existing = dir.path().join("gili");
        fs::write(&existing, "external")?;
        fs::set_permissions(&existing, fs::Permissions::from_mode(0o755))?;
        let error = links.install(std::iter::once(dir.path().to_owned())).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert!(!links.bin.exists());
        assert_eq!(fs::read_to_string(existing)?, "external");
        Ok(())
    }

    #[test]
    fn conflicts_leave_no_partial_installation() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let links = Links {
            bin: dir.path().to_owned(),
            target: dir.path().join("app"),
        };
        let existing = links.bin.join("giligili");
        symlink("other", &existing)?;
        assert_eq!(
            links.install(std::iter::empty()).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert!(!links.bin.join(OWNER).is_symlink());
        assert!(!links.bin.join("gili").is_symlink());
        assert_eq!(fs::read_link(existing)?, Path::new("other"));
        Ok(())
    }
}
