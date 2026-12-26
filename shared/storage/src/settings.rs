pub mod assets;

use std::{
    fs,
    io::{self, BufWriter, Write},
    path::PathBuf,
};

use serde::{Serialize, de::DeserializeOwned};
use tempfile::NamedTempFile;

use crate::paths::config_dir;

const SETTINGS_FILE: &str = "settings.json";

pub fn load<T: DeserializeOwned + Default>() -> io::Result<T> {
    match fs::read(settings_path()?) {
        Ok(data) => Ok(serde_json::from_slice(&data)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error),
    }
}

pub fn save(settings: &impl Serialize) -> io::Result<()> {
    let directory = config_dir()?;
    let path = directory.join(SETTINGS_FILE);
    fs::create_dir_all(&directory)?;
    let mut file = NamedTempFile::new_in(directory)?;
    {
        let mut writer = BufWriter::new(&mut file);
        serde_json::to_writer_pretty(&mut writer, settings)?;
        writer.flush()?;
    }
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

pub(crate) fn settings_path() -> io::Result<PathBuf> {
    Ok(config_dir()?.join(SETTINGS_FILE))
}
