use gpui_kit::{App, Window};

pub fn set_topmost(window: &Window, pinned: bool, cx: &App) -> Result<(), String> {
    change_level(window, pinned, cx).ok_or_else(|| "窗口管理器无法更改置顶状态。".into())
}

#[cfg(target_os = "linux")]
fn change_level(window: &Window, pinned: bool, cx: &App) -> Option<()> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use x11rb::{
        connection::Connection,
        protocol::xproto::{ClientMessageEvent, ConnectionExt, EventMask},
    };

    let RawWindowHandle::Xcb(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw() else {
        return None;
    };
    let (connection, screen) = super::geometry::x11_connection(cx)?;
    let root = connection.setup().roots.get(screen)?.root;
    let state = connection
        .intern_atom(false, b"_NET_WM_STATE")
        .ok()?
        .reply()
        .ok()?
        .atom;
    let above = connection
        .intern_atom(false, b"_NET_WM_STATE_ABOVE")
        .ok()?
        .reply()
        .ok()?
        .atom;
    connection
        .send_event(
            false,
            root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            ClientMessageEvent::new(
                32,
                handle.window.get(),
                state,
                [u32::from(pinned), above, 0, 1, 0],
            ),
        )
        .ok()?
        .check()
        .ok()
}

#[cfg(target_os = "macos")]
fn change_level(window: &Window, pinned: bool, _: &App) -> Option<()> {
    use objc2_app_kit::{NSFloatingWindowLevel, NSNormalWindowLevel, NSView};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
    else {
        return None;
    };
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    view.window()?.setLevel(if pinned {
        NSFloatingWindowLevel
    } else {
        NSNormalWindowLevel
    });
    Some(())
}

#[cfg(target_os = "windows")]
fn change_level(window: &Window, pinned: bool, _: &App) -> Option<()> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    };

    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
    else {
        return None;
    };
    let level = if pinned { HWND_TOPMOST } else { HWND_NOTOPMOST };
    let ok = unsafe {
        SetWindowPos(
            handle.hwnd.get() as _,
            level,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
    };
    (ok != 0).then_some(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn change_level(_: &Window, _: bool, _: &App) -> Option<()> {
    None
}
