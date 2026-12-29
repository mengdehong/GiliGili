use std::{
    collections::VecDeque,
    ffi::c_void,
    os::fd::{BorrowedFd, FromRawFd, OwnedFd},
    ptr,
    sync::Arc,
};

use smallvec::SmallVec;
use video_frame::{
    BgraImage, ImportFeedback, VideoRange,
    linux::{
        Decoded, DecodedSource, DecodedSourceKind, DmaObject, DmaPlaneLayout, DmaSurface, DrmFourcc,
    },
    yuv::{CapturePlanes, Plane, Planes, Transfer, Yuv},
};

use super::super::color::Description;

const SOURCE_DMA: u32 = 0;
const SOURCE_SW: u32 = 1;

const FMT_NV12: u32 = 0;
const FMT_P010: u32 = 1;
const FMT_YUV420P: u32 = 2;
const FMT_YUV420P10: u32 = 3;

const SURFACE_CACHE_CAP: usize = 64;

#[repr(C)]
#[derive(Clone, Copy)]
struct NativeDmaObject {
    fd: i32,
    size: u64,
    modifier: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NativeDmaPlane {
    object_index: u32,
    offset: u32,
    stride: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NativeSwPlane {
    data: *const u8,
    stride: u32,
    width: u32,
    height: u32,
}

#[repr(C)]
struct Native {
    owner: *mut c_void,
    release: Option<unsafe extern "C" fn(*mut c_void)>,
    download: Option<unsafe extern "C" fn(*mut c_void, *mut Native) -> bool>,
    surface_id: u64,
    cache_generation: u64,
    source_kind: u32,
    pixel_format: u32,
    drm_fourcc: u32,
    coded_width: u32,
    coded_height: u32,
    crop_x0: i32,
    crop_y0: i32,
    crop_x1: i32,
    crop_y1: i32,
    num_objects: u32,
    num_planes: u32,
    objects: [NativeDmaObject; 4],
    dma_planes: [NativeDmaPlane; 4],
    sw_planes: [NativeSwPlane; 3],
    sync_fd: i32,
    surface_is_new: bool,
    pts: f64,
    description: Description,
}

#[derive(Default)]
pub(super) struct SurfaceCache {
    generation: u64,
    entries: VecDeque<(u64, Arc<DmaSurface>)>,
}

impl SurfaceCache {
    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }

    fn get_or_import(&mut self, image: &Native) -> Option<Arc<DmaSurface>> {
        if self.generation != image.cache_generation {
            self.entries.clear();
            self.generation = image.cache_generation;
        }
        if !image.surface_is_new
            && let Some((_, surface)) = self.entries.iter().find(|(id, _)| *id == image.surface_id)
        {
            return Some(surface.clone());
        }
        let format = DrmFourcc::try_from(image.drm_fourcc).ok()?;
        let num_objects = usize::try_from(image.num_objects).ok()?;
        let num_planes = usize::try_from(image.num_planes).ok()?;
        if !(1..=4).contains(&num_objects) || !(2..=4).contains(&num_planes) {
            return None;
        }
        let mut objects = SmallVec::<[DmaObject; 4]>::new();
        for obj in image.objects.iter().take(num_objects) {
            if obj.fd < 0 || obj.size == 0 {
                return None;
            }
            let fd = unsafe { BorrowedFd::borrow_raw(obj.fd) }.try_clone_to_owned().ok()?;
            objects.push(DmaObject { fd, size: obj.size, modifier: obj.modifier });
        }
        let mut planes = SmallVec::<[DmaPlaneLayout; 4]>::new();
        for plane in image.dma_planes.iter().take(num_planes) {
            let object_index = u8::try_from(plane.object_index).ok()?;
            if usize::from(object_index) >= objects.len() || plane.stride == 0 {
                return None;
            }
            planes.push(DmaPlaneLayout {
                object_index,
                offset: plane.offset,
                stride: plane.stride,
            });
        }
        let surface = Arc::new(DmaSurface {
            surface_id: image.surface_id,
            coded_size: [image.coded_width, image.coded_height],
            format,
            objects,
            planes,
        });
        if let Some(pos) = self.entries.iter().position(|(id, _)| *id == image.surface_id) {
            self.entries.remove(pos);
        } else if self.entries.len() == SURFACE_CACHE_CAP {
            self.entries.pop_front();
        }
        self.entries.push_back((image.surface_id, surface.clone()));
        Some(surface)
    }
}

struct Lease {
    image: Native,
    surface: Option<Arc<DmaSurface>>,
}

unsafe impl Send for Lease {}
unsafe impl Sync for Lease {}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(release) = self.image.release {
            unsafe { release(self.image.owner) };
        }
    }
}

impl Native {
    fn planes_kind(&self) -> Option<Planes> {
        match self.pixel_format {
            FMT_NV12 => Some(Planes::EightBit),
            FMT_P010 => Some(Planes::TenBit),
            FMT_YUV420P => Some(Planes::Yuv420p),
            FMT_YUV420P10 => Some(Planes::Yuv420p10),
            _ => None,
        }
    }

    fn sw_plane(&self, index: usize, channels: usize, ten_bit: bool) -> Option<Plane<'_>> {
        let p = self.sw_planes.get(index)?;
        let width = usize::try_from(p.width).ok()?;
        let height = usize::try_from(p.height).ok()?;
        let stride = usize::try_from(p.stride).ok()?;
        let row = width.checked_mul(channels)?.checked_mul(if ten_bit { 2 } else { 1 })?;
        if p.data.is_null() || width == 0 || height == 0 || stride < row {
            return None;
        }
        let len = stride.checked_mul(height - 1)?.checked_add(row)?;
        if len > isize::MAX as usize {
            return None;
        }
        Some(Plane {
            data: unsafe { std::slice::from_raw_parts(p.data, len) },
            stride,
            width,
            height,
        })
    }

    fn software_2(&self, ten_bit: bool) -> Option<[Plane<'_>; 2]> {
        Some([self.sw_plane(0, 1, ten_bit)?, self.sw_plane(1, 2, ten_bit)?])
    }

    fn software_3(&self, ten_bit: bool) -> Option<[Plane<'_>; 3]> {
        Some([
            self.sw_plane(0, 1, ten_bit)?,
            self.sw_plane(1, 1, ten_bit)?,
            self.sw_plane(2, 1, ten_bit)?,
        ])
    }

    fn capture_planes(&self) -> Option<CapturePlanes<'_>> {
        match self.planes_kind()? {
            Planes::EightBit => self.software_2(false).map(CapturePlanes::BiPlanar),
            Planes::TenBit => self.software_2(true).map(CapturePlanes::BiPlanar),
            Planes::Yuv420p => self.software_3(false).map(CapturePlanes::TriPlanar),
            Planes::Yuv420p10 => self.software_3(true).map(CapturePlanes::TriPlanar),
        }
    }
}

impl DecodedSource for Lease {
    fn source(&self) -> Option<DecodedSourceKind<'_>> {
        if let Some(surface) = &self.surface {
            return Some(DecodedSourceKind::DmaBuf(surface));
        }
        match self.image.planes_kind()? {
            Planes::EightBit => self.image.software_2(false).map(DecodedSourceKind::Software2Plane),
            Planes::TenBit => self.image.software_2(true).map(DecodedSourceKind::Software2Plane),
            Planes::Yuv420p => self.image.software_3(false).map(DecodedSourceKind::Software3Plane),
            Planes::Yuv420p10 => self.image.software_3(true).map(DecodedSourceKind::Software3Plane),
        }
    }

    fn capture(&self, yuv: Yuv, visible_rect: [u32; 4], output: [u32; 2]) -> Result<BgraImage, String> {
        let copy;
        let (image, planes_kind) = if let Some(download) = self.image.download {
            let mut downloaded: Native = unsafe { std::mem::zeroed() };
            if !unsafe { download(self.image.owner, &mut downloaded) } {
                return Err("VA-API 截图下载失败".into());
            }
            copy = Lease { image: downloaded, surface: None };
            let kind = copy.image.planes_kind().ok_or("VA-API 截图格式无效")?;
            (&copy.image, kind)
        } else {
            (&self.image, yuv.planes)
        };
        let capture_yuv = Yuv { planes: planes_kind, ..yuv };
        let planes = image.capture_planes().ok_or("无效的视频平面")?;
        if matches!(capture_yuv.color.transfer, Transfer::Pq | Transfer::Hlg) {
            super::super::color::capture_hdr_yuv(capture_yuv, planes, visible_rect, output)
        } else {
            capture_yuv.capture(planes, visible_rect, output)
        }
    }
}

#[repr(C)]
pub(super) struct Request {
    data: *mut c_void,
    accept: unsafe extern "C" fn(*mut c_void, *const Native) -> bool,
}

pub(super) struct Sink<'a> {
    pub output: [u32; 2],
    pub range: VideoRange,
    pub mirrored: bool,
    pub ten_bit_yuv: bool,
    pub feedback: Arc<ImportFeedback>,
    pub cache: &'a mut SurfaceCache,
    pub frame: Option<Decoded>,
}

impl Sink<'_> {
    pub(super) fn request(&mut self) -> Request {
        Request { data: ptr::from_mut(self).cast(), accept }
    }

    fn receive(&mut self, image: &Native) -> Option<Decoded> {
        if image.owner.is_null()
            || image.release.is_none()
            || !(1..=16384).contains(&image.coded_width)
            || !(1..=16384).contains(&image.coded_height)
        {
            return None;
        }
        let x0 = u32::try_from(image.crop_x0).ok()?;
        let y0 = u32::try_from(image.crop_y0).ok()?;
        let x1 = u32::try_from(image.crop_x1).ok()?;
        let y1 = u32::try_from(image.crop_y1).ok()?;
        if x1 <= x0 || y1 <= y0 || x1 > image.coded_width || y1 > image.coded_height {
            return None;
        }
        let visible_rect = [x0, y0, x1 - x0, y1 - y0];
        let color = image.description.color(true)?;
        let planes = image.planes_kind()?;
        if planes.is_ten_bit() && !self.ten_bit_yuv {
            return None;
        }
        if !color.supports(planes) {
            return None;
        }
        if self.range == VideoRange::Pq && !matches!(color.transfer, Transfer::Pq | Transfer::Hlg) {
            return None;
        }
        let surface = match image.source_kind {
            SOURCE_DMA => Some(self.cache.get_or_import(image)?),
            SOURCE_SW => {
                image.capture_planes()?;
                None
            }
            _ => return None,
        };
        let ready = (image.sync_fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(image.sync_fd) });
        let yuv = Yuv { color, planes, pts: image.pts, generation: 0 };
        Some(Decoded::new(
            Box::new(Lease { image: unsafe { ptr::read(image) }, surface }),
            [image.coded_width, image.coded_height],
            visible_rect,
            self.output,
            yuv,
            self.mirrored,
            self.range,
            ready,
            self.feedback.clone(),
        ))
    }
}

unsafe extern "C" fn accept(data: *mut c_void, image: *const Native) -> bool {
    let sink = unsafe { &mut *data.cast::<Sink<'_>>() };
    sink.frame = sink.receive(unsafe { &*image });
    sink.frame.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn odd_p010_planes_reject_short_rows_and_release_only_after_last_reference() {
        unsafe extern "C" fn release(data: *mut c_void) {
            unsafe { &*data.cast::<AtomicUsize>() }.fetch_add(1, Ordering::Relaxed);
        }
        let count = AtomicUsize::default();
        let mut buf = [0u8; 256];
        let mut native: Native = unsafe { std::mem::zeroed() };
        native.owner = ptr::from_ref(&count).cast_mut().cast();
        native.release = Some(release);
        native.pixel_format = FMT_P010;
        native.coded_width = 7;
        native.coded_height = 5;
        native.sw_planes[0] = NativeSwPlane {
            data: buf.as_mut_ptr(),
            stride: 16,
            width: 7,
            height: 5,
        };
        native.sw_planes[1] = NativeSwPlane {
            data: buf.as_mut_ptr(),
            stride: 14,
            width: 4,
            height: 3,
        };
        assert!(native.software_2(true).is_none());
        native.sw_planes[1].stride = 16;
        assert!(native.software_2(true).is_some());
        let lease = Arc::new(Lease { image: native, surface: None });
        let in_flight = lease.clone();
        drop(lease);
        assert_eq!(count.load(Ordering::Relaxed), 0);
        drop(in_flight);
        assert_eq!(count.load(Ordering::Relaxed), 1);
    }
}
