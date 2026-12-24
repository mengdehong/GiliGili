use super::*;
use std::ffi::{CStr, CString, c_char};

pub(super) struct Target(i64);

impl Target {
    pub(super) fn configure(
        &self,
        init: &libmpv2::MpvInitializer,
        _: &Request,
    ) -> libmpv2::Result<()> {
        init.set_option("wid", self.0)?;
        init.set_option("vo", "gpu-next")?;
        init.set_option("gpu-api", "vulkan")?;
        init.set_option("gpu-context", "moltenvk")?;
        init.set_option("keepaspect", false)?;
        init.set_option("hwdec", "videotoolbox")?;
        init.set_option("hwdec-codecs", "all")
    }
}

pub(super) fn validate(mpv: &Mpv) -> Result<(), String> {
    if mpv.get_property::<String>("current-vo").as_deref() != Ok("gpu-next") {
        return Err("Metal video output unavailable".into());
    }
    Ok(())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn giligili_mpv_open(layer: i64, request: *const c_char) -> i64 {
    if layer == 0 || request.is_null() {
        return 0;
    }
    let bytes = unsafe { CStr::from_ptr(request) }.to_bytes();
    let Ok(request) = serde_json::from_slice::<Request>(bytes) else {
        return 0;
    };
    open(Target(layer), request)
}

#[unsafe(no_mangle)]
extern "C" fn giligili_mpv_control(id: i64, command: i32, value: i64) {
    control(id, command, value);
}

#[unsafe(no_mangle)]
extern "C" fn giligili_mpv_poll(id: i64) -> *mut c_char {
    poll(id)
        .and_then(|value| CString::new(value).ok())
        .map(CString::into_raw)
        .unwrap_or(std::ptr::null_mut())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn giligili_mpv_free(value: *mut c_char) {
    if !value.is_null() {
        drop(unsafe { CString::from_raw(value) });
    }
}
