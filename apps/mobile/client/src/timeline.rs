//! Chapter and preview metadata, resolved on client workers after media starts.
use std::{io::Cursor, num::NonZeroU64, sync::Arc};

use app_core::{
    Application, RequestError,
    download::Marker,
    links::Bvid,
    timeline::{Chapter, Heatmap, SpriteGrid, Storyboard},
};
use image::{ImageReader, Limits, imageops::FilterType};
use url::Url;

use crate::catalog::{Clip, Detail};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_DECODE: u64 = 96 * 1024 * 1024;
const SHEET_PIXELS: u32 = 1_500_000;

#[derive(Clone)]
enum Origin {
    Online {
        bvid: Bvid,
        cid: NonZeroU64,
        aid: Option<NonZeroU64>,
    },
    Offline(Arc<[Marker]>),
}

#[derive(Clone)]
pub struct Timeline {
    origin: Origin,
}

impl Timeline {
    pub fn new(detail: &Detail, clip: impl Into<Clip>) -> Result<Self, RequestError> {
        let cid = clip.into().cid(detail)?;
        let origin = if let Some(local) = detail.local() {
            Origin::Offline(local.metadata.chapters.clone().into())
        } else {
            Origin::Online {
                bvid: detail.video.bvid.clone(),
                cid,
                aid: detail.video.aid(),
            }
        };
        Ok(Self { origin })
    }

    pub fn chapters(&self, app: &Application) -> Result<Vec<Chapter>, RequestError> {
        match &self.origin {
            Origin::Offline(chapters) => Ok(chapters
                .iter()
                .map(|chapter| Chapter {
                    start: chapter.start,
                    end: chapter.end,
                    title: chapter.title.clone(),
                })
                .collect()),
            Origin::Online { bvid, cid, .. } => {
                let account = app.playback_account()?;
                app.timeline()
                    .video_chapters(bvid, *cid, account.cookie.as_ref())
            }
        }
    }

    pub fn heat(&self, app: &Application) -> Result<Option<Heatmap>, RequestError> {
        match &self.origin {
            Origin::Online {
                bvid,
                cid,
                aid: Some(aid),
            } => app.timeline().video_heat(bvid, *cid, *aid),
            _ => Ok(None),
        }
    }

    pub fn storyboard(&self, app: &Application) -> Result<Option<Storyboard>, RequestError> {
        match &self.origin {
            Origin::Offline(_) => Ok(None),
            Origin::Online { bvid, cid, .. } => {
                let account = app.playback_account()?;
                Ok(app
                    .timeline()
                    .video_storyboard(bvid, *cid, account.cookie.as_ref()))
            }
        }
    }
}

pub struct Sheet {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn invalid() -> RequestError {
    RequestError::InvalidResponse("视频分镜图片不可用。".into())
}

fn dimensions(grid: SpriteGrid) -> Result<(u32, u32, u32, u32), RequestError> {
    if !(1..=20).contains(&grid.columns) || !(1..=20).contains(&grid.rows) {
        return Err(invalid());
    }
    let width = grid.width.checked_mul(grid.columns).ok_or_else(invalid)?;
    let height = grid.height.checked_mul(grid.rows).ok_or_else(invalid)?;
    if !(1..=8192).contains(&width)
        || !(1..=8192).contains(&height)
        || u64::from(width) * u64::from(height) > 16_000_000
    {
        return Err(invalid());
    }
    let scale = (f64::from(SHEET_PIXELS) / f64::from(width * height))
        .sqrt()
        .min(1.)
        .min(160. / f64::from(grid.width))
        .min(100. / f64::from(grid.height));
    let output_width = ((f64::from(grid.width) * scale) as u32).max(1) * grid.columns;
    let output_height = ((f64::from(grid.height) * scale) as u32).max(1) * grid.rows;
    Ok((width, height, output_width, output_height))
}

/// Uses the existing asset transport and cache. The only bytes returned to UI
/// are one reduced sheet, whose cells are selected there by offset and clipping.
pub fn decode_sheet(app: &Application, url: &Url, grid: SpriteGrid) -> Result<Sheet, RequestError> {
    dimensions(grid)?;
    if app_core::https_url(url.as_str()).is_none()
        || !app_core::bili_image_host(url)
        || url.port().is_some()
    {
        return Err(invalid());
    }
    let started = std::time::Instant::now();
    let bytes = app.timeline().sprite_image(url)?;
    if app_core::network::ReadContext::current().cancelled() {
        return Err(invalid());
    }
    let read = started.elapsed();
    let sheet = decode(&bytes, grid)?;
    log::info!(
        "storyboard read_ms={} decode_ms={} size={}x{}",
        read.as_millis(),
        started.elapsed().saturating_sub(read).as_millis(),
        sheet.width,
        sheet.height
    );
    Ok(sheet)
}

fn decode(bytes: &[u8], grid: SpriteGrid) -> Result<Sheet, RequestError> {
    let (width, height, output_width, output_height) = dimensions(grid)?;
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err(invalid());
    }
    let reader = || {
        let mut reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|_| invalid())?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(width);
        limits.max_image_height = Some(height);
        limits.max_alloc = Some(MAX_DECODE);
        reader.limits(limits);
        Ok::<_, RequestError>(reader)
    };
    // Check headers before allocating a decoded image. The asset must be the
    // exact grid described by the index, including its unused final cells.
    if reader()?.into_dimensions().map_err(|_| invalid())? != (width, height) {
        return Err(invalid());
    }
    let source = reader()?.decode().map_err(|_| invalid())?;
    let rgba = if (width, height) == (output_width, output_height) {
        source.into_rgba8()
    } else {
        let reduced = source.resize_exact(output_width, output_height, FilterType::Triangle);
        drop(source);
        reduced.into_rgba8()
    };
    Ok(Sheet {
        width: output_width,
        height: output_height,
        rgba: rgba.into_raw(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32, color: impl Fn(u32, u32) -> image::Rgba<u8>) -> Vec<u8> {
        let pixels = image::RgbaImage::from_fn(width, height, color);
        let mut data = Cursor::new(Vec::new());
        pixels.write_to(&mut data, image::ImageFormat::Png).unwrap();
        data.into_inner()
    }

    #[test]
    fn reduced_sheet_keeps_cell_alignment_and_rgba_channel_order() {
        let colors = [
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
            [255, 255, 0, 255],
        ];
        let bytes = png(640, 400, |x, y| {
            image::Rgba(colors[(y / 200 * 2 + x / 320) as usize])
        });
        let sheet = decode(
            &bytes,
            SpriteGrid {
                columns: 2,
                rows: 2,
                width: 320,
                height: 200,
            },
        )
        .unwrap();
        assert_eq!((sheet.width, sheet.height), (320, 200));
        assert_eq!(sheet.rgba.len(), (320 * 200 * 4) as usize);
        for (column, row, index) in [(0, 0, 0), (1, 0, 1), (0, 1, 2), (1, 1, 3)] {
            let offset = (((row * 100 + 50) * sheet.width + column * 160 + 80) * 4) as usize;
            assert_eq!(&sheet.rgba[offset..offset + 4], &colors[index]);
        }
        assert!(
            decode(
                &bytes,
                SpriteGrid {
                    columns: 2,
                    rows: 2,
                    width: 319,
                    height: 200
                }
            )
            .is_err()
        );
    }

    #[test]
    fn full_sheet_is_resized_by_integer_cells_and_never_upscaled() {
        let small = png(6, 4, |_, _| image::Rgba([14, 28, 42, 255]));
        let sheet = decode(
            &small,
            SpriteGrid {
                columns: 3,
                rows: 2,
                width: 2,
                height: 2,
            },
        )
        .unwrap();
        assert_eq!((sheet.width, sheet.height), (6, 4));
        let (_, _, width, height) = dimensions(SpriteGrid {
            columns: 3,
            rows: 2,
            width: 321,
            height: 181,
        })
        .unwrap();
        assert_eq!((width, height), (480, 180));
        let (_, _, width, height) = dimensions(SpriteGrid {
            columns: 20,
            rows: 20,
            width: 160,
            height: 90,
        })
        .unwrap();
        assert!(width * height <= SHEET_PIXELS);
        assert_eq!(width % 20 + height % 20, 0);
        for grid in [
            SpriteGrid {
                columns: 0,
                rows: 1,
                width: 1,
                height: 1,
            },
            SpriteGrid {
                columns: 20,
                rows: 20,
                width: 400,
                height: 400,
            },
            SpriteGrid {
                columns: u32::MAX,
                rows: 2,
                width: 2,
                height: 2,
            },
        ] {
            assert!(dimensions(grid).is_err());
        }
    }

    #[test]
    fn cloneable_timeline_identity_can_be_sent_to_workers_without_a_session() {
        fn portable<T: Clone + Send + Sync>() {}
        portable::<Timeline>();
        let timeline = Timeline {
            origin: Origin::Offline(
                vec![Marker {
                    start: 0.,
                    end: 3.,
                    title: "合成章节".into(),
                }]
                .into(),
            ),
        };
        let copy = timeline.clone();
        assert!(matches!(copy.origin, Origin::Offline(chapters) if chapters.len() == 1));
    }
}
