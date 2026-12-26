use super::{
    Linux,
    processes::{Session, identity},
};
use crate::{
    adapters::{AppTarget, TargetKind, TargetName},
    metrics::ProcessIdentity,
    platform::{AppController, ProcessTreeSampler, Shutdown, WindowObserver},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::BTreeSet,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const TERM_GRACE: Duration = Duration::from_secs(4);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(10);
const QUIET_PERIOD: Duration = Duration::from_millis(100);
const SHUTDOWN_POLL: Duration = Duration::from_millis(25);

impl WindowObserver for Linux {
    fn verify_window_session(&self) -> Result<()> {
        ensure!(
            super::detect_native_display().is_some(),
            "未检测到可用的 Wayland/X11 图形会话，请改用 --display weston"
        );
        Ok(())
    }

    fn has_main_window(&self, members: &[ProcessIdentity]) -> Result<bool> {
        Ok(!members.is_empty())
    }
}

impl AppController for Linux {
    type Session = Session;

    fn inspect_target(
        &self,
        name: TargetName,
        path: &Path,
        bundle_id: Option<&str>,
    ) -> Result<AppTarget> {
        let executable = path
            .canonicalize()
            .with_context(|| format!("resolve {}", path.display()))?;
        let meta = executable.metadata()?;
        ensure!(
            meta.is_file() && meta.permissions().mode() & 0o111 != 0,
            "not an executable file: {}",
            executable.display()
        );
        Ok(AppTarget {
            name,
            path: executable.clone(),
            executable,
            bundle_id: bundle_id.map(str::to_owned),
            version: None,
            build: None,
            architectures: vec![std::env::consts::ARCH.into()],
            kind: TargetKind::Executable,
        })
    }

    fn session(&self, target: &AppTarget) -> Session {
        Session::new(target.clone())
    }

    fn launch(&self, session: &mut Self::Session) -> Result<Instant> {
        let mut command = Command::new(&session.target.executable);
        command
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let t0 = Instant::now();
        let child = command
            .spawn()
            .with_context(|| format!("launch {}", session.target.path.display()))?;
        let pid = i32::try_from(child.id())?;
        session.group = Some(pid);
        session.launched_root = identity(pid);
        session.launcher = Some(child);
        Ok(t0)
    }

    fn ensure_stopped(&self, session: &mut Session) -> Result<Shutdown> {
        let started = Instant::now();
        let mut quiet_since = None;
        let mut signaled = BTreeSet::<ProcessIdentity>::new();
        let mut killed = BTreeSet::<ProcessIdentity>::new();
        loop {
            let launcher_done = match session.launcher.as_mut() {
                Some(child) => child.try_wait()?.is_some(),
                None => true,
            };
            let tree = session.observe()?;
            if tree.members.is_empty() && launcher_done {
                if quiet_since.get_or_insert_with(Instant::now).elapsed() >= QUIET_PERIOD {
                    session.launcher = None;
                    session.launched_root = None;
                    session.group = None;
                    return Ok(Shutdown {
                        requested_gui_quit: false,
                        signaled_pids: signaled.into_iter().map(|id| id.pid).collect(),
                        remaining_pids: Vec::new(),
                    });
                }
            } else {
                quiet_since = None;
            }
            if started.elapsed() >= SHUTDOWN_TIMEOUT {
                let pids = tree.members.iter().map(|p| p.pid).collect::<Vec<_>>();
                bail!(
                    "{} did not exit after SIGTERM/SIGKILL; residual PIDs {pids:?}, launcher still running: {}",
                    session.target.name,
                    !launcher_done
                );
            }
            let force = started.elapsed() >= TERM_GRACE;
            for id in tree.members {
                if force {
                    if killed.insert(id) {
                        send_signal(id, libc::SIGKILL)?;
                    }
                } else if signaled.insert(id) {
                    send_signal(id, libc::SIGTERM)?;
                }
            }
            if force
                && !launcher_done
                && let Some(child) = session.launcher.as_mut()
            {
                let _ = child.kill();
            }
            thread::sleep(SHUTDOWN_POLL);
        }
    }
}

fn send_signal(id: ProcessIdentity, sig: libc::c_int) -> Result<()> {
    if identity(id.pid) == Some(id) && unsafe { libc::kill(id.pid, sig) } != 0 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::ESRCH) {
            return Err(error).with_context(|| format!("signal {sig} PID {}", id.pid));
        }
    }
    Ok(())
}
