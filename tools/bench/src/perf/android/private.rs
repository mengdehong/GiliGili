use super::{Target, Device, Info, distribution, frames::gpu_summary, mobile, sample};
use anyhow::Result;
use chrono::Utc;
use clap::Args;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};
#[cfg(unix)]
use uuid::Uuid;

#[derive(Args)]
struct Common {
    #[command(flatten)]
    target: Target,
    #[arg(long,value_parser=["unspecified","idle","playback","browse"],default_value="unspecified")]
    scenario: String,
    #[arg(long,value_parser=mobile::nonnegative,default_value_t=3.0)]
    settle: f64,
}

#[derive(Args)]
pub(super) struct Startup {
    #[command(flatten)]
    base: Common,
    #[arg(long,value_parser=["cold","warm"],default_value="cold")]
    kind: String,
    #[arg(long,value_parser=["recreate","resume"],default_value="recreate")]
    warm_mode: String,
    #[arg(long,value_parser=clap::value_parser!(u32).range(1..=1000),default_value_t=5)]
    runs: u32,
}

#[derive(Args)]
pub(super) struct Sampling {
    #[command(flatten)]
    base: Common,
    #[arg(long,value_parser=["passive","window","objects"],default_value="window")]
    profile: String,
    #[arg(long,value_parser=mobile::positive)]
    interval: Option<f64>,
    #[arg(long,value_parser=mobile::positive)]
    duration: Option<f64>,
}

#[cfg(unix)]
fn directory(root: &Path, id: &str) -> Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let base = root.join(".mobile/tmp/measurements");
    for path in [root.join(".mobile"), root.join(".mobile/tmp"), base.clone()] {
        anyhow::ensure!(!path.is_symlink(), "采样目录不能是符号链接");
    }
    let mut builder = fs::DirBuilder::new();
    builder.mode(0o700).recursive(true).create(&base)?;
    fs::set_permissions(&base, fs::Permissions::from_mode(0o700))?;
    let dir = base.join(id);
    builder.recursive(false).create(&dir)?;
    Ok(dir)
}

pub(in crate::perf) fn allocate() -> Result<(String, PathBuf)> {
    #[cfg(unix)]
    {
        let id = format!(
            "{}-{:08x}",
            Utc::now().format("%Y%m%dT%H%M%SZ"),
            Uuid::new_v4().as_u128() as u32
        );
        let dir = directory(Path::new("."), &id)?;
        Ok((id, dir))
    }
    #[cfg(not(unix))]
    anyhow::bail!("私有测量报告需要 Unix 文件权限")
}

pub(in crate::perf) fn private_file(path: &Path) -> Result<File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        Ok(File::options().write(true).create_new(true).mode(0o600).open(path)?)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        anyhow::bail!("私有测量报告需要 Unix 文件权限")
    }
}

fn segment(rows: &[Value]) -> Value {
    let first = &rows[0];
    let mut data = first["state"].clone();
    let stable = rows.iter().filter(|r| r["state_changed"] != true);
    let sources = stable
        .clone()
        .filter_map(|r| r["cpu"]["source"].as_str())
        .collect::<BTreeSet<_>>();
    let mut cpu = json!({});
    for source in sources {
        cpu[source] = distribution(
            stable
                .clone()
                .filter(|r| r["cpu"]["source"] == source)
                .filter_map(|r| r["cpu"]["single_core_percent"].as_f64()),
        );
    }
    let rates = stable.clone().filter_map(|r| r["refresh"]["hz"].as_f64());
    let range = rates.clone().reduce(f64::min).zip(rates.reduce(f64::max));
    let total = |metric: &str| {
        let rows = stable.clone().filter(|r| {
            r["ui"]["deadline_classified_frames"]
                .as_u64()
                .is_some_and(|count| count > 0)
        });
        rows.filter_map(|r| r["ui"][metric].as_u64()).reduce(|a, b| a + b)
    };
    let frames = rows
        .iter()
        .filter_map(|r| r["ui"]["new_frames"].as_u64())
        .reduce(|a, b| a + b);
    data["process_generation"] = first["process_generation"].clone();
    data["start_s"] = first["time_s"].clone();
    data["end_s"] = rows[rows.len() - 1]["time_s"].clone();
    data["sample_count"] = json!(rows.len());
    data["cpu_single_core_percent"] = cpu;
    data["cpu_intervals_excluded_at_transition"] = json!(rows.len() - stable.clone().count());
    data["hwui_gpu"] = gpu_summary(rows);
    data["refresh_hz_range"] = json!(range);
    data["ui_deadline_classified_frames"] =
        json!(total("deadline_classified_frames").unwrap_or_default());
    data["ui_missed_deadline_frames"] = json!(total("missed_deadline_frames"));
    data["ui_frames_observed"] = json!(frames);
    for (field, pointer) in [
        ("pss_kib", "/memory/pss_kib"),
        ("rss_kib", "/memory/rss_kib"),
        ("hwui_gpu_bytes", "/ui/hwui/gpu_bytes"),
        ("attached_views", "/ui/hwui/attached_views"),
        ("collection_ms", "/collection/wall_ms"),
    ] {
        data[field] = distribution(rows.iter().filter_map(|r| r.pointer(pointer)?.as_f64()));
    }
    data
}

pub(super) fn summarize(samples: &[Value], starts: &[Value]) -> Value {
    let measured = if samples.first().is_some_and(|r| r["baseline"] == true) {
        &samples[1..]
    } else {
        samples
    };
    let segments: Vec<_> = measured
        .chunk_by(|a, b| a["state"] == b["state"] && a["process_generation"] == b["process_generation"])
        .map(segment)
        .collect();
    let valid = starts.iter().filter(|r| r["valid_for_requested_kind"] == true);
    let home = valid.clone().map(|r| &r["home"]);
    let sources = home
        .clone()
        .filter_map(|r| r["source"].as_str())
        .collect::<BTreeSet<_>>();
    let mut by_source = json!({});
    for source in sources {
        for key in ["activity_setup_ms", "viewable_ms", "submitted_ms", "since_process_ms"] {
            by_source[source][key] = distribution(
                home.clone()
                    .filter(|r| r["source"] == source)
                    .filter_map(|r| r[key].as_f64()),
            );
        }
    }
    json!({"segments":segments,"startup_total_ms":distribution(valid.clone().filter_map(|r|r["total_ms"].as_f64())),
        "startup_activity_ms":distribution(valid.clone().filter_map(|r|r["activity_ms"].as_f64())),
        "startup_excluded":starts.len()-valid.count(),"home_by_source":by_source})
}

fn append(file: &mut File, value: &Value) -> Result<()> {
    serde_json::to_writer(&mut *file, value)?;
    file.write_all(b"\n")?;
    file.flush()?;
    Ok(())
}

fn record(
    args: &Common,
    mode: &str,
    mut conditions: Value,
    measure: impl FnOnce(&Device, &mut Vec<Value>, &mut Option<File>) -> Result<()>,
) -> Result<()> {
    let device = Device::new(&args.target)?;
    let info = Info::read(&device)?;
    let digest = super::super::sha256_file(&std::env::current_exe()?)?;
    let (id, dir) = allocate()?;
    conditions["settle_s"] = json!(args.settle);
    conditions["screen_modified"] = json!(false);
    conditions["navigation_performed"] = json!(false);
    let mut report = json!({"schema":1,"id":id,"started_utc":Utc::now().to_rfc3339(),"mode":mode,
        "scenario":args.scenario,"target":{"kind":if args.target.ace3{"ace3"}else{"avd"},
            "model":info.label,"sdk":info.sdk,"cpu_count":info.cores},
        "app":{"version":info.version,"version_code":info.code},"conditions":conditions,
        "samples":[],"startup":[],"collector":{"script_sha256":digest},"result":"in_progress"});
    let journal = dir.join("partial.jsonl");
    let mut progress = if mode == "monitor" {
        let mut file = private_file(&journal)?;
        append(&mut file, &report)?;
        eprintln!("正在记录私有测量 {id}");
        Some(file)
    } else {
        None
    };
    let mut rows = Vec::new();
    let result = measure(&device, &mut rows, &mut progress);
    drop(progress);
    report["result"] = json!(if mobile::interrupted() {
        "interrupted"
    } else if result.is_ok() {
        "complete"
    } else {
        "collector_failed"
    });
    report["collector"] = device.collector();
    report["collector"]["script_sha256"] = json!(digest);
    let field = if mode == "startup" {
        report["summary"] = summarize(&[], &rows);
        "startup"
    } else {
        report["summary"] = summarize(&rows, &[]);
        "samples"
    };
    report[field] = Value::Array(rows);
    let mut file = private_file(&dir.join("report.json"))?;
    serde_json::to_writer_pretty(&mut file, &report)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    if mode == "monitor" {
        fs::remove_file(journal)?;
    }
    println!("已保存私有测量 {id}");
    result
}

pub(super) fn startup(args: Startup) -> Result<()> {
    let conditions = json!({"requested_start":args.kind,"profile":null,"warm_mode":(args.kind=="warm").then_some(&args.warm_mode),
        "requested_runs":args.runs,"duration_s":null,"interval_s":null});
    record(&args.base, "startup", conditions, |d, rows, _| {
        sample::startup(d, &args.kind, &args.warm_mode, args.runs, args.base.settle, rows)
    })
}

pub(super) fn sample(args: Sampling, monitor: bool) -> Result<()> {
    let interval = args.interval.unwrap_or(if monitor { 5.0 } else { 1.0 });
    let duration = args.duration.unwrap_or(if monitor { 3600.0 } else { 30.0 });
    let mode = if monitor { "monitor" } else { "sample" };
    let conditions = json!({"requested_start":null,"profile":args.profile,"warm_mode":null,
        "requested_runs":null,"duration_s":duration,"interval_s":interval});
    record(&args.base, mode, conditions, |d, rows, journal| {
        sample::collect(d, &args.profile, duration, interval, rows, |row| {
            if let Some(file) = journal {
                append(file, row)?;
            }
            Ok(())
        })
    })
}

#[cfg(all(test, unix))]
#[test]
fn journal_is_private_and_rejects_symlinks() -> Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let temp = tempfile::tempdir()?;
    let dir = directory(temp.path(), "entry")?;
    let path = dir.join("partial.jsonl");
    let mut file = private_file(&path)?;
    append(&mut file, &json!({"result":"in_progress"}))?;
    append(&mut file, &json!({"time_s":0.0}))?;
    assert_eq!(fs::read_to_string(&path)?.lines().count(), 2);
    assert_eq!(dir.metadata()?.permissions().mode() & 0o777, 0o700);
    assert_eq!(path.metadata()?.permissions().mode() & 0o777, 0o600);
    assert!(private_file(&path).is_err());
    let temp = tempfile::tempdir()?;
    fs::create_dir(temp.path().join(".mobile"))?;
    symlink(temp.path(), temp.path().join(".mobile/tmp"))?;
    assert!(directory(temp.path(), "entry").is_err());
    Ok(())
}
