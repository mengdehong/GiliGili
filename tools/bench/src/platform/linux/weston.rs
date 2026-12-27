use crate::platform::Display;
use anyhow::{Context, Result, bail, ensure};
use std::{
    env,
    fs::{self, File},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub struct WestonSession {
    runtime_dir: TempDir,
    socket: String,
    width: usize,
    height: usize,
    child: Child,
    stderr_path: PathBuf,
}

impl WestonSession {
    pub fn start(width: usize, height: usize) -> Result<Self> {
        Self::start_with_flag(width, height, "--use-pixman")
    }

    pub fn start_gl(width: usize, height: usize) -> Result<Self> {
        Self::start_with_flag(width, height, "--use-gl")
    }

    fn start_with_flag(width: usize, height: usize, renderer_flag: &str) -> Result<Self> {
        let runtime_dir = tempfile::tempdir().context("创建 weston 运行目录失败")?;
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let socket = format!("giligili-perf-{}-{seq}", std::process::id());
        let stdout_path = runtime_dir.path().join("weston.out");
        let stderr_path = runtime_dir.path().join("weston.err");
        let mut child = Command::new("weston")
            .args([
                "--backend=headless-backend.so",
                renderer_flag,
                "--fake-seat",
                "--no-config",
                &format!("--socket={socket}"),
                &format!("--width={width}"),
                &format!("--height={height}"),
                "--idle-time=0",
            ])
            .env("XDG_RUNTIME_DIR", runtime_dir.path())
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY")
            .env_remove("XAUTHORITY")
            .stdin(Stdio::null())
            .stdout(File::create(&stdout_path)?)
            .stderr(File::create(&stderr_path)?)
            .spawn()
            .context("启动 weston 失败，请先安装 weston 或改用 --display native")?;
        let socket_path = runtime_dir.path().join(&socket);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !socket_path.exists() {
            if let Some(status) = child.try_wait()? {
                let err = fs::read_to_string(&stderr_path).unwrap_or_default();
                bail!("weston 提前退出（{status}）：{}", err.trim());
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                let err = fs::read_to_string(&stderr_path).unwrap_or_default();
                bail!("等待 weston Wayland socket 超时：{}", err.trim());
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(Self {
            runtime_dir,
            socket,
            width,
            height,
            child,
            stderr_path,
        })
    }

    pub fn runtime_dir(&self) -> &Path {
        self.runtime_dir.path()
    }

    pub fn socket(&self) -> &str {
        &self.socket
    }

    pub fn socket_path(&self) -> PathBuf {
        self.runtime_dir.path().join(&self.socket)
    }

    pub fn display(&self) -> Display {
        Display {
            width_px: self.width,
            height_px: self.height,
            logical_width: self.width,
            logical_height: self.height,
            scale: 1.0,
            refresh_hz: None,
        }
    }

    pub fn ensure_alive(&mut self) -> Result<()> {
        if let Some(status) = self.child.try_wait()? {
            let err = fs::read_to_string(&self.stderr_path).unwrap_or_default();
            bail!("weston 合成器在采样期间退出（{status}）：{}", err.trim());
        }
        ensure!(
            self.runtime_dir.path().join(&self.socket).exists(),
            "weston Wayland socket 已消失"
        );
        Ok(())
    }
}

impl Drop for WestonSession {
    fn drop(&mut self) {
        if let Ok(pid) = i32::try_from(self.child.id()) {
            let _ = unsafe { libc::kill(pid, libc::SIGTERM) };
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            match self.child.try_wait() {
                Ok(Some(_)) | Err(_) => return,
                Ok(None) => thread::sleep(Duration::from_millis(20)),
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn detect_native_display() -> Option<&'static str> {
    if wayland_available() {
        Some("wayland")
    } else if env::var_os("DISPLAY").is_some_and(|v| !v.is_empty()) {
        Some("x11")
    } else {
        None
    }
}

fn wayland_available() -> bool {
    let Some(display) = env::var_os("WAYLAND_DISPLAY").filter(|v| !v.is_empty()) else {
        return false;
    };
    let path = PathBuf::from(&display);
    if path.is_absolute() {
        return path.exists();
    }
    env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(|dir| PathBuf::from(dir).join(path))
        .is_some_and(|socket| socket.exists())
}
