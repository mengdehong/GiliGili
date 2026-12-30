use super::*;
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JClass, JLongArray, JObject, JString},
    sys::{jlong, jstring},
};
use std::{ffi::c_void, path::Path};

pub(super) struct Target {
    vm: JavaVM,
    surface: Option<GlobalRef>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Runtime {
    pub audio_only: bool,
    pub gpu_vo: bool,
    pub hardware: DecodeMode,
}

fn validate_state(
    runtime: &Runtime,
    current_vo: Option<&str>,
    hwdec: Option<&str>,
) -> Result<(), String> {
    if runtime.audio_only {
        return Ok(());
    }
    let hwdec = hwdec.unwrap_or("");
    if runtime.gpu_vo {
        if !matches!(current_vo, Some("gpu-next" | "gpu")) {
            return Err("gpu video output unavailable".into());
        }
        if runtime.hardware == DecodeMode::Software {
            if !matches!(hwdec, "" | "no") {
                return Err("software decoder unavailable".into());
            }
        } else if !matches!(hwdec, "mediacodec-copy" | "mediacodec" | "no" | "") {
            return Err("native decoder unavailable".into());
        }
        return Ok(());
    }
    if current_vo != Some("mediacodec_embed") || hwdec != "mediacodec" {
        return Err("native decoder unavailable".into());
    }
    Ok(())
}

pub(super) fn validate(mpv: &Mpv, runtime: &Runtime) -> Result<(), String> {
    let vo = mpv.get_property::<String>("current-vo").ok();
    let hwdec = mpv.get_property::<String>("hwdec-current").ok();
    validate_state(runtime, vo.as_deref(), hwdec.as_deref())
}

pub(super) fn platform() -> MobilePlatform {
    MobilePlatform::AndroidGles
}

pub(super) fn gpu_enabled(runtime: &Runtime) -> bool {
    runtime.gpu_vo
}

pub(super) fn default_decode(runtime: &Runtime) -> MobileDecodePath {
    if runtime.hardware == DecodeMode::Software {
        MobileDecodePath::Software
    } else if runtime.gpu_vo {
        MobileDecodePath::CopyBack
    } else {
        MobileDecodePath::ZeroCopy
    }
}

#[cfg(target_os = "android")]
pub(super) fn log_info(message: &str) {
    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(
            prio: std::ffi::c_int,
            tag: *const std::ffi::c_char,
            text: *const std::ffi::c_char,
        ) -> std::ffi::c_int;
    }
    let sanitized = message.replace('\0', " ");
    if let Ok(text) = std::ffi::CString::new(sanitized) {
        unsafe {
            __android_log_write(4, c"gili-mpv".as_ptr(), text.as_ptr());
        }
    }
}

#[cfg(not(target_os = "android"))]
pub(super) fn log_info(_: &str) {}

pub(super) fn resize(mpv: &Mpv, runtime: &Runtime, width: u32, height: u32) {
    if runtime.gpu_vo && width > 0 && height > 0 {
        let value = format!("{width}x{height}");
        let _ = mpv.set_property("android-surface-size", value.as_str());
    }
}

impl Target {
    pub(super) fn runtime(&self, request: &Request) -> Runtime {
        let audio_only = request.audio_only || self.surface.is_none();
        let prefers_gpu = !audio_only
            && MobileEnhancementProfile::prefers_gpu_output(
                request.super_resolution.into(),
                request.source_height,
                request.source_fps,
                request.hdr_content,
            );
        let gpu_vo = !audio_only && (request.hardware == DecodeMode::Software || prefers_gpu);
        Runtime {
            audio_only,
            gpu_vo,
            hardware: request.hardware,
        }
    }

    pub(super) fn initialize(&self) -> Result<jni::AttachGuard<'_>, String> {
        let vm = &self.vm;
        let attached = vm.attach_current_thread().map_err(|e| e.to_string())?;
        unsafe {
            libmpv2_sys::load_checked(Path::new("libmpv.so"), |lib| {
                let set_vm = lib
                    .get::<unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32>(
                        c"av_jni_set_java_vm".to_bytes_with_nul(),
                    )
                    .map_err(std::io::Error::other)?;
                if set_vm(vm.get_java_vm_pointer().cast(), std::ptr::null_mut()) < 0 {
                    return Err(std::io::Error::other("JNI initialization"));
                }
                Ok(())
            })
        }
        .map_err(|e| e.to_string())?;
        Ok(attached)
    }

    pub(super) fn configure(
        &self,
        init: &libmpv2::MpvInitializer,
        request: &Request,
    ) -> libmpv2::Result<()> {
        init.set_option("ao", "audiotrack")?;
        if let Some(ca) = &request.ca {
            init.set_option("tls-ca-file", ca.as_str())?;
        }
        let runtime = self.runtime(request);
        if let Some(surface) = &self.surface {
            init.set_option("wid", surface.as_obj().as_raw() as i64)?;
            if runtime.gpu_vo {
                init.set_option("vo", "gpu-next,gpu")?;
                init.set_option("gpu-context", "android")?;
                for (name, value) in [
                    ("scale", "spline36"),
                    ("dscale", "hermite"),
                    ("cscale", "spline36"),
                    ("dither", "no"),
                    ("correct-downscaling", "yes"),
                    ("linear-downscaling", "no"),
                    ("sigmoid-upscaling", "no"),
                    ("hdr-compute-peak", "no"),
                ] {
                    set_optional(init, name, value)?;
                }
                configure_shader_cache(init, request.shader_dir.as_deref())?;
                if let Some([w, h]) = request.surface_size
                    && w > 0
                    && h > 0
                {
                    let size = format!("{w}x{h}");
                    set_optional(init, "android-surface-size", size.as_str())?;
                }
                if request.hardware == DecodeMode::Software {
                    init.set_option("hwdec", "no")?;
                } else {
                    init.set_option("hwdec", "mediacodec-copy")?;
                    init.set_option("hwdec-codecs", "all")?;
                }
                if request.hdr.enabled() {
                    set_optional(init, "target-colorspace-hint", "yes")?;
                }
            } else {
                init.set_option("vo", "mediacodec_embed")?;
                init.set_option("hwdec", "mediacodec")?;
                init.set_option("hwdec-codecs", "all")?;
            }
        } else {
            init.set_option("vid", "no")?;
        }
        Ok(())
    }
}

#[cfg(target_os = "android")]
fn install_panic_log() {
    use std::sync::OnceLock;
    static INSTALLED: OnceLock<()> = OnceLock::new();
    INSTALLED.get_or_init(|| {
        #[link(name = "log")]
        unsafe extern "C" {
            fn __android_log_write(
                prio: std::ffi::c_int,
                tag: *const std::ffi::c_char,
                text: *const std::ffi::c_char,
            ) -> std::ffi::c_int;
        }
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let location = info
                .location()
                .map_or_else(String::new, ToString::to_string);
            let mode = if cfg!(panic = "abort") {
                "abort"
            } else {
                "unwind"
            };
            let text = std::ffi::CString::new(
                format!("gili-mpv panic mode={mode} at={location}").replace('\0', " "),
            )
            .unwrap_or_default();
            unsafe {
                __android_log_write(6, c"gili-mpv".as_ptr(), text.as_ptr());
            }
            previous(info);
        }));
    });
}

#[cfg(not(target_os = "android"))]
fn install_panic_log() {}

fn clear_jni_exception(env: &JNIEnv) {
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_giligili_MpvPlayer_open(
    mut env: JNIEnv,
    _: JClass,
    surface: JObject,
    data: JString,
) -> jlong {
    install_panic_log();
    let Ok(vm) = env.get_java_vm() else {
        clear_jni_exception(&env);
        return 0;
    };
    let Ok(data) = env.get_string(&data) else {
        clear_jni_exception(&env);
        return 0;
    };
    let Ok(request) = serde_json::from_str::<Request>(&String::from(data)) else {
        return 0;
    };
    let surface = if surface.is_null() {
        None
    } else {
        match env.new_global_ref(surface) {
            Ok(global) => Some(global),
            Err(_) => {
                clear_jni_exception(&env);
                None
            }
        }
    };
    if request.audio_only != surface.is_none() {
        return 0;
    }
    open(Target { vm, surface }, request)
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_giligili_MpvPlayer_control(
    _: JNIEnv,
    _: JClass,
    id: jlong,
    op: i32,
    value: jlong,
) {
    control(id, op, value)
}

#[derive(Default)]
pub(super) struct MetadataCache {
    revision: Option<u64>,
    info: Option<Arc<media_core::playback::PlaybackInfo>>,
    enhancement: Enhancement,
}

impl MetadataCache {
    pub(super) fn update(&mut self, status: &Status) -> bool {
        if self.revision == Some(status.seek_revision)
            && self.info == status.info
            && self.enhancement == status.super_resolution
        {
            return false;
        }
        self.revision = Some(status.seek_revision);
        self.info.clone_from(&status.info);
        self.enhancement = status.super_resolution;
        true
    }
}

fn hot_state(snapshot: &Snapshot<'_>) -> [jlong; 12] {
    let phase = match snapshot.phase {
        "playing" => 1,
        "paused" => 2,
        "ended" => 3,
        "failed" => 4,
        _ => 5,
    };
    let [width, height] = snapshot
        .size
        .map(|size| size.map(jlong::from))
        .unwrap_or([-1, -1]);
    let optional = |value: Option<u64>| value.map_or(-1, |n| n as jlong);
    [
        phase,
        snapshot.position as jlong,
        snapshot.duration as jlong,
        optional(snapshot.buffer_ms),
        optional(snapshot.buffer_end),
        snapshot.revision as jlong,
        width,
        height,
        snapshot.dropped_frames as jlong,
        jlong::from(snapshot.frame) | (jlong::from(snapshot.seekable) << 1),
        optional(snapshot.video_bitrate),
        optional(snapshot.audio_bitrate),
    ]
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_giligili_MpvPlayer_poll(
    env: JNIEnv,
    _: JClass,
    id: jlong,
    state: JLongArray,
) -> jstring {
    let Some(update) = poll(id) else {
        return std::ptr::null_mut();
    };
    let snapshot = snapshot(&update.status, update.frame);
    if env
        .set_long_array_region(&state, 0, &hot_state(&snapshot))
        .is_err()
    {
        clear_jni_exception(&env);
        return std::ptr::null_mut();
    }
    if !update.metadata_changed {
        return std::ptr::null_mut();
    }
    let Ok(data) = serde_json::to_string(&snapshot.metadata) else {
        return std::ptr::null_mut();
    };
    match env.new_string(data) {
        Ok(value) => value.into_raw(),
        Err(_) => {
            clear_jni_exception(&env);
            std::ptr::null_mut()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hot_poll_keeps_dynamic_values_out_of_metadata() {
        let mut cache = MetadataCache::default();
        let mut status = Status::default();
        assert!(cache.update(&status));
        assert_eq!(
            hot_state(&snapshot(&status, false)),
            [5, 0, 0, -1, -1, 0, -1, -1, 0, 0, -1, -1]
        );
        status.position = 2.25;
        status.duration = 7.;
        status.display_size = Some([640, 360]);
        status.phase = Phase::Playing;
        status.seekable = true;
        status.stats.buffer_seconds = Some(0.5);
        status.stats.buffer_end_seconds = Some(2.75);
        status.stats.video_bitrate = Some(4000);
        status.stats.audio_bitrate = Some(512);
        status.stats.decoder_dropped_frames = Some(1);
        status.stats.output_dropped_frames = Some(2);
        assert!(!cache.update(&status));
        assert_eq!(
            hot_state(&snapshot(&status, true)),
            [1, 2250, 7000, 500, 2750, 0, 640, 360, 3, 3, 4000, 512]
        );
        status.seek_revision = 1;
        assert!(cache.update(&status));
        assert_eq!(hot_state(&snapshot(&status, false))[5], 1);
        status.info = Some(Arc::default());
        assert!(cache.update(&status));
        status.info = Some(Arc::default());
        assert!(!cache.update(&status));
        status.info = None;
        assert!(cache.update(&status));
    }

    #[test]
    fn metadata_tracks_hdr_and_codec_changes_at_the_same_revision() -> Result<(), serde_json::Error>
    {
        let mut cache = MetadataCache::default();
        let mut status = Status {
            info: Some(Arc::new(media_core::playback::PlaybackInfo {
                video: Some(media_core::playback::VideoStreamInfo {
                    codec: Some("hevc".into()),
                    source_fps: Some(24.0),
                    ..Default::default()
                }),
                ..Default::default()
            })),
            ..Default::default()
        };
        assert!(cache.update(&status));
        if let Some(info) = status.info.as_mut()
            && let Some(video) = Arc::make_mut(info).video.as_mut()
        {
            video.color.dynamic_range = Some(DynamicRange::Hdr10);
        }
        assert!(cache.update(&status));
        let value = snapshot(&status, true);
        let metadata = serde_json::to_value(&value.metadata)?;
        assert_eq!(metadata["range"], "pq");
        assert_eq!(metadata["videoCodec"], "hevc");
        assert_eq!(metadata["sourceFps"], 24.);
        assert!(metadata.get("position").is_none());
        let full = serde_json::to_value(value)?;
        assert_eq!(full.as_object().map(serde_json::Map::len), Some(22));
        assert_eq!(full["range"], "pq");
        assert_eq!(full["frame"], true);
        Ok(())
    }

    #[test]
    fn android_validation_matches_zero_copy_gpu_and_software_modes() {
        let zero_copy = Runtime {
            audio_only: false,
            gpu_vo: false,
            hardware: DecodeMode::Auto,
        };
        assert!(validate_state(&zero_copy, Some("mediacodec_embed"), Some("mediacodec")).is_ok());
        assert!(validate_state(&zero_copy, Some("gpu-next"), Some("mediacodec")).is_err());
        assert!(validate_state(&zero_copy, Some("mediacodec_embed"), Some("no")).is_err());

        let software = Runtime {
            audio_only: false,
            gpu_vo: true,
            hardware: DecodeMode::Software,
        };
        assert!(validate_state(&software, Some("gpu-next"), Some("no")).is_ok());
        assert!(validate_state(&software, Some("gpu"), Some("")).is_ok());
        assert!(validate_state(&software, Some("gpu-next"), Some("mediacodec")).is_err());
        assert!(validate_state(&software, Some("mediacodec_embed"), Some("no")).is_err());

        let hw_sr = Runtime {
            audio_only: false,
            gpu_vo: true,
            hardware: DecodeMode::Auto,
        };
        assert!(validate_state(&hw_sr, Some("gpu-next"), Some("mediacodec-copy")).is_ok());
        assert!(validate_state(&hw_sr, Some("gpu"), Some("mediacodec")).is_ok());
        assert!(validate_state(&hw_sr, Some("gpu-next"), Some("no")).is_ok());
        assert!(validate_state(&hw_sr, Some("mediacodec_embed"), Some("mediacodec")).is_err());

        let audio = Runtime {
            audio_only: true,
            gpu_vo: false,
            hardware: DecodeMode::Auto,
        };
        assert!(validate_state(&audio, None, None).is_ok());

        assert!(!MobileEnhancementProfile::prefers_gpu_output(
            SuperResolution::ArtCnnC4F16,
            Some(2160),
            Some(30.),
            false
        ));
        assert!(!MobileEnhancementProfile::prefers_gpu_output(
            SuperResolution::ArtCnnC4F16,
            Some(1080),
            Some(30.),
            true
        ));
        assert!(MobileEnhancementProfile::prefers_gpu_output(
            SuperResolution::ArtCnnC4F16,
            Some(1080),
            Some(60.),
            false
        ));
    }
}
