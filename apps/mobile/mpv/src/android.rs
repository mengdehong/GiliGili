use super::*;
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JClass, JObject, JString},
    sys::{jlong, jstring},
};
use std::{ffi::c_void, path::Path};

pub(super) struct Target {
    vm: JavaVM,
    surface: Option<GlobalRef>,
}

pub(super) fn validate(mpv: &Mpv) -> Result<(), String> {
    if mpv.get_property::<String>("current-vo").as_deref() != Ok("mediacodec_embed")
        || mpv.get_property::<String>("hwdec-current").as_deref() != Ok("mediacodec")
    {
        return Err("native decoder unavailable".into());
    }
    Ok(())
}

impl Target {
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
        if let Some(surface) = &self.surface {
            init.set_option("wid", surface.as_obj().as_raw() as i64)?;
            init.set_option("vo", "mediacodec_embed")?;
            init.set_option("hwdec", "mediacodec")?;
            init.set_option("hwdec-codecs", "all")?;
        } else {
            init.set_option("vid", "no")?;
        }
        Ok::<_, libmpv2::Error>(())
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_giligili_lab_MpvPlayer_open(
    mut env: JNIEnv,
    _: JClass,
    surface: JObject,
    data: JString,
) -> jlong {
    let Ok(vm) = env.get_java_vm() else { return 0 };
    let Ok(data) = env.get_string(&data) else {
        return 0;
    };
    let Ok(request) = serde_json::from_str::<Request>(&String::from(data)) else {
        return 0;
    };
    let surface = if surface.is_null() {
        None
    } else {
        env.new_global_ref(surface).ok()
    };
    if request.audio_only != surface.is_none() {
        return 0;
    }
    open(Target { vm, surface }, request)
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_giligili_lab_MpvPlayer_control(
    _: JNIEnv,
    _: JClass,
    id: jlong,
    op: i32,
    value: jlong,
) {
    control(id, op, value)
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_giligili_lab_MpvPlayer_poll(
    env: JNIEnv,
    _: JClass,
    id: jlong,
) -> jstring {
    poll(id)
        .and_then(|data| env.new_string(data).ok())
        .map(JString::into_raw)
        .unwrap_or(std::ptr::null_mut())
}
