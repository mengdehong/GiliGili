#[cfg(target_os = "macos")]
use app_core::cli::LaunchTarget;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
use app_core::cli::{OPEN_FILE_FLAG, ROOT_URI, parse_bilibili_link};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use app_core::cli::parse_file_url;
use app_core::links::LinkTarget;
use gpui_kit::Window;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
use std::{ffi::OsString, io};
use std::path::PathBuf;

#[cfg(any(target_os = "linux", windows))]
mod ipc;
#[cfg(target_os = "linux")]
pub(super) use ipc::remove_appimage_entry;
#[cfg(any(target_os = "linux", windows))]
pub use ipc::{Startup, start, start_with_target};

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub(super) const OPEN_FILE: &str = OPEN_FILE_FLAG;

pub enum Target {
    Link(LinkTarget),
    LocalVideo(PathBuf),
}

pub struct Activation {
    pub(super) target: Option<Target>,
    #[cfg(target_os = "linux")]
    token: Option<String>,
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn invalid_link() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "无法识别哔哩哔哩深度链接")
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub(super) fn open_file_argument(mut args: impl Iterator<Item = OsString>) -> io::Result<PathBuf> {
    let path = args
        .next()
        .filter(|path| !path.is_empty() && args.next().is_none())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "请指定一个本地视频文件"))?;
    let path = std::path::absolute(path)?;
    super::video::validate_path_syntax(&path)?;
    Ok(path)
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn link_target(uri: &str) -> Option<Target> {
    parse_bilibili_link(uri).map(Target::Link)
}

#[cfg(target_os = "macos")]
fn target_from_launch(target: Option<LaunchTarget>) -> io::Result<Option<Target>> {
    match target {
        None => Ok(None),
        Some(LaunchTarget::LocalVideo(path)) => {
            super::video::validate_path_syntax(&path)?;
            Ok(Some(Target::LocalVideo(path)))
        }
        Some(target) => Ok(target.to_link_target().map(Target::Link)),
    }
}

impl Activation {
    #[cfg(target_os = "macos")]
    pub fn from_launch_target(target: Option<LaunchTarget>) -> io::Result<Option<Self>> {
        Ok(target_from_launch(target)?.map(|target| Self { target: Some(target) }))
    }

    #[cfg(target_os = "macos")]
    pub fn from_args(mut args: impl Iterator<Item = OsString>) -> io::Result<Option<Self>> {
        let Some(first) = args.next() else {
            return Ok(None);
        };
        if first == OPEN_FILE {
            return Ok(Some(Self {
                target: Some(Target::LocalVideo(open_file_argument(args)?)),
            }));
        }
        if args.next().is_some() {
            return Err(invalid_link());
        }
        Self::from_url(first.to_str().ok_or_else(invalid_link)?).map(Some)
    }

    #[cfg(target_os = "macos")]
    pub fn from_url(uri: &str) -> io::Result<Self> {
        let target = if uri.eq_ignore_ascii_case(ROOT_URI) {
            None
        } else if uri
            .split_once(':')
            .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("file"))
        {
            Some(Target::LocalVideo(file_url_path(uri)?))
        } else {
            Some(link_target(uri).ok_or_else(invalid_link)?)
        };
        Ok(Self { target })
    }

    pub(super) fn focus(&mut self, window: &Window) {
        #[cfg(target_os = "linux")]
        if let Some(token) = self.token.take()
            && super::wayland::activate(window, token).is_ok()
        {
            return;
        }
        window.activate_window();
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn file_url_path(uri: &str) -> io::Result<PathBuf> {
    let path = parse_file_url(uri)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error.to_string()))?;
    super::video::validate_path_syntax(&path)?;
    Ok(path)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn decodes_local_file_urls() {
        let activation = Activation::from_url("file:///tmp/%E7%89%87%20%23%2520%3F.mp4").unwrap();
        let Some(Target::LocalVideo(path)) = activation.target else {
            panic!("expected video")
        };
        assert_eq!(path, PathBuf::from("/tmp/片 #%20?.mp4"));
        assert_eq!(
            file_url_path("FILE://localhost/tmp/a.mkv").unwrap(),
            PathBuf::from("/tmp/a.mkv")
        );
    }

    #[test]
    fn rejects_nonlocal_and_malformed_file_urls() {
        for uri in [
            "file://example.test/a",
            "file://localhost:42/a",
            "file://user@localhost/a",
            "file:relative",
            "file:/tmp/a",
            "file:///tmp/a%XZ",
            "file:///tmp/a%",
            "file:///tmp/a%00",
            "file:///tmp/%ff",
            "file:///tmp/a%2Fb",
            "file:///tmp/a?b",
            "file:///tmp/a#b",
            "file:///tmp/a\nb",
            "file:///tmp/a b",
            "file:///tmp/a\\b",
        ] {
            assert!(Activation::from_url(uri).is_err(), "{uri:?}");
        }
    }

    #[test]
    fn opens_a_single_cli_path_without_url_decoding() {
        let parse = |args: &[&str]| Activation::from_args(args.iter().map(OsString::from));
        let activation = parse(&["--open-file", "clip %20.mp4"]).unwrap().unwrap();
        let Some(Target::LocalVideo(path)) = activation.target else {
            panic!("expected video")
        };
        assert!(path.is_absolute() && path.ends_with("clip %20.mp4"));
        assert!(parse(&["--open-file"]).is_err());
        assert!(parse(&["--open-file", "x", "y"]).is_err());
        assert!(parse(&["file:///tmp/a.mp4"]).unwrap().is_some());
        assert!(parse(&["bilibili://root"]).unwrap().unwrap().target.is_none());
        assert!(matches!(
            Activation::from_url("https://search.bilibili.com/all?keyword=Rust")
                .unwrap()
                .target,
            Some(Target::Link(LinkTarget::Page(_)))
        ));
    }
}
