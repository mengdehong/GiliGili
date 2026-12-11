use crate::{
    adapters::{AppTarget, TargetKind, TargetName, chrome},
    metrics::{ProcessIdentity, ProcessSample},
    platform::{AppController, ProcessTree, ProcessTreeSampler},
};
use anyhow::{Result, ensure};
use mach2::{
    kern_return::KERN_SUCCESS,
    mach_time::{mach_timebase_info, mach_timebase_info_data_t},
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    ffi::OsStr,
    mem::{MaybeUninit, size_of},
    num::NonZeroU32,
    os::unix::ffi::OsStrExt,
    path::Path,
    process::Child,
    ptr,
    sync::LazyLock,
};

#[derive(Clone, Copy)]
struct MachTimebase {
    numer: NonZeroU32,
    denom: NonZeroU32,
}

impl MachTimebase {
    fn new(numer: u32, denom: u32) -> Option<Self> {
        Some(Self { numer: NonZeroU32::new(numer)?, denom: NonZeroU32::new(denom)? })
    }

    fn system() -> Option<Self> {
        let mut info = MaybeUninit::<mach_timebase_info_data_t>::uninit();
        if unsafe { mach_timebase_info(info.as_mut_ptr()) } != KERN_SUCCESS {
            return None;
        }
        let info = unsafe { info.assume_init() };
        Self::new(info.numer, info.denom)
    }

    fn nanoseconds(self, ticks: u64) -> Option<u64> {
        let nanos = u128::from(ticks) * u128::from(self.numer.get()) / u128::from(self.denom.get());
        u64::try_from(nanos).ok()
    }
}

static CPU_TIMEBASE: LazyLock<Option<MachTimebase>> = LazyLock::new(MachTimebase::system);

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
    pub chrome_launch: Option<chrome::Launch>,
    pub real_chrome: bool,
    pub devtools: Option<chrome::Browser>,
}

impl Session {
    pub fn new(target: AppTarget, chrome_launch: Option<chrome::Launch>) -> Self {
        Self {
            target,
            launcher: None,
            launched_root: None,
            group: None,
            tracked: HashSet::new(),
            chrome_launch,
            real_chrome: false,
            devtools: None,
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.target.name == TargetName::Chrome && self.launcher.is_some() {
            let _ = super::Macos.ensure_stopped(self);
        }
    }
}

impl Session {
    fn observe_entries(&mut self, entries: &[Process], uid: u32) -> ProcessTree {
        let mut roots = Vec::new();
        let mut seeds = Vec::new();
        let mut children = HashMap::<i32, Vec<ProcessIdentity>>::new();
        let isolated = self.target.name == TargetName::Chrome && !self.real_chrome;
        let group = self.group.filter(|&group| {
            !isolated
                || (self.launched_root.is_some()
                    && entries.iter().all(|proc| {
                        proc.identity.pid != group || Some(proc.identity) == self.launched_root
                    }))
        });
        for proc in entries {
            let id = proc.identity;
            children.entry(proc.parent).or_default().push(id);
            let same_group = group == Some(proc.group)
                && (!isolated
                    || (proc.owner == uid
                        && self.launched_root.is_some_and(|root| {
                            id.started_at_unix_micros >= root.started_at_unix_micros
                        })));
            if self.tracked.contains(&id) || same_group {
                seeds.push(id);
            }
            if self.launched_root == Some(id) {
                roots.push(id);
            }
            if isolated || proc.owner != uid {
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
        ProcessTree { roots, members }
    }
}

impl ProcessTreeSampler for Session {
    fn observe(&mut self) -> Result<ProcessTree> {
        if self.target.name == TargetName::Chrome
            && !self.real_chrome
            && self.launched_root.is_none()
            && let Some(child) = &mut self.launcher
            && child.try_wait()?.is_none()
        {
            self.launched_root = identity(i32::try_from(child.id())?);
        }
        Ok(self.observe_entries(&process_table()?, unsafe { libc::geteuid() }))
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
        if let Some(timebase) = *CPU_TIMEBASE {
            result.user_cpu_ns = timebase.nanoseconds(usage.ri_user_time);
            result.system_cpu_ns = timebase.nanoseconds(usage.ri_system_time);
        }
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
    use anyhow::Context;

    #[test]
    fn converts_apple_silicon_cpu_ticks_without_intermediate_overflow() -> Result<()> {
        let timebase = MachTimebase::new(125, 3).context("invalid Apple Silicon timebase")?;
        assert_eq!(timebase.nanoseconds(24_000_000), Some(1_000_000_000));
        assert_eq!(timebase.nanoseconds(1), Some(41));
        let ticks = u64::MAX / 125;
        assert_eq!(timebase.nanoseconds(ticks * 3), Some(ticks * 125));
        assert_eq!(timebase.nanoseconds(u64::MAX), None);
        Ok(())
    }

    #[test]
    fn preserves_intel_cpu_nanoseconds() -> Result<()> {
        let timebase = MachTimebase::new(1, 1).context("invalid Intel timebase")?;
        assert_eq!(timebase.nanoseconds(1_000_000_000), Some(1_000_000_000));
        assert_eq!(timebase.nanoseconds(u64::MAX), Some(u64::MAX));
        assert!(MachTimebase::new(125, 0).is_none());
        Ok(())
    }

    #[test]
    fn isolated_tree_excludes_other_chrome_roots_and_reused_groups() {
        let mut session = Session::new(
            AppTarget {
                name: TargetName::Chrome,
                path: "/Applications/Google Chrome.app".into(),
                executable: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".into(),
                bundle_id: Some("com.google.Chrome".into()),
                version: None,
                build: None,
                architectures: Vec::new(),
                kind: TargetKind::Bundle,
            },
            None,
        );
        let proc = |pid, parent, group, started_at_unix_micros| Process {
            identity: ProcessIdentity { pid, started_at_unix_micros },
            parent,
            group,
            owner: 501,
        };
        let root = proc(10, 1, 10, 50);
        let child = proc(11, 10, 10, 51);
        let escaped = proc(12, 11, 12, 52);
        let daily = proc(20, 1, 20, 20);
        let daily_child = proc(21, 20, 20, 60);
        let expected = [root.identity, child.identity, escaped.identity];
        let entries = [root, child, escaped, daily, daily_child];
        assert!(session.observe_entries(&entries, 501).members.is_empty());
        session.group = Some(10);
        session.launched_root = Some(expected[0]);
        let isolated = session.observe_entries(&entries, 501);
        assert_eq!(isolated.roots, expected[..1]);
        assert_eq!(isolated.members, expected);
        let orphan = proc(12, 1, 12, 52);
        let reused = proc(10, 1, 10, 100);
        let reused_child = proc(14, 10, 10, 101);
        let later = session.observe_entries(&[orphan, reused, reused_child], 501);
        assert!(later.roots.is_empty());
        assert_eq!(later.members, expected[2..]);
    }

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
