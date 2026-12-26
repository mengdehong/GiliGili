mod decoded;

use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd},
    ptr,
    sync::{Arc, Weak},
    time::Duration,
};

use half::f16;
use libmpv2::Mpv;
use libmpv2_sys as sys;
use media_core::playback::{FrameBackend, HardwareDecode};
use media_output::{BgraImage, Frame, SharedFrame};
use video_frame::{
    ImportFeedback, Presentation, VideoRange,
    linux::{Buffer, BufferFormat, ExternalMemory, Frame as Shared, Target},
    yuv::{Hdr10, HdrToSdr},
};

use super::{RenderContext, end_param, param};
use decoded::SurfaceCache;

const SLOTS: usize = 4;
const INIT: u32 = 0x474701;
const TARGET: u32 = 0x474702;
const DECODED: u32 = 0x474703;
const EXPECTED_ABI: u32 = 3;
const TRIM_VA_CACHE_BIT: u32 = 1 << 31;
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(2);

const BUF_RGBA8: u32 = 0;
const BUF_RGB10A2: u32 = 1;
const BUF_RGBA16F: u32 = 2;

const MEM_DMABUF: u32 = 0;
const MEM_OPAQUE: u32 = 1;

#[repr(C)]
#[derive(Default)]
struct Config {
    render_fd: i32,
    device_uuid: [u8; 16],
    has_device_uuid: bool,
    allow_opaque_fd: bool,
    max_size: u32,
    vendor_id: u32,
    compute: bool,
    supports_dmabuf_export: bool,
    supports_opaque_export: bool,
    supports_sync_fd: bool,
    state: *mut c_void,
    download: Option<unsafe extern "C" fn(*mut c_void, u32, *mut u8, usize, i32) -> bool>,
    trim: Option<unsafe extern "C" fn(*mut c_void, u32)>,
}

#[repr(C)]
struct Output {
    width: u32,
    height: u32,
    index: u32,
    format: u32,
    release_fd: i32,
    ready_fd: i32,
    export_fd: i32,
    memory_kind: u32,
    slot_id: u64,
    modifier: u64,
    allocation_size: u64,
    stride: u32,
    offset: u32,
    buffer_is_new: bool,
    dedicated: bool,
    pixels: *mut u8,
    max_luma: f32,
    max_cll: f32,
}

impl Default for Output {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            index: 0,
            format: BUF_RGBA8,
            release_fd: -1,
            ready_fd: -1,
            export_fd: -1,
            memory_kind: MEM_DMABUF,
            slot_id: 0,
            modifier: 0,
            allocation_size: 0,
            stride: 0,
            offset: 0,
            buffer_is_new: false,
            dedicated: false,
            pixels: ptr::null_mut(),
            max_luma: 0.,
            max_cll: 0.,
        }
    }
}

struct Slot {
    buffer: Arc<Buffer>,
    lease: Weak<Shared>,
}

impl Slot {
    fn busy(&self) -> bool {
        self.lease.strong_count() != 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum RedrawState {
    #[default]
    Clean,
    Dirty,
    Backpressure,
}

pub(super) struct NativeRenderer<'mpv> {
    context: RenderContext<'mpv>,
    config: Config,
    _node: Option<File>,
    shared_enabled: bool,
    ten_bit_yuv: bool,
    slots: [Option<Slot>; SLOTS],
    surfaces: SurfaceCache,
    feedback: Arc<ImportFeedback>,
    raw: Option<Arc<ImportFeedback>>,
    hdr: bool,
    redraw: RedrawState,
    layout: Option<([u32; 2], i64, bool, bool)>,
    pub(super) max_size: u32,
    pub(super) compute: bool,
}

impl<'mpv> NativeRenderer<'mpv> {
    pub(super) fn new(
        mpv: &'mpv Mpv,
        hw: HardwareDecode,
        target: Option<&Target>,
    ) -> Result<Self, String> {
        let Some(abi) = crate::playback::library::vulkan_abi_version() else {
            return Err("当前 libmpv 不包含 Vulkan 扩展".into());
        };
        if abi != EXPECTED_ABI {
            return Err(format!("libmpv Vulkan 扩展版本不匹配（{abi}）"));
        }
        let node = target
            .map(|t| OpenOptions::new().read(true).write(true).open(&t.render_node))
            .transpose()
            .map_err(|e| format!("打开 Vulkan 渲染节点失败（{e}）"))?;
        let mut config = Config {
            render_fd: node.as_ref().map_or(-1, AsRawFd::as_raw_fd),
            device_uuid: target.map_or([0; 16], |t| t.device_uuid),
            has_device_uuid: target.is_some_and(|t| t.device_uuid != [0; 16]),
            allow_opaque_fd: target.is_some_and(|t| t.opaque_fd),
            ..Default::default()
        };
        let context = RenderContext::new(
            mpv,
            c"giligili-vulkan-v3",
            &[param(INIT, ptr::from_mut(&mut config).cast())],
        )?;
        if config.state.is_null()
            || config.max_size == 0
            || config.download.is_none()
            || config.trim.is_none()
        {
            return Err("libmpv Vulkan 接口不可用".into());
        }
        if hw != HardwareDecode::Off
            && config.vendor_id != 0x10de
            && let Some(path) = target.and_then(|t| t.render_node.to_str())
        {
            let _ = mpv.set_property("vaapi-device", path);
        }
        let shared_enabled = target.is_some()
            && config.supports_sync_fd
            && (config.supports_dmabuf_export
                || (target.is_some_and(|t| t.opaque_fd) && config.supports_opaque_export));
        let direct_yuv = target.is_some_and(|t| t.direct_yuv);
        Ok(Self {
            context,
            shared_enabled,
            ten_bit_yuv: target.is_some_and(|t| t.ten_bit_yuv),
            _node: node,
            slots: Default::default(),
            surfaces: SurfaceCache::default(),
            feedback: Default::default(),
            raw: direct_yuv.then(Arc::default),
            hdr: target.is_some_and(|t| t.hdr),
            redraw: RedrawState::Clean,
            layout: None,
            max_size: config.max_size,
            compute: config.compute,
            config,
        })
    }

    pub(super) fn is_nvidia(&self) -> bool {
        self.config.vendor_id == 0x10de
    }

    pub(super) fn backend(&self) -> FrameBackend {
        if self.shared_enabled && self.feedback.failure().is_none() {
            FrameBackend::DmaBuf
        } else {
            FrameBackend::Pixels
        }
    }

    pub(super) fn supports_hdr(&self) -> bool {
        self.hdr && self.backend() == FrameBackend::DmaBuf
    }

    pub(super) fn import_failed(&self) -> bool {
        self.shared_enabled
            && (self.feedback.failure().is_some()
                || self.raw.as_ref().is_some_and(|r| r.failure().is_some()))
    }

    pub(super) fn needs_retry(&self) -> bool {
        self.redraw == RedrawState::Backpressure
    }

    pub(super) fn redraw(&mut self) {
        self.redraw = match self.redraw {
            RedrawState::Clean | RedrawState::Dirty => RedrawState::Dirty,
            RedrawState::Backpressure => RedrawState::Backpressure,
        };
    }

    pub(super) fn context_mut(&mut self) -> &mut RenderContext<'mpv> {
        &mut self.context
    }

    fn release(&self, mask: u32) {
        if let Some(trim) = self.config.trim {
            unsafe { trim(self.config.state, mask) };
        }
    }

    pub(super) fn trim(&mut self) {
        self.surfaces.clear();
        if self.raw.as_ref().is_some_and(|raw| raw.failure().is_none()) {
            self.raw = self.shared_enabled.then(Arc::default);
        }
        if self.feedback.failure().is_none() {
            self.feedback = Arc::default();
        }
        let mut mask = TRIM_VA_CACHE_BIT | (1 << SLOTS);
        for (i, slot) in self.slots.iter_mut().enumerate() {
            if slot.as_ref().is_some_and(|s| !s.busy()) {
                *slot = None;
                mask |= 1 << i;
            }
        }
        self.release(mask);
    }

    fn draw_context(
        context: &RenderContext<'_>,
        out: &mut Output,
        sink: Option<&mut decoded::Sink<'_>>,
    ) -> Result<(), String> {
        let mut block = 0_i32;
        let mut request = sink.map(decoded::Sink::request);
        context.render(&mut [
            param(TARGET, ptr::from_mut(out).cast()),
            param(
                sys::mpv_render_param_type_MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                ptr::from_mut(&mut block).cast(),
            ),
            request
                .as_mut()
                .map_or_else(end_param, |r| param(DECODED, ptr::from_mut(r).cast())),
            end_param(),
        ])
    }

    fn shared(
        &mut self,
        size: [u32; 2],
        range: VideoRange,
        direct: bool,
        pq: bool,
        mirrored: bool,
    ) -> Result<Option<Frame>, String> {
        let ten_bit = pq || range == VideoRange::Pq;
        let buf_format = if ten_bit {
            BufferFormat::Rgb10a2Unorm
        } else {
            BufferFormat::Rgba8Unorm
        };
        let c_format = match buf_format {
            BufferFormat::Rgba8Unorm => BUF_RGBA8,
            BufferFormat::Rgb10a2Unorm => BUF_RGB10A2,
            BufferFormat::Rgba16Float => BUF_RGBA16F,
        };
        let reusable = self.slots.iter().position(|slot| {
            slot.as_ref().is_some_and(|s| {
                !s.busy() && [s.buffer.width, s.buffer.height] == size && s.buffer.format == buf_format
            })
        });
        let index = if let Some(i) = reusable {
            i
        } else {
            let Some(i) = self.slots.iter().position(|s| s.as_ref().is_none_or(|s| !s.busy())) else {
                return Ok(None);
            };
            i
        };
        let reuse_existing = reusable.is_some();
        let release_fd = if reuse_existing {
            self.slots[index]
                .as_ref()
                .and_then(|s| s.buffer.take_release_sync())
                .map(IntoRawFd::into_raw_fd)
                .unwrap_or(-1)
        } else {
            -1
        };
        let mut out = Output {
            width: size[0],
            height: size[1],
            index: index as u32,
            format: c_format,
            release_fd,
            ..Default::default()
        };
        let mut sink = self
            .raw
            .as_ref()
            .filter(|f| direct && Arc::strong_count(f) <= SLOTS)
            .cloned()
            .map(|feedback| decoded::Sink {
                output: size,
                range,
                mirrored,
                ten_bit_yuv: self.ten_bit_yuv,
                feedback,
                cache: &mut self.surfaces,
                frame: None,
            });
        let result = Self::draw_context(&self.context, &mut out, sink.as_mut());
        if out.release_fd >= 0 {
            let unconsumed = unsafe { OwnedFd::from_raw_fd(out.release_fd) };
            if reuse_existing && let Some(slot) = &self.slots[index] {
                slot.buffer.set_release_sync(unconsumed);
            }
        }
        let decoded_frame = sink.and_then(|s| s.frame);
        let export_fd = (out.export_fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(out.export_fd) });
        let ready_fd = (out.ready_fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(out.ready_fd) });
        if let Some(frame) = decoded_frame {
            result?;
            #[cfg(feature = "playback-test")]
            {
                static TRACE: std::sync::Once = std::sync::Once::new();
                TRACE.call_once(|| {
                    eprintln!(
                        "Vulkan decoded {:?} {:?} {:?}",
                        match frame.source.source() {
                            Some(video_frame::linux::DecodedSourceKind::DmaBuf(_)) => "dmabuf",
                            _ => "software",
                        },
                        frame.yuv.planes,
                        frame.yuv.color
                    );
                });
            }
            return Ok(Some(Frame::Shared(SharedFrame::Decoded(Arc::new(frame)))));
        }
        result?;
        let Some(ready) = ready_fd else {
            return Err("Vulkan 未导出视频同步文件".into());
        };
        if out.buffer_is_new {
            let Some(fd) = export_fd else {
                return Err("Vulkan 未导出共享显存句柄".into());
            };
            let memory = match out.memory_kind {
                MEM_DMABUF => ExternalMemory::DmaBuf {
                    modifier: out.modifier,
                    stride: out.stride,
                    offset: out.offset,
                },
                MEM_OPAQUE => ExternalMemory::OpaqueFd {
                    allocation_size: out.allocation_size,
                    dedicated: out.dedicated,
                },
                _ => return Err("Vulkan 返回了未知的共享显存类型".into()),
            };
            let buffer = Arc::new(Buffer::new(out.slot_id, buf_format, memory, fd, size[0], size[1]));
            self.slots[index] = Some(Slot { buffer, lease: Weak::new() });
        }
        let Some(slot) = &mut self.slots[index] else {
            return Err("缺少视频缓冲区".into());
        };
        let mut frame = Shared::new(slot.buffer.clone(), Some(ready), self.feedback.clone());
        frame.range = range;
        frame.mirrored = mirrored;
        frame.hdr = pq.then_some(Hdr10 {
            mastering_primaries: [0.; 8],
            min_luma: 0.,
            max_luma: out.max_luma,
            max_cll: out.max_cll,
            max_fall: 0.,
        });
        let frame = Arc::new(frame);
        slot.lease = Arc::downgrade(&frame);
        Ok(Some(Frame::Shared(SharedFrame::DmaBuf(frame))))
    }

    pub(super) fn frame(
        &mut self,
        size: [u32; 2],
        rotation: i64,
        mirrored: bool,
        presentation: Presentation,
        direct: bool,
        pq: bool,
    ) -> Result<Option<Frame>, String> {
        let layout = (size, rotation, mirrored, direct);
        let has_frame = self.context.has_frame();
        if !has_frame
            && self.redraw == RedrawState::Clean
            && !self.import_failed()
            && self.layout.is_none_or(|last| last == layout)
        {
            return Ok(None);
        }
        self.layout = Some(layout);
        if let Some(reason) = self.raw.as_ref().and_then(|raw| raw.failure()) {
            eprintln!("原始帧导入失败（{reason}），切换到 Vulkan 处理后共享");
            self.raw = None;
            self.surfaces.clear();
        }
        if self.shared_enabled {
            let error = if let Some(reason) = self.feedback.failure() {
                reason.to_owned()
            } else {
                match self.shared(size, presentation.range, direct, pq, mirrored) {
                    Ok(Some(frame)) => {
                        self.redraw = RedrawState::Clean;
                        return Ok(Some(frame));
                    }
                    Ok(None) => {
                        if has_frame {
                            self.context.skip_frame()?;
                        }
                        self.redraw = RedrawState::Backpressure;
                        return Ok(None);
                    }
                    Err(e) => e,
                }
            };
            eprintln!("视频共享失败（{error}），已切换到 Vulkan 像素输出");
            self.shared_enabled = false;
            self.trim();
            if pq || presentation.range == VideoRange::Pq {
                self.redraw = RedrawState::Backpressure;
                return Ok(None);
            }
            self.redraw = RedrawState::Dirty;
        }
        let mut pixels = vec![0; size[0] as usize * size[1] as usize * 4];
        let mut out = Output {
            width: size[0],
            height: size[1],
            index: SLOTS as u32,
            format: BUF_RGBA8,
            pixels: pixels.as_mut_ptr(),
            ..Default::default()
        };
        Self::draw_context(&self.context, &mut out, None)?;
        if !out.pixels.is_null() {
            return Err("Vulkan 读取视频像素失败".into());
        }
        let frame = image(size, pixels, BufferFormat::Rgba8Unorm, None)?;
        self.redraw = RedrawState::Clean;
        Ok(Some(Frame::Pixels(frame)))
    }

    pub(super) fn capture(&self, frame: &Shared) -> Result<BgraImage, String> {
        let (index, _) = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.as_ref().map(|s| (i, s)))
            .find(|(_, s)| ptr::eq(s.lease.as_ptr(), frame))
            .ok_or("视频画面已经失效")?;
        let size = [frame.buffer.width, frame.buffer.height];
        let bpp = frame.buffer.format.bytes_per_pixel() as usize;
        let mut pixels = vec![0; size[0] as usize * size[1] as usize * bpp];
        let download = self.config.download.ok_or("无法读取视频画面")?;
        let downloaded = frame
            .readback(CAPTURE_TIMEOUT, || {
                let release_fd = frame
                    .buffer
                    .take_release_sync()
                    .map(IntoRawFd::into_raw_fd)
                    .unwrap_or(-1);
                unsafe {
                    download(
                        self.config.state,
                        index as u32,
                        pixels.as_mut_ptr(),
                        pixels.len(),
                        release_fd,
                    )
                }
            })
            .ok_or("等待共享视频帧超时")?;
        if !downloaded {
            return Err("Vulkan 截图失败".into());
        }
        let tone = (frame.buffer.format != BufferFormat::Rgba8Unorm)
            .then(|| frame.hdr.map(HdrToSdr::new).unwrap_or_default());
        let image = image(size, pixels, frame.buffer.format, tone)?;
        if !frame.mirrored {
            return Ok(image);
        }
        let mut data = image.into_bgra();
        image::imageops::flip_horizontal_in_place(&mut data);
        Ok(BgraImage::from_bgra(data))
    }
}

fn image(
    size: [u32; 2],
    mut pixels: Vec<u8>,
    format: BufferFormat,
    pq: Option<HdrToSdr>,
) -> Result<BgraImage, String> {
    let pixels = match format {
        BufferFormat::Rgba8Unorm => {
            for pixel in pixels.as_chunks_mut::<4>().0 {
                *pixel = (u32::from_be_bytes(*pixel) >> 8 | 0xff00_0000).to_le_bytes();
            }
            pixels
        }
        BufferFormat::Rgb10a2Unorm => {
            let tone = pq.unwrap_or_default();
            for pixel in pixels.as_chunks_mut::<4>().0 {
                let packed = u32::from_le_bytes(*pixel);
                *pixel =
                    tone.bgra([0, 10, 20].map(|shift| ((packed >> shift) & 1023u32) as f32 / 1023.));
            }
            pixels
        }
        BufferFormat::Rgba16Float => {
            let tone = pq.unwrap_or_default();
            let mut out = Vec::with_capacity(size[0] as usize * size[1] as usize * 4);
            for pixel in pixels.as_chunks::<8>().0 {
                let rgb = [0, 2, 4].map(|off| f16::from_le_bytes([pixel[off], pixel[off + 1]]).to_f32());
                out.extend_from_slice(&tone.bgra(rgb));
            }
            out
        }
    };
    image::RgbaImage::from_raw(size[0], size[1], pixels)
        .map(BgraImage::from_bgra)
        .ok_or_else(|| "视频画面尺寸无效".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdr_readback_converts_rgba_to_opaque_bgra() {
        let data =
            image([2, 1], vec![255, 10, 0, 0, 0, 20, 255, 128], BufferFormat::Rgba8Unorm, None).unwrap();
        assert_eq!(data.into_bgra().into_raw(), [0, 10, 255, 255, 255, 20, 0, 255]);
    }

    #[test]
    fn pq_readback_preserves_channel_order_and_ten_bit_precision() {
        let values = [511_u32, 302, 781];
        let packed = values[0] | values[1] << 10 | values[2] << 20 | 3 << 30;
        let data = image(
            [1, 1],
            packed.to_le_bytes().to_vec(),
            BufferFormat::Rgb10a2Unorm,
            Some(HdrToSdr::default()),
        )
        .unwrap();
        assert_eq!(
            data.into_bgra().into_raw(),
            video_frame::pq_to_bgra(values.map(|v| v as f32 / 1023.))
        );
    }

    #[test]
    fn half_float_readback_converts_rgb_to_opaque_bgra() -> Result<(), String> {
        let values = [0.25, 0.5, 0.75];
        let pixels = values
            .into_iter()
            .chain([0.])
            .flat_map(|v| f16::from_f32(v).to_le_bytes())
            .collect();
        let data = image([1, 1], pixels, BufferFormat::Rgba16Float, None)?;
        assert_eq!(data.into_bgra().into_raw(), video_frame::pq_to_bgra(values));
        Ok(())
    }
}
