use gpui_kit::{App, Window};

#[cfg(any(target_os = "macos", windows))]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[cfg(target_os = "macos")]
fn ns_window(
    window: &Window,
) -> Option<impl std::ops::Deref<Target = objc2_app_kit::NSWindow> + use<>> {
    let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
    else {
        return None;
    };
    let view = unsafe { handle.ns_view.cast::<objc2_app_kit::NSView>().as_ref() };
    view.window()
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
pub fn hide_immediately(window: &Window, cx: &App) {
    use objc2_app_kit::NSWindowAnimationBehavior;

    if let Some(window) = ns_window(window) {
        cx.foreground_executor()
            .spawn(async move {
                let animation = window.animationBehavior();
                window.setAnimationBehavior(NSWindowAnimationBehavior::None);
                window.orderOut(None);
                window.setAnimationBehavior(animation);
            })
            .detach();
    }
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy)]
pub enum WindowFade {
    In,
    Out,
}

#[cfg(target_os = "macos")]
pub fn fade_window(
    window: &Window,
    fade: WindowFade,
    duration: std::time::Duration,
    cx: &App,
) -> gpui_kit::Task<()> {
    use block2::RcBlock;
    use objc2::{msg_send, runtime::AnyObject};
    use objc2_app_kit::{NSAnimationContext, NSWindowAnimationBehavior};
    use objc2_quartz_core::{CAMediaTimingFunction, kCAMediaTimingFunctionEaseOut};

    let window = ns_window(window);
    let animate = !cx.reduce_motion() && !duration.is_zero();
    cx.foreground_executor().spawn(async move {
        let Some(window) = window else { return };
        let target: f64 = match fade {
            WindowFade::In => {
                window.setAnimationBehavior(NSWindowAnimationBehavior::None);
                window.setAlphaValue(if animate { 0. } else { 1. });
                window.makeKeyAndOrderFront(None);
                1.
            }
            WindowFade::Out => 0.,
        };
        if !animate {
            window.setAlphaValue(target);
            return;
        }

        let (finished, completion) = async_channel::bounded(1);
        let completion_handler = RcBlock::new(move || {
            let _ = finished.try_send(());
        });
        let changes = RcBlock::new(|context: std::ptr::NonNull<NSAnimationContext>| {
            let context = unsafe { context.as_ref() };
            context.setDuration(duration.as_secs_f64());
            let easing =
                CAMediaTimingFunction::functionWithName(unsafe { kCAMediaTimingFunctionEaseOut });
            context.setTimingFunction(Some(&easing));
            unsafe {
                let animator: *mut AnyObject = msg_send![&*window, animator];
                let _: () = msg_send![animator, setAlphaValue: target];
            }
        });
        NSAnimationContext::runAnimationGroup_completionHandler(
            &changes,
            Some(&completion_handler),
        );
        let _ = completion.recv().await;
    })
}

#[cfg(target_os = "macos")]
pub(super) fn restore(window: &Window, _: bool, cx: &App) {
    if let Some(window) = ns_window(window).filter(|window| window.isMiniaturized()) {
        cx.foreground_executor()
            .spawn(async move { window.deminiaturize(None) })
            .detach();
    }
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
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
    else {
        return None;
    };
    Some(handle.hwnd.get() as _)
}

#[cfg(windows)]
pub(super) fn hide(window: &Window, _: &App) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindowAsync};

    hwnd(window).is_some_and(|hwnd| unsafe { ShowWindowAsync(hwnd, SW_HIDE) != 0 })
}

#[cfg(windows)]
pub(super) fn restore(window: &Window, was_hidden: bool, _: &App) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_SHOW, ShowWindowAsync};

    if was_hidden && let Some(hwnd) = hwnd(window) {
        unsafe { ShowWindowAsync(hwnd, SW_SHOW) };
    }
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
            style & WS_CAPTION != WS_CAPTION
                || ex_style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) != 0
        }
}

#[cfg(windows)]
fn frontmost_app_window(shell: u32) -> windows_sys::Win32::Foundation::HWND {
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM},
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        UI::WindowsAndMessaging::{
            EnumWindows, GWL_EXSTYLE, GetWindowLongPtrW, IsIconic, IsWindowVisible,
            WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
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
                && GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32
                    & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE)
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

    let mut search = Search {
        shell,
        first: std::ptr::null_mut(),
    };
    unsafe { EnumWindows(Some(visit), (&raw mut search) as LPARAM) };
    search.first
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(super) fn hide(_: &Window, _: &App) -> bool {
    false
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(super) fn restore(_: &Window, _: bool, _: &App) {}

#[cfg(not(any(target_os = "macos", windows)))]
pub(super) fn is_frontmost(window: &Window) -> bool {
    window.is_window_active() && window.is_visible()
}
