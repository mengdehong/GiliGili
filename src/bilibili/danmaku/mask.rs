use std::{
    io::Read,
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use flate2::read::GzDecoder;
use resvg::{
    tiny_skia::{Color, Pixmap, Transform},
    usvg::{self, ImageHrefResolver},
};
use serde::Deserialize;
use ureq::http::{HeaderValue, header};

use crate::bilibili::{
    Api, RequestError, SITE, http_error, image_url, links::Bvid, network::ResponseRead,
};

use super::invalid_data;

const FILE_LIMIT: u64 = 64 * 1024 * 1024;
const SEGMENT_LIMIT: u64 = 8 * 1024 * 1024;
const SVG_PREFIX: &[u8] = b"data:image/svg+xml;base64,";
const WIDTH: usize = 96;
const HEIGHT: usize = 64;

#[derive(Deserialize)]
struct WireMask {
    cid: u64,
    fps: u32,
    mask_url: String,
}

impl Api {
    pub fn danmaku_mask(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Option<Track>, RequestError> {
        let referer = format!("{SITE}video/{bvid}/");
        let info = self.play_info(bvid, cid, &referer, cookie, None)?;
        let Some(mask) = info.dm_mask else {
            return Ok(None);
        };
        let mask: WireMask = serde_json::from_str(mask.get()).map_err(|_| invalid_data())?;
        if mask.mask_url.is_empty() {
            return Ok(None);
        }
        let url = image_url(&mask.mask_url)
            .filter(|url| {
                url.port().is_none()
                    && url.path().ends_with(".webmask")
                    && url.host_str().is_some_and(|host| {
                        host.ends_with(".bilivideo.com") || host.ends_with(".hdslb.com")
                    })
            })
            .ok_or_else(invalid_data)?;
        let fps = NonZeroU32::new(mask.fps)
            .filter(|_| mask.cid == cid.get())
            .ok_or_else(invalid_data)?;
        let data = self
            .transport
            .get(url)
            .no_redirect()
            .header(header::REFERER, referer)
            .call()
            .map_err(http_error)?
            .read_bytes(FILE_LIMIT)
            .map_err(http_error)?;
        Track::parse(data, fps).map(Some).ok_or_else(invalid_data)
    }
}

pub struct Track {
    data: Vec<u8>,
    index: Vec<IndexEntry>,
    frame_period_ms: u64,
}

struct IndexEntry {
    start: u64,
    offset: usize,
}

impl Track {
    fn parse(data: Vec<u8>, fps: NonZeroU32) -> Option<Self> {
        let (header, payload) = data.split_first_chunk::<16>()?;
        if !header.starts_with(b"MASK\0\0\0\x01\x02\0\0\0") {
            return None;
        }
        let count = u32::from_be_bytes(header[12..].try_into().ok()?) as usize;
        let table_size = count.checked_mul(16)?;
        let first_offset = header.len().checked_add(table_size)?;
        let mut index: Vec<IndexEntry> = Vec::new();
        for row in payload.get(..table_size)?.as_chunks::<16>().0 {
            let start = u64::from_be_bytes(row[..8].try_into().ok()?);
            let offset = usize::try_from(u64::from_be_bytes(row[8..].try_into().ok()?)).ok()?;
            if offset < first_offset
                || offset >= data.len()
                || index
                    .last()
                    .is_some_and(|prev| prev.start >= start || prev.offset >= offset)
            {
                return None;
            }
            index.push(IndexEntry { start, offset });
        }
        (!index.is_empty()).then_some(Self {
            data,
            index,
            frame_period_ms: 1000_u64.div_ceil(u64::from(fps.get())),
        })
    }

    pub fn segments_near(&self, position: Duration) -> [Option<usize>; 2] {
        let position = position.as_millis();
        let next = self
            .index
            .partition_point(|segment| u128::from(segment.start) <= position);
        [next.checked_sub(1), self.index.get(next).map(|_| next)]
    }

    pub fn segment(&self, index: usize) -> Option<Segment> {
        let entry = self.index.get(index)?;
        let next = self.index.get(index + 1);
        let end_offset = next.map_or(self.data.len(), |next| next.offset);
        let mut bytes = Vec::new();
        GzDecoder::new(&self.data[entry.offset..end_offset])
            .take(SEGMENT_LIMIT + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > SEGMENT_LIMIT {
            return None;
        }
        let mut bytes = bytes.as_slice();
        let mut frames: Vec<Frame> = Vec::new();
        let mut previous_svg = &[][..];
        let mut pixmap = Pixmap::new(WIDTH as u32, HEIGHT as u32)?;
        let options = usvg::Options {
            image_href_resolver: ImageHrefResolver {
                resolve_data: Box::new(|_, _, _| None),
                resolve_string: Box::new(|_, _| None),
            },
            ..usvg::Options::default()
        };
        let mut encoded = Vec::new();
        let mut svg = Vec::new();
        let end = next.map_or(u64::MAX, |entry| entry.start);
        while !bytes.is_empty() {
            let (header, data) = bytes.split_first_chunk::<12>()?;
            let length = u32::from_be_bytes(header[..4].try_into().ok()?) as usize;
            let position = u64::from_be_bytes(header[4..].try_into().ok()?);
            let (image, tail) = data.split_at_checked(length)?;
            let image = image.strip_prefix(SVG_PREFIX)?;
            if position < entry.start
                || position >= end
                || frames.last().is_some_and(|frame| frame.position > position)
            {
                return None;
            }
            let coverage = match frames.last() {
                Some(frame) if previous_svg == image => frame.coverage.clone(),
                _ => {
                    encoded.clear();
                    encoded.extend(
                        image
                            .iter()
                            .copied()
                            .filter(|byte| !byte.is_ascii_whitespace()),
                    );
                    svg.clear();
                    STANDARD.decode_vec(&encoded, &mut svg).ok()?;
                    Coverage::render(&svg, &options, &mut pixmap)?
                }
            };
            if frames
                .last()
                .is_some_and(|frame| frame.position == position)
            {
                frames.pop();
            }
            frames.push(Frame { position, coverage });
            previous_svg = image;
            bytes = tail;
        }
        let end = next.map_or(
            frames
                .last()?
                .position
                .saturating_add(self.frame_period_ms + 1),
            |entry| entry.start,
        );
        Some(Segment { frames, end })
    }
}

pub struct Segment {
    frames: Vec<Frame>,
    end: u64,
}

struct Frame {
    position: u64,
    coverage: Coverage,
}

impl Segment {
    pub fn at(&self, position: Duration) -> Option<&Coverage> {
        let position = u64::try_from(position.as_millis()).ok()?;
        if position >= self.end {
            return None;
        }
        let next = self
            .frames
            .partition_point(|frame| frame.position <= position);
        Some(&self.frames.get(next.checked_sub(1)?)?.coverage)
    }
}

#[derive(Clone)]
pub struct Coverage([u128; HEIGHT]);

impl Coverage {
    fn render(svg: &[u8], options: &usvg::Options<'_>, pixmap: &mut Pixmap) -> Option<Self> {
        let tree = usvg::Tree::from_data(svg, options).ok()?;
        let view = tree.size();
        pixmap.fill(Color::TRANSPARENT);
        resvg::render(
            &tree,
            Transform::from_scale(WIDTH as f32 / view.width(), HEIGHT as f32 / view.height()),
            &mut pixmap.as_mut(),
        );

        let mut rows = [0; HEIGHT];
        for (row, pixels) in rows.iter_mut().zip(pixmap.pixels().chunks_exact(WIDTH)) {
            for (x, pixel) in pixels.iter().enumerate() {
                if pixel.alpha() < 128 {
                    *row |= 1 << x;
                }
            }
        }
        Some(Self(rows))
    }

    pub fn overlaps(&self, [left, top, right, bottom]: [f32; 4]) -> bool {
        let x = |value: f32| value.clamp(0., 1.) * WIDTH as f32;
        let y = |value: f32| value.clamp(0., 1.) * HEIGHT as f32;
        if right <= 0. || bottom <= 0. || left >= 1. || top >= 1. || left >= right || top >= bottom
        {
            return false;
        }
        let columns =
            ((1_u128 << x(right).ceil() as usize) - 1) ^ ((1_u128 << x(left).floor() as usize) - 1);
        self.0[y(top).floor() as usize..y(bottom).ceil() as usize]
            .iter()
            .any(|row| row & columns != 0)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use flate2::{Compression, write::GzEncoder};

    use super::*;

    #[test]
    fn samples_protected_regions_at_the_current_playback_position() {
        let block = |position: u64, background_x| {
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><rect x="{background_x}" width="50" height="100"/></svg>"#
            );
            let image = [SVG_PREFIX, STANDARD.encode(svg).as_bytes()].concat();
            let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
            gzip.write_all(&(image.len() as u32).to_be_bytes()).unwrap();
            gzip.write_all(&position.to_be_bytes()).unwrap();
            gzip.write_all(&image).unwrap();
            gzip.finish().unwrap()
        };
        let first = block(4, 0);
        let mut bytes = b"MASK\0\0\0\x01\x02\0\0\0\0\0\0\x02".to_vec();
        for value in [4, 48, 44, 48 + first.len() as u64] {
            bytes.extend_from_slice(&value.to_be_bytes());
        }
        bytes.extend(first);
        bytes.extend(block(44, 50));

        let at = Duration::from_millis;
        let track = Track::parse(bytes, NonZeroU32::new(25).unwrap()).unwrap();
        let left = [0., 0.3, 0.4, 0.6];
        let right = [0.6, 0.3, 1., 0.6];
        assert_eq!(track.segments_near(at(0)), [None, Some(0)]);
        assert_eq!(track.segments_near(at(4)), [Some(0), Some(1)]);
        assert_eq!(track.segments_near(at(44)), [Some(1), None]);
        let first = track.segment(0).unwrap();
        let second = track.segment(1).unwrap();
        assert!(first.at(at(3)).is_none());
        assert!(!first.at(at(43)).unwrap().overlaps(left));
        assert!(first.at(at(43)).unwrap().overlaps(right));
        assert!(first.at(at(44)).is_none());
        assert!(second.at(at(44)).unwrap().overlaps(left));
        assert!(!second.at(at(44)).unwrap().overlaps(right));
        assert!(!second.at(at(44)).unwrap().overlaps([-1., 0., 0., 1.]));
        assert!(second.at(at(85)).is_none());
    }
}
