use std::{
    collections::{BTreeMap, btree_map::Entry},
    ffi::{CStr, CString, c_char, c_void},
    fs::{self, File, OpenOptions},
    os::{fd::AsRawFd, unix::ffi::OsStrExt},
    path::{Path, PathBuf},
    ptr,
    sync::{Mutex, OnceLock},
};

use glow::HasContext;
use image::RgbaImage;
use khronos_egl as egl;
use libmpv2::Mpv;
use libmpv2_sys as sys;
use tempfile::TempDir;

use media_core::playback::{HardwareDecode, SuperResolution};

use super::{RenderContext, check, end_param, fit, orient, param, render_image};

type Egl = egl::DynamicInstance<egl::EGL1_5>;

const PLATFORM_WAYLAND_KHR: egl::Enum = 0x31d8;
const PLATFORM_SURFACELESS_MESA: egl::Enum = 0x31dd;
const DEVICE_EXT: egl::Int = 0x322c;
const DRM_RENDER_NODE_FILE_EXT: egl::Int = 0x3377;
const EFFICIENCY_SHADER: &str = "Anime4K_Upscale_CNN_x2_S.glsl";
const QUALITY_SHADER: &str = "Anime4K_Upscale_CNN_x2_M.glsl";

static EGL: OnceLock<Result<Egl, String>> = OnceLock::new();
static DISPLAY_USERS: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());
static SURFACELESS_RENDER_NODE: OnceLock<Option<PathBuf>> = OnceLock::new();

pub(super) struct GpuRenderer<'mpv> {
    context: RenderContext<'mpv>,
    framebuffer: Framebuffer,
    mpv: &'mpv Mpv,
    shaders: Option<TempDir>,
    requested: SuperResolution,
    effective: SuperResolution,
    layout: Option<([u32; 2], i64)>,
    redraw: bool,
    _render_node: Option<File>,
    _egl: EglContext,
}

impl<'mpv> GpuRenderer<'mpv> {
    pub(super) fn new(mpv: &'mpv Mpv, hardware_decode: HardwareDecode) -> Result<Self, String> {
        let (egl, framebuffer) = if !dri_prime_requested()
            && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty())
        {
            Self::open_framebuffer(EglPlatform::Wayland)
                .or_else(|_| Self::open_framebuffer(EglPlatform::Surfaceless))?
        } else {
            Self::open_framebuffer(EglPlatform::Surfaceless)?
        };
        if hardware_decode == HardwareDecode::Auto
            && egl.surface.is_none()
            && let Some(path) = SURFACELESS_RENDER_NODE
                .get_or_init(|| Display::open(PLATFORM_SURFACELESS_MESA).ok()?.render_node())
                .as_deref()
                .and_then(Path::to_str)
        {
            let _ = mpv.set_property("vaapi-device", path);
        }
        let render_node = egl
            .display
            .render_node()
            .and_then(|path| OpenOptions::new().read(true).write(true).open(path).ok());
        let mut drm = sys::mpv_opengl_drm_params_v2 {
            fd: -1,
            crtc_id: -1,
            connector_id: -1,
            atomic_request_ptr: ptr::null_mut(),
            render_fd: render_node.as_ref().map_or(-1, AsRawFd::as_raw_fd),
        };
        let mut init = sys::mpv_opengl_init_params {
            get_proc_address: Some(get_proc_address),
            get_proc_address_ctx: ptr::from_ref(egl.display.api).cast_mut().cast(),
        };
        let extra = [
            param(
                sys::mpv_render_param_type_MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
                ptr::from_mut(&mut init).cast(),
            ),
            param(
                sys::mpv_render_param_type_MPV_RENDER_PARAM_DRM_DISPLAY_V2,
                ptr::from_mut(&mut drm).cast(),
            ),
        ];
        let context = RenderContext::new(mpv, c"opengl", &extra)?;
        Ok(Self {
            context,
            framebuffer,
            mpv,
            shaders: None,
            requested: SuperResolution::Off,
            effective: SuperResolution::Off,
            layout: None,
            redraw: false,
            _render_node: render_node,
            _egl: egl,
        })
    }

    fn open_framebuffer(platform: EglPlatform) -> Result<(EglContext, Framebuffer), String> {
        let egl = EglContext::open(platform)?;
        let gl = unsafe {
            glow::Context::from_loader_function(|name| {
                egl.display
                    .api
                    .get_proc_address(name)
                    .map_or(ptr::null(), |address| address as *const _)
            })
        };
        let renderer = unsafe { gl.get_parameter_string(glow::RENDERER) }.to_ascii_lowercase();
        if ["llvmpipe", "softpipe", "swrast", "software", "swiftshader"]
            .iter()
            .any(|name| renderer.contains(name))
        {
            return Err("OpenGL 硬件加速不可用".into());
        }
        Ok((egl, Framebuffer::new(gl)?))
    }

    pub(super) fn set_super_resolution(&mut self, mode: SuperResolution) -> Result<(), String> {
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
        if self.requested != mode {
            self.redraw = true;
            self.requested = mode;
        }
        Ok(())
    }

    pub(super) fn super_resolution(&self) -> SuperResolution {
        self.effective
    }

    pub(super) fn frame(
        &mut self,
        size: [u32; 2],
        rotation: i64,
    ) -> Result<Option<RgbaImage>, String> {
        let size = fit_within(size, self.framebuffer.max_size);
        let layout = (size, rotation);
        if !self.context.has_frame()
            && self
                .layout
                .is_none_or(|previous| previous == layout && !self.redraw)
        {
            return Ok(None);
        }
        self.update_shaders(size, rotation)?;
        self.framebuffer.resize(size)?;
        let mut fbo = sys::mpv_opengl_fbo {
            fbo: self.framebuffer.fbo.0.get() as i32,
            w: size[0] as i32,
            h: size[1] as i32,
            internal_format: glow::RGBA8 as i32,
        };
        let mut block = 0_i32;
        self.context.render(&mut [
            param(
                sys::mpv_render_param_type_MPV_RENDER_PARAM_OPENGL_FBO,
                ptr::from_mut(&mut fbo).cast(),
            ),
            param(
                sys::mpv_render_param_type_MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                ptr::from_mut(&mut block).cast(),
            ),
            end_param(),
        ])?;
        let pixels = self.framebuffer.read()?;
        self.layout = Some(layout);
        self.redraw = false;
        render_image(size, pixels, 0).map(Some)
    }

    fn update_shaders(&mut self, size: [u32; 2], rotation: i64) -> Result<(), String> {
        let mode = if self.requested != SuperResolution::Off
            && self.needs_upscaling(size, rotation)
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

    fn needs_upscaling(&self, size: [u32; 2], rotation: i64) -> bool {
        let [width, height] = orient(size, rotation).map(i64::from);
        let dimension = |key| {
            self.mpv
                .get_property::<i64>(key)
                .ok()
                .filter(|value| *value > 0)
        };
        let Some((video_width, video_height)) =
            dimension("video-out-params/w").zip(dimension("video-out-params/h"))
        else {
            return false;
        };
        width * 5 > video_width * 6
            && height * 5 > video_height * 6
            && video_width * 2 <= i64::from(self.framebuffer.max_size)
            && video_height * 2 <= i64::from(self.framebuffer.max_size)
    }
}

fn set_shader(mpv: &Mpv, path: Option<&Path>) -> Result<(), String> {
    let path = path
        .map(|path| CString::new(path.as_os_str().as_bytes()))
        .transpose()
        .map_err(|error| error.to_string())?;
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

fn fit_within(size: [u32; 2], max: u32) -> [u32; 2] {
    if size[0].max(size[1]) <= max {
        return size;
    }
    fit(size, [max, max])
}

struct Framebuffer {
    gl: glow::Context,
    fbo: glow::NativeFramebuffer,
    color: glow::NativeRenderbuffer,
    size: [u32; 2],
    max_size: u32,
}

impl Framebuffer {
    fn new(gl: glow::Context) -> Result<Self, String> {
        unsafe {
            let fbo = gl.create_framebuffer()?;
            let color = gl
                .create_renderbuffer()
                .inspect_err(|_| gl.delete_framebuffer(fbo))?;
            let max_size =
                gl.get_parameter_i32(glow::MAX_RENDERBUFFER_SIZE)
                    .min(gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE)) as u32;
            Ok(Self {
                gl,
                fbo,
                color,
                size: [0, 0],
                max_size,
            })
        }
    }

    fn resize(&mut self, size: [u32; 2]) -> Result<(), String> {
        if self.size == size {
            return Ok(());
        }
        let [width, height] = size.map(|axis| axis as i32);
        let status = unsafe {
            self.gl
                .bind_renderbuffer(glow::RENDERBUFFER, Some(self.color));
            self.gl
                .renderbuffer_storage(glow::RENDERBUFFER, glow::RGBA8, width, height);
            self.gl.bind_renderbuffer(glow::RENDERBUFFER, None);
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            self.gl.framebuffer_renderbuffer(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::RENDERBUFFER,
                Some(self.color),
            );
            let status = self.gl.check_framebuffer_status(glow::FRAMEBUFFER);
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            status
        };
        if status != glow::FRAMEBUFFER_COMPLETE {
            return Err(format!("OpenGL 帧缓冲不可用（{status:#x}）"));
        }
        self.size = size;
        Ok(())
    }

    fn read(&self) -> Result<Vec<u8>, String> {
        let [width, height] = self.size.map(|axis| axis as i32);
        let mut pixels = vec![0_u8; width as usize * height as usize * 4];
        let error = unsafe {
            self.gl
                .bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.fbo));
            self.gl.read_pixels(
                0,
                0,
                width,
                height,
                glow::BGRA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut pixels)),
            );
            self.gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
            self.gl.get_error()
        };
        if error != glow::NO_ERROR {
            return Err(format!("OpenGL 读取画面失败（{error:#x}）"));
        }
        Ok(pixels)
    }
}

impl Drop for Framebuffer {
    fn drop(&mut self) {
        unsafe {
            self.gl.delete_renderbuffer(self.color);
            self.gl.delete_framebuffer(self.fbo);
        }
    }
}

fn dri_prime_requested() -> bool {
    std::env::var_os("DRI_PRIME").is_some_and(|value| !value.is_empty() && value != "0")
}

enum EglPlatform {
    Wayland,
    Surfaceless,
}

struct Display {
    api: &'static Egl,
    handle: egl::Display,
}

impl Display {
    fn open(platform: egl::Enum) -> Result<Self, String> {
        let api = EGL
            .get_or_init(|| unsafe { Egl::load_required() }.map_err(|error| error.to_string()))
            .as_ref()
            .map_err(Clone::clone)?;
        let mut users = DISPLAY_USERS.lock().unwrap();
        let handle =
            unsafe { api.get_platform_display(platform, ptr::null_mut(), &[egl::ATTRIB_NONE]) }
                .map_err(|error| error.to_string())?;
        match users.entry(handle.as_ptr() as usize) {
            Entry::Occupied(mut users) => *users.get_mut() += 1,
            Entry::Vacant(users) => {
                api.initialize(handle).map_err(|error| error.to_string())?;
                users.insert(1);
            }
        }
        Ok(Self { api, handle })
    }

    fn render_node(&self) -> Option<PathBuf> {
        if dri_prime_requested() {
            return None;
        }
        type QueryDisplay =
            unsafe extern "system" fn(egl::EGLDisplay, egl::Int, *mut egl::Attrib) -> egl::Boolean;
        type QueryDevice = unsafe extern "system" fn(*mut c_void, egl::Int) -> *const c_char;
        let query_display = self.api.get_proc_address("eglQueryDisplayAttribEXT")?;
        let query_device = self.api.get_proc_address("eglQueryDeviceStringEXT")?;
        let query_display: QueryDisplay = unsafe { std::mem::transmute(query_display) };
        let query_device: QueryDevice = unsafe { std::mem::transmute(query_device) };
        let mut device = 0;
        if unsafe { query_display(self.handle.as_ptr(), DEVICE_EXT, &mut device) } == egl::FALSE
            || device == 0
        {
            return None;
        }
        let node = unsafe { query_device(device as *mut c_void, DRM_RENDER_NODE_FILE_EXT) };
        if node.is_null() {
            return None;
        }
        let node = unsafe { CStr::from_ptr(node) };
        Some(std::ffi::OsStr::from_bytes(node.to_bytes()).into())
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        let mut users = DISPLAY_USERS.lock().unwrap();
        let key = self.handle.as_ptr() as usize;
        let count = users.get_mut(&key).unwrap();
        *count -= 1;
        if *count == 0 {
            let _ = self.api.terminate(self.handle);
            users.remove(&key);
        }
    }
}

struct EglContext {
    display: Display,
    surface: Option<egl::Surface>,
    context: Option<egl::Context>,
}

impl EglContext {
    fn open(platform: EglPlatform) -> Result<Self, String> {
        let (platform, surface_type) = match platform {
            EglPlatform::Wayland => (PLATFORM_WAYLAND_KHR, egl::WINDOW_BIT),
            EglPlatform::Surfaceless => (PLATFORM_SURFACELESS_MESA, egl::PBUFFER_BIT),
        };
        let mut state = Self {
            display: Display::open(platform)?,
            surface: None,
            context: None,
        };
        let Display { api, handle } = state.display;
        api.bind_api(egl::OPENGL_API)
            .map_err(|error| error.to_string())?;
        let config = api
            .choose_first_config(
                handle,
                &[
                    egl::SURFACE_TYPE,
                    surface_type,
                    egl::RENDERABLE_TYPE,
                    egl::OPENGL_BIT,
                    egl::RED_SIZE,
                    8,
                    egl::GREEN_SIZE,
                    8,
                    egl::BLUE_SIZE,
                    8,
                    egl::ALPHA_SIZE,
                    8,
                    egl::NONE,
                ],
            )
            .map_err(|error| error.to_string())?
            .ok_or("EGL 没有可用的 OpenGL 配置")?;
        if surface_type == egl::PBUFFER_BIT {
            state.surface = Some(
                api.create_pbuffer_surface(
                    handle,
                    config,
                    &[egl::WIDTH, 1, egl::HEIGHT, 1, egl::NONE],
                )
                .map_err(|error| error.to_string())?,
            );
        }
        state.context = Some(
            api.create_context(
                handle,
                config,
                None,
                &[
                    egl::CONTEXT_MAJOR_VERSION,
                    3,
                    egl::CONTEXT_MINOR_VERSION,
                    3,
                    egl::CONTEXT_OPENGL_PROFILE_MASK,
                    egl::CONTEXT_OPENGL_CORE_PROFILE_BIT,
                    egl::NONE,
                ],
            )
            .map_err(|error| error.to_string())?,
        );
        api.make_current(handle, state.surface, state.surface, state.context)
            .map_err(|error| error.to_string())?;
        Ok(state)
    }
}

impl Drop for EglContext {
    fn drop(&mut self) {
        let Display { api, handle } = self.display;
        let _ = api.release_thread();
        if let Some(context) = self.context {
            let _ = api.destroy_context(handle, context);
        }
        if let Some(surface) = self.surface {
            let _ = api.destroy_surface(handle, surface);
        }
    }
}

unsafe extern "C" fn get_proc_address(context: *mut c_void, name: *const c_char) -> *mut c_void {
    let egl = unsafe { &*context.cast::<Egl>() };
    let Ok(name) = (unsafe { CStr::from_ptr(name) }).to_str() else {
        return ptr::null_mut();
    };
    egl.get_proc_address(name)
        .map_or(ptr::null_mut(), |address| address as *mut _)
}
