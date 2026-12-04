#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
use std::{ffi::CString, fs, path::Path, ptr};

use libmpv2::Mpv;
use libmpv2_sys as sys;
use media_core::playback::SuperResolution;
use tempfile::TempDir;

use super::{check, orient};
use crate::playback::dimensions;

const EFFICIENCY_SHADER: &str = "Anime4K_Upscale_CNN_x2_S.glsl";
const QUALITY_SHADER: &str = "Anime4K_Upscale_CNN_x2_M.glsl";

pub(super) struct SuperResolutionState<'mpv> {
    mpv: &'mpv Mpv,
    requested: SuperResolution,
    effective: SuperResolution,
    shaders: Option<TempDir>,
    max_texture_size: u32,
}

impl<'mpv> SuperResolutionState<'mpv> {
    pub(super) fn new(mpv: &'mpv Mpv, max_texture_size: u32) -> Self {
        Self {
            mpv,
            requested: SuperResolution::Off,
            effective: SuperResolution::Off,
            shaders: None,
            max_texture_size,
        }
    }

    pub(super) fn request(&mut self, mode: SuperResolution) -> Result<bool, String> {
        if self.requested == mode {
            return Ok(false);
        }
        if mode != SuperResolution::Off && self.shaders.is_none() {
            let shaders = tempfile::tempdir().map_err(|error| error.to_string())?;
            fs::write(
                shaders.path().join(EFFICIENCY_SHADER),
                include_bytes!("shaders/Anime4K_Upscale_CNN_x2_S.glsl"),
            )
            .and_then(|()| {
                fs::write(
                    shaders.path().join(QUALITY_SHADER),
                    include_bytes!("shaders/Anime4K_Upscale_CNN_x2_M.glsl"),
                )
            })
            .map_err(|error| error.to_string())?;
            self.shaders = Some(shaders);
        }
        self.requested = mode;
        Ok(true)
    }

    pub(super) fn effective(&self) -> SuperResolution {
        self.effective
    }

    pub(super) fn update(&mut self, size: [u32; 2], rotation: i64) -> Result<(), String> {
        let mode = if self.requested != SuperResolution::Off
            && dimensions(self.mpv, "video-out-params/w", "video-out-params/h").is_some_and(
                |source| needs_upscaling(orient(size, rotation), source, self.max_texture_size),
            )
            && self
                .mpv
                .get_property::<String>("hwdec-current")
                .is_ok_and(|mode| mode != "no" && !mode.is_empty())
        {
            self.requested
        } else {
            SuperResolution::Off
        };
        if mode == self.effective {
            return Ok(());
        }
        let shader = match mode {
            SuperResolution::Off => None,
            SuperResolution::Efficiency => Some(EFFICIENCY_SHADER),
            SuperResolution::Quality => Some(QUALITY_SHADER),
        };
        let path = self
            .shaders
            .as_ref()
            .zip(shader)
            .map(|(dir, name)| dir.path().join(name));
        set_shader(self.mpv, path.as_deref())?;
        self.effective = mode;
        Ok(())
    }
}

fn needs_upscaling(output: [u32; 2], source: [u32; 2], max_texture_size: u32) -> bool {
    output.into_iter().zip(source).all(|(output, source)| {
        let source = u64::from(source);
        u64::from(output) * 5 > source * 6 && source * 2 <= u64::from(max_texture_size)
    })
}

fn set_shader(mpv: &Mpv, path: Option<&Path>) -> Result<(), String> {
    let path = path
        .map(|path| {
            #[cfg(unix)]
            let bytes = path.as_os_str().as_bytes();
            #[cfg(windows)]
            let bytes = path
                .to_str()
                .ok_or("播放器无法识别 shader 路径")?
                .as_bytes();
            CString::new(bytes).map_err(|error| error.to_string())
        })
        .transpose()?;
    let mut value = path.as_ref().map(|path| sys::mpv_node {
        u: sys::mpv_node__bindgen_ty_1 {
            string: path.as_ptr().cast_mut(),
        },
        format: sys::mpv_format_MPV_FORMAT_STRING,
    });
    let mut list = sys::mpv_node_list {
        num: i32::from(path.is_some()),
        values: value.as_mut().map_or(ptr::null_mut(), ptr::from_mut),
        keys: ptr::null_mut(),
    };
    let mut node = sys::mpv_node {
        u: sys::mpv_node__bindgen_ty_1 { list: &mut list },
        format: sys::mpv_format_MPV_FORMAT_NODE_ARRAY,
    };
    check(unsafe {
        sys::mpv_set_property(
            mpv.ctx.as_ptr(),
            c"glsl-shaders".as_ptr(),
            sys::mpv_format_MPV_FORMAT_NODE,
            ptr::from_mut(&mut node).cast(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::needs_upscaling;

    #[test]
    fn upscaling_requires_both_axes_above_cutoff_and_within_texture_limit() {
        assert!(!needs_upscaling([120, 61], [100, 50], 200));
        assert!(!needs_upscaling([121, 60], [100, 50], 200));
        assert!(needs_upscaling([121, 61], [100, 50], 200));
        assert!(!needs_upscaling([121, 61], [100, 50], 199));
        assert!(!needs_upscaling([61, 121], [50, 100], 199));
    }
}
