#[cfg(target_os = "linux")]
mod entry;
mod geometry;
pub mod links;
mod native_window;
#[cfg(all(target_os = "macos", feature = "screenshots"))]
pub use native_window::{Control, window_controls};
#[cfg(windows)]
pub mod shortcut;
mod topmost;
mod tray;
pub mod video;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
pub use wayland::{WaylandCapabilities, WaylandOwner};

use std::{collections::HashMap, time::Duration};

use gpui_kit::{
    AnyWindowHandle, App, Context, Decorations, Entity, Global, Result, Subscription, Task, WeakEntity,
    Window, WindowBackgroundAppearance, WindowDecorations, WindowOptions, component::TitleBar,
    prelude::*,
};
use serde::{Deserialize, Serialize};

use crate::{APP_NAME, desktop_id};
#[cfg(target_os = "linux")]
use entry::{desktop_entry_path, write_desktop_entry};
pub use geometry::{PipZoom, Placement, WindowMode};
use geometry::Screen;
#[cfg(target_os = "linux")]
pub use geometry::{place_x11, x11_has_compositor};
#[cfg(target_os = "macos")]
pub use native_window::{
    WindowTransition, activate_for_transition, hide_after_transition, present_in_background,
    restore_window_opacity, transition_window,
};
#[cfg(windows)]
pub use native_window::{
    activate_without_restore_animation, minimize_without_activation, present_in_background,
    supports_window_transparency,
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

const TRAY_START_TIMEOUT: Duration = Duration::from_secs(3);
const GEOMETRY_SETTLE: Duration = Duration::from_millis(120);
#[cfg(target_os = "linux")]
static MIME_ASSOCIATIONS: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowMaterial {
    #[default]
    Solid,
    Mica,
    MicaAlt,
    Acrylic,
    AcrylicThin,
}

impl WindowMaterial {
    pub const ALL: [(Self, &'static str); 5] = [
        (Self::Solid, "纯色"),
        (Self::Mica, "Mica"),
        (Self::MicaAlt, "Mica Alt"),
        (Self::Acrylic, "Acrylic"),
        (Self::AcrylicThin, "Acrylic Thin"),
    ];

    pub fn is_solid(&self) -> bool {
        *self == Self::Solid
    }

    pub(super) fn supports_mica() -> bool {
        #[cfg(windows)]
        {
            use std::sync::OnceLock;
            use windows::Wdk::System::SystemServices::RtlGetVersion;

            static SUPPORTED: OnceLock<bool> = OnceLock::new();
            *SUPPORTED.get_or_init(|| {
                let mut version = unsafe { std::mem::zeroed() };
                let status = unsafe { RtlGetVersion(&mut version) };
                status.is_ok() && version.dwBuildNumber >= 22621
            })
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    #[cfg(windows)]
    fn high_contrast() -> bool {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW};

        #[repr(C)]
        struct HighContrastW {
            cb_size: u32,
            dw_flags: u32,
            lpsz_default_scheme: *mut u16,
        }

        const HCF_HIGHCONTRASTON: u32 = 0x0000_0001;
        let mut data = HighContrastW {
            cb_size: std::mem::size_of::<HighContrastW>() as u32,
            dw_flags: 0,
            lpsz_default_scheme: std::ptr::null_mut(),
        };
        unsafe {
            SystemParametersInfoW(SPI_GETHIGHCONTRAST, data.cb_size, (&raw mut data).cast(), 0) != 0
                && data.dw_flags & HCF_HIGHCONTRASTON != 0
        }
    }

    pub fn default_effect(self, dark: bool) -> u8 {
        match (self, dark) {
            (Self::Solid, _) => 0,
            (Self::Mica, true) => 22,
            (Self::Mica, false) => 14,
            (Self::MicaAlt, true) => 45,
            (Self::MicaAlt, false) => 35,
            (Self::Acrylic, true) => 78,
            (Self::Acrylic, false) => 82,
            (Self::AcrylicThin, true) => 86,
            (Self::AcrylicThin, false) => 88,
        }
    }

    pub fn default_opacity(self, dark: bool) -> u8 {
        match (self, dark) {
            (Self::Solid, _) => 100,
            (Self::Mica, true) => 62,
            (Self::Mica, false) => 70,
            (Self::MicaAlt, true) => 48,
            (Self::MicaAlt, false) => 60,
            (Self::Acrylic, true) => 28,
            (Self::Acrylic, false) => 38,
            (Self::AcrylicThin, true) => 32,
            (Self::AcrylicThin, false) => 42,
        }
    }

    pub fn effective(self) -> Self {
        #[cfg(not(windows))]
        {
            let _ = self;
            Self::Solid
        }
        #[cfg(windows)]
        {
            if Self::high_contrast() {
                Self::Solid
            } else if matches!(self, Self::Mica | Self::MicaAlt) && !Self::supports_mica() {
                Self::Acrylic
            } else {
                self
            }
        }
    }

    pub fn background_appearance(self) -> WindowBackgroundAppearance {
        match self.effective() {
            Self::Solid => WindowBackgroundAppearance::Opaque,
            Self::Mica => WindowBackgroundAppearance::MicaBackdrop,
            Self::MicaAlt => WindowBackgroundAppearance::MicaAltBackdrop,
            Self::Acrylic if Self::supports_mica() => WindowBackgroundAppearance::MicaBackdrop,
            Self::Acrylic | Self::AcrylicThin => WindowBackgroundAppearance::Blurred,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct WindowPrefs {
    pub system_titlebar: bool,
    pub toolbar_height: u8,
    pub controls: WindowControls,
    pub sidebar: SidebarPrefs,
    pub tray: bool,
    pub minimize: MinimizeTarget,
    #[serde(rename = "minimize_on_close")]
    pub close: CloseBehavior,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowControls {
    #[serde(alias = "show")]
    Auto,
    Hide,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct SidebarPrefs {
    pub hidden: bool,
    pub expanded: bool,
    pub width: u16,
}

impl SidebarPrefs {
    pub const MIN_WIDTH: u16 = 104;
    pub const MAX_WIDTH: u16 = 144;
}

impl Default for SidebarPrefs {
    fn default() -> Self {
        Self { hidden: false, expanded: false, width: 110 }
    }
}

impl Default for WindowPrefs {
    fn default() -> Self {
        Self {
            system_titlebar: false,
            toolbar_height: Self::DEFAULT_TOOLBAR_HEIGHT,
            controls: WindowControls::Auto,
            sidebar: SidebarPrefs::default(),
            tray: false,
            minimize: MinimizeTarget::Taskbar,
            close: if cfg!(target_os = "macos") {
                CloseBehavior::KeepRunning
            } else {
                CloseBehavior::Quit
            },
        }
    }
}

pub fn system_titlebar_available(cx: &App) -> bool {
    #[cfg(target_os = "linux")]
    {
        cx.compositor_name() != "Wayland" || !wayland::border_only()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = cx;
        cfg!(windows)
    }
}

impl WindowPrefs {
    pub const DEFAULT_TOOLBAR_HEIGHT: u8 = 42;
    pub const TOOLBAR_RANGE: std::ops::RangeInclusive<u8> = 36..=56;

    pub fn titlebar(self) -> TitleBar {
        TitleBar::new().window_controls(self.controls == WindowControls::Auto)
    }

    fn uses_system_titlebar(self, cx: &App) -> bool {
        self.system_titlebar && system_titlebar_available(cx)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MinimizeTarget {
    Taskbar,
    Tray,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HideIntent {
    KeepRunning,
    QuitWhenIdle,
}

impl From<CloseBehavior> for HideIntent {
    fn from(behavior: CloseBehavior) -> Self {
        match behavior {
            CloseBehavior::KeepRunning => Self::KeepRunning,
            CloseBehavior::Quit => Self::QuitWhenIdle,
        }
    }
}

enum HiddenBacking {
    Detached,
    Retained {
        handle: AnyWindowHandle,
        _observers: [Subscription; 4],
    },
}

enum MainWindowState {
    Uninitialized,
    Shown {
        handle: AnyWindowHandle,
        _observers: [Subscription; 4],
        pending_hide: Option<Task<()>>,
    },
    Hidden {
        backing: HiddenBacking,
        intent: HideIntent,
    },
    Reopening {
        intent: HideIntent,
        queued: Vec<WindowRequest>,
    },
}

impl MainWindowState {
    fn needs_tray(&self, pinned: bool) -> bool {
        match self {
            Self::Uninitialized => pinned,
            Self::Shown { pending_hide, .. } => pinned || pending_hide.is_some(),
            Self::Hidden { intent, .. } | Self::Reopening { intent, .. } => {
                pinned || *intent == HideIntent::KeepRunning
            }
        }
    }

    fn keeps_running(&self) -> bool {
        match self {
            Self::Hidden { intent: HideIntent::KeepRunning, .. }
            | Self::Reopening { intent: HideIntent::KeepRunning, .. } => true,
            Self::Uninitialized
            | Self::Shown { .. }
            | Self::Hidden { intent: HideIntent::QuitWhenIdle, .. }
            | Self::Reopening { intent: HideIntent::QuitWhenIdle, .. } => false,
        }
    }

    fn handle(&self) -> Option<AnyWindowHandle> {
        match self {
            Self::Shown { handle, .. }
            | Self::Hidden {
                backing: HiddenBacking::Retained { handle, .. }, ..
            } => Some(*handle),
            Self::Uninitialized
            | Self::Hidden { backing: HiddenBacking::Detached, .. }
            | Self::Reopening { .. } => None,
        }
    }

    fn shown(&self) -> Option<AnyWindowHandle> {
        match self {
            Self::Shown { handle, .. } => Some(*handle),
            Self::Uninitialized | Self::Hidden { .. } | Self::Reopening { .. } => None,
        }
    }

    fn has_pending_hide(&self) -> bool {
        match self {
            Self::Shown { pending_hide, .. } => pending_hide.is_some(),
            Self::Uninitialized | Self::Hidden { .. } | Self::Reopening { .. } => false,
        }
    }

    fn clear_pending_hide(&mut self) -> bool {
        match self {
            Self::Shown { pending_hide, .. } => pending_hide.take().is_some(),
            Self::Uninitialized | Self::Hidden { .. } | Self::Reopening { .. } => false,
        }
    }
}

type WindowRequest = Box<dyn FnOnce(&mut Window, &mut App)>;

pub struct Desktop<T: DesktopView> {
    prefs: WindowPrefs,
    material: WindowMaterial,
    placement: Option<Placement>,
    screens: Vec<Screen>,
    view: Option<Entity<T>>,
    main: MainWindowState,
    browsers: HashMap<AnyWindowHandle, WeakEntity<T>>,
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
    fn in_pip(&self, cx: &App) -> bool;
    fn window_hidden(&mut self, window: &Window, cx: &mut Context<Self>);
    fn all_windows_hidden(cx: &mut App);
    fn open_target(&mut self, target: links::Target, window: &mut Window, cx: &mut Context<Self>);
}

#[cfg(unix)]
fn listen_for_terminal_exit(cx: &mut App) {
    use std::io::{self, IsTerminal};
    use async_signal::{Signal, Signals};
    use futures_util::StreamExt;

    if !io::stdin().is_terminal() && !io::stdout().is_terminal() && !io::stderr().is_terminal() {
        return;
    }
    let mut signals = match Signals::new([Signal::Int, Signal::Hup]) {
        Ok(signals) => signals,
        Err(error) => {
            eprintln!("无法监听终端退出信号：{error}");
            return;
        }
    };
    cx.spawn(async move |cx| {
        if let Some(Ok(_)) = signals.next().await {
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

impl<T: DesktopView> Desktop<T> {
    pub fn open(
        cx: &mut App,
        prefs: WindowPrefs,
        material: WindowMaterial,
        placement: Option<Placement>,
        background: bool,
        build: impl FnOnce(&mut Window, &mut App) -> Entity<T> + 'static,
    ) -> Task<Result<()>> {
        #[cfg(target_os = "linux")]
        WaylandCapabilities::init(cx);
        cx.set_global(Self {
            prefs,
            material,
            placement,
            screens: Screen::all(cx),
            view: None,
            main: MainWindowState::Uninitialized,
            browsers: HashMap::new(),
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
                |session, cx| {
                    let desktop = cx.global::<Self>();
                    if !desktop.tray.current_session(session) {
                        return;
                    }
                    if desktop.main.has_pending_hide() {
                        Self::finish_hide(cx);
                    } else if !desktop.tray.is_online() {
                        Self::recover_main(cx);
                    }
                },
                #[cfg(windows)]
                T::tray_menu_is_dark,
            ),
        });
        cx.on_action(|_: &Quit, cx| cx.quit());
        #[cfg(unix)]
        listen_for_terminal_exit(cx);
        Self::attach(cx, background, build)
    }

    fn set_main_state(next: MainWindowState, cx: &mut App) -> MainWindowState {
        #[cfg(target_os = "linux")]
        if cx.compositor_name() == "Wayland" {
            let attached = match &next {
                MainWindowState::Shown { handle, .. } => Some(*handle),
                MainWindowState::Uninitialized
                | MainWindowState::Hidden { .. }
                | MainWindowState::Reopening { .. } => None,
            };
            wayland::sync_main(attached, Self::show, cx);
        }
        std::mem::replace(&mut cx.global_mut::<Self>().main, next)
    }

    fn promote_retained_to_shown(target: AnyWindowHandle, cx: &mut App) -> bool {
        let previous =
            std::mem::replace(&mut cx.global_mut::<Self>().main, MainWindowState::Uninitialized);
        match previous {
            MainWindowState::Hidden {
                backing: HiddenBacking::Retained { handle, _observers },
                ..
            } if handle == target => {
                Self::set_main_state(
                    MainWindowState::Shown { handle, _observers, pending_hide: None },
                    cx,
                );
                true
            }
            previous => {
                cx.global_mut::<Self>().main = previous;
                false
            }
        }
    }

    fn attach(
        cx: &mut App,
        background: bool,
        build: impl FnOnce(&mut Window, &mut App) -> Entity<T> + 'static,
    ) -> Task<Result<()>> {
        let desktop = cx.global::<Self>();
        let mut options =
            Self::window_options(desktop, desktop.placement.as_ref(), WindowMode::Browser, None, cx);
        #[cfg(target_os = "linux")]
        let position = match options.window_bounds {
            Some(gpui_kit::WindowBounds::Windowed(bounds))
                if cx.compositor_name() == "X11" && desktop.placement.is_some() =>
            {
                Some(bounds.origin)
            }
            _ => None,
        };
        options.inactive_frame_interval = None;
        if background {
            options.focus = false;
            options.show = false;
        }
        #[cfg(target_os = "macos")]
        {
            options.show = false;
        }
        let opening = gpui_kit::open_window(options, cx, move |window, cx| {
            #[cfg(target_os = "macos")]
            if !background {
                native_window::present_after_draw(window, cx);
            }
            let view = build(window, cx);
            let observers = view.update(cx, |view, cx| {
                view.attach_window(window, cx);
                [
                    cx.observe_window_bounds(window, |_, window, cx| {
                        Self::capture_after_resize(window, cx)
                    }),
                    window.observe_window_display(|window, cx| window.defer(cx, fit_window)),
                    cx.observe_window_activation(window, |_, window, cx| {
                        if cfg!(target_os = "macos") && window.is_window_active() {
                            let handle = window.window_handle();
                            if matches!(
                                cx.global::<Self>().main,
                                MainWindowState::Hidden {
                                    backing: HiddenBacking::Retained { handle: retained, .. },
                                    ..
                                } if retained == handle
                            ) {
                                Self::leaving_tray(cx);
                                Self::promote_retained_to_shown(handle, cx);
                            }
                        }
                        Self::refresh_tray(cx);
                    }),
                    window.observe_window_visibility(|visibility, window, cx| {
                        if visibility.is_visible() {
                            cx.global_mut::<Self>().main.clear_pending_hide();
                        } else if Self::minimize_to_tray(window, cx)
                            && native_window::is_minimized(window, cx)
                        {
                            Self::request_hide(window, cx);
                        }
                        Self::refresh_tray(cx);
                    }),
                ]
            });
            cx.global_mut::<Self>().view = Some(view.clone());
            let previous = Self::set_main_state(
                MainWindowState::Shown {
                    handle: window.window_handle(),
                    _observers: observers,
                    pending_hide: None,
                },
                cx,
            );
            if let MainWindowState::Reopening { queued, .. } = previous {
                window.defer(cx, move |window, cx| {
                    for request in queued {
                        request(window, cx);
                    }
                    cx.activate(true);
                    Self::refresh_tray(cx);
                });
            }
            window.on_window_should_close(cx, Self::should_close);
            #[cfg(target_os = "linux")]
            if let Some(origin) = position {
                let _ = geometry::place_x11(window, origin, cx);
            }
            view
        });
        cx.spawn(async move |cx| {
            opening.await?;
            cx.update(Self::refresh_tray);
            Ok(())
        })
    }

    fn window_options(
        desktop: &Self,
        placement: Option<&Placement>,
        mode: WindowMode,
        display: Option<gpui_kit::DisplayId>,
        cx: &App,
    ) -> WindowOptions {
        let (bounds, display_id, min_size) =
            geometry::restore(&desktop.screens, placement, mode, display);
        let wayland = cfg!(target_os = "linux") && cx.compositor_name() == "Wayland";
        let system = desktop.prefs.uses_system_titlebar(cx);
        let (defaults, decorations) = if system {
            (WindowOptions::default(), WindowDecorations::Server)
        } else if wayland {
            (TitleBar::window_options(), WindowDecorations::Client)
        } else {
            (TitleBar::window_options(), WindowDecorations::Automatic)
        };
        let mut options = WindowOptions {
            window_bounds: Some(bounds),
            display_id,
            window_min_size: Some(min_size),
            window_decorations: Some(decorations),
            app_id: Some(desktop_id()),
            window_background: desktop.material.background_appearance(),
            ..defaults
        };
        options.titlebar.get_or_insert_default().title = Some(APP_NAME.into());
        options
    }

    pub fn open_browser(
        origin: &Window,
        mode: WindowMode,
        cx: &mut App,
        build: impl FnOnce(&mut Window, &mut App) -> Entity<T> + 'static,
    ) -> Task<Result<()>> {
        let options = Self::window_options(
            cx.global::<Self>(),
            None,
            mode,
            origin.display(cx).map(|screen| screen.id()),
            cx,
        );
        let opening = gpui_kit::open_window(options, cx, move |window, cx| {
            Self::leaving_tray(cx);
            let view = build(window, cx);
            view.update(cx, |view, cx| view.attach_window(window, cx));
            cx.global_mut::<Self>()
                .browsers
                .insert(window.window_handle(), view.downgrade());
            window.on_window_should_close(cx, Self::should_close);
            view
        });
        cx.spawn(async move |cx| {
            let (handle, _) = opening.await?;
            cx.update(|cx| {
                let _ = handle.update(cx, |_, window, _| window.activate_window());
            });
            Ok(())
        })
    }

    pub fn draws_custom_titlebar(window: &Window, cx: &App) -> bool {
        if cfg!(target_os = "linux") {
            matches!(window.window_decorations(), Decorations::Client { .. })
        } else {
            !cx.global::<Self>().prefs.uses_system_titlebar(cx)
        }
    }

    #[cfg(windows)]
    pub fn set_system_titlebar(enabled: bool, cx: &mut App) {
        cx.global_mut::<Self>().prefs.system_titlebar = enabled;
        cx.defer(|cx| {
            let desktop = cx.global::<Self>();
            let decorations = if desktop.prefs.uses_system_titlebar(cx) {
                WindowDecorations::Server
            } else {
                WindowDecorations::Automatic
            };
            let windows: Vec<_> = desktop
                .main
                .handle()
                .into_iter()
                .chain(desktop.browsers.keys().copied())
                .collect();
            for handle in windows {
                let _ = handle.update(cx, |_, window, _| window.request_decorations(decorations));
            }
            cx.refresh_windows();
        });
    }

    pub fn apply_window_material(window: &mut Window, material: WindowMaterial, dark: bool) {
        #[cfg(windows)]
        {
            if native_window::material_style_changed(window, material) {
                window.set_background_appearance(material.background_appearance());
            }
            native_window::apply_window_material(window, material, dark);
        }
        #[cfg(not(windows))]
        {
            let _ = (window, material, dark);
        }
    }

    pub fn set_window_material(material: WindowMaterial, dark: bool, cx: &mut App) {
        if !cfg!(windows) {
            return;
        }
        let handles = {
            let desktop = cx.global_mut::<Self>();
            desktop.material = material;
            desktop
                .main
                .handle()
                .into_iter()
                .chain(desktop.browsers.keys().copied())
                .collect::<Vec<_>>()
        };
        for handle in handles {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| {
                    Self::apply_window_material(window, material, dark);
                });
            });
        }
        cx.refresh_windows();
    }

    pub fn set_window_behavior(prefs: WindowPrefs, cx: &mut App) {
        let desktop = cx.global_mut::<Self>();
        desktop.prefs.close = prefs.close;
        desktop.prefs.minimize = prefs.minimize;
        if desktop.prefs.tray != prefs.tray {
            desktop.prefs.tray = prefs.tray;
            Self::refresh_tray(cx);
        }
    }

    pub fn show(cx: &mut App) {
        cx.spawn(async move |cx| cx.update(Self::activate_main)).detach();
    }

    pub fn present(cx: &mut App, f: impl FnOnce(&mut T, &mut Window, &mut Context<T>) + 'static) {
        Self::show_window(cx, move |window, cx| {
            window.activate_window();
            Self::update_view(window, cx, f);
        });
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

    fn show_window(cx: &mut App, open: impl FnOnce(&mut Window, &mut App) + 'static) {
        if cx.try_global::<Self>().is_none() {
            return;
        }
        let desktop = cx.global_mut::<Self>();
        desktop.main.clear_pending_hide();
        match &mut desktop.main {
            MainWindowState::Reopening { queued, .. } => {
                queued.push(Box::new(open));
                return;
            }
            MainWindowState::Hidden { backing: HiddenBacking::Detached, intent } => {
                let intent = *intent;
                let Some(view) = desktop.view.clone() else {
                    return;
                };
                let screens = Screen::all(cx);
                cx.global_mut::<Self>().screens = screens;
                Self::set_main_state(
                    MainWindowState::Reopening { intent, queued: vec![Box::new(open)] },
                    cx,
                );
                let opening = Self::attach(cx, false, move |_, _| view);
                cx.spawn(async move |cx| {
                    if let Err(error) = opening.await {
                        cx.update(|cx| {
                            if let MainWindowState::Reopening { intent, .. } = &cx.global::<Self>().main
                            {
                                let intent = *intent;
                                Self::set_main_state(
                                    MainWindowState::Hidden { backing: HiddenBacking::Detached, intent },
                                    cx,
                                );
                            }
                            eprintln!("无法显示主窗口：{error:#}");
                        });
                    }
                })
                .detach();
                return;
            }
            MainWindowState::Uninitialized => return,
            MainWindowState::Shown { .. }
            | MainWindowState::Hidden { backing: HiddenBacking::Retained { .. }, .. } => {}
        }
        Self::restore_window(cx, open);
    }

    fn restore_window(cx: &mut App, open: impl FnOnce(&mut Window, &mut App)) {
        let (handle, was_hidden) = match &cx.global::<Self>().main {
            MainWindowState::Shown { handle, .. } => (Some(*handle), false),
            MainWindowState::Hidden {
                backing: HiddenBacking::Retained { handle, .. }, ..
            } => (Some(*handle), true),
            MainWindowState::Uninitialized
            | MainWindowState::Hidden { backing: HiddenBacking::Detached, .. }
            | MainWindowState::Reopening { .. } => (None, false),
        };
        if let Some(handle) = handle
            && handle
                .update(cx, |_, window, cx| {
                    Self::leaving_tray(cx);
                    if !native_window::restore(window, was_hidden, cx) {
                        eprintln!("无法恢复主窗口");
                        return;
                    }
                    if was_hidden {
                        Self::promote_retained_to_shown(handle, cx);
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
                Self::update_view(window, cx, |view, window, cx| view.open_target(target, window, cx));
            }
        });
    }

    fn needs_tray(&self) -> bool {
        self.main.needs_tray(self.prefs.tray)
    }

    pub fn refresh_tray(cx: &mut App) {
        if cx
            .try_global::<Self>()
            .is_some_and(|desktop| desktop.needs_tray() || desktop.tray.is_requested())
        {
            cx.defer(|cx| {
                let content = cx
                    .global::<Self>()
                    .needs_tray()
                    .then(|| T::tray_content(Self::main_frontmost(cx), cx));
                cx.global_mut::<Self>().tray.update(content);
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
            let _ = handle
                .update(cx, |_, window, cx| Self::hide_main(window, CloseBehavior::KeepRunning, cx));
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

    fn minimize_to_tray(window: &Window, cx: &App) -> bool {
        let desktop = cx.global::<Self>();
        desktop.prefs.minimize == MinimizeTarget::Tray
            && desktop.main.shown() == Some(window.window_handle())
            && desktop.view.as_ref().is_some_and(|view| !view.read(cx).in_pip(cx))
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub fn minimize_window(window: &mut Window, cx: &mut App) {
        if Self::minimize_to_tray(window, cx) {
            Self::request_hide(window, cx);
        } else {
            window.minimize_window();
        }
    }

    fn request_hide(window: &mut Window, cx: &mut App) {
        let desktop = cx.global::<Self>();
        if desktop.main.has_pending_hide() {
            return;
        }
        if desktop.tray.is_online() {
            Self::hide_main(window, CloseBehavior::KeepRunning, cx);
            return;
        }
        let timeout = cx.background_executor().timer(TRAY_START_TIMEOUT);
        let task = cx.spawn(async move |cx| {
            timeout.await;
            cx.update(Self::finish_hide);
        });
        if let MainWindowState::Shown { pending_hide, .. } = &mut cx.global_mut::<Self>().main {
            *pending_hide = Some(task);
        }
        Self::refresh_tray(cx);
    }

    fn finish_hide(cx: &mut App) {
        let desktop = cx.global_mut::<Self>();
        if !desktop.main.clear_pending_hide() {
            return;
        }
        if let Some(handle) = desktop.main.shown() {
            let _ = handle.update(cx, |_, window, cx| {
                if cx.global::<Self>().tray.is_online() {
                    Self::hide_main(window, CloseBehavior::KeepRunning, cx);
                } else if window.is_visible() {
                    window.minimize_window();
                }
            });
        }
        Self::refresh_tray(cx);
    }

    fn close_managed(window: &mut Window, cx: &mut App) {
        let handle = window.window_handle();
        let Some(desktop) = cx.try_global::<Self>() else {
            return;
        };
        if desktop.main.handle() == Some(handle) {
            if desktop.prefs.close == CloseBehavior::KeepRunning {
                Self::request_hide(window, cx);
            } else if !desktop.browsers.is_empty() {
                Self::hide_main(window, CloseBehavior::Quit, cx);
            } else {
                Self::remember(window, cx);
                cx.defer(|cx| cx.quit());
            }
        } else if let Some(view) = cx.global_mut::<Self>().browsers.remove(&handle) {
            let _ = view.update(cx, |view, cx| view.prepare_window_close(window, cx));
            window.remove_window();
            let desktop = cx.global::<Self>();
            if desktop.main.shown().is_none() && desktop.browsers.is_empty() {
                if desktop.main.keeps_running() {
                    Self::all_windows_hidden(cx);
                } else {
                    cx.defer(|cx| cx.quit());
                }
            }
        }
    }

    fn leaving_tray(cx: &mut App) {
        let desktop = cx.global::<Self>();
        if cfg!(target_os = "macos") && desktop.main.keeps_running() && desktop.browsers.is_empty() {
            cx.set_activation_policy(gpui_kit::ActivationPolicy::Regular);
        }
    }

    fn all_windows_hidden(cx: &mut App) {
        #[cfg(target_os = "macos")]
        cx.set_activation_policy(gpui_kit::ActivationPolicy::Accessory);
        T::all_windows_hidden(cx);
    }

    fn hide_main(window: &mut Window, behavior: CloseBehavior, cx: &mut App) {
        Self::remember(window, cx);
        Self::save(cx);
        let intent = HideIntent::from(behavior);
        let next = if cfg!(target_os = "linux") && cx.compositor_name() == "Wayland" {
            window.remove_window();
            MainWindowState::Hidden { backing: HiddenBacking::Detached, intent }
        } else {
            if !native_window::hide(window, cx) {
                eprintln!("无法隐藏主窗口");
                return;
            }
            let handle = window.window_handle();
            let previous = Self::set_main_state(MainWindowState::Uninitialized, cx);
            match previous {
                MainWindowState::Shown { _observers, .. }
                | MainWindowState::Hidden {
                    backing: HiddenBacking::Retained { _observers, .. },
                    ..
                } => MainWindowState::Hidden {
                    backing: HiddenBacking::Retained { handle, _observers },
                    intent,
                },
                MainWindowState::Uninitialized
                | MainWindowState::Hidden { backing: HiddenBacking::Detached, .. }
                | MainWindowState::Reopening { .. } => {
                    MainWindowState::Hidden { backing: HiddenBacking::Detached, intent }
                }
            }
        };
        Self::set_main_state(next, cx);
        Self::update_view(window, cx, |view, window, cx| view.window_hidden(window, cx));
        cx.global_mut::<Self>()._capture = None;
        if cx.global::<Self>().browsers.is_empty() {
            Self::all_windows_hidden(cx);
        }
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
            let placement = Placement::capture(window, cx, &desktop.screens, desktop.placement.as_ref());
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
pub(crate) fn remove_appimage_associations(
    image: &std::path::Path,
    launch_path: &std::path::Path,
) -> std::io::Result<()> {
    let _write = MIME_ASSOCIATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let images = [image, launch_path];
    let links = links::remove_appimage_entry(&images);
    let videos = video::remove_appimage_entry(&images);
    links.and(videos)
}

#[cfg(test)]
mod tests {
    use serde_json::{from_value, json, to_value};

    use super::{CloseBehavior, WindowPrefs};

    #[test]
    fn explicit_window_controls_migrate_to_desktop_layout() {
        let prefs: WindowPrefs = from_value(json!({ "controls": "show" })).unwrap();
        assert_eq!(prefs.controls, super::WindowControls::Auto);
        assert_eq!(to_value(prefs).unwrap()["controls"], "auto");
    }

    #[test]
    fn preserves_legacy_close_setting() {
        for (value, expected) in [(true, CloseBehavior::KeepRunning), (false, CloseBehavior::Quit)] {
            let prefs: WindowPrefs = from_value(json!({ "minimize_on_close": value })).unwrap();
            assert_eq!(prefs.close, expected);
            assert_eq!(to_value(prefs).unwrap()["minimize_on_close"], value);
        }
    }

    #[test]
    fn tray_follows_window_lifetime_unless_pinned() {
        use super::{HiddenBacking, HideIntent, MainWindowState};
        let keep_running = MainWindowState::Hidden {
            backing: HiddenBacking::Detached,
            intent: HideIntent::KeepRunning,
        };
        let quit_when_idle = MainWindowState::Hidden {
            backing: HiddenBacking::Detached,
            intent: HideIntent::QuitWhenIdle,
        };
        let reopening = MainWindowState::Reopening {
            intent: HideIntent::KeepRunning,
            queued: Vec::new(),
        };
        for pinned in [false, true] {
            assert_eq!(quit_when_idle.needs_tray(pinned), pinned);
            assert!(keep_running.needs_tray(pinned));
            assert!(reopening.needs_tray(pinned));
            assert_eq!(MainWindowState::Uninitialized.needs_tray(pinned), pinned);
        }
        assert!(!quit_when_idle.keeps_running());
        assert!(keep_running.keeps_running());
        assert!(reopening.keeps_running());
    }

    #[test]
    fn minimize_destination_is_independent_of_close_and_tray_preferences() {
        use super::MinimizeTarget;
        let mut prefs: WindowPrefs = from_value(json!({ "minimize_on_close": true })).unwrap();
        assert_eq!(prefs.minimize, MinimizeTarget::Taskbar);
        prefs.minimize = MinimizeTarget::Tray;
        prefs.close = CloseBehavior::Quit;
        let saved: WindowPrefs = from_value(to_value(prefs).unwrap()).unwrap();
        assert_eq!(saved.minimize, MinimizeTarget::Tray);
        assert_eq!(saved.close, CloseBehavior::Quit);
        assert!(!saved.tray);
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
