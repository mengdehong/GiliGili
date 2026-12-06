use std::{
    fs::{self, File},
    io::{Cursor, ErrorKind, Write},
    path::{Path, PathBuf},
};

use app_core::backup::{CustomFont, FontFile};
use cosmic_text::fontdb::Database;
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

use super::{read_bounded, write_private};

const MAX_FONT_BYTES: usize = 48 * 1024 * 1024;
pub(super) const MAX_RECORD_BYTES: usize = MAX_FONT_BYTES + 4096;
pub(crate) const FILENAME: &str = "custom-font";
const RECORD_ERROR: &str = "自定义字体文件记录有误。";

fn font_path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILENAME)
}

pub(super) fn load_record(data_dir: &Path) -> Result<Option<Vec<u8>>, String> {
    match File::open(font_path(data_dir)) {
        Ok(file) => read_bounded(file, MAX_RECORD_BYTES).map(Some),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err("无法打开自定义字体。".to_owned()),
    }
}

fn inspect_font(bytes: &[u8]) -> Result<String, String> {
    super::check_size(bytes.len(), MAX_FONT_BYTES)?;
    let mut fonts = Database::new();
    fonts.load_font_data(bytes.to_vec());
    fonts
        .faces()
        .flat_map(|face| &face.families)
        .find(|(name, _)| !name.is_empty())
        .map(|(name, _)| name.clone())
        .ok_or_else(|| "无法识别字体。请选择有效的 TTF、OTF 或 TTC 文件。".to_owned())
}

pub(super) fn decode_record(record: Vec<u8>) -> Result<CustomFont, String> {
    let (name, bytes) = if record.starts_with(b"PK\x03\x04") {
        let mut zip = ZipArchive::new(Cursor::new(record)).map_err(|_| RECORD_ERROR)?;
        if zip.len() != 1 {
            return Err(RECORD_ERROR.into());
        }
        let name = std::str::from_utf8(zip.comment())
            .ok()
            .filter(|name| !name.is_empty() && !name.chars().any(char::is_control))
            .ok_or(RECORD_ERROR)?
            .to_owned();
        let file = zip.by_name(FILENAME).map_err(|_| RECORD_ERROR)?;
        (name, read_bounded(file, MAX_FONT_BYTES)?)
    } else {
        (FILENAME.to_owned(), record)
    };
    let family = inspect_font(&bytes)?;
    Ok(CustomFont {
        file: FontFile::new(name, &bytes),
        bytes,
        family,
    })
}

pub(super) fn install_font(data_dir: &Path, source: &Path) -> Result<FontFile, String> {
    let name = source
        .file_name()
        .ok_or("无法读取字体文件名。")?
        .to_string_lossy()
        .replace(char::is_control, "�");
    let file = File::open(source).map_err(|_| "无法打开字体文件。")?;
    let bytes = read_bounded(file, MAX_FONT_BYTES)?;
    inspect_font(&bytes)?;
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.set_comment(name.as_str()).map_err(|_| RECORD_ERROR)?;
    zip.start_file(
        FILENAME,
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
    )
    .map_err(|_| RECORD_ERROR)?;
    zip.write_all(&bytes).map_err(|_| RECORD_ERROR)?;
    let record = zip.finish().map_err(|_| RECORD_ERROR)?.into_inner();
    save_record(data_dir, &record)?;
    Ok(FontFile::new(name, &bytes))
}

pub fn reset_font(data_dir: &Path) -> Result<(), String> {
    match fs::remove_file(font_path(data_dir)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(_) => Err("无法移除自定义字体。".to_owned()),
    }
}

pub(super) fn save_record(data_dir: &Path, bytes: &[u8]) -> Result<(), String> {
    super::check_size(bytes.len(), MAX_RECORD_BYTES)?;
    write_private(&font_path(data_dir), bytes).map_err(|_| "无法保存自定义字体。".to_owned())
}
