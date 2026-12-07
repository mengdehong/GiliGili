use std::{
    ffi::{CString, c_char, c_void},
    ptr::{self, NonNull},
    sync::Arc,
};

use glow::HasContext;
use libmpv2::Mpv;
use libmpv2_sys as sys;
use media_core::playback::{Frame, SharedFrame, SuperResolution};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFType};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetIOSurface, CVPixelBufferPool, kCVPixelBufferHeightKey,
    kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferMetalCompatibilityKey,
    kCVPixelBufferOpenGLCompatibilityKey, kCVPixelBufferPixelFormatTypeKey,
    kCVPixelBufferPoolAllocationThresholdKey, kCVPixelBufferWidthKey, kCVPixelFormatType_32BGRA,
    kCVReturnSuccess as CV_SUCCESS, kCVReturnWouldExceedAllocationThreshold as CV_ALLOCATION_LIMIT,
};
use objc2_io_surface::IOSurfaceRef;
use video_frame::ImportFeedback;

use super::{
    RenderContext, end_param, fit, param, render_image, super_resolution::SuperResolutionState,
};

const CGL_COLOR_SIZE: u32 = 8;
const CGL_ALPHA_SIZE: u32 = 11;
const CGL_ACCELERATED: u32 = 73;
const CGL_OPENGL_PROFILE: u32 = 99;
const CGL_OPENGL_3_2_CORE: u32 = 0x3200;
const POOL_LIMIT: i32 = 4;

#[link(name = "OpenGL", kind = "framework")]
unsafe extern "C" {
    fn CGLChoosePixelFormat(
        attributes: *const u32,
        format: *mut *mut c_void,
        screens: *mut i32,
    ) -> i32;
    fn CGLDestroyPixelFormat(format: *mut c_void) -> i32;
    fn CGLCreateContext(format: *mut c_void, share: *mut c_void, context: *mut *mut c_void) -> i32;
    fn CGLSetCurrentContext(context: *mut c_void) -> i32;
    fn CGLDestroyContext(context: *mut c_void) -> i32;
    fn CGLTexImageIOSurface2D(
        context: *mut c_void,
        target: u32,
        internal_format: u32,
        width: i32,
        height: i32,
        format: u32,
        kind: u32,
        surface: *const IOSurfaceRef,
        plane: u32,
    ) -> i32;
}

pub(super) struct CglRenderer<'mpv> {
    context: RenderContext<'mpv>,
    framebuffer: Framebuffer,
    shared: Option<SharedOutput>,
    super_resolution: SuperResolutionState<'mpv>,
    layout: Option<([u32; 2], i64, bool)>,
    redraw: bool,
    max_size: u32,
    cgl: Cgl,
}

impl<'mpv> CglRenderer<'mpv> {
    pub(super) fn new(mpv: &'mpv Mpv, shared: bool) -> Result<Self, String> {
        let cgl = Cgl::new()?;
        let gl = unsafe {
            glow::Context::from_loader_function(|name| {
                let name = CString::new(name).unwrap();
                get_proc_address(ptr::null_mut(), name.as_ptr())
            })
        };
        let max_size = unsafe {
            gl.get_parameter_i32(glow::MAX_RENDERBUFFER_SIZE)
                .min(gl.get_parameter_i32(glow::MAX_RECTANGLE_TEXTURE_SIZE))
        };
        let max_size = u32::try_from(max_size)
            .ok()
            .filter(|max_size| *max_size > 0)
            .ok_or("CGL 纹理尺寸无效")?;
        let max_texture_size =
            u32::try_from(unsafe { gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE) })
                .ok()
                .filter(|size| *size > 0)
                .ok_or("CGL 纹理尺寸无效")?;
        let framebuffer = Framebuffer::new(gl)?;
        let mut init = sys::mpv_opengl_init_params {
            get_proc_address: Some(get_proc_address),
            get_proc_address_ctx: ptr::null_mut(),
        };
        let context = RenderContext::new(
            mpv,
            c"opengl",
            &[param(
                sys::mpv_render_param_type_MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
                ptr::from_mut(&mut init).cast(),
            )],
        )?;
        Ok(Self {
            context,
            framebuffer,
            shared: shared.then(SharedOutput::default),
            super_resolution: SuperResolutionState::new(mpv, max_texture_size),
            layout: None,
            redraw: false,
            max_size,
            cgl,
        })
    }

    pub(super) fn set_super_resolution(&mut self, mode: SuperResolution) -> Result<(), String> {
        self.redraw |= self.super_resolution.request(mode)?;
        Ok(())
    }

    pub(super) fn super_resolution(&self) -> SuperResolution {
        self.super_resolution.effective()
    }

    pub(super) fn request_redraw(&mut self) {
        self.redraw |= self.layout.is_some();
    }

    pub(super) fn idle(&mut self, trim: bool) -> Result<(), String> {
        if trim {
            if let Some(shared) = &mut self.shared {
                shared.pool = None;
            }
            self.framebuffer.trim();
        }
        self.redraw |= self.context.discard_frame()?;
        Ok(())
    }

    pub(super) fn frame(
        &mut self,
        mut size: [u32; 2],
        rotation: i64,
        mirrored: bool,
    ) -> Result<Option<Frame>, String> {
        if let Some(error) = self
            .shared
            .as_ref()
            .and_then(|shared| shared.feedback.failure())
            .map(str::to_owned)
        {
            self.fallback(&error);
        }
        if size[0].max(size[1]) > self.max_size {
            size = fit(size, [self.max_size; 2]);
        }
        let layout = (size, rotation, mirrored);
        let updated = self.context.has_frame();
        if !updated
            && self
                .layout
                .is_none_or(|previous| previous == layout && !self.redraw)
        {
            return Ok(None);
        }
        self.super_resolution.update()?;
        if let Some(shared) = &mut self.shared {
            let frame = shared.acquire(size).and_then(|buffer| {
                buffer
                    .map(|buffer| {
                        self.framebuffer
                            .render_shared(&self.context, &self.cgl, size, &buffer)?;
                        let frame = video_frame::macos::Frame::new(buffer, shared.feedback.clone());
                        Ok(Frame::Shared(SharedFrame::CoreVideo(Arc::new(frame))))
                    })
                    .transpose()
            });
            match frame {
                Ok(Some(frame)) => {
                    self.layout = Some(layout);
                    self.redraw = false;
                    return Ok(Some(frame));
                }
                Ok(None) => {
                    if updated {
                        render(&self.context, None)?;
                        self.redraw = true;
                    }
                    return Ok(None);
                }
                Err(error) => self.fallback(&error),
            }
        }
        let frame = self.framebuffer.render_pixels(&self.context, size)?;
        self.layout = Some(layout);
        self.redraw = false;
        Ok(Some(Frame::Pixels(frame)))
    }

    fn fallback(&mut self, error: &str) {
        eprintln!("视频共享失败（{error}），已切换到 OpenGL 像素输出");
        self.shared = None;
        self.redraw = true;
    }
}

#[derive(Default)]
struct SharedOutput {
    feedback: Arc<ImportFeedback>,
    pool: Option<Pool>,
}

impl SharedOutput {
    fn acquire(&mut self, size: [u32; 2]) -> Result<Option<CFRetained<CVPixelBuffer>>, String> {
        if self.pool.as_ref().is_none_or(|pool| pool.size != size) {
            self.pool = Some(Pool::new(size)?);
        }
        let pool = self.pool.as_ref().unwrap();
        let mut buffer = ptr::null_mut();
        let status = unsafe {
            CVPixelBufferPool::create_pixel_buffer_with_aux_attributes(
                None,
                &pool.buffers,
                Some(pool.limit.as_opaque()),
                NonNull::from(&mut buffer),
            )
        };
        match status {
            CV_SUCCESS => NonNull::new(buffer)
                .map(|buffer| Some(unsafe { CFRetained::from_raw(buffer) }))
                .ok_or_else(|| "CoreVideo 未返回视频帧".into()),
            CV_ALLOCATION_LIMIT => Ok(None),
            _ => Err(format!("CoreVideo 视频帧分配失败（{status}）")),
        }
    }
}

struct Pool {
    size: [u32; 2],
    buffers: CFRetained<CVPixelBufferPool>,
    limit: CFRetained<CFDictionary<objc2_core_foundation::CFString, CFNumber>>,
}

impl Pool {
    fn new(size: [u32; 2]) -> Result<Self, String> {
        let [width, height] = size.map(|side| CFNumber::new_i32(side as i32));
        let format = CFNumber::new_i32(kCVPixelFormatType_32BGRA as i32);
        let surface = CFDictionary::<CFType, CFType>::empty();
        let yes = CFBoolean::new(true);
        let values: [&CFType; 6] = [&width, &height, &format, &surface, yes, yes];
        let attrs = CFDictionary::from_slices(
            &unsafe {
                [
                    kCVPixelBufferWidthKey,
                    kCVPixelBufferHeightKey,
                    kCVPixelBufferPixelFormatTypeKey,
                    kCVPixelBufferIOSurfacePropertiesKey,
                    kCVPixelBufferMetalCompatibilityKey,
                    kCVPixelBufferOpenGLCompatibilityKey,
                ]
            },
            &values,
        );
        let limit = CFDictionary::from_slices(
            &[unsafe { kCVPixelBufferPoolAllocationThresholdKey }],
            &[&*CFNumber::new_i32(POOL_LIMIT)],
        );
        let mut buffers = ptr::null_mut();
        let status = unsafe {
            CVPixelBufferPool::create(
                None,
                None,
                Some(attrs.as_opaque()),
                NonNull::from(&mut buffers),
            )
        };
        if status != CV_SUCCESS {
            return Err(format!("CoreVideo 缓冲池创建失败（{status}）"));
        }
        let buffers = NonNull::new(buffers).ok_or("CoreVideo 未返回缓冲池")?;
        Ok(Self {
            size,
            buffers: unsafe { CFRetained::from_raw(buffers) },
            limit,
        })
    }
}

struct Framebuffer {
    gl: glow::Context,
    handle: glow::NativeFramebuffer,
    pixels: glow::NativeRenderbuffer,
    pixel_size: Option<[u32; 2]>,
}

impl Framebuffer {
    fn new(gl: glow::Context) -> Result<Self, String> {
        let handle = unsafe { gl.create_framebuffer()? };
        let pixels = unsafe {
            gl.create_renderbuffer()
                .inspect_err(|_| gl.delete_framebuffer(handle))?
        };
        Ok(Self {
            gl,
            handle,
            pixels,
            pixel_size: None,
        })
    }

    fn trim(&mut self) {
        if self.pixel_size.take().is_some() {
            unsafe {
                self.gl
                    .bind_renderbuffer(glow::RENDERBUFFER, Some(self.pixels));
                self.gl
                    .renderbuffer_storage(glow::RENDERBUFFER, glow::RGBA8, 0, 0);
                self.gl.bind_renderbuffer(glow::RENDERBUFFER, None);
            }
        }
    }

    fn render_shared(
        &self,
        context: &RenderContext<'_>,
        cgl: &Cgl,
        size: [u32; 2],
        buffer: &CVPixelBuffer,
    ) -> Result<(), String> {
        let surface =
            CVPixelBufferGetIOSurface(Some(buffer)).ok_or("CoreVideo 视频帧缺少 IOSurface")?;
        let [width, height] = size.map(|side| side as i32);
        let gl = &self.gl;
        let texture = unsafe { gl.create_texture()? };
        let result = self.attach_texture(texture, || unsafe {
            let status = CGLTexImageIOSurface2D(
                cgl.0.as_ptr(),
                glow::TEXTURE_RECTANGLE,
                glow::RGBA8,
                width,
                height,
                glow::BGRA,
                glow::UNSIGNED_INT_8_8_8_8_REV,
                CFRetained::as_ptr(&surface).as_ptr(),
                0,
            );
            (status == 0)
                .then_some(())
                .ok_or_else(|| format!("CGL 导入 IOSurface 失败（{status}）"))
        });
        let result = result.and_then(|()| {
            let result = self.draw(context, size);
            unsafe { gl.finish() };
            result
        });
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.handle));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_RECTANGLE,
                None,
                0,
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.delete_texture(texture);
        }
        result
    }

    fn attach_texture(
        &self,
        texture: glow::NativeTexture,
        storage: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let gl = &self.gl;
        unsafe {
            gl.bind_texture(glow::TEXTURE_RECTANGLE, Some(texture));
            gl.tex_parameter_i32(
                glow::TEXTURE_RECTANGLE,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            let status = storage();
            gl.bind_texture(glow::TEXTURE_RECTANGLE, None);
            status?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.handle));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_RECTANGLE,
                Some(texture),
                0,
            );
            self.check_complete()
        }
    }

    fn check_complete(&self) -> Result<(), String> {
        let gl = &self.gl;
        let (status, error) = unsafe {
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            (status, gl.get_error())
        };
        if status != glow::FRAMEBUFFER_COMPLETE || error != glow::NO_ERROR {
            return Err(format!("CGL 帧缓冲不可用（{status:#x}/{error:#x}）"));
        }
        Ok(())
    }

    fn draw(&self, context: &RenderContext<'_>, [width, height]: [u32; 2]) -> Result<(), String> {
        let fbo = sys::mpv_opengl_fbo {
            fbo: self.handle.0.get() as i32,
            w: width as i32,
            h: height as i32,
            internal_format: glow::RGBA8 as i32,
        };
        render(context, Some(fbo))
    }

    fn render_pixels(
        &mut self,
        context: &RenderContext<'_>,
        size: [u32; 2],
    ) -> Result<super::BgraImage, String> {
        let gl = &self.gl;
        let [width, height] = size.map(|side| side as i32);
        if self.pixel_size != Some(size) {
            unsafe {
                gl.bind_renderbuffer(glow::RENDERBUFFER, Some(self.pixels));
                gl.renderbuffer_storage(glow::RENDERBUFFER, glow::RGBA8, width, height);
                gl.bind_renderbuffer(glow::RENDERBUFFER, None);
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.handle));
                gl.framebuffer_renderbuffer(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::RENDERBUFFER,
                    Some(self.pixels),
                );
            }
            self.check_complete()?;
            self.pixel_size = Some(size);
        }
        self.draw(context, size)?;
        let mut pixels = vec![0; width as usize * height as usize * 4];
        let error = unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.handle));
            gl.read_pixels(
                0,
                0,
                width,
                height,
                glow::BGRA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut pixels)),
            );
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
            gl.get_error()
        };
        if error != glow::NO_ERROR {
            return Err(format!("CGL 读取画面失败（{error:#x}）"));
        }
        render_image(size, pixels, 0)
    }
}

fn render(context: &RenderContext<'_>, mut fbo: Option<sys::mpv_opengl_fbo>) -> Result<(), String> {
    let mut block_for_target_time = i32::from(fbo.is_some());
    let mut skip = 1;
    let target = match &mut fbo {
        Some(fbo) => param(
            sys::mpv_render_param_type_MPV_RENDER_PARAM_OPENGL_FBO,
            ptr::from_mut(fbo).cast(),
        ),
        None => param(
            sys::mpv_render_param_type_MPV_RENDER_PARAM_SKIP_RENDERING,
            ptr::from_mut(&mut skip).cast(),
        ),
    };
    context.render(&mut [
        target,
        param(
            sys::mpv_render_param_type_MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
            ptr::from_mut(&mut block_for_target_time).cast(),
        ),
        end_param(),
    ])
}

impl Drop for Framebuffer {
    fn drop(&mut self) {
        unsafe {
            self.gl.delete_renderbuffer(self.pixels);
            self.gl.delete_framebuffer(self.handle);
        }
    }
}

struct Cgl(NonNull<c_void>);

impl Cgl {
    fn new() -> Result<Self, String> {
        let attributes = [
            CGL_OPENGL_PROFILE,
            CGL_OPENGL_3_2_CORE,
            CGL_ACCELERATED,
            CGL_COLOR_SIZE,
            24,
            CGL_ALPHA_SIZE,
            8,
            0,
        ];
        let mut format = ptr::null_mut();
        let mut screens = 0;
        let status =
            unsafe { CGLChoosePixelFormat(attributes.as_ptr(), &mut format, &mut screens) };
        if status != 0 || format.is_null() {
            return Err(format!("CGL 像素格式不可用（{status}）"));
        }
        let mut context = ptr::null_mut();
        let status = unsafe {
            let status = CGLCreateContext(format, ptr::null_mut(), &mut context);
            CGLDestroyPixelFormat(format);
            status
        };
        if status != 0 {
            return Err(format!("CGL 上下文创建失败（{status}）"));
        }
        let context = Self(NonNull::new(context).ok_or("CGL 未返回上下文")?);
        let status = unsafe { CGLSetCurrentContext(context.0.as_ptr()) };
        if status != 0 {
            return Err(format!("CGL 无法绑定到渲染线程（{status}）"));
        }
        Ok(context)
    }
}

impl Drop for Cgl {
    fn drop(&mut self) {
        unsafe {
            CGLSetCurrentContext(ptr::null_mut());
            CGLDestroyContext(self.0.as_ptr());
        }
    }
}

unsafe extern "C" fn get_proc_address(_context: *mut c_void, name: *const c_char) -> *mut c_void {
    unsafe { libc::dlsym(libc::RTLD_DEFAULT, name) }
}
