mod geometry;
#[cfg(any(target_os = "linux", windows))]
pub(crate) mod links;
mod tray;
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
    AnyWindowHandle, App, Decorations, Entity, Global, Result, Subscription, Task, WeakEntity, Window,
    WindowBounds, WindowDecorations, WindowOptions, component::TitleBar, prelude::*,
};
use serde::{Deserialize, Serialize};

use crate::{APP_NAME, MainView};
use geometry::{Placement, Screen};
#[cfg(target_os = "linux")]
pub(crate) use geometry::place_x11;

const GEOMETRY_SETTLE: Duration = Duration::from_millis(120);

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct WindowPrefs {
    pub(crate) system_titlebar: bool,
    pub(crate) tray: bool,
    pub(crate) minimize_on_close: bool,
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

struct Desktop {
    prefs: WindowPrefs,
    placement: Option<Placement>,
    screens: Vec<Screen>,
    view: Option<Entity<MainView>>,
    window: Option<AnyWindowHandle>,
    browsers: HashMap<AnyWindowHandle, WeakEntity<MainView>>,
    tray_online: Option<Arc<AtomicBool>>,
    _window_geometry: Option<[Subscription; 2]>,
    _capture: Option<Task<()>>,
    _displays: Option<Subscription>,
    _quit: Option<Subscription>,
    _tray: Option<Task<()>>,
}

impl Global for Desktop {}

pub(crate) fn open(
    cx: &mut App,
    prefs: WindowPrefs,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<MainView>,
) -> Result<()> {
    cx.set_global(Desktop {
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
            cx.global_mut::<Desktop>().screens = Screen::all(cx);
        })),
        _quit: Some(cx.on_app_quit(|cx| {
            let handle = cx.global::<Desktop>().window;
            if let Some(handle) = handle {
                let _ = handle.update(cx, |_, window, cx| remember(window, cx));
            }
            save(cx);
            async {}
        })),
        _tray: None,
    });
    attach(cx, build)?;
    if prefs.tray {
        cx.global_mut::<Desktop>()._tray = Some(tray::start(cx));
    }
    Ok(())
}

fn attach(
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<MainView>,
) -> Result<()> {
    let desktop = cx.global::<Desktop>();
    let place_x11 =
        cfg!(target_os = "linux") && cx.compositor_name() == "X11" && desktop.placement.is_some();
    let mut options = window_options(desktop, desktop.placement.as_ref());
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
                cx.observe_window_bounds(window, |_, window, cx| capture_after_resize(window, cx)),
                window.observe_window_display(|window, cx| window.defer(cx, fit_window)),
            ]
        }));
        window.on_window_should_close(cx, should_close);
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
    let desktop = cx.global_mut::<Desktop>();
    desktop.window = Some(handle);
    desktop.view = Some(view);
    desktop._window_geometry = geometry_subscriptions;
    Ok(())
}

fn window_options(desktop: &Desktop, placement: Option<&Placement>) -> WindowOptions {
    let (bounds, display_id, min_size) = geometry::restore(&desktop.screens, placement);
    let (defaults, decorations) = if desktop.prefs.system_titlebar {
        (WindowOptions::default(), WindowDecorations::Server)
    } else {
        (TitleBar::window_options(), WindowDecorations::Client)
    };
    let mut options = WindowOptions {
        window_bounds: Some(bounds),
        display_id,
        window_min_size: Some(min_size),
        window_decorations: Some(decorations),
        app_id: Some("giligili".into()),
        ..defaults
    };
    options.titlebar.get_or_insert_default().title = Some(APP_NAME.into());
    options
}

pub(crate) fn open_browser(cx: &mut App) -> Result<()> {
    let options = window_options(cx.global::<Desktop>(), None);
    let (handle, view) = gpui_kit::open_window(options, cx, |window, cx| {
        let view = cx.new(|cx| MainView::new(None, false, window, cx));
        view.update(cx, |view, cx| view.attach_window(window, cx));
        window.on_window_should_close(cx, should_close);
        view
    })?;
    cx.global_mut::<Desktop>().browsers.insert(handle, view.downgrade());
    let _ = handle.update(cx, |_, window, _| window.activate_window());
    Ok(())
}

pub(crate) fn titlebar(window: &Window, cx: &App) -> Option<TitleBar> {
    let system_titlebar = cx.global::<Desktop>().prefs.system_titlebar;
    let custom_titlebar = if cfg!(target_os = "linux") {
        matches!(window.window_decorations(), Decorations::Client { .. })
    } else {
        !system_titlebar
    };
    if window.is_fullscreen() || !custom_titlebar {
        return None;
    }
    Some(
        TitleBar::new()
            .on_close_window(|_, window, cx| {
                if should_close(window, cx) {
                    window.remove_window();
                }
            })
            .when(cfg!(target_os = "macos"), |bar| {
                bar.bg(gpui_kit::transparent_black()).border_0()
            })
            .when(system_titlebar, |bar| bar.child(APP_NAME)),
    )
}

pub(crate) fn set_minimize_on_close(enable: bool, cx: &mut App) {
    cx.global_mut::<Desktop>().prefs.minimize_on_close = enable;
}

pub(crate) fn show(cx: &mut App) {
    show_window(cx, |window, _| window.activate_window());
}

fn show_window(cx: &mut App, open: impl FnOnce(&mut Window, &mut App)) {
    let Some(desktop) = cx.try_global::<Desktop>() else {
        return;
    };
    if desktop.window.is_none() && let Some(view) = desktop.view.clone() {
        cx.global_mut::<Desktop>().screens = Screen::all(cx);
        if let Err(error) = attach(cx, |_, _| view) {
            eprintln!("无法显示主窗口：{error:#}");
        }
    }
    if let Some(handle) = cx.global::<Desktop>().window {
        let _ = handle.update(cx, |_, window, cx| open(window, cx));
        cx.activate(true);
    }
}

#[cfg(any(target_os = "linux", windows))]
fn open_activation(mut activation: links::Activation, cx: &mut App) {
    show_window(cx, move |window, cx| {
        activation.focus(window);
        if let (Some(target), Some(view)) = (activation.target, cx.global::<Desktop>().view.clone()) {
            view.update(cx, |view, cx| view.open_link_target(&target, window, cx));
        }
    });
}

fn toggle(cx: &mut App) {
    let handle = cx.global::<Desktop>().window;
    if let Some(handle) = handle {
        let _ = handle.update(cx, |_, window, cx| {
            if window.visibility().is_visible() {
                hide(window, cx);
                window.remove_window();
            } else {
                window.activate_window();
            }
        });
    } else {
        show(cx);
    }
}

fn should_close(window: &mut Window, cx: &mut App) -> bool {
    let desktop = cx.global::<Desktop>();
    let keep_tray = desktop.prefs.minimize_on_close
        && desktop
            .tray_online
            .as_ref()
            .is_some_and(|online| online.load(Ordering::Acquire));
    let handle = window.window_handle();
    if desktop.window != Some(handle) {
        if let Some(view) = cx.global_mut::<Desktop>().browsers.remove(&handle) {
            let _ = view.update(cx, |view, cx| view.prepare_window_close(window, cx));
        }
        let desktop = cx.global::<Desktop>();
        if desktop.window.is_none() && desktop.browsers.is_empty() && !keep_tray {
            cx.defer(|cx| cx.quit());
        }
        return true;
    }
    if keep_tray || !desktop.browsers.is_empty() {
        hide(window, cx);
        true
    } else {
        remember(window, cx);
        cx.defer(|cx| cx.quit());
        false
    }
}

fn hide(window: &mut Window, cx: &mut App) {
    remember(window, cx);
    save(cx);
    let desktop = cx.global_mut::<Desktop>();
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
                if remember(window, cx) {
                    save(cx);
                }
            });
        });
    });
    cx.global_mut::<Desktop>()._capture = Some(capture);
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

fn remember(window: &Window, cx: &mut App) -> bool {
    let desktop = cx.global::<Desktop>();
    if desktop.placement.is_none() || window.visibility().is_visible() {
        let placement =
            Placement::capture(window, cx, &desktop.screens, desktop.placement.as_ref());
        if desktop.placement.as_ref() != Some(&placement) {
            cx.global_mut::<Desktop>().placement = Some(placement);
            return true;
        }
    }
    false
}

fn save(cx: &App) {
    if let Some(placement) = &cx.global::<Desktop>().placement
        && let Err(error) = placement.save()
    {
        eprintln!("无法保存窗口位置：{error}");
    }
}
