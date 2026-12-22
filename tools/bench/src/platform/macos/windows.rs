use super::Macos;
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_core_graphics::{
    CGError, CGEvent, CGEventTapLocation, CGEventType, CGMouseButton, CGPreflightPostEventAccess,
    CGWarpMouseCursorPosition,
};
use crate::{
    metrics::ProcessIdentity,
    platform::{Display, WindowObserver},
};
use anyhow::{Result, anyhow};
use std::ffi::c_void;

type CfRef = *const c_void;

const ON_SCREEN_ONLY: u32 = 1;
const EXCLUDE_DESKTOP_ELEMENTS: u32 = 1 << 4;
const CF_NUMBER_SINT32: isize = 3;
pub const MIN_WINDOW_WIDTH: f64 = 320.0;
pub const MIN_WINDOW_HEIGHT: f64 = 200.0;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowListCopyWindowInfo(options: u32, relative: u32) -> CfRef;
    fn CGRectMakeWithDictionaryRepresentation(dictionary: CfRef, rect: *mut CGRect) -> bool;
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGMainDisplayID() -> u32;
    fn CGDisplayCopyDisplayMode(display: u32) -> CfRef;
    fn CGDisplayModeGetWidth(mode: CfRef) -> usize;
    fn CGDisplayModeGetHeight(mode: CfRef) -> usize;
    fn CGDisplayModeGetPixelWidth(mode: CfRef) -> usize;
    fn CGDisplayModeGetPixelHeight(mode: CfRef) -> usize;
    fn CGDisplayModeGetRefreshRate(mode: CfRef) -> f64;
    static kCGWindowNumber: CfRef;
    static kCGWindowOwnerPID: CfRef;
    static kCGWindowLayer: CfRef;
    static kCGWindowBounds: CfRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFArrayGetCount(array: CfRef) -> isize;
    fn CFArrayGetValueAtIndex(array: CfRef, index: isize) -> CfRef;
    fn CFDictionaryGetValue(dictionary: CfRef, key: CfRef) -> CfRef;
    fn CFNumberGetValue(number: CfRef, kind: isize, value: *mut c_void) -> bool;
    fn CFRelease(value: CfRef);
}

struct OwnedCf(CfRef);

impl OwnedCf {
    fn from_created(value: CfRef) -> Option<Self> {
        if value.is_null() { None } else { Some(Self(value)) }
    }
}

impl Drop for OwnedCf {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) }
    }
}

impl WindowObserver for Macos {
    fn verify_window_session(&self) -> Result<()> {
        window_list().map(|_| ())
    }

    fn has_main_window(&self, members: &[ProcessIdentity]) -> Result<bool> {
        self.has_window_at_level(members, 0)
    }
}

impl Macos {
    pub fn has_perf_window(&self, members: &[ProcessIdentity]) -> Result<bool> {
        self.has_window_at_level(members, objc2_app_kit::NSFloatingWindowLevel as i32)
    }

    fn has_window_at_level(&self, members: &[ProcessIdentity], level: i32) -> Result<bool> {
        if members.is_empty() {
            return Ok(false);
        }
        Ok(windows_at_level(level, |pid| members.iter().any(|m| m.pid == pid))?
            .into_iter()
            .any(|(pid, _, _)| {
                members.iter().any(|process| {
                    process.pid == pid && super::processes::identity(pid) == Some(*process)
                })
            }))
    }
}

pub(super) fn visible_windows(accept: impl Fn(i32) -> bool) -> Result<Vec<(i32, u32, CGRect)>> {
    windows_at_level(0, accept)
}

fn windows_at_level(level: i32, accept: impl Fn(i32) -> bool) -> Result<Vec<(i32, u32, CGRect)>> {
    let windows = window_list()?;
    let mut result = Vec::new();
    for i in 0..unsafe { CFArrayGetCount(windows.0) } {
        let window = unsafe { CFArrayGetValueAtIndex(windows.0, i) };
        let Some(pid) = integer(window, unsafe { kCGWindowOwnerPID }) else {
            continue;
        };
        if !accept(pid) || integer(window, unsafe { kCGWindowLayer }) != Some(level) {
            continue;
        }
        let Some(id) = integer(window, unsafe { kCGWindowNumber }).and_then(|id| u32::try_from(id).ok())
        else {
            continue;
        };
        let bounds = unsafe { CFDictionaryGetValue(window, kCGWindowBounds) };
        let mut rect = CGRect::default();
        if !bounds.is_null()
            && unsafe { CGRectMakeWithDictionaryRepresentation(bounds, &mut rect) }
            && rect.size.width >= MIN_WINDOW_WIDTH
            && rect.size.height >= MIN_WINDOW_HEIGHT
        {
            result.push((pid, id, rect));
        }
    }
    Ok(result)
}

fn window_list() -> Result<OwnedCf> {
    let result = unsafe { CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | EXCLUDE_DESKTOP_ELEMENTS, 0) };
    OwnedCf::from_created(result).ok_or_else(|| {
        anyhow!("CoreGraphics window list unavailable; run from a logged-in macOS desktop session")
    })
}

fn integer(window: CfRef, key: CfRef) -> Option<i32> {
    let value = unsafe { CFDictionaryGetValue(window, key) };
    if value.is_null() {
        return None;
    }
    let mut result = 0i32;
    unsafe { CFNumberGetValue(value, CF_NUMBER_SINT32, (&mut result as *mut i32).cast()) }
        .then_some(result)
}

pub fn screen_capture_access() -> bool {
    unsafe { CGPreflightScreenCaptureAccess() }
}

pub fn primary_display(fallback_hz: Option<f64>) -> Option<Display> {
    let mode = OwnedCf::from_created(unsafe { CGDisplayCopyDisplayMode(CGMainDisplayID()) })?;
    let logical_width = unsafe { CGDisplayModeGetWidth(mode.0) };
    let logical_height = unsafe { CGDisplayModeGetHeight(mode.0) };
    let width_px = unsafe { CGDisplayModeGetPixelWidth(mode.0) };
    let height_px = unsafe { CGDisplayModeGetPixelHeight(mode.0) };
    if logical_width == 0 || logical_height == 0 {
        return None;
    }
    let rate = unsafe { CGDisplayModeGetRefreshRate(mode.0) };
    Some(Display {
        width_px,
        height_px,
        logical_width,
        logical_height,
        scale: width_px as f64 / logical_width as f64,
        refresh_hz: if rate > 0.0 { Some(rate) } else { fallback_hz },
    })
}

pub struct RestoreCursor(CGPoint);

impl Drop for RestoreCursor {
    fn drop(&mut self) {
        move_cursor(self.0, "恢复");
    }
}

fn cursor() -> Option<CGPoint> {
    CGEvent::new(None).map(|event| CGEvent::location(Some(&event)))
}

fn move_cursor(point: CGPoint, action: &str) {
    let status = CGWarpMouseCursorPosition(point);
    if status != CGError::Success {
        eprintln!("警告：{action}鼠标位置失败（{status:?}），请检查辅助功能权限");
        return;
    }
    if CGPreflightPostEventAccess()
        && let Some(event) =
            CGEvent::new_mouse_event(None, CGEventType::MouseMoved, point, CGMouseButton::Left)
    {
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
    } else {
        eprintln!("警告：无法发送鼠标移动事件，请检查辅助功能权限，悬停状态可能未更新");
    }
    if !cursor().is_some_and(|p| (p.x - point.x).abs() < 1.0 && (p.y - point.y).abs() < 1.0) {
        eprintln!("警告：无法确认鼠标位置已{action}，请检查辅助功能权限");
    }
}

fn outside(point: CGPoint, windows: &[CGRect]) -> bool {
    windows.iter().all(|rect| {
        point.x < rect.origin.x
            || point.y < rect.origin.y
            || point.x >= rect.origin.x + rect.size.width
            || point.y >= rect.origin.y + rect.size.height
    })
}

fn safe_position(width: usize, height: usize, windows: &[CGRect]) -> Option<CGPoint> {
    let right = width.checked_sub(1)? as f64;
    let bottom = height.checked_sub(1)? as f64;
    [0.0, bottom]
        .into_iter()
        .flat_map(|y| [right / 2.0, 0.0, right].map(|x| CGPoint::new(x, y)))
        .find(|&p| outside(p, windows))
}

pub fn prepare_home(members: Result<Vec<ProcessIdentity>>) -> (String, Option<RestoreCursor>) {
    let display = primary_display(None);
    let mut summary = display.as_ref().map_or_else(
        || "主屏未知".to_owned(),
        |d| format!("主屏 {}×{} px @{:.2}×", d.width_px, d.height_px, d.scale),
    );
    let entries =
        members.and_then(|members| visible_windows(|pid| members.iter().any(|m| m.pid == pid)));
    if entries.is_err() {
        summary.push_str(" · 可见主窗口数量与尺寸未知");
    }
    let result = entries.and_then(|entries| {
        let windows: Vec<_> = entries.into_iter().map(|(_, _, rect)| rect).collect();
        let sizes = windows
            .iter()
            .map(|r| format!("{}×{}", r.size.width, r.size.height))
            .collect::<Vec<_>>()
            .join(", ");
        summary.push_str(&format!(" · 可见主窗口 {} 个", windows.len()));
        if windows.is_empty() {
            return Err(anyhow!("未找到目标窗口"));
        }
        summary.push_str(&format!("（{sizes} pt）"));
        let original = cursor().ok_or_else(|| anyhow!("无法读取鼠标位置，请检查系统权限"))?;
        if outside(original, &windows) {
            return Ok(None);
        }
        let target = display
            .and_then(|d| safe_position(d.logical_width, d.logical_height, &windows))
            .ok_or_else(|| anyhow!("主屏未找到窗口外安全位置"))?;
        let guard = RestoreCursor(original);
        move_cursor(target, "移出");
        Ok(Some(guard))
    });
    match result {
        Ok(guard) => (summary, guard),
        Err(error) => {
            eprintln!("警告：{error:#}，无法排除首页悬停预览干扰");
            (summary, None)
        }
    }
}

#[cfg(test)]
mod cursor_tests {
    use super::*;
    use objc2_core_foundation::CGSize;

    #[test]
    fn avoids_all_windows_in_logical_coordinates() {
        let left = CGRect::new(CGPoint::new(-50., 0.), CGSize::new(650., 800.));
        let right = CGRect::new(CGPoint::new(600., 0.), CGSize::new(400., 800.));
        assert_eq!(safe_position(1000, 800, &[left]), Some(CGPoint::new(999., 0.)));
        assert_eq!(safe_position(1000, 800, &[left, right]), None);
    }
}
