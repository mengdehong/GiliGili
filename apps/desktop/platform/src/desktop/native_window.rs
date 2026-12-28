use gpui_kit::{App, Bounds, Pixels, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub fn pip_bounds(window: &Window) -> Bounds<Pixels> {
    #[cfg(target_os = "macos")]
    if let Some(native) = ns_window(window) {
        return appkit_bounds(native.frame());
    }
    window.bounds()
}

pub fn pip_work_area(window: &Window, cx: &App) -> Option<Bounds<Pixels>> {
    #[cfg(target_os = "macos")]
    if let Some(screen) = ns_window(window).and_then(|native| native.screen()) {
        return Some(appkit_bounds(screen.visibleFrame()));
    }
    window.display(cx).map(|display| display.visible_bounds())
}

pub fn set_pip_bounds(window: &mut Window, bounds: Bounds<Pixels>, cx: &App) {
    #[cfg(target_os = "macos")]
    if let Some(native) = ns_window(window) {
        use objc2_foundation::{NSPoint, NSRect, NSSize};
        let frame = NSRect::new(
            NSPoint::new(f64::from(f32::from(bounds.left())), -f64::from(f32::from(bounds.bottom()))),
            NSSize::new(
                f64::from(f32::from(bounds.size.width)),
                f64::from(f32::from(bounds.size.height)),
            ),
        );
        cx.foreground_executor()
            .spawn(async move { native.setFrame_display(frame, true) })
            .detach();
        return;
    }
    #[cfg(windows)]
    if let Some(hwnd) = hwnd(window) {
        use windows_sys::Win32::{
            Foundation::{POINT, RECT},
            Graphics::Gdi::ClientToScreen,
            UI::WindowsAndMessaging::{
                GetWindowRect, IsWindow, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
            },
        };

        let mut outer = RECT::default();
        let mut client = POINT::default();
        if unsafe { GetWindowRect(hwnd, &mut outer) != 0 && ClientToScreen(hwnd, &mut client) != 0 } {
            let scale = window.scale_factor();
            let coordinate = |value| (f32::from(value) * scale).round() as i32;
            let width = coordinate(bounds.size.width)
                + (outer.right - outer.left - coordinate(window.viewport_size().width));
            let height = coordinate(bounds.size.height)
                + (outer.bottom - outer.top - coordinate(window.viewport_size().height));
            let x = coordinate(bounds.left()) + outer.left - client.x;
            let y = coordinate(bounds.top()) + outer.top - client.y;
            cx.foreground_executor()
                .spawn(async move {
                    if unsafe { IsWindow(hwnd) } != 0 {
                        unsafe {
                            SetWindowPos(
                                hwnd,
                                std::ptr::null_mut(),
                                x,
                                y,
                                width,
                                height,
                                SWP_NOACTIVATE | SWP_NOZORDER,
                            )
                        };
                    }
                })
                .detach();
            return;
        }
    }
    #[cfg(target_os = "linux")]
    if super::geometry::configure_x11(window, bounds.origin, Some(bounds.size), cx).is_some() {
        return;
    }
    window.resize(bounds.size);
}

#[cfg(target_os = "macos")]
fn appkit_bounds(rect: objc2_foundation::NSRect) -> Bounds<Pixels> {
    use gpui_kit::{point, px, size};
    Bounds::new(
        point(px(rect.origin.x as f32), px(-(rect.origin.y + rect.size.height) as f32)),
        size(px(rect.size.width as f32), px(rect.size.height as f32)),
    )
}

#[cfg(windows)]
pub fn minimize_without_activation(window: &Window) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_SHOWMINNOACTIVE, ShowWindowAsync};

    if let Ok(handle) = HasWindowHandle::window_handle(window)
        && let RawWindowHandle::Win32(handle) = handle.as_raw()
    {
        unsafe { ShowWindowAsync(handle.hwnd.get() as _, SW_SHOWMINNOACTIVE) };
    }
}

#[cfg(target_os = "macos")]
use objc2_app_kit::{
    NSAnimatablePropertyContainer as _, NSAnimationContext, NSWindow, NSWindowAnimationBehavior,
};

#[cfg(target_os = "macos")]
fn ns_window(window: &Window) -> Option<impl std::ops::Deref<Target = NSWindow> + use<>> {
    let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw() else {
        return None;
    };
    let view = unsafe { handle.ns_view.cast::<objc2_app_kit::NSView>().as_ref() };
    view.window()
}

#[cfg(target_os = "macos")]
pub fn present_in_background(window: &Window, cx: &mut App) {
    window.defer(cx, |window, _| {
        if let Some(native) = ns_window(window) {
            native.setAnimationBehavior(NSWindowAnimationBehavior::None);
            native.setIgnoresMouseEvents(true);
            native.setHasShadow(false);
            native.setAlphaValue(1. / 255.);
            native.setLevel(objc2_app_kit::NSFloatingWindowLevel);
            use objc2_app_kit::NSWindowCollectionBehavior as Behavior;
            native.setCollectionBehavior(
                Behavior::IgnoresCycle | Behavior::CanJoinAllSpaces | Behavior::FullScreenAuxiliary,
            );
            native.orderFrontRegardless();
        }
    });
}

#[cfg(target_os = "macos")]
pub(super) fn present_after_draw(window: &Window, cx: &mut App) {
    window.defer(cx, |window, _| {
        if let Some(native) = ns_window(window) {
            native.setAnimationBehavior(NSWindowAnimationBehavior::None);
            native.makeKeyAndOrderFront(None);
        } else {
            window.activate_window();
        }
    });
}

#[cfg(target_os = "macos")]
pub(super) fn is_minimized(window: &Window, _: &App) -> bool {
    ns_window(window).is_some_and(|window| window.isMiniaturized())
}

#[cfg(target_os = "macos")]
pub(super) fn hide(window: &Window, cx: &App) -> bool {
    let Some(window) = ns_window(window) else {
        return false;
    };
    cx.foreground_executor()
        .spawn(async move { window.orderOut(None) })
        .detach();
    true
}

#[cfg(target_os = "macos")]
pub fn hide_after_transition(window: &Window, cx: &App) {
    if let Some(window) = ns_window(window) {
        cx.foreground_executor()
            .spawn(async move {
                without_order_animation(&window, || window.orderOut(None));
                window.setAlphaValue(1.);
            })
            .detach();
    }
}

#[cfg(target_os = "macos")]
pub fn activate_for_transition(window: &Window, duration: std::time::Duration, cx: &App) {
    let Some(native) = ns_window(window).filter(|_| !cx.reduce_motion() && !duration.is_zero()) else {
        window.activate_window();
        return;
    };
    cx.foreground_executor()
        .spawn(async move {
            if !native.isVisible() && !native.isMiniaturized() {
                native.setAlphaValue(0.);
                if let Some(view) = native.contentView() {
                    view.setNeedsDisplay(true);
                }
                without_order_animation(&native, || native.makeKeyAndOrderFront(None));
            } else {
                native.makeKeyAndOrderFront(None);
            }
        })
        .detach();
}

#[cfg(target_os = "macos")]
pub fn restore_window_opacity(window: &Window, cx: &App) {
    if let Some(window) = ns_window(window) {
        cx.foreground_executor()
            .spawn(async move { restore_opacity(&window) })
            .detach();
    }
}

#[cfg(target_os = "macos")]
fn restore_opacity(window: &NSWindow) {
    let changes = block2::RcBlock::new(|context: std::ptr::NonNull<NSAnimationContext>| {
        unsafe { context.as_ref() }.setDuration(0.);
        window.animator().setAlphaValue(1.);
    });
    NSAnimationContext::runAnimationGroup(&changes);
}

#[cfg(target_os = "macos")]
fn without_order_animation(window: &NSWindow, order: impl FnOnce()) {
    let animation = window.animationBehavior();
    window.setAnimationBehavior(NSWindowAnimationBehavior::None);
    order();
    window.setAnimationBehavior(animation);
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy)]
pub enum WindowTransition {
    In,
    Out,
}

#[cfg(target_os = "macos")]
pub fn transition_window(
    window: &Window,
    parent: Option<&Window>,
    transition: WindowTransition,
    duration: std::time::Duration,
    cx: &App,
) -> gpui_kit::Task<()> {
    use block2::RcBlock;
    use objc2_quartz_core::{
        CAMediaTimingFunction, kCAMediaTimingFunctionEaseInEaseOut, kCAMediaTimingFunctionEaseOut,
    };

    let window = ns_window(window);
    let parent = parent.and_then(ns_window);
    let animate = !cx.reduce_motion() && !duration.is_zero();
    cx.foreground_executor().spawn(async move {
        if matches!(transition, WindowTransition::Out)
            && (!animate || window.is_none())
            && let Some(parent) = parent.as_deref()
        {
            restore_opacity(parent);
        }
        let Some(window) = window else { return };
        let visible_parent = parent
            .as_deref()
            .filter(|parent| parent.isVisible() && !parent.isMiniaturized());
        let parent_fade = match transition {
            WindowTransition::In => visible_parent.map(|parent| (parent, 0.)),
            WindowTransition::Out => parent.as_deref().map(|parent| (parent, 1.)),
        };
        let frame = window.frame();
        let player_frame = (|| {
            let parent = visible_parent.filter(|_| animate)?;
            let screen = window.screen()?;
            if parent.screen()?.frame() != screen.frame() {
                return None;
            }
            let content = parent.contentRectForFrameRect(parent.frame());
            let visible = screen.visibleFrame();
            if content.is_empty()
                || frame.is_empty()
                || frame.size.width > visible.size.width
                || frame.size.height > visible.size.height
            {
                return None;
            }
            let center = content.mid();
            let min = visible.min();
            let max = visible.max();
            let mut player_frame = frame;
            player_frame.origin.x =
                (center.x - frame.size.width / 2.).clamp(min.x, max.x - frame.size.width);
            player_frame.origin.y =
                (center.y - frame.size.height / 2.).clamp(min.y, max.y - frame.size.height);
            Some(player_frame)
        })()
        .unwrap_or(frame);
        let travels = player_frame != frame;
        let (alpha, destination) = match transition {
            WindowTransition::In => {
                window.setAnimationBehavior(NSWindowAnimationBehavior::None);
                window.setAlphaValue(if travels {
                    0.8
                } else if animate {
                    0.
                } else {
                    1.
                });
                if travels {
                    window.setFrame_display(player_frame, false);
                }
                window.makeKeyAndOrderFront(None);
                (1., frame)
            }
            WindowTransition::Out => (0., player_frame),
        };
        if !animate {
            window.setAlphaValue(alpha);
            return;
        }

        let (finished, completion) = async_channel::bounded(1);
        let completion_handler = RcBlock::new(move || {
            let _ = finished.try_send(());
        });
        let changes = RcBlock::new(|context: std::ptr::NonNull<NSAnimationContext>| {
            let context = unsafe { context.as_ref() };
            context.setDuration(duration.as_secs_f64());
            let easing = CAMediaTimingFunction::functionWithName(unsafe {
                if travels {
                    kCAMediaTimingFunctionEaseInEaseOut
                } else {
                    kCAMediaTimingFunctionEaseOut
                }
            });
            context.setTimingFunction(Some(&easing));
            if let Some((parent, alpha)) = parent_fade {
                parent.animator().setAlphaValue(alpha);
            }
            let animator = window.animator();
            animator.setAlphaValue(alpha);
            if travels {
                animator.setFrame_display(destination, false);
            }
        });
        NSAnimationContext::runAnimationGroup_completionHandler(&changes, Some(&completion_handler));
        let _ = completion.recv().await;
    })
}

#[cfg(target_os = "macos")]
pub(super) fn restore(window: &Window, _: bool, cx: &App) -> bool {
    if let Some(window) = ns_window(window).filter(|window| window.isMiniaturized()) {
        cx.foreground_executor()
            .spawn(async move { window.deminiaturize(None) })
            .detach();
    }
    true
}

#[cfg(target_os = "macos")]
pub(super) fn is_frontmost(window: &Window) -> bool {
    ns_window(window).is_some_and(|window| {
        window.isVisible()
            && window.isKeyWindow()
            && objc2_app_kit::NSRunningApplication::currentApplication().isActive()
    })
}

#[cfg(windows)]
fn hwnd(window: &Window) -> Option<windows_sys::Win32::Foundation::HWND> {
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw() else {
        return None;
    };
    Some(handle.hwnd.get() as _)
}

#[cfg(windows)]
pub fn present_in_background(window: &Window, cx: &mut App) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, IsWindow, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, ShowWindow,
        WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };

    let Some(hwnd) = hwnd(window) else {
        return;
    };
    cx.foreground_executor()
        .spawn(async move {
            if unsafe { IsWindow(hwnd) } == 0 {
                return;
            }
            unsafe {
                let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                let next = (ex_style | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) as isize)
                    & !(WS_EX_APPWINDOW as isize);
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
                );
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        })
        .detach();
}

#[cfg(windows)]
pub fn supports_window_transparency(window: &Window) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, WS_EX_NOREDIRECTIONBITMAP,
    };

    hwnd(window).is_some_and(|hwnd| unsafe {
        GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_NOREDIRECTIONBITMAP != 0
    })
}

#[cfg(windows)]
pub fn activate_without_restore_animation(window: &Window, cx: &App) {
    use windows_sys::Win32::{
        Graphics::Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute},
        UI::WindowsAndMessaging::{IsIconic, IsWindow, SW_RESTORE, ShowWindow},
    };

    let Some(hwnd) = hwnd(window).filter(|hwnd| unsafe { IsIconic(*hwnd) != 0 }) else {
        window.activate_window();
        return;
    };
    let window = window.window_handle();
    cx.spawn(async move |cx| {
        if unsafe { IsWindow(hwnd) != 0 && IsIconic(hwnd) != 0 } {
            let set_disabled = |disabled: i32| unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_TRANSITIONS_FORCEDISABLED as u32,
                    (&raw const disabled).cast(),
                    size_of::<i32>() as u32,
                )
            };
            if set_disabled(1) >= 0 {
                unsafe { ShowWindow(hwnd, SW_RESTORE) };
                set_disabled(0);
            }
        }
        let _ = cx.update(|cx| window.update(cx, |_, window, _| window.activate_window()));
    })
    .detach();
}

#[cfg(windows)]
pub(super) fn is_minimized(window: &Window, _: &App) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsIconic;
    hwnd(window).is_some_and(|hwnd| unsafe { IsIconic(hwnd) != 0 })
}

#[cfg(windows)]
pub(super) fn hide(window: &Window, _: &App) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindowAsync};

    hwnd(window).is_some_and(|hwnd| unsafe { ShowWindowAsync(hwnd, SW_HIDE) != 0 })
}

#[cfg(windows)]
pub(super) fn restore(window: &Window, was_hidden: bool, _: &App) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_SHOW, ShowWindowAsync};

    !was_hidden || hwnd(window).is_some_and(|hwnd| unsafe { ShowWindowAsync(hwnd, SW_SHOW) != 0 })
}

#[cfg(windows)]
pub(super) fn is_frontmost(window: &Window) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetShellWindow, IsIconic, IsWindowVisible,
    };

    hwnd(window).is_some_and(|hwnd| {
        let foreground = unsafe { GetForegroundWindow() };
        if unsafe { IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 } {
            return false;
        }
        if foreground == hwnd {
            return true;
        }
        let shell = window_process(unsafe { GetShellWindow() });
        shell != 0 && shell_popup(foreground, shell) && frontmost_app_window(shell) == hwnd
    })
}

#[cfg(windows)]
fn window_process(hwnd: windows_sys::Win32::Foundation::HWND) -> u32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

    let mut process = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut process) };
    process
}

#[cfg(windows)]
fn shell_popup(hwnd: windows_sys::Win32::Foundation::HWND, shell: u32) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW, WS_CAPTION, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };

    window_process(hwnd) == shell
        && unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            style & WS_CAPTION != WS_CAPTION || ex_style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) != 0
        }
}

#[cfg(windows)]
fn frontmost_app_window(shell: u32) -> windows_sys::Win32::Foundation::HWND {
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM},
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        UI::WindowsAndMessaging::{
            EnumWindows, GWL_EXSTYLE, GetWindowLongPtrW, IsIconic, IsWindowVisible, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW,
        },
    };

    struct Search {
        shell: u32,
        first: HWND,
    }

    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> i32 {
        let search = unsafe { &mut *(data as *mut Search) };
        let mut cloaked = 0u32;
        let regular = unsafe {
            IsWindowVisible(hwnd) != 0
                && IsIconic(hwnd) == 0
                && GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE)
                    == 0
                && !shell_popup(hwnd, search.shell)
                && (DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_CLOAKED as u32,
                    (&raw mut cloaked).cast(),
                    std::mem::size_of_val(&cloaked) as u32,
                ) < 0
                    || cloaked == 0)
        };
        if !regular {
            return 1;
        }
        search.first = hwnd;
        0
    }

    let mut search = Search { shell, first: std::ptr::null_mut() };
    unsafe { EnumWindows(Some(visit), (&raw mut search) as LPARAM) };
    search.first
}

#[cfg(target_os = "linux")]
fn x11_window(
    window: &Window,
    cx: &App,
) -> Option<(x11rb::rust_connection::RustConnection, usize, u32)> {
    let RawWindowHandle::Xcb(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw() else {
        return None;
    };
    let (connection, screen) = super::geometry::x11_connection(cx)?;
    Some((connection, screen, handle.window.get()))
}

#[cfg(target_os = "linux")]
pub(super) fn is_minimized(window: &Window, cx: &App) -> bool {
    use x11rb::protocol::xproto::ConnectionExt as _;
    let Some((connection, _, id)) = x11_window(window, cx) else {
        return false;
    };
    const ICONIC_STATE: u32 = 3;
    let state = || {
        let atom = connection.intern_atom(true, b"WM_STATE").ok()?.reply().ok()?.atom;
        let property = connection
            .get_property(false, id, atom, atom, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        property.value32()?.next()
    };
    state() == Some(ICONIC_STATE)
}

#[cfg(target_os = "linux")]
pub(super) fn hide(window: &Window, cx: &App) -> bool {
    use x11rb::{
        connection::Connection as _,
        protocol::xproto::{ConnectionExt as _, EventMask, UnmapNotifyEvent, UNMAP_NOTIFY_EVENT},
    };
    let Some((connection, screen, id)) = x11_window(window, cx) else {
        return false;
    };
    let root = connection.setup().roots[screen].root;
    let event = UnmapNotifyEvent {
        response_type: UNMAP_NOTIFY_EVENT,
        sequence: 0,
        event: root,
        window: id,
        from_configure: false,
    };
    if !connection.unmap_window(id).is_ok_and(|cookie| cookie.check().is_ok()) {
        return false;
    }
    let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
    if connection
        .send_event(false, root, mask, event)
        .is_ok_and(|cookie| cookie.check().is_ok())
    {
        return true;
    }
    !connection.map_window(id).is_ok_and(|cookie| cookie.check().is_ok())
}

#[cfg(target_os = "linux")]
pub(super) fn restore(window: &Window, was_hidden: bool, cx: &App) -> bool {
    use x11rb::protocol::xproto::ConnectionExt as _;
    !was_hidden
        || x11_window(window, cx).is_some_and(|(connection, _, id)| {
            connection.map_window(id).is_ok_and(|cookie| cookie.check().is_ok())
        })
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(super) fn is_frontmost(window: &Window) -> bool {
    window.is_window_active() && window.is_visible()
}

#[cfg(windows)]
use super::WindowMaterial;

#[cfg(windows)]
const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
#[cfg(windows)]
const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
#[cfg(windows)]
const DWMSBT_NONE: u32 = 1;
#[cfg(windows)]
const DWMSBT_MAINWINDOW: u32 = 2;
#[cfg(windows)]
const DWMSBT_TRANSIENTWINDOW: u32 = 3;
#[cfg(windows)]
const DWMSBT_TABBEDWINDOW: u32 = 4;
#[cfg(windows)]
const WCA_ACCENT_POLICY: u32 = 19;
#[cfg(windows)]
const ACCENT_DISABLED: u32 = 0;
#[cfg(windows)]
const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;

#[cfg(windows)]
fn accent_color(r: u8, g: u8, b: u8, a: u8) -> u32 {
    ((a as u32) << 24) | ((b as u32) << 16) | ((g as u32) << 8) | (r as u32)
}

#[cfg(windows)]
fn applied_materials() -> &'static std::sync::Mutex<
    std::collections::HashMap<gpui_kit::AnyWindowHandle, (WindowMaterial, bool)>,
> {
    static APPLIED: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<gpui_kit::AnyWindowHandle, (WindowMaterial, bool)>>,
    > = std::sync::OnceLock::new();
    APPLIED.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

#[cfg(windows)]
pub(super) fn material_style_changed(window: &Window, material: WindowMaterial) -> bool {
    if hwnd(window).is_none() {
        return false;
    }
    let material = material.effective();
    applied_materials()
        .lock()
        .ok()
        .and_then(|map| map.get(&window.window_handle()).copied())
        .is_none_or(|(prev, _)| prev != material)
}

#[cfg(windows)]
pub(super) fn apply_window_material(window: &Window, material: WindowMaterial, dark: bool) {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;

    let Some(hwnd) = hwnd(window) else {
        return;
    };
    let material = material.effective();
    let system_backdrop = WindowMaterial::supports_mica();
    let previous = applied_materials()
        .lock()
        .ok()
        .and_then(|map| map.get(&window.window_handle()).copied());
    let dark_changed = previous.is_some_and(|(_, prev_dark)| prev_dark != dark);
    let style_changed = previous.is_none_or(|(prev, _)| prev != material);
    if dark_changed || previous.is_none() {
        unsafe {
            let dark_mode: i32 = i32::from(dark);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark_mode as *const _ as *const _,
                std::mem::size_of::<i32>() as u32,
            );
        }
    }
    if style_changed {
        unsafe { apply_backdrop_policy(hwnd, material, dark, system_backdrop) };
        if let Ok(mut map) = applied_materials().lock() {
            map.insert(window.window_handle(), (material, dark));
        }
    }
}

#[cfg(windows)]
unsafe fn apply_backdrop_policy(
    hwnd: windows_sys::Win32::Foundation::HWND,
    material: WindowMaterial,
    dark: bool,
    system_backdrop: bool,
) {
    match material {
        WindowMaterial::Solid => {
            unsafe {
                set_legacy_accent(hwnd, ACCENT_DISABLED, 0);
            };
            if system_backdrop {
                unsafe { set_system_backdrop(hwnd, DWMSBT_NONE) };
            }
        }
        WindowMaterial::Mica | WindowMaterial::MicaAlt | WindowMaterial::Acrylic => {
            unsafe {
                set_legacy_accent(hwnd, ACCENT_DISABLED, 0);
            };
            if system_backdrop {
                let backdrop = match material {
                    WindowMaterial::Mica => DWMSBT_MAINWINDOW,
                    WindowMaterial::MicaAlt => DWMSBT_TABBEDWINDOW,
                    _ => DWMSBT_TRANSIENTWINDOW,
                };
                unsafe { set_system_backdrop(hwnd, backdrop) };
            } else {
                let tint = if dark {
                    accent_color(20, 20, 20, 0xcc)
                } else {
                    accent_color(243, 243, 243, 0xcc)
                };
                unsafe {
                    set_legacy_accent(hwnd, ACCENT_ENABLE_ACRYLICBLURBEHIND, tint);
                };
            }
        }
        WindowMaterial::AcrylicThin => {
            if system_backdrop {
                unsafe { set_system_backdrop(hwnd, DWMSBT_NONE) };
            }
            let tint = if dark {
                accent_color(20, 20, 20, 0x26)
            } else {
                accent_color(243, 243, 243, 0x59)
            };
            unsafe {
                set_legacy_accent(hwnd, ACCENT_ENABLE_ACRYLICBLURBEHIND, tint);
            };
        }
    }
}

#[cfg(windows)]
unsafe fn set_system_backdrop(hwnd: windows_sys::Win32::Foundation::HWND, backdrop: u32) {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;

    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const _ as *const _,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

#[cfg(windows)]
unsafe fn set_legacy_accent(
    hwnd: windows_sys::Win32::Foundation::HWND,
    state: u32,
    gradient_color: u32,
) {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

    #[repr(C)]
    struct AccentPolicy {
        accent_state: u32,
        accent_flags: u32,
        gradient_color: u32,
        animation_id: u32,
    }

    #[repr(C)]
    struct WindowCompositionAttribData {
        attrib: u32,
        pv_data: *mut core::ffi::c_void,
        cb_data: usize,
    }

    type SetWindowCompositionAttribute = unsafe extern "system" fn(
        windows_sys::Win32::Foundation::HWND,
        *mut WindowCompositionAttribData,
    ) -> i32;

    let module = unsafe { GetModuleHandleA(c"user32.dll".as_ptr() as *const u8) };
    if module.is_null() {
        return;
    }
    let Some(proc) =
        (unsafe { GetProcAddress(module, c"SetWindowCompositionAttribute".as_ptr() as *const u8) })
    else {
        return;
    };
    let set_attribute: SetWindowCompositionAttribute = unsafe { std::mem::transmute(proc) };
    let accent = AccentPolicy {
        accent_state: state,
        accent_flags: 0,
        gradient_color,
        animation_id: 0,
    };
    let mut data = WindowCompositionAttribData {
        attrib: WCA_ACCENT_POLICY,
        pv_data: &accent as *const _ as *mut core::ffi::c_void,
        cb_data: std::mem::size_of::<AccentPolicy>(),
    };
    let _ = unsafe { set_attribute(hwnd, &mut data) };
}

#[cfg(all(target_os = "macos", feature = "screenshots"))]
#[derive(Debug)]
pub struct Control {
    pub role: String,
    pub label: String,
    pub selected: Option<bool>,
    pub enabled: bool,
    pub bounds: Bounds<Pixels>,
}

#[cfg(all(target_os = "macos", feature = "screenshots"))]
pub fn window_controls(window: &Window) -> Vec<Control> {
    use objc2_app_kit::{NSAccessibility, NSAccessibilityElement};
    fn collect(
        node: &(impl NSAccessibility + objc2::Message),
        origin: gpui_kit::Point<Pixels>,
        controls: &mut Vec<Control>,
    ) {
        let Some(children) = node.accessibilityChildren() else {
            return;
        };
        for i in 0..children.count() {
            let child = children.objectAtIndex(i);
            let Some(child) = child.downcast_ref::<NSAccessibilityElement>() else {
                continue;
            };
            let mut bounds = appkit_bounds(child.accessibilityFrame());
            bounds.origin -= origin;
            controls.push(Control {
                role: child.accessibilityRole().map(|s| s.to_string()).unwrap_or_default(),
                label: child.accessibilityTitle().map(|s| s.to_string()).unwrap_or_default(),
                selected: child.accessibilityValue().and_then(|value| {
                    value
                        .downcast_ref::<objc2_foundation::NSNumber>()
                        .map(|number| number.boolValue())
                }),
                enabled: child.isAccessibilityEnabled(),
                bounds,
            });
            collect(child, origin, controls);
        }
    }
    let mut controls = Vec::new();
    if let Some(view) = ns_window(window).and_then(|window| window.contentView()) {
        collect(&*view, appkit_bounds(view.accessibilityFrame()).origin, &mut controls);
    }
    controls
}
