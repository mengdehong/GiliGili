use super::{interrupted, native::host_clock_ns};
use crate::{
    metrics::{self, Phase, Sample},
    platform::{ProcessTree, ProcessTreeSampler},
};
use anyhow::{Context, Result, ensure};
use std::{
    thread,
    time::{Duration, Instant},
};

pub fn take_sample(
    session: &mut impl ProcessTreeSampler,
    samples: &mut Vec<Sample>,
    start_ns: u64,
    phase: Phase,
) -> Result<ProcessTree> {
    let tree = session.observe()?;
    ensure!(!tree.members.is_empty(), "target exited during sampling");
    samples.push(metrics::sample(
        Duration::from_nanos(host_clock_ns() - start_ns),
        metrics::unix_micros(),
        phase,
        session.sample(&tree),
        samples.last(),
    ));
    Ok(tree)
}

pub fn check_interrupted() -> Result<()> {
    ensure!(!interrupted(), "benchmark interrupted");
    Ok(())
}

pub fn wait_until(deadline: Instant) -> Result<()> {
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

pub fn confirm() -> Result<()> {
    use std::io;
    let mut stdin = libc::pollfd {
        fd: libc::STDIN_FILENO,
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        check_interrupted()?;
        let result = unsafe { libc::poll(&mut stdin, 1, 250) };
        if result > 0 {
            let mut line = String::new();
            ensure!(io::stdin().read_line(&mut line)? > 0, "操作确认前输入已关闭");
            return Ok(());
        }
        if result < 0 {
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error).context("读取操作确认");
            }
        }
    }
}
