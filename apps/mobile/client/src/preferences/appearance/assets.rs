use crate::{Client, Preferences};
use app_core::{RequestError, network::Priority};
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use storage::settings::assets::{Asset, Slot};

pub const EDGE: u32 = 1920;
pub const FONT_LIMIT: usize = Asset::Font.limit();

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Local {
    font: Option<Slot>,
    wallpaper: Option<Slot>,
    seed: Option<[u8; 3]>,
}

#[derive(Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

fn invalid_image() -> RequestError {
    RequestError::Unavailable("无法读取壁纸，请选择 JPG、PNG 或 WebP 图片。".into())
}

fn file_error() -> RequestError {
    RequestError::Unavailable("无法读写本机外观文件，请重试。".into())
}

fn decode(data: &[u8]) -> Result<image::RgbaImage, RequestError> {
    if data.len() > Asset::Wallpaper.limit() || data.is_empty() {
        return Err(invalid_image());
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(EDGE);
    limits.max_image_height = Some(EDGE);
    limits.max_alloc = Some(48 * 1024 * 1024);
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|_| invalid_image())?;
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| invalid_image())?;
    let orientation = decoder.orientation().map_err(|_| invalid_image())?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| invalid_image())?;
    image.apply_orientation(orientation);
    Ok(image.into_rgba8())
}

impl Picture {
    fn from_image(image: image::RgbaImage) -> Self {
        Self {
            width: image.width(),
            height: image.height(),
            pixels: image.into_raw(),
        }
    }
}

pub struct Import {
    kind: Asset,
    bytes: Vec<u8>,
    seed: Option<[u8; 3]>,
}

impl Import {
    pub fn font(data: &[u8], valid: impl FnOnce(&[u8]) -> bool) -> Result<Self, RequestError> {
        if data.len() > FONT_LIMIT
            || !matches!(data.get(..4), Some(b"OTTO" | b"\0\x01\0\0"))
            || !valid(data)
        {
            return Err(RequestError::Unavailable(
                "请选择 24 MiB 以内的有效 TTF 或 OTF 字体。".into(),
            ));
        }
        Ok(Self {
            kind: Asset::Font,
            bytes: data.to_vec(),
            seed: None,
        })
    }

    pub fn wallpaper(data: &[u8]) -> Result<(Self, Picture), RequestError> {
        let image = decode(data)?;
        let stride = image.width().max(image.height()).div_ceil(112).max(1) as usize;
        let samples = image
            .rows()
            .step_by(stride)
            .flat_map(|line| line.step_by(stride))
            .filter_map(|pixel| {
                let [r, g, b, a] = pixel.0;
                (a == 255).then_some([r, g, b])
            });
        let seed = ui_model::design::theme::generated::wallpaper_seed(samples);
        let import = Self {
            kind: Asset::Wallpaper,
            bytes: data.to_vec(),
            seed,
        };
        Ok((import, Picture::from_image(image)))
    }
}

impl Local {
    pub fn font(self) -> Option<Slot> {
        self.font
    }
    pub fn wallpaper(self) -> Option<Slot> {
        self.wallpaper
    }
    pub fn seed(self) -> Option<[u8; 3]> {
        self.wallpaper.and(self.seed)
    }

    pub fn clear_font(&mut self) {
        self.font = None;
    }

    pub fn clear_wallpaper(&mut self) {
        self.wallpaper = None;
        self.seed = None;
    }

    fn install(&mut self, import: &Import) -> Slot {
        let entry = match import.kind {
            Asset::Font => &mut self.font,
            Asset::Wallpaper => {
                self.seed = import.seed;
                &mut self.wallpaper
            }
        };
        let next = Slot::next(*entry);
        *entry = Some(next);
        next
    }

    pub(crate) fn save(
        self,
        previous: Self,
        import: Option<Import>,
        save: impl FnOnce() -> Result<(), RequestError>,
    ) -> Result<(), RequestError> {
        if self == previous && import.is_none() {
            return save();
        }
        let mut expected = previous;
        let staged = if let Some(file) = import {
            let slot = expected.install(&file);
            if expected != self {
                return Err(file_error());
            }
            file.kind
                .save(slot, &file.bytes)
                .map_err(|_| file_error())?;
            Some((file.kind, slot))
        } else {
            if self.font.is_none() {
                expected.clear_font();
            }
            if self.wallpaper.is_none() {
                expected.clear_wallpaper();
            }
            if expected != self {
                return Err(file_error());
            }
            None
        };
        let discard = |kind: Asset, slot| {
            if let Err(error) = kind.remove(slot) {
                log::warn!(
                    "could not remove replaced {kind:?} file: {:?}",
                    error.kind()
                );
            }
        };
        if let Err(error) = save() {
            if let Some((kind, slot)) = staged {
                discard(kind, slot)
            }
            return Err(error);
        }
        for (asset, old, new) in [
            (Asset::Font, previous.font, self.font),
            (Asset::Wallpaper, previous.wallpaper, self.wallpaper),
        ] {
            if let Some(slot) = old
                && Some(slot) != new
            {
                discard(asset, slot);
            }
        }
        Ok(())
    }
}

impl Client {
    pub async fn install_visual(
        &self,
        expected: Preferences,
        import: Import,
    ) -> Result<Preferences, RequestError> {
        let mut next = expected.clone();
        next.visuals.install(&import);
        let next = next.normalized();
        self.save_preferences(expected, next.clone(), Some(import))
            .await?;
        Ok(next)
    }

    pub async fn font_bytes(&self, slot: Slot) -> Result<Vec<u8>, RequestError> {
        self.read(Priority::Background, move |_| {
            Asset::Font.read(slot).map_err(|_| file_error())
        })
        .await
    }

    pub async fn wallpaper(&self, slot: Slot) -> Result<Picture, RequestError> {
        self.read(Priority::Background, move |_| {
            let bytes = Asset::Wallpaper.read(slot).map_err(|_| file_error())?;
            decode(&bytes).map(Picture::from_image)
        })
        .await
    }
}
