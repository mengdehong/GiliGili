use std::{
    fs,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
};

use app_core::cli::{CliConfig, DefaultLaunchMode};
use tempfile::NamedTempFile;

use crate::paths::config_dir;

pub(crate) const FILENAME: &str = "cli.json";

pub fn load() -> io::Result<CliConfig> {
    load_from(&config_path()?)
}

pub fn save(config: &CliConfig) -> io::Result<()> {
    save_to(&config_path()?, config)
}

pub fn load_default_mode() -> io::Result<DefaultLaunchMode> {
    load().map(|config| config.default_mode)
}

pub fn save_default_mode(mode: DefaultLaunchMode) -> io::Result<()> {
    let mut config = load().unwrap_or_default();
    config.default_mode = mode;
    save(&config)
}

pub(crate) fn config_path() -> io::Result<PathBuf> {
    Ok(config_dir()?.join(FILENAME))
}

fn load_from(path: &Path) -> io::Result<CliConfig> {
    match fs::read(path) {
        Ok(data) => serde_json::from_slice(&data)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(CliConfig::default()),
        Err(error) => Err(error),
    }
}

fn save_to(path: &Path, config: &CliConfig) -> io::Result<()> {
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "找不到应用配置目录"))?;
    fs::create_dir_all(directory)?;
    let mut file = NamedTempFile::new_in(directory)?;
    {
        let mut writer = BufWriter::new(&mut file);
        serde_json::to_writer_pretty(&mut writer, config)?;
        writer.flush()?;
    }
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::cli::LaunchMode;

    #[test]
    fn missing_file_defaults_to_auto_and_saves_atomically() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(FILENAME);
        assert_eq!(load_from(&path)?.default_mode, DefaultLaunchMode::Auto);

        save_to(
            &path,
            &CliConfig {
                default_mode: DefaultLaunchMode::Fixed(LaunchMode::Tui),
            },
        )?;
        assert_eq!(load_from(&path)?.default_mode, DefaultLaunchMode::Fixed(LaunchMode::Tui));

        save_to(&path, &CliConfig { default_mode: DefaultLaunchMode::Auto })?;
        assert_eq!(load_from(&path)?.default_mode, DefaultLaunchMode::Auto);
        Ok(())
    }
}
