#[cfg(not(target_arch = "wasm32"))]
use std::io;
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

use cosmic_text::{Attrs, Buffer, Color, FontSystem, Metrics, Shaping, SwashCache, Weight, Wrap};
use gpui_kit::{
    App, AsyncWindowContext, Window,
    assets::IconName,
    component::{WindowExt, notification::Notification},
};
use image::{ExtendedColorType, ImageEncoder, Pixel, Rgba, RgbaImage, codecs::png::PngEncoder};
#[cfg(not(target_arch = "wasm32"))]
use tempfile::NamedTempFile;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportKind {
    Screenshot,
    Cover,
    Png,
    Gallery,
    Subtitle,
}

pub fn default_directory(kind: ExportKind) -> Result<PathBuf, String> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = kind;
        Err("Web 端不支持访问本地目录。".into())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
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
    #[cfg(target_arch = "wasm32")]
    {
        abbreviate_home(path, None)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        abbreviate_home(path, dirs::home_dir().as_deref())
    }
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

struct SavedFile;

pub fn notify_saved(label: &'static str, path: &Path, window: &mut Window, cx: &mut App) {
    let message = format!("{label}已保存到 {}", display_path(path));
    let directory = path.parent().map(Path::to_path_buf);
    let mut notice = Notification::success(message).id1::<SavedFile>(label);
    if let Some(directory) = directory {
        notice = notice.action(move |_, _, _| {
            let directory = directory.clone();
            super::page::icon_button("open-saved-dir", IconName::FolderOpen, "打开所在文件夹")
                .on_click(move |_, _, cx| cx.open_with_system(&directory))
        });
    }
    window.push_notification(notice.autohide(true), cx);
}

#[cfg(not(target_arch = "wasm32"))]
fn monthly_directory(kind: ExportKind) -> Result<PathBuf, String> {
    let directory =
        default_directory(kind)?.join(ui_core::export::format_month_folder(ui_core::export::now()));
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    Ok(directory)
}

fn prompt_directory(kind: ExportKind) -> PathBuf {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = kind;
        PathBuf::new()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        if let Ok(directory) = monthly_directory(kind) {
            return directory;
        }
        match kind {
            ExportKind::Subtitle => dirs::download_dir(),
            _ => dirs::picture_dir(),
        }
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir)
    }
}

pub async fn prompt_path(
    kind: ExportKind,
    name: &str,
    cx: &mut AsyncWindowContext,
) -> Result<Option<PathBuf>, String> {
    let directory = cx
        .background_executor()
        .spawn(async move { prompt_directory(kind) })
        .await;
    let prompt = cx
        .update(|_, cx| cx.prompt_for_new_path(&directory, Some(name)))
        .map_err(|error| error.to_string())?;
    prompt
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("无法打开保存对话框。{error}"))
}

pub async fn save_file(
    kind: ExportKind,
    name: String,
    prompt: bool,
    cx: &mut AsyncWindowContext,
    write: impl FnOnce(&mut File) -> Result<(), String> + Send + 'static,
) -> Result<Option<PathBuf>, String> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (kind, name, prompt, cx, write);
        Err("Web 端暂不支持写入本地文件。".into())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        if !prompt {
            return cx
                .background_executor()
                .spawn(async move { save_unique(&monthly_directory(kind)?, &name, write).map(Some) })
                .await;
        }
        let Some(mut path) = prompt_path(kind, &name, cx).await? else {
            return Ok(None);
        };
        let append_png = kind == ExportKind::Png && path.extension().is_none();
        if kind == ExportKind::Png {
            if append_png {
                path.set_extension("png");
            }
            if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("png")) {
                return Err("文件名需以 .png 结尾。".into());
            }
        }
        cx.background_executor()
            .spawn(async move {
                let directory = path.parent().ok_or("保存目录无效")?;
                let mut temp = NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
                write(temp.as_file_mut())?;
                if append_png {
                    temp.persist_noclobber(&path)
                } else {
                    temp.persist(&path)
                }
                .map_err(|error| error.to_string())?;
                Ok(Some(path))
            })
            .await
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn save_unique(
    directory: &Path,
    name: &str,
    write: impl FnOnce(&mut File) -> Result<(), String>,
) -> Result<PathBuf, String> {
    let _ = (directory, name, write);
    Err("Web 端暂不支持写入本地文件。".into())
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn save_unique(
    directory: &Path,
    name: &str,
    write: impl FnOnce(&mut File) -> Result<(), String>,
) -> Result<PathBuf, String> {
    if Path::new(name).file_name() != Some(name.as_ref()) {
        return Err("保存文件名无效。".into());
    }
    let mut temp = NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
    write(temp.as_file_mut())?;
    let mut path = directory.join(name);
    let mut suffix = 2;
    loop {
        match temp.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                temp = error.file;
                path = numbered_name(directory, name, suffix);
                suffix += 1;
            }
            Err(error) => return Err(error.to_string()),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn numbered_name(directory: &Path, name: &str, suffix: usize) -> PathBuf {
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return directory.join(format!("{name}-{suffix}"));
    };
    directory.join(format!("{stem}-{suffix}.{extension}"))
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

pub fn write_card_png(
    file: &mut File,
    title: &str,
    rows: &[ExportRow],
    footer: Option<&str>,
) -> Result<(), String> {
    let image = render_image(title, rows, footer)?;
    write_png(file, &image)
}

pub fn png_bytes(title: &str, rows: &[ExportRow], footer: Option<&str>) -> Result<Vec<u8>, String> {
    let image = render_image(title, rows, footer)?;
    let mut bytes = Vec::new();
    write_png(&mut bytes, &image)?;
    Ok(bytes)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_saves_never_replace_an_existing_cover() {
        let root = tempfile::tempdir().unwrap();
        let name = "BV1B7411m7LV-cover.jpg";
        for (suffix, bytes) in [("", "first"), ("-2", "second"), ("-3", "third")] {
            let actual = save_unique(root.path(), name, |file| {
                file.write_all(bytes.as_bytes()).map_err(|e| e.to_string())
            })
            .unwrap();
            assert_eq!(actual, root.path().join(format!("BV1B7411m7LV-cover{suffix}.jpg")));
            assert_eq!(std::fs::read_to_string(actual).unwrap(), bytes);
        }
        assert_eq!(std::fs::read_to_string(root.path().join(name)).unwrap(), "first");
    }

    #[test]
    fn failed_download_leaves_no_partial_image_or_temporary_file() {
        let root = tempfile::tempdir().unwrap();
        let result = save_unique(root.path(), "image.jpg", |file| {
            file.write_all(b"partial").unwrap();
            Err("下载失败".into())
        });
        assert_eq!(result, Err("下载失败".into()));
        assert_eq!(root.path().read_dir().unwrap().count(), 0);
    }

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
