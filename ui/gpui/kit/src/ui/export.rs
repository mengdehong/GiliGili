use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

use cosmic_text::{Attrs, Buffer, Color, FontSystem, Metrics, Shaping, SwashCache, Weight, Wrap};
use image::{ExtendedColorType, ImageEncoder, Pixel, Rgba, RgbaImage, codecs::png::PngEncoder};
use tempfile::NamedTempFile;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportKind {
    Screenshot,
    Cover,
    Card,
    Gallery,
    Subtitle,
}

pub fn default_directory(kind: ExportKind) -> Result<PathBuf, String> {
    let base = match kind {
        ExportKind::Subtitle => dirs::download_dir()
            .or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
            .ok_or("找不到下载目录。")?,
        _ => dirs::picture_dir()
            .or_else(|| dirs::home_dir().map(|home| home.join("Pictures")))
            .ok_or("找不到图片目录。")?,
    };
    Ok(base.join("GiliGili"))
}

pub fn screenshot_directory(custom: Option<&Path>) -> Result<PathBuf, String> {
    match custom {
        Some(path) if !path.as_os_str().is_empty() => Ok(path.to_path_buf()),
        _ => default_directory(ExportKind::Screenshot),
    }
}

pub fn prepare_directory(path: &Path) -> Result<PathBuf, String> {
    if path.exists() && !path.is_dir() {
        return Err("所选路径不是文件夹。".into());
    }
    fs::create_dir_all(path).map_err(|error| error.to_string())?;
    Ok(path.to_path_buf())
}

pub fn display_path(path: &Path) -> String {
    abbreviate_home(path, dirs::home_dir().as_deref())
}

fn abbreviate_home(path: &Path, home: Option<&Path>) -> String {
    let Some(home) = home else {
        return path.display().to_string();
    };
    if path == home {
        return "~".to_owned();
    }
    match path.strip_prefix(home) {
        Ok(relative) => format!("~{}{}", std::path::MAIN_SEPARATOR, relative.display()),
        Err(_) => path.display().to_string(),
    }
}

pub fn prompt_directory(kind: ExportKind) -> PathBuf {
    if let Ok(root) = default_directory(kind) {
        let directory = root.join(ui_core::export::format_month_folder(ui_core::export::now()));
        if fs::create_dir_all(&directory).is_ok() {
            return directory;
        }
    }
    match kind {
        ExportKind::Subtitle => dirs::download_dir(),
        _ => dirs::picture_dir(),
    }
    .or_else(dirs::home_dir)
    .unwrap_or_else(std::env::temp_dir)
}

pub struct ExportRow {
    pub author: String,
    pub message: String,
    pub timestamp: String,
    pub depth: usize,
    pub images: Vec<RgbaImage>,
}

const WIDTH: u32 = 900;
const MAX_HEIGHT: u32 = 16_384;
pub const MAX_PHOTO_PIXELS: u32 = WIDTH * MAX_HEIGHT;
pub const PHOTO_WIDTH: u32 = 256;
pub const PHOTO_HEIGHT: u32 = 240;
const MARGIN: u32 = 36;
const INK: Color = Color::rgb(33, 42, 54);
const MUTED: Color = Color::rgb(82, 93, 109);
pub const TOO_TALL: &str = "内容过长，无法保存为一张 PNG 图片。";

struct ExportText {
    x: u32,
    y: u32,
    buffer: Buffer,
    color: Color,
}

struct ExportLayout<'a> {
    fonts: FontSystem,
    y: u32,
    text: Vec<ExportText>,
    rules: Vec<u32>,
    photos: Vec<(&'a RgbaImage, u32, u32, u32, u32)>,
}

impl<'a> ExportLayout<'a> {
    fn advance(&mut self, height: u32) -> Result<(), String> {
        self.y += height;
        if self.y > MAX_HEIGHT {
            return Err(TOO_TALL.into());
        }
        Ok(())
    }

    fn text(
        &mut self,
        text: &str,
        x: u32,
        size: f32,
        color: Color,
        weight: Weight,
    ) -> Result<(), String> {
        if text.trim().is_empty() {
            return Ok(());
        }
        if text.len() > 128 * 1024 {
            return Err(TOO_TALL.into());
        }
        let y = self.y;
        let line_height = (size * 1.45).ceil();
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(size, line_height));
        buffer.set_wrap(Wrap::WordOrGlyph);
        buffer.set_size(Some((WIDTH - MARGIN - x) as f32), Some((MAX_HEIGHT - y) as f32 + line_height));
        buffer.set_text(text, &Attrs::new().weight(weight), Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts, false);
        let height = buffer
            .layout_runs()
            .last()
            .map_or(0, |run| (run.line_top + run.line_height).ceil() as u32);
        self.advance(height)?;
        self.text.push(ExportText { x, y, buffer, color });
        Ok(())
    }

    fn photos(&mut self, photos: &'a [RgbaImage], left: u32) -> Result<(), String> {
        let mut x = left;
        let mut line_height = 0;
        for photo in photos {
            let (width, height) = photo.dimensions();
            if width == 0 || height == 0 {
                continue;
            }
            let scale = (f64::from(PHOTO_WIDTH) / f64::from(width))
                .min(f64::from(PHOTO_HEIGHT) / f64::from(height))
                .min(1.0);
            let width = (f64::from(width) * scale).round().max(1.0) as u32;
            let height = (f64::from(height) * scale).round().max(1.0) as u32;
            if x + width > WIDTH - MARGIN {
                self.advance(line_height + 10)?;
                x = left;
                line_height = 0;
            }
            self.photos.push((photo, x, self.y, width, height));
            x += width + 10;
            line_height = line_height.max(height);
        }
        self.advance(line_height)
    }
}

pub fn save_png(
    path: &Path,
    title: &str,
    rows: &[ExportRow],
    footer: Option<&str>,
) -> Result<(), String> {
    let image = render_image(title, rows, footer)?;
    persist_png(path, |file| write_png(file, &image))
}

pub fn png_bytes(title: &str, rows: &[ExportRow], footer: Option<&str>) -> Result<Vec<u8>, String> {
    let image = render_image(title, rows, footer)?;
    let mut bytes = Vec::new();
    write_png(&mut bytes, &image)?;
    Ok(bytes)
}

pub fn save_png_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    persist_png(path, |file| {
        file.write_all(bytes)
            .map_err(|error| format!("无法写入 PNG 图片：{error}"))
    })
}

fn render_image(title: &str, rows: &[ExportRow], footer: Option<&str>) -> Result<RgbaImage, String> {
    if rows.is_empty() {
        return Err("没有可保存的内容。".into());
    }
    let mut layout = ExportLayout {
        fonts: FontSystem::new(),
        y: MARGIN,
        text: Vec::new(),
        rules: Vec::new(),
        photos: Vec::new(),
    };
    layout.text(title, MARGIN, 30.0, INK, Weight::BOLD)?;
    for row in rows {
        layout.advance(18)?;
        layout.rules.push(layout.y);
        layout.advance(18)?;
        let x = MARGIN + row.depth.min(8) as u32 * 26;
        layout.text(&row.author, x, 23.0, INK, Weight::BOLD)?;
        layout.text(&row.timestamp, x, 16.0, MUTED, Weight::NORMAL)?;
        layout.advance(4)?;
        layout.text(&row.message, x, 22.0, INK, Weight::NORMAL)?;
        if !row.images.is_empty() {
            layout.advance(8)?;
            layout.photos(&row.images, x)?;
        }
    }
    if let Some(footer) = footer.filter(|footer| !footer.trim().is_empty()) {
        layout.advance(20)?;
        layout.rules.push(layout.y);
        layout.advance(18)?;
        layout.text(footer, MARGIN, 16.0, MUTED, Weight::NORMAL)?;
    }
    layout.advance(MARGIN)?;

    let mut image = RgbaImage::from_pixel(WIDTH, layout.y, Rgba([252, 252, 253, 255]));
    for y in layout.rules {
        for x in MARGIN..WIDTH - MARGIN {
            image.put_pixel(x, y, Rgba([221, 226, 232, 255]));
        }
    }
    let mut cache = SwashCache::new();
    for mut text in layout.text {
        text.buffer
            .draw(&mut layout.fonts, &mut cache, text.color, |x, y, width, height, color| {
                let pixel = Rgba([color.r(), color.g(), color.b(), color.a()]);
                let left = (text.x as i32 + x).max(0) as u32;
                let top = (text.y as i32 + y).max(0) as u32;
                let right = (text.x as i32 + x + width as i32).max(0) as u32;
                let bottom = (text.y as i32 + y + height as i32).max(0) as u32;
                for row in top..bottom.min(image.height()) {
                    for column in left..right.min(image.width()) {
                        image.get_pixel_mut(column, row).blend(&pixel);
                    }
                }
            });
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

fn write_png(writer: impl Write, image: &RgbaImage) -> Result<(), String> {
    PngEncoder::new(writer)
        .write_image(image.as_raw(), image.width(), image.height(), ExtendedColorType::Rgba8)
        .map_err(|error| format!("无法编码 PNG 图片：{error}"))
}

fn persist_png(path: &Path, write: impl FnOnce(&mut File) -> Result<(), String>) -> Result<(), String> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary =
        NamedTempFile::new_in(directory).map_err(|error| format!("无法创建图片文件：{error}"))?;
    write(temporary.as_file_mut())?;
    temporary
        .persist(path)
        .map_err(|error| format!("无法保存 PNG 图片：{}", error.error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abbreviate_home_shortens_paths_inside_home_and_keeps_external_paths() {
        let home = Path::new("/Users/tester");
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(abbreviate_home(home, Some(home)), "~");
        assert_eq!(
            abbreviate_home(Path::new("/Users/tester/Pictures/GiliGili/2026-12/a.png"), Some(home)),
            format!("~{sep}Pictures/GiliGili/2026-12/a.png")
        );
        assert_eq!(
            abbreviate_home(Path::new("/Volumes/Drive/Shots/a.png"), Some(home)),
            "/Volumes/Drive/Shots/a.png"
        );
        assert_eq!(
            abbreviate_home(Path::new("/Users/tester/Pictures/a.png"), None),
            "/Users/tester/Pictures/a.png"
        );
    }
}
