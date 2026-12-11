use super::{
    Macos,
    commands::{bounded, first_line, status_detail},
    footprint,
    windows::{primary_display, screen_capture_access},
};
use crate::{
    adapters::presets::{INSTALLED_PRESETS, TargetAdapter},
    metrics::{FootprintReading, ProcessIdentity},
    platform::{Environment, EnvironmentProbe, Gpu, WindowObserver},
};
use anyhow::{Result, ensure};
use serde_json::Value;
use std::{
    ffi::CStr,
    process::{Command, Output},
    time::Duration,
};

const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
}

impl EnvironmentProbe for Macos {
    fn snapshot(&self) -> Environment {
        let displays = display_profile();
        Environment {
            os: "macOS".into(),
            os_version: read("/usr/bin/sw_vers", &["-productVersion"]),
            os_build: read("/usr/bin/sw_vers", &["-buildVersion"]),
            machine: sysctl("hw.model"),
            chip: sysctl("machdep.cpu.brand_string"),
            cpu_physical_cores: sysctl("hw.physicalcpu").and_then(|v| v.parse().ok()),
            cpu_logical_cores: sysctl("hw.logicalcpu").and_then(|v| v.parse().ok()),
            gpus: gpu_metadata(&displays),
            memory_bytes: sysctl("hw.memsize").and_then(|v| v.parse().ok()),
            primary_display: primary_display(main_refresh_rate(&displays)),
        }
    }

    fn footprint(&self, processes: &[ProcessIdentity]) -> Result<FootprintReading> {
        footprint::capture(processes)
    }
}

pub fn doctor(platform: &Macos) {
    println!("bench doctor — macOS");
    let environment = platform.snapshot();
    println!(
        "Host: {} · {} · macOS {} ({})",
        environment.chip.as_deref().unwrap_or("unknown chip"),
        environment.machine.as_deref().unwrap_or("unknown model"),
        environment.os_version.as_deref().unwrap_or("unknown"),
        environment.os_build.as_deref().unwrap_or("unknown"),
    );
    if let Some(display) = environment.primary_display {
        println!(
            "Main display: {}×{} px · {}×{} pt · {:.2}× · {}",
            display.width_px,
            display.height_px,
            display.logical_width,
            display.logical_height,
            display.scale,
            display
                .refresh_hz
                .map_or_else(|| "unknown refresh rate".into(), |hz| format!("{hz:.2} Hz")),
        );
    }
    permission(
        "AXIsProcessTrusted",
        unsafe { AXIsProcessTrusted() },
        "not required for startup",
    );
    permission("ScreenCapture", screen_capture_access(), "window probe uses geometry only");
    show(
        "CGWindowList",
        platform
            .verify_window_session()
            .map(|()| "desktop window list available".into()),
    );

    let footprint_probe = super::processes::identity(std::process::id() as i32)
        .ok_or_else(|| anyhow::anyhow!("cannot resolve current process"))
        .and_then(|id| platform.footprint(&[id]))
        .map(|_| "/usr/bin/footprint --noCategories --format bytes (self PID verified)".into());
    show("footprint", footprint_probe);
    show(
        "xctrace",
        probe("/usr/bin/xctrace", &["version"]).map(|out| status_detail(&out)),
    );
    show(
        "xctrace templates",
        probe("/usr/bin/xctrace", &["list", "templates"]).and_then(|out| {
            let text = String::from_utf8_lossy(&out.stdout);
            let names = text
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.starts_with("=="))
                .collect::<Vec<_>>();
            ensure!(!names.is_empty(), "no xctrace templates listed");
            Ok(format!("{} available · {}", names.len(), names.join(", ")))
        }),
    );
    for utility in ["ffmpeg", "ffprobe"] {
        show(utility, probe(utility, &["-version"]).map(|out| status_detail(&out)));
    }
    show(
        "ioreg AGXAccelerator",
        probe("/usr/sbin/ioreg", &["-r", "-c", "AGXAccelerator", "-d", "1", "-w", "0"]).and_then(
            |out| {
                let line = first_line(&out.stdout).filter(|line| line.contains("AGXAccelerator"));
                line.ok_or_else(|| anyhow::anyhow!("no AGXAccelerator service found"))
            },
        ),
    );
    show(
        "sudo -n powermetrics",
        probe("/usr/bin/sudo", &["-n", "/usr/bin/powermetrics", "-n", "1", "-i", "1000"])
            .map(|_| "one noninteractive sample succeeded".into()),
    );
    show("IOReport", ioreport());
    println!("Targets:");
    for name in INSTALLED_PRESETS {
        show(
            &name.to_string(),
            name.resolve(platform, None, None).map(|target| {
                format!(
                    "{} · {} · {} · {}",
                    target.path.display(),
                    target.version.as_deref().unwrap_or("unknown version"),
                    target.bundle_id.as_deref().unwrap_or("no Bundle ID"),
                    target.architectures.join(", "),
                )
            }),
        );
    }
}

fn permission(name: &str, allowed: bool, note: &str) {
    println!("{name}: {} ({note})", if allowed { "granted" } else { "not granted" });
}

fn show(name: &str, result: Result<String>) {
    match result {
        Ok(value) => println!("{name}: OK · {value}"),
        Err(error) => println!("{name}: unavailable · {error:#}"),
    }
}

fn probe(command: &str, args: &[&str]) -> Result<Output> {
    let output = bounded(Command::new(command).args(args), PROBE_TIMEOUT)?;
    ensure!(output.status.success(), "{}", status_detail(&output));
    Ok(output)
}

fn read(command: &str, args: &[&str]) -> Option<String> {
    first_line(&probe(command, args).ok()?.stdout)
}

fn sysctl(name: &str) -> Option<String> {
    read("/usr/sbin/sysctl", &["-n", name])
}

fn display_profile() -> Vec<Value> {
    probe(
        "/usr/sbin/system_profiler",
        &["SPDisplaysDataType", "-json", "-detailLevel", "mini"],
    )
    .ok()
    .and_then(|data| serde_json::from_slice::<Value>(&data.stdout).ok())
    .and_then(|mut data| data["SPDisplaysDataType"].take().as_array_mut().map(std::mem::take))
    .unwrap_or_default()
}

fn gpu_metadata(profile: &[Value]) -> Vec<Gpu> {
    profile
        .iter()
        .filter_map(|gpu| {
            let model = gpu["sppci_model"].as_str().or_else(|| gpu["_name"].as_str())?;
            let cores = gpu["sppci_cores"]
                .as_str()
                .and_then(|value| value.parse().ok())
                .or_else(|| gpu["sppci_cores"].as_u64().and_then(|value| value.try_into().ok()));
            Some(Gpu { model: model.to_owned(), cores })
        })
        .collect()
}

fn main_refresh_rate(profile: &[Value]) -> Option<f64> {
    profile
        .iter()
        .filter_map(|gpu| gpu["spdisplays_ndrvs"].as_array())
        .flatten()
        .find(|display| display["spdisplays_main"].as_str() == Some("spdisplays_yes"))
        .and_then(|display| display["_spdisplays_resolution"].as_str())
        .and_then(|mode| mode.rsplit_once('@'))
        .and_then(|(_, rate)| rate.trim().strip_suffix("Hz"))
        .and_then(|rate| rate.trim().parse::<f64>().ok())
        .filter(|rate| rate.is_finite() && *rate > 0.0)
}

fn ioreport() -> Result<String> {
    let library = unsafe {
        libc::dlopen(c"/usr/lib/libIOReport.dylib".as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL)
    };
    ensure!(!library.is_null(), "libIOReport.dylib not loadable");
    let symbols = [
        c"IOReportCopyChannelsInGroup",
        c"IOReportCreateSubscription",
        c"IOReportCreateSamples",
    ];
    let missing = symbols
        .into_iter()
        .filter(|symbol| unsafe { libc::dlsym(library, symbol.as_ptr()) }.is_null())
        .map(CStr::to_string_lossy)
        .collect::<Vec<_>>();
    unsafe { libc::dlclose(library) };
    ensure!(missing.is_empty(), "missing symbols: {}", missing.join(", "));
    Ok("dylib + channel/subscription/sample symbols (not sampled)".into())
}
