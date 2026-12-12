mod app;
pub mod native;
pub mod network;
pub mod observation;
pub mod commands;
pub mod capture;
pub mod power;
pub mod trace;
mod environment;
mod footprint;
mod processes;
mod windows;
pub mod viewport;

pub use environment::{active_displays, doctor};
pub(crate) use environment::account_home;

pub struct Macos;

pub use windows::{MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH};

use std::sync::atomic::{AtomicBool, Ordering};

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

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

pub fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::Relaxed)
}
