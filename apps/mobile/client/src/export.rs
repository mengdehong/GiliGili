use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

use app_core::{
    Application, RequestError,
    accounts::Purpose,
    dynamics::{DetailTarget, Post, plain_text},
};
use cosmic_text::{Attrs, Buffer, Color, FontSystem, Metrics, Shaping, SwashCache, Weight, Wrap};
use image::{ExtendedColorType, ImageEncoder, Pixel, Rgba, RgbaImage, codecs::png::PngEncoder};
use nsh_client::{
    MediaExporter,
    article::{ExportRow, SavedImage},
    rich::{SavedMedia, image_format_meta, media_stem_and_ext},
};
use tempfile::NamedTempFile;

const WIDTH: u32 = 900;
const MAX_HEIGHT: u32 = 16_384;
const MARGIN: u32 = 36;
const PHOTO_GAP: u32 = 10;
const PHOTO_MAX_SINGLE_HEIGHT: u32 = 560;
const PHOTO_GRID_WIDTH: u32 = 256;
const PHOTO_GRID_HEIGHT: u32 = 240;
const MAX_TEXT_BYTES: usize = 128 * 1024;
const MAX_EXPORT_PICTURES: usize = 18;

const BG: Rgba<u8> = Rgba([252, 252, 253, 255]);
const QUOTE_BG: Rgba<u8> = Rgba([243, 245, 248, 255]);
const RULE: Rgba<u8> = Rgba([221, 226, 232, 255]);
const QUOTE_BORDER: Rgba<u8> = Rgba([196, 204, 214, 255]);
const INK: Color = Color::rgb(33, 42, 54);
const MUTED: Color = Color::rgb(82, 93, 109);
const ACCENT: Color = Color::rgb(251, 114, 153);
const TOO_TALL: &str = "内容过长，无法保存为一张 PNG 图片。";

pub struct NativeMediaExporter;

impl MediaExporter for NativeMediaExporter {
    fn save_original_image(
        &self,
        app: &Application,
        url: &str,
    ) -> Result<SavedMedia, RequestError> {
        save_original_image(app, url)
    }

    fn save_live_photo(
        &self,
        app: &Application,
        motion_url: &str,
    ) -> Result<SavedMedia, RequestError> {
        save_live_photo(app, motion_url)
    }

    fn export_dynamic_long_image(
        &self,
        app: &Application,
        post: &Post,
    ) -> Result<SavedImage, RequestError> {
        export_dynamic_long_image(app, post)
    }
}

fn export_directory() -> Result<PathBuf, RequestError> {
    let media = storage::offline::media_root().map_err(RequestError::Unavailable)?;
    let root = media
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or(media);
    Ok(root.join("exports"))
}

fn persist_export(
    directory: &Path,
    stem: &str,
    ext: &str,
    temp: NamedTempFile,
) -> Result<(PathBuf, String), RequestError> {
    let mut path = ui_model::export::unique_path_candidate(directory, stem, ext, 0);
    for index in 1..1000u32 {
        if !path.exists() {
            break;
        }
        path = ui_model::export::unique_path_candidate(directory, stem, ext, index);
    }
    let _: File = temp
        .persist(&path)
        .map_err(|error| RequestError::Unavailable(format!("无法保存媒体文件：{}", error.error)))?;
    let filename = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{stem}.{ext}"));
    Ok((path, filename))
}

pub fn save_original_image_in_dir(
    directory: &Path,
    url: &str,
    bytes: &[u8],
) -> Result<SavedMedia, RequestError> {
    let (ext, mime) = image_format_meta(bytes)?;
    let (stem, _) = media_stem_and_ext(url, "bilibili-image", ext);
    fs::create_dir_all(directory)
        .map_err(|error| RequestError::Unavailable(format!("无法创建导出目录：{error}")))?;
    let mut temp = NamedTempFile::new_in(directory)
        .map_err(|error| RequestError::Unavailable(format!("无法创建临时文件：{error}")))?;
    temp.as_file_mut()
        .write_all(bytes)
        .map_err(|error| RequestError::Unavailable(format!("无法写入原图：{error}")))?;
    let (path, filename) = persist_export(directory, &stem, ext, temp)?;
    Ok(SavedMedia {
        path,
        filename,
        mime: mime.to_owned(),
        is_video: false,
    })
}

pub fn save_original_image(app: &Application, url: &str) -> Result<SavedMedia, RequestError> {
    let bytes = app.catalog().original_cover(url)?;
    let dir = export_directory()?;
    save_original_image_in_dir(&dir, url, &bytes)
}

pub fn save_live_photo_in_dir(
    directory: &Path,
    motion_url: &str,
    write: impl FnOnce(&url::Url, &mut dyn Write) -> Result<(), RequestError>,
) -> Result<SavedMedia, RequestError> {
    let url = app_core::https_url(motion_url)
        .ok_or_else(|| RequestError::Unavailable("无效的实况照片视频链接。".into()))?;
    let (stem, raw_ext) = media_stem_and_ext(url.as_str(), "bilibili-live-photo", "mp4");
    let (ext, mime) = if raw_ext == "mov" {
        ("mov", "video/quicktime")
    } else {
        ("mp4", "video/mp4")
    };
    fs::create_dir_all(directory)
        .map_err(|error| RequestError::Unavailable(format!("无法创建导出目录：{error}")))?;
    let mut temp = NamedTempFile::new_in(directory)
        .map_err(|error| RequestError::Unavailable(format!("无法创建临时文件：{error}")))?;
    write(&url, temp.as_file_mut())?;
    let (path, filename) = persist_export(directory, &stem, ext, temp)?;
    Ok(SavedMedia {
        path,
        filename,
        mime: mime.to_owned(),
        is_video: true,
    })
}

pub fn save_live_photo(app: &Application, motion_url: &str) -> Result<SavedMedia, RequestError> {
    let dir = export_directory()?;
    save_live_photo_in_dir(&dir, motion_url, |url, out| {
        app.catalog().write_live_photo(url, out)
    })
}

struct DrawnText {
    x: u32,
    y: u32,
    buffer: Buffer,
    color: Color,
}

struct QuoteBox {
    x: u32,
    top: u32,
    bottom: u32,
    width: u32,
}

struct Layout<'a> {
    fonts: FontSystem,
    y: u32,
    texts: Vec<DrawnText>,
    rules: Vec<u32>,
    quotes: Vec<QuoteBox>,
    photos: Vec<(&'a RgbaImage, u32, u32, u32, u32)>,
}

impl<'a> Layout<'a> {
    fn advance(&mut self, height: u32) -> Result<(), RequestError> {
        self.y = self.y.saturating_add(height);
        if self.y > MAX_HEIGHT {
            return Err(RequestError::Unavailable(TOO_TALL.into()));
        }
        Ok(())
    }

    fn text(
        &mut self,
        content: &str,
        x: u32,
        right_margin: u32,
        size: f32,
        color: Color,
        weight: Weight,
    ) -> Result<(), RequestError> {
        let trimmed = content.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        if trimmed.len() > MAX_TEXT_BYTES {
            return Err(RequestError::Unavailable(TOO_TALL.into()));
        }
        let available = WIDTH.saturating_sub(right_margin).saturating_sub(x).max(64);
        let y = self.y;
        let line_height = (size * 1.48).ceil();
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(size, line_height));
        buffer.set_wrap(Wrap::WordOrGlyph);
        buffer.set_size(
            Some(available as f32),
            Some((MAX_HEIGHT.saturating_sub(y)) as f32 + line_height),
        );
        buffer.set_text(
            trimmed,
            &Attrs::new().weight(weight),
            Shaping::Advanced,
            None,
        );
        buffer.shape_until_scroll(&mut self.fonts, false);
        let height = buffer
            .layout_runs()
            .last()
            .map_or(line_height.ceil() as u32, |run| {
                (run.line_top + run.line_height).ceil() as u32
            });
        self.advance(height)?;
        self.texts.push(DrawnText {
            x,
            y,
            buffer,
            color,
        });
        Ok(())
    }

    fn photos(
        &mut self,
        photos: &'a [RgbaImage],
        left: u32,
        right_margin: u32,
    ) -> Result<(), RequestError> {
        let max_row_width = WIDTH
            .saturating_sub(right_margin)
            .saturating_sub(left)
            .max(64);
        if photos.len() == 1
            && let Some(photo) = photos.first()
        {
            let (w, h) = photo.dimensions();
            if w > 0 && h > 0 {
                let scale = (f64::from(max_row_width) / f64::from(w))
                    .min(f64::from(PHOTO_MAX_SINGLE_HEIGHT) / f64::from(h))
                    .min(1.0);
                let width = (f64::from(w) * scale).round().max(1.0) as u32;
                let height = (f64::from(h) * scale).round().max(1.0) as u32;
                self.photos.push((photo, left, self.y, width, height));
                self.advance(height)?;
            }
            return Ok(());
        }
        let mut x = left;
        let mut line_height = 0u32;
        for photo in photos {
            let (w, h) = photo.dimensions();
            if w == 0 || h == 0 {
                continue;
            }
            let scale = (f64::from(PHOTO_GRID_WIDTH.min(max_row_width)) / f64::from(w))
                .min(f64::from(PHOTO_GRID_HEIGHT) / f64::from(h))
                .min(1.0);
            let width = (f64::from(w) * scale).round().max(1.0) as u32;
            let height = (f64::from(h) * scale).round().max(1.0) as u32;
            if x > left && x + width > left + max_row_width {
                self.advance(line_height + PHOTO_GAP)?;
                x = left;
                line_height = 0;
            }
            self.photos.push((photo, x, self.y, width, height));
            x += width + PHOTO_GAP;
            line_height = line_height.max(height);
        }
        if line_height > 0 {
            self.advance(line_height)?;
        }
        Ok(())
    }
}

pub fn render_dynamic_png(
    rows: &[ExportRow],
    footer: Option<&str>,
) -> Result<(Vec<u8>, u32, u32), RequestError> {
    let image = render_image(rows, footer)?;
    let (width, height) = image.dimensions();
    let mut bytes = Vec::new();
    write_png(&mut bytes, &image)?;
    Ok((bytes, width, height))
}

fn render_image(rows: &[ExportRow], footer: Option<&str>) -> Result<RgbaImage, RequestError> {
    if rows.is_empty() {
        return Err(RequestError::Unavailable("没有可保存的动态内容。".into()));
    }
    let mut layout = Layout {
        fonts: FontSystem::new(),
        y: MARGIN,
        texts: Vec::new(),
        rules: Vec::new(),
        quotes: Vec::new(),
        photos: Vec::new(),
    };
    for (index, row) in rows.iter().enumerate() {
        if index > 0 {
            layout.advance(16)?;
        }
        let quoted = row.depth > 0;
        let indent = row.depth.min(4) as u32 * 24;
        let quote_x = MARGIN + indent.saturating_sub(8);
        let text_x = if quoted { quote_x + 18 } else { MARGIN };
        let right_margin = if quoted { MARGIN + 14 } else { MARGIN };
        let box_top = layout.y;
        if quoted {
            layout.advance(14)?;
        }
        let author = if row.author.trim().is_empty() {
            "哔哩哔哩动态"
        } else {
            row.author.trim()
        };
        layout.text(author, text_x, right_margin, 24.0, INK, Weight::BOLD)?;
        if !row.timestamp.trim().is_empty() {
            layout.advance(4)?;
            layout.text(
                &row.timestamp,
                text_x,
                right_margin,
                16.0,
                MUTED,
                Weight::NORMAL,
            )?;
        }
        if let Some(topic) = row.topic.as_deref().filter(|t| !t.trim().is_empty()) {
            layout.advance(8)?;
            let label = format!("#{}#", topic.trim().trim_matches('#'));
            layout.text(&label, text_x, right_margin, 17.0, ACCENT, Weight::MEDIUM)?;
        }
        if !row.title.trim().is_empty() {
            layout.advance(10)?;
            layout.text(&row.title, text_x, right_margin, 26.0, INK, Weight::BOLD)?;
        }
        if !row.message.trim().is_empty() {
            layout.advance(10)?;
            layout.text(
                &row.message,
                text_x,
                right_margin,
                21.0,
                INK,
                Weight::NORMAL,
            )?;
        }
        if let Some(media) = row.media_label.as_deref().filter(|m| !m.trim().is_empty()) {
            layout.advance(10)?;
            layout.text(media, text_x, right_margin, 18.0, MUTED, Weight::MEDIUM)?;
        }
        if !row.images.is_empty() {
            layout.advance(12)?;
            layout.photos(&row.images, text_x, right_margin)?;
        }
        if quoted {
            layout.advance(14)?;
            layout.quotes.push(QuoteBox {
                x: quote_x,
                top: box_top,
                bottom: layout.y,
                width: WIDTH.saturating_sub(MARGIN).saturating_sub(quote_x),
            });
        }
    }
    if let Some(footer) = footer.filter(|f| !f.trim().is_empty()) {
        layout.advance(20)?;
        layout.rules.push(layout.y);
        layout.advance(16)?;
        layout.text(footer, MARGIN, MARGIN, 15.0, MUTED, Weight::NORMAL)?;
    }
    layout.advance(MARGIN)?;

    let mut image = RgbaImage::from_pixel(WIDTH, layout.y, BG);
    for quote in layout.quotes {
        let right = (quote.x + quote.width).min(image.width());
        let bottom = quote.bottom.min(image.height());
        for y in quote.top..bottom {
            for x in quote.x..right {
                let pixel = if x < quote.x + 4 {
                    QUOTE_BORDER
                } else {
                    QUOTE_BG
                };
                image.put_pixel(x, y, pixel);
            }
        }
    }
    for y in layout.rules {
        if y < image.height() {
            for x in MARGIN..WIDTH.saturating_sub(MARGIN) {
                image.put_pixel(x, y, RULE);
            }
        }
    }
    let mut cache = SwashCache::new();
    for mut drawn in layout.texts {
        drawn.buffer.draw(
            &mut layout.fonts,
            &mut cache,
            drawn.color,
            |x, y, width, height, color| {
                let pixel = Rgba([color.r(), color.g(), color.b(), color.a()]);
                let left = (drawn.x as i32 + x).max(0) as u32;
                let top = (drawn.y as i32 + y).max(0) as u32;
                let right = (drawn.x as i32 + x + width as i32).max(0) as u32;
                let bottom = (drawn.y as i32 + y + height as i32).max(0) as u32;
                for row in top..bottom.min(image.height()) {
                    for col in left..right.min(image.width()) {
                        image.get_pixel_mut(col, row).blend(&pixel);
                    }
                }
            },
        );
    }
    for (photo, x, y, width, height) in layout.photos {
        if photo.dimensions() == (width, height) {
            image::imageops::overlay(&mut image, photo, i64::from(x), i64::from(y));
        } else {
            let scaled = image::imageops::thumbnail(photo, width, height);
            image::imageops::overlay(&mut image, &scaled, i64::from(x), i64::from(y));
        }
    }
    Ok(image)
}

fn write_png(writer: impl Write, image: &RgbaImage) -> Result<(), RequestError> {
    PngEncoder::new(writer)
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            ExtendedColorType::Rgba8,
        )
        .map_err(|error| RequestError::Unavailable(format!("无法编码 PNG 图片：{error}")))
}

pub fn save_png_in_dir(
    directory: &Path,
    filename: &str,
    bytes: &[u8],
) -> Result<(PathBuf, String), RequestError> {
    fs::create_dir_all(directory)
        .map_err(|error| RequestError::Unavailable(format!("无法创建导出目录：{error}")))?;
    let stem = filename
        .strip_suffix(".png")
        .or_else(|| filename.strip_suffix(".PNG"))
        .unwrap_or(filename);
    let mut path = ui_model::export::unique_path_candidate(directory, stem, "png", 0);
    for index in 1..1000u32 {
        if !path.exists() {
            break;
        }
        path = ui_model::export::unique_path_candidate(directory, stem, "png", index);
    }
    let mut temp = NamedTempFile::new_in(directory)
        .map_err(|error| RequestError::Unavailable(format!("无法创建临时图片文件：{error}")))?;
    temp.as_file_mut()
        .write_all(bytes)
        .map_err(|error| RequestError::Unavailable(format!("无法写入 PNG 图片：{error}")))?;
    let _: File = temp.persist(&path).map_err(|error| {
        RequestError::Unavailable(format!("无法保存 PNG 图片：{}", error.error))
    })?;
    let actual_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(filename)
        .to_owned();
    Ok((path, actual_name))
}

fn post_row(post: &Post, depth: usize, images: Vec<RgbaImage>) -> ExportRow {
    let mut timestamp = post.published.trim().to_owned();
    if let Some(action) = post
        .published_action
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        if !timestamp.is_empty() {
            timestamp.push_str(" · ");
        }
        timestamp.push_str(action.trim());
    }
    let mut message = plain_text(post);
    if let Some(caption) = post.caption.as_deref().filter(|s| !s.trim().is_empty())
        && !message.contains(caption)
    {
        if !message.is_empty() {
            message.push('\n');
        }
        message.push_str(caption);
    }
    ExportRow {
        author: post
            .author
            .as_ref()
            .map(|a| a.name.clone())
            .unwrap_or_default(),
        timestamp,
        title: post.title.clone(),
        topic: post.topic.as_ref().map(|t| t.name.clone()),
        message,
        media_label: post
            .media
            .as_ref()
            .map(|m| m.label.trim().to_owned())
            .filter(|s| !s.is_empty()),
        depth,
        images,
    }
}

pub fn export_dynamic_long_image(
    app: &Application,
    post: &Post,
) -> Result<SavedImage, RequestError> {
    let account = app.playback_account_for(Purpose::Main)?;
    let cookie = account.cookie.as_ref();
    let mut current = post.clone();
    let mut rows = Vec::new();
    let mut node = Some(&mut current);
    while let Some(row) = node {
        if rows.len() >= 3 {
            break;
        }
        if row.full_text_in_opus
            && let Ok(detail) = app
                .dynamic_feed()
                .dynamic_detail(DetailTarget::Dynamic(row.id), cookie)
            && !detail.full_text_in_opus
        {
            *row = Post {
                original: row.original.take(),
                ..detail
            };
        }
        let mut images = Vec::new();
        for picture in row.pictures.iter().take(MAX_EXPORT_PICTURES) {
            match app.catalog().original_cover(&picture.url) {
                Ok(bytes) => match image::load_from_memory(&bytes) {
                    Ok(decoded) => images.push(decoded.thumbnail(800, 500).into_rgba8()),
                    Err(error) => log::warn!("dynamic export decode failed: {error}"),
                },
                Err(error) => {
                    log::warn!("dynamic export image fetch failed: {}", error.diagnostic())
                }
            }
        }
        rows.push(post_row(row, rows.len(), images));
        node = row.original.as_deref_mut();
    }
    let footer = post.id.url().to_string();
    let (bytes, width, height) = render_dynamic_png(&rows, Some(&footer))?;
    let author = post.author.as_ref().map_or("", |a| a.name.as_str());
    let filename = ui_model::export::dynamic_filename(author, &post.id.0.to_string());
    let dir = export_directory()?;
    let (path, actual_name) = save_png_in_dir(&dir, &filename, &bytes)?;
    Ok(SavedImage {
        path,
        filename: actual_name,
        width,
        height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_valid_png_with_repost_images_and_unique_save_names() {
        let img = RgbaImage::from_pixel(120, 80, Rgba([251, 114, 153, 255]));
        let rows = vec![
            ExportRow {
                author: "测试UP主".into(),
                timestamp: "2026-12-26 18:00".into(),
                title: "今日动态".into(),
                topic: Some("数码评测".into()),
                message: "这是一条包含中文和 English 的动态正文。".into(),
                media_label: None,
                depth: 0,
                images: vec![img.clone()],
            },
            ExportRow {
                author: "原动态作者".into(),
                timestamp: "昨天".into(),
                title: String::new(),
                topic: None,
                message: "被引用的原动态内容".into(),
                media_label: Some("相关视频标题".into()),
                depth: 1,
                images: vec![img.clone(), img],
            },
        ];
        let (bytes, width, height) =
            render_dynamic_png(&rows, Some("https://www.bilibili.com/opus/42")).unwrap();
        assert_eq!(width, WIDTH);
        assert!(height > 200);
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        let decoded = image::load_from_memory(&bytes).unwrap();
        assert_eq!(decoded.width(), width);
        assert_eq!(decoded.height(), height);

        let dir = tempfile::tempdir().unwrap();
        let name = ui_model::export::dynamic_filename("测试UP主", "42");
        assert_eq!(name, "测试UP主_动态.png");
        let (first, first_name) = save_png_in_dir(dir.path(), &name, &bytes).unwrap();
        let (second, second_name) = save_png_in_dir(dir.path(), &name, &bytes).unwrap();
        assert_eq!(first_name, "测试UP主_动态.png");
        assert_eq!(second_name, "测试UP主_动态_2.png");
        assert!(first.exists() && second.exists());
        assert_ne!(first, second);
    }

    #[test]
    fn rejects_empty_export_rows_and_oversized_text() {
        assert!(render_dynamic_png(&[], None).is_err());
        let huge = ExportRow {
            author: "作者".into(),
            timestamp: String::new(),
            title: String::new(),
            topic: None,
            message: "字".repeat(MAX_TEXT_BYTES + 1),
            media_label: None,
            depth: 0,
            images: Vec::new(),
        };
        assert!(render_dynamic_png(&[huge], None).is_err());
    }

    #[test]
    fn saves_original_images_and_live_photos_with_unique_names() {
        let dir = tempfile::tempdir().unwrap();
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let first = save_original_image_in_dir(
            dir.path(),
            "https://i0.hdslb.com/bfs/new_dyn/photo.png@320w.webp",
            &png,
        )
        .unwrap();
        let second = save_original_image_in_dir(
            dir.path(),
            "https://i0.hdslb.com/bfs/new_dyn/photo.png",
            &png,
        )
        .unwrap();
        assert_eq!(first.filename, "photo.png");
        assert_eq!(second.filename, "photo_2.png");
        assert!(!first.is_video && first.mime == "image/png");
        assert!(first.path.exists() && second.path.exists());

        let live = save_live_photo_in_dir(
            dir.path(),
            "https://i0.hdslb.com/bfs/new_dyn/motion.mp4",
            |url, out| {
                assert_eq!(url.as_str(), "https://i0.hdslb.com/bfs/new_dyn/motion.mp4");
                out.write_all(b"ftypmp42").unwrap();
                Ok(())
            },
        )
        .unwrap();
        assert!(live.is_video && live.mime == "video/mp4" && live.filename == "motion.mp4");
        assert!(live.path.exists());
        assert!(
            save_live_photo_in_dir(dir.path(), "http://bad.example/a.mp4", |_, _| Ok(())).is_err()
        );
    }
}
