use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    ffi::{CStr, c_char, c_void},
    ptr::NonNull,
};

use nsh_platform_ios::{ComponentContext, NativeComponent};
use objc2_ui_kit::UIView;
use serde_json::Value;

unsafe extern "C" {
    fn giligili_video_new(id: u64) -> NonNull<c_void>;
    fn giligili_video_send(view: NonNull<c_void>, bytes: *const u8, count: usize);
    fn giligili_video_release(view: NonNull<c_void>);
}

thread_local! {
    static NEXT: Cell<u64> = const {Cell::new(1)};
    static EVENTS: RefCell<BTreeMap<u64,ComponentContext>> = const {RefCell::new(BTreeMap::new())};
}

struct Video {
    id: u64,
    view: NonNull<c_void>,
}

pub fn make(context: ComponentContext) -> Box<dyn NativeComponent> {
    let id = NEXT.get();
    NEXT.set(id.wrapping_add(1));
    EVENTS.with_borrow_mut(|contexts| contexts.insert(id, context));
    // SAFETY: NSH constructs and destroys UIKit components on the main thread.
    let view = unsafe { giligili_video_new(id) };
    Box::new(Video { id, view })
}

impl Video {
    fn send(&self, command: bool, name: &str, value: Option<&Value>) {
        if let Ok(bytes) = serde_json::to_vec(&(command, name, value)) {
            // SAFETY: The live view borrows the bytes only for the duration of this call.
            unsafe {
                giligili_video_send(self.view, bytes.as_ptr(), bytes.len());
            }
        }
    }
}

impl NativeComponent for Video {
    fn view(&self) -> &UIView {
        // SAFETY: giligili_video_new transfers one retain of a UIView subclass.
        unsafe { self.view.cast::<UIView>().as_ref() }
    }

    fn set_prop(&mut self, name: &str, value: Option<&Value>) {
        self.send(false, name, value);
    }

    fn command(&mut self, name: &str, value: &Value) {
        self.send(true, name, Some(value));
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        EVENTS.with_borrow_mut(|contexts| contexts.remove(&self.id));
        // SAFETY: Remove the event path before balancing the single Swift retain.
        unsafe { giligili_video_release(self.view) };
    }
}

/// # Safety
/// Swift lends the NUL-terminated name and count bytes on the main actor.
/// A late asynchronous callback can only look up a stale ID.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn giligili_video_event(
    id: u64,
    name: *const c_char,
    json: *const u8,
    count: usize,
) {
    let Some(context) = EVENTS.with_borrow(|contexts| contexts.get(&id).cloned()) else {
        return;
    };
    if count > 65536 || json.is_null() || name.is_null() {
        return;
    }
    // SAFETY: Swift's withCString and withUnsafeBytes cover the two borrows.
    let (event, data) = unsafe {
        (
            CStr::from_ptr(name),
            std::slice::from_raw_parts(json, count),
        )
    };
    if let (Ok(event), Ok(data)) = (event.to_str(), serde_json::from_slice(data)) {
        context.emit(event, data);
    }
}
