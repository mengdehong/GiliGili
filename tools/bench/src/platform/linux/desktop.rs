use super::WestonSession;
use crate::{
    metrics::ProcessIdentity,
    platform::{Display, check_interrupted, wait_until},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use clap::ValueEnum;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use tempfile::TempDir;

pub const DEFAULT_WINDOW_WIDTH: u32 = 1280;
pub const DEFAULT_WINDOW_HEIGHT: u32 = 800;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum DisplayMode {
    #[default]
    Weston,
    Native,
}

pub struct DesktopSession {
    pub runtime_dir: PathBuf,
    pub wayland_display: Option<String>,
    pub niri_socket: Option<PathBuf>,
    pub x11_display: Option<String>,
    pub xauthority: Option<PathBuf>,
    pub dbus_address: Option<String>,
    weston: Option<WestonSession>,
    weston_gl: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowInfo {
    pub id: Option<u64>,
    pub pid: i32,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowPresentedTrace {
    pub elapsed_us: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObservedPlayback {
    pub width: u32,
    pub height: u32,
    pub codec: String,
    pub avc: bool,
    pub danmaku_off: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoQualityPreset {
    Automatic,
    P1080,
    P4k,
}

impl VideoQualityPreset {
    fn json_value(self) -> Value {
        match self {
            Self::Automatic => json!("automatic"),
            Self::P1080 => json!({ "fixed": "P1080" }),
            Self::P4k => json!({ "fixed": "P4k" }),
        }
    }
}

impl DesktopSession {
    pub fn start(mode: DisplayMode) -> Result<Self> {
        let uid = unsafe { libc::geteuid() };
        let runtime_dir = env::var_os("XDG_RUNTIME_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| PathBuf::from(format!("/run/user/{uid}")));

        let dbus_address = env::var_os("DBUS_SESSION_BUS_ADDRESS")
            .filter(|v| !v.is_empty())
            .and_then(|v| v.into_string().ok())
            .or_else(|| {
                let bus = runtime_dir.join("bus");
                bus.exists().then(|| format!("unix:path={}", bus.display()))
            });

        if mode == DisplayMode::Weston {
            let width = DEFAULT_WINDOW_WIDTH as usize;
            let height = DEFAULT_WINDOW_HEIGHT as usize;
            let (weston, weston_gl) = match WestonSession::start_gl(width, height) {
                Ok(session) => (session, true),
                Err(gl_err) => {
                    eprintln!("weston --use-gl 启动失败（{gl_err:#}），回退到 --use-pixman");
                    (WestonSession::start(width, height)?, false)
                }
            };
            let socket_path = weston.socket_path().to_string_lossy().into_owned();
            return Ok(Self {
                runtime_dir,
                wayland_display: Some(socket_path),
                niri_socket: None,
                x11_display: None,
                xauthority: None,
                dbus_address,
                weston: Some(weston),
                weston_gl,
            });
        }

        let niri_socket = env::var_os("NIRI_SOCKET")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.exists())
            .or_else(|| find_niri_socket(&runtime_dir));

        let wayland_display = env::var_os("WAYLAND_DISPLAY")
            .filter(|v| !v.is_empty())
            .and_then(|v| v.into_string().ok())
            .filter(|name| socket_exists(&runtime_dir, name))
            .or_else(|| {
                niri_socket
                    .as_deref()
                    .and_then(wayland_from_niri_socket)
                    .filter(|name| socket_exists(&runtime_dir, name))
            })
            .or_else(|| find_wayland_socket(&runtime_dir));

        let x11_display = env::var_os("DISPLAY")
            .filter(|v| !v.is_empty())
            .and_then(|v| v.into_string().ok())
            .or_else(|| Path::new("/tmp/.X11-unix/X0").exists().then(|| ":0".to_owned()));

        let xauthority = env::var_os("XAUTHORITY")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .or_else(|| {
                env::var_os("HOME")
                    .map(|h| PathBuf::from(h).join(".Xauthority"))
                    .filter(|p| p.is_file())
            });

        ensure!(
            wayland_display.is_some() || x11_display.is_some(),
            "未检测到可用的 Linux 图形会话（Wayland/X11），请使用默认 --display weston"
        );

        Ok(Self {
            runtime_dir,
            wayland_display,
            niri_socket,
            x11_display,
            xauthority,
            dbus_address,
            weston: None,
            weston_gl: false,
        })
    }

    pub fn is_weston(&self) -> bool {
        self.weston.is_some()
    }

    pub fn display_server(&self) -> &'static str {
        if self.weston.is_some() {
            if self.weston_gl {
                "weston-headless-gl"
            } else {
                "weston-headless-pixman"
            }
        } else if self.wayland_display.is_some() {
            "wayland"
        } else {
            "x11"
        }
    }

    pub fn window_mode(&self) -> &'static str {
        if self.weston.is_some() {
            if self.weston_gl {
                "weston-gl"
            } else {
                "weston-pixman"
            }
        } else if self.niri_socket.is_some() {
            "wayland-niri"
        } else if self.wayland_display.is_some() {
            "wayland"
        } else {
            "x11"
        }
    }

    pub fn apply_env(&self, cmd: &mut Command) {
        cmd.env("XDG_RUNTIME_DIR", &self.runtime_dir);
        if let Some(wayland) = &self.wayland_display {
            cmd.env("WAYLAND_DISPLAY", wayland);
        } else {
            cmd.env_remove("WAYLAND_DISPLAY");
        }
        if let Some(display) = &self.x11_display {
            cmd.env("DISPLAY", display);
        } else {
            cmd.env_remove("DISPLAY");
        }
        if let Some(xauth) = &self.xauthority {
            cmd.env("XAUTHORITY", xauth);
        } else {
            cmd.env_remove("XAUTHORITY");
        }
        if let Some(dbus) = &self.dbus_address {
            cmd.env("DBUS_SESSION_BUS_ADDRESS", dbus);
        }
        if let Some(niri) = &self.niri_socket {
            cmd.env("NIRI_SOCKET", niri);
        } else {
            cmd.env_remove("NIRI_SOCKET");
        }
    }

    pub fn primary_display(&self) -> Option<Display> {
        if let Some(weston) = &self.weston {
            return Some(weston.display());
        }
        let sock = self.niri_socket.as_deref()?;
        let response = niri_request(sock, "\"Outputs\"\n").ok()?;
        parse_niri_primary_display(&response)
    }

    pub fn ensure_alive(&mut self) -> Result<()> {
        if let Some(weston) = self.weston.as_mut() {
            weston.ensure_alive()?;
        }
        Ok(())
    }

    pub fn find_window(&self, members: &[ProcessIdentity]) -> Result<Option<WindowInfo>> {
        if members.is_empty() || self.weston.is_some() {
            return Ok(None);
        }
        if let Some(sock) = self.niri_socket.as_deref() {
            let response = niri_request(sock, "\"Windows\"\n")?;
            return Ok(parse_niri_window(&response, members));
        }
        if let Some(window) = hyprland_window(members)? {
            return Ok(Some(window));
        }
        if let Some(window) = sway_window(members)? {
            return Ok(Some(window));
        }
        if self.x11_display.is_some() {
            return x11_window(self, members);
        }
        Ok(None)
    }

    pub fn align_native_window(
        &self,
        window: WindowInfo,
        width: u32,
        height: u32,
    ) -> Result<WindowInfo> {
        let target = [ProcessIdentity { pid: window.pid, started_at_unix_micros: 0 }];
        if let Some(sock) = self.niri_socket.as_deref() {
            let id = window.id.context("Niri 窗口缺少 ID，无法调整尺寸")?;
            let id_str = id.to_string();
            let width_str = width.to_string();
            let height_str = height.to_string();
            niri_action(sock, &["move-window-to-floating", "--id", &id_str])?;
            niri_action(sock, &["set-window-width", "--id", &id_str, &width_str])?;
            niri_action(sock, &["set-window-height", "--id", &id_str, &height_str])?;
            return wait_window_size(width, height, || {
                let response = niri_request(sock, "\"Windows\"\n")?;
                Ok(parse_niri_window(&response, &target))
            });
        }
        if env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            let selector = format!("pid:{}", window.pid);
            let _ = Command::new("hyprctl")
                .args(["dispatch", "setfloating", &selector])
                .stdin(Stdio::null())
                .output();
            let resize = format!("exact {width} {height},{selector}");
            let output = Command::new("hyprctl")
                .args(["dispatch", "resizewindowpixel", &resize])
                .stdin(Stdio::null())
                .output()
                .context("执行 hyprctl 调整窗口尺寸失败")?;
            ensure!(
                output.status.success(),
                "hyprctl 调整窗口尺寸失败：{}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
            return wait_window_size(width, height, || hyprland_window(&target));
        }
        if env::var_os("SWAYSOCK").is_some() {
            let id = window.id.context("Sway 窗口缺少 ID，无法调整尺寸")?;
            let cmd = format!("[con_id={id}] floating enable, resize set {width} {height}");
            let output = Command::new("swaymsg")
                .arg(&cmd)
                .stdin(Stdio::null())
                .output()
                .context("执行 swaymsg 调整窗口尺寸失败")?;
            ensure!(
                output.status.success(),
                "swaymsg 调整窗口尺寸失败：{}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
            return wait_window_size(width, height, || sway_window(&target));
        }
        if self.x11_display.is_some() {
            let id = window.id.context("X11 窗口缺少 ID，无法调整尺寸")?;
            let mut cmd = Command::new("xdotool");
            self.apply_env(&mut cmd);
            let output = cmd
                .args([
                    "windowsize",
                    "--sync",
                    &id.to_string(),
                    &width.to_string(),
                    &height.to_string(),
                ])
                .stdin(Stdio::null())
                .output()
                .context("执行 xdotool 调整窗口尺寸失败")?;
            ensure!(
                output.status.success(),
                "xdotool 调整窗口尺寸失败：{}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
            return wait_window_size(width, height, || x11_window(self, &target));
        }
        ensure!(
            window.width == Some(width) && window.height == Some(height),
            "当前桌面环境无法确认窗口尺寸为 {width}×{height}（实际 {:?}×{:?}）",
            window.width,
            window.height
        );
        Ok(window)
    }

    pub fn mpris_owner_pid(&self) -> Result<Option<i32>> {
        let mut cmd = Command::new("busctl");
        self.apply_env(&mut cmd);
        let output = cmd
            .args([
                "--user",
                "call",
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "GetConnectionUnixProcessID",
                "s",
                "org.mpris.MediaPlayer2.giligili",
            ])
            .stdin(Stdio::null())
            .output()
            .context("执行 busctl 查询 MPRIS 所有者失败")?;
        if !output.status.success() {
            return Ok(None);
        }
        let text = String::from_utf8_lossy(&output.stdout);
        Ok(parse_busctl_u32(&text).and_then(|v| i32::try_from(v).ok()))
    }

    pub fn mpris_playback(&self, members: &[ProcessIdentity]) -> Result<Option<MprisPlayback>> {
        let Some(owner) = self.mpris_owner_pid()? else {
            return Ok(None);
        };
        if !members.iter().any(|m| m.pid == owner) {
            return Ok(None);
        }
        let status = self.mpris_property("PlaybackStatus")?;
        let Some(status) = status.as_deref().and_then(parse_busctl_string) else {
            return Ok(None);
        };
        let position_us = self
            .mpris_property("Position")?
            .as_deref()
            .and_then(parse_busctl_i64)
            .unwrap_or(0);
        Ok(Some(MprisPlayback {
            status,
            position_s: position_us as f64 / 1_000_000.0,
        }))
    }

    fn mpris_property(&self, property: &str) -> Result<Option<String>> {
        let mut cmd = Command::new("busctl");
        self.apply_env(&mut cmd);
        let output = cmd
            .args([
                "--user",
                "get-property",
                "org.mpris.MediaPlayer2.giligili",
                "/org/mpris/MediaPlayer2",
                "org.mpris.MediaPlayer2.Player",
                property,
            ])
            .stdin(Stdio::null())
            .output()
            .with_context(|| format!("读取 MPRIS 属性 {property} 失败"))?;
        if !output.status.success() {
            return Ok(None);
        }
        Ok(Some(String::from_utf8_lossy(&output.stdout).trim().to_owned()))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MprisPlayback {
    pub status: String,
    pub position_s: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub position_s: f64,
    pub at: Instant,
}

impl Progress {
    pub fn verify(&self, end: Self) -> Result<()> {
        let elapsed = end.at.duration_since(self.at).as_secs_f64();
        let advanced = end.position_s - self.position_s;
        ensure!(
            advanced > 0.0 && advanced >= elapsed * 0.85 - 1.0 && advanced <= elapsed * 1.15 + 1.0,
            "采样期间播放进度异常（{elapsed:.1} 秒内前进 {advanced:.1} 秒）"
        );
        Ok(())
    }
}

pub struct IsolatedProfile {
    root: TempDir,
    config_home: PathBuf,
    data_home: PathBuf,
    cache_home: PathBuf,
    state_home: PathBuf,
}

impl IsolatedProfile {
    pub fn create(
        quality: VideoQualityPreset,
        accounts_dir: Option<&Path>,
        window_size: [u32; 2],
    ) -> Result<Self> {
        let root = tempfile::tempdir().context("创建隔离测试配置目录失败")?;
        let config_home = root.path().join("config");
        let data_home = root.path().join("data");
        let cache_home = root.path().join("cache");
        let state_home = root.path().join("state");
        let app_config = config_home.join("giligili");
        let app_data = data_home.join("giligili");
        for dir in [&app_config, &app_data, &cache_home, &state_home] {
            fs::create_dir_all(dir)?;
        }
        let settings = benchmark_settings(quality);
        fs::write(app_config.join("settings.json"), serde_json::to_vec_pretty(&settings)?)?;
        let window = json!({
            "bounds": {
                "origin": { "x": 0.0, "y": 0.0 },
                "size": { "width": f64::from(window_size[0]), "height": f64::from(window_size[1]) }
            },
            "maximized": false
        });
        fs::write(app_config.join("window.json"), serde_json::to_vec(&window)?)?;
        if let Some(src_dir) = accounts_dir {
            let src_db = src_dir.join("accounts.sqlite3");
            ensure!(
                src_db.is_file(),
                "未找到登录账号数据库 {}，请先在 GiliGili 登录账号或通过 --accounts-from 指定目录",
                src_db.display()
            );
            fs::copy(&src_db, app_data.join("accounts.sqlite3"))
                .with_context(|| format!("复制 {}", src_db.display()))?;
            for suffix in ["-wal", "-shm"] {
                let extra = src_dir.join(format!("accounts.sqlite3{suffix}"));
                if extra.is_file() {
                    let _ = fs::copy(&extra, app_data.join(format!("accounts.sqlite3{suffix}")));
                }
            }
        }
        Ok(Self {
            root,
            config_home,
            data_home,
            cache_home,
            state_home,
        })
    }

    pub fn apply_env(&self, cmd: &mut Command) {
        cmd.env("HOME", self.root.path())
            .env("XDG_CONFIG_HOME", &self.config_home)
            .env("XDG_DATA_HOME", &self.data_home)
            .env("XDG_CACHE_HOME", &self.cache_home)
            .env("XDG_STATE_HOME", &self.state_home);
    }

    pub fn trace_path(&self) -> PathBuf {
        self.root.path().join("stderr.log")
    }
}

pub fn benchmark_settings(quality: VideoQualityPreset) -> Value {
    json!({
        "auto_check_updates": false,
        "watch_sync_enabled": false,
        "media": {
            "video_quality": quality.json_value(),
            "codecs": ["Avc", "Hevc", "Av1"],
            "hardware": "auto",
            "hdr": "off",
            "interpolation": {
                "enabled": false,
                "engine": "auto",
                "quality": "adaptive"
            },
            "volume": {
                "balance": false,
                "level": 1,
                "limit": 100
            },
            "system_media": {
                "enabled": true,
                "hide_metadata": false,
                "track_buttons": "episodes",
                "pause_on_disconnect": false
            }
        },
        "danmaku": {
            "enabled": false
        }
    })
}

pub fn default_accounts_dir() -> Option<PathBuf> {
    let candidate = if let Some(dir) = env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    {
        dir.join("giligili")
    } else {
        PathBuf::from(env::var_os("HOME")?).join(".local/share/giligili")
    };
    candidate.join("accounts.sqlite3").is_file().then_some(candidate)
}

pub fn resolve_accounts_dir(explicit: Option<&Path>) -> Result<Option<PathBuf>> {
    if let Some(dir) = explicit {
        let db = dir.join("accounts.sqlite3");
        ensure!(db.is_file(), "未找到指定的账号数据库 {}", db.display());
        return Ok(Some(dir.to_path_buf()));
    }
    Ok(default_accounts_dir())
}

pub fn parse_window_presented(trace: &str) -> Option<WindowPresentedTrace> {
    trace.lines().find_map(|line| {
        let rest = line.strip_prefix("giligili.startup ")?;
        let mut presented = false;
        let mut elapsed_us = None;
        let mut width = None;
        let mut height = None;
        for token in rest.split_ascii_whitespace() {
            if token == "stage=WindowPresented" {
                presented = true;
            } else if let Some(v) = token.strip_prefix("elapsed_us=") {
                elapsed_us = v.parse::<u64>().ok();
            } else if let Some(v) = token.strip_prefix("width=") {
                width = v.parse::<u32>().ok();
            } else if let Some(v) = token.strip_prefix("height=") {
                height = v.parse::<u32>().ok();
            }
        }
        presented
            .then_some(elapsed_us)
            .flatten()
            .map(|elapsed_us| WindowPresentedTrace { elapsed_us, width, height })
    })
}

pub fn parse_playback_trace(trace: &str) -> Option<ObservedPlayback> {
    trace.lines().rev().find_map(|line| {
        let rest = line.strip_prefix("giligili.playback ")?;
        let mut resolution = None;
        let mut codec = None;
        let mut danmaku_off = None;
        for token in rest.split_ascii_whitespace() {
            if let Some(res) = token.strip_prefix("resolution=")
                && let Some((w, h)) = res.split_once('x')
                && let (Ok(w), Ok(h)) = (w.parse::<u32>(), h.parse::<u32>())
            {
                resolution = Some((w, h));
            } else if let Some(c) = token.strip_prefix("codec=") {
                codec = Some(c.to_owned());
            } else if let Some(dm) = token.strip_prefix("danmaku=") {
                danmaku_off = match dm {
                    "off" => Some(true),
                    "on" => Some(false),
                    _ => None,
                };
            }
        }
        let ((width, height), codec, danmaku_off) = (resolution?, codec?, danmaku_off?);
        let upper = codec.to_ascii_uppercase();
        let avc = matches!(upper.as_str(), "H264" | "H.264" | "AVC" | "AVC1");
        Some(ObservedPlayback { width, height, codec, avc, danmaku_off })
    })
}

pub fn has_wayland_first_commit(trace: &str) -> bool {
    let mut attached = false;
    for line in trace.lines() {
        let is_surface = line.contains("wl_surface#") || line.contains("wl_surface@");
        if is_surface && line.contains(".attach(") && !line.contains(".attach(nil") {
            attached = true;
        } else if attached && is_surface && line.contains(".commit()") {
            return true;
        }
    }
    false
}

fn socket_exists(runtime_dir: &Path, name: &str) -> bool {
    let path = PathBuf::from(name);
    if path.is_absolute() {
        path.exists()
    } else {
        runtime_dir.join(path).exists()
    }
}

fn find_niri_socket(runtime_dir: &Path) -> Option<PathBuf> {
    let mut sockets: Vec<PathBuf> = fs::read_dir(runtime_dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("niri.") && n.ends_with(".sock"))
        })
        .collect();
    sockets.sort();
    sockets.into_iter().next()
}

fn wayland_from_niri_socket(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    let inner = name.strip_prefix("niri.")?.strip_suffix(".sock")?;
    let (wayland, _) = inner.rsplit_once('.')?;
    (!wayland.is_empty()).then(|| wayland.to_owned())
}

fn find_wayland_socket(runtime_dir: &Path) -> Option<String> {
    let mut sockets: Vec<String> = fs::read_dir(runtime_dir)
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| {
            name.starts_with("wayland-") && !name.ends_with(".lock") && !name.contains("agent")
        })
        .collect();
    sockets.sort();
    sockets.into_iter().next()
}

fn niri_request(sock: &Path, payload: &str) -> Result<String> {
    let mut stream =
        UnixStream::connect(sock).with_context(|| format!("连接 Niri socket {}", sock.display()))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(payload.as_bytes())?;
    stream.flush()?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    if line.trim().is_empty() {
        bail!("Niri IPC 返回空响应");
    }
    Ok(line)
}

#[derive(Deserialize)]
struct NiriWindowsReply {
    #[serde(rename = "Ok")]
    ok: Option<NiriWindowsPayload>,
}

#[derive(Deserialize)]
struct NiriWindowsPayload {
    #[serde(rename = "Windows")]
    windows: Vec<NiriWindow>,
}

#[derive(Deserialize)]
struct NiriWindow {
    id: u64,
    pid: Option<i32>,
    layout: Option<NiriWindowLayout>,
}

#[derive(Deserialize)]
struct NiriWindowLayout {
    window_size: Option<[u32; 2]>,
}

pub fn parse_niri_window(response: &str, members: &[ProcessIdentity]) -> Option<WindowInfo> {
    let parsed: NiriWindowsReply = serde_json::from_str(response).ok()?;
    let windows = parsed.ok?.windows;
    windows.into_iter().find_map(|w| {
        let pid = w.pid?;
        if !members.iter().any(|m| m.pid == pid) {
            return None;
        }
        let (width, height) = w
            .layout
            .and_then(|l| l.window_size)
            .map_or((None, None), |[w, h]| (Some(w), Some(h)));
        Some(WindowInfo { id: Some(w.id), pid, width, height })
    })
}

pub fn parse_niri_primary_display(response: &str) -> Option<Display> {
    let parsed: Value = serde_json::from_str(response).ok()?;
    let outputs = parsed.get("Ok")?.get("Outputs")?.as_object()?;
    let mut chosen = None;
    for output in outputs.values() {
        let logical = output.get("logical")?;
        let x = logical.get("x").and_then(Value::as_i64).unwrap_or(i64::MAX);
        let y = logical.get("y").and_then(Value::as_i64).unwrap_or(i64::MAX);
        let logical_width = usize::try_from(logical.get("width")?.as_u64()?).ok()?;
        let logical_height = usize::try_from(logical.get("height")?.as_u64()?).ok()?;
        let scale = logical.get("scale").and_then(Value::as_f64).unwrap_or(1.0);
        let current_mode = output
            .get("current_mode")
            .and_then(Value::as_u64)
            .and_then(|idx| usize::try_from(idx).ok());
        let mode = current_mode.and_then(|idx| output.get("modes")?.as_array()?.get(idx));
        let width_px = mode
            .and_then(|m| m.get("width"))
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or_else(|| (logical_width as f64 * scale).round() as usize);
        let height_px = mode
            .and_then(|m| m.get("height"))
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or_else(|| (logical_height as f64 * scale).round() as usize);
        let refresh_hz = mode
            .and_then(|m| m.get("refresh_rate"))
            .and_then(Value::as_u64)
            .map(|milli| milli as f64 / 1000.0);
        let display = Display {
            width_px,
            height_px,
            logical_width,
            logical_height,
            scale,
            refresh_hz,
        };
        if x == 0 && y == 0 {
            return Some(display);
        }
        if chosen.is_none() {
            chosen = Some(display);
        }
    }
    chosen
}

fn hyprland_window(members: &[ProcessIdentity]) -> Result<Option<WindowInfo>> {
    if env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return Ok(None);
    }
    let output = Command::new("hyprctl")
        .args(["clients", "-j"])
        .stdin(Stdio::null())
        .output()?;
    if !output.status.success() {
        return Ok(None);
    }
    let clients: Vec<Value> = serde_json::from_slice(&output.stdout)?;
    Ok(clients.into_iter().find_map(|c| {
        if c.get("mapped").and_then(Value::as_bool) != Some(true) {
            return None;
        }
        let pid = i32::try_from(c.get("pid")?.as_i64()?).ok()?;
        if !members.iter().any(|m| m.pid == pid) {
            return None;
        }
        let size = c.get("size").and_then(Value::as_array);
        let width = size
            .and_then(|s| s.first())
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok());
        let height = size
            .and_then(|s| s.get(1))
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok());
        Some(WindowInfo { id: None, pid, width, height })
    }))
}

fn sway_window(members: &[ProcessIdentity]) -> Result<Option<WindowInfo>> {
    if env::var_os("SWAYSOCK").is_none() {
        return Ok(None);
    }
    let output = Command::new("swaymsg")
        .args(["-t", "get_tree"])
        .stdin(Stdio::null())
        .output()?;
    if !output.status.success() {
        return Ok(None);
    }
    let root: Value = serde_json::from_slice(&output.stdout)?;
    Ok(find_sway_node(&root, members))
}

fn find_sway_node(node: &Value, members: &[ProcessIdentity]) -> Option<WindowInfo> {
    if let Some(pid) = node
        .get("pid")
        .and_then(Value::as_i64)
        .and_then(|v| i32::try_from(v).ok())
        && node.get("visible").and_then(Value::as_bool) == Some(true)
        && members.iter().any(|m| m.pid == pid)
    {
        let rect = node.get("rect");
        let width = rect
            .and_then(|r| r.get("width"))
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok());
        let height = rect
            .and_then(|r| r.get("height"))
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok());
        return Some(WindowInfo {
            id: node.get("id").and_then(Value::as_u64),
            pid,
            width,
            height,
        });
    }
    for key in ["nodes", "floating_nodes"] {
        if let Some(children) = node.get(key).and_then(Value::as_array) {
            for child in children {
                if let Some(found) = find_sway_node(child, members) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn x11_window(session: &DesktopSession, members: &[ProcessIdentity]) -> Result<Option<WindowInfo>> {
    for member in members {
        let mut cmd = Command::new("xdotool");
        session.apply_env(&mut cmd);
        let output = cmd
            .args(["search", "--onlyvisible", "--pid", &member.pid.to_string()])
            .stdin(Stdio::null())
            .output();
        if let Ok(output) = output
            && output.status.success()
            && let Some(first) = String::from_utf8_lossy(&output.stdout).lines().next()
            && let Ok(wid) = first.trim().parse::<u64>()
        {
            let (width, height) = x11_window_geometry(session, wid);
            return Ok(Some(WindowInfo { id: Some(wid), pid: member.pid, width, height }));
        }
    }
    Ok(None)
}

fn x11_window_geometry(session: &DesktopSession, wid: u64) -> (Option<u32>, Option<u32>) {
    let mut cmd = Command::new("xdotool");
    session.apply_env(&mut cmd);
    let Ok(output) = cmd
        .args(["getwindowgeometry", "--shell", &wid.to_string()])
        .stdin(Stdio::null())
        .output()
    else {
        return (None, None);
    };
    if !output.status.success() {
        return (None, None);
    }
    parse_x11_geometry(&String::from_utf8_lossy(&output.stdout))
}

pub fn parse_x11_geometry(output: &str) -> (Option<u32>, Option<u32>) {
    let mut width = None;
    let mut height = None;
    for line in output.lines() {
        if let Some(v) = line.strip_prefix("WIDTH=") {
            width = v.trim().parse().ok();
        } else if let Some(v) = line.strip_prefix("HEIGHT=") {
            height = v.trim().parse().ok();
        }
    }
    (width, height)
}

fn niri_action(sock: &Path, args: &[&str]) -> Result<()> {
    let output = Command::new("niri")
        .env("NIRI_SOCKET", sock)
        .args(["msg", "action"])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .context("执行 niri msg action 失败")?;
    ensure!(
        output.status.success(),
        "niri msg action {:?} 失败：{}",
        args,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

fn wait_window_size(
    width: u32,
    height: u32,
    mut query: impl FnMut() -> Result<Option<WindowInfo>>,
) -> Result<WindowInfo> {
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut last: Option<WindowInfo> = None;
    while Instant::now() < deadline {
        check_interrupted()?;
        if let Ok(Some(current)) = query() {
            if current.width == Some(width) && current.height == Some(height) {
                return Ok(current);
            }
            last = Some(current);
        }
        wait_until(Instant::now() + Duration::from_millis(25))?;
    }
    match last {
        Some(win) => bail!("窗口尺寸未对齐到 {width}×{height}（实际 {:?}×{:?}）", win.width, win.height),
        None => bail!("调整窗口尺寸后未检测到目标窗口"),
    }
}

pub fn parse_busctl_u32(output: &str) -> Option<u32> {
    let trimmed = output.trim();
    trimmed.strip_prefix("u ")?.trim().parse().ok()
}

pub fn parse_busctl_i64(output: &str) -> Option<i64> {
    let trimmed = output.trim();
    trimmed.strip_prefix("x ")?.trim().parse().ok()
}

pub fn parse_busctl_string(output: &str) -> Option<String> {
    let rest = output.trim().strip_prefix("s ")?.trim();
    serde_json::from_str::<String>(rest)
        .ok()
        .or_else(|| Some(rest.trim_matches('"').to_owned()))
}

pub fn detect_binary_version(binary: &Path) -> Result<String> {
    let canonical = binary.canonicalize().unwrap_or_else(|_| binary.to_path_buf());
    if canonical == Path::new("/usr/bin/giligili")
        && let Ok(output) = Command::new("pacman").args(["-Q", "giligili-bin"]).output()
        && output.status.success()
        && let Some(ver) = String::from_utf8_lossy(&output.stdout).split_whitespace().nth(1)
    {
        return Ok(ver.split('-').next().unwrap_or(ver).to_owned());
    }
    Err(anyhow!("无法自动识别版本，请通过 --version-label 指定版本号"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_niri_windows_and_outputs() {
        let members = [ProcessIdentity { pid: 4242, started_at_unix_micros: 100 }];
        let json = r#"{"Ok":{"Windows":[{"id":12,"pid":999,"layout":{"window_size":[800,600]}},{"id":77,"pid":4242,"layout":{"window_size":[1280,800]}}]}}"#;
        assert_eq!(
            parse_niri_window(json, &members),
            Some(WindowInfo {
                id: Some(77),
                pid: 4242,
                width: Some(1280),
                height: Some(800),
            })
        );

        let outputs = r#"{"Ok":{"Outputs":{"DP-1":{"modes":[{"width":3840,"height":2160,"refresh_rate":60000}],"current_mode":0,"logical":{"x":0,"y":0,"width":2560,"height":1440,"scale":1.5}}}}}"#;
        let display = parse_niri_primary_display(outputs);
        assert!(display.is_some());
        if let Some(d) = display {
            assert_eq!(d.width_px, 3840);
            assert_eq!(d.height_px, 2160);
            assert_eq!(d.logical_width, 2560);
            assert_eq!(d.logical_height, 1440);
            assert_eq!(d.scale, 1.5);
            assert_eq!(d.refresh_hz, Some(60.0));
        }
    }

    #[test]
    fn parses_window_presented_playback_trace_and_wayland_commit() {
        assert_eq!(
            parse_window_presented(
                "other\ngiligili.startup stage=WindowPresented elapsed_us=142500 width=1280 height=800\n"
            ),
            Some(WindowPresentedTrace {
                elapsed_us: 142_500,
                width: Some(1280),
                height: Some(800),
            })
        );
        assert_eq!(
            parse_window_presented("giligili.startup stage=WindowPresented elapsed_us=99000\n"),
            Some(WindowPresentedTrace { elapsed_us: 99_000, width: None, height: None })
        );

        let trace = "\
giligili.playback resolution=1920x1080 codec=hevc danmaku=on
giligili.playback resolution=3840x2160 codec=h264 danmaku=off
";
        assert_eq!(
            parse_playback_trace(trace),
            Some(ObservedPlayback {
                width: 3840,
                height: 2160,
                codec: "h264".into(),
                avc: true,
                danmaku_off: true,
            })
        );
        let hevc =
            parse_playback_trace("giligili.playback resolution=3840x2160 codec=hevc danmaku=off\n");
        assert!(hevc.as_ref().is_some_and(|p| !p.avc && p.danmaku_off));

        assert!(!has_wayland_first_commit("[1.0] wl_surface#20.commit()\n"));
        assert!(has_wayland_first_commit(
            "[05:11:21.325236] {mesa vk display queue}  -> wl_surface#20.attach(wl_buffer#50, 0, 0)\n\
             [05:11:21.325242] {mesa vk display queue}  -> wl_surface#20.commit()\n"
        ));
        assert!(has_wayland_first_commit(
            "[1.0] wl_surface@12.attach(wl_buffer@20, 0, 0)\n[1.1] wl_surface@12.commit()\n"
        ));
    }

    #[test]
    fn parses_busctl_values_and_wayland_socket_from_niri() {
        assert_eq!(parse_busctl_u32("u 12345\n"), Some(12345));
        assert_eq!(parse_busctl_i64("x 15250000\n"), Some(15_250_000));
        assert_eq!(parse_busctl_string("s \"Playing\"\n"), Some("Playing".into()));
        assert_eq!(
            wayland_from_niri_socket(Path::new("/run/user/1000/niri.wayland-1.8230.sock")),
            Some("wayland-1".into())
        );
    }

    #[test]
    fn generates_avc_danmaku_off_settings_and_verifies_progress() {
        let p1080 = benchmark_settings(VideoQualityPreset::P1080);
        assert_eq!(p1080["media"]["video_quality"], json!({ "fixed": "P1080" }));
        assert_eq!(p1080["media"]["codecs"], json!(["Avc", "Hevc", "Av1"]));
        assert_eq!(p1080["media"]["hdr"], json!("off"));
        assert_eq!(p1080["danmaku"]["enabled"], json!(false));

        let p4k = benchmark_settings(VideoQualityPreset::P4k);
        assert_eq!(p4k["media"]["video_quality"], json!({ "fixed": "P4k" }));

        let start = Instant::now();
        let before = Progress { position_s: 10.0, at: start };
        assert!(
            before
                .verify(Progress {
                    position_s: 25.0,
                    at: start + Duration::from_secs(15)
                })
                .is_ok()
        );
        assert!(
            before
                .verify(Progress {
                    position_s: 10.0,
                    at: start + Duration::from_secs(15)
                })
                .is_err()
        );
        assert!(
            before
                .verify(Progress {
                    position_s: 60.0,
                    at: start + Duration::from_secs(15)
                })
                .is_err()
        );
    }

    #[test]
    fn parses_x11_geometry_and_validates_explicit_accounts_dir() -> Result<()> {
        assert_eq!(
            parse_x11_geometry("WINDOW=12345\nX=0\nY=0\nWIDTH=1280\nHEIGHT=800\nSCREEN=0\n"),
            (Some(1280), Some(800))
        );
        let dir = tempfile::tempdir()?;
        assert!(resolve_accounts_dir(Some(dir.path())).is_err());
        fs::write(dir.path().join("accounts.sqlite3"), b"")?;
        assert_eq!(resolve_accounts_dir(Some(dir.path()))?, Some(dir.path().to_path_buf()));
        Ok(())
    }
}
