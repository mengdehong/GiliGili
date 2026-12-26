use super::{
    android::{self, Device, Target, PACKAGE},
    mobile, sha256_file,
};
use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

const MAX_TRACE: usize = 128 * 1024 * 1024;

#[derive(Args)]
pub(super) struct Options {
    #[command(subcommand)]
    action: Action,
    #[arg(
        long,
        global = true,
        default_value = ".mobile/toolchains/tools/trace_processor_shell"
    )]
    processor: PathBuf,
    #[arg(long,global=true,default_value="0",value_parser=mobile::nonnegative)]
    offset: f64,
    #[arg(long,global=true,value_parser=mobile::positive)]
    window: Option<f64>,
}

#[derive(Subcommand)]
enum Action {
    #[command(about = "采集指定 GiliGili 模拟器上正在运行的应用")]
    Capture {
        #[arg(long)]
        serial: String,
        #[arg(long)]
        adb_port: Option<u16>,
        #[arg(long,default_value="10",value_parser=mobile::positive)]
        duration: f64,
        #[arg(long)]
        keep_raw: bool,
    },
    #[command(about = "离线分析已有的本地追踪文件")]
    Analyze {
        #[arg(long)]
        input: PathBuf,
    },
}

struct Query {
    name: &'static str,
    sql: &'static str,
    classes: &'static [&'static str],
    counts: &'static [&'static str],
    measurements: &'static [&'static str],
}

const QUERIES: [Query; 4] = [
    Query {
        name: "coverage",
        sql: include_str!("coverage.sql"),
        classes: &[],
        counts: &["process_count", "sched_present"],
        measurements: &["window_s"],
    },
    Query {
        name: "frames",
        sql: include_str!("frames.sql"),
        classes: &["main_window_candidate", "other_app_surface", "video_surface_candidate"],
        counts: &[
            "frame_rows",
            "process_count",
            "layer_count",
            "expected_matched_frames",
            "deadline_exceeded_frames",
            "finish_late_frames",
            "finish_classified_frames",
            "jank_frames",
            "jank_classified_frames",
            "dropped_frames",
            "display_linked_frames",
            "interval_count",
            "app_deadline_jank_frames",
            "sf_cpu_deadline_jank_frames",
            "sf_gpu_deadline_jank_frames",
            "buffer_stuffing_frames",
            "prediction_error_frames",
            "late_present_frames",
        ],
        measurements: &[
            "present_interval_avg_ms",
            "present_interval_min_ms",
            "present_interval_max_ms",
        ],
    },
    Query {
        name: "cpu",
        sql: include_str!("cpu.sql"),
        classes: &["main", "nsh_images", "other_app_threads", "render_thread"],
        counts: &["thread_count", "sched_slices"],
        measurements: &["cpu_ms"],
    },
    Query {
        name: "quality",
        sql: include_str!("quality.sql"),
        classes: &[],
        counts: &["data_loss_stat_count", "error_stat_count"],
        measurements: &[],
    },
];

impl Query {
    fn statement(&self, offset: f64, window: Option<f64>) -> String {
        if self.name == "quality" {
            return self.sql.into();
        }
        let begin = format!("start_ts + {:.0}", offset * 1e9);
        let end = window
            .map_or_else(|| "end_ts".to_owned(), |s| format!("MIN(end_ts, {begin} + {:.0})", s * 1e9));
        format!(
            "WITH bounds AS (SELECT {begin} AS lo, {end} AS hi FROM trace_bounds), app AS (SELECT upid, pid FROM process WHERE name = '{PACKAGE}') {}",
            self.sql
        )
    }

    fn parse(&self, text: &str) -> Result<Value> {
        let mut lines = text.trim().lines();
        let fields = |line: &str| -> Vec<String> {
            line.split(',')
                .map(|raw| {
                    let raw = raw.trim();
                    raw.strip_prefix('"')
                        .and_then(|v| v.strip_suffix('"'))
                        .unwrap_or(raw)
                        .to_owned()
                })
                .collect()
        };
        let headers = fields(lines.next().context("missing query output")?);
        let expected: BTreeSet<_> = self
            .counts
            .iter()
            .chain(self.measurements)
            .copied()
            .chain((!self.classes.is_empty()).then_some("class"))
            .collect();
        ensure!(
            headers.len() == expected.len()
                && headers.iter().map(String::as_str).collect::<BTreeSet<_>>() == expected,
            "unexpected columns"
        );
        let mut rows = Vec::new();
        let mut missing: BTreeSet<_> = self.classes.iter().copied().collect();
        for line in lines {
            let cells = fields(line);
            ensure!(
                rows.len() < self.classes.len().max(1) && cells.len() == headers.len(),
                "unexpected rows"
            );
            let mut row = json!({});
            for (key, value) in headers.iter().zip(cells) {
                row[key] = if key == "class" {
                    ensure!(missing.remove(value.as_str()), "invalid class");
                    json!(value)
                } else if matches!(value.as_str(), "[NULL]" | "NULL" | "") {
                    Value::Null
                } else if self.counts.contains(&key.as_str()) {
                    json!(value.parse::<u64>()?)
                } else {
                    let number = value.parse::<f64>()?;
                    ensure!(number.is_finite() && number >= 0., "invalid metric");
                    json!(number)
                };
            }
            rows.push(row);
        }
        let mut result = json!({"status":if rows.is_empty() {"no_rows"} else {"available"},"rows":rows});
        if !self.classes.is_empty() {
            result["unobserved_classes"] = json!(missing);
        }
        if self.name == "frames" {
            result["classification"] = json!("layer_name_heuristic_candidates_only");
        }
        Ok(result)
    }
}

fn native_tool(path: &Path) -> Result<PathBuf> {
    let tool = path.canonicalize()?;
    ensure!(tool.is_file(), "native_processor_required");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            tool.metadata()?.permissions().mode() & 0o111 != 0,
            "native_processor_required"
        );
    }
    let mut magic = [0; 4];
    File::open(&tool)?.read_exact(&mut magic)?;
    ensure!(
        matches!(u32::from_be_bytes(magic), 0x7f454c46 | 0xcffaedfe | 0xfeedfacf | 0xcafebabe),
        "native_processor_required"
    );
    Ok(tool)
}

fn analyze(raw: &Path, tool: &Path, options: &Options) -> Result<Value> {
    let raw = raw.canonicalize()?;
    ensure!(
        raw.is_file() && (1..=MAX_TRACE as u64).contains(&raw.metadata()?.len()),
        "invalid_trace_file"
    );
    let mut summary = json!({"gpu":{"status":"unavailable","reason":"gpu_execution_not_collected"}});
    for query in &QUERIES {
        let output = mobile::capture(
            Command::new(tool)
                .args(["--no-ftrace-raw", "-Q"])
                .arg(query.statement(options.offset, options.window))
                .arg(&raw),
            Duration::from_secs(120),
            65536,
        );
        super::check_interrupted()?;
        summary[query.name] = match output {
            Ok(bytes) => query
                .parse(&String::from_utf8_lossy(&bytes))
                .unwrap_or_else(|_| json!({"status":"unavailable","reason":"unexpected_query_output"})),
            Err(_) => json!({"status":"unavailable","reason":"query_failed_or_schema_unsupported"}),
        };
    }
    Ok(summary)
}

fn capture(
    device: &Device,
    duration: f64,
    dir: &Path,
    report: &mut Value,
) -> Result<tempfile::TempPath> {
    let label = device.verify()?;
    let sdk = device
        .read(&["shell", "getprop", "ro.build.version.sdk"])
        .trim()
        .parse::<u32>()
        .ok();
    report["target"] = json!({"kind":"avd","model":label,"sdk":sdk});
    device.verify()?;
    ensure!(device.pid().is_some(), "app_not_running");
    let config = format!("duration_ms: {:.0}\n{}", duration * 1000., include_str!("capture.pbtxt"));
    let mut raw = tempfile::NamedTempFile::new_in(dir)?;
    let started = Instant::now();
    let captured = mobile::stream(
        device
            .command()
            .args(["shell", "-T", "perfetto", "--txt", "-c", "-", "-o", "-"]),
        Duration::from_secs_f64(duration + 20.),
        MAX_TRACE,
        config.as_bytes(),
        &mut raw,
        true,
    )
    .and_then(|n| {
        ensure!(n > 0, "empty trace");
        Ok(n)
    });
    let mut collector = device.collector();
    collector["adb_calls"] = json!(collector["adb_calls"].as_u64().unwrap_or_default() + 1);
    collector["adb_command_seconds"] = json!(
        collector["adb_command_seconds"].as_f64().unwrap_or_default() + started.elapsed().as_secs_f64()
    );
    collector["trace_bytes"] = json!(captured.as_ref().ok().copied().unwrap_or_default());
    if captured.is_err() {
        collector["failures"]["capture_failed"] = json!(1);
    }
    if let (Some(dest), Some(stats)) = (report["collector"].as_object_mut(), collector.as_object()) {
        dest.extend(stats.clone());
    }
    captured?;
    Ok(raw.into_temp_path())
}

pub(super) fn run(options: Options) -> Result<()> {
    let (mode, duration) = match &options.action {
        Action::Capture { serial, duration, .. } => {
            ensure!(
                android::valid_serial(serial) && (1.0..=120.0).contains(duration),
                "invalid capture target or duration"
            );
            ("capture", Some(*duration))
        }
        Action::Analyze { .. } => ("analyze", None),
    };
    let tool = native_tool(&options.processor)?;
    let (id, dir) = android::allocate()?;
    let mut report = json!({"schema":1,"id":id,"mode":mode,"result":"complete","started_utc":chrono::Utc::now().to_rfc3339(),
        "conditions":{"duration_s":duration,"offset_s":options.offset,"window_s":options.window,"buffer_kib":32768,"max_trace_bytes":MAX_TRACE,
            "transport":"adb_shell_v2_stdout","app_started":false,"screen_modified":false},
        "collector":{"script_sha256":sha256_file(&std::env::current_exe()?)?,"processor_sha256":sha256_file(&tool)?},"raw_retained":false});
    let result = (|| -> Result<Value> {
        match &options.action {
            Action::Analyze { input } => {
                report["target"] = json!({"kind":"offline_unverified"});
                analyze(input, &tool, &options)
            }
            Action::Capture { serial, adb_port, duration, keep_raw } => {
                let device = Device::new(&Target {
                    serial: Some(serial.clone()),
                    adb_port: *adb_port,
                    ace3: false,
                })?;
                let raw = capture(&device, *duration, &dir, &mut report)?;
                let summary = analyze(&raw, &tool, &options);
                if *keep_raw {
                    raw.persist_noclobber(dir.join("raw.pftrace"))?;
                    report["raw_retained"] = json!(true);
                } else if let Err(error) = raw.close() {
                    report["result"] = json!("cleanup_incomplete");
                    return Err(error.into());
                }
                summary
            }
        }
    })();
    match &result {
        Ok(summary) => report["summary"] = summary.clone(),
        Err(_) if report["result"] == "complete" => {
            report["result"] = json!(if mobile::interrupted() {
                "interrupted"
            } else {
                "collector_failed"
            })
        }
        _ => {}
    }
    serde_json::to_writer_pretty(android::private_file(&dir.join("trace-summary.json"))?, &report)?;
    println!("已保存追踪摘要 {id}");
    result.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::{Connection, types::ValueRef};

    fn result(db: &Connection, query: &Query, offset: f64, window: Option<f64>) -> Result<Value> {
        let mut stmt = db.prepare(&query.statement(offset, window))?;
        let mut csv = stmt.column_names().collect::<Vec<_>>().join(",");
        let columns = stmt.column_count();
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            csv.push('\n');
            for index in 0..columns {
                if index > 0 {
                    csv.push(',');
                }
                match row.get_ref(index)? {
                    ValueRef::Integer(n) => csv.push_str(&n.to_string()),
                    ValueRef::Real(n) => csv.push_str(&n.to_string()),
                    ValueRef::Text(s) => csv.push_str(std::str::from_utf8(s)?),
                    ValueRef::Null => csv.push_str("[NULL]"),
                    ValueRef::Blob(_) => anyhow::bail!("unexpected binary field"),
                }
            }
        }
        query.parse(&csv)
    }

    #[test]
    fn presentation_intervals_require_unambiguous_display_links() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db.execute_batch(include_str!("sample.sql"))?;
        let frames = result(&db, &QUERIES[1], 0., None)?;
        assert!(!frames.to_string().contains("private"));
        let main = &frames["rows"][0];
        assert_eq!(main["class"], "main_window_candidate");
        assert_eq!(main["frame_rows"], 2);
        assert_eq!(main["deadline_exceeded_frames"], 1);
        assert_eq!(main["app_deadline_jank_frames"], 1);
        assert_eq!(main["present_interval_avg_ms"], 40.);
        db.execute_batch("INSERT INTO expected_frame_timeline_slice SELECT * FROM expected_frame_timeline_slice WHERE surface_frame_token=12;
            INSERT INTO actual_frame_timeline_slice SELECT upid,surface_frame_token,display_frame_token,layer_name,ts,dur+100,on_time_finish,jank_type,present_type FROM actual_frame_timeline_slice WHERE surface_frame_token=0 AND display_frame_token=22;
            DELETE FROM actual_frame_timeline_slice WHERE layer_name LIKE 'SurfaceView%';")?;
        let frames = result(&db, &QUERIES[1], 0., None)?;
        assert_eq!(frames["rows"][0]["expected_matched_frames"], 1);
        assert_eq!(frames["rows"][0]["display_linked_frames"], 1);
        assert_eq!(frames["rows"][0]["interval_count"], 0);
        assert!(frames["rows"][0]["present_interval_avg_ms"].is_null());
        assert!(
            frames["unobserved_classes"]
                .as_array()
                .unwrap()
                .contains(&json!("video_surface_candidate"))
        );
        Ok(())
    }

    #[test]
    fn scheduling_is_clipped_to_the_app_and_time_window() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db.execute_batch(include_str!("sample.sql"))?;
        let query = |index: usize| result(&db, &QUERIES[index], 0., None);
        assert_eq!(
            query(0)?["rows"][0],
            json!({"window_s":0.1,"process_count":1,"sched_present":1})
        );
        assert_eq!(query(3)?["rows"][0], json!({"data_loss_stat_count":1,"error_stat_count":1}));
        let cpu = query(2)?;
        assert_eq!(
            cpu["rows"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|r| r["cpu_ms"].as_f64())
                .sum::<f64>(),
            25.
        );
        assert_eq!(
            result(&db, &QUERIES[2], 0.02, Some(0.01))?["rows"],
            json!([{"class":"render_thread","thread_count":1,"sched_slices":1,"cpu_ms":5.0}])
        );
        Ok(())
    }

    #[test]
    fn refuses_unexpected_processor_output() {
        let query = &QUERIES[2];
        let header = "\"class\",\"thread_count\",\"sched_slices\",\"cpu_ms\"";
        assert!(query.parse(&format!("{header}\n\"main\",1,2,3.5")).is_ok());
        for row in [
            "private,1,2,3",
            "main,1,2,secret",
            "main,1,2,nan",
            "main,1,2,3,secret",
            "main,1,2,3\nmain,1,2,3",
        ] {
            assert!(query.parse(&format!("{header}\n{row}")).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn capture_stream_separates_stderr_and_removes_raw_on_error() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir()?;
        let mut temp = tempfile::NamedTempFile::new_in(dir.path())?;
        assert_eq!(temp.as_file().metadata()?.permissions().mode() & 0o777, 0o600);
        let len = mobile::stream(
            Command::new("sh").args(["-c", "cat; echo private >&2"]),
            Duration::from_secs(2),
            2,
            &[10, 0],
            &mut temp,
            true,
        )?;
        assert_eq!(len, 2);
        assert_eq!(std::fs::read(temp.path())?, [10, 0]);
        assert!(
            mobile::stream(
                Command::new("sh").args(["-c", "echo too-big"]),
                Duration::from_secs(2),
                2,
                &[],
                &mut temp,
                true
            )
            .is_err()
        );
        let path = temp.path().to_owned();
        drop(temp);
        assert!(!path.exists());
        Ok(())
    }
}
