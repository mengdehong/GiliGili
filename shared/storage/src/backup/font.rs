use std::{
    fs::{self, File},
    io::{Cursor, ErrorKind, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use app_core::backup::{CustomFont, FontFile};
use cosmic_text::fontdb::Database;
use serde::{Deserialize, Serialize};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use super::{read_bounded, write_private};

const MAX_FONT_BYTES: usize = 48 * 1024 * 1024;
pub(super) const MAX_RECORD_BYTES: usize = MAX_FONT_BYTES + 4096;
pub(crate) const FILENAME: &str = "custom-font";
const RECORD_ERROR: &str = "自定义字体文件记录有误。";
const METADATA_VERSION: u8 = 1;
const ZIP_MAGIC: [u8; 4] = *b"PK\x03\x04";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FontMetadata {
    v: u8,
    name: String,
    family: String,
    content_id: u64,
}

enum Comment {
    Metadata(FontMetadata),
    LegacyName(String),
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && !name.chars().any(char::is_control)
}

fn parse_comment(comment: &[u8]) -> Result<Comment, String> {
    let text = std::str::from_utf8(comment).map_err(|_| RECORD_ERROR)?;
    if text.starts_with('{')
        && let Ok(meta) = serde_json::from_str::<FontMetadata>(text)
    {
        if meta.v == METADATA_VERSION && valid_name(&meta.name) && valid_name(&meta.family) {
            return Ok(Comment::Metadata(meta));
        }
        return Err(RECORD_ERROR.into());
    }
    if valid_name(text) {
        Ok(Comment::LegacyName(text.to_owned()))
    } else {
        Err(RECORD_ERROR.into())
    }
}

fn font_path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILENAME)
}

fn read_file_exact(mut file: File, limit: usize, read_error: &str) -> Result<Vec<u8>, String> {
    let len = file.metadata().map_err(|_| read_error.to_owned())?.len();
    let size = usize::try_from(len).map_err(|_| "备份内容超过大小限制。".to_owned())?;
    super::check_size(size, limit)?;
    let mut bytes = vec![0u8; size];
    file.read_exact(&mut bytes).map_err(|_| read_error.to_owned())?;
    Ok(bytes)
}

pub(super) fn load_record(data_dir: &Path) -> Result<Option<Vec<u8>>, String> {
    match File::open(font_path(data_dir)) {
        Ok(file) => read_file_exact(file, MAX_RECORD_BYTES, "无法读取备份内容。").map(Some),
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

fn read_zip_from_file(file: File, file_len: u64) -> Result<(Comment, Vec<u8>), String> {
    let mut zip = ZipArchive::new(file).map_err(|_| RECORD_ERROR)?;
    if zip.len() != 1 {
        return Err(RECORD_ERROR.into());
    }
    let comment = parse_comment(zip.comment())?;
    let stored = {
        let index = zip.index_for_name_raw(FILENAME.as_bytes()).ok_or(RECORD_ERROR)?;
        let entry = zip.by_index_raw(index).map_err(|_| RECORD_ERROR)?;
        let size = usize::try_from(entry.size()).map_err(|_| "备份内容超过大小限制。")?;
        super::check_size(size, MAX_FONT_BYTES)?;
        if entry.compression() == CompressionMethod::Stored
            && !entry.encrypted()
            && entry.compressed_size() == entry.size()
        {
            let start = entry.data_start().ok_or(RECORD_ERROR)?;
            let end = start.checked_add(entry.size()).ok_or(RECORD_ERROR)?;
            if end > file_len {
                return Err(RECORD_ERROR.into());
            }
            Some((start, size))
        } else {
            None
        }
    };
    let bytes = if let Some((start, size)) = stored {
        let mut file = zip.into_inner();
        file.seek(SeekFrom::Start(start)).map_err(|_| RECORD_ERROR)?;
        let mut bytes = vec![0u8; size];
        file.read_exact(&mut bytes).map_err(|_| RECORD_ERROR)?;
        bytes
    } else {
        let entry = zip.by_name(FILENAME).map_err(|_| RECORD_ERROR)?;
        read_bounded(entry, MAX_FONT_BYTES)?
    };
    Ok((comment, bytes))
}

fn encode_zip_record(file: &FontFile, family: &str, bytes: &[u8]) -> Result<Vec<u8>, String> {
    let comment = serde_json::to_string(&FontMetadata {
        v: METADATA_VERSION,
        name: file.name.clone(),
        family: family.to_owned(),
        content_id: file.content_id,
    })
    .map_err(|_| RECORD_ERROR)?;
    let capacity = bytes.len().saturating_add(comment.len()).saturating_add(256);
    let mut zip = ZipWriter::new(Cursor::new(Vec::with_capacity(capacity)));
    zip.set_comment(comment).map_err(|_| RECORD_ERROR)?;
    zip.start_file(
        FILENAME,
        SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
    )
    .map_err(|_| RECORD_ERROR)?;
    zip.write_all(bytes).map_err(|_| RECORD_ERROR)?;
    Ok(zip.finish().map_err(|_| RECORD_ERROR)?.into_inner())
}

pub(super) fn load_font(data_dir: &Path) -> Result<Option<CustomFont>, String> {
    let mut file = match File::open(font_path(data_dir)) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("无法打开自定义字体。".to_owned()),
    };
    let file_len = file.metadata().map_err(|_| "无法打开自定义字体。".to_owned())?.len();
    let size = usize::try_from(file_len).map_err(|_| "备份内容超过大小限制。".to_owned())?;
    super::check_size(size, MAX_RECORD_BYTES)?;
    let mut magic = [0u8; 4];
    let is_zip = match file.read_exact(&mut magic) {
        Ok(()) => magic == ZIP_MAGIC,
        Err(error) if error.kind() == ErrorKind::UnexpectedEof => false,
        Err(_) => return Err("无法打开自定义字体。".to_owned()),
    };
    file.seek(SeekFrom::Start(0))
        .map_err(|_| "无法打开自定义字体。".to_owned())?;
    if is_zip {
        let (comment, bytes) = read_zip_from_file(file, file_len)?;
        match comment {
            Comment::Metadata(meta) => Ok(Some(CustomFont {
                file: FontFile { name: meta.name, content_id: meta.content_id },
                bytes,
                family: meta.family,
            })),
            Comment::LegacyName(name) => {
                let family = inspect_font(&bytes)?;
                Ok(Some(CustomFont { file: FontFile::new(name, &bytes), bytes, family }))
            }
        }
    } else {
        super::check_size(size, MAX_FONT_BYTES)?;
        let mut bytes = vec![0u8; size];
        file.read_exact(&mut bytes)
            .map_err(|_| "无法打开自定义字体。".to_owned())?;
        let family = inspect_font(&bytes)?;
        Ok(Some(CustomFont {
            file: FontFile::new(FILENAME.to_owned(), &bytes),
            bytes,
            family,
        }))
    }
}

pub(super) fn prepare_record(record: Vec<u8>) -> Result<(Vec<u8>, FontFile), String> {
    if record.starts_with(&ZIP_MAGIC) {
        let mut zip = ZipArchive::new(Cursor::new(record.as_slice())).map_err(|_| RECORD_ERROR)?;
        if zip.len() != 1 {
            return Err(RECORD_ERROR.into());
        }
        let comment = parse_comment(zip.comment())?;
        let entry = zip.by_name(FILENAME).map_err(|_| RECORD_ERROR)?;
        let stored_zip = entry.compression() == CompressionMethod::Stored && !entry.encrypted();
        let bytes = read_bounded(entry, MAX_FONT_BYTES)?;
        let family = inspect_font(&bytes)?;
        let name = match &comment {
            Comment::Metadata(meta) => meta.name.clone(),
            Comment::LegacyName(name) => name.clone(),
        };
        let file = FontFile::new(name, &bytes);
        let matches_metadata = stored_zip
            && matches!(
                comment,
                Comment::Metadata(ref meta)
                    if meta.family == family && meta.content_id == file.content_id
            );
        let normalized = if matches_metadata {
            record
        } else {
            encode_zip_record(&file, &family, &bytes)?
        };
        Ok((normalized, file))
    } else {
        let family = inspect_font(&record)?;
        let file = FontFile::new(FILENAME.to_owned(), &record);
        let normalized = encode_zip_record(&file, &family, &record)?;
        Ok((normalized, file))
    }
}

pub(super) fn install_font(data_dir: &Path, source: &Path) -> Result<FontFile, String> {
    let name = source
        .file_name()
        .ok_or("无法读取字体文件名。")?
        .to_string_lossy()
        .replace(char::is_control, "\u{FFFD}");
    let file = File::open(source).map_err(|_| "无法打开字体文件。")?;
    let bytes = read_file_exact(file, MAX_FONT_BYTES, "无法打开字体文件。")?;
    let family = inspect_font(&bytes)?;
    let font_file = FontFile::new(name, &bytes);
    let record = encode_zip_record(&font_file, &family, &bytes)?;
    save_record(data_dir, &record)?;
    Ok(font_file)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_font_path() -> Option<PathBuf> {
        let mut db = Database::new();
        db.load_system_fonts();
        db.faces().find_map(|face| match &face.source {
            cosmic_text::fontdb::Source::File(path) => path
                .metadata()
                .ok()
                .filter(|meta| meta.len() > 0 && meta.len() <= MAX_FONT_BYTES as u64)
                .map(|_| path.clone()),
            _ => None,
        })
    }

    #[test]
    fn install_and_load_font_persists_metadata_and_supports_legacy_archives() {
        let Some(source) = sample_font_path() else {
            return;
        };
        let bytes = fs::read(&source).unwrap();
        let expected_family = inspect_font(&bytes).unwrap();
        let expected_name = source.file_name().unwrap().to_string_lossy().into_owned();
        let expected_file = FontFile::new(expected_name.clone(), &bytes);

        let dir = tempfile::tempdir().unwrap();
        let installed = install_font(dir.path(), &source).unwrap();
        assert_eq!(installed.name, expected_name);
        assert_eq!(installed.content_id, expected_file.content_id);

        let loaded = load_font(dir.path()).unwrap().unwrap();
        assert_eq!(loaded.file.name, expected_name);
        assert_eq!(loaded.file.content_id, expected_file.content_id);
        assert_eq!(loaded.family, expected_family);
        assert_eq!(loaded.bytes, bytes);

        let legacy_dir = tempfile::tempdir().unwrap();
        let mut legacy_zip = ZipWriter::new(Cursor::new(Vec::new()));
        legacy_zip.set_comment(expected_name.as_str()).unwrap();
        legacy_zip
            .start_file(
                FILENAME,
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .unwrap();
        legacy_zip.write_all(&bytes).unwrap();
        let legacy_record = legacy_zip.finish().unwrap().into_inner();
        save_record(legacy_dir.path(), &legacy_record).unwrap();

        let legacy_loaded = load_font(legacy_dir.path()).unwrap().unwrap();
        assert_eq!(legacy_loaded.file.name, expected_name);
        assert_eq!(legacy_loaded.file.content_id, expected_file.content_id);
        assert_eq!(legacy_loaded.family, expected_family);
        assert_eq!(legacy_loaded.bytes, bytes);

        let raw_dir = tempfile::tempdir().unwrap();
        save_record(raw_dir.path(), &bytes).unwrap();
        let raw_loaded = load_font(raw_dir.path()).unwrap().unwrap();
        assert_eq!(raw_loaded.file.name, FILENAME);
        assert_eq!(raw_loaded.file.content_id, expected_file.content_id);
        assert_eq!(raw_loaded.family, expected_family);
        assert_eq!(raw_loaded.bytes, bytes);

        let (upgraded, upgraded_file) = prepare_record(legacy_record).unwrap();
        assert_eq!(upgraded_file.name, expected_name);
        assert_eq!(upgraded_file.content_id, expected_file.content_id);
        let upgraded_zip = ZipArchive::new(Cursor::new(upgraded.as_slice())).unwrap();
        assert!(matches!(parse_comment(upgraded_zip.comment()).unwrap(), Comment::Metadata(_)));

        let spoofed = encode_zip_record(
            &FontFile { name: expected_name.clone(), content_id: 42 },
            "Spoofed Family",
            &bytes,
        )
        .unwrap();
        let (sanitized, sanitized_file) = prepare_record(spoofed).unwrap();
        assert_eq!(sanitized_file.content_id, expected_file.content_id);
        let sanitized_dir = tempfile::tempdir().unwrap();
        save_record(sanitized_dir.path(), &sanitized).unwrap();
        let sanitized_loaded = load_font(sanitized_dir.path()).unwrap().unwrap();
        assert_eq!(sanitized_loaded.family, expected_family);
        assert_eq!(sanitized_loaded.file.content_id, expected_file.content_id);

        let corrupt = encode_zip_record(
            &FontFile { name: "bad.ttf".into(), content_id: 7 },
            "Fake",
            b"not a valid font",
        )
        .unwrap();
        assert!(prepare_record(corrupt).is_err());
    }
}
