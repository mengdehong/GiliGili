use crate::metrics::ProcessIdentity;
use std::collections::{HashMap, HashSet, VecDeque};

const WINDOWS_TO_UNIX_EPOCH_100NS: u64 = 116_444_736_000_000_000;

pub fn filetime_to_u64(low: u32, high: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

pub fn filetime_to_unix_micros(low: u32, high: u32) -> Option<u64> {
    let ticks_100ns = filetime_to_u64(low, high);
    let unix_100ns = ticks_100ns.checked_sub(WINDOWS_TO_UNIX_EPOCH_100NS)?;
    Some(unix_100ns / 10)
}

pub fn filetime_to_cpu_ns(low: u32, high: u32) -> Option<u64> {
    filetime_to_u64(low, high).checked_mul(100)
}

pub fn select_memory_bytes(
    private_working_set: Option<usize>,
    working_set: usize,
) -> (Option<u64>, Option<u64>) {
    let rss = u64::try_from(working_set).ok().filter(|&v| v > 0);
    let private_ws = private_working_set
        .and_then(|v| u64::try_from(v).ok())
        .filter(|&v| v > 0);
    (private_ws.or(rss), rss)
}

pub fn detect_virtualized(
    manufacturer: Option<&str>,
    product: Option<&str>,
    bios_vendor: Option<&str>,
) -> Option<bool> {
    let values: Vec<&str> = [manufacturer, product, bios_vendor]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if values.is_empty() {
        return None;
    }
    let joined = values.join(" ").to_ascii_lowercase();
    let is_vm = [
        "qemu",
        "kvm",
        "vmware",
        "virtualbox",
        "innotek",
        "hyper-v",
        "virtual machine",
        "xen",
        "bochs",
        "parallels",
        "standard pc",
        "seabios",
        "ovmf",
        "red hat",
    ]
    .iter()
    .any(|needle| joined.contains(needle));
    Some(is_vm)
}

pub fn format_os_version(
    product_name: Option<&str>,
    display_version: Option<&str>,
    build_number: Option<&str>,
) -> Option<String> {
    let mut name = product_name.map(str::trim).filter(|s| !s.is_empty())?.to_owned();
    if let Some(build) = build_number.and_then(|b| b.trim().parse::<u32>().ok())
        && build >= 22000
        && name.contains("Windows 10")
    {
        name = name.replacen("Windows 10", "Windows 11", 1);
    }
    if let Some(ver) = display_version.map(str::trim).filter(|s| !s.is_empty()) {
        Some(format!("{name} {ver}"))
    } else {
        Some(name)
    }
}

pub fn format_os_build(build_number: Option<&str>, ubr: Option<u32>) -> Option<String> {
    let build = build_number.map(str::trim).filter(|s| !s.is_empty())?;
    match ubr {
        Some(ubr) => Some(format!("{build}.{ubr}")),
        None => Some(build.to_owned()),
    }
}

pub fn normalize_windows_path(path: &str) -> String {
    path.strip_prefix(r"\\?\").unwrap_or(path).to_ascii_lowercase()
}

pub fn descendants(
    children: &HashMap<i32, Vec<ProcessIdentity>>,
    seeds: Vec<ProcessIdentity>,
) -> HashSet<ProcessIdentity> {
    let mut tracked = HashSet::new();
    let mut queue = VecDeque::from(seeds);
    while let Some(id) = queue.pop_front() {
        if tracked.insert(id)
            && let Some(kids) = children.get(&id.pid)
        {
            queue.extend(
                kids.iter()
                    .copied()
                    .filter(|child| child.started_at_unix_micros >= id.started_at_unix_micros),
            );
        }
    }
    tracked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_filetime_to_unix_micros_and_cpu_ns() {
        let unix_epoch = WINDOWS_TO_UNIX_EPOCH_100NS;
        let sample = unix_epoch + 17_000_000_000_000_000 + 123_450;
        let low = sample as u32;
        let high = (sample >> 32) as u32;
        assert_eq!(filetime_to_unix_micros(low, high), Some(1_700_000_000_012_345));
        assert_eq!(filetime_to_unix_micros(0, 0), None);
        assert_eq!(filetime_to_cpu_ns(25_000_000, 0), Some(2_500_000_000));
    }

    #[test]
    fn selects_private_working_set_with_working_set_fallback() {
        assert_eq!(
            select_memory_bytes(Some(120_000_000), 180_000_000),
            (Some(120_000_000), Some(180_000_000))
        );
        assert_eq!(select_memory_bytes(None, 180_000_000), (Some(180_000_000), Some(180_000_000)));
        assert_eq!(
            select_memory_bytes(Some(0), 180_000_000),
            (Some(180_000_000), Some(180_000_000))
        );
        assert_eq!(select_memory_bytes(None, 0), (None, None));
    }

    #[test]
    fn detects_vm_and_formats_windows_11_version() {
        assert_eq!(
            detect_virtualized(Some("QEMU"), Some("Standard PC (Q35 + ICH9, 2009)"), None),
            Some(true)
        );
        assert_eq!(
            detect_virtualized(Some("Microsoft Corporation"), Some("Virtual Machine"), None),
            Some(true)
        );
        assert_eq!(detect_virtualized(Some("VMware, Inc."), Some("VMware7,1"), None), Some(true));
        assert_eq!(
            detect_virtualized(Some("ASUS"), Some("ROG STRIX"), Some("American Megatrends")),
            Some(false)
        );
        assert_eq!(detect_virtualized(None, None, None), None);
        assert_eq!(
            format_os_version(Some("Windows 10 Pro"), Some("24H2"), Some("26100")),
            Some("Windows 11 Pro 24H2".into())
        );
        assert_eq!(format_os_build(Some("26100"), Some(2033)), Some("26100.2033".into()));
    }

    #[test]
    fn normalizes_paths_and_traverses_descendants() {
        assert_eq!(
            normalize_windows_path(r"\\?\C:\Users\Test\GiliGili.EXE"),
            r"c:\users\test\giligili.exe"
        );
        let id = |pid, started_at_unix_micros| ProcessIdentity { pid, started_at_unix_micros };
        let root = id(100, 1_000);
        let child = id(101, 1_005);
        let stale = id(102, 500);
        let children = HashMap::from([(100, vec![child, stale])]);
        assert_eq!(descendants(&children, vec![root]), HashSet::from([root, child]));
    }
}
