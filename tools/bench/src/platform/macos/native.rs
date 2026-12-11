use anyhow::{Context, Result, ensure};
use std::{
    path::{Path, PathBuf},
    process::{Child, Command},
};

pub struct Helpers {
    pub window: PathBuf,
    pub power: PowerProbe,
}

impl Helpers {
    pub fn build(out: &Path, power: bool) -> Result<Self> {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/platform/macos/native");
        let window = out.join("window-probe");
        compile(
            "swiftc",
            &["-O", "-parse-as-library"],
            &[
                &source.join("window.swift"),
                &source.join("fullscreen.swift"),
                &source.join("online.swift"),
                &source.join("piliplus.swift"),
                &source.join("chrome.swift"),
                &source.join("../../../danmaku_mask/native.swift"),
            ],
            &window,
        )?;
        Ok(Self { window, power: PowerProbe::build(out, power) })
    }
}

pub struct PowerProbe {
    pub path: Option<PathBuf>,
    pub error: Option<String>,
}

impl PowerProbe {
    pub fn build(out: &Path, power: bool) -> Self {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/platform/macos/native");
        let power_path = out.join("ioreport-probe");
        let result = power
            .then(|| {
                compile(
                    "clang",
                    &[
                        "-Wall",
                        "-Wextra",
                        "-O2",
                        "-framework",
                        "IOKit",
                        "-framework",
                        "CoreFoundation",
                        "-lIOReport",
                    ],
                    &[&source.join("power.c")],
                    &power_path,
                )
            })
            .transpose();
        let (power, power_error) = match result {
            Ok(path) => (path.map(|_| power_path), None),
            Err(error) => (None, Some(format!("{error:#}"))),
        };
        Self { path: power, error: power_error }
    }
}

pub(super) fn compile(tool: &str, args: &[&str], sources: &[&Path], output: &Path) -> Result<()> {
    let result = Command::new("xcrun")
        .arg(tool)
        .args(args)
        .args(sources)
        .arg("-o")
        .arg(output)
        .output()
        .with_context(|| format!("run xcrun {tool}"))?;
    ensure!(
        result.status.success(),
        "compile {tool}: {}",
        String::from_utf8_lossy(&result.stderr).trim()
    );
    Ok(())
}

pub fn host_clock_ns() -> u64 {
    clock_ns(libc::CLOCK_UPTIME_RAW)
}

pub fn thread_cpu_ns() -> u64 {
    clock_ns(libc::CLOCK_THREAD_CPUTIME_ID)
}

fn clock_ns(clock: libc::clockid_t) -> u64 {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    if unsafe { libc::clock_gettime(clock, &mut time) } != 0 {
        return 0;
    }
    time.tv_sec as u64 * 1_000_000_000 + time.tv_nsec as u64
}

pub struct Managed(pub Child);

impl Drop for Managed {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
