use anyhow::{Context, Result, ensure};
use objc2_application_services::{AXError, AXIsProcessTrusted, AXUIElement, AXValue, AXValueType};
use objc2_app_kit::NSRunningApplication;
use objc2_core_foundation::{
    CFArray, CFBoolean, CFNumber, CFRetained, CFString, CFType, CFURL, CGPoint, CGRect, CGSize,
};
use objc2_core_graphics::{
    CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, CGScrollEventUnit,
    CGWarpMouseCursorPosition,
};
use std::{
    ptr::{self, NonNull},
    thread,
    time::{Duration, Instant},
};

pub fn sleep(ms: u64) {
    thread::sleep(Duration::from_millis(ms))
}

pub fn wait<T>(mut check: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(result) = check() {
            return Some(result);
        }
        if Instant::now() >= deadline {
            return None;
        }
        sleep(45);
    }
}

#[derive(Clone)]
pub struct Node(CFRetained<AXUIElement>);

impl Node {
    fn value(&self, key: &str) -> Option<CFRetained<CFType>> {
        let mut ptr = ptr::null();
        let result = unsafe {
            self.0
                .copy_attribute_value(&CFString::from_str(key), NonNull::from(&mut ptr))
        };
        if result != AXError::Success {
            return None;
        }
        Some(unsafe { CFRetained::from_raw(NonNull::new(ptr.cast_mut())?) })
    }

    pub fn set(&self, key: &str, value: &CFType) -> bool {
        unsafe { self.0.set_attribute_value(&CFString::from_str(key), value) == AXError::Success }
    }

    pub fn enable(&self, key: &str) {
        self.set(key, CFBoolean::new(true));
    }

    pub fn enabled(&self, key: &str) -> bool {
        self.value(key)
            .and_then(|v| v.downcast::<CFBoolean>().ok())
            .is_some_and(|b| b.as_bool())
    }

    pub fn action(&self, name: &str) -> bool {
        unsafe { self.0.perform_action(&CFString::from_str(name)) == AXError::Success }
    }

    pub fn text(&self, key: &str) -> Option<String> {
        self.value(key)?.downcast::<CFString>().ok().map(|s| s.to_string())
    }

    pub fn path(&self) -> Option<String> {
        Some(self.value("AXURL")?.downcast::<CFURL>().ok()?.path()?.to_string())
    }

    pub fn fraction(&self) -> Option<f64> {
        let v = self.value("AXValue")?;
        v.downcast_ref::<CFNumber>()
            .and_then(CFNumber::as_f64)
            .or_else(|| v.downcast_ref::<CFString>()?.to_string().parse().ok())
            .filter(|v| (0.0..=1.0).contains(v))
    }

    pub fn role(&self, role: &str) -> bool {
        self.text("AXRole").as_deref() == Some(role)
    }

    pub fn labels(&self) -> impl Iterator<Item = String> + '_ {
        ["AXTitle", "AXDescription", "AXValue", "AXHelp"]
            .into_iter()
            .filter_map(|key| self.text(key))
    }

    pub fn named(&self, name: &str) -> bool {
        self.labels().any(|text| text.lines().any(|s| s.trim() == name))
    }

    pub fn child(&self, key: &str) -> Option<Self> {
        Some(Self(self.value(key)?.downcast::<AXUIElement>().ok()?))
    }

    pub fn children(&self, key: &str) -> Vec<Self> {
        let Some(array) = self.value(key).and_then(|v| v.downcast::<CFArray>().ok()) else {
            return Vec::new();
        };
        unsafe { CFRetained::cast_unchecked::<CFArray<CFType>>(array) }
            .iter()
            .filter_map(|v| v.downcast::<AXUIElement>().ok().map(Self))
            .collect()
    }

    pub fn walk(&self) -> impl Iterator<Item = Self> {
        let mut pending = vec![self.clone()];
        std::iter::from_fn(move || {
            let node = pending.pop()?;
            pending.extend(node.children("AXChildren").into_iter().rev());
            Some(node)
        })
        .take(1800)
    }

    pub fn bounds(&self) -> Option<CGRect> {
        let position = self.value("AXPosition")?.downcast::<AXValue>().ok()?;
        let size = self.value("AXSize")?.downcast::<AXValue>().ok()?;
        let mut rect = CGRect::default();
        unsafe {
            if !position.value(AXValueType::CGPoint, NonNull::from(&mut rect.origin).cast())
                || !size.value(AXValueType::CGSize, NonNull::from(&mut rect.size).cast())
            {
                return None;
            }
        }
        Some(rect)
    }

    pub fn resize(&self, mut size: CGSize) -> Result<()> {
        let value = unsafe { AXValue::new(AXValueType::CGSize, NonNull::from(&mut size).cast()) }
            .context("encode AXSize")?;
        ensure!(self.set("AXSize", &value), "AXSize failed");
        Ok(())
    }

    pub fn reposition(&self, mut point: CGPoint) -> Result<()> {
        let value = unsafe { AXValue::new(AXValueType::CGPoint, NonNull::from(&mut point).cast()) }
            .context("encode AXPosition")?;
        ensure!(self.set("AXPosition", &value), "AXPosition failed");
        Ok(())
    }
}

pub struct App {
    pub pid: i32,
    pub root: Node,
}

impl App {
    pub fn new(pid: i32) -> Result<Self> {
        ensure!(pid > 0, "invalid PID");
        ensure!(unsafe { AXIsProcessTrusted() }, "Accessibility permission is required");
        let element = unsafe { AXUIElement::new_application(pid) };
        unsafe { element.set_messaging_timeout(0.4) };
        Ok(Self { pid, root: Node(element) })
    }

    pub fn focus(&self) {
        if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(self.pid) {
            app.activateWithOptions(objc2_app_kit::NSApplicationActivationOptions::empty());
        }
        self.root.enable("AXFrontmost");
    }

    pub fn window(&self) -> Option<Node> {
        self.root
            .child("AXMainWindow")
            .or_else(|| self.root.children("AXWindows").into_iter().next())
    }

    fn post(&self, event: &CGEvent) {
        if self.root.enabled("AXFrontmost") {
            CGEvent::post(CGEventTapLocation::HIDEventTap, Some(event));
        } else {
            CGEvent::post_to_pid(self.pid, Some(event));
        }
    }

    fn pointer(&self, kind: CGEventType, point: CGPoint) {
        if let Some(e) = CGEvent::new_mouse_event(None, kind, point, CGMouseButton::Left) {
            self.post(&e)
        }
    }

    pub fn hover(&self, point: CGPoint, warp: bool) {
        if warp && self.root.enabled("AXFrontmost") {
            CGWarpMouseCursorPosition(point);
        }
        self.pointer(CGEventType::MouseMoved, point)
    }

    pub fn click_at(&self, point: CGPoint) {
        self.hover(point, false);
        self.pointer(CGEventType::LeftMouseDown, point);
        self.pointer(CGEventType::LeftMouseUp, point);
    }

    pub fn click(&self, node: &Node) -> bool {
        if node.action("AXPress") {
            return true;
        }
        let Some(rect) = node.bounds().filter(|r| !r.is_empty()) else {
            return false;
        };
        self.click_at(rect.mid());
        true
    }

    pub fn scroll(&self, point: CGPoint) {
        self.hover(point, true);
        if let Some(e) = CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 1, -430, 0, 0)
        {
            CGEvent::set_location(Some(&e), point);
            self.post(&e);
        }
    }

    fn key(&self, code: u16, flags: CGEventFlags, text: &[u16]) {
        for down in [true, false] {
            if let Some(e) = CGEvent::new_keyboard_event(None, code, down) {
                CGEvent::set_flags(Some(&e), flags);
                if !text.is_empty() {
                    unsafe {
                        CGEvent::keyboard_set_unicode_string(Some(&e), text.len() as _, text.as_ptr())
                    }
                }
                self.post(&e)
            }
        }
    }

    pub fn replace_text(&self, text: &str) {
        self.key(0, CGEventFlags::MaskCommand, &[]);
        for ch in text.chars() {
            self.key(0, CGEventFlags::empty(), ch.encode_utf16(&mut [0; 2]))
        }
    }

    pub fn enter(&self) {
        self.key(36, CGEventFlags::empty(), &[])
    }

    pub fn escape(&self) {
        self.key(53, CGEventFlags::empty(), &[])
    }

    pub fn toggle_info(&self) {
        self.key(34, CGEventFlags::MaskShift, &[])
    }
}

pub fn point(rect: CGRect, x: f64, y: f64) -> CGPoint {
    CGPoint::new(rect.origin.x + rect.size.width * x, rect.origin.y + rect.size.height * y)
}
