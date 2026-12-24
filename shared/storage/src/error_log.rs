use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::PathBuf,
    sync::Mutex,
};

use tempfile::NamedTempFile;

const LOG_LIMIT: u64 = 128 * 1024;
pub(crate) const FILENAME: &str = "errors.log";
static LOG: Mutex<()> = Mutex::new(());

pub(crate) fn record(event: &str, detail: &str) {
    let Ok(_guard) = LOG.try_lock() else { return };
    let detail: String = detail
        .chars()
        .take(300)
        .map(|char| if char.is_control() { ' ' } else { char })
        .collect();
    let line = format!("{} {event} {detail}\n", chrono::Local::now().format("%F %T"));
    let _ = append(&line);
}

pub(crate) fn size() -> io::Result<u64> {
    match fs::metadata(log_path()?) {
        Ok(metadata) => Ok(metadata.len()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error),
    }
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
    let directory = crate::paths::data_dir().map_err(io::Error::other)?;
    Ok(directory.join(FILENAME))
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
    let directory = crate::paths::data_dir().map_err(io::Error::other)?;
    let path = directory.join(FILENAME);
    let mut options = OpenOptions::new();
    options.read(true).append(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&path)?;
    if file.metadata()?.len() + line.len() as u64 <= LOG_LIMIT {
        return file.write_all(line.as_bytes());
    }
    let bytes = tail(file, LOG_LIMIT / 2)?;
    let mut temp = NamedTempFile::new_in(directory)?;
    temp.write_all(&bytes)?;
    temp.write_all(line.as_bytes())?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}
