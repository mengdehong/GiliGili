use super::{RenderGlyphParams, SUBPIXEL_VARIANTS_X, SUBPIXEL_VARIANTS_Y, TextSystem};
use crate::{Bounds, DevicePixels, IsZero, Pixels, Point, Result, ScaledPixels, Size, point};
use collections::FxHashMap;
use std::{borrow::Cow, collections::hash_map::Entry};

const OUTLINE_DIRECTIONS: [(f32, f32); 8] = [
    (1., 0.),
    (-1., 0.),
    (0., 1.),
    (0., -1.),
    (0.707, 0.707),
    (-0.707, 0.707),
    (0.707, -0.707),
    (-0.707, -0.707),
];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[doc(hidden)]
pub struct OutlinedGlyphParams {
    pub(crate) glyph: RenderGlyphParams,
    width: Pixels,
    opacity: u8,
    samples: [Point<i16>; OUTLINE_DIRECTIONS.len()],
}

impl OutlinedGlyphParams {
    pub(crate) fn new(
        glyph: RenderGlyphParams,
        origin: Point<Pixels>,
        integer_origin: Point<ScaledPixels>,
        width: Pixels,
        opacity: u8,
    ) -> Result<Self> {
        let mut samples = [point(0, 0); OUTLINE_DIRECTIONS.len()];
        for (sample, (x, y)) in samples.iter_mut().zip(OUTLINE_DIRECTIONS) {
            let shifted = (origin + point(width * x, width * y)).scale(glyph.scale_factor);
            let (offset, phase) = quantized_glyph_origin(shifted);
            let relative = offset - integer_origin;
            let x = (relative.x.0 * f32::from(SUBPIXEL_VARIANTS_X) + f32::from(phase.x)) as i32;
            let y = (relative.y.0 * f32::from(SUBPIXEL_VARIANTS_Y) + f32::from(phase.y)) as i32;
            *sample = point(i16::try_from(x)?, i16::try_from(y)?);
        }
        Ok(Self {
            glyph,
            width,
            opacity,
            samples,
        })
    }
}

pub(crate) fn quantized_glyph_origin(
    origin: Point<ScaledPixels>,
) -> (Point<ScaledPixels>, Point<u8>) {
    let quantize = |component: ScaledPixels, variants| {
        crate::util::round_half_toward_zero(component.0 * f32::from(variants)) / f32::from(variants)
    };
    let x = quantize(origin.x, SUBPIXEL_VARIANTS_X);
    let y = quantize(origin.y, SUBPIXEL_VARIANTS_Y);
    (
        point(ScaledPixels(x.trunc()), ScaledPixels(y.trunc())),
        point(
            (x.fract() * f32::from(SUBPIXEL_VARIANTS_X)) as u8,
            (y.fract() * f32::from(SUBPIXEL_VARIANTS_Y)) as u8,
        ),
    )
}

struct GlyphMask {
    bounds: Bounds<DevicePixels>,
    bytes: Vec<u8>,
}

impl TextSystem {
    pub(crate) fn outlined_glyph_origin(
        &self,
        params: &OutlinedGlyphParams,
    ) -> Option<Option<Point<DevicePixels>>> {
        self.outlined_glyph_origins.read().get(params).copied()
    }

    pub(crate) fn outlined_glyph_tile(
        &self,
        params: &OutlinedGlyphParams,
    ) -> Result<Option<(Size<DevicePixels>, Cow<'static, [u8]>)>> {
        let subpixel = params.glyph.subpixel_rendering;
        let bytes_per_pixel = if subpixel { 4 } else { 1 };
        let mut glyphs = FxHashMap::default();
        let mut samples = Vec::with_capacity(params.samples.len());
        let mut bounds: Option<Bounds<DevicePixels>> = None;
        let x_variants = i16::from(SUBPIXEL_VARIANTS_X);
        let y_variants = i16::from(SUBPIXEL_VARIANTS_Y);

        for sample in params.samples {
            let offset = point(
                DevicePixels(i32::from(sample.x.div_euclid(x_variants))),
                DevicePixels(i32::from(sample.y.div_euclid(y_variants))),
            );
            let phase = point(
                sample.x.rem_euclid(x_variants) as u8,
                sample.y.rem_euclid(y_variants) as u8,
            );
            let bitmap = match glyphs.entry(phase) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let glyph = RenderGlyphParams {
                        subpixel_variant: phase,
                        ..params.glyph.clone()
                    };
                    let bounds = self.raster_bounds(&glyph)?;
                    let bytes = if bounds.is_zero() {
                        Vec::new()
                    } else {
                        let (size, bytes) =
                            self.platform_text_system.rasterize_glyph(&glyph, bounds)?;
                        anyhow::ensure!(
                            size == bounds.size
                                && bytes.len()
                                    == usize::from(size.width)
                                        * usize::from(size.height)
                                        * bytes_per_pixel,
                            "unexpected outline glyph raster size"
                        );
                        bytes
                    };
                    entry.insert(GlyphMask { bounds, bytes })
                }
            };
            if !bitmap.bytes.is_empty() {
                let positioned = Bounds::new(bitmap.bounds.origin + offset, bitmap.bounds.size);
                bounds = Some(bounds.map_or(positioned, |union| union.union(&positioned)));
                samples.push((phase, positioned.origin));
            }
        }

        let Some(bounds) = bounds else {
            self.outlined_glyph_origins
                .write()
                .insert(params.clone(), None);
            return Ok(None);
        };
        let coverage = self.platform_text_system.glyph_outline_coverage(subpixel);
        let opacity = f32::from(params.opacity) / 255.;
        let transmittance: [f32; 256] = std::array::from_fn(|value| {
            let alpha = coverage.map_or(value as f32 / 255., |table| table[value]);
            1. - opacity * alpha
        });
        let stride = usize::from(bounds.size.width) * bytes_per_pixel;
        let mut remaining = vec![1.; stride * usize::from(bounds.size.height)];
        for (phase, origin) in samples {
            let bitmap = &glyphs[&phase];
            let start = origin - bounds.origin;
            let start = usize::from(start.y) * stride + usize::from(start.x) * bytes_per_pixel;
            let row_bytes = usize::from(bitmap.bounds.size.width) * bytes_per_pixel;
            for (row, source) in bitmap.bytes.chunks_exact(row_bytes).enumerate() {
                let row_start = start + row * stride;
                let target = &mut remaining[row_start..row_start + row_bytes];
                for (target, source) in target.iter_mut().zip(source) {
                    *target *= transmittance[usize::from(*source)];
                }
            }
        }

        let bytes = remaining
            .into_iter()
            .map(|remaining| {
                let alpha = 1. - remaining;
                match coverage {
                    Some(table) => {
                        let high = table
                            .partition_point(|candidate| *candidate < alpha)
                            .min(255);
                        let low = high.saturating_sub(1);
                        if alpha - table[low] < table[high] - alpha {
                            low as u8
                        } else {
                            high as u8
                        }
                    }
                    None => (alpha * 255.).round() as u8,
                }
            })
            .collect();
        self.outlined_glyph_origins
            .write()
            .insert(params.clone(), Some(bounds.origin));
        Ok(Some((bounds.size, Cow::Owned(bytes))))
    }
}
