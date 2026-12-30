pub use nsh_client::maintenance::*;

use std::{fs, path::Path};

use app_core::{Application, RequestError};
use nsh_client::Diagnostics;

pub struct NativeDiagnostics;

impl Diagnostics for NativeDiagnostics {
    fn residual_offline_bytes(&self) -> Option<u64> {
        residual_offline_bytes()
    }

    fn clear_residual_offline(&self) -> Result<(), RequestError> {
        clear_residual_offline_files()
    }

    fn error_log_size(&self) -> Result<u64, RequestError> {
        error_log_size()
    }

    fn read_error_log(&self) -> Result<String, RequestError> {
        read_error_log()
    }

    fn clear_error_log(&self) -> Result<(), RequestError> {
        clear_error_log()
    }

    fn schedule_reset(&self) -> Result<(), RequestError> {
        schedule_reset()
    }

    fn record_error(&self, event: &str, detail: &str) {
        record_error(event, detail);
    }

    fn warn(&self, target: &str, detail: &str) {
        warn(target, detail);
    }
}

fn dir_bytes(root: &Path) -> (u64, bool) {
    let Ok(entries) = fs::read_dir(root) else {
        return (0, false);
    };
    let mut bytes = 0u64;
    let mut found = false;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            let (child_bytes, child_found) = dir_bytes(&entry.path());
            bytes = bytes.saturating_add(child_bytes);
            found |= child_found;
        } else if meta.is_file() {
            bytes = bytes.saturating_add(meta.len());
            found = true;
        }
    }
    (bytes, found)
}

fn residual_offline_in(data_root: &Path, media_root: &Path) -> Option<u64> {
    let (mut bytes, mut found) = dir_bytes(media_root);
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let db = data_root.join(format!("offline.sqlite3{suffix}"));
        if let Ok(meta) = fs::metadata(&db)
            && meta.is_file()
        {
            bytes = bytes.saturating_add(meta.len());
            found = true;
        }
    }
    found.then_some(bytes)
}

fn clear_residual_offline_in(data_root: &Path, media_root: &Path) -> Result<(), RequestError> {
    if residual_offline_in(data_root, media_root).is_none() {
        return Ok(());
    }
    let reset = storage::offline::Queue::reset_downloads(data_root)
        .map_err(|_| RequestError::Unavailable("无法清理已有离线文件，请稍后重试。".into()))?;
    if reset.error.is_some() {
        return Err(RequestError::Unavailable(
            "部分离线文件未能清理，请稍后重试。".into(),
        ));
    }
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let db = data_root.join(format!("offline.sqlite3{suffix}"));
        let _ = fs::remove_file(db);
    }
    if media_root.exists() {
        let _ = fs::remove_dir_all(media_root);
    }
    if let Some(parent) = media_root.parent() {
        let _ = fs::remove_dir(parent);
    }
    drop(reset);
    let _ = fs::remove_file(data_root.join("offline.lock"));
    Ok(())
}

fn offline_roots() -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    let media_root = storage::offline::media_root().ok()?;
    let data_root = media_root.parent()?.parent()?.to_path_buf();
    Some((data_root, media_root))
}

pub fn residual_offline_bytes() -> Option<u64> {
    let (data_root, media_root) = offline_roots()?;
    residual_offline_in(&data_root, &media_root)
}

fn clear_residual_offline_files() -> Result<(), RequestError> {
    let (data_root, media_root) = offline_roots()
        .ok_or_else(|| RequestError::Unavailable("无法定位离线缓存目录。".into()))?;
    clear_residual_offline_in(&data_root, &media_root)
}

pub fn clear_residual_offline(_app: &Application) -> Result<(), RequestError> {
    clear_residual_offline_files()
}

pub fn install_diagnostics() {
    storage::error_log::install_panic_hook();
}

pub fn enter_diagnostic_scope(scope: &'static str) -> storage::error_log::ScopeGuard {
    storage::error_log::enter_scope(scope)
}

pub fn push_diagnostic_scope(scope: &'static str) -> bool {
    storage::error_log::push_scope(scope)
}

pub fn pop_diagnostic_scope() {
    storage::error_log::pop_scope();
}

pub fn record_caught_panic(scope: &str, payload: &(dyn std::any::Any + Send)) {
    storage::error_log::record_caught_panic(scope, payload);
}

pub fn mark_logger_persisting() {
    storage::error_log::mark_logger_persisting();
}

pub fn record_error(event: &str, detail: &str) {
    storage::error_log::record(event, detail);
}

pub fn record_log(level: log::Level, target: &str, message: &str) {
    if level <= log::Level::Warn {
        record_error(&format!("[{level}] {target}"), message);
    }
}

pub(crate) fn warn(target: &str, detail: impl std::fmt::Display) {
    let message = detail.to_string();
    log::warn!(target: target, "{message}");
    if !storage::error_log::logger_persists_warnings() {
        record_log(log::Level::Warn, target, &message);
    }
}

pub fn error_log_size() -> Result<u64, RequestError> {
    storage::error_log::size()
        .map_err(|_| RequestError::Retryable("无法读取运行日志大小。".to_owned()))
}

pub fn read_error_log() -> Result<String, RequestError> {
    storage::error_log::error_log()
        .map_err(|_| RequestError::Retryable("无法读取运行日志。".to_owned()))
}

pub fn clear_error_log() -> Result<(), RequestError> {
    storage::error_log::clear_log()
        .map_err(|_| RequestError::Retryable("无法清理运行日志。".to_owned()))
}

pub fn run_pending_reset() -> Result<bool, String> {
    storage::reset::run_pending().inspect_err(|error| {
        record_error("应用数据重置未完成", error);
    })
}

pub fn schedule_reset() -> Result<(), RequestError> {
    storage::reset::schedule().map_err(|error| {
        record_error("无法安排清除全部数据", &error.kind().to_string());
        RequestError::Retryable("无法安排清除全部数据，请重试。".to_owned())
    })
}

pub fn clear_all_data(app: &Application) -> Result<(), RequestError> {
    clear_account_and_cache_data(app);
    let _ = storage::error_log::clear_log();
    schedule_reset()
}

pub fn sanitize_log_detail(raw: &str) -> String {
    storage::error_log::sanitize_detail(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn residual_offline_inspection_and_cleanup_removes_media_and_index() {
        let dir = tempfile::tempdir().unwrap();
        let data_root = dir.path();
        let media_root = data_root.join("offline").join("giligili-cache");
        assert_eq!(residual_offline_in(data_root, &media_root), None);

        fs::create_dir_all(media_root.join("BV1test")).unwrap();
        fs::write(media_root.join("BV1test").join("stream.mp4"), b"1234567890").unwrap();
        fs::write(data_root.join("offline.sqlite3"), b"").unwrap();

        let bytes = residual_offline_in(data_root, &media_root).unwrap();
        assert!(bytes >= 10);

        clear_residual_offline_in(data_root, &media_root).unwrap();
        assert_eq!(residual_offline_in(data_root, &media_root), None);
        assert!(!media_root.exists());
        assert!(!data_root.join("offline.sqlite3").exists());
    }

    #[test]
    fn sanitize_redacts_signed_urls_credentials_and_envelopes_while_preserving_diagnostics() {
        let signed = "stream failed at https://upos-sz-mirrorcos.bilivideo.com/upgcxcode/12/34.m4s?e=1700000&auth_key=topsecret&upsig=abcd1234 (timeout)";
        let sanitized = sanitize_log_detail(signed);
        assert!(
            sanitized
                .contains("https://upos-sz-mirrorcos.bilivideo.com/upgcxcode/12/34.m4s?<redacted>")
        );
        assert!(!sanitized.contains("topsecret"));
        assert!(!sanitized.contains("abcd1234"));
        assert!(sanitized.contains("(timeout)"));

        let proxy = "proxy error http://alice:hunter2@127.0.0.1:7890/dav?token=xyz";
        let sanitized_proxy = sanitize_log_detail(proxy);
        assert!(sanitized_proxy.contains("http://<redacted>@127.0.0.1:7890/dav?<redacted>"));
        assert!(!sanitized_proxy.contains("alice"));
        assert!(!sanitized_proxy.contains("hunter2"));
        assert!(!sanitized_proxy.contains("xyz"));

        let secrets = "SESSDATA=secret_cookie; bili_jct=csrf123; access_key=appkey999; Authorization: Bearer jwt_secret_token; g1:YWJjZGVmZ2hpamtsbW5vcA==";
        let sanitized_secrets = sanitize_log_detail(secrets);
        for leaked in [
            "secret_cookie",
            "csrf123",
            "appkey999",
            "jwt_secret_token",
            "YWJjZGVmZ2hpamtsbW5vcA==",
        ] {
            assert!(
                !sanitized_secrets.contains(leaked),
                "leaked {leaked} in {sanitized_secrets}"
            );
        }
        assert!(sanitized_secrets.contains("SESSDATA=<redacted>"));
        assert!(sanitized_secrets.contains("Authorization: Bearer <redacted>"));
        assert!(sanitized_secrets.contains("g1:<redacted>"));

        let benign = "offline queue unavailable (retryable)";
        assert_eq!(sanitize_log_detail(benign), benign);
    }
}
