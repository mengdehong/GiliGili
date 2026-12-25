#![allow(non_upper_case_globals, non_camel_case_types, non_snake_case)]

#[cfg(not(any(target_os = "ios", target_os = "tvos")))]
include!("dynamic.rs");

#[cfg(any(target_os = "ios", target_os = "tvos"))]
macro_rules! mpv_api {
    ($($api:tt)*) => {
        unsafe extern "C" {
            $($api)*
            pub fn mpv_get_time_ns(ctx: *mut mpv_handle) -> i64;
        }
    };
}

#[cfg(any(target_os = "ios", target_os = "tvos"))]
include!("bindings.rs");

pub fn mpv_error_str(e: mpv_error) -> &'static str {
    let raw = unsafe { mpv_error_string(e) };
    unsafe { ::std::ffi::CStr::from_ptr(raw) }.to_str().unwrap()
}
