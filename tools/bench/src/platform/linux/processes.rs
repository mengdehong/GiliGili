use super::parse::{
    parse_btime, parse_proc_stat, parse_proc_status, select_linux_memory, starttime_to_unix_micros,
    ticks_to_ns,
};
use crate::{
    adapters::AppTarget,
    metrics::{ProcessIdentity, ProcessSample},
    platform::{ProcessTree, ProcessTreeSampler, descendants},
};
use anyhow::Result;
use std::{
    collections::{HashMap, HashSet},
    fs,
    os::unix::fs::MetadataExt,
    path::PathBuf,
    process::Child,
    sync::LazyLock,
};

static BOOT_TIME_SECS: LazyLock<Option<u64>> = LazyLock::new(|| {
    let stat = fs::read_to_string("/proc/stat").ok()?;
    parse_btime(&stat)
});

static CLK_TCK: LazyLock<u64> = LazyLock::new(|| {
    let raw = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    u64::try_from(raw).ok().filter(|&v| v > 0).unwrap_or(100)
});

struct Process {
    identity: ProcessIdentity,
    parent: i32,
    group: i32,
    owner: u32,
}

pub struct Session {
    pub target: AppTarget,
    pub launcher: Option<Child>,
    pub launched_root: Option<ProcessIdentity>,
    pub group: Option<i32>,
    tracked: HashSet<ProcessIdentity>,
}

impl Session {
    pub fn new(target: AppTarget) -> Self {
        Self {
            target,
            launcher: None,
            launched_root: None,
            group: None,
            tracked: HashSet::new(),
        }
    }

    fn observe_entries(&mut self, entries: &[Process], uid: u32) -> ProcessTree {
        let mut roots = Vec::new();
        let mut seeds = Vec::new();
        let mut children = HashMap::<i32, Vec<ProcessIdentity>>::new();
        let scoped = self.launched_root.is_some();
        let group = self.group.filter(|&group| {
            !scoped
                || entries
                    .iter()
                    .all(|proc| proc.identity.pid != group || Some(proc.identity) == self.launched_root)
        });
        for proc in entries {
            let id = proc.identity;
            children.entry(proc.parent).or_default().push(id);
            let same_group = group == Some(proc.group)
                && proc.owner == uid
                && self
                    .launched_root
                    .is_none_or(|root| id.started_at_unix_micros >= root.started_at_unix_micros);
            if self.tracked.contains(&id) || same_group {
                seeds.push(id);
            }
            if self.launched_root == Some(id) {
                roots.push(id);
            }
            if scoped || proc.owner != uid {
                continue;
            }
            if executable_path(id.pid).is_some_and(|path| path == self.target.executable) {
                roots.push(id);
            }
        }
        roots.sort_unstable();
        roots.dedup();
        seeds.extend(roots.iter().copied());
        self.tracked = descendants(&children, seeds);
        let mut members = self.tracked.iter().copied().collect::<Vec<_>>();
        members.sort_unstable();
        ProcessTree { roots, members }
    }
}

impl ProcessTreeSampler for Session {
    fn observe(&mut self) -> Result<ProcessTree> {
        if self.launched_root.is_none()
            && let Some(child) = &mut self.launcher
            && child.try_wait()?.is_none()
        {
            let pid = i32::try_from(child.id())?;
            self.launched_root = identity(pid);
            self.group.get_or_insert(pid);
        }
        Ok(self.observe_entries(&process_table()?, unsafe { libc::geteuid() }))
    }

    fn sample(&self, tree: &ProcessTree) -> Vec<ProcessSample> {
        tree.members.iter().copied().map(read_usage).collect()
    }
}

fn executable_path(pid: i32) -> Option<PathBuf> {
    fs::read_link(format!("/proc/{pid}/exe"))
        .ok()
        .and_then(|path| path.canonicalize().ok().or(Some(path)))
}

fn process_info(pid: i32) -> Option<Process> {
    if pid < 1 {
        return None;
    }
    let dir = format!("/proc/{pid}");
    let owner = fs::metadata(&dir).ok()?.uid();
    let stat_text = fs::read_to_string(format!("{dir}/stat")).ok()?;
    let stat = parse_proc_stat(&stat_text)?;
    if stat.state == 'Z' {
        return None;
    }
    let btime = (*BOOT_TIME_SECS)?;
    let started_at_unix_micros = starttime_to_unix_micros(btime, stat.starttime, *CLK_TCK)?;
    Some(Process {
        identity: ProcessIdentity { pid, started_at_unix_micros },
        parent: stat.ppid,
        group: stat.pgrp,
        owner,
    })
}

pub fn identity(pid: i32) -> Option<ProcessIdentity> {
    process_info(pid).map(|proc| proc.identity)
}

fn process_table() -> Result<Vec<Process>> {
    let mut result = Vec::new();
    for entry in fs::read_dir("/proc")? {
        let Ok(entry) = entry else {
            continue;
        };
        let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<i32>().ok()) else {
            continue;
        };
        if let Some(proc) = process_info(pid) {
            result.push(proc);
        }
    }
    Ok(result)
}

fn process_cpu_time_ns(pid: i32) -> Option<u64> {
    let mut clock_id: libc::clockid_t = 0;
    if unsafe { libc::clock_getcpuclockid(pid, &mut clock_id) } != 0 {
        return None;
    }
    let mut ts = std::mem::MaybeUninit::<libc::timespec>::uninit();
    if unsafe { libc::clock_gettime(clock_id, ts.as_mut_ptr()) } != 0 {
        return None;
    }
    let ts = unsafe { ts.assume_init() };
    let secs = u64::try_from(ts.tv_sec).ok()?;
    let nanos = u64::try_from(ts.tv_nsec).ok()?;
    secs.checked_mul(1_000_000_000)?.checked_add(nanos)
}

fn read_usage(process: ProcessIdentity) -> ProcessSample {
    let mut result = ProcessSample {
        identity: process,
        footprint_bytes: None,
        rss_bytes: None,
        user_cpu_ns: None,
        system_cpu_ns: None,
        thread_count: None,
    };
    let dir = format!("/proc/{}", process.pid);
    let exact_cpu_ns = process_cpu_time_ns(process.pid);
    let stat_text = fs::read_to_string(format!("{dir}/stat")).ok();
    let smaps_text = fs::read_to_string(format!("{dir}/smaps_rollup")).ok();
    let status_text = fs::read_to_string(format!("{dir}/status")).ok();
    if identity(process.pid) != Some(process) {
        return result;
    }
    let clk = *CLK_TCK;
    if let Some(stat) = stat_text.as_deref().and_then(parse_proc_stat) {
        result.user_cpu_ns = ticks_to_ns(stat.utime, clk);
        result.system_cpu_ns = ticks_to_ns(stat.stime, clk);
        result.thread_count = Some(stat.num_threads);
    }
    if let Some(total_ns) = exact_cpu_ns {
        result.user_cpu_ns = Some(total_ns);
        result.system_cpu_ns = Some(0);
    }
    let status = status_text.as_deref().map(parse_proc_status).unwrap_or_default();
    if let Some(threads) = status.thread_count {
        result.thread_count = Some(threads);
    }
    let (footprint, rss) = select_linux_memory(smaps_text.as_deref(), &status);
    result.footprint_bytes = footprint;
    result.rss_bytes = rss;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::linux::Linux;

    #[test]
    fn samples_current_linux_process_and_environment() -> Result<()> {
        let pid = i32::try_from(std::process::id())?;
        let id = identity(pid).ok_or_else(|| anyhow::anyhow!("missing current process identity"))?;
        let first = read_usage(id);
        assert!(first.footprint_bytes.is_some_and(|b| b > 0));
        assert!(first.rss_bytes.is_some_and(|b| b > 0));
        assert!(first.user_cpu_ns.is_some_and(|ns| ns > 0));
        assert!(first.system_cpu_ns.is_some());
        assert!(first.thread_count.is_some_and(|t| t >= 1));

        let mut acc = 0u64;
        for i in 0..200_000u64 {
            acc = acc.wrapping_add(i.wrapping_mul(3));
        }
        std::hint::black_box(acc);
        let second = read_usage(id);
        let delta = second
            .user_cpu_ns
            .unwrap_or(0)
            .saturating_sub(first.user_cpu_ns.unwrap_or(0));
        assert!(delta > 0, "expected sub-jiffy nanosecond CPU progress, got {delta}");

        let env = Linux.snapshot();
        assert_eq!(env.os, "Linux");
        assert!(env.os_build.is_some());
        assert!(env.memory_bytes.is_some_and(|b| b > 0));
        assert!(env.cpu_logical_cores.is_some_and(|c| c >= 1));
        assert!(matches!(env.memory_metric.as_deref(), Some("pss_mb") | Some("rss_mb")));
        Ok(())
    }
}
