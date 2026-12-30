#[cfg(not(target_arch = "wasm32"))]
use std::{
    sync::LazyLock,
    thread::{self, JoinHandle},
};
use std::sync::Arc;

use app_core::{Application, NetworkPrefs, accounts::Purpose, backup::LocalData};
use ui_account::SavedAccounts;
use ui_core::{feed::LocalBlocks, preferences::Settings, services::LocalHistory};
#[cfg(not(target_arch = "wasm32"))]
use ui_kit::ui::wallpaper::WallpaperFrame;
use ui_kit::ui::{
    theme::{InterfaceFonts, PreparedInterfaceFonts},
    wallpaper::{PreparedWallpaper, navigation_texture},
};

pub(super) type WallpaperJob = async_channel::Receiver<PreparedWallpaper>;

#[cfg(target_arch = "wasm32")]
fn prepare_wallpaper(_settings: &Settings) -> Option<WallpaperJob> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn prepare_wallpaper(settings: &Settings) -> Option<WallpaperJob> {
    if !settings.wallpaper_active() {
        return None;
    }
    let path = settings.wallpaper.path.clone()?;
    let adjustments = settings.wallpaper.adjustments;
    if adjustments.blur == 0 {
        return None;
    }
    let (tx, rx) = async_channel::bounded(1);
    thread::spawn(move || {
        let _ = tx.try_send(WallpaperFrame::startup(&path, adjustments));
    });
    Some(rx)
}

pub(super) struct Data {
    pub settings: Settings,
    pub accounts: Result<SavedAccounts, String>,
    pub session: Option<crate::navigation::Session>,
    pub settings_error: Option<String>,
    pub wallpaper: Option<WallpaperJob>,
    pub api: Application,
    pub history: LocalHistory,
    pub local_blocks: LocalBlocks,
}

impl Data {
    fn prepare(
        local: &dyn LocalData<Settings>,
        reset_error: Option<String>,
        restore_session: bool,
        connect: impl FnOnce(&NetworkPrefs) -> Result<Application, String>,
    ) -> Result<Self, String> {
        let (mut settings, settings_error) = match local.load_settings() {
            Ok(mut settings) => {
                settings.normalize();
                (settings, reset_error)
            }
            Err(error) => {
                local.record_error("无法读取设置", &error.kind().to_string());
                (
                    Settings {
                        watch_sync_enabled: Some(false),
                        ..Settings::default()
                    },
                    Some(format!("无法读取设置：{error}")),
                )
            }
        };
        if !settings.wallpaper_active() || settings.wallpaper.adjustments.chrome_opacity != 0 {
            navigation_texture();
        }
        let wallpaper = prepare_wallpaper(&settings);
        let api = connect(&settings.network)?;
        let accounts = api.accounts().and_then(|store| SavedAccounts::read(store.as_ref()));
        if settings.watch_sync_enabled.is_none()
            && !accounts.as_ref().is_ok_and(|saved| saved.accounts.is_empty())
        {
            settings.watch_sync_enabled = Some(false);
            if settings_error.is_none()
                && accounts.is_ok()
                && let Err(error) = local.save_settings(&settings)
            {
                local.record_error("无法保存观看同步设置", &error.kind().to_string());
            }
        }
        let session = accounts.as_ref().ok().and_then(|saved| {
            let account = saved.selected_account(Purpose::Recommendations);
            crate::navigation::Session::read(
                api.snapshots(),
                &settings,
                Purpose::ALL.map(|purpose| saved.selected(purpose)),
                settings.feed.source_for(account),
                restore_session && settings_error.is_none(),
            )
        });
        let history = LocalHistory::open(&api, local);
        let local_blocks = LocalBlocks::load(&history);
        Ok(Self {
            settings,
            accounts,
            session,
            settings_error,
            wallpaper,
            history,
            local_blocks,
            api,
        })
    }
}

pub(super) struct WindowResources {
    pub fonts: PreparedInterfaceFonts,
    pub placement: Option<platform::desktop::Placement>,
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) struct Startup {
    data: JoinHandle<Result<Data, String>>,
    window: JoinHandle<WindowResources>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Startup {
    pub fn finish(self, _text: &gpui_kit::TextSystem) -> Result<(Data, WindowResources), String> {
        let data = join(self.data)?;
        Ok((data, join(self.window)))
    }
}

#[cfg(target_arch = "wasm32")]
pub(super) struct Startup {
    prepare: Box<dyn FnOnce(&gpui_kit::TextSystem) -> Result<(Data, WindowResources), String>>,
}

#[cfg(target_arch = "wasm32")]
impl Startup {
    pub fn finish(self, text: &gpui_kit::TextSystem) -> Result<(Data, WindowResources), String> {
        (self.prepare)(text)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn join<T>(worker: JoinHandle<T>) -> T {
    worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

#[cfg(target_arch = "wasm32")]
pub(super) fn prepare_web(
    local: Arc<dyn LocalData<Settings>>,
    connect: impl FnOnce(&NetworkPrefs) -> Result<Application, String> + Send + 'static,
    restore_session: bool,
) -> Startup {
    ui_core::preferences::init_update_channel(env!("CARGO_PKG_VERSION"));
    Startup {
        prepare: Box::new(move |text| {
            let reset_error = local.run_pending_reset().err().map(|error| {
                local.record_error("应用数据重置未完成", &error);
                format!("应用数据重置未完成。{error}")
            });
            let data = Data::prepare(local.as_ref(), reset_error, restore_session, connect)?;
            let resources = WindowResources {
                fonts: InterfaceFonts::prepare(local.as_ref(), text),
                placement: platform::desktop::Placement::load(),
            };
            Ok((data, resources))
        }),
    }
}

#[cfg(target_arch = "wasm32")]
pub(super) fn begin(
    local: Arc<dyn LocalData<Settings>>,
    connect: impl FnOnce(&NetworkPrefs) -> Result<Application, String> + Send + 'static,
    restore_session: bool,
) -> (gpui_kit::Application, Startup) {
    (gpui_kit::application(), prepare_web(local, connect, restore_session))
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn begin(
    local: Arc<dyn LocalData<Settings>>,
    connect: impl FnOnce(&NetworkPrefs) -> Result<Application, String> + Send + 'static,
    restore_session: bool,
) -> (gpui_kit::Application, Startup) {
    ui_core::preferences::init_update_channel(env!("CARGO_PKG_VERSION"));
    let after_reset = Arc::new(LazyLock::new(move || {
        let reset_error = local.run_pending_reset().err().map(|error| {
            local.record_error("应用数据重置未完成", &error);
            format!("应用数据重置未完成。{error}")
        });
        (local, reset_error)
    }));
    let prepare = {
        let after_reset = after_reset.clone();
        move || {
            let (local, reset_error) = LazyLock::force(&after_reset);
            Data::prepare(local.as_ref(), reset_error.clone(), restore_session, connect)
        }
    };
    let (app, data) = start_platform(prepare);
    let window = {
        let text = app.text_system();
        thread::spawn(move || {
            let (local, _) = LazyLock::force(&after_reset);
            WindowResources {
                fonts: InterfaceFonts::prepare(local.as_ref(), &text),
                placement: platform::desktop::Placement::load(),
            }
        })
    };
    (app, Startup { data, window })
}

#[cfg(not(target_arch = "wasm32"))]
fn start_platform(
    prepare: impl FnOnce() -> Result<Data, String> + Send + 'static,
) -> (gpui_kit::Application, JoinHandle<Result<Data, String>>) {
    #[cfg(target_os = "linux")]
    {
        let (platform, prepare) =
            gpui_platform_linux::current_platform_with_startup(false, || thread::spawn(prepare));
        (gpui_kit::Application::with_platform(platform), prepare)
    }
    #[cfg(windows)]
    {
        let prepare = thread::spawn(prepare);
        let platform =
            gpui_platform_windows::WindowsPlatform::with_initial_window().unwrap_or_else(|error| {
                eprintln!("无法初始化 Windows 窗口：{error}");
                std::process::exit(1);
            });
        (gpui_kit::Application::with_platform(std::rc::Rc::new(platform)), prepare)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let prepare = thread::spawn(prepare);
        (gpui_kit::application(), prepare)
    }
    #[cfg(target_os = "macos")]
    {
        let prepare = thread::spawn(prepare);
        let platform = gpui_platform_macos::MacPlatform::with_initial_window();
        let app = gpui_kit::Application::with_platform(std::rc::Rc::new(platform));
        (app, prepare)
    }
}
