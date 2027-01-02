use std::{
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{OnceLock, mpsc},
    thread,
    time::Duration,
};

use gio::{
    Cancellable, ProxyResolver, Settings, SettingsBackend, SettingsSchemaSource,
    glib::{MainContext, MainLoop},
    prelude::*,
};
use reqwest::Proxy;
use url::Url;

use super::https_proxy;

const LOOKUP_TIMEOUT: Duration = Duration::from_secs(3);
const LOOKUP_FAILED: &str = "无法读取系统代理设置。";

pub(super) fn lookup(target: &Url) -> Result<Option<Proxy>, String> {
    if desktop_proxy_disabled() {
        return Ok(None);
    }
    let context = resolver_context().ok_or(LOOKUP_FAILED)?;
    let target = target.origin().ascii_serialization();
    let cancellable = Cancellable::new();
    let lookup_cancellable = cancellable.clone();
    let (sender, receiver) = mpsc::channel();
    let task = context.spawn(async move {
        ProxyResolver::default().lookup_async(&target, Some(&lookup_cancellable), move |result| {
            let _ = sender.send(result);
        });
    });
    let proxies = match receiver.recv_timeout(LOOKUP_TIMEOUT) {
        Ok(Ok(proxies)) => proxies,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            cancellable.cancel();
            task.abort();
            return Err("读取系统代理设置超时。".into());
        }
        Ok(Err(_)) | Err(mpsc::RecvTimeoutError::Disconnected) => return Err(LOOKUP_FAILED.into()),
    };
    for endpoint in proxies {
        if endpoint == "direct://" {
            return Ok(None);
        }
        if let Some(proxy) = https_proxy(&endpoint) {
            return Ok(Some(proxy));
        }
    }
    Err("系统代理未提供可用的连接方式。".into())
}

fn resolver_context() -> Option<&'static MainContext> {
    static CONTEXT: OnceLock<Option<MainContext>> = OnceLock::new();
    CONTEXT
        .get_or_init(|| {
            let context = MainContext::new();
            let worker = context.clone();
            thread::Builder::new()
                .name("desktop-proxy".into())
                .spawn(move || {
                    let _ = worker.with_thread_default(|| MainLoop::new(Some(&worker), false).run());
                })
                .ok()?;
            Some(context)
        })
        .as_ref()
}

fn desktop_proxy_disabled() -> bool {
    if Path::new("/.flatpak-info").exists() {
        return false;
    }
    for name in [
        "FLATPAK_ID",
        "SNAP",
        "GTK_USE_PORTAL",
        "GIO_USE_PROXY_RESOLVER",
        "HTTP_PROXY",
        "http_proxy",
        "PX_PROXY",
    ] {
        if env::var_os(name).is_some_and(|value| !value.is_empty()) {
            return false;
        }
    }
    if let Some(path) = user_kioslaverc_path()
        && !kioslaverc_disabled(&path)
    {
        return false;
    }
    if !kioslaverc_disabled(Path::new("/etc/xdg/kioslaverc")) {
        return false;
    }
    if !sysconfig_proxy_disabled(Path::new("/etc/sysconfig/proxy")) {
        return false;
    }
    gnome_proxy_disabled()
}

fn user_kioslaverc_path() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(dir).join("kioslaverc"));
    }
    env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(|home| PathBuf::from(home).join(".config/kioslaverc"))
}

fn kioslaverc_disabled(path: &Path) -> bool {
    match fs::read_to_string(path) {
        Ok(content) => kioslaverc_content_disabled(&content),
        Err(error) if error.kind() == ErrorKind::NotFound => true,
        Err(_) => false,
    }
}

fn kioslaverc_content_disabled(content: &str) -> bool {
    let mut in_proxy_section = false;
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_proxy_section = line == "[Proxy Settings]";
            continue;
        }
        if in_proxy_section
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "ProxyType"
            && value.trim() != "0"
        {
            return false;
        }
    }
    true
}

fn sysconfig_proxy_disabled(path: &Path) -> bool {
    match fs::read_to_string(path) {
        Ok(content) => sysconfig_content_disabled(&content),
        Err(error) if error.kind() == ErrorKind::NotFound => true,
        Err(_) => false,
    }
}

fn sysconfig_content_disabled(content: &str) -> bool {
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=')
            && key.trim() == "PROXY_ENABLED"
        {
            let value = value.trim().trim_matches(|c| c == '"' || c == '\'').trim();
            if value.eq_ignore_ascii_case("yes") {
                return false;
            }
        }
    }
    true
}

fn gnome_proxy_disabled() -> bool {
    let Some(source) = SettingsSchemaSource::default() else {
        return true;
    };
    let Some(schema) = source.lookup("org.gnome.system.proxy", true) else {
        return true;
    };
    if !schema.has_key("mode") {
        return false;
    }
    let settings = Settings::new_full(&schema, SettingsBackend::NONE, None);
    settings.string("mode") == "none"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kioslaverc_detects_enabled_proxy_only_in_proxy_section() {
        assert!(kioslaverc_content_disabled(""));
        assert!(kioslaverc_content_disabled("[General]\nColorScheme=Dark\n"));
        assert!(kioslaverc_content_disabled("[Proxy Settings]\nProxyType=0\n"));
        assert!(!kioslaverc_content_disabled("[Proxy Settings]\nProxyType=1\n"));
        assert!(!kioslaverc_content_disabled("[Proxy Settings]\nProxyType=2\n"));
        assert!(kioslaverc_content_disabled(
            "[Proxy Settings]\nProxyType=0\n[Other]\nProxyType=1\n"
        ));
    }

    #[test]
    fn sysconfig_detects_enabled_proxy() {
        assert!(sysconfig_content_disabled(""));
        assert!(sysconfig_content_disabled("PROXY_ENABLED=\"no\"\n"));
        assert!(sysconfig_content_disabled("# PROXY_ENABLED=\"yes\"\n"));
        assert!(!sysconfig_content_disabled("PROXY_ENABLED=\"yes\"\n"));
        assert!(!sysconfig_content_disabled("PROXY_ENABLED=YES\n"));
    }
}
