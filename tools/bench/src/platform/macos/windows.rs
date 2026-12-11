use super::Macos;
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

#[repr(C)]
struct Point {
    x: f64,
    y: f64,
}

#[repr(C)]
struct Size {
    width: f64,
    height: f64,
}

#[repr(C)]
struct Rect {
    origin: Point,
    size: Size,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowListCopyWindowInfo(options: u32, relative: u32) -> CfRef;
    fn CGRectMakeWithDictionaryRepresentation(dictionary: CfRef, rect: *mut Rect) -> bool;
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGMainDisplayID() -> u32;
    fn CGDisplayCopyDisplayMode(display: u32) -> CfRef;
    fn CGDisplayModeGetWidth(mode: CfRef) -> usize;
    fn CGDisplayModeGetHeight(mode: CfRef) -> usize;
    fn CGDisplayModeGetPixelWidth(mode: CfRef) -> usize;
    fn CGDisplayModeGetPixelHeight(mode: CfRef) -> usize;
    fn CGDisplayModeGetRefreshRate(mode: CfRef) -> f64;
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
        if members.is_empty() {
            return Ok(false);
        }
        let windows = window_list()?;
        let count = unsafe { CFArrayGetCount(windows.0) };
        for i in 0..count {
            let window = unsafe { CFArrayGetValueAtIndex(windows.0, i) };
            let Some(pid) = integer(window, unsafe { kCGWindowOwnerPID }) else {
                continue;
            };
            if !members.iter().any(|process| process.pid == pid)
                || integer(window, unsafe { kCGWindowLayer }) != Some(0)
            {
                continue;
            }
            let bounds = unsafe { CFDictionaryGetValue(window, kCGWindowBounds) };
            if bounds.is_null() {
                continue;
            }
            let mut rect = std::mem::MaybeUninit::<Rect>::uninit();
            if unsafe { CGRectMakeWithDictionaryRepresentation(bounds, rect.as_mut_ptr()) } {
                let size = unsafe { rect.assume_init() }.size;
                if size.width >= MIN_WINDOW_WIDTH
                    && size.height >= MIN_WINDOW_HEIGHT
                    && members.iter().any(|process| {
                        process.pid == pid && super::processes::identity(pid) == Some(*process)
                    })
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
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
