use crate::{
    adapters::{AppTarget, TargetKind},
    metrics::{ProcessIdentity, ProcessSample},
    platform::{ProcessTree, ProcessTreeSampler},
};
use anyhow::{Result, ensure};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    ffi::OsStr,
    mem::{MaybeUninit, size_of},
    os::unix::ffi::OsStrExt,
    path::Path,
    process::Child,
    ptr,
};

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
}

impl ProcessTreeSampler for Session {
    fn observe(&mut self) -> Result<ProcessTree> {
        let entries = process_table()?;
        let uid = unsafe { libc::geteuid() };
        let mut roots = Vec::new();
        let mut seeds = Vec::new();
        let mut children = HashMap::<i32, Vec<ProcessIdentity>>::new();
        for proc in &entries {
            let id = proc.identity;
            children.entry(proc.parent).or_default().push(id);
            if self.tracked.contains(&id) || self.group == Some(proc.group) {
                seeds.push(id);
            }
            if self.launched_root == Some(id) {
                roots.push(id);
            }
            if proc.owner != uid {
                continue;
            }
            let mut buffer = [0; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
            let Some(path) = executable_path(id.pid, &mut buffer) else {
                continue;
            };
            if path == self.target.executable {
                roots.push(id);
            } else if self.target.kind == TargetKind::Bundle && path.starts_with(&self.target.path) {
                seeds.push(id);
            }
        }
        roots.sort_unstable();
        roots.dedup();
        seeds.extend(roots.iter().copied());
        self.tracked = descendants(&children, seeds);
        let mut members = self.tracked.iter().copied().collect::<Vec<_>>();
        members.sort_unstable();
        Ok(ProcessTree { roots, members })
    }

    fn sample(&self, tree: &ProcessTree) -> Vec<ProcessSample> {
        tree.members.iter().copied().map(read_usage).collect()
    }
}

fn descendants(
    children: &HashMap<i32, Vec<ProcessIdentity>>,
    seeds: Vec<ProcessIdentity>,
) -> HashSet<ProcessIdentity> {
    let mut tracked = HashSet::new();
    let mut queue = VecDeque::from(seeds);
    while let Some(id) = queue.pop_front() {
        if tracked.insert(id)
            && let Some(children) = children.get(&id.pid)
        {
            queue.extend(
                children
                    .iter()
                    .copied()
                    .filter(|child| child.started_at_unix_micros >= id.started_at_unix_micros),
            );
        }
    }
    tracked
}

fn process_table() -> Result<Vec<Process>> {
    let estimated = unsafe { libc::proc_listallpids(ptr::null_mut(), 0) };
    ensure!(estimated > 0, "libproc could not size the process table");
    let mut pids = vec![0i32; estimated as usize + 128];
    loop {
        let bytes = i32::try_from(pids.len() * size_of::<i32>())?;
        let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
        ensure!(count > 0, "libproc could not enumerate the process table");
        if (count as usize) < pids.len() {
            return Ok(pids[..count as usize]
                .iter()
                .copied()
                .filter_map(process_info)
                .collect());
        }
        pids.resize(pids.len() * 2, 0);
    }
}

fn executable_path(pid: i32, buffer: &mut [u8]) -> Option<&Path> {
    let size = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    if size <= 0 {
        return None;
    }
    let bytes = buffer.get(..size as usize)?;
    let without_nul = bytes.split(|byte| *byte == 0).next()?;
    Some(Path::new(OsStr::from_bytes(without_nul)))
}

fn process_info(pid: i32) -> Option<Process> {
    if pid < 1 {
        return None;
    }
    let mut data = MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = size_of::<libc::proc_bsdinfo>() as i32;
    let count =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, data.as_mut_ptr().cast(), size) };
    if count != size {
        return None;
    }
    let data = unsafe { data.assume_init() };
    if data.pbi_status == libc::SZOMB {
        return None;
    }
    Some(Process {
        identity: ProcessIdentity {
            pid,
            started_at_unix_micros: data.pbi_start_tvsec * 1_000_000 + data.pbi_start_tvusec,
        },
        parent: i32::try_from(data.pbi_ppid).ok()?,
        group: i32::try_from(data.pbi_pgid).ok()?,
        owner: data.pbi_uid,
    })
}

pub fn identity(pid: i32) -> Option<ProcessIdentity> {
    process_info(pid).map(|proc| proc.identity)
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
    let mut usage = MaybeUninit::<libc::rusage_info_v0>::uninit();
    let mut task = MaybeUninit::<libc::proc_taskinfo>::uninit();
    let size = size_of::<libc::proc_taskinfo>() as i32;
    let usage_status =
        unsafe { libc::proc_pid_rusage(process.pid, libc::RUSAGE_INFO_V0, usage.as_mut_ptr().cast()) };
    let task_bytes = unsafe {
        libc::proc_pidinfo(process.pid, libc::PROC_PIDTASKINFO, 0, task.as_mut_ptr().cast(), size)
    };
    if identity(process.pid) != Some(process) {
        return result;
    }
    if usage_status == 0 {
        let usage = unsafe { usage.assume_init() };
        result.footprint_bytes = Some(usage.ri_phys_footprint);
        result.rss_bytes = Some(usage.ri_resident_size);
        result.user_cpu_ns = Some(usage.ri_user_time);
        result.system_cpu_ns = Some(usage.ri_system_time);
    }
    if task_bytes == size {
        let task = unsafe { task.assume_init() };
        result.rss_bytes = Some(task.pti_resident_size);
        result.thread_count = u32::try_from(task.pti_threadnum).ok();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descendants_include_late_grandchildren_without_pid_reuse() {
        let id = |pid, started_at_unix_micros| ProcessIdentity { pid, started_at_unix_micros };
        let root = id(2, 50);
        let child = id(3, 51);
        let grandchild = id(4, 52);
        let unrelated = id(5, 49);
        let children = HashMap::from([(2, vec![child, unrelated]), (3, vec![grandchild])]);
        assert_eq!(descendants(&children, vec![root]), HashSet::from([root, child, grandchild]));
        assert_eq!(descendants(&children, vec![child]), HashSet::from([child, grandchild]));
    }
}
