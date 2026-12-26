#[cfg_attr(not(windows), allow(dead_code))]
pub mod parse;

#[cfg(windows)]
mod native {
    use super::parse::{
        descendants, detect_virtualized, filetime_to_cpu_ns, filetime_to_unix_micros,
        format_os_build, format_os_version, normalize_windows_path, select_memory_bytes,
    };
    use crate::{
        adapters::{AppTarget, TargetKind, TargetName},
        metrics::{FootprintReading, ProcessIdentity, ProcessSample},
        platform::{
            AppController, Environment, EnvironmentProbe, ProcessTree, ProcessTreeSampler,
            Shutdown, WindowObserver,
        },
    };
    use anyhow::{Context, Result, bail, ensure};
    use std::{
        collections::{BTreeSet, HashMap, HashSet},
        mem::{MaybeUninit, size_of},
        path::Path,
        process::{Child, Command, Stdio},
        sync::atomic::{AtomicBool, Ordering},
        thread,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, RECT},
        System::{
            Console::SetConsoleCtrlHandler,
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            ProcessStatus::{
                GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
                PROCESS_MEMORY_COUNTERS_EX2,
            },
            SystemInformation::{GetSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO},
            Threading::{
                GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
                QueryFullProcessImageNameW, TerminateProcess,
            },
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, PostMessageW,
            WM_CLOSE,
        },
    };
    use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};

    const MIN_WINDOW_WIDTH: i32 = 320;
    const MIN_WINDOW_HEIGHT: i32 = 200;
    const CLOSE_GRACE: Duration = Duration::from_secs(4);
    const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(10);
    const QUIET_PERIOD: Duration = Duration::from_millis(100);
    const SHUTDOWN_POLL: Duration = Duration::from_millis(25);

    pub struct Windows;

    static INTERRUPTED: AtomicBool = AtomicBool::new(false);

    pub fn install_interrupt_handler() -> Result<()> {
        unsafe extern "system" fn handler(_: u32) -> i32 {
            INTERRUPTED.store(true, Ordering::Relaxed);
            1
        }
        let ok = unsafe { SetConsoleCtrlHandler(Some(handler), 1) };
        ensure!(ok != 0, "failed to install Windows console control handler");
        Ok(())
    }

    pub fn interrupted() -> bool {
        INTERRUPTED.load(Ordering::Relaxed)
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

    struct OwnedHandle(HANDLE);

    impl OwnedHandle {
        fn new(handle: HANDLE) -> Option<Self> {
            if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                None
            } else {
                Some(Self(handle))
            }
        }
    }

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    struct Process {
        identity: ProcessIdentity,
        parent: i32,
        threads: u32,
    }

    pub struct Session {
        pub target: AppTarget,
        pub launcher: Option<Child>,
        pub launched_root: Option<ProcessIdentity>,
        tracked: HashSet<ProcessIdentity>,
        thread_counts: HashMap<ProcessIdentity, u32>,
    }

    impl Session {
        pub fn new(target: AppTarget) -> Self {
            Self {
                target,
                launcher: None,
                launched_root: None,
                tracked: HashSet::new(),
                thread_counts: HashMap::new(),
            }
        }
    }

    fn open_process(pid: u32, access: u32) -> Option<OwnedHandle> {
        OwnedHandle::new(unsafe { OpenProcess(access, 0, pid) })
    }

    fn process_times(handle: HANDLE) -> Option<(u64, u64, u64)> {
        let mut creation = MaybeUninit::<FILETIME>::uninit();
        let mut exit = MaybeUninit::<FILETIME>::uninit();
        let mut kernel = MaybeUninit::<FILETIME>::uninit();
        let mut user = MaybeUninit::<FILETIME>::uninit();
        let ok = unsafe {
            GetProcessTimes(
                handle,
                creation.as_mut_ptr(),
                exit.as_mut_ptr(),
                kernel.as_mut_ptr(),
                user.as_mut_ptr(),
            )
        };
        if ok == 0 {
            return None;
        }
        let creation = unsafe { creation.assume_init() };
        let kernel = unsafe { kernel.assume_init() };
        let user = unsafe { user.assume_init() };
        let started_us = filetime_to_unix_micros(creation.dwLowDateTime, creation.dwHighDateTime)?;
        let kernel_ns = filetime_to_cpu_ns(kernel.dwLowDateTime, kernel.dwHighDateTime)?;
        let user_ns = filetime_to_cpu_ns(user.dwLowDateTime, user.dwHighDateTime)?;
        Some((started_us, user_ns, kernel_ns))
    }

    pub fn identity(pid: i32) -> Option<ProcessIdentity> {
        let pid_u32 = u32::try_from(pid).ok()?;
        let handle = open_process(pid_u32, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let (started_at_unix_micros, _, _) = process_times(handle.0)?;
        Some(ProcessIdentity {
            pid,
            started_at_unix_micros,
        })
    }

    fn executable_path(pid: u32) -> Option<String> {
        let handle = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let mut buf = vec![0u16; 1024];
        let mut len = u32::try_from(buf.len()).ok()?;
        let ok = unsafe { QueryFullProcessImageNameW(handle.0, 0, buf.as_mut_ptr(), &mut len) };
        if ok == 0 || len == 0 {
            return None;
        }
        String::from_utf16(&buf[..len as usize]).ok()
    }

    fn process_table() -> Result<Vec<Process>> {
        let snapshot = OwnedHandle::new(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) })
            .context("CreateToolhelp32Snapshot failed")?;
        let mut entry = PROCESSENTRY32W {
            dwSize: u32::try_from(size_of::<PROCESSENTRY32W>())?,
            ..Default::default()
        };
        let mut result = Vec::new();
        let mut ok = unsafe { Process32FirstW(snapshot.0, &mut entry) };
        while ok != 0 {
            if let Ok(pid) = i32::try_from(entry.th32ProcessID)
                && pid > 0
                && let Some(id) = identity(pid)
            {
                result.push(Process {
                    identity: id,
                    parent: i32::try_from(entry.th32ParentProcessID).unwrap_or(0),
                    threads: entry.cntThreads,
                });
            }
            ok = unsafe { Process32NextW(snapshot.0, &mut entry) };
        }
        Ok(result)
    }

    impl ProcessTreeSampler for Session {
        fn observe(&mut self) -> Result<ProcessTree> {
            if self.launched_root.is_none()
                && let Some(child) = &mut self.launcher
                && child.try_wait()?.is_none()
            {
                self.launched_root = identity(i32::try_from(child.id())?);
            }
            let entries = process_table()?;
            let mut roots = Vec::new();
            let mut seeds = Vec::new();
            let mut children = HashMap::<i32, Vec<ProcessIdentity>>::new();
            let mut threads = HashMap::new();
            let scoped = self.launched_root.is_some();
            let expected_exe = normalize_windows_path(&self.target.executable.to_string_lossy());
            for proc in &entries {
                let id = proc.identity;
                threads.insert(id, proc.threads);
                children.entry(proc.parent).or_default().push(id);
                if self.tracked.contains(&id) {
                    seeds.push(id);
                }
                if self.launched_root == Some(id) {
                    roots.push(id);
                }
                if !scoped
                    && let Ok(pid_u32) = u32::try_from(id.pid)
                    && let Some(path) = executable_path(pid_u32)
                    && normalize_windows_path(&path) == expected_exe
                {
                    roots.push(id);
                }
            }
            roots.sort_unstable();
            roots.dedup();
            seeds.extend(roots.iter().copied());
            self.tracked = descendants(&children, seeds);
            self.thread_counts = threads;
            let mut members = self.tracked.iter().copied().collect::<Vec<_>>();
            members.sort_unstable();
            Ok(ProcessTree { roots, members })
        }

        fn sample(&self, tree: &ProcessTree) -> Vec<ProcessSample> {
            tree.members
                .iter()
                .copied()
                .map(|id| read_usage(id, self.thread_counts.get(&id).copied()))
                .collect()
        }
    }

    fn read_usage(process: ProcessIdentity, thread_count: Option<u32>) -> ProcessSample {
        let mut result = ProcessSample {
            identity: process,
            footprint_bytes: None,
            rss_bytes: None,
            user_cpu_ns: None,
            system_cpu_ns: None,
            thread_count,
        };
        let Ok(pid_u32) = u32::try_from(process.pid) else {
            return result;
        };
        let Some(handle) = open_process(pid_u32, PROCESS_QUERY_LIMITED_INFORMATION) else {
            return result;
        };
        let Some((started_us, user_ns, kernel_ns)) = process_times(handle.0) else {
            return result;
        };
        if started_us != process.started_at_unix_micros {
            return result;
        }
        result.user_cpu_ns = Some(user_ns);
        result.system_cpu_ns = Some(kernel_ns);
        let mut ex2 = PROCESS_MEMORY_COUNTERS_EX2 {
            cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
            ..Default::default()
        };
        let ok_ex2 = unsafe {
            GetProcessMemoryInfo(
                handle.0,
                (&mut ex2 as *mut PROCESS_MEMORY_COUNTERS_EX2).cast::<PROCESS_MEMORY_COUNTERS>(),
                ex2.cb,
            )
        };
        if ok_ex2 != 0 {
            let (footprint, rss) =
                select_memory_bytes(Some(ex2.PrivateWorkingSetSize), ex2.WorkingSetSize);
            result.footprint_bytes = footprint;
            result.rss_bytes = rss;
            return result;
        }
        let mut ex = unsafe { std::mem::zeroed::<PROCESS_MEMORY_COUNTERS_EX>() };
        ex.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let ok_ex = unsafe {
            GetProcessMemoryInfo(
                handle.0,
                (&mut ex as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(),
                ex.cb,
            )
        };
        if ok_ex != 0 {
            let (footprint, rss) = select_memory_bytes(None, ex.WorkingSetSize);
            result.footprint_bytes = footprint;
            result.rss_bytes = rss;
        }
        result
    }

    fn visible_windows_for(members: &[ProcessIdentity]) -> Vec<HWND> {
        struct Context<'a> {
            members: &'a [ProcessIdentity],
            found: Vec<HWND>,
        }
        unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> i32 {
            let ctx = unsafe { &mut *(lparam as *mut Context<'_>) };
            if unsafe { IsWindowVisible(hwnd) } == 0 {
                return 1;
            }
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
            let Ok(pid_i32) = i32::try_from(pid) else {
                return 1;
            };
            if !ctx
                .members
                .iter()
                .any(|m| m.pid == pid_i32 && identity(pid_i32) == Some(*m))
            {
                return 1;
            }
            let mut rect = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut rect) } != 0
                && rect.right - rect.left >= MIN_WINDOW_WIDTH
                && rect.bottom - rect.top >= MIN_WINDOW_HEIGHT
            {
                ctx.found.push(hwnd);
            }
            1
        }
        let mut ctx = Context {
            members,
            found: Vec::new(),
        };
        unsafe {
            EnumWindows(Some(callback), (&mut ctx as *mut Context<'_>) as LPARAM);
        }
        ctx.found
    }

    impl WindowObserver for Windows {
        fn verify_window_session(&self) -> Result<()> {
            Ok(())
        }

        fn has_main_window(&self, members: &[ProcessIdentity]) -> Result<bool> {
            if members.is_empty() {
                return Ok(false);
            }
            Ok(!visible_windows_for(members).is_empty())
        }
    }

    impl AppController for Windows {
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
            ensure!(
                executable.is_file(),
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
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let t0 = Instant::now();
            let child = command
                .spawn()
                .with_context(|| format!("launch {}", session.target.path.display()))?;
            let pid = i32::try_from(child.id())?;
            session.launched_root = identity(pid);
            session.launcher = Some(child);
            Ok(t0)
        }

        fn ensure_stopped(&self, session: &mut Session) -> Result<Shutdown> {
            let started = Instant::now();
            let mut quiet_since = None;
            let mut requested_gui_quit = false;
            let mut signaled = BTreeSet::<ProcessIdentity>::new();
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
                        return Ok(Shutdown {
                            requested_gui_quit,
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
                        "{} did not exit after WM_CLOSE/TerminateProcess; residual PIDs {pids:?}",
                        session.target.name
                    );
                }
                if !requested_gui_quit {
                    let windows = visible_windows_for(&tree.members);
                    if !windows.is_empty() {
                        for hwnd in windows {
                            unsafe {
                                PostMessageW(hwnd, WM_CLOSE, 0, 0);
                            }
                        }
                        requested_gui_quit = true;
                    }
                }
                if !requested_gui_quit || started.elapsed() >= CLOSE_GRACE {
                    for id in tree.members {
                        if signaled.insert(id) {
                            terminate_process(id);
                        }
                    }
                    if !launcher_done && let Some(child) = session.launcher.as_mut() {
                        let _ = child.kill();
                    }
                }
                thread::sleep(SHUTDOWN_POLL);
            }
        }
    }

    fn terminate_process(id: ProcessIdentity) {
        let Ok(pid_u32) = u32::try_from(id.pid) else {
            return;
        };
        if identity(id.pid) != Some(id) {
            return;
        }
        if let Some(handle) = open_process(pid_u32, PROCESS_TERMINATE) {
            unsafe {
                TerminateProcess(handle.0, 1);
            }
        }
    }

    impl EnvironmentProbe for Windows {
        fn snapshot(&self) -> Environment {
            let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
            let cv = hklm
                .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
                .ok();
            let product_name: Option<String> = cv.as_ref().and_then(|k| k.get_value("ProductName").ok());
            let display_version: Option<String> = cv
                .as_ref()
                .and_then(|k| k.get_value("DisplayVersion").ok());
            let build_number: Option<String> = cv
                .as_ref()
                .and_then(|k| k.get_value("CurrentBuildNumber").ok());
            let ubr: Option<u32> = cv.as_ref().and_then(|k| k.get_value("UBR").ok());
            let cpu_key = hklm
                .open_subkey(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0")
                .ok();
            let chip: Option<String> = cpu_key
                .as_ref()
                .and_then(|k| k.get_value::<String, _>("ProcessorNameString").ok())
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            let bios_key = hklm.open_subkey(r"HARDWARE\DESCRIPTION\System\BIOS").ok();
            let manufacturer: Option<String> = bios_key
                .as_ref()
                .and_then(|k| k.get_value("SystemManufacturer").ok());
            let product: Option<String> = bios_key
                .as_ref()
                .and_then(|k| k.get_value("SystemProductName").ok());
            let bios_vendor: Option<String> = bios_key
                .as_ref()
                .and_then(|k| k.get_value("BIOSVendor").ok());
            let mut sys_info = SYSTEM_INFO::default();
            unsafe {
                GetSystemInfo(&mut sys_info);
            }
            let mut mem_status = MEMORYSTATUSEX {
                dwLength: size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            let memory_bytes = (unsafe { GlobalMemoryStatusEx(&mut mem_status) } != 0)
                .then_some(mem_status.ullTotalPhys);
            let virtualized = detect_virtualized(
                manufacturer.as_deref(),
                product.as_deref(),
                bios_vendor.as_deref(),
            );
            Environment {
                os: "Windows".into(),
                os_version: format_os_version(
                    product_name.as_deref(),
                    display_version.as_deref(),
                    build_number.as_deref(),
                ),
                os_build: format_os_build(build_number.as_deref(), ubr),
                machine: product.filter(|s| !s.trim().is_empty()),
                chip,
                cpu_physical_cores: None,
                cpu_logical_cores: (sys_info.dwNumberOfProcessors > 0)
                    .then_some(sys_info.dwNumberOfProcessors),
                gpus: Vec::new(),
                memory_bytes,
                primary_display: None,
                display_server: Some("win32".into()),
                window_mode: None,
                virtualized,
                memory_metric: Some("private_working_set_mb".into()),
            }
        }

        fn footprint(&self, _processes: &[ProcessIdentity]) -> Result<FootprintReading> {
            bail!("footprint CLI is macOS-only; Windows uses PrivateWorkingSetSize")
        }
    }
}

#[cfg(windows)]
pub use native::{
    Session, Windows, check_interrupted, install_interrupt_handler, wait_until,
};
