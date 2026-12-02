use std::{fs, io, path::PathBuf};

const APPLICATION_DIRECTORY: &str = "giligili";

pub fn config_dir() -> io::Result<PathBuf> {
    let root = dirs::config_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "找不到应用配置目录"))?;
    Ok(root.join(APPLICATION_DIRECTORY))
}

pub fn data_root() -> Result<PathBuf, String> {
    dirs::data_local_dir()
        .map(|root| root.join(APPLICATION_DIRECTORY))
        .ok_or_else(|| "找不到应用数据目录。".to_owned())
}

pub fn data_dir() -> Result<PathBuf, String> {
    let path = data_root()?;
    fs::create_dir_all(&path).map_err(|error| format!("无法创建应用数据目录。{error}"))?;
    Ok(path)
}
