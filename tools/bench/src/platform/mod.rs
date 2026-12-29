use crate::core::metrics::ProcessIdentity;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Environment {
    pub os: String,
    pub os_version: Option<String>,
    pub os_build: Option<String>,
    pub machine: Option<String>,
    pub chip: Option<String>,
    pub cpu_physical_cores: Option<u32>,
    pub cpu_logical_cores: Option<u32>,
    pub gpus: Vec<Gpu>,
    pub memory_bytes: Option<u64>,
    pub primary_display: Option<Display>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_server: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub virtualized: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_metric: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Gpu {
    pub model: String,
    pub cores: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Display {
    pub width_px: usize,
    pub height_px: usize,
    pub logical_width: usize,
    pub logical_height: usize,
    pub scale: f64,
    pub refresh_hz: Option<f64>,
}

pub mod linux;

#[cfg(target_os = "macos")]
pub mod macos;

pub mod windows;

pub mod contracts;

pub use contracts::*;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Shutdown {
    pub requested_gui_quit: bool,
    pub signaled_pids: Vec<i32>,
    pub remaining_pids: Vec<i32>,
}

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
pub(super) fn mark_interrupted() {
    INTERRUPTED.store(true, Ordering::Relaxed);
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn install_interrupt_handler() -> anyhow::Result<()> {
    extern "C" fn stop(_: libc::c_int) {
        INTERRUPTED.store(true, Ordering::Relaxed);
    }
    let mut action = unsafe { std::mem::zeroed::<libc::sigaction>() };
    action.sa_sigaction = stop as *const () as usize;
    unsafe { libc::sigemptyset(&mut action.sa_mask) };
    for signal in [libc::SIGINT, libc::SIGTERM] {
        if unsafe { libc::sigaction(signal, &action, std::ptr::null_mut()) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    Ok(())
}

#[cfg(windows)]
pub fn install_interrupt_handler() -> anyhow::Result<()> {
    windows::install_interrupt_handler()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn install_interrupt_handler() -> anyhow::Result<()> {
    Ok(())
}

pub fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::Relaxed)
}

pub fn check_interrupted() -> anyhow::Result<()> {
    anyhow::ensure!(!interrupted(), "benchmark interrupted");
    Ok(())
}

pub fn wait_until(deadline: Instant) -> anyhow::Result<()> {
    while Instant::now() < deadline {
        check_interrupted()?;
        thread::sleep(
            deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(50)),
        );
    }
    Ok(())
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
