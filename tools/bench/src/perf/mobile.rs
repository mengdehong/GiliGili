use super::{PerfStore, Record, Report, Round, Scene, media, report};
use anyhow::{Context, Result, bail, ensure};
use clap::{Args, ValueEnum};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

pub(super) use media::Video;

#[derive(Args, Default)]
#[group(skip)]
pub(super) struct Options {
    #[arg(long, value_enum, value_delimiter = ',')]
    pub(super) only: Vec<Scene>,
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=1000))]
    pub(super) runs: Option<u32>,
    #[arg(long, value_parser = profile)]
    pub(super) profile: Option<String>,
    #[arg(long, help = "保存 JSON 报告，使用 - 写入标准输出")]
    pub(super) out: Option<PathBuf>,
    #[arg(long, value_parser = nonnegative)]
    pub(super) warmup: Option<f64>,
    #[arg(long, value_parser = positive)]
    pub(super) sample_seconds: Option<f64>,
}

pub(super) fn profile(value: &str) -> Result<String, String> {
    if value.len() <= 64 && super::validate_profile(value).is_ok_and(|name| name == value) {
        Ok(value.into())
    } else {
        Err("invalid_profile_name".into())
    }
}

pub(super) fn nonnegative(value: &str) -> Result<f64, String> {
    value
        .parse::<f64>()
        .ok()
        .filter(|&s| {
            Duration::try_from_secs_f64(s).is_ok_and(|d| Instant::now().checked_add(d).is_some())
        })
        .ok_or_else(|| "invalid duration".into())
}

pub(super) fn positive(value: &str) -> Result<f64, String> {
    nonnegative(value).and_then(|s| {
        if s >= 1e-9 {
            Ok(s)
        } else {
            Err("duration must be positive".into())
        }
    })
}

pub(super) struct Plan {
    pub(super) scene: Scene,
    pub(super) runs: u32,
    pub(super) video: Option<Video>,
    pub(super) warmup: f64,
    pub(super) sample_seconds: f64,
}

fn package_bytes(path: &Path) -> Result<u64> {
    if path.is_file() {
        return Ok(path.metadata()?.len());
    }
    let mut bytes = 0;
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if !entry.file_type()?.is_symlink() {
            bytes += package_bytes(&entry.path())?;
        }
    }
    Ok(bytes)
}

pub(super) fn run(
    options: &Options,
    default_profile: &str,
    version: &str,
    conditions: Value,
    package: Option<PathBuf>,
    mut measure: impl FnMut(&Plan, &mut Value) -> Result<Vec<Round>>,
) -> Result<()> {
    let profile = super::validate_profile(options.profile.as_deref().unwrap_or(default_profile))?;
    let store = PerfStore::default_root();
    let commit = super::git_commit().unwrap_or_else(|_| "unknown".into());
    let time = super::now_timestamp();
    let mut current = Report::new();
    for scene in super::selected_scenes(super::Suite::Core, &options.only) {
        super::check_interrupted()?;
        ensure!(
            scene.spec().worker_scenario.is_none(),
            "移动端暂不支持扩展场景：{}",
            scene.spec().name
        );
        let name = scene.to_possible_value().context("无效场景")?.get_name().to_owned();
        let mut conditions = conditions.clone();
        let rounds = if scene == Scene::Package {
            if package.is_none() && options.only.is_empty() {
                continue;
            }
            let path = package.as_deref().context("缺少安装包")?;
            let bytes = package_bytes(path)?;
            ensure!(bytes > 0, "安装包为空");
            let mut round = Round::default();
            round.add("Installer MB", crate::metrics::megabytes(bytes));
            vec![round]
        } else {
            let idle = scene == Scene::Idle;
            let warmup = options.warmup.unwrap_or(if idle { 10. } else { 5. });
            let sample_seconds = options.sample_seconds.unwrap_or(if idle { 20. } else { 15. });
            if matches!(scene, Scene::Idle | Scene::Hd | Scene::Uhd) {
                conditions["warmup_s"] = json!(warmup);
                conditions["sample_s"] = json!(sample_seconds);
            }
            let video = if let Some(size) = scene.spec().fixture_size {
                fs::create_dir_all(&store.root)?;
                let server = media::serve(&store.root, size)?;
                conditions["sha256"] =
                    json!(super::sha256_file(&store.root.join(format!("{size}.mp4")))?);
                conditions["video"] = json!(format!("{size} 30fps AVC"));
                Some(server)
            } else {
                None
            };
            let runs = options
                .runs
                .unwrap_or(if matches!(scene, Scene::Startup | Scene::Opening) {
                    5
                } else {
                    3
                });
            let plan = Plan { scene, runs, video, warmup, sample_seconds };
            let rounds = measure(&plan, &mut conditions).with_context(|| name.clone())?;
            ensure!(rounds.len() == runs as usize, "未完成全部采样轮次");
            rounds
        };
        current.insert(
            name,
            Record {
                version: version.into(),
                commit: commit.clone(),
                time: time.clone(),
                conditions,
                rounds,
            },
        );
    }
    super::validate_report(&current)?;
    let path = options.out.clone().unwrap_or_else(|| store.latest_path(profile));
    if path == Path::new("-") {
        serde_json::to_writer_pretty(std::io::stdout().lock(), &current)?;
        println!();
    } else {
        report::save(&path, &current)?;
        println!("已保存 {profile} · {}", path.display());
    }
    Ok(())
}

pub(super) fn interrupted() -> bool {
    super::check_interrupted().is_err()
}

pub(super) fn sleep(seconds: f64) -> Result<()> {
    super::check_interrupted()?;
    super::wait_until(
        Instant::now()
            .checked_add(Duration::try_from_secs_f64(seconds)?)
            .context("invalid duration")?,
    )
}

pub(super) fn capture(cmd: &mut Command, timeout: Duration, limit: usize) -> Result<Vec<u8>> {
    ensure!(!interrupted(), "interrupted");
    let mut output = Vec::new();
    stream(cmd, timeout, limit, &[], &mut output, true)?;
    Ok(output)
}

pub(super) fn capture_cleanup(cmd: &mut Command, timeout: Duration, limit: usize) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    stream(cmd, timeout, limit, &[], &mut output, false)?;
    Ok(output)
}

pub(super) fn stream(
    cmd: &mut Command,
    timeout: Duration,
    limit: usize,
    input: &[u8],
    output: &mut impl Write,
    interruptible: bool,
) -> Result<usize> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let start = Instant::now();
    let mut child = cmd
        .stdin(if input.is_empty() {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let result = (|| {
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(input)?;
        }
        let mut stdout = child.stdout.take().context("stdout unavailable")?;
        let (tx, rx) = mpsc::sync_channel(2);
        thread::Builder::new().spawn(move || {
            loop {
                let mut chunk = vec![0; 65536];
                let result = stdout.read(&mut chunk).map(|size| {
                    chunk.truncate(size);
                    chunk
                });
                let finished = !result.as_ref().is_ok_and(|bytes| !bytes.is_empty());
                if tx.send(result).is_err() || finished {
                    break;
                }
            }
        })?;
        let mut count = 0;
        let mut eof = false;
        loop {
            ensure!(!interruptible || !interrupted(), "interrupted");
            let wait = timeout
                .checked_sub(start.elapsed())
                .context("timeout")?
                .min(Duration::from_millis(20));
            if eof {
                if let Some(status) = child.try_wait()? {
                    ensure!(status.success(), "nonzero");
                    return Ok(count);
                }
                thread::sleep(wait.min(Duration::from_millis(2)));
                continue;
            }
            let chunk = match rx.recv_timeout(wait) {
                Ok(chunk) => chunk?,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => bail!("collector failed"),
            };
            eof = chunk.is_empty();
            ensure!(chunk.len() <= limit - count, "output_limit");
            output.write_all(&chunk)?;
            count += chunk.len();
        }
    })();
    if result.is_err() && !matches!(child.try_wait(), Ok(Some(_))) {
        #[cfg(unix)]
        if let Ok(group) = i32::try_from(child.id()) {
            unsafe {
                libc::kill(-group, libc::SIGKILL);
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_report_imports_into_existing_store() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let out = temp.path().join("report.json");
        let app = temp.path().join("Example.app");
        fs::create_dir(&app)?;
        fs::write(app.join("app"), [0; 256])?;
        let options = Options {
            only: vec![Scene::Package, Scene::Idle],
            out: Some(out.clone()),
            ..Default::default()
        };
        run(
            &options,
            "ios-sim",
            "1",
            json!({"runtime":"ios-simulator"}),
            Some(app),
            |plan, _| {
                assert_eq!(plan.scene, Scene::Idle);
                assert_eq!(plan.runs, 3);
                Ok((0..plan.runs)
                    .map(|_| {
                        let mut round = Round::default();
                        round.add("CPU %", 17.);
                        round
                    })
                    .collect())
            },
        )?;
        let store = PerfStore::new(temp.path(), false);
        super::super::run_import(&store, &out, "ios-sim", true)?;
        let report = store.load_baseline("ios-sim")?;
        assert_eq!(report["package"].rounds[0].values["Installer MB"], 0.000256);
        assert_eq!(report["idle"].conditions["sample_s"], 20.);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn collector_limits_output_time_and_drops_stderr() -> Result<()> {
        let run = |script: &str| {
            capture(Command::new("sh").args(["-c", script]), Duration::from_millis(300), 4)
        };
        assert_eq!(run("echo bad >&2; printf good")?, b"good");
        assert_eq!(run("printf 12345").unwrap_err().to_string(), "output_limit");
        assert_eq!(run("sleep 5").unwrap_err().to_string(), "timeout");
        assert!(run("exit 1").is_err());
        Ok(())
    }
}
