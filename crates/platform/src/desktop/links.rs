use app_core::links::LinkTarget;
use gpui_kit::Window;

#[cfg(any(target_os = "linux", windows))]
mod ipc;
#[cfg(windows)]
mod protocol;
#[cfg(any(target_os = "linux", windows))]
pub(super) use ipc::OPEN_FILE;
#[cfg(target_os = "linux")]
pub use ipc::register_protocol;
#[cfg(target_os = "linux")]
pub(super) use ipc::remove_appimage_entry;
#[cfg(any(target_os = "linux", windows))]
pub use ipc::{Startup, start};
#[cfg(windows)]
pub use protocol::{protocol_enabled, set_protocol_enabled};

const MAX_URI_BYTES: usize = 32 * 1024;
const ROOT_URI: &str = "bilibili://root";
#[cfg(target_os = "macos")]
pub const SCHEME: &str = "bilibili";

pub enum Target {
    Link(LinkTarget),
    #[cfg(any(target_os = "linux", windows))]
    LocalVideo(std::path::PathBuf),
}

pub struct Activation {
    pub(super) target: Option<Target>,
    #[cfg(target_os = "linux")]
    token: Option<String>,
}

#[cfg(any(target_os = "linux", windows))]
fn invalid_link() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, "无法识别哔哩哔哩深度链接")
}

fn link_target(uri: &str) -> Option<Target> {
    if uri.len() > MAX_URI_BYTES {
        return None;
    }
    LinkTarget::parse_app_url(uri).map(Target::Link)
}

impl Activation {
    #[cfg(target_os = "macos")]
    pub fn from_url(uri: &str) -> Option<Self> {
        let target = if uri.eq_ignore_ascii_case(ROOT_URI) {
            None
        } else {
            Some(link_target(uri)?)
        };
        Some(Self { target })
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
