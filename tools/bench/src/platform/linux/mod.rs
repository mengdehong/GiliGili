#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod parse;

#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod environment;
#[cfg(target_os = "linux")]
mod processes;
#[cfg(target_os = "linux")]
mod weston;

#[cfg(target_os = "linux")]
pub use environment::snapshot_with_runtime;
#[cfg(target_os = "linux")]
pub use processes::Session;
#[cfg(target_os = "linux")]
pub use weston::{WestonSession, detect_native_display};

#[cfg(target_os = "linux")]
pub struct Linux;

#[cfg(target_os = "linux")]
use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "linux")]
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

#[cfg(target_os = "linux")]
pub fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::Relaxed)
}

#[cfg(target_os = "linux")]
pub fn check_interrupted() -> anyhow::Result<()> {
    anyhow::ensure!(!interrupted(), "benchmark interrupted");
    Ok(())
}

#[cfg(target_os = "linux")]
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
