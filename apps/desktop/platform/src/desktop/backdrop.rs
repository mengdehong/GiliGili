use gpui_kit::{App, Window, WindowBackgroundAppearance};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BackdropStyle {
    #[default]
    Subtle,
    Rich,
    Translucent,
}

impl BackdropStyle {
    pub fn default_opacity(self, dark: bool, system_blur: bool) -> u8 {
        if !system_blur {
            return if dark { 78 } else { 84 };
        }
        #[cfg(target_os = "linux")]
        {
            let _ = self;
            if dark { 50 } else { 64 }
        }
        #[cfg(target_os = "macos")]
        {
            match (self, dark) {
                (Self::Subtle, true) => 62,
                (Self::Subtle, false) => 70,
                (Self::Rich | Self::Translucent, true) => 48,
                (Self::Rich | Self::Translucent, false) => 60,
            }
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            match (self, dark) {
                (Self::Subtle, true) => 62,
                (Self::Subtle, false) => 70,
                (Self::Rich, true) => 48,
                (Self::Rich, false) => 60,
                (Self::Translucent, true) => 32,
                (Self::Translucent, false) => 42,
            }
        }
    }

    pub fn default_effect(self, dark: bool, system_blur: bool) -> u8 {
        if !system_blur {
            return if dark { 20 } else { 15 };
        }
        #[cfg(target_os = "linux")]
        {
            let _ = self;
            if dark { 36 } else { 40 }
        }
        #[cfg(target_os = "macos")]
        {
            match (self, dark) {
                (Self::Subtle, true) => 22,
                (Self::Subtle, false) => 14,
                (Self::Rich | Self::Translucent, true) => 45,
                (Self::Rich | Self::Translucent, false) => 35,
            }
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            match (self, dark) {
                (Self::Subtle, true) => 22,
                (Self::Subtle, false) => 14,
                (Self::Rich, true) => 45,
                (Self::Rich, false) => 35,
                (Self::Translucent, true) => 76,
                (Self::Translucent, false) => 80,
            }
        }
    }

    pub fn backdrop_color(dark: bool) -> u32 {
        if dark { 0x202020 } else { 0xf3f3f3 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowBackdrop {
    #[default]
    Opaque,
    Frosted(BackdropStyle),
}

impl WindowBackdrop {
    pub fn is_opaque(self) -> bool {
        self == Self::Opaque
    }

    pub fn style(self) -> Option<BackdropStyle> {
        match self {
            Self::Opaque => None,
            Self::Frosted(style) => Some(style),
        }
    }

    pub fn initial_appearance(self, cx: &App) -> WindowBackgroundAppearance {
        let caps = BackdropCapabilities::detect(cx);
        let Self::Frosted(style) = self else {
            return WindowBackgroundAppearance::Opaque;
        };
        let Some(resolved) = caps.resolve_style(style) else {
            return WindowBackgroundAppearance::Opaque;
        };
        appearance_for_style(resolved)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BackdropCapabilities {
    pub transparent: bool,
    pub system_blur: bool,
    pub styles: &'static [BackdropStyle],
}

impl BackdropCapabilities {
    pub fn available(self) -> bool {
        self.transparent && !self.styles.is_empty()
    }

    pub fn resolve_style(self, style: BackdropStyle) -> Option<BackdropStyle> {
        if !self.available() {
            return None;
        }
        if self.styles.contains(&style) {
            Some(style)
        } else {
            self.styles.last().copied()
        }
    }

    pub fn style_label(self, style: BackdropStyle) -> &'static str {
        #[cfg(windows)]
        {
            let _ = self;
            match style {
                BackdropStyle::Subtle => "云母",
                BackdropStyle::Rich => "深云母",
                BackdropStyle::Translucent => "亚克力",
            }
        }
        #[cfg(target_os = "macos")]
        {
            let _ = self;
            match style {
                BackdropStyle::Subtle => "柔和磨砂",
                BackdropStyle::Rich | BackdropStyle::Translucent => "通透磨砂",
            }
        }
        #[cfg(target_os = "linux")]
        {
            let _ = style;
            if self.system_blur { "磨砂" } else { "透明" }
        }
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        {
            let _ = (self, style);
            "磨砂"
        }
    }

    pub fn detect(cx: &App) -> Self {
        #[cfg(windows)]
        {
            const STYLES: [BackdropStyle; 3] =
                [BackdropStyle::Subtle, BackdropStyle::Rich, BackdropStyle::Translucent];
            let _ = cx;
            if win32::high_contrast() || !win32::supports_system_backdrop() {
                Self::default()
            } else {
                Self {
                    transparent: true,
                    system_blur: true,
                    styles: &STYLES,
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            const STYLES: [BackdropStyle; 2] = [BackdropStyle::Subtle, BackdropStyle::Rich];
            let _ = cx;
            if macos::reduce_transparency() {
                Self::default()
            } else {
                Self {
                    transparent: true,
                    system_blur: true,
                    styles: &STYLES,
                }
            }
        }
        #[cfg(target_os = "linux")]
        {
            const STYLES: [BackdropStyle; 1] = [BackdropStyle::Subtle];
            if cx.compositor_name() == "Wayland" {
                let caps = super::WaylandCapabilities::get(cx);
                Self {
                    transparent: true,
                    system_blur: caps.background_blur,
                    styles: &STYLES,
                }
            } else if super::x11_has_compositor(cx) {
                Self {
                    transparent: true,
                    system_blur: linux_x11::supports_blur(cx),
                    styles: &STYLES,
                }
            } else {
                Self::default()
            }
        }
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        {
            let _ = cx;
            Self::default()
        }
    }

    pub fn for_window(window: &Window, cx: &App) -> Self {
        let caps = Self::detect(cx);
        #[cfg(windows)]
        if !super::supports_window_transparency(window) {
            return Self::default();
        }
        #[cfg(not(windows))]
        let _ = window;
        caps
    }
}

fn appearance_for_style(style: BackdropStyle) -> WindowBackgroundAppearance {
    #[cfg(windows)]
    {
        match style {
            BackdropStyle::Subtle => WindowBackgroundAppearance::MicaBackdrop,
            BackdropStyle::Rich => WindowBackgroundAppearance::MicaAltBackdrop,
            BackdropStyle::Translucent => WindowBackgroundAppearance::MicaBackdrop,
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = style;
        WindowBackgroundAppearance::Transparent
    }
    #[cfg(target_os = "linux")]
    {
        let _ = style;
        WindowBackgroundAppearance::Blurred
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = style;
        WindowBackgroundAppearance::Opaque
    }
}

pub(super) fn apply(window: &mut Window, backdrop: WindowBackdrop, dark: bool, cx: &App) {
    let caps = BackdropCapabilities::for_window(window, cx);
    let effective = match backdrop {
        WindowBackdrop::Opaque => WindowBackdrop::Opaque,
        WindowBackdrop::Frosted(style) => caps
            .resolve_style(style)
            .map_or(WindowBackdrop::Opaque, WindowBackdrop::Frosted),
    };

    #[cfg(windows)]
    win32::apply(window, effective, dark);

    #[cfg(target_os = "macos")]
    macos::apply(window, effective, dark);

    #[cfg(target_os = "linux")]
    {
        let _ = dark;
        linux::apply(window, effective, caps, cx);
    }

    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    let _ = (effective, dark);
}

#[cfg(windows)]
mod win32 {
    use std::{
        collections::HashMap,
        sync::{Mutex, OnceLock},
    };

    use gpui_kit::{AnyWindowHandle, Window, WindowBackgroundAppearance};
    use windows::Wdk::System::SystemServices::RtlGetVersion;
    use windows_sys::Win32::{
        Foundation::HWND,
        Graphics::Dwm::DwmSetWindowAttribute,
        UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW},
    };

    use super::{BackdropStyle, WindowBackdrop, appearance_for_style};
    use crate::desktop::native_window::hwnd;

    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
    const DWMSBT_NONE: u32 = 1;
    const DWMSBT_MAINWINDOW: u32 = 2;
    const DWMSBT_TRANSIENTWINDOW: u32 = 3;
    const DWMSBT_TABBEDWINDOW: u32 = 4;

    fn build_number() -> u32 {
        static BUILD: OnceLock<u32> = OnceLock::new();
        *BUILD.get_or_init(|| {
            let mut version = unsafe { std::mem::zeroed() };
            let status = unsafe { RtlGetVersion(&mut version) };
            if status.is_ok() { version.dwBuildNumber } else { 0 }
        })
    }

    pub(super) fn supports_system_backdrop() -> bool {
        build_number() >= 22621
    }

    pub(super) fn high_contrast() -> bool {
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

    fn applied() -> &'static Mutex<HashMap<AnyWindowHandle, (WindowBackdrop, bool)>> {
        static APPLIED: OnceLock<Mutex<HashMap<AnyWindowHandle, (WindowBackdrop, bool)>>> =
            OnceLock::new();
        APPLIED.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub(super) fn apply(window: &mut Window, backdrop: WindowBackdrop, dark: bool) {
        let Some(hwnd) = hwnd(window) else {
            return;
        };
        if !supports_system_backdrop() {
            return;
        }
        let handle = window.window_handle();
        let previous = applied().lock().ok().and_then(|map| map.get(&handle).copied());
        let style_changed = previous.is_none_or(|(prev, _)| prev != backdrop);
        let dark_changed = previous.is_none_or(|(_, prev_dark)| prev_dark != dark);
        if !style_changed && !dark_changed {
            return;
        }
        if style_changed {
            let appearance = match backdrop {
                WindowBackdrop::Opaque => WindowBackgroundAppearance::Opaque,
                WindowBackdrop::Frosted(style) => appearance_for_style(style),
            };
            window.set_background_appearance(appearance);
        }
        if dark_changed {
            unsafe {
                let dark_mode = i32::from(dark);
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    (&raw const dark_mode).cast(),
                    std::mem::size_of::<i32>() as u32,
                );
            }
        }
        if style_changed {
            let value = match backdrop {
                WindowBackdrop::Opaque => DWMSBT_NONE,
                WindowBackdrop::Frosted(BackdropStyle::Subtle) => DWMSBT_MAINWINDOW,
                WindowBackdrop::Frosted(BackdropStyle::Rich) => DWMSBT_TABBEDWINDOW,
                WindowBackdrop::Frosted(BackdropStyle::Translucent) => DWMSBT_TRANSIENTWINDOW,
            };
            unsafe { set_system_backdrop(hwnd, value) };
        }
        if let Ok(mut map) = applied().lock() {
            if backdrop.is_opaque() {
                map.remove(&handle);
            } else {
                map.insert(handle, (backdrop, dark));
            }
        }
    }

    unsafe fn set_system_backdrop(hwnd: HWND, value: u32) {
        let _ = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&raw const value).cast(),
                std::mem::size_of::<u32>() as u32,
            )
        };
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use gpui_kit::{Window, WindowBackgroundAppearance};
    use objc2::{MainThreadMarker, MainThreadOnly as _, rc::Retained};
    use objc2_app_kit::{
        NSAppearance, NSAppearanceCustomization as _, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
        NSAutoresizingMaskOptions, NSUserInterfaceItemIdentification as _, NSView,
        NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView,
        NSWindowOrderingMode, NSWorkspace,
    };
    use objc2_foundation::NSString;

    use super::{BackdropStyle, WindowBackdrop};
    use crate::desktop::native_window::ns_window;

    const BACKDROP_VIEW_ID: &str = "giligili.window.backdrop";

    pub(super) fn reduce_transparency() -> bool {
        NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceTransparency()
    }

    fn find_backdrop_view(content: &NSView) -> Option<Retained<NSVisualEffectView>> {
        let target = NSString::from_str(BACKDROP_VIEW_ID);
        let subviews = content.subviews();
        for index in 0..subviews.count() {
            let subview = subviews.objectAtIndex(index);
            if subview.identifier().is_some_and(|id| *id == *target)
                && let Ok(effect) = subview.downcast::<NSVisualEffectView>()
            {
                return Some(effect);
            }
        }
        None
    }

    fn remove_backdrop_view(content: &NSView) {
        if let Some(effect) = find_backdrop_view(content) {
            effect.removeFromSuperview();
        }
    }

    pub(super) fn apply(window: &mut Window, backdrop: WindowBackdrop, dark: bool) {
        let Some(native) = ns_window(window) else {
            return;
        };
        let Some(content) = native.contentView() else {
            return;
        };
        match backdrop {
            WindowBackdrop::Opaque => {
                remove_backdrop_view(&content);
                window.set_background_appearance(WindowBackgroundAppearance::Opaque);
            }
            WindowBackdrop::Frosted(style) => {
                window.set_background_appearance(WindowBackgroundAppearance::Transparent);
                let Some(mtm) = MainThreadMarker::new() else {
                    return;
                };
                let effect = find_backdrop_view(&content).unwrap_or_else(|| {
                    let effect = NSVisualEffectView::initWithFrame(
                        NSVisualEffectView::alloc(mtm),
                        content.bounds(),
                    );
                    effect.setAutoresizingMask(
                        NSAutoresizingMaskOptions::ViewWidthSizable
                            | NSAutoresizingMaskOptions::ViewHeightSizable,
                    );
                    effect.setIdentifier(Some(&NSString::from_str(BACKDROP_VIEW_ID)));
                    content.addSubview_positioned_relativeTo(&effect, NSWindowOrderingMode::Below, None);
                    effect
                });
                let material = match style {
                    BackdropStyle::Subtle => NSVisualEffectMaterial::UnderWindowBackground,
                    BackdropStyle::Rich | BackdropStyle::Translucent => {
                        NSVisualEffectMaterial::HUDWindow
                    }
                };
                effect.setMaterial(material);
                effect.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
                effect.setState(NSVisualEffectState::FollowsWindowActiveState);
                let name = unsafe {
                    if dark {
                        NSAppearanceNameDarkAqua
                    } else {
                        NSAppearanceNameAqua
                    }
                };
                let appearance = NSAppearance::appearanceNamed(name);
                effect.setAppearance(appearance.as_deref());
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use gpui_kit::{App, Window, WindowBackgroundAppearance};

    use super::{BackdropCapabilities, WindowBackdrop, linux_x11};

    pub(super) fn apply(
        window: &mut Window,
        backdrop: WindowBackdrop,
        caps: BackdropCapabilities,
        cx: &App,
    ) {
        let appearance = match backdrop {
            WindowBackdrop::Opaque => WindowBackgroundAppearance::Opaque,
            WindowBackdrop::Frosted(_) => WindowBackgroundAppearance::Blurred,
        };
        window.set_background_appearance(appearance);
        if cx.compositor_name() != "Wayland" {
            linux_x11::set_blur(window, !backdrop.is_opaque() && caps.system_blur, cx);
        }
    }
}

#[cfg(target_os = "linux")]
mod linux_x11 {
    use gpui_kit::{App, Window};
    use x11rb::{
        connection::Connection as _,
        protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode},
        wrapper::ConnectionExt as _,
    };

    use crate::desktop::{geometry, native_window::x11_window};

    const BLUR_ATOM: &[u8] = b"_KDE_NET_WM_BLUR_BEHIND_REGION";

    pub(super) fn supports_blur(cx: &App) -> bool {
        let supported = || -> Option<bool> {
            let (connection, screen) = geometry::x11_connection(cx)?;
            let root = connection.setup().roots.get(screen)?.root;
            let net_supported = connection.intern_atom(true, b"_NET_SUPPORTED").ok()?.reply().ok()?.atom;
            let blur_atom = connection.intern_atom(true, BLUR_ATOM).ok()?.reply().ok()?.atom;
            if net_supported == x11rb::NONE || blur_atom == x11rb::NONE {
                return Some(false);
            }
            let reply = connection
                .get_property(false, root, net_supported, AtomEnum::ATOM, 0, 1024)
                .ok()?
                .reply()
                .ok()?;
            Some(reply.value32()?.any(|atom| atom == blur_atom))
        };
        supported().unwrap_or(false)
    }

    pub(super) fn set_blur(window: &Window, enabled: bool, cx: &App) {
        let Some((connection, _, id)) = x11_window(window, cx) else {
            return;
        };
        let Ok(cookie) = connection.intern_atom(false, BLUR_ATOM) else {
            return;
        };
        let Ok(reply) = cookie.reply() else {
            return;
        };
        if enabled {
            let _ =
                connection.change_property32(PropMode::REPLACE, id, reply.atom, AtomEnum::CARDINAL, &[]);
        } else {
            let _ = connection.delete_property(id, reply.atom);
        }
        let _ = connection.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_style_clamps_to_supported_styles_and_handles_unavailable() {
        const TWO: [BackdropStyle; 2] = [BackdropStyle::Subtle, BackdropStyle::Rich];
        const ONE: [BackdropStyle; 1] = [BackdropStyle::Subtle];

        let mac_like = BackdropCapabilities { transparent: true, system_blur: true, styles: &TWO };
        assert_eq!(mac_like.resolve_style(BackdropStyle::Subtle), Some(BackdropStyle::Subtle));
        assert_eq!(mac_like.resolve_style(BackdropStyle::Rich), Some(BackdropStyle::Rich));
        assert_eq!(mac_like.resolve_style(BackdropStyle::Translucent), Some(BackdropStyle::Rich));

        let linux_like = BackdropCapabilities {
            transparent: true,
            system_blur: false,
            styles: &ONE,
        };
        assert_eq!(
            linux_like.resolve_style(BackdropStyle::Translucent),
            Some(BackdropStyle::Subtle)
        );

        let unsupported = BackdropCapabilities::default();
        assert!(!unsupported.available());
        assert_eq!(unsupported.resolve_style(BackdropStyle::Subtle), None);
    }

    #[test]
    fn non_blur_defaults_are_more_opaque_than_blurred_defaults() {
        for style in [BackdropStyle::Subtle, BackdropStyle::Rich, BackdropStyle::Translucent] {
            for dark in [false, true] {
                assert!(style.default_opacity(dark, false) <= 100);
                assert!(style.default_effect(dark, false) <= 100);
                assert!(style.default_opacity(dark, false) > style.default_opacity(dark, true));
                assert!(style.default_effect(dark, false) <= style.default_effect(dark, true).max(20));
            }
        }
    }
}
