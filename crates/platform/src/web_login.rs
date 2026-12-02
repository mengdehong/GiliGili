mod captcha;

pub use captcha::verify_captcha;

use std::{
    env,
    io::{self, Write},
    time::Duration,
};

use async_process::{Child, Command, Stdio};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    platform::run_return::EventLoopExtRunReturn,
    window::{Window, WindowBuilder},
};
use url::Url;
use wry::{NewWindowResponse, PermissionResponse, WebView, WebViewBuilder, cookie::Cookie};

const LOGIN_URL: &str = "https://passport.bilibili.com/login";
const PASSPORT_HOST: &str = "passport.bilibili.com";
pub const PASSWORD_RECOVERY_URL: &str = "https://passport.bilibili.com/pc/passport/findPassword";
const API_URL: &str = "https://api.bilibili.com/";
const COOKIE_POLL_INTERVAL: Duration = Duration::from_millis(350);
const WEBVIEW_ERROR: i32 = 10;
const RESULT_ERROR: i32 = 11;
const WEBVIEW_VERSION_ERROR: i32 = 12;
const RECOVERY_ERROR: i32 = 13;

#[derive(Clone, Copy)]
pub enum Entry {
    Sms,
    Captcha,
}

impl Entry {
    fn window_arg(self) -> &'static str {
        match self {
            Self::Sms => "--bilibili-sms-login-window",
            Self::Captcha => "--bilibili-captcha-window",
        }
    }
}

enum LoginEvent {
    PollCookies,
    OpenRecovery(Url),
}

pub fn window_entry() -> Option<Entry> {
    let mut args = env::args_os().skip(1);
    let argument = args.next()?;
    if args.next().is_some() {
        return None;
    }
    [Entry::Sms, Entry::Captcha]
        .into_iter()
        .find(|entry| argument == entry.window_arg())
}

fn spawn_window(entry: Entry, input: Stdio) -> Result<Child, String> {
    let exe = env::current_exe().map_err(|error| format!("无法找到登录窗口程序：{error}"))?;
    let mut command = Command::new(exe);
    command
        .arg(entry.window_arg())
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        use async_process::windows::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

        command.creation_flags(CREATE_NO_WINDOW);
    }

    command
        .spawn()
        .map_err(|error| format!("无法打开验证窗口：{error}"))
}

pub async fn authenticate_sms() -> Result<Option<String>, String> {
    let result = spawn_window(Entry::Sms, Stdio::null())?
        .output()
        .await
        .map_err(|error| format!("无法读取网页登录结果：{error}"))?;
    match result.status.code() {
        Some(0) if result.stdout.is_empty() => Ok(None),
        Some(0) => String::from_utf8(result.stdout)
            .map(Some)
            .map_err(|_| "登录窗口返回的数据无效。".to_owned()),
        Some(WEBVIEW_ERROR) => {
            Err("无法初始化哔哩哔哩登录网页。请确认系统网页视图可用。".to_owned())
        }
        Some(RESULT_ERROR) => Err("无法读取网页登录会话。请重试。".to_owned()),
        Some(WEBVIEW_VERSION_ERROR) => {
            Err("网页登录需要较新的 Microsoft Edge WebView2。".to_owned())
        }
        Some(RECOVERY_ERROR) => Err("无法打开哔哩哔哩找回密码页面。请重试。".to_owned()),
        _ => Err("网页登录窗口意外退出。".to_owned()),
    }
}

pub fn run_window(entry: Entry) -> i32 {
    if !stdout_is_pipe() {
        return RESULT_ERROR;
    }
    #[cfg(windows)]
    if !supports_private_webview() {
        return WEBVIEW_VERSION_ERROR;
    }

    match entry {
        Entry::Sms => run_sms_window(),
        Entry::Captcha => captcha::run_window(),
    }
}

fn run_sms_window() -> i32 {
    let Ok(mut event_loop) =
        std::panic::catch_unwind(|| EventLoopBuilder::<LoginEvent>::with_user_event().build())
    else {
        return WEBVIEW_ERROR;
    };
    let Ok(window) = WindowBuilder::new()
        .with_title("哔哩哔哩短信登录")
        .with_inner_size(LogicalSize::new(960, 760))
        .with_min_inner_size(LogicalSize::new(900, 560))
        .build(&event_loop)
    else {
        return WEBVIEW_ERROR;
    };
    let proxy = event_loop.create_proxy();
    let Some(webview) = build_webview(&window, proxy.clone()) else {
        return WEBVIEW_ERROR;
    };
    let _ = webview.zoom(0.85);

    std::thread::spawn(move || {
        loop {
            std::thread::sleep(COOKIE_POLL_INTERVAL);
            if proxy.send_event(LoginEvent::PollCookies).is_err() {
                break;
            }
        }
    });
    let mut cookie_header = None;
    let status = event_loop.run_return(|event, _, control_flow| {
        if matches!(*control_flow, ControlFlow::ExitWithCode(_)) {
            return;
        }
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested | WindowEvent::Destroyed,
                ..
            } => *control_flow = ControlFlow::Exit,
            Event::UserEvent(LoginEvent::PollCookies) => match api_cookies(&webview) {
                Ok(cookies) => {
                    cookie_header = session_cookie_header(&cookies);
                    if cookie_header.is_some() {
                        *control_flow = ControlFlow::Exit;
                    }
                }
                Err(_) => *control_flow = ControlFlow::ExitWithCode(RESULT_ERROR),
            },
            Event::UserEvent(LoginEvent::OpenRecovery(url)) => {
                if webview.load_url(url.as_str()).is_err() {
                    *control_flow = ControlFlow::ExitWithCode(RECOVERY_ERROR);
                }
            }
            _ => {}
        }
    });
    drop(webview);
    if let Some(cookie_header) = cookie_header {
        let mut stdout = io::stdout().lock();
        if stdout
            .write_all(cookie_header.as_bytes())
            .and_then(|()| stdout.flush())
            .is_err()
        {
            return RESULT_ERROR;
        }
    }
    status
}

fn build_webview(window: &Window, proxy: EventLoopProxy<LoginEvent>) -> Option<WebView> {
    let builder = WebViewBuilder::new()
        .with_url(LOGIN_URL)
        .with_incognito(true)
        .with_devtools(false)
        .with_general_autofill_enabled(false)
        .with_permission_handler(|_| PermissionResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_navigation_handler(allowed_navigation)
        .with_new_window_req_handler(move |destination, _| {
            if let Some(url) = secure_url(&destination)
                .filter(|url| &url[..url::Position::AfterPath] == PASSWORD_RECOVERY_URL)
            {
                let _ = proxy.send_event(LoginEvent::OpenRecovery(url));
            }
            NewWindowResponse::Deny
        });
    crate::webview::build(window, builder).ok()
}

fn allowed_navigation(destination: String) -> bool {
    secure_url(&destination).is_some_and(|url| {
        matches!(
            url.host_str(),
            Some(
                PASSPORT_HOST
                    | "www.bilibili.com"
                    | "account.bilibili.com"
                    | "api.geetest.com"
                    | "gcaptcha4.geetest.com"
                    | "static.geetest.com"
            )
        )
    })
}

fn secure_url(destination: &str) -> Option<Url> {
    let url = Url::parse(destination).ok()?;
    (url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

#[cfg(not(target_os = "macos"))]
fn api_cookies(webview: &WebView) -> wry::Result<Vec<Cookie<'static>>> {
    webview.cookies_for_url(API_URL)
}

#[cfg(target_os = "macos")]
fn api_cookies(webview: &WebView) -> wry::Result<Vec<Cookie<'static>>> {
    let url = Url::parse(API_URL)?;
    let host = url.host_str().unwrap_or_default();
    let mut cookies = webview.cookies()?;
    cookies.retain(|cookie| {
        cookie.path() == Some(url.path())
            && matches!(cookie.domain(), Some(domain) if domain == host || domain == "bilibili.com")
    });
    Ok(cookies)
}

fn session_cookie_header(cookies: &[Cookie<'_>]) -> Option<String> {
    const REQUIRED: [&str; 3] = ["SESSDATA", "DedeUserID", "bili_jct"];
    const OPTIONAL: [&str; 5] = ["DedeUserID__ckMd5", "sid", "buvid3", "buvid4", "b_nut"];

    let mut pairs = Vec::new();
    for name in REQUIRED.into_iter().chain(OPTIONAL) {
        let mut values = cookies
            .iter()
            .filter(|cookie| cookie.name() == name)
            .map(Cookie::value)
            .filter(|value| !value.is_empty());
        if let Some(value) = values.next() {
            if values.any(|other| other != value)
                || !value
                    .bytes()
                    .all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'"' | b';' | b'\\'))
            {
                return None;
            }
            pairs.push(format!("{name}={value}"));
        } else if REQUIRED.contains(&name) {
            return None;
        }
    }
    let header = pairs.join("; ");
    (header.len() <= 16 * 1024).then_some(header)
}

#[cfg(unix)]
fn stdout_is_pipe() -> bool {
    use rustix::fs::{FileType, fstat};

    fstat(io::stdout()).is_ok_and(|stat| FileType::from_raw_mode(stat.st_mode) == FileType::Fifo)
}

#[cfg(windows)]
fn stdout_is_pipe() -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType};

    let kind = unsafe { GetFileType(io::stdout().as_raw_handle()) };
    kind == FILE_TYPE_PIPE
}

#[cfg(windows)]
fn supports_private_webview() -> bool {
    wry::webview_version().is_ok_and(|version| {
        let mut parts = version
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .split('.');
        let [Ok(major), Ok(minor), Ok(build), Ok(patch)] =
            std::array::from_fn(|_| parts.next().unwrap_or_default().parse::<u32>())
        else {
            return false;
        };
        [major, minor, build, patch] >= [101, 0, 1210, 39]
    })
}
