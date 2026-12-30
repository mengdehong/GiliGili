use super::{ACTIVITY, Device, Info, PACKAGE, Target, cool_down, distribution, frames::Frames, parse};
use crate::{
    core::{app_version, cli_profile, git_commit, metrics::median, nonnegative, process},
    report::android::{
        FlingObservation, HomeScrollMetrics as CoreMetrics, HomeScrollReport,
        HomeScrollRound as RoundReport, print_home_scroll_summary, read_home_scroll_report,
        render_home_scroll_comparison,
    },
};
use anyhow::{Context, Result, ensure};
use chrono::Local;
use clap::Args;
use image::{Rgb, RgbImage, codecs::jpeg::JpegEncoder};
use rusqlite::{Connection, params};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const FIXTURE_VERSION: &str = "home-scroll-v1";
const NSH_CACHE_MAGIC: &[u8; 8] = b"NSHIMG2\n";
const NSH_FRESH_UNTIL: u64 = 4_102_444_800;
const SNAPSHOT_SCHEMA: u32 = 3;
const SNAPSHOT_MAX_STALE_NS: i64 = 24 * 60 * 60 * 1_000_000_000;
const REMOTE_TAR: &str = "/data/local/tmp/giligili-home-scroll-fixture.tar";
const REMOTE_DB: &str = "/data/local/tmp/giligili-home-scroll-snapshots.sqlite";
const REMOTE_VIDEO: &str = "/data/local/tmp/giligili-home-scroll.mp4";
const COVER_VARIANTS: [(u32, u32, &str); 3] = [
    (384, 216, "384w_216h_1c.webp"),
    (512, 288, "512w_288h_1c.webp"),
    (640, 360, "640w_360h_1c.webp"),
];

#[derive(Args)]
pub(super) struct Options {
    #[command(flatten)]
    target: Target,
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=20), default_value_t = 3)]
    runs: u32,
    #[arg(long, value_parser = clap::value_parser!(u16).range(60..=200), default_value_t = 180)]
    cards: u16,
    #[arg(long, value_parser = clap::value_parser!(u8).range(0..=6), default_value_t = 0)]
    max_thermal: u8,
    #[arg(long, value_parser = nonnegative, default_value_t = 60.0)]
    thermal_wait: f64,
    #[arg(long, value_parser = nonnegative, default_value_t = 3.0)]
    cooldown: f64,
    #[arg(long, help = "覆盖报告中的版本标签（例如 0.1.25 或 current）")]
    version_label: Option<String>,
    #[arg(long, value_parser = cli_profile)]
    profile: Option<String>,
    #[arg(long, help = "保存 JSON 报告，使用 - 写入标准输出")]
    out: Option<PathBuf>,
    #[arg(long, value_name = "FILE", help = "对比指定基线报告并输出 Markdown 对比表格")]
    baseline: Option<PathBuf>,
}

struct AppStateGuard {
    device: Device,
    use_root: bool,
    active: bool,
}

impl AppStateGuard {
    fn seed(device: &Device, db_path: &Path, images_tar: &Path) -> Result<Self> {
        device.stop()?;
        let use_root = device.is_ace3() && has_su(device);
        if !use_root {
            ensure!(
                has_run_as(device),
                "设备缺少 su 且当前安装包不可使用 run-as，无法注入离线缓存"
            );
        }
        device.push(db_path, REMOTE_DB)?;
        device.push(images_tar, REMOTE_TAR)?;
        let script = if use_root {
            format!(
                "chmod 0644 {REMOTE_DB} {REMOTE_TAR} && su -c '\
                set -e; \
                BASE=/data/data/{PACKAGE}; \
                OWNER=$(stat -c %u:%g \"$BASE/files\"); \
                CACHE_OWNER=$(stat -c %u:%g \"$BASE/cache\"); \
                if [ ! -e \"$BASE/.bench_bak_files\" ]; then mv \"$BASE/files\" \"$BASE/.bench_bak_files\"; else rm -rf \"$BASE/files\"; fi; \
                if [ ! -e \"$BASE/.bench_bak_cache\" ]; then mv \"$BASE/cache\" \"$BASE/.bench_bak_cache\"; else rm -rf \"$BASE/cache\"; fi; \
                mkdir -p \"$BASE/files\" \"$BASE/cache/giligili\" \"$BASE/cache/nsh/{PACKAGE}/images\"; \
                cp {REMOTE_DB} \"$BASE/cache/giligili/page-snapshots.sqlite\"; \
                tar -xf {REMOTE_TAR} -C \"$BASE/cache/nsh/{PACKAGE}/images\"; \
                chown -R \"$OWNER\" \"$BASE/files\"; \
                chown -R \"$CACHE_OWNER\" \"$BASE/cache\"; \
                chmod 0700 \"$BASE/files\" \"$BASE/cache/giligili\"; \
                chmod 0600 \"$BASE/cache/giligili/page-snapshots.sqlite\"'"
            )
        } else {
            format!(
                "chmod 0644 {REMOTE_DB} {REMOTE_TAR} && run-as {PACKAGE} sh -c '\
                set -e; \
                if [ ! -e .bench_bak_files ]; then mv files .bench_bak_files; else rm -rf files; fi; \
                if [ ! -e .bench_bak_cache ]; then mv cache .bench_bak_cache; else rm -rf cache; fi; \
                mkdir -p files cache/giligili cache/nsh/{PACKAGE}/images; \
                cp {REMOTE_DB} cache/giligili/page-snapshots.sqlite; \
                tar -xf {REMOTE_TAR} -C cache/nsh/{PACKAGE}/images'"
            )
        };
        let mut guard = Self {
            device: device.clone_transport(),
            use_root,
            active: true,
        };
        if let Err(err) = device.shell_script(&script, Duration::from_secs(60)) {
            guard.restore();
            return Err(err).context("注入离线首页数据失败");
        }
        let _ = device.shell_script(&format!("rm -f {REMOTE_DB} {REMOTE_TAR}"), Duration::from_secs(10));
        Ok(guard)
    }

    fn refresh_snapshot(&self, db_path: &Path) -> Result<()> {
        self.device.stop()?;
        self.device.push(db_path, REMOTE_DB)?;
        let script = if self.use_root {
            format!(
                "chmod 0644 {REMOTE_DB} && su -c '\
                set -e; \
                BASE=/data/data/{PACKAGE}; \
                CACHE_OWNER=$(stat -c %u:%g \"$BASE/cache\"); \
                rm -f \"$BASE/cache/giligili/page-snapshots.sqlite\" \"$BASE/cache/giligili/page-snapshots.sqlite-wal\" \"$BASE/cache/giligili/page-snapshots.sqlite-shm\"; \
                cp {REMOTE_DB} \"$BASE/cache/giligili/page-snapshots.sqlite\"; \
                chown \"$CACHE_OWNER\" \"$BASE/cache/giligili/page-snapshots.sqlite\"; \
                chmod 0600 \"$BASE/cache/giligili/page-snapshots.sqlite\"' && rm -f {REMOTE_DB}"
            )
        } else {
            format!(
                "chmod 0644 {REMOTE_DB} && run-as {PACKAGE} sh -c '\
                set -e; \
                rm -f cache/giligili/page-snapshots.sqlite cache/giligili/page-snapshots.sqlite-wal cache/giligili/page-snapshots.sqlite-shm; \
                cp {REMOTE_DB} cache/giligili/page-snapshots.sqlite' && rm -f {REMOTE_DB}"
            )
        };
        self.device
            .shell_script(&script, Duration::from_secs(30))
            .context("刷新离线首页快照失败")?;
        Ok(())
    }

    fn restore(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        self.device.cleanup_mode();
        let _ = self.device.stop();
        let script = if self.use_root {
            format!(
                "rm -f {REMOTE_DB} {REMOTE_TAR} {REMOTE_VIDEO}; su -c '\
                BASE=/data/data/{PACKAGE}; \
                if [ -e \"$BASE/.bench_bak_files\" ]; then rm -rf \"$BASE/files\" && mv \"$BASE/.bench_bak_files\" \"$BASE/files\"; fi; \
                if [ -e \"$BASE/.bench_bak_cache\" ]; then rm -rf \"$BASE/cache\" && mv \"$BASE/.bench_bak_cache\" \"$BASE/cache\"; fi'"
            )
        } else {
            format!(
                "rm -f {REMOTE_DB} {REMOTE_TAR} {REMOTE_VIDEO}; run-as {PACKAGE} sh -c '\
                if [ -e .bench_bak_files ]; then rm -rf files && mv .bench_bak_files files; fi; \
                if [ -e .bench_bak_cache ]; then rm -rf cache && mv .bench_bak_cache cache; fi'"
            )
        };
        let _ = self.device.shell_script(&script, Duration::from_secs(30));
    }
}

impl Drop for AppStateGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

fn has_su(device: &Device) -> bool {
    device
        .shell_script("su -c id", Duration::from_secs(5))
        .is_ok_and(|out| out.contains("uid=0"))
}

fn has_run_as(device: &Device) -> bool {
    device
        .shell_script(&format!("run-as {PACKAGE} id"), Duration::from_secs(5))
        .is_ok_and(|out| out.contains("uid="))
}

fn focused(raw: &str) -> bool {
    raw.lines().any(|line| {
        line.trim()
            .strip_prefix("mCurrentFocus=Window{")
            .and_then(|s| s.strip_suffix('}'))
            .filter(|s| !s.contains(['{', '}']))
            .and_then(|s| s.rsplit_once(char::is_whitespace))
            .is_some_and(|(_, activity)| activity == ACTIVITY)
    })
}

fn parse_wm_size(raw: &str) -> Result<(u32, u32)> {
    let pick = |prefix: &str| {
        raw.lines().find_map(|line| {
            let dims = line.trim().strip_prefix(prefix)?.trim();
            let (w, h) = dims.split_once('x')?;
            Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))
        })
    };
    pick("Override size:")
        .or_else(|| pick("Physical size:"))
        .context("无法解析屏幕分辨率")
}

fn record_dimensions(width: u32, height: u32) -> (u32, u32) {
    let long = width.max(height) as f64;
    let scale = (960.0 / long).min(0.4);
    let round16 = |v: u32| (((v as f64 * scale).round() as u32).max(160) / 16) * 16;
    (round16(width), round16(height))
}

fn cache_filename(url: &str) -> String {
    let digest = Sha256::digest(url.as_bytes());
    let mut name = String::with_capacity(32);
    for byte in &digest[..16] {
        name.push_str(&format!("{byte:02x}"));
    }
    name
}

fn encode_nsh_cache_entry(url: &str, body: &[u8], fresh_until: u64) -> Vec<u8> {
    let header = format!("url\t{url}\nfresh\t{fresh_until}\nstrict\t0\n");
    let header_bytes = header.as_bytes();
    let mut crc = crc32fast::Hasher::new();
    crc.update(header_bytes);
    crc.update(body);
    let mut out = Vec::with_capacity(NSH_CACHE_MAGIC.len() + 4 + header_bytes.len() + 12 + body.len());
    out.extend_from_slice(NSH_CACHE_MAGIC);
    out.extend_from_slice(&(header_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(header_bytes);
    out.extend_from_slice(&(body.len() as u64).to_le_bytes());
    out.extend_from_slice(&crc.finalize().to_le_bytes());
    out.extend_from_slice(body);
    out
}

fn hsv_to_rgb(hue_deg: f32, sat: f32, val: f32) -> [u8; 3] {
    let h = (hue_deg.rem_euclid(360.0)) / 60.0;
    let c = val * sat;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let m = val - c;
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [
        ((r + m) * 255.0).clamp(0.0, 255.0) as u8,
        ((g + m) * 255.0).clamp(0.0, 255.0) as u8,
        ((b + m) * 255.0).clamp(0.0, 255.0) as u8,
    ]
}

fn generate_cover_jpeg(index: usize, width: u32, height: u32) -> Result<Vec<u8>> {
    let mut img = RgbImage::new(width, height);
    let base_hue = ((index as f32 * 47.0) + 12.0) % 360.0;
    let accent_hue = (base_hue + 145.0) % 360.0;
    let mut seed = (index as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let cx = ((index * 73) % width as usize) as f32;
    let cy = ((index * 59) % height as usize) as f32;
    let radius = (height as f32 * 0.28).max(24.0);
    for y in 0..height {
        let fy = y as f32 / height as f32;
        for x in 0..width {
            let fx = x as f32 / width as f32;
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let noise = ((seed & 0x1F) as f32 - 16.0) / 255.0;
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let in_circle = dx * dx + dy * dy < radius * radius;
            let wave = ((fx * 18.0 + fy * 11.0 + index as f32 * 0.7).sin() * 0.5 + 0.5) * 0.22;
            let stripe = if ((x + y + index as u32 * 7) / 14).is_multiple_of(2) {
                0.08
            } else {
                -0.06
            };
            let hue = if in_circle {
                accent_hue + fx * 35.0
            } else {
                base_hue + fx * 55.0 + fy * 30.0
            };
            let sat = (0.78 + wave * 0.4 + noise * 0.3).clamp(0.68, 0.98);
            let val = (0.62 + (1.0 - fy) * 0.22 + stripe + noise * 0.5).clamp(0.45, 0.95);
            img.put_pixel(x, y, Rgb(hsv_to_rgb(hue, sat, val)));
        }
    }
    let mut bytes = Vec::with_capacity(48 * 1024);
    let mut encoder = JpegEncoder::new_with_quality(&mut bytes, 85);
    encoder.encode_image(&img)?;
    Ok(bytes)
}

fn cover_base_url(index: usize) -> String {
    format!("https://i0.hdslb.com/bfs/archive/offline-home-bench-{index:03}.jpg")
}

fn build_snapshot_payload(cards: usize) -> Result<Vec<u8>> {
    let mut items = Vec::with_capacity(cards);
    for i in 0..cards {
        let bvid = format!("BV1bench{i:04}");
        let kind = match i % 5 {
            0 => "架构拆解与渲染管线调优实战记录",
            1 => "超长列表高速滚动与图像解码压测对比",
            2 => "离线复现场景卡片排版与封面加载观测",
            3 => "移动端内存回收机制与视口预取实验",
            _ => "高刷屏帧时间稳定性与掉帧定位笔记",
        };
        items.push(json!({
            "target": {
                "Online": {
                    "id": { "Bv": bvid },
                    "part": null,
                    "start": null
                }
            },
            "title": format!("#{idx:03} {kind}（样本 {group}）", idx = i + 1, group = (i % 12) + 1),
            "owner": format!("离线测试频道{:02}", (i % 24) + 1),
            "published": 1_766_000_000_i64 - (i as i64) * 3600,
            "owner_id": 10001_u64 + (i as u64 % 24),
            "danmaku": 320_u64 + (i as u64 * 97) % 18_000,
            "cover": cover_base_url(i),
            "duration": { "secs": 180_u64 + (i as u64 * 43) % 2400, "nanos": 0_u32 },
            "views": 12_500_u64 + (i as u64 * 7919) % 1_800_000,
            "history_key": null,
            "progress": null,
            "badge": null
        }));
    }
    let filters = [0_u8; 32];
    let stored = json!({
        "filters": filters,
        "page": {
            "items": items,
            "next": null
        }
    });
    Ok(serde_json::to_vec(&stored)?)
}

fn write_snapshot_db(path: &Path, cards: usize, now_ns: i64) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if path.exists() {
        fs::remove_file(path)?;
    }
    let payload = build_snapshot_payload(cards)?;
    let fingerprint = Sha256::digest(&payload);
    let expires = now_ns.saturating_add(SNAPSHOT_MAX_STALE_NS);
    let size = payload.len() as i64;
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA auto_vacuum = INCREMENTAL;
         PRAGMA secure_delete = ON;
         PRAGMA journal_mode = DELETE;
         PRAGMA synchronous = NORMAL;
         CREATE TABLE IF NOT EXISTS page_snapshots (
            scope TEXT NOT NULL,
            cache_key TEXT NOT NULL,
            schema_version INTEGER NOT NULL,
            fingerprint BLOB NOT NULL,
            payload BLOB NOT NULL,
            size_bytes INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            expires_at INTEGER NOT NULL,
            last_accessed INTEGER NOT NULL,
            PRIMARY KEY (scope, cache_key)
         );
         CREATE INDEX IF NOT EXISTS page_snapshots_expiry ON page_snapshots(expires_at);
         CREATE INDEX IF NOT EXISTS page_snapshots_lru ON page_snapshots(last_accessed);",
    )?;
    for key in [
        "giligili-home-web-recommended",
        "giligili-home-app-recommended",
        "giligili-home-desktop-recommended",
    ] {
        conn.execute(
            "INSERT INTO page_snapshots
             (scope, cache_key, schema_version, fingerprint, payload, size_bytes, updated_at, expires_at, last_accessed)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?7)",
            params![
                "public",
                key,
                SNAPSHOT_SCHEMA,
                fingerprint.as_slice(),
                payload.as_slice(),
                size,
                now_ns,
                expires
            ],
        )?;
    }
    Ok(())
}

fn ensure_images_tar(cards: usize) -> Result<PathBuf> {
    let dir = PathBuf::from(format!("outputs/perf/fixtures/{FIXTURE_VERSION}-n{cards}"));
    let tar_path = dir.join("images.tar");
    if tar_path.is_file() && tar_path.metadata()?.len() > 0 {
        return Ok(tar_path);
    }
    let images_dir = dir.join("images");
    fs::create_dir_all(&images_dir)?;
    eprintln!("生成离线首页封面缓存（{cards} 张 × 3 规格）…");
    for i in 0..cards {
        let base = cover_base_url(i);
        for &(w, h, suffix) in &COVER_VARIANTS {
            let url = format!("{base}@{suffix}");
            let jpeg = generate_cover_jpeg(i, w, h)?;
            let entry = encode_nsh_cache_entry(&url, &jpeg, NSH_FRESH_UNTIL);
            fs::write(images_dir.join(cache_filename(&url)), entry)?;
        }
    }
    let tmp = dir.join("images.tar.tmp");
    let status = Command::new("tar")
        .args(["-cf"])
        .arg(&tmp)
        .arg("-C")
        .arg(&images_dir)
        .arg(".")
        .status()
        .context("打包离线图片缓存失败")?;
    ensure!(status.success(), "tar 打包离线图片缓存失败");
    fs::rename(&tmp, &tar_path)?;
    let _ = fs::remove_dir_all(&images_dir);
    Ok(tar_path)
}

fn now_epoch_ns() -> i64 {
    let dur = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(dur.as_nanos()).unwrap_or(i64::MAX)
}

#[derive(Clone, Copy)]
struct ProcClock {
    uptime: f64,
    ticks: u64,
    start: u64,
}

impl ProcClock {
    fn read(device: &Device, pid: u32) -> Result<Self> {
        let raw = device.capture(&[
            "shell",
            &format!("read now idle < /proc/uptime && echo $now && cat /proc/{pid}/stat"),
        ])?;
        let (at, stat) = raw.split_once('\n').context("无法读取进程 CPU 计数")?;
        let (ticks, start) = parse::parse_proc(stat).context("解析 /proc/pid/stat 失败")?;
        Ok(Self { uptime: at.trim().parse()?, ticks, start })
    }

    fn cpu_percent(self, next: Self, hz: u64) -> Result<f64> {
        ensure!(
            self.start == next.start && self.ticks <= next.ticks && self.uptime < next.uptime && hz > 0,
            "采样期间进程或时钟发生变化"
        );
        Ok((next.ticks - self.ticks) as f64 * 100.0 / hz as f64 / (next.uptime - self.uptime))
    }
}

struct ScrollSampleSummary {
    durations_ms: Vec<f64>,
    classified: u64,
    missed: u64,
    disjoint: u64,
    peak_pss_kib: u64,
    memory_samples: usize,
}

fn swipe(device: &Device, x1: u32, y1: u32, x2: u32, y2: u32, ms: u32) -> Result<()> {
    let args = [
        x1.to_string(),
        y1.to_string(),
        x2.to_string(),
        y2.to_string(),
        ms.to_string(),
    ];
    device.capture(&[
        "shell", "input", "swipe", &args[0], &args[1], &args[2], &args[3], &args[4],
    ])?;
    Ok(())
}

fn guard_foreground(device: &Device, pid: u32) -> Result<()> {
    ensure!(device.pid() == Some(pid), "测试期间进程发生重启或退出");
    let window = device.capture(&["shell", "dumpsys window | grep -F mCurrentFocus="])?;
    ensure!(focused(&window), "测试期间 GiliGili 不在前台");
    Ok(())
}

struct ScrollMetricsResult {
    cpu_percent: f64,
    frame_p95_ms: f64,
    jank_percent: f64,
    peak_memory_mb: f64,
    observed_frames: usize,
    classified_frames: u64,
    missed_frames: u64,
    disjoint_ring_windows: u64,
    scroll_duration_s: f64,
    memory_samples: usize,
}

fn run_scroll_metrics_phase(
    device: &Device,
    hz: u64,
    refresh_hz: Option<f64>,
    width: u32,
    height: u32,
) -> Result<ScrollMetricsResult> {
    device.stop()?;
    device.capture(&["shell", "input", "keyevent", "224"])?;
    device.start(false)?;
    process::sleep(2.2)?;
    let pid = device.pid().context("未能获取测试进程 PID")?;
    guard_foreground(device, pid)?;

    device.capture(&["shell", "dumpsys", "gfxinfo", PACKAGE, "reset"])?;
    let mut frames = Frames::default();
    let _ = frames.collect(
        &device.read(&["shell", "dumpsys", "gfxinfo", PACKAGE, "framestats"]),
        refresh_hz,
        true,
    );

    let initial_pss = parse::parse_memory(
        &device.read(&["shell", "dumpsys", "meminfo", "--local", PACKAGE]),
    )["pss_kib"]
        .as_u64()
        .context("缺少初始内存样本")?;

    let stop = Arc::new(AtomicBool::new(false));
    let stop_worker = Arc::clone(&stop);
    let sampler_dev = device.clone_transport();
    let sampler = thread::spawn(move || {
        let mut local_frames = frames;
        let mut durations = Vec::new();
        let mut classified = 0_u64;
        let mut missed = 0_u64;
        let mut disjoint = 0_u64;
        let mut peak_pss_kib = initial_pss;
        let mut memory_samples = 1_usize;
        let mut tick = 0_u64;
        while !stop_worker.load(Ordering::Acquire) {
            let loop_start = Instant::now();
            let gfx = sampler_dev.read(&["shell", "dumpsys", "gfxinfo", PACKAGE, "framestats"]);
            let batch = local_frames.collect(&gfx, refresh_hz, false);
            durations.extend(batch.durations_ms);
            classified += batch.classified;
            missed += batch.missed;
            disjoint += u64::from(batch.disjoint);
            tick += 1;
            if tick.is_multiple_of(3) {
                let mem = sampler_dev.read(&["shell", "dumpsys", "meminfo", "--local", PACKAGE]);
                if let Some(pss) = parse::parse_memory(&mem)["pss_kib"].as_u64() {
                    peak_pss_kib = peak_pss_kib.max(pss);
                    memory_samples += 1;
                }
            }
            let wait = Duration::from_millis(350).saturating_sub(loop_start.elapsed());
            if !wait.is_zero() {
                thread::sleep(wait);
            }
        }
        let gfx = sampler_dev.read(&["shell", "dumpsys", "gfxinfo", PACKAGE, "framestats"]);
        let batch = local_frames.collect(&gfx, refresh_hz, false);
        durations.extend(batch.durations_ms);
        classified += batch.classified;
        missed += batch.missed;
        disjoint += u64::from(batch.disjoint);
        let mem = sampler_dev.read(&["shell", "dumpsys", "meminfo", "--local", PACKAGE]);
        if let Some(pss) = parse::parse_memory(&mem)["pss_kib"].as_u64() {
            peak_pss_kib = peak_pss_kib.max(pss);
            memory_samples += 1;
        }
        ScrollSampleSummary {
            durations_ms: durations,
            classified,
            missed,
            disjoint,
            peak_pss_kib,
            memory_samples,
        }
    });

    let x = width / 2;
    let y_slow_start = height * 78 / 100;
    let y_slow_end = height * 32 / 100;
    let y_fling_bot = height * 82 / 100;
    let y_fling_top = height * 20 / 100;

    let clock_start = ProcClock::read(device, pid)?;
    let gesture_result = (|| -> Result<()> {
        for _ in 0..3 {
            swipe(device, x, y_slow_start, x, y_slow_end, 650)?;
            process::sleep(0.45)?;
        }
        for _ in 0..3 {
            swipe(device, x, y_fling_bot, x, y_fling_top, 55)?;
            process::sleep(1.5)?;
        }
        for _ in 0..2 {
            swipe(device, x, y_slow_end, x, y_slow_start, 550)?;
            process::sleep(0.4)?;
        }
        for _ in 0..2 {
            swipe(device, x, y_fling_top, x, y_fling_bot, 55)?;
            process::sleep(1.4)?;
        }
        Ok(())
    })();

    let clock_end = ProcClock::read(device, pid);
    stop.store(true, Ordering::Release);
    let summary = sampler.join().map_err(|_| anyhow::anyhow!("采样线程异常退出"))?;
    gesture_result?;
    guard_foreground(device, pid)?;

    let clock_end = clock_end?;
    let cpu = clock_start.cpu_percent(clock_end, hz)?;
    let duration_s = clock_end.uptime - clock_start.uptime;
    ensure!(
        summary.classified >= 20 && !summary.durations_ms.is_empty(),
        "有效帧样本不足（{} 帧）",
        summary.durations_ms.len()
    );
    let p95 = distribution(summary.durations_ms.iter().copied())["p95"]
        .as_f64()
        .context("无法计算帧耗时 P95")?;
    let jank_pct = summary.missed as f64 * 100.0 / summary.classified as f64;
    let peak_mem_mb = summary.peak_pss_kib as f64 * 1024.0 / 1_000_000.0;
    Ok(ScrollMetricsResult {
        cpu_percent: cpu,
        frame_p95_ms: p95,
        jank_percent: jank_pct,
        peak_memory_mb: peak_mem_mb,
        observed_frames: summary.durations_ms.len(),
        classified_frames: summary.classified,
        missed_frames: summary.missed,
        disjoint_ring_windows: summary.disjoint,
        scroll_duration_s: duration_s,
        memory_samples: summary.memory_samples,
    })
}

fn decode_video_frames(path: &Path, width: u32, height: u32) -> Result<(Vec<f64>, Vec<u8>)> {
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "frame=pts_time",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .context("调用 ffprobe 失败，请确认已安装 ffmpeg")?;
    ensure!(probe.status.success(), "ffprobe 解析录屏失败");
    let pts: Vec<f64> = String::from_utf8_lossy(&probe.stdout)
        .lines()
        .filter_map(|line| line.trim().parse::<f64>().ok())
        .filter(|t| t.is_finite())
        .collect();
    ensure!(pts.len() >= 10, "录屏帧数过少（{} 帧）", pts.len());

    let decode = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-fps_mode",
            "passthrough",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
        ])
        .output()
        .context("调用 ffmpeg 解码录屏失败")?;
    ensure!(
        decode.status.success(),
        "ffmpeg 解码录屏失败：{}",
        String::from_utf8_lossy(&decode.stderr).trim()
    );
    let frame_bytes = (width as usize) * (height as usize) * 3;
    let available = decode.stdout.len() / frame_bytes;
    let count = pts.len().min(available);
    ensure!(count >= 10, "解码得到的有效视频帧不足");
    Ok((pts[..count].to_vec(), decode.stdout[..count * frame_bytes].to_vec()))
}

fn analyze_fling_clip(
    pts: &[f64],
    raw: &[u8],
    width: usize,
    height: usize,
    kind: &str,
) -> Result<FlingObservation> {
    let frame_bytes = width * height * 3;
    let x0 = width * 3 / 100;
    let x1 = width * 97 / 100;
    let y0 = height * 18 / 100;
    let y1 = height * 84 / 100;
    let roi_pixels = ((x1 - x0) * (y1 - y0)).max(1);
    ensure!(pts.len() >= 4, "甩屏片段 {kind} 帧数不足");

    let final_frame = &raw[(pts.len() - 1) * frame_bytes..pts.len() * frame_bytes];
    let mut cover_mask = Vec::new();
    let mut is_cover = vec![false; width * height];
    for y in y0..y1 {
        let row = y * width * 3;
        for x in x0..x1 {
            let idx = row + x * 3;
            let (r, g, b) = (final_frame[idx], final_frame[idx + 1], final_frame[idx + 2]);
            let chroma = r.max(g).max(b) - r.min(g).min(b);
            if chroma >= 45 {
                cover_mask.push(idx);
            }
            if chroma >= 38 {
                is_cover[y * width + x] = true;
            }
        }
    }
    let cover_area_ratio = cover_mask.len() as f64 / roi_pixels as f64;
    ensure!(
        cover_area_ratio >= 0.10,
        "甩屏片段 {kind} 末帧有效封面占比过低（{:.1}%），可能未正确加载离线封面",
        cover_area_ratio * 100.0
    );

    let pad = 4_usize;
    let mut excluded = vec![false; width * height];
    for y in y0..y1 {
        for x in x0..x1 {
            if is_cover[y * width + x] {
                let ny0 = y.saturating_sub(pad).max(y0);
                let ny1 = (y + pad + 1).min(y1);
                let nx0 = x.saturating_sub(pad).max(x0);
                let nx1 = (x + pad + 1).min(x1);
                for ny in ny0..ny1 {
                    let nrow = ny * width;
                    for nx in nx0..nx1 {
                        excluded[nrow + nx] = true;
                    }
                }
            }
        }
    }

    let mut moved_ratios = Vec::with_capacity(pts.len());
    moved_ratios.push(0.0_f64);
    for pos in 1..pts.len() {
        let prev = &raw[(pos - 1) * frame_bytes..pos * frame_bytes];
        let curr = &raw[pos * frame_bytes..(pos + 1) * frame_bytes];
        let mut text_union = 0_usize;
        let mut text_changed = 0_usize;
        for y in y0..y1 {
            let row = y * width * 3;
            let erow = y * width;
            for x in x0..x1 {
                if excluded[erow + x] {
                    continue;
                }
                let idx = row + x * 3;
                let (pr, pg, pb) = (prev[idx], prev[idx + 1], prev[idx + 2]);
                let (cr, cg, cb) = (curr[idx], curr[idx + 1], curr[idx + 2]);
                let pc = pr.max(pg).max(pb) - pr.min(pg).min(pb);
                let cc = cr.max(cg).max(cb) - cr.min(cg).min(cb);
                let pl = (77_u32 * u32::from(pr) + 150 * u32::from(pg) + 29 * u32::from(pb)) >> 8;
                let cl = (77_u32 * u32::from(cr) + 150 * u32::from(cg) + 29 * u32::from(cb)) >> 8;
                let is_text_prev = pc < 28 && pl >= 95;
                let is_text_curr = cc < 28 && cl >= 95;
                if is_text_prev || is_text_curr {
                    text_union += 1;
                    if pl.abs_diff(cl) >= 20 {
                        text_changed += 1;
                    }
                }
            }
        }
        let ratio = if text_union > 0 {
            text_changed as f64 / text_union as f64
        } else {
            0.0
        };
        moved_ratios.push(ratio);
    }

    let peak_pos = moved_ratios
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.total_cmp(b))
        .map_or(0, |(pos, _)| pos);
    ensure!(
        moved_ratios[peak_pos] >= 0.12,
        "甩屏片段 {kind} 未检测到明显滚动位移（峰值 {:.3}）",
        moved_ratios[peak_pos]
    );

    let mut settle_pos = peak_pos;
    for (pos, &ratio) in moved_ratios.iter().enumerate().skip(peak_pos) {
        if ratio >= 0.04 {
            settle_pos = pos;
        }
    }

    let match_ratio = |pos: usize| {
        let frame = &raw[pos * frame_bytes..(pos + 1) * frame_bytes];
        let mut matched = 0_usize;
        for &idx in &cover_mask {
            let (r, g, b) = (frame[idx], frame[idx + 1], frame[idx + 2]);
            let (fr, fg, fb) = (final_frame[idx], final_frame[idx + 1], final_frame[idx + 2]);
            let chroma = r.max(g).max(b) - r.min(g).min(b);
            let dist = u16::from(r.abs_diff(fr)) + u16::from(g.abs_diff(fg)) + u16::from(b.abs_diff(fb));
            if chroma >= 35 && dist <= 30 {
                matched += 1;
            }
        }
        matched as f64 / cover_mask.len() as f64
    };

    let settle_ready_ratio = match_ratio(settle_pos);
    let mut ready_pos = pts.len() - 1;
    for pos in settle_pos..pts.len() {
        if match_ratio(pos) >= 0.98 {
            ready_pos = pos;
            break;
        }
    }

    let settle_s = pts[settle_pos];
    let ready_s = pts[ready_pos];
    let settle_image_ms = ((ready_s - settle_s).max(0.0) * 1000.0 * 100.0).round() / 100.0;
    Ok(FlingObservation {
        kind: kind.to_owned(),
        frames: pts.len(),
        settle_s: (settle_s * 1000.0).round() / 1000.0,
        ready_s: (ready_s * 1000.0).round() / 1000.0,
        settle_image_ms,
        cover_area_ratio: (cover_area_ratio * 1000.0).round() / 1000.0,
        settle_ready_ratio: (settle_ready_ratio * 1000.0).round() / 1000.0,
    })
}

fn record_single_fling(
    device: &Device,
    pid: u32,
    rec_size: (u32, u32),
    x: u32,
    y1: u32,
    y2: u32,
    kind: &str,
) -> Result<FlingObservation> {
    let (rec_w, rec_h) = rec_size;
    let _ = device.shell_script(&format!("rm -f {REMOTE_VIDEO}"), Duration::from_secs(5));
    let mut recorder = device
        .command()
        .args([
            "shell",
            "screenrecord",
            "--size",
            &format!("{rec_w}x{rec_h}"),
            "--bit-rate",
            "2000000",
            "--time-limit",
            "10",
            REMOTE_VIDEO,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("启动 screenrecord 失败")?;

    let y_mid = (y1 + y2) / 2;
    let probe_result = (|| -> Result<()> {
        process::sleep(0.45)?;
        let script = format!(
            "input swipe {x} {y1} {x} {y2} 45 && input swipe {x} {y1} {x} {y2} 45 && input swipe {x} {y_mid} {x} {y_mid} 80"
        );
        device.shell_script(&script, Duration::from_secs(10))?;
        process::sleep(2.2)?;
        Ok(())
    })();

    let _ = device.shell_script("pkill -2 screenrecord || true", Duration::from_secs(5));
    let wait_deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if recorder.try_wait()?.is_some() {
            break;
        }
        if Instant::now() >= wait_deadline {
            let _ = recorder.kill();
            let _ = recorder.wait();
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    probe_result?;
    guard_foreground(device, pid)?;

    let temp = tempfile::tempdir()?;
    let local_mp4 = temp.path().join("settle.mp4");
    device.pull(REMOTE_VIDEO, &local_mp4)?;
    let _ = device.shell_script(&format!("rm -f {REMOTE_VIDEO}"), Duration::from_secs(5));

    let (pts, raw) = decode_video_frames(&local_mp4, rec_w, rec_h)?;
    analyze_fling_clip(&pts, &raw, rec_w as usize, rec_h as usize, kind)
}

fn run_settle_probe_phase(
    device: &Device,
    width: u32,
    height: u32,
) -> Result<(f64, Vec<FlingObservation>)> {
    device.stop()?;
    device.capture(&["shell", "input", "keyevent", "224"])?;
    device.start(false)?;
    process::sleep(2.2)?;
    let pid = device.pid().context("未能获取停稳出图探测进程 PID")?;
    guard_foreground(device, pid)?;

    let (rec_w, rec_h) = record_dimensions(width, height);
    let x = width / 2;
    let y_bot = height * 82 / 100;
    let y_top = height * 20 / 100;

    let flings = [
        ("fling_down_1", y_bot, y_top),
        ("fling_down_2", y_bot, y_top),
        ("fling_up_1", y_top, y_bot),
    ];
    let mut observations = Vec::with_capacity(flings.len());
    for (kind, y1, y2) in flings {
        observations.push(record_single_fling(device, pid, (rec_w, rec_h), x, y1, y2, kind)?);
    }
    let median_ms =
        median(observations.iter().map(|o| o.settle_image_ms)).context("无法计算停稳出图耗时中位数")?;
    Ok((median_ms, observations))
}

fn round4(v: f64) -> f64 {
    (v * 1e4).round_ties_even() / 1e4
}

fn summarize_rounds(rounds: &[RoundReport]) -> Result<CoreMetrics> {
    let pick = |f: fn(&CoreMetrics) -> f64| median(rounds.iter().map(|r| f(&r.metrics)));
    Ok(CoreMetrics {
        cpu_percent: round4(pick(|m| m.cpu_percent).context("缺少 CPU 样本")?),
        frame_p95_ms: round4(pick(|m| m.frame_p95_ms).context("缺少帧耗时样本")?),
        jank_percent: round4(pick(|m| m.jank_percent).context("缺少卡顿率样本")?),
        settle_image_ms: round4(pick(|m| m.settle_image_ms).context("缺少停稳出图样本")?),
        peak_memory_mb: round4(pick(|m| m.peak_memory_mb).context("缺少内存样本")?),
    })
}

pub(super) fn run(options: Options) -> Result<()> {
    let device = Device::new(&options.target)?;
    let info = Info::read(&device)?;
    let hz = device.tick_hz().context("无法读取设备 CLK_TCK")?;
    let (width, height) = parse_wm_size(&device.capture(&["shell", "wm", "size"])?)?;
    let refresh_hz = device.refresh()["hz"].as_f64().map(|hz| (hz * 10.0).round() / 10.0);
    let profile = match options.profile {
        Some(custom) => custom,
        None => {
            let target = match info.label.as_str() {
                "GiliGiliPhone" => "avd-phone",
                "GiliGiliTablet" => "avd-tablet",
                "GiliGiliTV" => "avd-tv",
                _ => "ace3",
            };
            format!("android-{target}-home-scroll")
        }
    };
    let version = options
        .version_label
        .or(info.version.clone())
        .unwrap_or_else(app_version);
    let cards = usize::from(options.cards);
    let images_tar = ensure_images_tar(cards)?;
    let temp = tempfile::tempdir()?;
    let db_path = temp.path().join("page-snapshots.sqlite");
    write_snapshot_db(&db_path, cards, now_epoch_ns())?;

    let guard = AppStateGuard::seed(&device, &db_path, &images_tar)?;
    let mut rounds = Vec::with_capacity(options.runs as usize);
    for round_idx in 1..=options.runs {
        if round_idx > 1 {
            process::sleep(options.cooldown)?;
        }
        cool_down(&device, options.max_thermal, options.thermal_wait)?;
        write_snapshot_db(&db_path, cards, now_epoch_ns())?;
        guard.refresh_snapshot(&db_path)?;

        eprintln!("home-scroll · {round_idx}/{} · 滚动与渲染采样…", options.runs);
        let scroll = run_scroll_metrics_phase(&device, hz, refresh_hz, width, height)?;

        eprintln!("home-scroll · {round_idx}/{} · 甩屏停稳出图采样…", options.runs);
        let (settle_image_ms, flings) = run_settle_probe_phase(&device, width, height)?;

        rounds.push(RoundReport {
            round: round_idx,
            metrics: CoreMetrics {
                cpu_percent: round4(scroll.cpu_percent),
                frame_p95_ms: round4(scroll.frame_p95_ms),
                jank_percent: round4(scroll.jank_percent),
                settle_image_ms: round4(settle_image_ms),
                peak_memory_mb: round4(scroll.peak_memory_mb),
            },
            observed_frames: scroll.observed_frames,
            classified_frames: scroll.classified_frames,
            missed_frames: scroll.missed_frames,
            disjoint_ring_windows: scroll.disjoint_ring_windows,
            scroll_duration_s: round4(scroll.scroll_duration_s),
            memory_samples: scroll.memory_samples,
            flings,
        });
    }
    drop(guard);

    let summary = summarize_rounds(&rounds)?;
    let report = HomeScrollReport {
        schema: 1,
        scene: "home-scroll".into(),
        fixture: format!("{FIXTURE_VERSION}-n{}", options.cards),
        version,
        commit: git_commit().unwrap_or_else(|_| "unknown".into()),
        time: Local::now().format("%Y-%m-%d-%H%M%S").to_string(),
        profile: profile.clone(),
        conditions: json!({
            "target": info.label,
            "sdk": info.sdk,
            "cpu_count": info.cores,
            "resolution": format!("{width}x{height}"),
            "refresh_hz": refresh_hz,
            "cards": options.cards,
            "offline_cache": true,
            "memory_metric": "peak_pss_mb",
            "thermal_gate": options.max_thermal
        }),
        summary,
        rounds,
    };

    let out_path = options
        .out
        .unwrap_or_else(|| PathBuf::from(format!("outputs/perf/latest/{profile}.json")));
    if out_path == Path::new("-") {
        serde_json::to_writer_pretty(std::io::stdout().lock(), &report)?;
        println!();
    } else {
        let parent = out_path.parent().context("缺少报告输出目录")?;
        fs::create_dir_all(parent)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(&mut tmp, &report)?;
        tmp.write_all(b"\n")?;
        tmp.persist(&out_path)?;
        print_home_scroll_summary(&report);
        println!("\n已保存报告：{}", out_path.display());
    }

    if let Some(baseline_path) = options.baseline {
        let baseline = read_home_scroll_report(&baseline_path)?;
        println!();
        print!("{}", render_home_scroll_comparison(&baseline, &report));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nsh_cache_entry_matches_disk_cache_format_and_crc() {
        let url = "https://i0.hdslb.com/bfs/archive/offline-home-bench-000.jpg@640w_360h_1c.webp";
        let body = b"fake-jpeg-bytes";
        let entry = encode_nsh_cache_entry(url, body, NSH_FRESH_UNTIL);
        assert_eq!(&entry[..8], NSH_CACHE_MAGIC);
        let header_len = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let header = &entry[12..12 + header_len];
        let header_str = std::str::from_utf8(header).unwrap();
        assert!(header_str.contains(&format!("url\t{url}\n")));
        assert!(header_str.contains(&format!("fresh\t{NSH_FRESH_UNTIL}\n")));
        assert!(header_str.contains("strict\t0\n"));
        let fixed_start = 12 + header_len;
        let body_len = u64::from_le_bytes(entry[fixed_start..fixed_start + 8].try_into().unwrap());
        let crc = u32::from_le_bytes(entry[fixed_start + 8..fixed_start + 12].try_into().unwrap());
        assert_eq!(body_len, body.len() as u64);
        assert_eq!(&entry[fixed_start + 12..], body);
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(header);
        hasher.update(body);
        assert_eq!(hasher.finalize(), crc);
        assert_eq!(cache_filename(url).len(), 32);
    }

    #[test]
    fn snapshot_db_writes_valid_schema_and_fingerprint() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("page-snapshots.sqlite");
        write_snapshot_db(&db, 60, 1_766_000_000_000_000_000)?;
        let conn = Connection::open(&db)?;
        let (schema, fp, payload): (u32, Vec<u8>, Vec<u8>) = conn.query_row(
            "SELECT schema_version, fingerprint, payload FROM page_snapshots WHERE scope='public' AND cache_key='giligili-home-web-recommended'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        assert_eq!(schema, 3);
        assert_eq!(fp, Sha256::digest(&payload).as_slice());
        let parsed: serde_json::Value = serde_json::from_slice(&payload)?;
        assert_eq!(parsed["page"]["items"].as_array().unwrap().len(), 60);
        assert!(parsed["page"]["next"].is_null());
        Ok(())
    }

    #[test]
    fn settle_analyzer_separates_scroll_motion_from_cover_appearance() -> Result<()> {
        let (w, h) = (80, 120);
        let frame_bytes = w * h * 3;
        let make_frame = |text_y: usize, cover_alpha: f32| {
            let mut buf = vec![16_u8; frame_bytes];
            for y in (h * 20 / 100)..(h * 55 / 100) {
                for x in (w * 10 / 100)..(w * 90 / 100) {
                    let idx = (y * w + x) * 3;
                    let r = (24.0 + cover_alpha * 200.0) as u8;
                    let g = (26.0 + cover_alpha * 90.0) as u8;
                    let b = (30.0 + cover_alpha * 20.0) as u8;
                    buf[idx] = r;
                    buf[idx + 1] = g;
                    buf[idx + 2] = b;
                }
            }
            for y in text_y..(text_y + 4).min(h) {
                for x in (w * 10 / 100)..(w * 80 / 100) {
                    let idx = (y * w + x) * 3;
                    buf[idx] = 230;
                    buf[idx + 1] = 230;
                    buf[idx + 2] = 230;
                }
            }
            buf
        };
        let pts = vec![0.0, 0.10, 0.20, 0.30, 0.45, 0.60, 0.90];
        let mut raw = Vec::new();
        raw.extend(make_frame(72, 0.0));
        raw.extend(make_frame(80, 0.0));
        raw.extend(make_frame(88, 0.0));
        raw.extend(make_frame(88, 0.0));
        raw.extend(make_frame(88, 0.5));
        raw.extend(make_frame(88, 0.95));
        raw.extend(make_frame(88, 1.0));
        let obs = analyze_fling_clip(&pts, &raw, w, h, "fling_down_1")?;
        assert!((obs.settle_s - 0.20).abs() < 1e-6);
        assert!((obs.ready_s - 0.60).abs() < 1e-6);
        assert!((obs.settle_image_ms - 400.0).abs() < 1e-3);
        Ok(())
    }
}
