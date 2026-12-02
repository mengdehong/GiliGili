#[cfg(target_os = "linux")]
mod gpu;

use std::{
    ffi::{CStr, c_void},
    marker::PhantomData,
    ptr::{self, NonNull},
    sync::Arc,
};

use gpui_kit::RenderImage;
use libmpv2::Mpv;
use libmpv2_sys as sys;
use serde::{Deserialize, Serialize};
use smallvec::smallvec;

use super::software::SoftwareRenderer;

const DEFAULT_SIZE: [u32; 2] = [640, 360];

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HardwareDecode {
    Off,
    #[default]
    Auto,
    AutoCopy,
}

impl HardwareDecode {
    pub const ALL: [Self; 3] = [Self::Off, Self::Auto, Self::AutoCopy];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::Auto => "自动",
            Self::AutoCopy => "自动（复制回内存）",
        }
    }

    fn mpv_value(self, gpu: bool) -> &'static str {
        match self {
            Self::Off => "no",
            Self::Auto if gpu => "auto",
            Self::Auto | Self::AutoCopy => "auto-copy",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SuperResolution {
    #[default]
    Off,
    Efficiency,
    Quality,
}

impl SuperResolution {
    pub const ALL: [Self; 3] = [Self::Off, Self::Efficiency, Self::Quality];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::Efficiency => "效率",
            Self::Quality => "画质",
        }
    }
}

enum Output<'mpv> {
    #[cfg(target_os = "linux")]
    Gpu(Box<gpu::GpuRenderer<'mpv>>),
    Software(SoftwareRenderer<'mpv>),
}

pub struct Renderer<'mpv> {
    mpv: &'mpv Mpv,
    output: Output<'mpv>,
}

impl<'mpv> Renderer<'mpv> {
    pub fn new(
        mpv: &'mpv Mpv,
        hardware_decode: HardwareDecode,
        super_resolution: SuperResolution,
    ) -> Result<Self, String> {
        #[cfg(target_os = "linux")]
        let gpu = gpu::GpuRenderer::new(mpv).ok().map(Box::new);
        #[cfg(target_os = "linux")]
        let output = match gpu {
            Some(renderer) => Output::Gpu(renderer),
            None => Output::Software(SoftwareRenderer::new(mpv)?),
        };
        #[cfg(not(target_os = "linux"))]
        let output = Output::Software(SoftwareRenderer::new(mpv)?);
        let mut renderer = Self { mpv, output };
        renderer.set_hardware_decode(hardware_decode)?;
        renderer.set_super_resolution(super_resolution)?;
        Ok(renderer)
    }

    pub fn set_hardware_decode(&mut self, mode: HardwareDecode) -> Result<(), String> {
        self.mpv
            .set_property("hwdec", mode.mpv_value(self.supports_super_resolution()))
            .map_err(|error| error.to_string())
    }

    pub fn set_super_resolution(&mut self, mode: SuperResolution) -> Result<(), String> {
        match (&mut self.output, mode) {
            #[cfg(target_os = "linux")]
            (Output::Gpu(renderer), mode) => renderer.set_super_resolution(mode),
            (Output::Software(_), _) => Ok(()),
        }
    }

    pub fn supports_super_resolution(&self) -> bool {
        match &self.output {
            #[cfg(target_os = "linux")]
            Output::Gpu(_) => true,
            Output::Software(_) => false,
        }
    }

    pub fn super_resolution(&self) -> SuperResolution {
        match &self.output {
            #[cfg(target_os = "linux")]
            Output::Gpu(renderer) => renderer.super_resolution(),
            Output::Software(_) => SuperResolution::Off,
        }
    }

    pub fn frame(
        &mut self,
        display_size: Option<[u32; 2]>,
        rotation: i64,
        viewport: [u32; 2],
    ) -> Result<Option<Arc<RenderImage>>, String> {
        let video_size = display_size.unwrap_or(DEFAULT_SIZE);
        let size = fit(video_size, orient(viewport, rotation));
        match &mut self.output {
            #[cfg(target_os = "linux")]
            Output::Gpu(renderer) => renderer.frame(orient(size, rotation), rotation),
            Output::Software(renderer) => renderer.frame(size, rotation),
        }
    }
}

fn fit(size: [u32; 2], bounds: [u32; 2]) -> [u32; 2] {
    let [width, height] = size.map(|axis| u64::from(axis.max(1)));
    let [bound_w, bound_h] = bounds.map(u64::from);
    if bound_w == 0 || bound_h == 0 {
        return [width as u32, height as u32];
    }
    if width * bound_h > height * bound_w {
        [bound_w as u32, (height * bound_w / width).max(1) as u32]
    } else {
        [(width * bound_h / height).max(1) as u32, bound_h as u32]
    }
}

fn orient([width, height]: [u32; 2], rotation: i64) -> [u32; 2] {
    if rotation.rem_euclid(180) == 90 {
        [height, width]
    } else {
        [width, height]
    }
}

pub(super) fn render_image(
    size: [u32; 2],
    mut pixels: Vec<u8>,
    rotation: i64,
) -> Result<Arc<RenderImage>, String> {
    for alpha in pixels.iter_mut().skip(3).step_by(4) {
        *alpha = 255;
    }
    let image = image::RgbaImage::from_raw(size[0], size[1], pixels).ok_or("视频画面尺寸无效")?;
    let image = match rotation.rem_euclid(360) {
        90 => image::imageops::rotate90(&image),
        180 => image::imageops::rotate180(&image),
        270 => image::imageops::rotate270(&image),
        _ => image,
    };
    Ok(Arc::new(RenderImage::new(smallvec![image::Frame::new(
        image
    )])))
}

pub(super) struct RenderContext<'mpv> {
    context: NonNull<sys::mpv_render_context>,
    mpv: PhantomData<&'mpv Mpv>,
}

impl<'mpv> RenderContext<'mpv> {
    pub(super) fn new(
        mpv: &'mpv Mpv,
        api: &CStr,
        extra: &[sys::mpv_render_param],
    ) -> Result<Self, String> {
        let mut context = ptr::null_mut();
        let mut params = smallvec::SmallVec::<[_; 5]>::new();
        params.push(param(
            sys::mpv_render_param_type_MPV_RENDER_PARAM_API_TYPE,
            api.as_ptr().cast_mut().cast(),
        ));
        params.extend_from_slice(extra);
        params.push(end_param());
        check(unsafe {
            sys::mpv_render_context_create(&mut context, mpv.ctx.as_ptr(), params.as_mut_ptr())
        })?;
        Ok(Self {
            context: NonNull::new(context).ok_or("播放器未返回渲染上下文")?,
            mpv: PhantomData,
        })
    }

    pub(super) fn has_frame(&self) -> bool {
        let flags = unsafe { sys::mpv_render_context_update(self.context.as_ptr()) };
        flags & u64::from(sys::mpv_render_update_flag_MPV_RENDER_UPDATE_FRAME) != 0
    }

    pub(super) fn render(&self, params: &mut [sys::mpv_render_param]) -> Result<(), String> {
        check(unsafe { sys::mpv_render_context_render(self.context.as_ptr(), params.as_mut_ptr()) })
    }
}

impl Drop for RenderContext<'_> {
    fn drop(&mut self) {
        unsafe { sys::mpv_render_context_free(self.context.as_ptr()) };
    }
}

pub(super) fn param(type_: sys::mpv_render_param_type, data: *mut c_void) -> sys::mpv_render_param {
    sys::mpv_render_param { type_, data }
}

pub(super) fn end_param() -> sys::mpv_render_param {
    param(
        sys::mpv_render_param_type_MPV_RENDER_PARAM_INVALID,
        ptr::null_mut(),
    )
}

fn check(code: i32) -> Result<(), String> {
    if code < 0 {
        return Err(sys::mpv_error_str(code).into());
    }
    Ok(())
}
