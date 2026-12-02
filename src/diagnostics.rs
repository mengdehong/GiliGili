use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    panic,
    path::PathBuf,
    sync::Mutex,
};

use giligili::bilibili::Api;
use semver::Version;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use url::Url;

const LOG_LIMIT: u64 = 128 * 1024;
static LOG: Mutex<()> = Mutex::new(());

#[derive(Clone, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub(crate) struct UpdatePrefs {
    pub(crate) release_url: String,
    pub(crate) check_at_startup: bool,
}

pub(crate) struct Release {
    pub(crate) version: Version,
    pub(crate) page: Url,
}

#[derive(Deserialize)]
struct ReleaseResponse {
    tag_name: String,
    html_url: String,
}

pub(crate) fn release_url(value: &str) -> Result<Url, String> {
    Url::parse(value.trim())
        .ok()
        .filter(|url| {
            url.scheme() == "https"
                && url.host().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.fragment().is_none()
        })
        .ok_or_else(|| "请输入不含登录凭据的 HTTPS 发布地址。".into())
}

pub(crate) fn check_update(api: &Api, address: &str) -> Result<Option<Release>, String> {
    let endpoint = release_url(address)?;
    let release: ReleaseResponse = api.public_json(&endpoint, 1024 * 1024)?;
    let tag = release.tag_name.trim().trim_start_matches(['v', 'V']);
    let version = Version::parse(tag).map_err(|_| "发布源返回了无效的版本号。".to_owned())?;
    let current = Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo package version");
    if version.cmp_precedence(&current).is_gt() {
        let page = release_url(&release.html_url).map_err(|_| "发布页面地址无效。".to_owned())?;
        return Ok(Some(Release { version, page }));
    }
    Ok(None)
}

pub(crate) fn install_panic_hook() {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map_or_else(String::new, ToString::to_string);
        record("程序异常退出", &location);
        previous(info);
    }));
}

pub(crate) fn record(event: &str, detail: &str) {
    let Ok(_guard) = LOG.try_lock() else { return };
    let detail: String = detail
        .chars()
        .take(300)
        .map(|char| if char.is_control() { ' ' } else { char })
        .collect();
    let line = format!(
        "{} {event} {detail}\n",
        chrono::Local::now().format("%F %T")
    );
    let _ = append(&line);
}

pub(crate) fn error_log() -> io::Result<String> {
    let _guard = LOG.lock().map_err(|_| io::Error::other("错误日志不可用"))?;
    let path = log_path()?;
    match File::open(path) {
        Ok(file) => Ok(String::from_utf8_lossy(&tail(file, LOG_LIMIT)?).into_owned()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error),
    }
}

pub(crate) fn clear_log() -> io::Result<()> {
    let _guard = LOG.lock().map_err(|_| io::Error::other("错误日志不可用"))?;
    match fs::remove_file(log_path()?) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn log_path() -> io::Result<PathBuf> {
    Ok(crate::data_dir()
        .map_err(io::Error::other)?
        .join("errors.log"))
}

fn tail(mut file: File, limit: u64) -> io::Result<Vec<u8>> {
    let start = file.metadata()?.len().saturating_sub(limit);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes)?;
    if start > 0
        && let Some(end) = bytes.iter().position(|&byte| byte == b'\n')
    {
        bytes.drain(..=end);
    }
    Ok(bytes)
}

fn append(line: &str) -> io::Result<()> {
    let path = log_path()?;
    let mut options = OpenOptions::new();
    options.read(true).append(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&path)?;
    if file.metadata()?.len() + line.len() as u64 <= LOG_LIMIT {
        return file.write_all(line.as_bytes());
    }
    let bytes = tail(file, LOG_LIMIT / 2)?;
    let mut temp = NamedTempFile::new_in(path.parent().expect("log directory"))?;
    temp.write_all(&bytes)?;
    temp.write_all(line.as_bytes())?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}
