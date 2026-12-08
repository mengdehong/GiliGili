mod geometry;
pub mod links;
mod native_window;
mod topmost;
mod tray;
pub mod video;
#[cfg(target_os = "linux")]
mod wayland;

use std::{collections::HashMap, time::Duration};

use gpui_kit::{
    AnyWindowHandle, App, Context, Decorations, Entity, Global, Result, Subscription, Task,
    WeakEntity, Window, WindowBounds, WindowDecorations, WindowOptions, component::TitleBar,
    prelude::*,
};
use serde::{Deserialize, Serialize};

use crate::{APP_ID, APP_NAME};
pub use geometry::PipZoom;
use geometry::{Placement, Screen};
#[cfg(target_os = "linux")]
pub use geometry::{place_x11, x11_has_compositor};
#[cfg(target_os = "macos")]
pub use native_window::{
    WindowTransition, activate_for_transition, hide_after_transition, restore_window_opacity,
    transition_window,
};
#[cfg(windows)]
pub use native_window::{
    activate_without_restore_animation, minimize_without_activation, supports_window_transparency,
};
pub use native_window::{pip_bounds, pip_work_area, set_pip_bounds};
pub use topmost::set_topmost;
pub use tray::{TrayCommand, TrayContent, TrayItem};

gpui_kit::actions!(giligili, [Quit]);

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
    #[serde(rename = "minimize_on_close")]
    pub close: CloseBehavior,
}

impl Default for WindowPrefs {
    fn default() -> Self {
        Self {
            system_titlebar: false,
            tray: false,
            close: if cfg!(target_os = "macos") {
                CloseBehavior::KeepRunning
            } else {
                CloseBehavior::Quit
            },
        }
    }
}

impl WindowPrefs {
    fn uses_system_titlebar(self) -> bool {
        !cfg!(target_os = "macos") && self.system_titlebar
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(from = "bool", into = "bool")]
pub enum CloseBehavior {
    KeepRunning,
    Quit,
}

impl From<bool> for CloseBehavior {
    fn from(keep_running: bool) -> Self {
        if keep_running {
            Self::KeepRunning
        } else {
            Self::Quit
        }
    }
}

impl From<CloseBehavior> for bool {
    fn from(behavior: CloseBehavior) -> Self {
        behavior == CloseBehavior::KeepRunning
    }
}

#[derive(Clone, Copy)]
enum MainWindow {
    Closed,
    Shown(AnyWindowHandle),
    Hidden(AnyWindowHandle),
}

impl MainWindow {
    fn handle(self) -> Option<AnyWindowHandle> {
        match self {
            Self::Closed => None,
            Self::Shown(handle) | Self::Hidden(handle) => Some(handle),
        }
    }

    fn shown(self) -> Option<AnyWindowHandle> {
        match self {
            Self::Shown(handle) => Some(handle),
            Self::Closed | Self::Hidden(_) => None,
        }
    }
}

pub struct Desktop<T: DesktopView> {
    prefs: WindowPrefs,
    placement: Option<Placement>,
    screens: Vec<Screen>,
    view: Option<Entity<T>>,
    main: MainWindow,
    browsers: HashMap<AnyWindowHandle, WeakEntity<T>>,
    _main_observers: Option<[Subscription; 4]>,
    _capture: Option<Task<()>>,
    _displays: Option<Subscription>,
    _quit: Option<Subscription>,
    tray: tray::Tray<T::TrayAction>,
}

impl<T: DesktopView> Global for Desktop<T> {}

pub trait DesktopView: Render {
    type TrayAction: Clone + Eq + Send + 'static;

    fn tray_content(main_frontmost: bool, cx: &App) -> TrayContent<Self::TrayAction>;
    #[cfg(windows)]
    fn tray_menu_is_dark(cx: &App) -> bool;
    fn on_tray_action(action: Self::TrayAction, cx: &mut App);
    fn attach_window(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn prepare_window_close(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn window_hidden(&mut self, window: &Window, cx: &mut Context<Self>);
    fn open_target(&mut self, target: links::Target, window: &mut Window, cx: &mut Context<Self>);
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
            main: MainWindow::Closed,
            browsers: HashMap::new(),
            _main_observers: None,
            _capture: None,
            _displays: Some(cx.observe_displays(|_, cx| {
                cx.global_mut::<Self>().screens = Screen::all(cx);
            })),
            _quit: Some(cx.on_app_quit(|cx| {
                if let Some(handle) = cx.global::<Self>().main.shown() {
                    let _ = handle.update(cx, |_, window, cx| Self::remember(window, cx));
                }
                Self::save(cx);
                async {}
            })),
            tray: tray::start(
                cx,
                Self::on_tray_command,
                |cx| {
                    if cx.global::<Self>().prefs.tray {
                        Self::recover_main(cx);
                    }
                },
                #[cfg(windows)]
                T::tray_menu_is_dark,
            ),
        });
        Self::attach(cx, build)?;
        cx.on_action(|_: &Quit, cx| cx.quit());
        Self::refresh_tray(cx);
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
        let mut observers = None;
        let (handle, view) = gpui_kit::open_window(options, cx, |window, cx| {
            let view = build(window, cx);
            observers = Some(view.update(cx, |view, cx| {
                view.attach_window(window, cx);
                [
                    cx.observe_window_bounds(window, |_, window, cx| {
                        Self::capture_after_resize(window, cx)
                    }),
                    window.observe_window_display(|window, cx| window.defer(cx, fit_window)),
                    cx.observe_window_activation(window, |_, window, cx| {
                        if cfg!(target_os = "macos") && window.is_window_active() {
                            let handle = window.window_handle();
                            let desktop = cx.global_mut::<Self>();
                            if matches!(desktop.main, MainWindow::Hidden(hidden) if hidden == handle) {
                                desktop.main = MainWindow::Shown(handle);
                            }
                        }
                        Self::refresh_tray(cx);
                    }),
                    window.observe_window_visibility(|_, _, cx| Self::refresh_tray(cx)),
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
        desktop.main = MainWindow::Shown(handle);
        desktop.view = Some(view);
        desktop._main_observers = observers;
        Ok(())
    }

    fn window_options(desktop: &Self, placement: Option<&Placement>) -> WindowOptions {
        let (bounds, display_id, min_size) = geometry::restore(&desktop.screens, placement);
        let (defaults, decorations) = if desktop.prefs.uses_system_titlebar() {
            (WindowOptions::default(), WindowDecorations::Server)
        } else {
            (TitleBar::window_options(), WindowDecorations::Automatic)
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

    pub fn set_close_behavior(behavior: CloseBehavior, cx: &mut App) {
        cx.global_mut::<Self>().prefs.close = behavior;
    }

    pub fn set_tray_enabled(enabled: bool, cx: &mut App) {
        let desktop = cx.global_mut::<Self>();
        if desktop.prefs.tray == enabled {
            return;
        }
        desktop.prefs.tray = enabled;
        if enabled {
            Self::refresh_tray(cx);
        } else {
            desktop.tray.update(None);
            #[cfg(not(target_os = "macos"))]
            cx.defer(|cx| {
                if !cx.global::<Self>().prefs.tray {
                    Self::recover_main(cx);
                }
            });
        }
    }

    pub fn show(cx: &mut App) {
        cx.spawn(async move |cx| cx.update(Self::activate_main))
            .detach();
    }

    pub fn present(cx: &mut App, f: impl FnOnce(&mut T, &mut Window, &mut Context<T>)) {
        Self::show_window(cx, |window, cx| {
            window.activate_window();
            Self::update_view(window, cx, f);
        });
    }

    pub fn with_main_window(cx: &mut App, f: impl FnOnce(&mut T, &mut Window, &mut Context<T>)) {
        if let Some(handle) = cx
            .try_global::<Self>()
            .and_then(|desktop| desktop.main.handle())
        {
            let _ = handle.update(cx, |_, window, cx| Self::update_view(window, cx, f));
        }
    }

    fn update_view(
        window: &mut Window,
        cx: &mut App,
        f: impl FnOnce(&mut T, &mut Window, &mut Context<T>),
    ) {
        if let Some(view) = cx.global::<Self>().view.clone() {
            view.update(cx, |view, cx| f(view, window, cx));
        }
    }

    fn show_window(cx: &mut App, open: impl FnOnce(&mut Window, &mut App)) {
        let Some(desktop) = cx.try_global::<Self>() else {
            return;
        };
        if matches!(desktop.main, MainWindow::Closed)
            && let Some(view) = desktop.view.clone()
        {
            cx.global_mut::<Self>().screens = Screen::all(cx);
            if let Err(error) = Self::attach(cx, |_, _| view) {
                eprintln!("无法显示主窗口：{error:#}");
            }
        }
        let main = cx.global::<Self>().main;
        let was_hidden = matches!(main, MainWindow::Hidden(_));
        if let Some(handle) = main.handle()
            && handle
                .update(cx, |_, window, cx| {
                    native_window::restore(window, was_hidden, cx);
                    if was_hidden {
                        cx.global_mut::<Self>().main = MainWindow::Shown(handle);
                    }
                    open(window, cx);
                })
                .is_ok()
        {
            cx.activate(true);
            Self::refresh_tray(cx);
        }
    }

    fn activate_main(cx: &mut App) {
        Self::show_window(cx, |window, _| window.activate_window());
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
            if let Some(target) = activation.target {
                Self::update_view(window, cx, |view, window, cx| {
                    view.open_target(target, window, cx)
                });
            }
        });
    }

    pub fn refresh_tray(cx: &mut App) {
        if cx
            .try_global::<Self>()
            .is_some_and(|desktop| desktop.prefs.tray)
        {
            cx.defer(|cx| {
                if cx.global::<Self>().prefs.tray {
                    let content = T::tray_content(Self::main_frontmost(cx), cx);
                    cx.global_mut::<Self>().tray.update(Some(content));
                }
            });
        }
    }

    fn main_frontmost(cx: &mut App) -> bool {
        cx.global::<Self>().main.shown().is_some_and(|handle| {
            handle
                .update(cx, |_, window, _| native_window::is_frontmost(window))
                .unwrap_or(false)
        })
    }

    fn on_tray_command(command: TrayCommand<T::TrayAction>, cx: &mut App) {
        if !cx.global::<Self>().tray.is_online() {
            return;
        }
        match command {
            TrayCommand::ToggleWindow if Self::main_frontmost(cx) => Self::hide(cx),
            TrayCommand::ToggleWindow | TrayCommand::ShowWindow => Self::activate_main(cx),
            TrayCommand::HideWindow => Self::hide(cx),
            TrayCommand::Quit => cx.quit(),
            TrayCommand::Run(action) => T::on_tray_action(action, cx),
        }
    }

    fn hide(cx: &mut App) {
        if let Some(handle) = cx.global::<Self>().main.shown() {
            let _ = handle.update(cx, |_, window, cx| Self::hide_main(window, cx));
        }
    }

    fn recover_main(cx: &mut App) {
        if cx.global::<Self>().main.shown().is_none() {
            Self::activate_main(cx);
        }
    }

    pub fn request_close(cx: &mut App) {
        let Some(handle) = cx.active_window() else {
            return;
        };
        if !cx.try_global::<Self>().is_some_and(|desktop| {
            desktop.main.shown() == Some(handle) || desktop.browsers.contains_key(&handle)
        }) {
            return;
        }
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                if native_window::is_frontmost(window) {
                    Self::close_managed(window, cx);
                }
            });
        });
    }

    pub fn close_window(window: &Window, cx: &mut App) {
        window.defer(cx, Self::close_managed);
    }

    pub fn should_close(window: &mut Window, cx: &mut App) -> bool {
        Self::close_window(window, cx);
        false
    }

    fn keeps_running(&self) -> bool {
        self.prefs.close == CloseBehavior::KeepRunning
            && (cfg!(target_os = "macos") || self.tray.is_online())
    }

    fn close_managed(window: &mut Window, cx: &mut App) {
        let handle = window.window_handle();
        let Some(desktop) = cx.try_global::<Self>() else {
            return;
        };
        if desktop.main.handle() == Some(handle) {
            if desktop.keeps_running() || !desktop.browsers.is_empty() {
                Self::hide_main(window, cx);
            } else {
                Self::remember(window, cx);
                cx.defer(|cx| cx.quit());
            }
        } else if let Some(view) = cx.global_mut::<Self>().browsers.remove(&handle) {
            let _ = view.update(cx, |view, cx| view.prepare_window_close(window, cx));
            window.remove_window();
            let desktop = cx.global::<Self>();
            if desktop.main.shown().is_none()
                && desktop.browsers.is_empty()
                && !desktop.keeps_running()
            {
                cx.defer(|cx| cx.quit());
            }
        }
    }

    fn hide_main(window: &mut Window, cx: &mut App) {
        Self::remember(window, cx);
        Self::save(cx);
        if cfg!(any(target_os = "macos", windows)) {
            if !native_window::hide(window, cx) {
                eprintln!("无法隐藏主窗口");
                return;
            }
            cx.global_mut::<Self>().main = MainWindow::Hidden(window.window_handle());
            Self::update_view(window, cx, |view, window, cx| {
                view.window_hidden(window, cx)
            });
        } else {
            let desktop = cx.global_mut::<Self>();
            desktop.main = MainWindow::Closed;
            desktop._main_observers = None;
            Self::update_view(window, cx, |view, window, cx| {
                view.prepare_window_close(window, cx)
            });
            window.remove_window();
        }
        cx.global_mut::<Self>()._capture = None;
        Self::refresh_tray(cx);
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
    let data = dirs::data_dir()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "找不到应用数据目录"))?;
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

#[cfg(test)]
mod tests {
    use serde_json::{from_value, json, to_value};

    use super::{CloseBehavior, WindowPrefs};

    #[test]
    fn preserves_legacy_close_setting() {
        for (value, expected) in [
            (true, CloseBehavior::KeepRunning),
            (false, CloseBehavior::Quit),
        ] {
            let prefs: WindowPrefs = from_value(json!({ "minimize_on_close": value })).unwrap();
            assert_eq!(prefs.close, expected);
            assert_eq!(to_value(prefs).unwrap()["minimize_on_close"], value);
        }
    }

    #[test]
    fn defaults_close_behavior_without_enabling_tray() {
        let prefs: WindowPrefs = from_value(json!({})).unwrap();
        let expected = if cfg!(target_os = "macos") {
            CloseBehavior::KeepRunning
        } else {
            CloseBehavior::Quit
        };
        assert_eq!(prefs.close, expected);
        assert!(!prefs.tray);
    }
}
