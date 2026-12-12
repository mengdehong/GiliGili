use super::{
    Macos,
    processes::{Session, identity},
};
use crate::{
    adapters::{AppTarget, TargetKind, TargetName, chrome},
    metrics::ProcessIdentity,
    platform::{AppController, ProcessTreeSampler, Shutdown},
};
use anyhow::{Context, Result, bail, ensure};
use objc2_app_kit::NSRunningApplication;
use std::{
    collections::BTreeSet,
    ffi::OsStr,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const GUI_QUIT_GRACE: Duration = Duration::from_secs(4);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(15);
const QUIET_PERIOD: Duration = Duration::from_millis(150);
const SHUTDOWN_POLL: Duration = Duration::from_millis(25);

impl AppController for Macos {
    type Session = Session;

    fn inspect_target(
        &self,
        name: TargetName,
        path: &Path,
        bundle_id: Option<&str>,
    ) -> Result<AppTarget> {
        let path = path
            .canonicalize()
            .with_context(|| format!("resolve {}", path.display()))?;
        let (kind, executable, id, version, build) = if path.is_dir() {
            ensure!(
                path.extension() == Some(OsStr::new("app")),
                "expected a .app directory: {}",
                path.display()
            );
            let plist = path.join("Contents/Info.plist");
            let name =
                plist_string(&plist, "CFBundleExecutable").context("missing CFBundleExecutable")?;
            ensure!(
                Path::new(&name).file_name() == Some(OsStr::new(&name)),
                "invalid CFBundleExecutable in {}",
                plist.display()
            );
            let id = plist_string(&plist, "CFBundleIdentifier");
            if let Some(expected) = bundle_id {
                ensure!(id.as_deref() == Some(expected), "expected Bundle ID {expected}, found {id:?}");
            }
            (
                TargetKind::Bundle,
                path.join("Contents/MacOS").join(name).canonicalize()?,
                id,
                plist_string(&plist, "CFBundleShortVersionString"),
                plist_string(&plist, "CFBundleVersion"),
            )
        } else {
            (TargetKind::Executable, path.clone(), bundle_id.map(str::to_owned), None, None)
        };
        let meta = executable.metadata()?;
        ensure!(
            meta.is_file() && meta.permissions().mode() & 0o111 != 0,
            "not an executable file: {}",
            executable.display()
        );
        Ok(AppTarget {
            name,
            architectures: architectures(&executable),
            path,
            executable,
            bundle_id: id,
            version,
            build,
            kind,
        })
    }

    fn session(&self, target: &AppTarget, chrome: Option<chrome::Launch>) -> Session {
        Session::new(target.clone(), chrome)
    }

    fn launch(&self, session: &mut Self::Session) -> Result<Instant> {
        self.launch_with_trace(session, None)
    }

    fn ensure_stopped(&self, session: &mut Session) -> Result<Shutdown> {
        let started = Instant::now();
        let devtools_quit = session
            .devtools
            .as_mut()
            .is_some_and(|browser| browser.request_close().is_ok());
        let mut quiet_since = None;
        let mut gui_quit = BTreeSet::new();
        let mut signaled = BTreeSet::<ProcessIdentity>::new();
        loop {
            let launcher_done = match session.launcher.as_mut() {
                Some(child) => child.try_wait()?.is_some(),
                None => true,
            };
            let tree = session.observe()?;
            if tree.members.is_empty() && launcher_done {
                if quiet_since.get_or_insert_with(Instant::now).elapsed() >= QUIET_PERIOD {
                    session.devtools = None;
                    session.launcher = None;
                    session.launched_root = None;
                    session.group = None;
                    return Ok(Shutdown {
                        requested_gui_quit: devtools_quit || !gui_quit.is_empty(),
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
                    "{} did not exit after graceful quit/SIGTERM; residual PIDs {pids:?}, launcher still running: {}",
                    session.target.name,
                    !launcher_done
                );
            }
            for id in &tree.roots {
                if gui_quit.contains(id) || signaled.contains(id) || identity(id.pid) != Some(*id) {
                    continue;
                }
                if devtools_quit && started.elapsed() < GUI_QUIT_GRACE {
                    continue;
                }
                if NSRunningApplication::runningApplicationWithProcessIdentifier(id.pid)
                    .is_some_and(|app| app.terminate())
                {
                    gui_quit.insert(*id);
                } else if !session.real_chrome {
                    signal(*id)?;
                    signaled.insert(*id);
                }
            }
            if tree.roots.is_empty() || (!session.real_chrome && started.elapsed() >= GUI_QUIT_GRACE) {
                for id in tree.members {
                    if signaled.insert(id) {
                        signal(id)?;
                    }
                }
            }
            thread::sleep(SHUTDOWN_POLL);
        }
    }
}

impl Macos {
    pub fn launch_real_chrome(&self, session: &mut Session, page: &str) -> Result<Instant> {
        ensure!(
            session.real_chrome && session.target.kind == TargetKind::Bundle,
            "expected live Chrome bundle"
        );
        let mut command = Command::new("/usr/bin/open");
        command
            .args(["-a"])
            .arg(&session.target.path)
            .args(["--args", "--new-window", page])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let t0 = Instant::now();
        session.launcher = Some(command.spawn().context("launch real-profile Chrome")?);
        Ok(t0)
    }

    pub fn finish_chrome_launch(&self, session: &mut Session) -> Result<()> {
        if let Some((launch, browser)) = session.chrome_launch.as_ref().zip(session.devtools.as_mut()) {
            launch.open_initial_page(browser)?;
        }
        Ok(())
    }

    pub fn launch_giligili_link(&self, session: &mut Session, url: &str) -> Result<Instant> {
        ensure!(
            session.target.name == TargetName::Giligili && session.target.kind == TargetKind::Bundle,
            "GiliGili online launch requires an application bundle"
        );
        self.launch_configured(session, None, Some(url), false)
    }

    pub(crate) fn launch_giligili_isolated(
        &self,
        session: &mut Session,
        url: &str,
        data_home: &Path,
    ) -> Result<Instant> {
        ensure!(session.target.name == TargetName::Giligili, "expected GiliGili");
        let mut command = Command::new(&session.target.executable);
        command
            .env("HOME", data_home)
            .env("GILIGILI_TRACE_DANMAKU", "1")
            .arg(url)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let started = Instant::now();
        let child = command.spawn().context("launch GiliGili with isolated data")?;
        let pid = i32::try_from(child.id())?;
        session.group = Some(pid);
        session.launched_root = identity(pid);
        session.launcher = Some(child);
        Ok(started)
    }

    pub fn launch_bilibili_player(&self, session: &mut Session) -> Result<Instant> {
        ensure!(
            session.target.name == TargetName::Bilibili && session.target.kind == TargetKind::Bundle,
            "Bilibili player observation requires the official application bundle"
        );
        self.launch_configured(session, None, None, true)
    }

    pub fn launch_with_trace(&self, session: &mut Session, stderr: Option<&Path>) -> Result<Instant> {
        self.launch_configured(session, stderr, None, false)
    }

    fn launch_configured(
        &self,
        session: &mut Session,
        stderr: Option<&Path>,
        argument: Option<&str>,
        observe_player: bool,
    ) -> Result<Instant> {
        let isolated = session.target.name == TargetName::Chrome && !session.real_chrome;
        let bundle = !isolated && !observe_player && session.target.kind == TargetKind::Bundle;
        let mut browser = None;
        let mut command = if isolated {
            let (command, channel) = session
                .chrome_launch
                .as_ref()
                .context("Chrome requires a private benchmark profile")?
                .command(&session.target.executable)?;
            browser = Some(channel);
            command
        } else if observe_player {
            let mut command = Command::new(&session.target.executable);
            command.arg("--remote-debugging-pipe");
            browser = Some(chrome::Browser::prepare(&mut command)?);
            command
        } else if bundle {
            let mut open = Command::new("/usr/bin/open");
            open.args(["-n", "-a"]).arg(&session.target.path);
            if let Some(stderr) = stderr {
                open.args(["--env", "GILIGILI_TRACE_STARTUP=1", "--stderr"]).arg(stderr);
            }
            if let Some(argument) = argument {
                open.args(["--args", argument]);
            }
            open
        } else {
            Command::new(&session.target.executable)
        };
        command
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if !bundle && let Some(stderr) = stderr {
            command
                .env("GILIGILI_TRACE_STARTUP", "1")
                .stderr(std::fs::File::create(stderr)?);
        }
        let t0 = Instant::now();
        let child = command
            .spawn()
            .with_context(|| format!("launch {}", session.target.path.display()))?;
        if !bundle {
            let pid = i32::try_from(child.id())?;
            session.group = Some(pid);
            session.launched_root = identity(pid);
        }
        session.launcher = Some(child);
        session.devtools = browser;
        Ok(t0)
    }
}

fn signal(id: ProcessIdentity) -> Result<()> {
    if identity(id.pid) == Some(id) && unsafe { libc::kill(id.pid, libc::SIGTERM) } != 0 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::ESRCH) {
            return Err(error).with_context(|| format!("SIGTERM PID {}", id.pid));
        }
    }
    Ok(())
}

fn plist_string(path: &Path, key: &str) -> Option<String> {
    let result = Command::new("/usr/libexec/PlistBuddy")
        .arg("-c")
        .arg(format!("Print:{key}"))
        .arg(path)
        .output()
        .ok()?;
    result
        .status
        .success()
        .then(|| String::from_utf8_lossy(&result.stdout).trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn architectures(path: &Path) -> Vec<String> {
    let output = Command::new("/usr/bin/file").arg("-b").arg(path).output();
    let Ok(output) = output else { return Vec::new() };
    let text = String::from_utf8_lossy(&output.stdout);
    if !text.starts_with("Mach-O") {
        return Vec::new();
    }
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|value| {
            matches!(
                *value,
                "arm64" | "arm64e" | "arm64_32" | "x86_64" | "x86_64h" | "i386" | "ppc" | "ppc64"
            )
        })
        .map(str::to_owned)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}
