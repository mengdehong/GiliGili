use nsh_engine::HostCall;
use serde_json::Value;
use std::sync::Mutex;

static EXPORT: Mutex<Option<HostCall>> = Mutex::new(None);

pub(super) fn export(parent: usize, mut call: HostCall) {
    let Value::String(data) = call.take_data() else {
        return call.reject("Invalid document");
    };
    {
        let mut pending = EXPORT.lock().unwrap_or_else(|e| e.into_inner());
        if pending.is_some() {
            return call.reject("Document picker in use");
        }
        *pending = Some(call);
    }
    unsafe extern "C" {
        fn giligili_export_settings(parent: usize, bytes: *const u8, length: usize);
    }
    unsafe { giligili_export_settings(parent, data.as_ptr(), data.len()) };
}

#[unsafe(no_mangle)]
pub extern "C" fn giligili_export_result(result: i32) {
    let call = EXPORT.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(call) = call {
        match result {
            0 | 1 => call.resolve(Value::Bool(result == 1)),
            _ => call.reject("Cannot export settings document"),
        }
    }
}
