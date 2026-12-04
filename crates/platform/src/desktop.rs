mod geometry;
pub mod links;
mod topmost;
mod tray;
pub mod video;
#[cfg(target_os = "linux")]
mod wayland;

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use gpui_kit::{
    AnyWindowHandle, App, Context, Decorations, Entity, Global, Result, Subscription, Task,
    WeakEntity, Window, WindowBounds, WindowDecorations, WindowOptions, component::TitleBar,
    prelude::*,
};
use serde::{Deserialize, Serialize};

use crate::{APP_ID, APP_NAME};
#[cfg(target_os = "linux")]
pub use geometry::place_x11;
use geometry::{Placement, Screen};
pub use topmost::set_topmost;

pub fn trackpad_alignment_feedback() {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{
            NSHapticFeedbackManager, NSHapticFeedbackPattern, NSHapticFeedbackPerformanceTime,
            NSHapticFeedbackPerformer as _,
        };

        NSHapticFeedbackManager::defaultPerformer().performFeedbackPattern_performanceTime(
            NSHapticFeedbackPattern::Alignment,
            NSHapticFeedbackPerformanceTime::Now,
        );
    }
}

const GEOMETRY_SETTLE: Duration = Duration::from_millis(120);
#[cfg(target_os = "linux")]
static MIME_ASSOCIATIONS: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct WindowPrefs {
    pub system_titlebar: bool,
    pub tray: bool,
    pub minimize_on_close: bool,
}

impl Default for WindowPrefs {
    fn default() -> Self {
        Self {
            system_titlebar: true,
            tray: false,
            minimize_on_close: false,
        }
    }
}

impl WindowPrefs {
    fn uses_system_titlebar(self) -> bool {
        !cfg!(target_os = "macos") && self.system_titlebar
    }
}

pub struct Desktop<T: DesktopView> {
    prefs: WindowPrefs,
    placement: Option<Placement>,
    screens: Vec<Screen>,
    view: Option<Entity<T>>,
    window: Option<AnyWindowHandle>,
    browsers: HashMap<AnyWindowHandle, WeakEntity<T>>,
    tray_online: Option<Arc<AtomicBool>>,
    _window_geometry: Option<[Subscription; 2]>,
    _capture: Option<Task<()>>,
    _displays: Option<Subscription>,
    _quit: Option<Subscription>,
    _tray: Option<Task<()>>,
}

impl<T: DesktopView> Global for Desktop<T> {}

pub trait DesktopView: Render {
    fn attach_window(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn prepare_window_close(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn open_target(
        &mut self,
        target: links::Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
}

impl<T: DesktopView> Desktop<T> {
    pub fn open(
        cx: &mut App,
        prefs: WindowPrefs,
        build: impl FnOnce(&mut Window, &mut App) -> Entity<T>,
    ) -> Result<()> {
        cx.set_global(Self {
            prefs,
            placement: Placement::load(),
            screens: Screen::all(cx),
            view: None,
            window: None,
            browsers: HashMap::new(),
            tray_online: None,
            _window_geometry: None,
            _capture: None,
            _displays: Some(cx.observe_displays(|_, cx| {
                cx.global_mut::<Self>().screens = Screen::all(cx);
            })),
            _quit: Some(cx.on_app_quit(|cx| {
                let handle = cx.global::<Self>().window;
                if let Some(handle) = handle {
                    let _ = handle.update(cx, |_, window, cx| Self::remember(window, cx));
                }
                Self::save(cx);
                async {}
            })),
            _tray: None,
        });
        Self::attach(cx, build)?;
        if prefs.tray {
            cx.global_mut::<Self>()._tray = Some(tray::start::<T>(cx));
        }
        Ok(())
    }

    fn attach(cx: &mut App, build: impl FnOnce(&mut Window, &mut App) -> Entity<T>) -> Result<()> {
        let desktop = cx.global::<Self>();
        let place_x11 = cfg!(target_os = "linux")
            && cx.compositor_name() == "X11"
            && desktop.placement.is_some();
        let mut options = Self::window_options(desktop, desktop.placement.as_ref());
        let bounds = options.window_bounds.expect("browser window bounds");
        if place_x11 {
            options.window_bounds = Some(WindowBounds::Windowed(bounds.get_bounds()));
        }
        let mut geometry_subscriptions = None;
        let (handle, view) = gpui_kit::open_window(options, cx, |window, cx| {
            let view = build(window, cx);
            geometry_subscriptions = Some(view.update(cx, |view, cx| {
                view.attach_window(window, cx);
                [
                    cx.observe_window_bounds(window, |_, window, cx| {
                        Self::capture_after_resize(window, cx)
                    }),
                    window.observe_window_display(|window, cx| window.defer(cx, fit_window)),
                ]
            }));
            window.on_window_should_close(cx, Self::should_close);
            #[cfg(target_os = "linux")]
            if place_x11 {
                window.defer(cx, move |window, cx| {
                    let _ = geometry::place_x11(window, bounds.get_bounds().origin, cx);
                    if matches!(bounds, WindowBounds::Maximized(_)) {
                        window.zoom_window();
                    }
                });
            }
            view
        })?;
        let desktop = cx.global_mut::<Self>();
        desktop.window = Some(handle);
        desktop.view = Some(view);
        desktop._window_geometry = geometry_subscriptions;
        Ok(())
    }

    fn window_options(desktop: &Self, placement: Option<&Placement>) -> WindowOptions {
        let (bounds, display_id, min_size) = geometry::restore(&desktop.screens, placement);
        let (defaults, decorations) = if desktop.prefs.uses_system_titlebar() {
            (WindowOptions::default(), WindowDecorations::Server)
        } else {
            (TitleBar::window_options(), WindowDecorations::Client)
        };
        let mut options = WindowOptions {
            window_bounds: Some(bounds),
            display_id,
            window_min_size: Some(min_size),
            window_decorations: Some(decorations),
            app_id: Some(APP_ID.into()),
            ..defaults
        };
        options.titlebar.get_or_insert_default().title = Some(APP_NAME.into());
        options
    }

    pub fn open_browser(
        cx: &mut App,
        build: impl FnOnce(&mut Window, &mut App) -> Entity<T>,
    ) -> Result<()> {
        let options = Self::window_options(cx.global::<Self>(), None);
        let (handle, view) = gpui_kit::open_window(options, cx, |window, cx| {
            let view = build(window, cx);
            view.update(cx, |view, cx| view.attach_window(window, cx));
            window.on_window_should_close(cx, Self::should_close);
            view
        })?;
        cx.global_mut::<Self>()
            .browsers
            .insert(handle, view.downgrade());
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        Ok(())
    }

    pub fn draws_custom_titlebar(window: &Window, cx: &App) -> bool {
        if cfg!(target_os = "linux") {
            matches!(window.window_decorations(), Decorations::Client { .. })
        } else {
            !cx.global::<Self>().prefs.uses_system_titlebar()
        }
    }

    pub fn set_minimize_on_close(enable: bool, cx: &mut App) {
        cx.global_mut::<Self>().prefs.minimize_on_close = enable;
    }

    pub fn show(cx: &mut App) {
        Self::show_window(cx, |window, _| window.activate_window());
    }

    fn show_window(cx: &mut App, open: impl FnOnce(&mut Window, &mut App)) {
        let Some(desktop) = cx.try_global::<Self>() else {
            return;
        };
        if desktop.window.is_none()
            && let Some(view) = desktop.view.clone()
        {
            cx.global_mut::<Self>().screens = Screen::all(cx);
            if let Err(error) = Self::attach(cx, |_, _| view) {
                eprintln!("无法显示主窗口：{error:#}");
            }
        }
        if let Some(handle) = cx.global::<Self>().window {
            let _ = handle.update(cx, |_, window, cx| open(window, cx));
            cx.activate(true);
        }
    }

    pub fn listen(receiver: async_channel::Receiver<links::Activation>, cx: &mut App) {
        cx.spawn(async move |cx| {
            while let Ok(activation) = receiver.recv().await {
                cx.update(|cx| Self::open_activation(activation, cx));
            }
        })
        .detach();
    }

    fn open_activation(mut activation: links::Activation, cx: &mut App) {
        Self::show_window(cx, move |window, cx| {
            activation.focus(window);
            if let (Some(target), Some(view)) =
                (activation.target, cx.global::<Self>().view.clone())
            {
                view.update(cx, |view, cx| view.open_target(target, window, cx));
            }
        });
    }

    fn toggle(cx: &mut App) {
        let handle = cx.global::<Self>().window;
        if let Some(handle) = handle {
            let _ = handle.update(cx, |_, window, cx| {
                if window.visibility().is_visible() {
                    Self::hide(window, cx);
                    window.remove_window();
                } else {
                    window.activate_window();
                }
            });
        } else {
            Self::show(cx);
        }
    }

    pub fn should_close(window: &mut Window, cx: &mut App) -> bool {
        let desktop = cx.global::<Self>();
        let keep_tray = desktop.prefs.minimize_on_close
            && desktop
                .tray_online
                .as_ref()
                .is_some_and(|online| online.load(Ordering::Acquire));
        let handle = window.window_handle();
        if desktop.window != Some(handle) {
            if let Some(view) = cx.global_mut::<Self>().browsers.remove(&handle) {
                let _ = view.update(cx, |view, cx| view.prepare_window_close(window, cx));
            }
            let desktop = cx.global::<Self>();
            if desktop.window.is_none() && desktop.browsers.is_empty() && !keep_tray {
                cx.defer(|cx| cx.quit());
            }
            return true;
        }
        if keep_tray || !desktop.browsers.is_empty() {
            Self::hide(window, cx);
            true
        } else {
            Self::remember(window, cx);
            cx.defer(|cx| cx.quit());
            false
        }
    }

    fn hide(window: &mut Window, cx: &mut App) {
        Self::remember(window, cx);
        Self::save(cx);
        let desktop = cx.global_mut::<Self>();
        desktop.window = None;
        desktop._window_geometry = None;
        desktop._capture = None;
        if let Some(view) = desktop.view.clone() {
            view.update(cx, |view, cx| view.prepare_window_close(window, cx));
        }
    }

    fn capture_after_resize(window: &Window, cx: &mut App) {
        let handle = window.window_handle();
        let timer = cx.background_executor().timer(GEOMETRY_SETTLE);
        let capture = cx.spawn(async move |cx| {
            timer.await;
            cx.update(|cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    if Self::remember(window, cx) {
                        Self::save(cx);
                    }
                });
            });
        });
        cx.global_mut::<Self>()._capture = Some(capture);
    }

    fn remember(window: &Window, cx: &mut App) -> bool {
        let desktop = cx.global::<Self>();
        if desktop.placement.is_none() || window.visibility().is_visible() {
            let placement =
                Placement::capture(window, cx, &desktop.screens, desktop.placement.as_ref());
            if desktop.placement.as_ref() != Some(&placement) {
                cx.global_mut::<Self>().placement = Some(placement);
                return true;
            }
        }
        false
    }

    fn save(cx: &App) {
        if let Some(placement) = &cx.global::<Self>().placement
            && let Err(error) = placement.save()
        {
            eprintln!("无法保存窗口位置：{error}");
        }
    }
}

fn fit_window(window: &mut Window, cx: &mut App) {
    if !window.is_maximized()
        && !window.is_fullscreen()
        && let Some(display) = window.display(cx)
    {
        let current = window.viewport_size();
        let fitted = current.min(&display.visible_bounds().size);
        if fitted != current {
            window.resize(fitted);
        }
    }
}

#[cfg(target_os = "linux")]
fn desktop_entry_path(file_name: &str) -> std::io::Result<std::path::PathBuf> {
    let data = dirs::data_dir().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::NotFound, "找不到应用数据目录")
    })?;
    Ok(data.join("applications").join(file_name))
}

#[cfg(target_os = "linux")]
fn write_desktop_entry(
    file_name: &str,
    arguments: &str,
    mime_types: &str,
) -> std::io::Result<std::path::PathBuf> {
    use std::{env, fs, io, io::Write, path::PathBuf};

    let executable = env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute() && path.is_file())
        .map_or_else(env::current_exe, Ok)?;
    let executable = executable
        .to_str()
        .filter(|path| !path.contains(['=', '\n', '\r']))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "应用路径无法写入桌面入口"))?;
    let mut command = String::new();
    for ch in executable.chars() {
        match ch {
            '\\' => command.push_str(r"\\\\"),
            '"' | '`' | '$' => {
                command.push_str(r"\\");
                command.push(ch);
            }
            '%' => command.push_str("%%"),
            '\t' => command.push_str(r"\t"),
            ch => command.push(ch),
        }
    }
    if executable
        .bytes()
        .any(|byte| b" \t\"'\\><~|&;$*?#()`".contains(&byte))
    {
        command = format!("\"{command}\"");
    }
    let path = desktop_entry_path(file_name)?;
    let applications = path.parent().expect("desktop entry directory");
    fs::create_dir_all(applications)?;
    let mut entry = tempfile::NamedTempFile::new_in(applications)?;
    write!(
        entry,
        "[Desktop Entry]\nType=Application\nName={APP_NAME}\nExec={command} {arguments}\nMimeType={mime_types}\nStartupWMClass={APP_ID}\nStartupNotify=true\nNoDisplay=true\n",
    )?;
    entry.persist(&path)?;
    Ok(path)
}
