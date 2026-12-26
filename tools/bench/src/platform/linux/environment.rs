use super::{
    Linux,
    parse::{
        detect_virtualized_strings, parse_cpuinfo, parse_lspci_gpus, parse_meminfo_total_bytes,
        parse_os_release, parse_smaps_rollup_pss_bytes,
    },
};
use crate::{
    metrics::{FootprintReading, ProcessIdentity},
    platform::{Display, Environment, EnvironmentProbe, Gpu},
};
use anyhow::{Result, bail};
use std::{ffi::CStr, fs, mem::MaybeUninit, process::Command};

impl EnvironmentProbe for Linux {
    fn snapshot(&self) -> Environment {
        snapshot_with_runtime(super::detect_native_display(), None, None)
    }

    fn footprint(&self, _processes: &[ProcessIdentity]) -> Result<FootprintReading> {
        bail!("footprint CLI is macOS-only; Linux uses /proc smaps_rollup PSS")
    }
}

pub fn snapshot_with_runtime(
    display_server: Option<&str>,
    window_mode: Option<&str>,
    primary_display: Option<Display>,
) -> Environment {
    let os_version = fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|s| parse_os_release(&s));
    let (os_build, uname_machine) = kernel_and_machine();
    let dmi_product = read_trimmed("/sys/class/dmi/id/product_name").filter(|s| !is_placeholder(s));
    let dmi_vendor = read_trimmed("/sys/class/dmi/id/sys_vendor").filter(|s| !is_placeholder(s));
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").ok();
    let (chip, cpu_physical_cores, cpu_logical_cores) = cpuinfo
        .as_deref()
        .map(parse_cpuinfo)
        .unwrap_or((None, None, None));
    let memory_bytes = fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| parse_meminfo_total_bytes(&s));
    let detect_virt = Command::new("systemd-detect-virt")
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let virtualized = detect_virtualized_strings(
        detect_virt.as_deref(),
        dmi_product.as_deref(),
        dmi_vendor.as_deref(),
        cpuinfo.as_deref(),
    );
    let memory_metric = if fs::read_to_string("/proc/self/smaps_rollup")
        .ok()
        .and_then(|s| parse_smaps_rollup_pss_bytes(&s))
        .is_some()
    {
        Some("pss_mb".into())
    } else {
        Some("rss_mb".into())
    };
    Environment {
        os: "Linux".into(),
        os_version,
        os_build,
        machine: dmi_product.or(uname_machine),
        chip,
        cpu_physical_cores,
        cpu_logical_cores,
        gpus: probe_gpus(),
        memory_bytes,
        primary_display,
        display_server: display_server.map(str::to_owned),
        window_mode: window_mode.map(str::to_owned),
        virtualized,
        memory_metric,
    }
}

fn read_trimmed(path: &str) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn is_placeholder(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "to be filled by o.e.m."
            | "system product name"
            | "default string"
            | "not specified"
            | "none"
    )
}

fn kernel_and_machine() -> (Option<String>, Option<String>) {
    let mut uts = MaybeUninit::<libc::utsname>::uninit();
    if unsafe { libc::uname(uts.as_mut_ptr()) } != 0 {
        return (None, None);
    }
    let uts = unsafe { uts.assume_init() };
    let release = unsafe { CStr::from_ptr(uts.release.as_ptr()) }
        .to_str()
        .ok()
        .map(str::to_owned);
    let machine = unsafe { CStr::from_ptr(uts.machine.as_ptr()) }
        .to_str()
        .ok()
        .map(str::to_owned);
    (release, machine)
}

fn probe_gpus() -> Vec<Gpu> {
    if let Ok(output) = Command::new("lspci").output()
        && output.status.success()
        && let Ok(text) = String::from_utf8(output.stdout)
    {
        let gpus = parse_lspci_gpus(&text);
        if !gpus.is_empty() {
            return gpus;
        }
    }
    let Ok(entries) = fs::read_dir("/sys/class/drm") else {
        return Vec::new();
    };
    let mut gpus = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let Ok(uevent) = fs::read_to_string(entry.path().join("device/uevent")) else {
            continue;
        };
        let driver = uevent.lines().find_map(|l| l.strip_prefix("DRIVER="));
        let pci_id = uevent.lines().find_map(|l| l.strip_prefix("PCI_ID="));
        if let Some(model) = match (driver, pci_id) {
            (Some(d), Some(id)) => Some(format!("{d} ({id})")),
            (Some(d), None) => Some(d.to_owned()),
            (None, Some(id)) => Some(id.to_owned()),
            (None, None) => None,
        } {
            gpus.push(Gpu { model, cores: None });
        }
    }
    gpus
}
