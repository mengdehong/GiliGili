use super::{mobile, parse};
use anyhow::{Context, Result, ensure, bail};
use clap::Args;
use serde_json::{json, Value};
use std::{
    cell::{RefCell, OnceCell},
    collections::BTreeMap,
    env,
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

pub(in crate::perf) const PACKAGE: &str = "io.github.giligili";
pub(in crate::perf) const ACTIVITY: &str = "io.github.giligili/com.longbridge.nsh.MainActivity";
const MAX_OUTPUT: usize = 4 * 1024 * 1024;

#[derive(Args)]
pub(in crate::perf) struct Target {
    #[arg(
        long,
        conflicts_with = "ace3",
        help = "GiliGili 模拟器序列号，例如 emulator-5588"
    )]
    pub serial: Option<String>,
    #[arg(long, help = "通过 USB 连接的 Ace 3（PJE110）")]
    pub ace3: bool,
    #[arg(long)]
    pub adb_port: Option<u16>,
}

#[derive(Default)]
struct Stats {
    calls: u64,
    elapsed: Duration,
    failures: BTreeMap<&'static str, u64>,
}

pub(in crate::perf) struct Device {
    pub(super) adb: PathBuf,
    port: u16,
    serial: Option<String>,
    label: OnceCell<String>,
    stats: RefCell<Stats>,
    cleanup: bool,
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

pub(in crate::perf) fn valid_serial(s: &str) -> bool {
    s.strip_prefix("emulator-").is_some_and(digits)
}

pub(super) fn allowed_url(url: &str) -> bool {
    let Some(url) = url.strip_prefix("https://").filter(|_| url.len() <= 2048) else {
        return false;
    };
    let (host, path) = url.split_once('/').unwrap_or((url, ""));
    matches!(
        host.to_ascii_lowercase().as_str(),
        "bilibili.com"
            | "www.bilibili.com"
            | "m.bilibili.com"
            | "t.bilibili.com"
            | "space.bilibili.com"
            | "live.bilibili.com"
            | "b23.tv"
            | "bili22.cn"
            | "bili23.cn"
            | "bili33.cn"
            | "bili2233.cn"
    ) && path
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || b"._~/%-".contains(&c))
}

impl Device {
    pub(in crate::perf) fn new(target: &Target) -> Result<Self> {
        ensure!(
            matches!((&target.serial, target.ace3), (None, true))
                || (!target.ace3 && target.serial.as_deref().is_some_and(valid_serial)),
            "必须指定 --serial emulator-数字 或 --ace3"
        );
        let port = match target.adb_port {
            Some(p) => p,
            None => match env::var("GILIGILI_ADB_PORT") {
                Ok(p) => p.parse().context("无效的 ADB 端口")?,
                Err(_) if target.ace3 => 5037,
                Err(_) => 5097,
            },
        };
        ensure!(port > 0, "无效的 ADB 端口");
        let adb = PathBuf::from(".mobile/toolchains/sdk/platform-tools/adb");
        Ok(Self {
            adb: if adb.is_file() { adb } else { "adb".into() },
            port,
            serial: target.serial.clone(),
            label: OnceCell::new(),
            stats: RefCell::default(),
            cleanup: false,
        })
    }

    pub(in crate::perf) fn command(&self) -> Command {
        let mut cmd = Command::new(&self.adb);
        cmd.arg("-P").arg(self.port.to_string()).env_remove("ADB_SERVER_SOCKET");
        if let Some(serial) = &self.serial {
            let runtime =
                std::path::absolute(".mobile/runtime").unwrap_or_else(|_| ".mobile/runtime".into());
            cmd.args(["-s", serial])
                .env("HOME", runtime.join("home"))
                .env("ANDROID_USER_HOME", runtime.join("android"));
        } else {
            cmd.arg("-d");
        }
        cmd
    }

    pub(in crate::perf) fn cleanup_mode(&mut self) {
        self.cleanup = true;
    }

    pub(in crate::perf) fn collector(&self) -> Value {
        let stats = self.stats.borrow();
        json!({"adb_calls":stats.calls,"adb_command_seconds":stats.elapsed.as_secs_f64(),
        "failures":stats.failures,"output_limit_bytes":MAX_OUTPUT})
    }

    fn execute(&self, args: &[&str]) -> Result<String> {
        let start = Instant::now();
        let capture = if self.cleanup || args.starts_with(&["reverse", "--remove"]) {
            mobile::capture_cleanup
        } else {
            mobile::capture
        };
        let output = capture(self.command().args(args), Duration::from_secs(15), MAX_OUTPUT);
        let mut stats = self.stats.borrow_mut();
        stats.calls += 1;
        stats.elapsed += start.elapsed();
        match output {
            Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
            Err(error) => {
                let status = match error.to_string().as_str() {
                    "output_limit" => "output_limit",
                    "timeout" => "timeout",
                    "nonzero" => "denied_or_unavailable",
                    "interrupted" => "interrupted",
                    _ => "command_failed",
                };
                *stats.failures.entry(status).or_default() += 1;
                bail!("ADB 调用失败 ({status})")
            }
        }
    }

    pub(in crate::perf) fn capture(&self, args: &[&str]) -> Result<String> {
        let allowed = match args {
            ["shell", "dumpsys window | grep -F mCurrentFocus="]
            | ["exec-out", "uiautomator", "dump", "/dev/tty"] => true,
            ["shell", "input", "keyevent", keys @ ..] => {
                (1..=30).contains(&keys.len())
                    && keys.iter().all(|k| matches!(*k, "4" | "21" | "126" | "127" | "224"))
            }
            ["shell", "input", "tap", x, y] => [x, y]
                .iter()
                .all(|v| digits(v) && v.parse::<u16>().is_ok_and(|n| n <= 16384)),
            ["shell", line] => line
                .strip_prefix("read now idle < /proc/uptime && echo $now && cat /proc/")
                .and_then(|s| s.strip_suffix("/stat"))
                .is_some_and(digits),
            _ => false,
        };
        ensure!(allowed, "拒绝未列入许可范围的设备操作");
        self.execute(args)
    }

    pub(in crate::perf) fn read(&self, args: &[&str]) -> String {
        match args {
            ["shell", "getprop", "ro.build.version.sdk"]
            | ["shell", "getconf", "CLK_TCK" | "_NPROCESSORS_ONLN"]
            | ["shell", "pidof", PACKAGE]
            | ["shell", "cat", "/proc/uptime"]
            | ["shell", "dumpsys", "gfxinfo", PACKAGE, "framestats"]
            | ["shell", "dumpsys", "meminfo" | "package", PACKAGE]
            | ["shell", "dumpsys", "meminfo", "--local", PACKAGE]
            | ["shell", "dumpsys", "cpuinfo" | "thermalservice" | "display" | "power"]
            | ["shell", "dumpsys", "SurfaceFlinger", "--latency"]
            | ["shell", "dumpsys", "activity", "activities", PACKAGE] => {
                self.execute(args).unwrap_or_default()
            }
            _ => String::new(),
        }
    }

    pub(in crate::perf) fn verify(&self) -> Result<String> {
        ensure!(self.execute(&["get-state"])?.trim() == "device", "Android 设备未就绪");
        let label = if self.serial.is_some() {
            let output = self.execute(&["emu", "avd", "name"])?;
            let mut lines = output.lines().map(str::trim);
            let name = lines.next().unwrap_or_default();
            ensure!(
                matches!(name, "GiliGiliPhone" | "GiliGiliTablet" | "GiliGiliTV")
                    && lines.all(|v| matches!(v, "" | "OK")),
                "非 GiliGili 模拟器"
            );
            name.to_owned()
        } else {
            ensure!(
                self.execute(&["shell", "getprop", "ro.product.model"])?.trim() == "PJE110",
                "非指定测试设备"
            );
            "PJE110".to_owned()
        };
        ensure!(*self.label.get_or_init(|| label.clone()) == label, "测试期间设备发生变化");
        Ok(label)
    }

    pub(in crate::perf) fn pid(&self) -> Option<u32> {
        self.read(&["shell", "pidof", PACKAGE])
            .trim()
            .parse()
            .ok()
            .filter(|&pid| pid > 0)
    }
    pub(in crate::perf) fn tick_hz(&self) -> Option<u64> {
        self.read(&["shell", "getconf", "CLK_TCK"])
            .trim()
            .parse()
            .ok()
            .filter(|&hz| hz > 0)
    }
    pub(super) fn process(&self, pid: u32) -> Option<(u64, u64)> {
        parse::parse_proc(&self.execute(&["shell", "cat", &format!("/proc/{pid}/stat")]).ok()?)
    }
    pub(super) fn top(&self, pid: u32) -> Option<f64> {
        parse::top(
            &self
                .execute(&["shell", "top", "-b", "-n", "1", "-p", &pid.to_string()])
                .ok()?,
            pid,
        )
    }
    pub(super) fn state(&self, exists: bool) -> Value {
        parse::state(
            &self.read(&["shell", "dumpsys", "power"]),
            &self.read(&["shell", "dumpsys", "activity", "activities", PACKAGE]),
            exists,
        )
    }
    pub(super) fn refresh(&self) -> Value {
        let sf = self.read(&["shell", "dumpsys", "SurfaceFlinger", "--latency"]);
        let refresh = parse::parse_refresh(&sf, "");
        if refresh["hz"].is_null() {
            parse::parse_refresh(&sf, &self.read(&["shell", "dumpsys", "display"]))
        } else {
            refresh
        }
    }
    pub(super) fn thermal(&self) -> Value {
        parse::parse_thermal(&self.read(&["shell", "dumpsys", "thermalservice"]))
    }

    pub(in crate::perf) fn start(&self, recreate: bool) -> Result<Value> {
        self.verify()?;
        let mut args = vec!["shell", "am", "start", "-W", "-n", ACTIVITY];
        if recreate {
            args.extend(["-f", "0x10008000"]);
        }
        Ok(parse::start(&self.execute(&args)?))
    }

    pub(super) fn start_url(&self, url: &str) -> Result<()> {
        ensure!(allowed_url(url), "拒绝非许可播放地址");
        self.verify()?;
        self.execute(&[
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            ACTIVITY,
            "-a",
            "android.intent.action.VIEW",
            "-d",
            url,
        ])?;
        Ok(())
    }

    pub(in crate::perf) fn stop(&self) -> Result<()> {
        self.verify()?;
        self.execute(&["shell", "am", "force-stop", PACKAGE])?;
        ensure!(self.pid().is_none(), "未能停止测试应用");
        Ok(())
    }

    pub(super) fn reverse<T>(&self, port: u16, run: impl FnOnce() -> Result<T>) -> Result<T> {
        ensure!(port >= 1024, "无效的反向代理端口");
        self.verify()?;
        let spec = format!("tcp:{port}");
        self.execute(&["reverse", &spec, &spec])?;
        let value = run();
        self.execute(&["reverse", "--remove", &spec])?;
        value
    }

    pub(in crate::perf) fn logs(&self, pid: u32) -> String {
        self.execute(&[
            "logcat",
            "-d",
            "-b",
            "main",
            "-v",
            "epoch",
            "--pid",
            &pid.to_string(),
            "-t",
            "500",
            "GiliGiliMedia:I",
            "nsh:I",
            "*:S",
        ])
        .unwrap_or_default()
    }

    pub(super) fn launch_log(&self, pid: u32) -> String {
        self.execute(&[
            "logcat",
            "-d",
            "-b",
            "main",
            "-v",
            "raw",
            "--pid",
            &pid.to_string(),
            "-t",
            "2000",
            "GiliGiliLaunch:I",
            "*:S",
        ])
        .unwrap_or_default()
    }
}
