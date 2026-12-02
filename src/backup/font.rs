use std::{
    fs::{self, File},
    io::ErrorKind,
    path::{Path, PathBuf},
};

use cosmic_text::fontdb::Database;

use super::{read_bounded, write_private};

pub(super) const MAX_BYTES: usize = 48 * 1024 * 1024;
pub(super) const FILENAME: &str = "custom-font";

pub(crate) fn font_path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILENAME)
}

pub(crate) fn load_font(data_dir: &Path) -> Result<Option<Vec<u8>>, String> {
    match File::open(font_path(data_dir)) {
        Ok(file) => read_bounded(file, MAX_BYTES).map(Some),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err("无法打开自定义字体。".to_owned()),
    }
}

pub(crate) fn inspect_font(bytes: &[u8]) -> Result<Vec<String>, String> {
    super::check_size(bytes.len(), MAX_BYTES)?;
    let mut fonts = Database::new();
    fonts.load_font_data(bytes.to_vec());
    let mut families = Vec::new();
    for face in fonts.faces() {
        for (name, _) in &face.families {
            if !name.is_empty() && !families.contains(name) {
                families.push(name.clone());
            }
        }
    }
    if families.is_empty() {
        return Err("无法识别字体。请选择有效的 TTF、OTF 或 TTC 文件。".to_owned());
    }
    Ok(families)
}

pub(crate) fn install_font(data_dir: &Path, source: &Path) -> Result<Vec<String>, String> {
    let source = File::open(source).map_err(|_| "无法打开字体文件。")?;
    let bytes = read_bounded(source, MAX_BYTES)?;
    let families = inspect_font(&bytes)?;
    save_font(data_dir, &bytes)?;
    Ok(families)
}

pub(crate) fn reset_font(data_dir: &Path) -> Result<(), String> {
    match fs::remove_file(font_path(data_dir)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(_) => Err("无法移除自定义字体。".to_owned()),
    }
}

pub(super) fn save_font(data_dir: &Path, bytes: &[u8]) -> Result<(), String> {
    write_private(&font_path(data_dir), bytes).map_err(|_| "无法保存自定义字体。".to_owned())
}
