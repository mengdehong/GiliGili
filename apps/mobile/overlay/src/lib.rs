#![cfg_attr(not(test), deny(clippy::indexing_slicing))]

pub use danmaku_core::{advanced, batch::plan, subjects};

#[cfg(any(test, target_os = "android", target_os = "ios", target_os = "tvos"))]
pub mod picture;

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_giligili_VideoOverlay_nextMotion(
    env: jni::JNIEnv<'_>,
    _: jni::objects::JClass<'_>,
    elapsed_ms: f64,
    position_ms: i64,
    rate: f32,
    active: jni::sys::jboolean,
    data: jni::objects::JDoubleArray<'_>,
) -> jni::sys::jint {
    let mut state = [0.; 6];
    if env.get_array_length(&data).ok() != Some(6)
        || env.get_double_array_region(&data, 0, &mut state).is_err()
    {
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        return -1;
    }
    let status =
        danmaku_core::batch::motion(elapsed_ms, position_ms, rate, active != 0, &mut state);
    if status > 0 && env.set_double_array_region(&data, 0, &state).is_err() {
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        return -1;
    }
    status
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_giligili_VideoOverlay_layoutBatch(
    env: jni::JNIEnv<'_>,
    _: jni::objects::JClass<'_>,
    data: jni::objects::JDoubleArray<'_>,
) -> jni::sys::jboolean {
    let Ok(n) = env.get_array_length(&data) else {
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        return 0;
    };
    let Ok(len) = usize::try_from(n) else {
        return 0;
    };
    if !danmaku_core::batch::valid_size(len) {
        return 0;
    }
    let mut copy = vec![0.; len];
    let ok = env.get_double_array_region(&data, 0, &mut copy).is_ok()
        && plan(&mut copy)
        && env.set_double_array_region(&data, 0, &copy).is_ok();
    if !ok && env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    u8::from(ok)
}

/// # Safety
/// The caller passes an exclusive writable buffer of `count` initialized
/// doubles, aligned and valid until this synchronous function returns.
#[cfg(any(target_os = "ios", target_os = "tvos"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn giligili_next_motion(
    elapsed_ms: f64,
    position_ms: i64,
    rate: f32,
    active: i32,
    state: *mut f64,
    count: usize,
) -> i32 {
    if count != 6 || state.is_null() || !state.is_aligned() {
        return -1;
    }
    // SAFETY: provided by Swift's withUnsafeMutableBufferPointer scope.
    let buf = unsafe { &mut *(state as *mut [f64; 6]) };
    danmaku_core::batch::motion(elapsed_ms, position_ms, rate, active != 0, buf)
}

/// # Safety
/// The caller passes the exclusive writable buffer of `count` initialized
/// doubles, aligned and valid until this synchronous function returns.
#[cfg(any(target_os = "ios", target_os = "tvos"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn giligili_plan_comments(values: *mut f64, count: usize) -> i32 {
    if !danmaku_core::batch::valid_size(count) || values.is_null() || !values.is_aligned() {
        return 0;
    }
    // SAFETY: provided by Swift's withUnsafeMutableBufferPointer scope.
    plan(unsafe { std::slice::from_raw_parts_mut(values, count) }) as i32
}
