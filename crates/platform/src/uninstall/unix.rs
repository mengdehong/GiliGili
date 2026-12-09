use std::{io, os::unix::process::CommandExt as _, process::Command, thread, time::Duration};

use rustix::process::{Pid, getppid};

pub(super) fn configure_helper(command: &mut Command) {
    command.current_dir("/").process_group(0);
}

pub(super) struct Parent(Pid);

impl Parent {
    pub(super) fn open(pid: u32) -> Option<Self> {
        let pid = i32::try_from(pid).ok().and_then(Pid::from_raw)?;
        (pid.as_raw_pid() > 1 && getppid() == Some(pid)).then_some(Self(pid))
    }

    pub(super) fn wait(self) -> io::Result<()> {
        while getppid() == Some(self.0) {
            thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }
}
