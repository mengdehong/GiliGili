use std::{io::Read, num::NonZeroU32, sync::Arc};

use app_core::danmaku::mask::{Coverage, Frame, Segment, Track};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use flate2::read::GzDecoder;
use resvg::{
    tiny_skia::{Color, Pixmap, Transform},
    usvg::{self, ImageHrefResolver},
};

const SEGMENT_LIMIT: u64 = 8 * 1024 * 1024;
const MAX_SEGMENTS: usize = 16_384;
const MAX_IMAGES: usize = 1024;
const MAX_ENCODED_IMAGE: usize = 256 * 1024;
const SVG_PREFIX: &[u8] = b"data:image/svg+xml;base64,";
const WIDTH: usize = Coverage::WIDTH;
const HEIGHT: usize = Coverage::HEIGHT;

pub(super) fn parse_track(
    data: Arc<[u8]>,
    fps: NonZeroU32,
    budget: crate::MediaBudget,
) -> Option<Track> {
    let (header, payload) = data.split_first_chunk::<16>()?;
    if !header.starts_with(b"MASK\0\0\0\x01\x02\0\0\0") {
        return None;
    }
    let count = u32::from_be_bytes(header[12..].try_into().ok()?) as usize;
    if count > budget.extra_limit(MAX_SEGMENTS) {
        return None;
    }
    let table_size = count.checked_mul(16)?;
    let first_offset = header.len().checked_add(table_size)?;
    let mut starts = Vec::new();
    let mut offsets = Vec::new();
    for row in payload.get(..table_size)?.as_chunks::<16>().0 {
        let start = u64::from_be_bytes(row[..8].try_into().ok()?);
        let offset = usize::try_from(u64::from_be_bytes(row[8..].try_into().ok()?)).ok()?;
        if offset < first_offset
            || offset >= data.len()
            || starts.last().is_some_and(|last| *last >= start)
            || offsets.last().is_some_and(|last| *last >= offset)
        {
            return None;
        }
        starts.push(start);
        offsets.push(offset);
    }
    if starts.is_empty() {
        return None;
    }
    let decoder = MaskBytes {
        budget,
        data,
        offsets,
        frame_period_ms: 1000_u64.div_ceil(u64::from(fps.get())),
    };
    Some(Track::new(starts, move |index, start, next| {
        decoder.segment(index, start, next)
    }))
}

struct MaskBytes {
    budget: crate::MediaBudget,
    data: Arc<[u8]>,
    offsets: Vec<usize>,
    frame_period_ms: u64,
}

impl MaskBytes {
    fn segment(&self, index: usize, start: u64, next: Option<u64>) -> Option<Segment> {
        let offset = *self.offsets.get(index)?;
        let end_offset = self.offsets.get(index + 1).copied().unwrap_or(self.data.len());
        let mut bytes = Vec::new();
        GzDecoder::new(&self.data[offset..end_offset])
            .take(SEGMENT_LIMIT + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > SEGMENT_LIMIT {
            return None;
        }
        let mut bytes = bytes.as_slice();
        let mut frames: Vec<Frame> = Vec::new();
        let mut previous = None;
        let mut pixmap = Pixmap::new(WIDTH as u32, HEIGHT as u32)?;
        #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos")))]
        let options = usvg::Options {
            image_href_resolver: ImageHrefResolver {
                resolve_data: Box::new(|_, _, _| None),
                resolve_string: Box::new(|_, _| None),
            },
            ..usvg::Options::default()
        };
        #[cfg(any(target_os = "android", target_os = "ios", target_os = "tvos"))]
        let options = usvg::Options::default();
        #[cfg(any(target_os = "android", target_os = "ios", target_os = "tvos"))]
        let resolvers = usvg::Resolvers {
            image_href: ImageHrefResolver {
                resolve_data: Box::new(|_, _, _, _| None),
                resolve_string: Box::new(|_, _, _| None),
            },
            ..usvg::Resolvers::default()
        };
        let mut encoded = Vec::new();
        let mut svg = Vec::new();
        let context = app_core::network::ReadContext::current();
        let mut remaining = self.budget.extra_limit(MAX_IMAGES);
        let end = next.unwrap_or(u64::MAX);
        while !bytes.is_empty() {
            if context.cancelled() {
                return None;
            }
            let (header, data) = bytes.split_first_chunk::<12>()?;
            let length = u32::from_be_bytes(header[..4].try_into().ok()?) as usize;
            let position = u64::from_be_bytes(header[4..].try_into().ok()?);
            let (image, tail) = data.split_at_checked(length)?;
            let image = image.strip_prefix(SVG_PREFIX)?;
            if image.len() > self.budget.extra_limit(MAX_ENCODED_IMAGE)
                || !(start..end).contains(&position)
            {
                return None;
            }
            bytes = tail;
            if let Some((last, previous_svg)) = previous.replace((position, image)) {
                if position < last {
                    return None;
                }
                if previous_svg == image {
                    continue;
                }
            }
            remaining = remaining.checked_sub(1)?;
            encoded.clear();
            encoded.extend(image.iter().copied().filter(|byte| !byte.is_ascii_whitespace()));
            svg.clear();
            STANDARD.decode_vec(&encoded, &mut svg).ok()?;
            #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos")))]
            let coverage = render_coverage(&svg, &options, &mut pixmap)?;
            #[cfg(any(target_os = "android", target_os = "ios", target_os = "tvos"))]
            let coverage = render_coverage(&svg, &options, &resolvers, &mut pixmap)?;
            if frames.last().is_some_and(|frame| frame.position == position) {
                frames.pop();
            }
            frames.push(Frame { position, coverage });
        }
        let (last, _) = previous?;
        let end = next.unwrap_or(last.saturating_add(self.frame_period_ms + 1));
        Some(Segment::new(frames, end))
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos")))]
fn render_coverage(svg: &[u8], options: &usvg::Options<'_>, pixmap: &mut Pixmap) -> Option<Coverage> {
    let tree = usvg::Tree::from_data(svg, options).ok()?;
    render_tree(&tree, pixmap)
}

#[cfg(any(target_os = "android", target_os = "ios", target_os = "tvos"))]
fn render_coverage(
    svg: &[u8],
    options: &usvg::Options,
    resolvers: &usvg::Resolvers<'_>,
    pixmap: &mut Pixmap,
) -> Option<Coverage> {
    let tree = usvg::Tree::from_data(svg, options, resolvers).ok()?;
    render_tree(&tree, pixmap)
}

fn render_tree(tree: &usvg::Tree, pixmap: &mut Pixmap) -> Option<Coverage> {
    let view = tree.size();
    pixmap.fill(Color::TRANSPARENT);
    resvg::render(
        &tree,
        Transform::from_scale(WIDTH as f32 / view.width(), HEIGHT as f32 / view.height()),
        &mut pixmap.as_mut(),
    );

    let mut rows = [0; HEIGHT];
    for (row, pixels) in rows.iter_mut().zip(pixmap.pixels().as_chunks::<WIDTH>().0) {
        for (x, pixel) in pixels.iter().enumerate() {
            if pixel.alpha() < 128 {
                *row |= 1 << x;
            }
        }
    }
    Some(Coverage::from_rows(rows))
}

#[cfg(test)]
mod tests {
    use std::{io::Write as _, time::Duration};

    use flate2::{Compression, write::GzEncoder};

    use super::*;

    fn block(records: &[(u64, u32)]) -> Vec<u8> {
        let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
        for &(position, background_x) in records {
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><rect x="{background_x}" width="50" height="100"/></svg>"#
            );
            let image = [SVG_PREFIX, STANDARD.encode(svg).as_bytes()].concat();
            gzip.write_all(&(image.len() as u32).to_be_bytes()).unwrap();
            gzip.write_all(&position.to_be_bytes()).unwrap();
            gzip.write_all(&image).unwrap();
        }
        gzip.finish().unwrap()
    }

    #[test]
    fn repeated_masks_share_coverage_without_losing_timestamps() {
        let decode = |records| {
            MaskBytes {
                budget: crate::MediaBudget::Compact,
                data: block(records).into(),
                offsets: vec![0],
                frame_period_ms: 40,
            }
            .segment(0, 0, None)
        };
        let segment = decode(&[(0, 0), (40, 0), (80, 0), (80, 50), (120, 50)]).unwrap();
        let at = |ms| segment.at(Duration::from_millis(ms)).unwrap();
        assert!(std::ptr::eq(at(0), at(79)));
        assert!(!at(79).overlaps([0., 0., 0.25, 1.]));
        assert!(at(80).overlaps([0., 0., 0.25, 1.]));
        assert!(std::ptr::eq(at(80), at(160)));
        assert!(segment.at(Duration::from_millis(161)).is_none());
        assert!(decode(&[(0, 0), (80, 0), (40, 50)]).is_none());
        assert!(decode(&[]).is_none());
    }

    #[test]
    fn samples_protected_regions_at_the_current_playback_position() -> Result<(), &'static str> {
        let first = block(&[(4, 0)]);
        let mut bytes = b"MASK\0\0\0\x01\x02\0\0\0\0\0\0\x02".to_vec();
        for value in [4, 48, 44, 48 + first.len() as u64] {
            bytes.extend_from_slice(&value.to_be_bytes());
        }
        bytes.extend(first);
        bytes.extend(block(&[(44, 50)]));

        let at = Duration::from_millis;
        let bytes: Arc<[u8]> = bytes.into();
        let source = Arc::downgrade(&bytes);
        let fps = NonZeroU32::new(25).ok_or("invalid frame rate")?;
        let track = parse_track(bytes, fps, crate::MediaBudget::Standard).ok_or("invalid track")?;
        assert!(source.upgrade().is_some());
        let left = [0., 0.3, 0.4, 0.6];
        let right = [0.6, 0.3, 1., 0.6];
        assert_eq!(track.segments_near(at(0)), [None, Some(0)]);
        assert_eq!(track.segments_near(at(4)), [Some(0), Some(1)]);
        assert_eq!(track.segments_near(at(44)), [Some(1), None]);
        let first = track.segment(0).ok_or("missing first segment")?;
        let second = track.segment(1).ok_or("missing second segment")?;
        drop(track);
        assert!(source.upgrade().is_none());
        assert!(first.at(at(3)).is_none());
        assert!(!first.at(at(43)).unwrap().overlaps(left));
        assert!(first.at(at(43)).unwrap().overlaps(right));
        assert!(first.at(at(44)).is_none());
        assert!(second.at(at(44)).unwrap().overlaps(left));
        assert!(!second.at(at(44)).unwrap().overlaps(right));
        assert!(!second.at(at(44)).unwrap().overlaps([-1., 0., 0., 1.]));
        assert!(second.at(at(85)).is_none());
        Ok(())
    }

    mod property_tests {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 64,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn arbitrary_mask_bytes_never_panic(
                bytes in prop::collection::vec(any::<u8>(), 0..=256),
                fps in 1u32..=120u32,
                compact in any::<bool>(),
            ) {
                let budget = if compact {
                    crate::MediaBudget::Compact
                } else {
                    crate::MediaBudget::Standard
                };
                if let Some(track) = parse_track(bytes.into(), NonZeroU32::new(fps).unwrap(), budget) {
                    let _ = track.segments_near(Duration::ZERO);
                    let _ = track.segment(0);
                }
            }

            #[test]
            fn crafted_mask_headers_enforce_strict_monotonicity_and_bounds(
                rows in prop::collection::vec((0u64..=1000u64, 0u64..=512u64), 0..=8),
                tail in prop::collection::vec(any::<u8>(), 0..=128),
                compress_tail in any::<bool>(),
            ) {
                let payload = if compress_tail {
                    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
                    gz.write_all(&tail).unwrap();
                    gz.finish().unwrap()
                } else {
                    tail
                };
                let mut bytes = b"MASK\0\0\0\x01\x02\0\0\0".to_vec();
                bytes.extend_from_slice(&(rows.len() as u32).to_be_bytes());
                for &(start, offset) in &rows {
                    bytes.extend_from_slice(&start.to_be_bytes());
                    bytes.extend_from_slice(&offset.to_be_bytes());
                }
                bytes.extend_from_slice(&payload);

                let first_offset = 16usize + rows.len() * 16;
                let expected_valid = !rows.is_empty()
                    && rows.iter().all(|&(_, off)| {
                        usize::try_from(off)
                            .is_ok_and(|o| o >= first_offset && o < bytes.len())
                    })
                    && rows.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1);

                let track = parse_track(
                    bytes.into(),
                    NonZeroU32::new(25).unwrap(),
                    crate::MediaBudget::Compact,
                );
                prop_assert_eq!(track.is_some(), expected_valid);
                if let Some(track) = track {
                    for i in 0..rows.len() {
                        let _ = track.segment(i);
                    }
                }
            }
        }
    }
}
