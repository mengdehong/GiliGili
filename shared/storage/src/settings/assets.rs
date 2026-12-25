use super::config_dir;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    path::PathBuf,
};
use tempfile::NamedTempFile;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    First,
    Second,
}

impl Slot {
    pub fn next(current: Option<Self>) -> Self {
        match current {
            Some(Self::First) => Self::Second,
            _ => Self::First,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asset {
    Font,
    Wallpaper,
}

impl Asset {
    pub const fn limit(self) -> usize {
        match self {
            Self::Font => 24 * 1024 * 1024,
            Self::Wallpaper => 16 * 1024 * 1024,
        }
    }

    fn path(self, slot: Slot) -> io::Result<PathBuf> {
        let name = match (self, slot) {
            (Self::Font, Slot::First) => "font-a.bin",
            (Self::Font, Slot::Second) => "font-b.bin",
            (Self::Wallpaper, Slot::First) => "wallpaper-a.bin",
            (Self::Wallpaper, Slot::Second) => "wallpaper-b.bin",
        };
        Ok(config_dir()?.join(name))
    }

    pub fn read(self, slot: Slot) -> io::Result<Vec<u8>> {
        let file = fs::File::open(self.path(slot)?)?;
        let mut data = Vec::new();
        file.take(self.limit() as u64 + 1).read_to_end(&mut data)?;
        if data.is_empty() || data.len() > self.limit() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(data)
    }

    pub fn save(self, slot: Slot, data: &[u8]) -> io::Result<()> {
        if data.is_empty() || data.len() > self.limit() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let directory = config_dir()?;
        fs::create_dir_all(&directory)?;
        let mut file = NamedTempFile::new_in(directory)?;
        file.write_all(data)?;
        file.as_file().sync_all()?;
        file.persist(self.path(slot)?).map_err(|e| e.error)?;
        Ok(())
    }

    pub fn remove(self, slot: Slot) -> io::Result<()> {
        match fs::remove_file(self.path(slot)?) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}
