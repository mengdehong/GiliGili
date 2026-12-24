use std::{fs, io, path::PathBuf, sync::OnceLock};

#[derive(PartialEq)]
struct Roots {
    files: PathBuf,
    cache: PathBuf,
}

static ROOTS: OnceLock<Option<Roots>> = OnceLock::new();

pub fn set_roots(files: PathBuf, cache: PathBuf) -> io::Result<()> {
    if !files.is_absolute() || !cache.is_absolute() || files == cache {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "需要独立的绝对路径"));
    }
    let requested = Roots { files, cache };
    if let Err(other) = ROOTS.set(Some(requested))
        && ROOTS.get() != Some(&other)
    {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "不可切换运行中的数据目录"));
    }
    Ok(())
}

fn roots() -> io::Result<Option<&'static Roots>> {
    if cfg!(any(target_os = "android", target_os = "tvos")) {
        return ROOTS
            .get()
            .and_then(Option::as_ref)
            .map(Some)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "未设置应用私有目录"));
    }
    Ok(ROOTS.get_or_init(|| None).as_ref())
}

const APPLICATION_DIRECTORY: &str = "giligili";

pub fn config_dir() -> io::Result<PathBuf> {
    if let Some(roots) = roots()? {
        return Ok(roots.files.join("settings"));
    }
    let root = dirs::config_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "找不到应用配置目录"))?;
    Ok(root.join(APPLICATION_DIRECTORY))
}

pub fn data_root() -> Result<PathBuf, String> {
    if let Some(roots) = roots().map_err(|error| error.to_string())? {
        return Ok(roots.files.join("data"));
    }
    dirs::data_local_dir()
        .map(|root| root.join(APPLICATION_DIRECTORY))
        .ok_or_else(|| "找不到应用数据目录。".to_owned())
}

pub fn cache_dir() -> Result<PathBuf, String> {
    if let Some(roots) = roots().map_err(|error| error.to_string())? {
        return Ok(roots.cache.clone());
    }
    match dirs::cache_dir() {
        Some(root) => Ok(root.join(APPLICATION_DIRECTORY)),
        None => data_root().map(|root| root.join("cache")),
    }
}

pub fn http_cache_dir() -> Result<PathBuf, String> {
    cache_dir().map(|root| root.join("http-cache"))
}

pub fn data_dir() -> Result<PathBuf, String> {
    let path = data_root()?;
    fs::create_dir_all(&path).map_err(|error| format!("无法创建应用数据目录。{error}"))?;
    Ok(path)
}
