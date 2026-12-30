use super::*;
use std::ffi::{CStr, CString, c_char};

pub(super) struct Target(i64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Runtime {
    pub audio_only: bool,
    pub hardware: DecodeMode,
}

pub(super) fn platform() -> MobilePlatform {
    MobilePlatform::AppleMetal
}

pub(super) fn gpu_enabled(runtime: &Runtime) -> bool {
    !runtime.audio_only
}

pub(super) fn default_decode(runtime: &Runtime) -> MobileDecodePath {
    match runtime.hardware {
        DecodeMode::Software => MobileDecodePath::Software,
        DecodeMode::Compatible => MobileDecodePath::CopyBack,
        DecodeMode::Auto => MobileDecodePath::ZeroCopy,
    }
}

pub(super) fn log_info(_: &str) {}

impl Target {
    pub(super) fn runtime(&self, request: &Request) -> Runtime {
        Runtime {
            audio_only: request.audio_only || self.0 == 0,
            hardware: request.hardware,
        }
    }

    pub(super) fn configure(
        &self,
        init: &libmpv2::MpvInitializer,
        request: &Request,
    ) -> libmpv2::Result<()> {
        if request.audio_only || self.0 == 0 {
            return init.set_option("vid", "no");
        }
        init.set_option("wid", self.0)?;
        init.set_option("vo", "gpu-next")?;
        init.set_option("gpu-api", "vulkan")?;
        init.set_option("gpu-context", "moltenvk")?;
        init.set_option("keepaspect", false)?;
        set_optional(init, "hdr-compute-peak", "no")?;
        set_optional(init, "allow-delayed-peak-detect", "yes")?;
        configure_shader_cache(init, request.shader_dir.as_deref())?;
        match request.hardware {
            DecodeMode::Software => {
                init.set_option("hwdec", "no")?;
            }
            DecodeMode::Compatible => {
                init.set_option("hwdec", "videotoolbox-copy")?;
                init.set_option("hwdec-codecs", "all")?;
            }
            DecodeMode::Auto => {
                init.set_option("hwdec", "videotoolbox")?;
                init.set_option("hwdec-codecs", "all")?;
            }
        }
        if request.hdr.enabled() {
            set_optional(init, "target-colorspace-hint", "yes")?;
        }
        Ok(())
    }
}

pub(super) fn validate(mpv: &Mpv, runtime: &Runtime) -> Result<(), String> {
    if runtime.audio_only {
        return Ok(());
    }
    if mpv.get_property::<String>("current-vo").as_deref() != Ok("gpu-next") {
        return Err("Metal video output unavailable".into());
    }
    if runtime.hardware == DecodeMode::Software {
        let hwdec = mpv
            .get_property::<String>("hwdec-current")
            .unwrap_or_default();
        if !matches!(hwdec.as_str(), "" | "no") {
            return Err("software decoder unavailable".into());
        }
    }
    Ok(())
}

pub(super) fn resize(_: &Mpv, _: &Runtime, _: u32, _: u32) {}

#[unsafe(no_mangle)]
unsafe extern "C" fn giligili_mpv_open(layer: i64, request: *const c_char) -> i64 {
    if request.is_null() {
        return 0;
    }
    let bytes = unsafe { CStr::from_ptr(request) }.to_bytes();
    let Ok(request) = serde_json::from_slice::<Request>(bytes) else {
        return 0;
    };
    if !request.audio_only && layer == 0 {
        return 0;
    }
    open(Target(if request.audio_only { 0 } else { layer }), request)
}

#[unsafe(no_mangle)]
extern "C" fn giligili_mpv_control(id: i64, command: i32, value: i64) {
    control(id, command, value);
}

#[unsafe(no_mangle)]
extern "C" fn giligili_mpv_poll(id: i64) -> *mut c_char {
    poll(id)
        .and_then(|update| serde_json::to_string(&snapshot(&update.status, update.frame)).ok())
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
