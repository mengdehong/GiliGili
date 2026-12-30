#[cfg(any(target_os = "linux", target_os = "windows"))]
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

#[cfg(target_os = "linux")]
use media_output::BgraImage;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use video_frame::yuv::{Color, Matrix, Primaries, Range};
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use video_frame::yuv::Hdr10;
#[cfg(target_os = "linux")]
use video_frame::yuv::{CapturePlanes, Plane, Planes, Yuv};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use video_frame::yuv::Transfer;

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[repr(C)]
pub(super) struct Description {
    primaries: u32,
    transfer: u32,
    matrix: u32,
    range: u32,
    chroma_x: f32,
    chroma_y: f32,
    mastering_primaries: [f32; 8],
    min_luma: f32,
    max_luma: f32,
    max_cll: f32,
    max_fall: f32,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Description {
    pub(super) fn color(&self, allow_hlg: bool) -> Option<Color> {
        if ![self.chroma_x, self.chroma_y]
            .into_iter()
            .all(|offset| (-0.5..=0.5).contains(&offset))
        {
            return None;
        }
        let primaries = match self.primaries {
            1 => Primaries::Bt709,
            2 => Primaries::Bt2020,
            3 => Primaries::Bt601_525,
            4 => Primaries::Bt601_625,
            _ => return None,
        };
        let transfer = match self.transfer {
            1 => Transfer::Bt1886,
            2 => Transfer::Pq,
            3 => Transfer::Srgb,
            4 => Transfer::Gamma22,
            5 if allow_hlg => Transfer::Hlg,
            _ => return None,
        };
        let matrix = match self.matrix {
            1 => Matrix::Bt709,
            2 => Matrix::Bt2020,
            3 => Matrix::Bt601,
            _ => return None,
        };
        if matches!(transfer, Transfer::Pq | Transfer::Hlg)
            && (matrix != Matrix::Bt2020 || primaries != Primaries::Bt2020)
        {
            return None;
        }
        let range = match self.range {
            1 => Range::Limited,
            2 => Range::Full,
            _ => return None,
        };
        Some(Color {
            primaries,
            transfer,
            matrix,
            range,
            chroma_offset: [self.chroma_x, self.chroma_y],
            hdr: Hdr10 {
                mastering_primaries: self.mastering_primaries,
                min_luma: self.min_luma,
                max_luma: self.max_luma,
                max_cll: self.max_cll,
                max_fall: self.max_fall,
            },
        })
    }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
const REFERENCE_WHITE: f32 = 203.;
#[cfg(any(target_os = "linux", target_os = "windows"))]
const PQ_PEAK: f32 = 10_000.;
#[cfg(any(target_os = "linux", target_os = "windows"))]
const PQ_M1: f32 = 2610. / 16384.;
#[cfg(any(target_os = "linux", target_os = "windows"))]
const PQ_M2: f32 = 2523. / 32.;
#[cfg(any(target_os = "linux", target_os = "windows"))]
const PQ_C1: f32 = 3424. / 4096.;
#[cfg(any(target_os = "linux", target_os = "windows"))]
const PQ_C2: f32 = 2413. / 128.;
#[cfg(any(target_os = "linux", target_os = "windows"))]
const PQ_C3: f32 = 2392. / 128.;
#[cfg(any(target_os = "linux", target_os = "windows"))]
const PQ_LUT_LEN: usize = 1024;
#[cfg(any(target_os = "linux", target_os = "windows"))]
const GAMMA_MIN_BITS: u32 = 0x3580_0000;
#[cfg(any(target_os = "linux", target_os = "windows"))]
const GAMMA_ONE_BITS: u32 = 0x3f80_0000;
#[cfg(any(target_os = "linux", target_os = "windows"))]
const GAMMA_SHIFT: u32 = 15;
#[cfg(any(target_os = "linux", target_os = "windows"))]
const GAMMA_MIN_LINEAR: f32 = f32::from_bits(GAMMA_MIN_BITS);
#[cfg(any(target_os = "linux", target_os = "windows"))]
const GAMMA_LUT_LEN: usize = ((GAMMA_ONE_BITS - GAMMA_MIN_BITS) >> GAMMA_SHIFT) as usize + 1;
#[cfg(any(target_os = "linux", target_os = "windows"))]
const PARALLEL_PIXELS_MIN: usize = 512 * 512;
#[cfg(any(target_os = "linux", target_os = "windows"))]
const MAX_TONE_THREADS: usize = 4;
#[cfg(any(target_os = "linux", target_os = "windows"))]
const PQ_LUT_CACHE_CAP: usize = 8;

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn pq_to_linear(value: f32) -> f32 {
    let p = value.powf(1. / PQ_M2);
    ((p - PQ_C1).max(0.) / (PQ_C2 - PQ_C3 * p)).powf(1. / PQ_M1) * (PQ_PEAK / REFERENCE_WHITE)
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn linear_to_pq(value: f32) -> f32 {
    let p = (value * (REFERENCE_WHITE / PQ_PEAK)).powf(PQ_M1);
    ((PQ_C1 + PQ_C2 * p) / (1. + PQ_C3 * p)).powf(PQ_M2)
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
struct PqLut {
    pq: [(f32, f32); PQ_LUT_LEN],
    peak: [(f32, f32); PQ_LUT_LEN],
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
impl PqLut {
    fn new(peak_nits: u16) -> Self {
        let peak_linear = f32::from(peak_nits) / REFERENCE_WHITE;
        let peak_pq = linear_to_pq(peak_linear);
        let target = linear_to_pq(1.) / peak_pq;
        let knee = 1.5 * target - 0.5;
        let pq = std::array::from_fn(|index| {
            let value = index as f32 / (PQ_LUT_LEN - 1) as f32;
            let signal = pq_to_linear(value).min(peak_linear);
            let relative = value.min(peak_pq) / peak_pq;
            let mapped = if relative > knee && knee < 1. {
                let t = (relative - knee) / (1. - knee);
                let t2 = t * t;
                let t3 = t2 * t;
                (2. * t3 - 3. * t2 + 1.) * knee
                    + (t3 - 2. * t2 + t) * (1. - knee)
                    + (-2. * t3 + 3. * t2) * target
            } else {
                relative
            };
            (signal, pq_to_linear(mapped * peak_pq))
        });
        let peak = std::array::from_fn(|index| {
            let (unmapped_peak, mapped_peak) = pq[index];
            let scale = if unmapped_peak > 0. {
                mapped_peak / unmapped_peak
            } else {
                0.
            };
            let blend = 0.9 * (((mapped_peak - 0.18).max(1e-6) / mapped_peak.max(1.)) / 0.9).powf(0.2);
            (scale * (1. - blend), blend)
        });
        Self { pq, peak }
    }

    #[cfg(target_os = "linux")]
    #[inline(always)]
    fn sample_pq(&self, value: f32) -> (f32, f32) {
        let scaled = value.clamp(0., 1.) * (PQ_LUT_LEN - 1) as f32;
        let idx = scaled as usize;
        if idx >= PQ_LUT_LEN - 1 {
            return self.pq[PQ_LUT_LEN - 1];
        }
        let frac = scaled - idx as f32;
        let (s0, m0) = self.pq[idx];
        let (s1, m1) = self.pq[idx + 1];
        (s0 + (s1 - s0) * frac, m0 + (m1 - m0) * frac)
    }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
static GAMMA_LUT: LazyLock<[u8; GAMMA_LUT_LEN]> = LazyLock::new(|| {
    std::array::from_fn(|index| {
        if index + 1 == GAMMA_LUT_LEN {
            return 255;
        }
        let bits = GAMMA_MIN_BITS + ((index as u32) << GAMMA_SHIFT) + (1 << (GAMMA_SHIFT - 1));
        let linear = f32::from_bits(bits);
        (linear.powf(1. / 2.2) * 255.).round() as u8
    })
});

#[cfg(any(target_os = "linux", target_os = "windows"))]
static DEFAULT_PQ_LUT: LazyLock<Arc<PqLut>> = LazyLock::new(|| Arc::new(PqLut::new(1000)));

#[cfg(any(target_os = "linux", target_os = "windows"))]
type PqLutEntry = (u16, Arc<PqLut>);

#[cfg(any(target_os = "linux", target_os = "windows"))]
static PQ_LUT_CACHE: LazyLock<Mutex<Vec<PqLutEntry>>> = LazyLock::new(|| Mutex::new(Vec::new()));

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn pq_peak_nits(hdr: Option<Hdr10>) -> u16 {
    let Some(hdr) = hdr else {
        return 1000;
    };
    let peak = [hdr.max_luma, hdr.max_cll]
        .into_iter()
        .find(|nits| nits.is_finite() && *nits > 0.)
        .unwrap_or(10_000.);
    peak.clamp(203., 10_000.).round() as u16
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn pq_lut(peak_nits: u16) -> Arc<PqLut> {
    if peak_nits == 1000 {
        return Arc::clone(&DEFAULT_PQ_LUT);
    }
    let mut cache = PQ_LUT_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(pos) = cache.iter().position(|(nits, _)| *nits == peak_nits) {
        let entry = cache.remove(pos);
        let lut = Arc::clone(&entry.1);
        cache.push(entry);
        return lut;
    }
    let lut = Arc::new(PqLut::new(peak_nits));
    if cache.len() >= PQ_LUT_CACHE_CAP {
        cache.remove(0);
    }
    cache.push((peak_nits, Arc::clone(&lut)));
    lut
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
#[inline(always)]
fn min_f32(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
#[inline(always)]
fn max_f32(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
#[inline(always)]
fn encode_gamma(gamma: &[u8; GAMMA_LUT_LEN], value: f32) -> u8 {
    if value > GAMMA_MIN_LINEAR {
        let bits = value.to_bits().min(GAMMA_ONE_BITS);
        let index = ((bits - GAMMA_MIN_BITS) >> GAMMA_SHIFT) as usize;
        gamma[index]
    } else {
        0
    }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
#[inline(always)]
fn map_rgb_to_bgra(r: f32, g: f32, b: f32, gamma: &[u8; GAMMA_LUT_LEN]) -> [u8; 4] {
    let mut r0 = 1.660491 * r - 0.587641 * g - 0.072850 * b;
    let mut g0 = -0.12455 * r + 1.1329 * g - 0.008349 * b;
    let mut b0 = -0.018151 * r - 0.100579 * g + 1.11873 * b;
    let minimum = min_f32(min_f32(r0, g0), b0);
    if minimum < 0. {
        let luma = 0.2126 * r0 + 0.7152 * g0 + 0.0722 * b0;
        let amount = min_f32(max_f32(minimum / (minimum - luma), 0.), 1.);
        let keep = 1. - amount;
        let add = luma * amount;
        r0 = r0 * keep + add;
        g0 = g0 * keep + add;
        b0 = b0 * keep + add;
    }
    let maximum = max_f32(max_f32(max_f32(r0, g0), b0), 1.);
    let inv_max = 1. / maximum;
    [
        encode_gamma(gamma, b0 * inv_max),
        encode_gamma(gamma, g0 * inv_max),
        encode_gamma(gamma, r0 * inv_max),
        255,
    ]
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn tone_map_rgb10a2_slice(slice: &mut [[u8; 4]], lut: &PqLut, gamma: &[u8; GAMMA_LUT_LEN]) {
    for pixel in slice {
        let packed = u32::from_le_bytes(*pixel);
        let r_i = (packed & 1023) as usize;
        let g_i = ((packed >> 10) & 1023) as usize;
        let b_i = ((packed >> 20) & 1023) as usize;
        let (sr, mr) = lut.pq[r_i];
        let (sg, mg) = lut.pq[g_i];
        let (sb, mb) = lut.pq[b_i];
        let (sw, bw) = lut.peak[r_i.max(g_i).max(b_i)];
        *pixel = map_rgb_to_bgra(sr * sw + mr * bw, sg * sw + mg * bw, sb * sw + mb * bw, gamma);
    }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(super) fn tone_map_rgb10a2_bgra(pixels: &mut [u8], hdr: Option<Hdr10>) {
    let lut = pq_lut(pq_peak_nits(hdr));
    let gamma = &*GAMMA_LUT;
    let chunks = pixels.as_chunks_mut::<4>().0;
    let workers = if chunks.len() >= PARALLEL_PIXELS_MIN {
        std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(MAX_TONE_THREADS)
    } else {
        1
    };
    if workers <= 1 {
        tone_map_rgb10a2_slice(chunks, &lut, gamma);
        return;
    }
    let chunk_size = chunks.len().div_ceil(workers);
    let lut_ref = lut.as_ref();
    std::thread::scope(|scope| {
        let mut rest = chunks;
        for _ in 1..workers {
            if rest.len() <= chunk_size {
                break;
            }
            let (head, tail) = rest.split_at_mut(chunk_size);
            rest = tail;
            scope.spawn(move || tone_map_rgb10a2_slice(head, lut_ref, gamma));
        }
        tone_map_rgb10a2_slice(rest, lut_ref, gamma);
    });
}

#[cfg(target_os = "linux")]
const CURVE_LUT_STEPS: usize = 1024;
#[cfg(target_os = "linux")]
const CURVE_LUT_LEN: usize = CURVE_LUT_STEPS + 1;
#[cfg(target_os = "linux")]
const HLG_A: f32 = 0.17883277;
#[cfg(target_os = "linux")]
const HLG_B: f32 = 0.28466892;
#[cfg(target_os = "linux")]
const HLG_C: f32 = 0.559_910_7;

#[cfg(target_os = "linux")]
struct BlendLut {
    low: f32,
    high: [f32; CURVE_LUT_LEN],
}

#[cfg(target_os = "linux")]
impl BlendLut {
    #[inline(always)]
    fn lookup(&self, peak: f32) -> f32 {
        if peak <= 0.18 {
            return self.low;
        }
        let u = ((peak - 0.18) / (peak.max(1.) * 0.9)).clamp(0., 1.);
        let scaled = u.sqrt() * CURVE_LUT_STEPS as f32;
        let idx = scaled as usize;
        if idx >= CURVE_LUT_STEPS {
            return self.high[CURVE_LUT_STEPS];
        }
        let frac = scaled - idx as f32;
        self.high[idx] + (self.high[idx + 1] - self.high[idx]) * frac
    }
}

#[cfg(target_os = "linux")]
static BLEND_LUT: LazyLock<BlendLut> = LazyLock::new(|| {
    let low = 0.9 * (1e-6_f32 / 0.9).powf(0.2);
    let high = std::array::from_fn(|index| {
        let root = index as f32 / CURVE_LUT_STEPS as f32;
        let u = (root * root).max(1e-6 / 0.9);
        0.9 * u.powf(0.2)
    });
    BlendLut { low, high }
});

#[cfg(target_os = "linux")]
struct HlgLut {
    inv_oetf: [f32; CURVE_LUT_LEN],
    ootf_gain: [f32; CURVE_LUT_LEN],
    tone_mapped: [f32; CURVE_LUT_LEN],
}

#[cfg(target_os = "linux")]
static HLG_LUT: LazyLock<HlgLut> = LazyLock::new(|| {
    let inv_oetf = std::array::from_fn(|index| {
        let e = index as f32 / CURVE_LUT_STEPS as f32;
        if e <= 0.5 {
            e * e / 3.
        } else {
            (((e - HLG_C) / HLG_A).exp() + HLG_B) / 12.
        }
    });
    let ootf_gain = std::array::from_fn(|index| {
        let root = index as f32 / CURVE_LUT_STEPS as f32;
        let y = root * root;
        if y <= 0. {
            0.
        } else {
            y.powf(0.2) * (1000. / REFERENCE_WHITE)
        }
    });
    let peak_linear = 1000. / REFERENCE_WHITE;
    let peak_pq = linear_to_pq(peak_linear);
    let target = linear_to_pq(1.) / peak_pq;
    let knee = 1.5 * target - 0.5;
    let tone_mapped = std::array::from_fn(|index| {
        let root = index as f32 / CURVE_LUT_STEPS as f32;
        let linear = (root * root) * peak_linear;
        let value = linear_to_pq(linear);
        let relative = value.min(peak_pq) / peak_pq;
        let mapped = if relative > knee && knee < 1. {
            let t = (relative - knee) / (1. - knee);
            let t2 = t * t;
            let t3 = t2 * t;
            (2. * t3 - 3. * t2 + 1.) * knee
                + (t3 - 2. * t2 + t) * (1. - knee)
                + (-2. * t3 + 3. * t2) * target
        } else {
            relative
        };
        pq_to_linear(mapped * peak_pq)
    });
    HlgLut { inv_oetf, ootf_gain, tone_mapped }
});

#[cfg(target_os = "linux")]
#[inline(always)]
fn sample_curve(table: &[f32; CURVE_LUT_LEN], t: f32) -> f32 {
    let scaled = t.clamp(0., 1.) * CURVE_LUT_STEPS as f32;
    let idx = scaled as usize;
    if idx >= CURVE_LUT_STEPS {
        return table[CURVE_LUT_STEPS];
    }
    let frac = scaled - idx as f32;
    table[idx] + (table[idx + 1] - table[idx]) * frac
}

#[cfg(target_os = "linux")]
#[inline(always)]
fn map_linear_pairs(
    values: [(f32, f32); 3],
    blend_lut: &BlendLut,
    gamma: &[u8; GAMMA_LUT_LEN],
) -> [u8; 4] {
    let (unmapped_peak, peak) = values
        .into_iter()
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap_or_default();
    let scale = if unmapped_peak > 0. {
        peak / unmapped_peak
    } else {
        0.
    };
    let blend = blend_lut.lookup(peak);
    let sw = scale * (1. - blend);
    map_rgb_to_bgra(
        values[0].0 * sw + values[0].1 * blend,
        values[1].0 * sw + values[1].1 * blend,
        values[2].0 * sw + values[2].1 * blend,
        gamma,
    )
}

#[cfg(target_os = "linux")]
#[inline(always)]
fn plane_component(
    plane: &Plane<'_>,
    x: usize,
    y: usize,
    channel: usize,
    channels: usize,
    depth: Planes,
) -> f32 {
    let component = x * channels + channel;
    let row = y * plane.stride;
    let value = if depth.is_ten_bit() {
        f32::from(u16::from_ne_bytes([
            plane.data[row + 2 * component],
            plane.data[row + 2 * component + 1],
        ]))
    } else {
        f32::from(plane.data[row + component])
    };
    value / depth.texture_max()
}

#[cfg(target_os = "linux")]
#[inline(always)]
fn sample_plane(
    plane: &Plane<'_>,
    position: [f32; 2],
    channel: usize,
    channels: usize,
    depth: Planes,
) -> f32 {
    let x = position[0].clamp(0., (plane.width - 1) as f32);
    let y = position[1].clamp(0., (plane.height - 1) as f32);
    let x0 = x as usize;
    let y0 = y as usize;
    let x1 = (x0 + 1).min(plane.width - 1);
    let y1 = (y0 + 1).min(plane.height - 1);
    let f = x.fract();
    let top = plane_component(plane, x0, y0, channel, channels, depth) * (1. - f)
        + plane_component(plane, x1, y0, channel, channels, depth) * f;
    let bottom = plane_component(plane, x0, y1, channel, channels, depth) * (1. - f)
        + plane_component(plane, x1, y1, channel, channels, depth) * f;
    top * (1. - y.fract()) + bottom * y.fract()
}

#[cfg(target_os = "linux")]
enum HdrCurve<'a> {
    Pq(&'a PqLut),
    Hlg(&'a HlgLut),
}

#[cfg(target_os = "linux")]
pub(super) fn capture_hdr_yuv(
    yuv: Yuv,
    planes: CapturePlanes<'_>,
    visible_rect: [u32; 4],
    [width, height]: [u32; 2],
) -> Result<BgraImage, String> {
    if width == 0 || height == 0 {
        return Err("视频帧尺寸无效".into());
    }
    let luma = match &planes {
        CapturePlanes::BiPlanar([y, _]) | CapturePlanes::TriPlanar([y, _, _]) => y,
    };
    let validate = |plane: &Plane<'_>, channels: usize| {
        let bytes = if yuv.planes.is_ten_bit() { 2 } else { 1 };
        let min_row = plane.width.saturating_mul(channels).saturating_mul(bytes);
        if plane.width == 0
            || plane.height == 0
            || plane.stride < min_row
            || plane.data.len()
                < plane
                    .stride
                    .saturating_mul(plane.height.saturating_sub(1))
                    .saturating_add(min_row)
        {
            return Err("YUV 视频帧的平面无效".to_owned());
        }
        Ok(())
    };
    match &planes {
        CapturePlanes::BiPlanar([y, uv]) => {
            validate(y, 1)?;
            validate(uv, 2)?;
        }
        CapturePlanes::TriPlanar([y, u, v]) => {
            validate(y, 1)?;
            validate(u, 1)?;
            validate(v, 1)?;
        }
    }

    let [rx, ry, rw, rh] = visible_rect;
    let crop_x = (rx as usize).min(luma.width.saturating_sub(1)) as f32;
    let crop_y = (ry as usize).min(luma.height.saturating_sub(1)) as f32;
    let crop_w = if rw == 0 {
        luma.width as f32 - crop_x
    } else {
        (rw as f32).min(luma.width as f32 - crop_x).max(1.)
    };
    let crop_h = if rh == 0 {
        luma.height as f32 - crop_y
    } else {
        (rh as f32).min(luma.height as f32 - crop_y).max(1.)
    };

    let conversion = yuv.conversion();
    let [dx, dy] = yuv.color.chroma_offset;
    let gamma = &*GAMMA_LUT;
    let blend_lut = &*BLEND_LUT;
    let pq_holder =
        (yuv.color.transfer == Transfer::Pq).then(|| pq_lut(pq_peak_nits(Some(yuv.color.hdr))));
    let curve = match (&pq_holder, yuv.color.transfer) {
        (Some(lut), Transfer::Pq) => HdrCurve::Pq(lut.as_ref()),
        (_, Transfer::Hlg) => HdrCurve::Hlg(&HLG_LUT),
        _ => return yuv.capture(planes, visible_rect, [width, height]),
    };

    let w_usize = width as usize;
    let h_usize = height as usize;
    let total_pixels = w_usize.checked_mul(h_usize).ok_or("视频帧尺寸无效")?;
    let total_bytes = total_pixels.checked_mul(4).ok_or("视频帧尺寸无效")?;
    let mut pixels = vec![0u8; total_bytes];
    let row_bytes = w_usize * 4;
    let planes_ref = &planes;
    let curve_ref = &curve;

    let render_rows = |start_y: usize, slice: &mut [u8]| {
        let inv_w = crop_w / width as f32;
        let inv_h = crop_h / height as f32;
        let inv_luma_w = 1. / luma.width as f32;
        let inv_luma_h = 1. / luma.height as f32;
        let inv_hlg_peak = REFERENCE_WHITE / 1000.;
        for (offset_y, row) in slice.chunks_exact_mut(row_bytes).enumerate() {
            let y = start_y + offset_y;
            let v = (crop_y + (y as f32 + 0.5) * inv_h) * inv_luma_h;
            let luma_y = v * luma.height as f32 - 0.5;
            let cv = v - dy * inv_luma_h;
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let u = (crop_x + (x as f32 + 0.5) * inv_w) * inv_luma_w;
                let luma_pos = [u * luma.width as f32 - 0.5, luma_y];
                let cu = u - dx * inv_luma_w;
                let (cb, cr) = match planes_ref {
                    CapturePlanes::BiPlanar([_, uv]) => {
                        let pos = [cu * uv.width as f32 - 0.5, cv * uv.height as f32 - 0.5];
                        (
                            sample_plane(uv, pos, 0, 2, yuv.planes),
                            sample_plane(uv, pos, 1, 2, yuv.planes),
                        )
                    }
                    CapturePlanes::TriPlanar([_, pu, pv]) => {
                        let u_pos = [cu * pu.width as f32 - 0.5, cv * pu.height as f32 - 0.5];
                        let v_pos = [cu * pv.width as f32 - 0.5, cv * pv.height as f32 - 0.5];
                        (
                            sample_plane(pu, u_pos, 0, 1, yuv.planes),
                            sample_plane(pv, v_pos, 0, 1, yuv.planes),
                        )
                    }
                };
                let luma_sample = sample_plane(luma, luma_pos, 0, 1, yuv.planes);
                let rgb =
                    conversion.map(|row| row[0] * luma_sample + row[1] * cb + row[2] * cr + row[3]);
                *pixel = match curve_ref {
                    HdrCurve::Pq(lut) => {
                        let values = rgb.map(|c| lut.sample_pq(c));
                        map_linear_pairs(values, blend_lut, gamma)
                    }
                    HdrCurve::Hlg(hlg) => {
                        let scene = rgb.map(|c| sample_curve(&hlg.inv_oetf, c));
                        let y_scene =
                            (0.2627 * scene[0] + 0.6780 * scene[1] + 0.0593 * scene[2]).max(0.);
                        if y_scene <= 0. {
                            [0, 0, 0, 255]
                        } else {
                            let gain = sample_curve(&hlg.ootf_gain, y_scene.sqrt());
                            let values = scene.map(|c| {
                                let linear = c * gain;
                                let mapped = sample_curve(
                                    &hlg.tone_mapped,
                                    (linear * inv_hlg_peak).max(0.).sqrt(),
                                );
                                (linear, mapped)
                            });
                            map_linear_pairs(values, blend_lut, gamma)
                        }
                    }
                };
            }
        }
    };

    let workers = if total_pixels >= PARALLEL_PIXELS_MIN {
        std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(MAX_TONE_THREADS)
    } else {
        1
    };
    if workers <= 1 {
        render_rows(0, &mut pixels);
    } else {
        let rows_per_worker = h_usize.div_ceil(workers);
        std::thread::scope(|scope| {
            let mut rest = pixels.as_mut_slice();
            let mut start_y = 0;
            for _ in 1..workers {
                let take_rows = rows_per_worker.min(h_usize - start_y);
                let split_at = take_rows * row_bytes;
                if split_at >= rest.len() {
                    break;
                }
                let (head, tail) = rest.split_at_mut(split_at);
                rest = tail;
                let y0 = start_y;
                start_y += take_rows;
                scope.spawn(move || render_rows(y0, head));
            }
            render_rows(start_y, rest);
        });
    }
    image::RgbaImage::from_raw(width, height, pixels)
        .map(BgraImage::from_bgra)
        .ok_or_else(|| "视频画面尺寸无效".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn description(primaries: u32, transfer: u32, matrix: u32, range: u32) -> Description {
        Description {
            primaries,
            transfer,
            matrix,
            range,
            chroma_x: -0.25,
            chroma_y: 0.0,
            mastering_primaries: [0.708, 0.292, 0.17, 0.797, 0.131, 0.046, 0.3127, 0.329],
            min_luma: 0.005,
            max_luma: 1000.0,
            max_cll: 800.0,
            max_fall: 400.0,
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn description_matches_c_abi_layout() {
        assert_eq!(std::mem::size_of::<Description>(), 72);
        assert_eq!(std::mem::align_of::<Description>(), 4);
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn bt709_sdr_maps_consistently_regardless_of_hlg_policy() -> Result<(), &'static str> {
        let desc = description(1, 1, 1, 1);
        for allow_hlg in [true, false] {
            let color = desc.color(allow_hlg).ok_or("expected BT.709 color")?;
            assert_eq!(color.primaries, Primaries::Bt709);
            assert_eq!(color.transfer, Transfer::Bt1886);
            assert_eq!(color.matrix, Matrix::Bt709);
            assert_eq!(color.range, Range::Limited);
            assert_eq!(color.chroma_offset, [-0.25, 0.0]);
        }
        let full_srgb = description(1, 3, 1, 2).color(false).ok_or("expected sRGB color")?;
        assert_eq!(full_srgb.transfer, Transfer::Srgb);
        assert_eq!(full_srgb.range, Range::Full);
        Ok(())
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn bt2020_pq_preserves_hdr10_metadata_and_requires_bt2020_space() -> Result<(), &'static str> {
        let desc = description(2, 2, 2, 1);
        for allow_hlg in [true, false] {
            let color = desc.color(allow_hlg).ok_or("expected BT.2020 PQ color")?;
            assert_eq!(color.primaries, Primaries::Bt2020);
            assert_eq!(color.transfer, Transfer::Pq);
            assert_eq!(color.matrix, Matrix::Bt2020);
            assert_eq!(color.range, Range::Limited);
            assert_eq!(color.hdr.mastering_primaries, desc.mastering_primaries);
            assert_eq!(color.hdr.min_luma, 0.005);
            assert_eq!(color.hdr.max_luma, 1000.0);
            assert_eq!(color.hdr.max_cll, 800.0);
            assert_eq!(color.hdr.max_fall, 400.0);
        }
        assert!(description(1, 2, 2, 1).color(true).is_none());
        assert!(description(2, 2, 1, 1).color(false).is_none());
        Ok(())
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn hlg_is_accepted_when_allowed_and_rejected_for_macos_policy() -> Result<(), &'static str> {
        let desc = description(2, 5, 2, 1);
        let linux_color = desc.color(true).ok_or("expected BT.2020 HLG color")?;
        assert_eq!(linux_color.primaries, Primaries::Bt2020);
        assert_eq!(linux_color.transfer, Transfer::Hlg);
        assert_eq!(linux_color.matrix, Matrix::Bt2020);
        assert!(desc.color(false).is_none());
        assert!(description(1, 5, 2, 1).color(true).is_none());
        assert!(description(2, 5, 1, 1).color(true).is_none());
        Ok(())
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn rejects_invalid_chroma_offsets_and_unknown_codes() {
        let mut out_of_range = description(1, 1, 1, 1);
        out_of_range.chroma_x = 0.51;
        assert!(out_of_range.color(true).is_none());
        out_of_range.chroma_x = f32::NAN;
        assert!(out_of_range.color(false).is_none());
        assert!(description(0, 1, 1, 1).color(true).is_none());
        assert!(description(1, 6, 1, 1).color(true).is_none());
        assert!(description(1, 1, 0, 1).color(true).is_none());
        assert!(description(1, 1, 1, 0).color(true).is_none());
    }

    #[cfg(any(target_os = "linux", target_os = "windows"))]
    #[test]
    fn pq_lut_matches_reference_within_one_lsb_across_peaks() {
        use video_frame::yuv::HdrToSdr;

        let configs: [(Option<Hdr10>, HdrToSdr); 4] = [
            (None, HdrToSdr::default()),
            (
                Some(Hdr10 { max_luma: 203., ..Hdr10::default() }),
                HdrToSdr::new(Hdr10 { max_luma: 203., ..Hdr10::default() }),
            ),
            (
                Some(Hdr10 { max_luma: 4000., ..Hdr10::default() }),
                HdrToSdr::new(Hdr10 { max_luma: 4000., ..Hdr10::default() }),
            ),
            (
                Some(Hdr10 { max_cll: 10_000., ..Hdr10::default() }),
                HdrToSdr::new(Hdr10 { max_cll: 10_000., ..Hdr10::default() }),
            ),
        ];

        let mut samples = Vec::with_capacity(1024 + 21 * 21 * 21);
        for v in 0..=1023u32 {
            samples.push([v, v, v]);
        }
        let grid: [u32; 21] = std::array::from_fn(|i| ((i * 1023) / 20) as u32);
        for &r in &grid {
            for &g in &grid {
                for &b in &grid {
                    samples.push([r, g, b]);
                }
            }
        }

        for (hdr, reference) in configs {
            let mut pixels = Vec::with_capacity(samples.len() * 4);
            for &[r, g, b] in &samples {
                let packed = r | (g << 10) | (b << 20) | (3 << 30);
                pixels.extend_from_slice(&packed.to_le_bytes());
            }
            tone_map_rgb10a2_bgra(&mut pixels, hdr);
            let mut max_diff = 0u8;
            for (actual, &[r, g, b]) in pixels.as_chunks::<4>().0.iter().zip(&samples) {
                let expected = reference.bgra([r, g, b].map(|v| v as f32 / 1023.));
                assert_eq!(actual[3], 255);
                for c in 0..3 {
                    max_diff = max_diff.max(actual[c].abs_diff(expected[c]));
                }
            }
            assert!(max_diff <= 1, "peak={:?} max_diff={max_diff}", pq_peak_nits(hdr));
        }

        let mut large = Vec::with_capacity(PARALLEL_PIXELS_MIN * 4);
        for i in 0..PARALLEL_PIXELS_MIN {
            let r = (i * 13 % 1024) as u32;
            let g = (i * 29 % 1024) as u32;
            let b = (i * 53 % 1024) as u32;
            let packed = r | (g << 10) | (b << 20) | (3 << 30);
            large.extend_from_slice(&packed.to_le_bytes());
        }
        let mut serial = large.clone();
        let lut = pq_lut(1000);
        tone_map_rgb10a2_slice(serial.as_chunks_mut::<4>().0, &lut, &GAMMA_LUT);
        tone_map_rgb10a2_bgra(&mut large, None);
        assert_eq!(large, serial);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn hdr_yuv_capture_matches_reference_within_one_lsb() -> Result<(), String> {
        let w = 64usize;
        let h = 32usize;
        let mut y_plane = vec![0u8; w * h * 2];
        let mut uv_plane = vec![0u8; (w / 2) * (h / 2) * 4];
        for (i, chunk) in y_plane.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let v = (((i * 19 % 877) + 64) as u16) << 6;
            *chunk = v.to_ne_bytes();
        }
        for (i, chunk) in uv_plane.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let v = (((i * 37 % 897) + 64) as u16) << 6;
            *chunk = v.to_ne_bytes();
        }
        for transfer in [Transfer::Pq, Transfer::Hlg] {
            let yuv = Yuv {
                color: Color {
                    primaries: Primaries::Bt2020,
                    transfer,
                    matrix: Matrix::Bt2020,
                    range: Range::Limited,
                    chroma_offset: [-0.5, 0.0],
                    hdr: Hdr10 {
                        mastering_primaries: [0.; 8],
                        min_luma: 0.005,
                        max_luma: 1000.0,
                        max_cll: 0.0,
                        max_fall: 0.0,
                    },
                },
                planes: Planes::TenBit,
                pts: 0.0,
                generation: 0,
            };
            let planes_a = CapturePlanes::BiPlanar([
                Plane { data: &y_plane, stride: w * 2, width: w, height: h },
                Plane {
                    data: &uv_plane,
                    stride: w * 2,
                    width: w / 2,
                    height: h / 2,
                },
            ]);
            let planes_b = CapturePlanes::BiPlanar([
                Plane { data: &y_plane, stride: w * 2, width: w, height: h },
                Plane {
                    data: &uv_plane,
                    stride: w * 2,
                    width: w / 2,
                    height: h / 2,
                },
            ]);
            let fast = capture_hdr_yuv(yuv, planes_a, [0, 0, w as u32, h as u32], [w as u32, h as u32])?
                .into_bgra()
                .into_raw();
            let exact = yuv
                .capture(planes_b, [0, 0, w as u32, h as u32], [w as u32, h as u32])?
                .into_bgra()
                .into_raw();
            assert_eq!(fast.len(), exact.len());
            let max_diff = fast.iter().zip(&exact).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
            assert!(max_diff <= 1, "transfer={transfer:?} max_diff={max_diff}");
        }
        Ok(())
    }
}
