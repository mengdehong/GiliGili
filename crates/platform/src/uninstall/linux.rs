use std::{
    env,
    fs::File,
    io::{self, Read},
    os::unix::fs::MetadataExt as _,
    path::{Path, PathBuf},
};

use gio::glib::variant::ToVariant;
use notify_rust::Notification;
use url::Url;

use super::Removal;
use crate::{APP_NAME, desktop, updates};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Installation {
    image: PathBuf,
    launch_path: PathBuf,
    identity: (u64, u64),
}

impl Installation {
    pub(super) fn detect() -> Option<Self> {
        let appdir = PathBuf::from(env::var_os("APPDIR")?);
        if !appdir.is_absolute()
            || appdir.join("usr/bin/giligili").canonicalize().ok()?
                != env::current_exe().ok()?.canonicalize().ok()?
        {
            return None;
        }

        let image = updates::installed_path()?;
        let identity = image_identity(&image).ok()?;
        Some(Self {
            image,
            launch_path: PathBuf::from(env::var_os("APPIMAGE")?),
            identity,
        })
    }

    pub(super) fn name(&self) -> String {
        self.image
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("{APP_NAME} (AppImage)"))
    }

    pub(super) fn removal(&self) -> Removal {
        Removal::AppImage
    }

    pub(super) fn is_current(&self) -> bool {
        updates::installed_path().as_ref() == Some(&self.image)
            && image_identity(&self.image).ok() == Some(self.identity)
    }

    pub(super) fn remove(self) -> io::Result<()> {
        let cleanup = desktop::remove_appimage_associations(&self.image, &self.launch_path);
        let reveal = reveal(&self.image);
        cleanup.and(reveal)
    }
}

fn image_identity(path: &Path) -> io::Result<(u64, u64)> {
    let mut file = File::open(path)?;
    let mut header = [0; 11];
    file.read_exact(&mut header)?;
    if &header[..4] != b"\x7fELF" || &header[8..] != b"AI\x02" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "应用文件不是 AppImage",
        ));
    }
    let metadata = file.metadata()?;
    Ok((metadata.dev(), metadata.ino()))
}

fn file_uri(path: &Path) -> io::Result<Url> {
    Url::from_file_path(path).map_err(|()| io::Error::other("无法识别 AppImage 路径"))
}

fn reveal(image: &Path) -> io::Result<()> {
    let uri = file_uri(image)?;
    let shown = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).and_then(|bus| {
        const SERVICE: &str = "org.freedesktop.FileManager1";
        bus.call_sync(
            Some(SERVICE),
            "/org/freedesktop/FileManager1",
            SERVICE,
            "ShowItems",
            Some(&(vec![uri.as_str()], "").to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            3000,
            gio::Cancellable::NONE,
        )
    });
    if shown.is_ok() {
        return Ok(());
    }
    let directory = image
        .parent()
        .ok_or_else(|| io::Error::other("找不到 AppImage 所在目录"))?;
    gio::AppInfo::launch_default_for_uri(file_uri(directory)?.as_str(), gio::AppLaunchContext::NONE)
        .map_err(|error| io::Error::other(format!("无法打开 AppImage 所在目录。{error}")))
}

pub(super) fn report_failure(message: &str) {
    let _ = Notification::new()
        .appname(APP_NAME)
        .summary("卸载未完整完成")
        .body(message)
        .show();
}
