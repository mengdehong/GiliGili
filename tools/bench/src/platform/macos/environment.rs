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
use objc2_application_services::AXIsProcessTrusted;
use serde_json::Value;
use std::{
    process::{Command, Output},
    time::Duration,
};

const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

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
            display_server: None,
            window_mode: None,
            virtualized: None,
            memory_metric: None,
        }
    }

    fn footprint(&self, processes: &[ProcessIdentity]) -> Result<FootprintReading> {
        footprint::capture(processes)
    }
}

pub fn doctor(platform: &Macos) {
    println!("bench diagnostics doctor — macOS");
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
    permission(
        "ScreenCapture",
        screen_capture_access(),
        "used for native video motion and text recognition",
    );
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
    println!("Targets:");
    for name in INSTALLED_PRESETS {
        show(
            &name.to_string(),
            name.resolve(platform, None).map(|target| {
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
    display_profile_with_detail("mini")
}

fn display_profile_with_detail(detail: &str) -> Vec<Value> {
    probe(
        "/usr/sbin/system_profiler",
        &["SPDisplaysDataType", "-json", "-detailLevel", detail],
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

fn profiles(profile: &[Value]) -> impl Iterator<Item = &Value> {
    profile
        .iter()
        .filter_map(|gpu| gpu["spdisplays_ndrvs"].as_array())
        .flatten()
}

fn main_refresh_rate(profile: &[Value]) -> Option<f64> {
    refresh_rate(profiles(profile).find(|d| d["spdisplays_main"].as_str() == Some("spdisplays_yes"))?)
}

fn refresh_rate(display: &Value) -> Option<f64> {
    display["_spdisplays_resolution"]
        .as_str()
        .and_then(|mode| mode.rsplit_once('@'))
        .and_then(|(_, rate)| rate.trim().strip_suffix("Hz"))
        .and_then(|rate| rate.trim().parse::<f64>().ok())
        .filter(|rate| rate.is_finite() && *rate > 0.0)
}

fn physical_pixels(value: &str) -> Option<crate::viewport::Pixels> {
    value.match_indices(['x', 'X', '×']).find_map(|(index, separator)| {
        let start = value[..index]
            .trim_end()
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .len();
        let width = value[start..index].trim_end().parse().ok()?;
        let height = value[index + separator.len()..]
            .trim_start()
            .split(|c: char| !c.is_ascii_digit())
            .next()?
            .parse()
            .ok()?;
        (width > 0 && height > 0).then_some(crate::viewport::Pixels { width, height })
    })
}

pub fn active_displays() -> Result<Vec<crate::viewport::Display>> {
    let output = bounded(Command::new(std::env::current_exe()?).arg("display-probe"), PROBE_TIMEOUT)?;
    ensure!(output.status.success(), "display probe: {}", status_detail(&output));
    let mut displays: Vec<crate::viewport::Display> = serde_json::from_slice(&output.stdout)?;
    ensure!(!displays.is_empty(), "no active macOS desktop displays found");
    let profile = display_profile_with_detail("full");
    for display in &mut displays {
        if let Some(row) = profiles(&profile).find(|row| {
            row["_spdisplays_displayID"]
                .as_str()
                .and_then(|id| {
                    id.parse::<u32>()
                        .ok()
                        .or_else(|| u32::from_str_radix(id.trim_start_matches("0x"), 16).ok())
                })
                .or_else(|| {
                    row["_spdisplays_displayID"]
                        .as_u64()
                        .and_then(|id| u32::try_from(id).ok())
                })
                == Some(display.id)
        }) {
            display.physical_px = row["spdisplays_pixelresolution"].as_str().and_then(physical_pixels);
            display.refresh_hz = display.refresh_hz.or_else(|| refresh_rate(row));
        }
    }
    Ok(displays)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_resolution_parser_requires_paired_dimensions() {
        use crate::viewport::Pixels;
        assert_eq!(
            physical_pixels("spdisplays_2560x1664Retina"),
            Some(Pixels { width: 2560, height: 1664 })
        );
        assert_eq!(physical_pixels("3,840 wide, 2160 high"), None);
        assert_eq!(
            physical_pixels("3840 × 2160 at 60 Hz"),
            Some(Pixels { width: 3840, height: 2160 })
        );
        assert_eq!(physical_pixels("4K at 60 Hz"), None);
    }
}
