pub mod audio_output;
pub mod desktop;
pub mod media_session;
pub mod memory_pressure;
#[cfg(target_os = "linux")]
pub mod notification;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub mod uninstall;
pub mod updates;

#[cfg(windows)]
pub mod package;

#[cfg(windows)]
pub fn attach_parent_console() -> bool {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) != 0 }
}

pub use app_core::{APP_NAME, REPOSITORY_URL};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlatformCapabilities {
    pub system_tray: bool,
    pub window_controls: bool,
    pub multi_window: bool,
    pub system_media: bool,
    pub global_shortcuts: bool,
    pub offline_downloads: bool,
    pub lan_cast: bool,
    pub mpv_tuning: bool,
    pub local_filesystem: bool,
    pub network_proxy: bool,
    pub app_update: bool,
}

impl PlatformCapabilities {
    pub const fn current() -> Self {
        #[cfg(target_arch = "wasm32")]
        {
            Self {
                system_tray: false,
                window_controls: false,
                multi_window: false,
                system_media: false,
                global_shortcuts: false,
                offline_downloads: false,
                lan_cast: false,
                mpv_tuning: false,
                local_filesystem: false,
                network_proxy: false,
                app_update: false,
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self {
                system_tray: true,
                window_controls: true,
                multi_window: true,
                system_media: true,
                global_shortcuts: true,
                offline_downloads: true,
                lan_cast: true,
                mpv_tuning: true,
                local_filesystem: true,
                network_proxy: true,
                app_update: true,
            }
        }
    }
}

pub const fn capabilities() -> PlatformCapabilities {
    PlatformCapabilities::current()
}

pub fn flatpak_id() -> Option<String> {
    if cfg!(target_os = "linux") {
        std::env::var("FLATPAK_ID").ok().filter(|id| !id.is_empty())
    } else {
        None
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn desktop_id() -> String {
    flatpak_id().unwrap_or_else(|| APP_ID.to_owned())
}

pub fn diagnostic_environment(app_version: &str) -> &'static str {
    static INFO: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    INFO.get_or_init(|| {
        #[cfg(target_arch = "wasm32")]
        {
            format!("{APP_NAME} v{app_version}\n系统：Web Browser\n应用架构：wasm32\n界面渲染：GPUI / WebGPU · WebGL2")
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let version = sysinfo::System::os_version().unwrap_or_else(|| "未知版本".into());
            let renderer = if cfg!(target_os = "macos") {
                "Metal"
            } else if cfg!(windows) {
                "Direct3D 11"
            } else {
                "wgpu"
            };
            format!(
                "{APP_NAME} v{app_version}\n系统：{} {version}\n应用架构：{}\n界面渲染：GPUI / {renderer}",
                std::env::consts::OS,
                std::env::consts::ARCH,
            )
        }
    })
}

#[cfg(not(target_arch = "wasm32"))]
const APP_ID: &str = "giligili";

#[cfg(windows)]
pub(crate) struct ComApartment(bool);

#[cfg(windows)]
impl ComApartment {
    pub(crate) fn enter(mode: windows::Win32::System::Com::COINIT) -> windows::core::Result<Self> {
        let result = unsafe { windows::Win32::System::Com::CoInitializeEx(None, mode) };
        if result == windows::Win32::Foundation::RPC_E_CHANGED_MODE {
            return Ok(Self(false));
        }
        result.ok()?;
        Ok(Self(true))
    }
}

#[cfg(windows)]
impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    }
}
