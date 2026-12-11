use super::{commands::bounded, native::Managed};
use crate::{
    local::{Trace, TraceExport, TraceMode},
    metrics::Sample,
};
use anyhow::{Context, Result, bail, ensure};
use quick_xml::{Reader, events::Event};
use std::{
    collections::{BTreeSet, HashSet},
    fs::File,
    io::BufReader,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
mod metrics;
mod xml;

pub struct Recorder {
    child: Managed,
    mode: TraceMode,
    directory: PathBuf,
    recording: PathBuf,
    log: PathBuf,
}

impl TraceMode {
    fn template(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Power => "Power Profiler",
            Self::Metal => "Metal System Trace",
            Self::Hitches => "Animation Hitches",
        }
    }

    fn schemas(self) -> &'static [&'static str] {
        match self {
            Self::Metal => &[
                "time-info",
                "metal-gpu-intervals",
                "metal-known-compositor-process",
                "metal-application-command-buffer-submissions",
                "metal-application-encoders-list",
                "metal-io-surface-access",
            ],
            Self::Hitches => &[
                "time-info",
                "hitches",
                "hitches-frame-lifetimes",
                "hitches-updates",
                "display-surface-swap",
            ],
            _ => &[],
        }
    }
}

pub fn begin(mode: TraceMode, directory: &Path, limit: u64) -> (Option<Recorder>, Option<Trace>) {
    let unavailable = |reason| {
        Some(Trace {
            template: mode.template().into(),
            unavailable_reason: Some(reason),
            ..Trace::default()
        })
    };
    match mode {
        TraceMode::None => (None, None),
        TraceMode::Power => (
            None,
            unavailable(
                "Power Profiler is not supported for a local macOS recording (xctrace verified)".into(),
            ),
        ),
        _ => match Recorder::start(mode, directory, limit) {
            Ok(recorder) => (Some(recorder), None),
            Err(error) => (None, unavailable(format!("{error:#}"))),
        },
    }
}

impl Recorder {
    fn start(mode: TraceMode, directory: &Path, limit: u64) -> Result<Self> {
        let recording = directory.join("hardware.trace");
        let log = directory.join("xctrace.log");
        let output = File::create_new(&log)?;
        let child = Managed(
            Command::new("xcrun")
                .args([
                    "xctrace",
                    "record",
                    "--template",
                    mode.template(),
                    "--all-processes",
                    "--no-prompt",
                    "--time-limit",
                    &format!("{limit}s"),
                    "--output",
                ])
                .arg(&recording)
                .process_group(0)
                .stdin(Stdio::null())
                .stdout(output.try_clone()?)
                .stderr(output)
                .spawn()
                .context("start xctrace record")?,
        );
        Ok(Self {
            child,
            mode,
            directory: directory.into(),
            recording,
            log,
        })
    }

    pub fn wait_ready(&mut self) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            ensure!(!super::interrupted(), "interrupted while starting xctrace");
            ensure!(
                self.child.0.try_wait()?.is_none(),
                "xctrace exited during startup; see {}",
                self.log.display()
            );
            let text = std::fs::read_to_string(&self.log).unwrap_or_default();
            if text.contains("Recording started")
                || text.contains("Ctrl-C to stop")
                || Instant::now() >= deadline
            {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn save(&mut self) -> Result<()> {
        if matches!(self.child.0.try_wait(), Ok(None))
            && let Ok(pid) = i32::try_from(self.child.0.id())
        {
            unsafe { libc::kill(pid, libc::SIGINT) };
        }
        let save_timeout = match self.mode {
            TraceMode::Hitches => Duration::from_secs(360),
            _ => Duration::from_secs(180),
        };
        let deadline = Instant::now() + save_timeout;
        let status = loop {
            if let Some(status) = self.child.0.try_wait()? {
                break status;
            }
            ensure!(!super::interrupted(), "interrupted while saving xctrace");
            ensure!(
                Instant::now() < deadline,
                "xctrace did not finish saving within {}s after SIGINT",
                save_timeout.as_secs()
            );
            thread::sleep(Duration::from_millis(100));
        };
        ensure!(
            status.success() || self.recording.is_dir(),
            "xctrace record failed ({status})"
        );
        Ok(())
    }

    pub fn finish(
        self,
        saved: Result<()>,
        steady: Option<std::ops::Range<u64>>,
        target_pid: Option<i32>,
        samples: &[Sample],
    ) -> Trace {
        let mut trace = Trace {
            template: self.mode.template().into(),
            recording: Some(self.recording.clone()),
            ..Trace::default()
        };
        if let Err(error) = saved
            .and_then(|()| self.export(&mut trace))
            .and_then(|()| self.attribute(&mut trace, steady, target_pid, samples))
        {
            trace.unavailable_reason = Some(format!("{error:#}; see {}", self.log.display()));
        }
        trace
    }

    fn attribute(
        &self,
        trace: &mut Trace,
        steady: Option<std::ops::Range<u64>>,
        target_pid: Option<i32>,
        samples: &[Sample],
    ) -> Result<()> {
        let steady = steady.context("missing steady playback bounds")?;
        let duration = xml::duration_ns(trace.toc.as_ref().context("missing trace TOC")?)?;
        let window = metrics::window(&self.directory.join("time-info.xml"), steady, duration)?;
        let range = window.start_ns..window.end_ns;
        trace.steady_window = Some(window);
        let pids: BTreeSet<_> = samples
            .iter()
            .flat_map(|sample| sample.processes.iter().map(|process| process.identity.pid))
            .chain(target_pid)
            .collect();
        ensure!(!pids.is_empty(), "missing sampled target process tree");
        trace.target_pids = pids.iter().copied().collect();
        let pids = pids.into_iter().collect::<HashSet<_>>();
        match self.mode {
            TraceMode::Metal => trace.metal = Some(metrics::metal(&self.directory, range, &pids)?),
            TraceMode::Hitches => trace.hitches = Some(metrics::hitches(&self.directory, range, &pids)?),
            TraceMode::None | TraceMode::Power => bail!("trace mode has no attribution"),
        }
        Ok(())
    }

    fn export(&self, trace: &mut Trace) -> Result<()> {
        let toc = self.directory.join("trace-toc.xml");
        self.export_xml("--toc", None, &toc)?;
        trace.toc = Some(toc);
        for schema in self.mode.schemas() {
            let path = self.directory.join(format!("{schema}.xml"));
            let xpath = format!("/trace-toc/run/data/table[@schema='{schema}']");
            self.export_xml("--xpath", Some(&xpath), &path)?;
            trace.exports.push(TraceExport {
                schema: (*schema).into(),
                rows: count_rows(&path)?,
                path,
            });
        }
        Ok(())
    }

    fn export_xml(&self, mode: &str, xpath: Option<&str>, path: &Path) -> Result<()> {
        let mut command = Command::new("xcrun");
        command
            .args(["xctrace", "export", "--input"])
            .arg(&self.recording)
            .arg(mode);
        if let Some(xpath) = xpath {
            command.arg(xpath);
        }
        let out = bounded(command.arg("--output").arg(path), Duration::from_secs(90))?;
        ensure!(
            out.status.success(),
            "xctrace export failed: {}",
            super::commands::status_detail(&out)
        );
        Ok(())
    }
}

fn count_rows(path: &Path) -> Result<u64> {
    let mut reader = Reader::from_reader(BufReader::new(File::open(path)?));
    let mut buf = Vec::new();
    let mut rows = 0;
    let mut root = false;
    loop {
        match reader.read_event_into(&mut buf)? {
            Event::Start(tag) | Event::Empty(tag) if tag.name().as_ref() == b"trace-query-result" => {
                root = true
            }
            Event::Start(tag) | Event::Empty(tag) if tag.name().as_ref() == b"row" => rows += 1,
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    ensure!(root, "missing xctrace trace-query-result root");
    Ok(rows)
}
