use crate::{metrics::ProcessIdentity, platform::Gpu};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcStat {
    pub state: char,
    pub ppid: i32,
    pub pgrp: i32,
    pub utime: u64,
    pub stime: u64,
    pub num_threads: u32,
    pub starttime: u64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProcStatus {
    pub rss_bytes: Option<u64>,
    pub thread_count: Option<u32>,
    pub uid: Option<u32>,
}

pub fn parse_proc_stat(content: &str) -> Option<ProcStat> {
    let close = content.rfind(')')?;
    let rest = content.get(close + 1..)?.trim_start();
    let fields: Vec<&str> = rest.split_ascii_whitespace().collect();
    let state = fields.first()?.chars().next()?;
    let ppid = fields.get(1)?.parse().ok()?;
    let pgrp = fields.get(2)?.parse().ok()?;
    let utime = fields.get(11)?.parse().ok()?;
    let stime = fields.get(12)?.parse().ok()?;
    let num_threads = fields.get(17)?.parse().ok()?;
    let starttime = fields.get(19)?.parse().ok()?;
    Some(ProcStat {
        state,
        ppid,
        pgrp,
        utime,
        stime,
        num_threads,
        starttime,
    })
}

pub fn parse_btime(stat_content: &str) -> Option<u64> {
    stat_content.lines().find_map(|line| {
        let value = line.strip_prefix("btime ")?;
        value.trim().parse().ok()
    })
}

pub fn ticks_to_ns(ticks: u64, clk_tck: u64) -> Option<u64> {
    if clk_tck == 0 {
        return None;
    }
    u64::try_from(u128::from(ticks).checked_mul(1_000_000_000)? / u128::from(clk_tck)).ok()
}

pub fn starttime_to_unix_micros(btime_secs: u64, start_ticks: u64, clk_tck: u64) -> Option<u64> {
    if clk_tck == 0 {
        return None;
    }
    let offset_us =
        u64::try_from(u128::from(start_ticks).checked_mul(1_000_000)? / u128::from(clk_tck)).ok()?;
    btime_secs.checked_mul(1_000_000)?.checked_add(offset_us)
}

fn parse_kb_field(content: &str, key: &str) -> Option<u64> {
    content.lines().find_map(|line| {
        let rest = line.strip_prefix(key)?;
        let kb: u64 = rest.split_ascii_whitespace().next()?.parse().ok()?;
        kb.checked_mul(1024)
    })
}

pub fn parse_smaps_rollup_pss_bytes(content: &str) -> Option<u64> {
    parse_kb_field(content, "Pss:")
}

pub fn parse_smaps_rollup_rss_bytes(content: &str) -> Option<u64> {
    parse_kb_field(content, "Rss:")
}

pub fn parse_proc_status(content: &str) -> ProcStatus {
    let mut status = ProcStatus::default();
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            status.rss_bytes = rest
                .split_ascii_whitespace()
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .and_then(|kb| kb.checked_mul(1024));
        } else if let Some(rest) = line.strip_prefix("Threads:") {
            status.thread_count = rest.split_ascii_whitespace().next().and_then(|v| v.parse().ok());
        } else if let Some(rest) = line.strip_prefix("Uid:") {
            let mut fields = rest.split_ascii_whitespace();
            let real = fields.next().and_then(|v| v.parse().ok());
            let effective = fields.next().and_then(|v| v.parse().ok());
            status.uid = effective.or(real);
        }
    }
    status
}

pub fn select_linux_memory(
    smaps_rollup: Option<&str>,
    status: &ProcStatus,
) -> (Option<u64>, Option<u64>) {
    let pss = smaps_rollup.and_then(parse_smaps_rollup_pss_bytes);
    let smaps_rss = smaps_rollup.and_then(parse_smaps_rollup_rss_bytes);
    let rss = status.rss_bytes.or(smaps_rss);
    (pss.or(rss), rss)
}

pub fn parse_os_release(content: &str) -> Option<String> {
    let mut pretty = None;
    let mut name = None;
    let mut version = None;
    for line in content.lines() {
        let Some((key, raw)) = line.split_once('=') else {
            continue;
        };
        let value = raw.trim().trim_matches('"').trim_matches('\'');
        if value.is_empty() {
            continue;
        }
        match key.trim() {
            "PRETTY_NAME" => pretty = Some(value.to_owned()),
            "NAME" => name = Some(value.to_owned()),
            "VERSION_ID" => version = Some(value.to_owned()),
            _ => {}
        }
    }
    pretty.or_else(|| match (name, version) {
        (Some(name), Some(version)) => Some(format!("{name} {version}")),
        (Some(name), None) => Some(name),
        _ => None,
    })
}

pub fn parse_cpuinfo(content: &str) -> (Option<String>, Option<u32>, Option<u32>) {
    let mut chip = None;
    let mut logical = 0u32;
    let mut pairs = BTreeSet::<(u32, u32)>::new();
    let mut current_physical = None;
    let mut current_core = None;
    let mut fallback_cores = None;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if let (Some(p), Some(c)) = (current_physical.take(), current_core.take()) {
                pairs.insert((p, c));
            }
            continue;
        }
        let Some((key, value)) = trimmed.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "processor" => logical = logical.saturating_add(1),
            "model name" | "Model" | "Hardware" if chip.is_none() && !value.is_empty() => {
                chip = Some(value.to_owned());
            }
            "physical id" => current_physical = value.parse().ok(),
            "core id" => current_core = value.parse().ok(),
            "cpu cores" if fallback_cores.is_none() => fallback_cores = value.parse().ok(),
            _ => {}
        }
    }
    if let (Some(p), Some(c)) = (current_physical, current_core) {
        pairs.insert((p, c));
    }
    let physical = u32::try_from(pairs.len())
        .ok()
        .filter(|&count| count > 0)
        .or(fallback_cores);
    let logical = (logical > 0).then_some(logical);
    (chip, physical, logical)
}

pub fn parse_meminfo_total_bytes(content: &str) -> Option<u64> {
    parse_kb_field(content, "MemTotal:")
}

pub fn parse_lspci_gpus(content: &str) -> Vec<Gpu> {
    content
        .lines()
        .filter_map(|line| {
            let (_, after_kind) = line
                .split_once("VGA compatible controller:")
                .or_else(|| line.split_once("3D controller:"))
                .or_else(|| line.split_once("Display controller:"))?;
            let model = after_kind.trim();
            (!model.is_empty()).then(|| Gpu { model: model.to_owned(), cores: None })
        })
        .collect()
}

pub fn detect_virtualized_strings(
    detect_virt: Option<&str>,
    dmi_product: Option<&str>,
    dmi_vendor: Option<&str>,
    cpuinfo: Option<&str>,
) -> Option<bool> {
    if let Some(virt) = detect_virt.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(!virt.eq_ignore_ascii_case("none"));
    }
    for value in [dmi_product, dmi_vendor].into_iter().flatten() {
        let lower = value.to_ascii_lowercase();
        if [
            "qemu",
            "kvm",
            "vmware",
            "virtualbox",
            "hyper-v",
            "virtual machine",
            "xen",
            "bochs",
            "parallels",
            "standard pc",
        ]
        .iter()
        .any(|needle| lower.contains(needle))
        {
            return Some(true);
        }
    }
    if let Some(cpu) = cpuinfo {
        for line in cpu.lines() {
            if let Some(flags) = line
                .strip_prefix("flags")
                .and_then(|rest| rest.split_once(':'))
                .map(|(_, v)| v)
                && flags.split_ascii_whitespace().any(|flag| flag == "hypervisor")
            {
                return Some(true);
            }
        }
        return Some(false);
    }
    None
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
    fn parses_proc_stat_with_parentheses_and_spaces_in_comm() {
        let line =
            "42 (Web Content (1)) S 10 42 42 0 -1 4194304 1 0 2 0 150 45 0 0 20 0 8 0 123456 9000 500";
        let stat = parse_proc_stat(line);
        assert_eq!(
            stat,
            Some(ProcStat {
                state: 'S',
                ppid: 10,
                pgrp: 42,
                utime: 150,
                stime: 45,
                num_threads: 8,
                starttime: 123456,
            })
        );
    }

    #[test]
    fn converts_ticks_and_starttime_without_overflow() {
        assert_eq!(ticks_to_ns(150, 100), Some(1_500_000_000));
        assert_eq!(ticks_to_ns(1, 0), None);
        assert_eq!(starttime_to_unix_micros(1_700_000_000, 250, 100), Some(1_700_000_002_500_000));
        assert_eq!(
            parse_btime("cpu 1 2 3\nbtime 1798022514\nprocesses 10\n"),
            Some(1_798_022_514)
        );
    }

    #[test]
    fn prefers_smaps_rollup_pss_and_falls_back_to_vmrss() {
        let smaps = "555-666 ---p 0 0:0 0 [rollup]\nRss: 2600 kB\nPss: 421 kB\n";
        let status = parse_proc_status("Uid:\t1000\t1000\t1000\t1000\nVmRSS:\t2752 kB\nThreads:\t12\n");
        assert_eq!(status.uid, Some(1000));
        assert_eq!(status.thread_count, Some(12));
        assert_eq!(status.rss_bytes, Some(2752 * 1024));
        assert_eq!(
            select_linux_memory(Some(smaps), &status),
            (Some(421 * 1024), Some(2752 * 1024))
        );
        assert_eq!(select_linux_memory(None, &status), (Some(2752 * 1024), Some(2752 * 1024)));
    }

    #[test]
    fn parses_os_release_cpuinfo_meminfo_and_lspci() {
        assert_eq!(
            parse_os_release("NAME=\"Arch Linux\"\nPRETTY_NAME=\"Arch Linux\"\n"),
            Some("Arch Linux".into())
        );
        let cpuinfo = "\
processor\t: 0\n\
model name\t: AMD Ryzen 9 7950X\n\
physical id\t: 0\n\
core id\t\t: 0\n\
\n\
processor\t: 1\n\
model name\t: AMD Ryzen 9 7950X\n\
physical id\t: 0\n\
core id\t\t: 0\n\
\n\
processor\t: 2\n\
model name\t: AMD Ryzen 9 7950X\n\
physical id\t: 0\n\
core id\t\t: 1\n";
        assert_eq!(parse_cpuinfo(cpuinfo), (Some("AMD Ryzen 9 7950X".into()), Some(2), Some(3)));
        assert_eq!(
            parse_meminfo_total_bytes("MemTotal:       32768000 kB\n"),
            Some(32_768_000 * 1024)
        );
        let gpus = parse_lspci_gpus(
            "01:00.0 VGA compatible controller: NVIDIA Corporation AD104\n05:00.0 Audio device: Intel\n",
        );
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].model, "NVIDIA Corporation AD104");
    }

    #[test]
    fn detects_virtualization_and_protects_descendants_against_pid_reuse() {
        assert_eq!(detect_virtualized_strings(Some("kvm"), None, None, None), Some(true));
        assert_eq!(
            detect_virtualized_strings(Some("none"), Some("QEMU"), None, None),
            Some(false)
        );
        assert_eq!(
            detect_virtualized_strings(None, Some("Standard PC (Q35)"), None, None),
            Some(true)
        );
        assert_eq!(
            detect_virtualized_strings(None, Some("ThinkPad"), None, Some("flags : fpu sse hypervisor")),
            Some(true)
        );
        assert_eq!(
            detect_virtualized_strings(None, Some("ThinkPad"), None, Some("flags : fpu sse")),
            Some(false)
        );
        let id = |pid, started_at_unix_micros| ProcessIdentity { pid, started_at_unix_micros };
        let root = id(10, 100);
        let child = id(11, 105);
        let stale = id(12, 50);
        let children = HashMap::from([(10, vec![child, stale])]);
        assert_eq!(descendants(&children, vec![root]), HashSet::from([root, child]));
    }
}
