use std::{env, io, path::PathBuf, time::Duration};

use app_core::links::LinkTarget;
use async_channel::{Receiver, Sender};
use gpui_kit::Window;
use interprocess::local_socket::{
    GenericNamespaced, ListenerOptions, ToNsName,
    tokio::{Stream, prelude::*},
};
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    runtime::Builder,
    time::timeout,
};

const MAX_URI_BYTES: usize = 32 * 1024;
const MAX_PATH_BYTES: usize = 128 * 1024;
const MAX_TOKEN_BYTES: usize = 4096;
const MAX_FRAME_BYTES: usize = 6 * (MAX_PATH_BYTES + MAX_TOKEN_BYTES) + 128;
const HANDOFF_TIMEOUT: Duration = Duration::from_secs(2);
const ACCEPTED: u8 = 1;
pub(super) const OPEN_FILE: &str = "--open-file";

pub enum Startup {
    Primary(Receiver<Activation>),
    Forwarded,
}

#[derive(Deserialize, Serialize)]
struct Handoff {
    target: HandoffTarget,
    #[cfg(target_os = "linux")]
    token: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
enum HandoffTarget {
    Raise,
    Link(String),
    LocalVideo(PathBuf),
}

pub enum Target {
    Link(LinkTarget),
    LocalVideo(PathBuf),
}

pub struct Activation {
    pub(super) target: Option<Target>,
    #[cfg(target_os = "linux")]
    token: Option<String>,
}

impl TryFrom<Handoff> for Activation {
    type Error = io::Error;

    fn try_from(handoff: Handoff) -> io::Result<Self> {
        let target = match handoff.target {
            HandoffTarget::Raise => None,
            HandoffTarget::Link(uri) => Some(Target::Link(
                (uri.len() <= MAX_URI_BYTES)
                    .then(|| LinkTarget::parse_app_url(&uri))
                    .flatten()
                    .ok_or_else(invalid_link)?,
            )),
            HandoffTarget::LocalVideo(path) => {
                if !path.is_absolute()
                    || !path
                        .to_str()
                        .is_some_and(|text| text.len() <= MAX_PATH_BYTES && !text.contains('\0'))
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "无法识别本地视频路径",
                    ));
                }
                Some(Target::LocalVideo(path))
            }
        };
        Ok(Self {
            target,
            #[cfg(target_os = "linux")]
            token: handoff.token.filter(valid_token),
        })
    }
}

fn invalid_link() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "无法识别哔哩哔哩深度链接")
}

fn startup_target() -> io::Result<HandoffTarget> {
    let mut args = env::args_os().skip(1);
    let Some(first) = args.next() else {
        return Ok(HandoffTarget::Raise);
    };
    if first == OPEN_FILE {
        let path = args
            .next()
            .filter(|path| !path.is_empty() && args.next().is_none())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "请指定一个本地视频文件"))?;
        return Ok(HandoffTarget::LocalVideo(std::path::absolute(path)?));
    }
    let uri = first.into_string().map_err(|_| invalid_link())?;
    if args.next().is_some() {
        return Err(invalid_link());
    }
    if uri.is_empty() || uri.eq_ignore_ascii_case("bilibili://root") {
        Ok(HandoffTarget::Raise)
    } else {
        Ok(HandoffTarget::Link(uri))
    }
}

impl Activation {
    pub(super) fn focus(&mut self, window: &Window) {
        #[cfg(target_os = "linux")]
        if let Some(token) = self.token.take()
            && super::wayland::activate(window, token).is_ok()
        {
            return;
        }
        window.activate_window();
    }
}

#[cfg(target_os = "linux")]
fn valid_token(token: &String) -> bool {
    !token.is_empty()
        && token.len() <= MAX_TOKEN_BYTES
        && !token.bytes().any(|byte| byte.is_ascii_control())
}

pub fn start() -> io::Result<Startup> {
    let target = startup_target()?;
    let activation = Activation::try_from(Handoff {
        target: target.clone(),
        #[cfg(target_os = "linux")]
        token: None,
    })?;
    let name = socket_name()?.to_ns_name::<GenericNamespaced>()?;
    let runtime = Builder::new_current_thread().enable_all().build()?;
    let listener = match runtime
        .block_on(async { ListenerOptions::new().name(name.clone()).create_tokio() })
    {
        Ok(listener) => listener,
        Err(error) if address_in_use(&error) => {
            let handoff = Handoff {
                target,
                #[cfg(target_os = "linux")]
                token: env::var("XDG_ACTIVATION_TOKEN").ok().filter(valid_token),
            };
            runtime
                .block_on(async { timeout(HANDOFF_TIMEOUT, forward(name, handoff)).await })??;
            return Ok(Startup::Forwarded);
        }
        Err(error) => return Err(error),
    };

    let (sender, receiver) = async_channel::bounded(32);
    sender.try_send(activation).expect("new activation channel");
    std::thread::Builder::new()
        .name("giligili-activation".into())
        .spawn(move || {
            runtime.block_on(async move {
                while let Ok(mut stream) = listener.accept().await {
                    let _ = timeout(HANDOFF_TIMEOUT, receive(&mut stream, &sender)).await;
                }
            });
        })?;
    Ok(Startup::Primary(receiver))
}

async fn forward(name: interprocess::local_socket::Name<'_>, handoff: Handoff) -> io::Result<()> {
    let mut stream = Stream::connect(name).await?;
    verify_peer(&stream)?;
    #[cfg(windows)]
    if let Some(pid) = stream.peer_creds()?.pid() {
        use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
        unsafe { AllowSetForegroundWindow(pid) };
    }
    let mut frame = serde_json::to_vec(&handoff)?;
    frame.push(b'\n');
    stream.write_all(&frame).await?;
    match stream.read_u8().await? {
        ACCEPTED => Ok(()),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "主窗口拒绝了打开请求",
        )),
    }
}

async fn receive(stream: &mut Stream, sender: &Sender<Activation>) -> io::Result<()> {
    verify_peer(stream)?;
    let mut frame = Vec::new();
    BufReader::new(&mut *stream)
        .take(MAX_FRAME_BYTES as u64)
        .read_until(b'\n', &mut frame)
        .await?;
    let frame = frame
        .strip_suffix(b"\n")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "无效的打开请求"))?;
    let activation = Activation::try_from(serde_json::from_slice::<Handoff>(frame)?)?;
    sender
        .send(activation)
        .await
        .map_err(|_| io::ErrorKind::BrokenPipe)?;
    stream.write_u8(ACCEPTED).await
}

fn address_in_use(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::AddrInUse
        || cfg!(windows) && error.kind() == io::ErrorKind::PermissionDenied
}

#[cfg(target_os = "linux")]
fn socket_name() -> io::Result<String> {
    use md5::{Digest, Md5};

    let uid = rustix::process::geteuid().as_raw();
    let runtime = env::var_os("XDG_RUNTIME_DIR").unwrap_or_default();
    let display = env::var_os("DISPLAY").unwrap_or_default();
    let mut session = Md5::new();
    session.update(runtime.as_encoded_bytes());
    session.update(b"\0");
    session.update(display.as_encoded_bytes());
    session.update(b"\0");
    session.update(
        env::var_os("WAYLAND_DISPLAY")
            .unwrap_or_default()
            .as_encoded_bytes(),
    );
    Ok(format!("giligili.{uid}.{:x}.links", session.finalize()))
}

#[cfg(target_os = "linux")]
fn verify_peer(stream: &Stream) -> io::Result<()> {
    let uid = rustix::process::geteuid().as_raw();
    if stream.peer_creds()?.euid() == Some(uid) {
        Ok(())
    } else {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}

#[cfg(windows)]
fn socket_name() -> io::Result<String> {
    Ok(format!(
        "giligili.{}.links",
        session_id(std::process::id())?
    ))
}

#[cfg(windows)]
fn session_id(pid: u32) -> io::Result<u32> {
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;

    let mut session = 0;
    if unsafe { ProcessIdToSessionId(pid, &mut session) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(session)
}

#[cfg(windows)]
fn verify_peer(stream: &Stream) -> io::Result<()> {
    let pid = stream
        .peer_creds()?
        .pid()
        .ok_or(io::ErrorKind::PermissionDenied)?;
    if session_id(pid)? == session_id(std::process::id())? {
        Ok(())
    } else {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}

#[cfg(target_os = "linux")]
pub fn register_protocol() -> io::Result<()> {
    use gio_unix::{DesktopAppInfo, prelude::AppInfoExt};

    const HANDLER: &str = "x-scheme-handler/bilibili";
    let _write = super::MIME_ASSOCIATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let path = super::write_desktop_entry("giligili.desktop", "%u", &format!("{HANDLER};"))?;
    let app = DesktopAppInfo::from_filename(path)
        .ok_or_else(|| io::Error::other("系统无法读取 GiliGili 的桌面入口"))?;
    app.set_as_default_for_type(HANDLER)
        .map_err(io::Error::other)
}

#[cfg(windows)]
pub fn register_protocol() -> io::Result<()> {
    use std::ffi::OsString;

    use winreg::{RegKey, enums::HKEY_CURRENT_USER};

    let mut command = OsString::from("\"");
    command.push(env::current_exe()?);
    command.push("\" \"%1\"");
    let (protocol, _) =
        RegKey::predef(HKEY_CURRENT_USER).create_subkey(r"Software\Classes\bilibili")?;
    protocol.set_value("", &"URL:Bilibili Protocol")?;
    protocol.set_value("URL Protocol", &"")?;
    let (open, _) = protocol.create_subkey(r"shell\open\command")?;
    open.set_value("", &command)
}
