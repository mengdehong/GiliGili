#[cfg(not(target_arch = "wasm32"))]
use std::{io::Write, sync::Arc};
use std::path::{Path, PathBuf};

#[cfg(not(target_arch = "wasm32"))]
use gpui_kit::ImageFormat;
use gpui_kit::{ClipboardEntry, ClipboardItem, Image};
#[cfg(not(target_arch = "wasm32"))]
use tempfile::NamedTempFile;
#[cfg(not(target_arch = "wasm32"))]
use url::Url;

pub enum PictureInput {
    File(PathBuf),
    Image(Image),
}

impl PictureInput {
    pub fn from_clipboard(item: &ClipboardItem) -> Option<Vec<Self>> {
        let mut pictures = Vec::new();
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => pictures.push(Self::Image(image.clone())),
                ClipboardEntry::ExternalPaths(paths) => {
                    pictures.extend(paths.paths().iter().cloned().map(Self::File));
                }
                ClipboardEntry::String(_) => {}
            }
        }
        if pictures.is_empty() {
            pictures.extend(clipboard_image_paths(&item.text()?)?.into_iter().map(Self::File));
        }
        Some(pictures)
    }

    pub fn prepare(self) -> Result<PictureSource, String> {
        match self {
            Self::File(path) if supported_picture(&path) && path.is_file() => {
                Ok(PictureSource::File(path))
            }
            Self::File(_) => Err("请选择 PNG、JPEG 或 WebP 图片文件。".into()),
            Self::Image(image) => PictureSource::from_clipboard(image),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
type TempClipboardFile = Arc<NamedTempFile>;
#[cfg(target_arch = "wasm32")]
type TempClipboardFile = PathBuf;

#[derive(Clone)]
pub enum PictureSource {
    File(PathBuf),
    Clipboard(TempClipboardFile),
}

impl PictureSource {
    pub fn path(&self) -> &Path {
        match self {
            Self::File(path) => path,
            #[cfg(not(target_arch = "wasm32"))]
            Self::Clipboard(file) => file.path(),
            #[cfg(target_arch = "wasm32")]
            Self::Clipboard(path) => path.as_path(),
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn from_clipboard(_image: Image) -> Result<Self, String> {
        Err("Web 端暂不支持剪贴板临时图片文件。".into())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn from_clipboard(image: Image) -> Result<Self, String> {
        let format = image::guess_format(&image.bytes).map_err(|_| "无法读取剪贴板图片。".to_owned())?;
        let (format, bytes) = match format {
            image::ImageFormat::Png => (ImageFormat::Png, image.bytes),
            image::ImageFormat::Jpeg => (ImageFormat::Jpeg, image.bytes),
            image::ImageFormat::WebP => (ImageFormat::Webp, image.bytes),
            _ => {
                let decoded = ui_core::export::decode_bounded_local_image(&image.bytes)
                    .map_err(|error| format!("无法读取剪贴板图片。{error}"))?;
                let output = crate::ui::encode_png(&decoded)
                    .map_err(|error| format!("无法转换剪贴板图片。{error}"))?;
                (ImageFormat::Png, output)
            }
        };
        let save_error = |error| format!("无法保存剪贴板图片。{error}");
        let mut file = tempfile::Builder::new()
            .suffix(&format!(".{}", format.extension()))
            .tempfile()
            .map_err(save_error)?;
        file.write_all(&bytes).map_err(save_error)?;
        Ok(Self::Clipboard(Arc::new(file)))
    }
}

impl PartialEq for PictureSource {
    fn eq(&self, other: &Self) -> bool {
        self.path() == other.path()
    }
}

#[cfg(target_arch = "wasm32")]
fn clipboard_image_paths(_text: &str) -> Option<Vec<PathBuf>> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn clipboard_image_paths(text: &str) -> Option<Vec<PathBuf>> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty()).peekable();
    if matches!(lines.peek(), Some(&"copy" | &"cut")) {
        lines.next();
    }
    let paths = lines
        .map(|line| {
            let path = Url::parse(line)
                .ok()
                .and_then(|url| url.to_file_path().ok())
                .unwrap_or_else(|| PathBuf::from(line));
            (path.is_absolute() && supported_picture(&path) && path.is_file()).then_some(path)
        })
        .collect::<Option<Vec<_>>>()?;
    (!paths.is_empty()).then_some(paths)
}

pub fn supported_picture(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(extension.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp")
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{ClipboardString, ExternalPaths};
    use std::io::Cursor;

    #[test]
    fn ordinary_text_and_web_links_use_the_text_editor() {
        for text in [
            "普通评论",
            "https://example.com/pic.png",
            "copy\n说明文字",
            "relative.jpg",
        ] {
            assert!(PictureInput::from_clipboard(&ClipboardItem::new_string(text.into())).is_none());
        }
    }

    #[test]
    fn copied_files_take_precedence_over_their_text_representation() {
        let file = tempfile::Builder::new().suffix(".JPEG").tempfile().unwrap();
        let path = file.path().to_owned();
        let url = Url::from_file_path(&path).unwrap();
        let copied = ClipboardItem {
            entries: vec![
                ClipboardEntry::ExternalPaths(ExternalPaths(vec![path.clone()].into())),
                ClipboardEntry::String(ClipboardString::new(url.to_string())),
            ],
        };
        let uri_list = ClipboardItem::new_string(format!("copy\n{url}\n"));
        for item in [copied, uri_list] {
            let inputs = PictureInput::from_clipboard(&item).unwrap();
            assert!(matches!(inputs.as_slice(), [PictureInput::File(file)] if file == &path));
        }
        let mixed = ClipboardItem::new_string(format!("参考图\n{url}"));
        assert!(PictureInput::from_clipboard(&mixed).is_none());
    }

    #[test]
    fn clipboard_images_survive_submission_and_are_released_afterwards() {
        for (input, format, extension) in [
            (ImageFormat::Png, image::ImageFormat::Png, "png"),
            (ImageFormat::Jpeg, image::ImageFormat::Jpeg, "jpg"),
            (ImageFormat::Webp, image::ImageFormat::WebP, "webp"),
            (ImageFormat::Bmp, image::ImageFormat::Bmp, "png"),
            (ImageFormat::Tiff, image::ImageFormat::Tiff, "png"),
        ] {
            let mut bytes = Cursor::new(Vec::new());
            image::DynamicImage::new_rgb8(2, 3)
                .write_to(&mut bytes, format)
                .unwrap();
            let image = Image::from_bytes(input, bytes.into_inner());
            let draft = PictureInput::Image(image).prepare().unwrap();
            let submission = draft.clone();
            let path = draft.path().to_owned();
            drop(draft);
            assert_eq!(path.extension().unwrap(), extension);
            let decoded = image::load_from_memory(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (2, 3));
            drop(submission);
            assert!(!path.exists());
        }
    }

    #[test]
    fn clipboard_images_reject_disallowed_formats_and_oversized_headers() {
        let ico_header = vec![0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x10, 0x10];
        let exr_header = vec![0x76, 0x2f, 0x31, 0x01, 0x02, 0x00, 0x00, 0x00];
        for bytes in [ico_header, exr_header] {
            let image = Image::from_bytes(ImageFormat::Ico, bytes);
            assert!(PictureInput::Image(image).prepare().is_err());
        }
    }
}
