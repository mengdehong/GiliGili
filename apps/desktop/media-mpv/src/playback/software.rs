use std::{mem::MaybeUninit, ptr, slice, thread};

use libmpv2::Mpv;
use libmpv2_sys as sys;
use media_output::BgraImage;

use super::renderer::{RenderContext, end_param, param};

const ALIGNMENT: usize = 64;
const BLOCK_PIXELS: usize = ALIGNMENT / 4;
const ALPHA_MASK: u32 = u32::from_ne_bytes([0, 0, 0, 255]);
const TILE: usize = 16;
const PARALLEL_PIXELS: usize = 2_100_000;
const PARALLEL_THREADS: usize = 4;

#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct AlignedBlock([u32; BLOCK_PIXELS]);

#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub(super) struct HeapPin {
    size: usize,
    guards: [Option<Vec<u8>>; 2],
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
impl HeapPin {
    const MIN_BYTES: usize = 1024 * 1024;
    const MAX_BYTES: usize = 32 * 1024 * 1024 - 64 * 1024;
    const PROBE_BYTES: usize = 128 * 1024;
    const GUARD_BYTES: usize = 2048;

    pub(super) const fn new() -> Self {
        Self { size: 0, guards: [None, None] }
    }

    fn capture_guard(end: usize, len: usize) -> Option<Vec<u8>> {
        let probe = len.min(Self::PROBE_BYTES);
        let mut temps = Vec::new();
        let mut pinned = None;
        for _ in 0..8 {
            let mut guard = std::hint::black_box(Vec::<u8>::with_capacity(probe));
            let addr = guard.as_ptr() as usize;
            if addr >= end && addr - end < 128 * 1024 {
                guard.resize(Self::GUARD_BYTES, 0);
                guard.shrink_to_fit();
                pinned = Some(guard);
                break;
            }
            temps.push(guard);
        }
        drop(temps);
        pinned
    }

    pub(super) fn ensure(&mut self, len: usize) {
        if self.size == len {
            return;
        }
        self.clear();
        if !(Self::MIN_BYTES..=Self::MAX_BYTES).contains(&len) {
            return;
        }
        let threshold_probe = std::hint::black_box(Vec::<u8>::with_capacity(len));
        drop(threshold_probe);
        let slot0 = std::hint::black_box(Vec::<u8>::with_capacity(len));
        let guard0 = Self::capture_guard(slot0.as_ptr() as usize + len, len);
        let slot1 = std::hint::black_box(Vec::<u8>::with_capacity(len));
        let guard1 = Self::capture_guard(slot1.as_ptr() as usize + len, len);
        drop(slot1);
        drop(slot0);
        self.guards = [guard0, guard1];
        self.size = len;
    }

    pub(super) fn clear(&mut self) {
        self.guards = [None, None];
        self.size = 0;
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub(super) struct HeapPin;

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
impl HeapPin {
    pub(super) const fn new() -> Self {
        Self
    }

    pub(super) fn ensure(&mut self, _len: usize) {}
    pub(super) fn clear(&mut self) {}
}

pub struct SoftwareRenderer<'mpv> {
    context: RenderContext<'mpv>,
    scratch: Vec<AlignedBlock>,
    pin: HeapPin,
    layout: Option<([u32; 2], i64, bool)>,
    redraw: bool,
}

impl<'mpv> SoftwareRenderer<'mpv> {
    pub fn new(mpv: &'mpv Mpv) -> Result<Self, String> {
        Ok(Self {
            context: RenderContext::new(mpv, c"sw", &[])?,
            scratch: Vec::new(),
            pin: HeapPin::new(),
            layout: None,
            redraw: false,
        })
    }

    pub(super) fn context_mut(&mut self) -> &mut RenderContext<'mpv> {
        &mut self.context
    }

    pub(super) fn redraw(&mut self) {
        self.redraw = true;
    }

    pub(super) fn trim(&mut self) {
        self.scratch = Vec::new();
        self.pin.clear();
    }

    pub fn frame(
        &mut self,
        size: [u32; 2],
        rotation: i64,
        mirrored: bool,
    ) -> Result<Option<BgraImage>, String> {
        let layout = (size, rotation, mirrored);
        if !self.context.has_frame()
            && !self.redraw
            && self.layout.is_none_or(|previous| previous == layout)
        {
            return Ok(None);
        }

        let width = size[0] as usize;
        let height = size[1] as usize;
        let blocks_per_row = width.div_ceil(BLOCK_PIXELS);
        let stride_px = blocks_per_row.checked_mul(BLOCK_PIXELS).ok_or("视频画面尺寸无效")?;
        let mut stride = stride_px.checked_mul(4).ok_or("视频画面尺寸无效")?;
        let blocks = blocks_per_row.checked_mul(height).ok_or("视频画面尺寸无效")?;
        if self.scratch.len() < blocks {
            self.scratch.resize(blocks, AlignedBlock([0; BLOCK_PIXELS]));
        }
        let out_bytes = width
            .checked_mul(height)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or("视频画面尺寸无效")?;
        self.pin.ensure(out_bytes);
        let mut mpv_size = size.map(|side| side as i32);
        let mut block = 0_i32;
        self.context.render(&mut [
            param(
                sys::mpv_render_param_type_MPV_RENDER_PARAM_SW_SIZE,
                mpv_size.as_mut_ptr().cast(),
            ),
            param(
                sys::mpv_render_param_type_MPV_RENDER_PARAM_SW_FORMAT,
                c"bgr0".as_ptr().cast_mut().cast(),
            ),
            param(
                sys::mpv_render_param_type_MPV_RENDER_PARAM_SW_STRIDE,
                ptr::from_mut(&mut stride).cast(),
            ),
            param(
                sys::mpv_render_param_type_MPV_RENDER_PARAM_SW_POINTER,
                self.scratch.as_mut_ptr().cast(),
            ),
            param(
                sys::mpv_render_param_type_MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                ptr::from_mut(&mut block).cast(),
            ),
            end_param(),
        ])?;
        let src_len = stride_px.checked_mul(height).ok_or("视频画面尺寸无效")?;
        let src = unsafe { slice::from_raw_parts(self.scratch.as_ptr().cast::<u32>(), src_len) };
        self.layout = Some(layout);
        self.redraw = false;
        transform_bgr0(src, stride_px, size, rotation, mirrored).map(Some)
    }
}

#[inline(always)]
fn opaque_bytes(pixel: u32) -> [MaybeUninit<u8>; 4] {
    (pixel | ALPHA_MASK).to_ne_bytes().map(MaybeUninit::new)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn copy_row_opaque_avx2(src: &[u32], dst: &mut [[MaybeUninit<u8>; 4]]) {
    use std::arch::x86_64::{
        __m256i, _mm256_loadu_si256, _mm256_or_si256, _mm256_set1_epi32, _mm256_storeu_si256,
    };
    let len = src.len();
    let mut i = 0;
    let src_ptr = src.as_ptr();
    let dst_ptr = dst.as_mut_ptr().cast::<u8>();
    let mask = _mm256_set1_epi32(ALPHA_MASK as i32);
    unsafe {
        while i + 32 <= len {
            let v0 = _mm256_or_si256(_mm256_loadu_si256(src_ptr.add(i).cast::<__m256i>()), mask);
            let v1 = _mm256_or_si256(_mm256_loadu_si256(src_ptr.add(i + 8).cast::<__m256i>()), mask);
            let v2 = _mm256_or_si256(_mm256_loadu_si256(src_ptr.add(i + 16).cast::<__m256i>()), mask);
            let v3 = _mm256_or_si256(_mm256_loadu_si256(src_ptr.add(i + 24).cast::<__m256i>()), mask);
            _mm256_storeu_si256(dst_ptr.add(i * 4).cast::<__m256i>(), v0);
            _mm256_storeu_si256(dst_ptr.add((i + 8) * 4).cast::<__m256i>(), v1);
            _mm256_storeu_si256(dst_ptr.add((i + 16) * 4).cast::<__m256i>(), v2);
            _mm256_storeu_si256(dst_ptr.add((i + 24) * 4).cast::<__m256i>(), v3);
            i += 32;
        }
        while i + 8 <= len {
            let v = _mm256_or_si256(_mm256_loadu_si256(src_ptr.add(i).cast::<__m256i>()), mask);
            _mm256_storeu_si256(dst_ptr.add(i * 4).cast::<__m256i>(), v);
            i += 8;
        }
    }
    while i < len {
        dst[i] = opaque_bytes(src[i]);
        i += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn copy_row_reverse_opaque_avx2(src: &[u32], dst: &mut [[MaybeUninit<u8>; 4]]) {
    use std::arch::x86_64::{
        __m256i, _mm256_loadu_si256, _mm256_or_si256, _mm256_permutevar8x32_epi32, _mm256_set1_epi32,
        _mm256_setr_epi32, _mm256_storeu_si256,
    };
    let len = src.len();
    let mut i = 0;
    let src_ptr = src.as_ptr();
    let dst_ptr = dst.as_mut_ptr().cast::<u8>();
    let mask = _mm256_set1_epi32(ALPHA_MASK as i32);
    let rev = _mm256_setr_epi32(7, 6, 5, 4, 3, 2, 1, 0);
    unsafe {
        while i + 32 <= len {
            let s = len - i - 32;
            let v0 = _mm256_permutevar8x32_epi32(
                _mm256_or_si256(_mm256_loadu_si256(src_ptr.add(s + 24).cast::<__m256i>()), mask),
                rev,
            );
            let v1 = _mm256_permutevar8x32_epi32(
                _mm256_or_si256(_mm256_loadu_si256(src_ptr.add(s + 16).cast::<__m256i>()), mask),
                rev,
            );
            let v2 = _mm256_permutevar8x32_epi32(
                _mm256_or_si256(_mm256_loadu_si256(src_ptr.add(s + 8).cast::<__m256i>()), mask),
                rev,
            );
            let v3 = _mm256_permutevar8x32_epi32(
                _mm256_or_si256(_mm256_loadu_si256(src_ptr.add(s).cast::<__m256i>()), mask),
                rev,
            );
            _mm256_storeu_si256(dst_ptr.add(i * 4).cast::<__m256i>(), v0);
            _mm256_storeu_si256(dst_ptr.add((i + 8) * 4).cast::<__m256i>(), v1);
            _mm256_storeu_si256(dst_ptr.add((i + 16) * 4).cast::<__m256i>(), v2);
            _mm256_storeu_si256(dst_ptr.add((i + 24) * 4).cast::<__m256i>(), v3);
            i += 32;
        }
        while i + 8 <= len {
            let s = len - i - 8;
            let v = _mm256_permutevar8x32_epi32(
                _mm256_or_si256(_mm256_loadu_si256(src_ptr.add(s).cast::<__m256i>()), mask),
                rev,
            );
            _mm256_storeu_si256(dst_ptr.add(i * 4).cast::<__m256i>(), v);
            i += 8;
        }
    }
    while i < len {
        dst[i] = opaque_bytes(src[len - 1 - i]);
        i += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[inline]
fn copy_row_opaque_sse2(src: &[u32], dst: &mut [[MaybeUninit<u8>; 4]]) {
    use std::arch::x86_64::{__m128i, _mm_loadu_si128, _mm_or_si128, _mm_set1_epi32, _mm_storeu_si128};
    let len = src.len();
    let mut i = 0;
    let src_ptr = src.as_ptr();
    let dst_ptr = dst.as_mut_ptr().cast::<u8>();
    unsafe {
        let mask = _mm_set1_epi32(ALPHA_MASK as i32);
        while i + 16 <= len {
            let v0 = _mm_or_si128(_mm_loadu_si128(src_ptr.add(i).cast::<__m128i>()), mask);
            let v1 = _mm_or_si128(_mm_loadu_si128(src_ptr.add(i + 4).cast::<__m128i>()), mask);
            let v2 = _mm_or_si128(_mm_loadu_si128(src_ptr.add(i + 8).cast::<__m128i>()), mask);
            let v3 = _mm_or_si128(_mm_loadu_si128(src_ptr.add(i + 12).cast::<__m128i>()), mask);
            _mm_storeu_si128(dst_ptr.add(i * 4).cast::<__m128i>(), v0);
            _mm_storeu_si128(dst_ptr.add((i + 4) * 4).cast::<__m128i>(), v1);
            _mm_storeu_si128(dst_ptr.add((i + 8) * 4).cast::<__m128i>(), v2);
            _mm_storeu_si128(dst_ptr.add((i + 12) * 4).cast::<__m128i>(), v3);
            i += 16;
        }
        while i + 4 <= len {
            let v = _mm_or_si128(_mm_loadu_si128(src_ptr.add(i).cast::<__m128i>()), mask);
            _mm_storeu_si128(dst_ptr.add(i * 4).cast::<__m128i>(), v);
            i += 4;
        }
    }
    while i < len {
        dst[i] = opaque_bytes(src[i]);
        i += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[inline]
fn copy_row_reverse_opaque_sse2(src: &[u32], dst: &mut [[MaybeUninit<u8>; 4]]) {
    use std::arch::x86_64::{
        __m128i, _mm_loadu_si128, _mm_or_si128, _mm_set1_epi32, _mm_shuffle_epi32, _mm_storeu_si128,
    };
    let len = src.len();
    let mut i = 0;
    let src_ptr = src.as_ptr();
    let dst_ptr = dst.as_mut_ptr().cast::<u8>();
    unsafe {
        let mask = _mm_set1_epi32(ALPHA_MASK as i32);
        while i + 4 <= len {
            let s = len - i - 4;
            let v = _mm_shuffle_epi32(
                _mm_or_si128(_mm_loadu_si128(src_ptr.add(s).cast::<__m128i>()), mask),
                0x1B,
            );
            _mm_storeu_si128(dst_ptr.add(i * 4).cast::<__m128i>(), v);
            i += 4;
        }
    }
    while i < len {
        dst[i] = opaque_bytes(src[len - 1 - i]);
        i += 1;
    }
}

#[cfg(target_arch = "x86_64")]
fn copy_rows_band<const FLIP_X: bool, const FLIP_Y: bool>(
    src: &[u32],
    stride_px: usize,
    w: usize,
    h: usize,
    dst: &mut [[MaybeUninit<u8>; 4]],
) {
    let avx2 = std::is_x86_feature_detected!("avx2");
    if !FLIP_X && !FLIP_Y && stride_px == w {
        if avx2 {
            unsafe { copy_row_opaque_avx2(&src[..w * h], dst) };
        } else {
            copy_row_opaque_sse2(&src[..w * h], dst);
        }
        return;
    }
    for y in 0..h {
        let srow = &src[y * stride_px..y * stride_px + w];
        let dy = if FLIP_Y { h - 1 - y } else { y };
        let drow = &mut dst[dy * w..(dy + 1) * w];
        match (FLIP_X, avx2) {
            (true, true) => unsafe { copy_row_reverse_opaque_avx2(srow, drow) },
            (true, false) => copy_row_reverse_opaque_sse2(srow, drow),
            (false, true) => unsafe { copy_row_opaque_avx2(srow, drow) },
            (false, false) => copy_row_opaque_sse2(srow, drow),
        }
    }
}

#[cfg(not(target_arch = "x86_64"))]
fn copy_rows_band<const FLIP_X: bool, const FLIP_Y: bool>(
    src: &[u32],
    stride_px: usize,
    w: usize,
    h: usize,
    dst: &mut [[MaybeUninit<u8>; 4]],
) {
    if !FLIP_X && !FLIP_Y && stride_px == w {
        for (d, &s) in dst.iter_mut().zip(&src[..w * h]) {
            *d = opaque_bytes(s);
        }
        return;
    }
    for y in 0..h {
        let srow = &src[y * stride_px..y * stride_px + w];
        let dy = if FLIP_Y { h - 1 - y } else { y };
        let drow = &mut dst[dy * w..(dy + 1) * w];
        if FLIP_X {
            for (d, &s) in drow.iter_mut().zip(srow.iter().rev()) {
                *d = opaque_bytes(s);
            }
        } else {
            for (d, &s) in drow.iter_mut().zip(srow) {
                *d = opaque_bytes(s);
            }
        }
    }
}

fn copy_rows<const FLIP_X: bool, const FLIP_Y: bool>(
    src: &[u32],
    stride_px: usize,
    w: usize,
    h: usize,
    dst: &mut [[MaybeUninit<u8>; 4]],
    parallel: bool,
) {
    if !parallel || w == 0 || h < PARALLEL_THREADS {
        copy_rows_band::<FLIP_X, FLIP_Y>(src, stride_px, w, h, dst);
        return;
    }
    let rows_per_chunk = h.div_ceil(PARALLEL_THREADS);
    let mut chunks = dst.chunks_mut(rows_per_chunk * w);
    let Some(first) = chunks.next() else {
        return;
    };
    let first_h = first.len() / w;
    let first_sy = if FLIP_Y { h - first_h } else { 0 };
    thread::scope(|scope| {
        for (offset, chunk) in chunks.enumerate() {
            let dy0 = (offset + 1) * rows_per_chunk;
            let chunk_h = chunk.len() / w;
            let sy0 = if FLIP_Y { h - dy0 - chunk_h } else { dy0 };
            let band_src = &src[sy0 * stride_px..];
            scope.spawn(move || {
                copy_rows_band::<FLIP_X, FLIP_Y>(band_src, stride_px, w, chunk_h, chunk);
            });
        }
        copy_rows_band::<FLIP_X, FLIP_Y>(&src[first_sy * stride_px..], stride_px, w, first_h, first);
    });
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn transpose_tiles_avx2<const FLIP_DX: bool, const FLIP_DY: bool>(
    src: &[u32],
    stride_px: usize,
    w: usize,
    h: usize,
    dst: &mut [[MaybeUninit<u8>; 4]],
) {
    use std::arch::x86_64::{
        __m256i, _mm256_loadu_si256, _mm256_or_si256, _mm256_permute2x128_si256, _mm256_set1_epi32,
        _mm256_storeu_si256, _mm256_unpackhi_epi32, _mm256_unpackhi_epi64, _mm256_unpacklo_epi32,
        _mm256_unpacklo_epi64,
    };
    let mut tile = [[0_u32; TILE]; TILE];
    let src_base = src.as_ptr();
    let dst_base = dst.as_mut_ptr().cast::<u8>();
    let mask = _mm256_set1_epi32(ALPHA_MASK as i32);
    let mut bx = 0;
    while bx < w {
        let bw = (w - bx).min(TILE);
        let dst_y0 = if FLIP_DY { w - bx - bw } else { bx };
        let mut by = 0;
        while by < h {
            let bh = (h - by).min(TILE);
            let dst_x0 = if FLIP_DX { h - by - bh } else { by };
            if bw == TILE && bh == TILE {
                unsafe {
                    for ty in [0, 8] {
                        let col = if FLIP_DX { 8 - ty } else { ty };
                        let load = |row: usize, tx: usize| {
                            _mm256_or_si256(
                                _mm256_loadu_si256(
                                    src_base
                                        .add((by + ty + row) * stride_px + bx + tx)
                                        .cast::<__m256i>(),
                                ),
                                mask,
                            )
                        };
                        for tx in [0, 8] {
                            let row_base = if FLIP_DY { 8 - tx } else { tx };
                            let (r0, r1, r2, r3, r4, r5, r6, r7) = if FLIP_DX {
                                (
                                    load(7, tx),
                                    load(6, tx),
                                    load(5, tx),
                                    load(4, tx),
                                    load(3, tx),
                                    load(2, tx),
                                    load(1, tx),
                                    load(0, tx),
                                )
                            } else {
                                (
                                    load(0, tx),
                                    load(1, tx),
                                    load(2, tx),
                                    load(3, tx),
                                    load(4, tx),
                                    load(5, tx),
                                    load(6, tx),
                                    load(7, tx),
                                )
                            };
                            let t0 = _mm256_unpacklo_epi32(r0, r1);
                            let t1 = _mm256_unpackhi_epi32(r0, r1);
                            let t2 = _mm256_unpacklo_epi32(r2, r3);
                            let t3 = _mm256_unpackhi_epi32(r2, r3);
                            let t4 = _mm256_unpacklo_epi32(r4, r5);
                            let t5 = _mm256_unpackhi_epi32(r4, r5);
                            let t6 = _mm256_unpacklo_epi32(r6, r7);
                            let t7 = _mm256_unpackhi_epi32(r6, r7);
                            let s0 = _mm256_unpacklo_epi64(t0, t2);
                            let s1 = _mm256_unpackhi_epi64(t0, t2);
                            let s2 = _mm256_unpacklo_epi64(t1, t3);
                            let s3 = _mm256_unpackhi_epi64(t1, t3);
                            let s4 = _mm256_unpacklo_epi64(t4, t6);
                            let s5 = _mm256_unpackhi_epi64(t4, t6);
                            let s6 = _mm256_unpacklo_epi64(t5, t7);
                            let s7 = _mm256_unpackhi_epi64(t5, t7);
                            let out = [
                                _mm256_permute2x128_si256(s0, s4, 0x20),
                                _mm256_permute2x128_si256(s1, s5, 0x20),
                                _mm256_permute2x128_si256(s2, s6, 0x20),
                                _mm256_permute2x128_si256(s3, s7, 0x20),
                                _mm256_permute2x128_si256(s0, s4, 0x31),
                                _mm256_permute2x128_si256(s1, s5, 0x31),
                                _mm256_permute2x128_si256(s2, s6, 0x31),
                                _mm256_permute2x128_si256(s3, s7, 0x31),
                            ];
                            if FLIP_DY {
                                for k in 0..8 {
                                    _mm256_storeu_si256(
                                        tile[row_base + k].as_mut_ptr().add(col).cast::<__m256i>(),
                                        out[7 - k],
                                    );
                                }
                            } else {
                                for k in 0..8 {
                                    _mm256_storeu_si256(
                                        tile[row_base + k].as_mut_ptr().add(col).cast::<__m256i>(),
                                        out[k],
                                    );
                                }
                            }
                        }
                    }
                    for (row, tslice) in tile.iter().enumerate() {
                        let dptr = dst_base.add(((dst_y0 + row) * h + dst_x0) * 4);
                        let v0 = _mm256_loadu_si256(tslice.as_ptr().cast::<__m256i>());
                        let v1 = _mm256_loadu_si256(tslice.as_ptr().add(8).cast::<__m256i>());
                        _mm256_storeu_si256(dptr.cast::<__m256i>(), v0);
                        _mm256_storeu_si256(dptr.add(32).cast::<__m256i>(), v1);
                    }
                }
            } else {
                transpose_edge::<FLIP_DX, FLIP_DY>(
                    src, stride_px, h, bx, by, bw, bh, dst_x0, dst_y0, &mut tile, dst_base,
                );
            }
            by += TILE;
        }
        bx += TILE;
    }
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn transpose_edge<const FLIP_DX: bool, const FLIP_DY: bool>(
    src: &[u32],
    stride_px: usize,
    h: usize,
    bx: usize,
    by: usize,
    bw: usize,
    bh: usize,
    dst_x0: usize,
    dst_y0: usize,
    tile: &mut [[u32; TILE]; TILE],
    dst_base: *mut u8,
) {
    for ly in 0..bh {
        let srow = &src[(by + ly) * stride_px + bx..(by + ly) * stride_px + bx + bw];
        let col = if FLIP_DX { bh - 1 - ly } else { ly };
        for (lx, &pixel) in srow.iter().enumerate() {
            let row = if FLIP_DY { bw - 1 - lx } else { lx };
            tile[row][col] = pixel | ALPHA_MASK;
        }
    }
    for (row, tslice) in tile.iter().take(bw).enumerate() {
        let dstart = (dst_y0 + row) * h + dst_x0;
        unsafe {
            ptr::copy_nonoverlapping(tslice.as_ptr().cast::<u8>(), dst_base.add(dstart * 4), bh * 4);
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn transpose_tile_16x16_sse2<const FLIP_DX: bool, const FLIP_DY: bool>(
    src: &[u32],
    stride_px: usize,
    bx: usize,
    by: usize,
    tile: &mut [[u32; TILE]; TILE],
) {
    use std::arch::x86_64::{
        __m128i, _mm_loadu_si128, _mm_or_si128, _mm_set1_epi32, _mm_storeu_si128, _mm_unpackhi_epi32,
        _mm_unpackhi_epi64, _mm_unpacklo_epi32, _mm_unpacklo_epi64,
    };
    let base = src.as_ptr();
    unsafe {
        let mask = _mm_set1_epi32(ALPHA_MASK as i32);
        let mut ty = 0;
        while ty < TILE {
            let col = if FLIP_DX { TILE - 4 - ty } else { ty };
            let r0_base = base.add((by + ty) * stride_px + bx);
            let r1_base = base.add((by + ty + 1) * stride_px + bx);
            let r2_base = base.add((by + ty + 2) * stride_px + bx);
            let r3_base = base.add((by + ty + 3) * stride_px + bx);
            let mut tx = 0;
            while tx < TILE {
                let row_base = if FLIP_DY { TILE - 4 - tx } else { tx };
                let a = _mm_or_si128(_mm_loadu_si128(r0_base.add(tx).cast::<__m128i>()), mask);
                let b = _mm_or_si128(_mm_loadu_si128(r1_base.add(tx).cast::<__m128i>()), mask);
                let c = _mm_or_si128(_mm_loadu_si128(r2_base.add(tx).cast::<__m128i>()), mask);
                let d = _mm_or_si128(_mm_loadu_si128(r3_base.add(tx).cast::<__m128i>()), mask);
                let (r0, r1, r2, r3) = if FLIP_DX { (d, c, b, a) } else { (a, b, c, d) };
                let t0 = _mm_unpacklo_epi32(r0, r1);
                let t1 = _mm_unpackhi_epi32(r0, r1);
                let t2 = _mm_unpacklo_epi32(r2, r3);
                let t3 = _mm_unpackhi_epi32(r2, r3);
                let o0 = _mm_unpacklo_epi64(t0, t2);
                let o1 = _mm_unpackhi_epi64(t0, t2);
                let o2 = _mm_unpacklo_epi64(t1, t3);
                let o3 = _mm_unpackhi_epi64(t1, t3);
                if FLIP_DY {
                    _mm_storeu_si128(tile[row_base].as_mut_ptr().add(col).cast::<__m128i>(), o3);
                    _mm_storeu_si128(tile[row_base + 1].as_mut_ptr().add(col).cast::<__m128i>(), o2);
                    _mm_storeu_si128(tile[row_base + 2].as_mut_ptr().add(col).cast::<__m128i>(), o1);
                    _mm_storeu_si128(tile[row_base + 3].as_mut_ptr().add(col).cast::<__m128i>(), o0);
                } else {
                    _mm_storeu_si128(tile[row_base].as_mut_ptr().add(col).cast::<__m128i>(), o0);
                    _mm_storeu_si128(tile[row_base + 1].as_mut_ptr().add(col).cast::<__m128i>(), o1);
                    _mm_storeu_si128(tile[row_base + 2].as_mut_ptr().add(col).cast::<__m128i>(), o2);
                    _mm_storeu_si128(tile[row_base + 3].as_mut_ptr().add(col).cast::<__m128i>(), o3);
                }
                tx += 4;
            }
            ty += 4;
        }
    }
}

fn transpose_tiles_band<const FLIP_DX: bool, const FLIP_DY: bool>(
    src: &[u32],
    stride_px: usize,
    w: usize,
    h: usize,
    dst: &mut [[MaybeUninit<u8>; 4]],
) {
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("avx2") {
        unsafe { transpose_tiles_avx2::<FLIP_DX, FLIP_DY>(src, stride_px, w, h, dst) };
        return;
    }
    let mut tile = [[0_u32; TILE]; TILE];
    let dst_base = dst.as_mut_ptr().cast::<u8>();
    let mut bx = 0;
    while bx < w {
        let bw = (w - bx).min(TILE);
        let dst_y0 = if FLIP_DY { w - bx - bw } else { bx };
        let mut by = 0;
        while by < h {
            let bh = (h - by).min(TILE);
            let dst_x0 = if FLIP_DX { h - by - bh } else { by };
            if bw == TILE && bh == TILE {
                #[cfg(target_arch = "x86_64")]
                transpose_tile_16x16_sse2::<FLIP_DX, FLIP_DY>(src, stride_px, bx, by, &mut tile);
                #[cfg(not(target_arch = "x86_64"))]
                for ly in 0..TILE {
                    let srow = &src[(by + ly) * stride_px + bx..(by + ly) * stride_px + bx + TILE];
                    let col = if FLIP_DX { TILE - 1 - ly } else { ly };
                    for (lx, &pixel) in srow.iter().enumerate() {
                        let row = if FLIP_DY { TILE - 1 - lx } else { lx };
                        tile[row][col] = pixel | ALPHA_MASK;
                    }
                }
                for (row, tslice) in tile.iter().enumerate() {
                    let dstart = (dst_y0 + row) * h + dst_x0;
                    unsafe {
                        ptr::copy_nonoverlapping(
                            tslice.as_ptr().cast::<u8>(),
                            dst_base.add(dstart * 4),
                            TILE * 4,
                        );
                    }
                }
            } else {
                transpose_edge::<FLIP_DX, FLIP_DY>(
                    src, stride_px, h, bx, by, bw, bh, dst_x0, dst_y0, &mut tile, dst_base,
                );
            }
            by += TILE;
        }
        bx += TILE;
    }
}

fn transpose_tiles<const FLIP_DX: bool, const FLIP_DY: bool>(
    src: &[u32],
    stride_px: usize,
    w: usize,
    h: usize,
    dst: &mut [[MaybeUninit<u8>; 4]],
    parallel: bool,
) {
    if !parallel || h == 0 || w < TILE * 2 {
        transpose_tiles_band::<FLIP_DX, FLIP_DY>(src, stride_px, w, h, dst);
        return;
    }
    let rows_per_chunk = w.div_ceil(PARALLEL_THREADS).next_multiple_of(TILE);
    let mut chunks = dst.chunks_mut(rows_per_chunk * h);
    let Some(first) = chunks.next() else {
        return;
    };
    let first_w = first.len() / h;
    let first_bx = if FLIP_DY { w - first_w } else { 0 };
    thread::scope(|scope| {
        for (offset, chunk) in chunks.enumerate() {
            let dy0 = (offset + 1) * rows_per_chunk;
            let chunk_w = chunk.len() / h;
            let bx0 = if FLIP_DY { w - dy0 - chunk_w } else { dy0 };
            let band_src = &src[bx0..];
            scope.spawn(move || {
                transpose_tiles_band::<FLIP_DX, FLIP_DY>(band_src, stride_px, chunk_w, h, chunk);
            });
        }
        transpose_tiles_band::<FLIP_DX, FLIP_DY>(&src[first_bx..], stride_px, first_w, h, first);
    });
}

fn transform_bgr0_with_parallel(
    src: &[u32],
    stride_px: usize,
    size: [u32; 2],
    rotation: i64,
    mirrored: bool,
    parallel: bool,
) -> Result<BgraImage, String> {
    let w = size[0] as usize;
    let h = size[1] as usize;
    let required = stride_px.checked_mul(h).ok_or("视频画面尺寸无效")?;
    if stride_px < w || src.len() < required {
        return Err("视频画面尺寸无效".into());
    }
    let pixel_count = w.checked_mul(h).ok_or("视频画面尺寸无效")?;
    let len = pixel_count.checked_mul(4).ok_or("视频画面尺寸无效")?;
    let mut bytes = Vec::<u8>::with_capacity(len);
    let dst = bytes.spare_capacity_mut()[..len].as_chunks_mut::<4>().0;
    let out_size = match (rotation.rem_euclid(360), mirrored) {
        (90, false) => {
            transpose_tiles::<true, false>(src, stride_px, w, h, dst, parallel);
            [size[1], size[0]]
        }
        (90, true) => {
            transpose_tiles::<false, false>(src, stride_px, w, h, dst, parallel);
            [size[1], size[0]]
        }
        (180, false) => {
            copy_rows::<true, true>(src, stride_px, w, h, dst, parallel);
            size
        }
        (180, true) => {
            copy_rows::<false, true>(src, stride_px, w, h, dst, parallel);
            size
        }
        (270, false) => {
            transpose_tiles::<false, true>(src, stride_px, w, h, dst, parallel);
            [size[1], size[0]]
        }
        (270, true) => {
            transpose_tiles::<true, true>(src, stride_px, w, h, dst, parallel);
            [size[1], size[0]]
        }
        (_, true) => {
            copy_rows::<true, false>(src, stride_px, w, h, dst, parallel);
            size
        }
        (_, false) => {
            copy_rows::<false, false>(src, stride_px, w, h, dst, parallel);
            size
        }
    };
    unsafe { bytes.set_len(len) };
    image::RgbaImage::from_raw(out_size[0], out_size[1], bytes)
        .map(BgraImage::from_bgra)
        .ok_or_else(|| "视频画面尺寸无效".to_owned())
}

pub(super) fn transform_bgr0(
    src: &[u32],
    stride_px: usize,
    size: [u32; 2],
    rotation: i64,
    mirrored: bool,
) -> Result<BgraImage, String> {
    let parallel = (size[0] as usize)
        .checked_mul(size[1] as usize)
        .is_some_and(|pixels| pixels >= PARALLEL_PIXELS);
    transform_bgr0_with_parallel(src, stride_px, size, rotation, mirrored, parallel)
}

#[cfg(any(test, target_os = "linux", target_os = "windows"))]
pub(super) fn flip_horizontal(image: BgraImage) -> BgraImage {
    let mut data = image.into_bgra();
    let width = data.width() as usize;
    if width > 1 {
        let pixels = data.as_mut().as_chunks_mut::<4>().0;
        for row in pixels.chunks_exact_mut(width) {
            row.reverse();
        }
    }
    BgraImage::from_bgra(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference_transform(
        src: &[u32],
        stride_px: usize,
        size: [u32; 2],
        rotation: i64,
        mirrored: bool,
    ) -> image::RgbaImage {
        let w = size[0] as usize;
        let h = size[1] as usize;
        let mut packed = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let mut bytes = src[y * stride_px + x].to_ne_bytes();
                bytes[3] = 255;
                packed.extend_from_slice(&bytes);
            }
        }
        let image = image::RgbaImage::from_raw(size[0], size[1], packed).unwrap();
        let mut image = match rotation.rem_euclid(360) {
            90 => image::imageops::rotate90(&image),
            180 => image::imageops::rotate180(&image),
            270 => image::imageops::rotate270(&image),
            _ => image,
        };
        if mirrored {
            image::imageops::flip_horizontal_in_place(&mut image);
        }
        image
    }

    #[test]
    fn transform_bgr0_matches_reference_for_all_rotations_mirrors_and_strides() {
        let cases = [
            ([1, 1], 16),
            ([3, 5], 16),
            ([15, 17], 16),
            ([16, 16], 16),
            ([17, 13], 32),
            ([31, 33], 32),
            ([32, 32], 32),
            ([33, 65], 48),
            ([64, 48], 64),
            ([100, 73], 112),
            ([101, 75], 112),
        ];
        for (size, stride_px) in cases {
            let w = size[0] as usize;
            let h = size[1] as usize;
            let mut src = vec![0xDEAD_BEEF_u32; stride_px * h];
            for y in 0..h {
                for x in 0..w {
                    let b = ((x * 7 + y * 13) & 0xff) as u8;
                    let g = ((x * 19 + y * 3) & 0xff) as u8;
                    let r = ((x * 5 + y * 29) & 0xff) as u8;
                    let a = ((x + y) & 0xff) as u8;
                    src[y * stride_px + x] = u32::from_ne_bytes([b, g, r, a]);
                }
            }
            for rotation in [-270, -180, -90, 0, 90, 180, 270, 360, 450] {
                for mirrored in [false, true] {
                    let expected = reference_transform(&src, stride_px, size, rotation, mirrored);
                    for parallel in [false, true] {
                        let actual = transform_bgr0_with_parallel(
                            &src, stride_px, size, rotation, mirrored, parallel,
                        )
                        .unwrap()
                        .into_bgra();
                        assert_eq!(
                            actual.dimensions(),
                            expected.dimensions(),
                            "dims mismatch for size={size:?} rot={rotation} mirrored={mirrored} parallel={parallel}"
                        );
                        assert_eq!(
                            actual.as_raw(),
                            expected.as_raw(),
                            "pixel mismatch for size={size:?} rot={rotation} mirrored={mirrored} parallel={parallel}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn flip_horizontal_matches_imageops_for_even_and_odd_widths() {
        for [w, h] in [[1, 1], [2, 3], [17, 11], [64, 19]] {
            let mut raw = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h {
                for x in 0..w {
                    raw.extend_from_slice(&[x as u8, y as u8, (x ^ y) as u8, 255]);
                }
            }
            let mut expected = image::RgbaImage::from_raw(w, h, raw.clone()).unwrap();
            image::imageops::flip_horizontal_in_place(&mut expected);
            let actual =
                flip_horizontal(BgraImage::from_bgra(image::RgbaImage::from_raw(w, h, raw).unwrap()))
                    .into_bgra();
            assert_eq!(actual.as_raw(), expected.as_raw());
        }
    }
}
