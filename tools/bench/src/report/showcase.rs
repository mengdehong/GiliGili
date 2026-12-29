use super::render;
use crate::core::{TargetName, Video, metrics::median};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{fmt::Write, fs, path::Path};

pub const DESKTOP_CLIENTS: [(TargetName, &str, &str); 4] = [
    (TargetName::Giligili, "GiliGili", "#5AB8FF"),
    (TargetName::Bilibili, "哔哩哔哩官方", "#FB5D8D"),
    (TargetName::Piliplus, "PiliPlus", "#5AB77E"),
    (TargetName::Chrome, "Chrome 网页端", "#EA4335"),
];

pub const ANDROID_CLIENTS: [(TargetName, &str, &str); 2] = [
    (TargetName::Giligili, "GiliGili", "#5AB8FF"),
    (TargetName::Bilibili, "哔哩哔哩官方", "#FB5D8D"),
];

#[cfg(target_os = "macos")]
pub const CLIENTS: [(TargetName, &str, &str); 4] = DESKTOP_CLIENTS;

pub const HOME_SETTLE_SECS: u64 = 15;
pub const HOME_SAMPLE_SECS: u64 = 30;
pub const PLAY_SETTLE_SECS: u64 = 5;
pub const PLAY_SAMPLE_SECS: u64 = 15;

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlaybackTiming {
    pub warmup: u64,
    pub seconds: u64,
}

#[derive(Serialize, Deserialize)]
pub struct Benchmark {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_size: Option<[u32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_metric: Option<String>,
    pub environment: String,
    pub date: String,
    pub daily: String,
    pub four_k: String,
    pub codec: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chrome_extensions: Option<u32>,
    pub seconds: u64,
    pub clients: Vec<Client>,
}

#[derive(Serialize, Deserialize)]
pub struct Client {
    pub name: TargetName,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_id: Option<String>,
    pub package_mb: Option<f64>,
    pub cold_s: Vec<f64>,
    #[serde(default)]
    pub tab_s: Vec<f64>,
    pub home: Vec<Usage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playback_timing: Option<PlaybackTiming>,
    #[serde(default)]
    pub danmaku_off_verified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub danmaku: Option<DanmakuComparison>,
    pub daily: Vec<Usage>,
    pub four_k: Vec<Usage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scroll: Option<Vec<ScrollUsage>>,
}

#[derive(Serialize, Deserialize)]
pub struct DanmakuComparison {
    pub(super) video: String,
    pub(super) start_s: u64,
    pub(super) seconds: u64,
    pub(super) conditions: String,
    pub(super) counts: Vec<usize>,
    pub(super) off: Vec<Usage>,
    pub(super) on: Vec<Usage>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Usage {
    pub cpu: f64,
    pub memory_mb: f64,
}

impl std::fmt::Display for Usage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:.2} MB    CPU {:.2}%", self.memory_mb, self.cpu)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ScrollUsage {
    pub cpu: f64,
    pub memory_mb: f64,
    pub frame_p95_ms: f64,
    pub jank_percent: f64,
}

impl std::fmt::Display for ScrollUsage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "P95 {:.2} ms    卡顿 {:.2}%    {:.2} MB    CPU {:.2}%",
            self.frame_p95_ms, self.jank_percent, self.memory_mb, self.cpu
        )
    }
}

impl Client {
    fn validate(&self, rounds: usize) -> Result<()> {
        if let Some(timing) = self.playback_timing {
            ensure!(timing.seconds > 0, "播放采样时长应大于零");
        }
        let web = self.name == TargetName::Chrome;
        ensure!(!web || self.package_mb.is_none(), "网页端不应包含安装包体积");
        ensure!(self.tab_s.len() == if web { rounds } else { 0 }, "新标签页轮数有误");
        ensure!(self.cold_s.len() == rounds, "冷启动轮数有误");
        let mut groups = vec![&self.home, &self.daily, &self.four_k];
        if let Some(dm) = &self.danmaku {
            Video::from_bvid(&dm.video)?;
            ensure!(
                self.name == TargetName::Giligili
                    && dm.seconds > 0
                    && dm.start_s.checked_add(dm.seconds).is_some()
                    && dm.counts.len() == rounds
                    && !dm.counts.contains(&0),
                "弹幕对照数据有误"
            );
            groups.extend([&dm.off, &dm.on]);
        }
        for samples in groups {
            ensure!(samples.len() == rounds, "资源采样轮数有误");
            ensure!(
                samples.iter().all(|s| s.cpu.is_finite()
                    && s.cpu >= 0.
                    && s.memory_mb.is_finite()
                    && s.memory_mb > 0.),
                "资源采样值有误"
            );
        }
        if let Some(scroll) = &self.scroll {
            ensure!(scroll.len() == rounds, "首页滑动采样轮数有误");
            ensure!(
                scroll.iter().all(|s| s.cpu.is_finite()
                    && s.cpu >= 0.
                    && s.memory_mb.is_finite()
                    && s.memory_mb > 0.
                    && s.frame_p95_ms.is_finite()
                    && s.frame_p95_ms >= 0.
                    && s.jank_percent.is_finite()
                    && (0.0..=100.0).contains(&s.jank_percent)),
                "首页滑动采样值有误"
            );
        }
        ensure!(
            self.cold_s
                .iter()
                .chain(&self.tab_s)
                .chain(&self.package_mb)
                .all(|n| n.is_finite() && *n > 0.),
            "启动时间或安装包体积有误"
        );
        Ok(())
    }
}

impl Benchmark {
    #[cfg(any(target_os = "macos", test))]
    pub fn published() -> Result<Self> {
        Ok(serde_json::from_str(include_str!("../../benchmark.json"))?)
    }

    pub fn read(path: &Path) -> Result<Self> {
        let bytes = fs::read(path).with_context(|| format!("读取 {}", path.display()))?;
        serde_json::from_slice(&bytes).with_context(|| format!("解析 {}", path.display()))
    }

    pub fn is_android(&self) -> bool {
        self.platform.as_deref() == Some("android")
    }

    pub fn validate_giligili(&self) -> Result<&Client> {
        Video::from_bvid(&self.daily)?;
        Video::from_bvid(&self.four_k)?;
        ensure!(
            !self.codec.trim().is_empty() && !self.environment.trim().is_empty(),
            "缺少编码或环境信息"
        );
        ensure!(self.seconds > 0, "采样时长应大于零");
        let client = self
            .clients
            .iter()
            .find(|c| c.name == TargetName::Giligili)
            .context("缺少 giligili 测试数据")?;
        let runs = client.cold_s.len();
        ensure!(runs > 0, "缺少采样轮次");
        client.validate(runs).context("giligili 数据无效")?;
        Ok(client)
    }

    pub fn reuse_comparisons(&mut self, baseline: Self, runs: usize) -> Result<()> {
        if self.is_android() {
            ensure!(baseline.is_android(), "基线数据不是 Android 对比报告");
            baseline.validate_android().context("Android 基准数据不完整")?;
        } else {
            baseline.validate().context("基准数据不完整")?;
        }
        ensure!(
            self.daily == baseline.daily
                && self.four_k == baseline.four_k
                && self.codec == baseline.codec
                && self.seconds == baseline.seconds
                && runs == baseline.clients[0].cold_s.len(),
            "片源、编码、采样时长或轮数与基准不一致，请指定匹配的 --baseline 或重新测全部客户端"
        );
        ensure!(
            baseline.environment == self.environment
                || baseline.environment.starts_with(&format!("{} · ", self.environment)),
            "测试环境与基准不一致，请指定匹配的 --baseline 或重新测全部客户端"
        );
        let start = baseline.date.split(" 至 ").next().unwrap_or_default();
        if start != self.date {
            self.date = format!("{start} 至 {}", self.date);
        }
        if !self.is_android() {
            self.chrome_extensions = baseline.chrome_extensions;
        }
        self.clients
            .extend(baseline.clients.into_iter().filter(|c| c.name != TargetName::Giligili));
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        if self.is_android() {
            return self.validate_android();
        }
        Video::from_bvid(&self.daily)?;
        Video::from_bvid(&self.four_k)?;
        ensure!(
            !self.codec.trim().is_empty() && !self.environment.trim().is_empty(),
            "缺少编码或环境信息"
        );
        ensure!(self.seconds > 0, "采样时长应大于零");
        let runs = self.clients.first().context("缺少测试数据")?.cold_s.len();
        ensure!(
            runs > 0 && self.clients.len() == DESKTOP_CLIENTS.len(),
            "需要四端的完整测试数据"
        );
        for (target, _, _) in DESKTOP_CLIENTS {
            let client = self
                .clients
                .iter()
                .find(|c| c.name == target)
                .with_context(|| format!("缺少 {target}"))?;
            client.validate(runs).with_context(|| format!("{target} 数据无效"))?;
        }
        Ok(())
    }

    pub fn validate_android(&self) -> Result<()> {
        ensure!(self.is_android(), "需要 Android 平台对比数据");
        Video::from_bvid(&self.daily)?;
        Video::from_bvid(&self.four_k)?;
        ensure!(
            !self.codec.trim().is_empty() && !self.environment.trim().is_empty(),
            "缺少编码或环境信息"
        );
        ensure!(self.seconds > 0, "采样时长应大于零");
        let runs = self.clients.first().context("缺少测试数据")?.cold_s.len();
        ensure!(
            runs > 0 && self.clients.len() == ANDROID_CLIENTS.len(),
            "需要 GiliGili 与哔哩哔哩官方两端的完整测试数据"
        );
        let has_scroll = self.clients.iter().any(|c| c.scroll.is_some());
        for (target, _, _) in ANDROID_CLIENTS {
            let client = self
                .clients
                .iter()
                .find(|c| c.name == target)
                .with_context(|| format!("缺少 {target}"))?;
            client.validate(runs).with_context(|| format!("{target} 数据无效"))?;
            ensure!(
                !has_scroll || client.scroll.is_some(),
                "{target} 缺少首页滑动数据，两端滑动场景需保持一致"
            );
        }
        Ok(())
    }

    pub fn write(&self, out: &Path) -> Result<()> {
        self.validate()?;
        fs::create_dir_all(out)?;
        let temp = tempfile::tempdir_in(out)?;
        let (markdown, html, height) = if self.is_android() {
            render::android_report(self)?
        } else {
            let (md, html) = render::desktop_report(self)?;
            let height = if html.contains("<main class='danmaku'>") {
                1138
            } else {
                970
            };
            (md, html, height)
        };
        let png = Path::new("screenshot/benchmark.png");
        fs::create_dir_all(out.join("screenshot"))?;
        render::screenshot(temp.path(), &html, height)?;
        fs::write(temp.path().join("BENCHMARK.md"), markdown)?;
        fs::rename(temp.path().join("benchmark.png"), out.join(png))?;
        fs::rename(temp.path().join("BENCHMARK.md"), out.join("BENCHMARK.md"))?;
        println!("{}\n{}", out.join("BENCHMARK.md").display(), out.join(png).display());
        Ok(())
    }
}

pub fn export(input: &Path, out: &Path) -> Result<()> {
    Benchmark::read(input)?.write(out)
}

struct Summary<'a> {
    client: &'a Client,
    home: Usage,
    daily: Usage,
    four_k: Usage,
    cold: f64,
    scroll: Option<ScrollUsage>,
}

fn summarize(client: &Client) -> Result<Summary<'_>> {
    let scroll = client
        .scroll
        .as_deref()
        .map(|rounds| -> Result<ScrollUsage> {
            Ok(ScrollUsage {
                cpu: median(rounds.iter().map(|s| s.cpu)).context("缺少首页滑动 CPU 采样")?,
                memory_mb: median(rounds.iter().map(|s| s.memory_mb)).context("缺少首页滑动内存采样")?,
                frame_p95_ms: median(rounds.iter().map(|s| s.frame_p95_ms))
                    .context("缺少首页滑动帧耗时采样")?,
                jank_percent: median(rounds.iter().map(|s| s.jank_percent))
                    .context("缺少首页滑动卡顿率采样")?,
            })
        })
        .transpose()?;
    Ok(Summary {
        client,
        home: Usage {
            cpu: median(client.home.iter().map(|s| s.cpu)).context("缺少首页 CPU 采样")?,
            memory_mb: median(client.home.iter().map(|s| s.memory_mb)).context("缺少首页内存采样")?,
        },
        daily: Usage {
            cpu: median(client.daily.iter().map(|s| s.cpu)).context("缺少 1080p CPU 采样")?,
            memory_mb: median(client.daily.iter().map(|s| s.memory_mb))
                .context("缺少 1080p 内存采样")?,
        },
        four_k: Usage {
            cpu: median(client.four_k.iter().map(|s| s.cpu)).context("缺少 4K CPU 采样")?,
            memory_mb: median(client.four_k.iter().map(|s| s.memory_mb)).context("缺少 4K 内存采样")?,
        },
        cold: median(client.cold_s.iter().copied()).context("缺少冷启动采样")?,
        scroll,
    })
}

fn escape(s: &str) -> String {
    s.replace('|', "&#124;").replace(['\n', '\r'], " ")
}

fn rounds_label(runs: usize) -> String {
    match runs {
        1 => "单轮实测".into(),
        3 => "各项取三轮中位数".into(),
        _ => format!("各项取 {runs} 轮中位数"),
    }
}

fn memory_note(metric: Option<&str>) -> &'static str {
    match metric {
        Some("android_tree_pss_mb") => "内存统计应用全部进程 TOTAL PSS（十进制 MB）",
        Some("pss_mb") => "内存统计进程树 PSS（smaps_rollup，无法读取时回退 VmRSS，十进制 MB）",
        Some("rss_mb") => "内存统计进程树 VmRSS（十进制 MB）",
        _ => "内存统计进程树的物理占用（十进制 MB）",
    }
}

fn format_change(base: f64, now: f64, pp: bool, precision: usize) -> String {
    let delta = now - base;
    let eps = if precision == 3 { 0.0005 } else { 0.005 };
    let clean = |v: f64| if v.abs() < eps { 0.0 } else { v };
    let d = clean(delta);
    if pp && base < 1.0 {
        format!("{d:+.2} pp")
    } else if base == 0.0 {
        format!("{d:+.precision$}")
    } else {
        let pct = delta / base * 100.0;
        let pct = if pct.abs() < 0.05 { 0.0 } else { pct };
        format!("{d:+.precision$} ({pct:+.1}%)")
    }
}

fn playback_timing(data: &Benchmark, client: &Client) -> PlaybackTiming {
    client
        .playback_timing
        .unwrap_or(PlaybackTiming { warmup: HOME_SETTLE_SECS, seconds: data.seconds })
}

#[cfg(target_os = "linux")]
pub fn render_single_markdown(data: &Benchmark) -> Result<String> {
    let client = data.validate_giligili()?;
    let summary = summarize(client)?;
    let runs = client.cold_s.len();
    let timing = playback_timing(data, client);
    let mut md = format!(
        "# Benchmark\n\n{} · {} · GiliGili {} · {}\n\n## 测试结果\n\n| 指标 | GiliGili |\n|:--|--:|\n| 版本 | {} |\n",
        escape(&data.date),
        escape(&data.environment),
        escape(&client.version),
        rounds_label(runs),
        escape(&client.version),
    );
    writeln!(md, "| 1080p 在线播放 · CPU（%） | {:.2} |", summary.daily.cpu)?;
    writeln!(md, "| 1080p 在线播放 · 内存（MB） | {:.2} |", summary.daily.memory_mb)?;
    writeln!(md, "| 4K 在线播放 · CPU（%） | {:.2} |", summary.four_k.cpu)?;
    writeln!(md, "| 4K 在线播放 · 内存（MB） | {:.2} |", summary.four_k.memory_mb)?;
    writeln!(md, "| 首页静置 · CPU（%） | {:.2} |", summary.home.cpu)?;
    writeln!(md, "| 首页静置 · 内存（MB） | {:.2} |", summary.home.memory_mb)?;
    writeln!(md, "| 启动耗时（s） | {:.3} |", summary.cold)?;
    if let Some(pkg) = client.package_mb {
        writeln!(md, "| 安装包（MB） | {pkg:.2} |")?;
    }
    let danmaku = if client.danmaku_off_verified {
        "关闭弹幕。"
    } else {
        ""
    };
    let window = data
        .window_size
        .map(|[w, h]| format!("窗口尺寸 {w}×{h}。"))
        .unwrap_or_default();
    writeln!(
        md,
        "\n## 测试条件\n\n- 1080p 播放 {}，4K 播放 {}。统一使用 {}编码。{danmaku}{window}\n- 首页每轮预热 {HOME_SETTLE_SECS} 秒，采样 {} 秒。播放每轮预热 {} 秒，采样 {} 秒。CPU 以单核满载为 100%，{}。",
        data.daily,
        data.four_k,
        escape(&data.codec),
        data.seconds,
        timing.warmup,
        timing.seconds,
        memory_note(data.memory_metric.as_deref()),
    )?;
    Ok(md)
}

pub fn render_comparison(
    baseline: &Benchmark,
    candidate: &Benchmark,
    allow_env_diff: bool,
) -> Result<String> {
    let base_client = baseline.validate_giligili().context("基线数据无效")?;
    let cand_client = candidate.validate_giligili().context("候选数据无效")?;
    let base_timing = playback_timing(baseline, base_client);
    let cand_timing = playback_timing(candidate, cand_client);
    ensure!(
        baseline.daily == candidate.daily && baseline.four_k == candidate.four_k,
        "片源不一致：基线（{}, {}）与候选（{}, {}）不可直接对比",
        baseline.daily,
        baseline.four_k,
        candidate.daily,
        candidate.four_k
    );
    ensure!(
        baseline.codec == candidate.codec,
        "视频编码不一致：基线 {} vs 候选 {}",
        baseline.codec,
        candidate.codec
    );
    ensure!(
        baseline.seconds == candidate.seconds && base_timing == cand_timing,
        "采样时长或预热时间不一致：基线（首页 {}s, 播放 {}/{}s）vs 候选（首页 {}s, 播放 {}/{}s）",
        baseline.seconds,
        base_timing.warmup,
        base_timing.seconds,
        candidate.seconds,
        cand_timing.warmup,
        cand_timing.seconds
    );
    ensure!(
        base_client.danmaku_off_verified == cand_client.danmaku_off_verified,
        "弹幕关闭状态校验不一致"
    );
    ensure!(
        base_client.cold_s.len() == cand_client.cold_s.len(),
        "采样轮数不一致：基线 {} 轮 vs 候选 {} 轮",
        base_client.cold_s.len(),
        cand_client.cold_s.len()
    );
    if !allow_env_diff {
        ensure!(
            baseline.window_size == candidate.window_size,
            "窗口尺寸不一致：{:?} vs {:?}",
            baseline.window_size,
            candidate.window_size
        );
        ensure!(
            baseline.environment == candidate.environment
                && baseline.memory_metric == candidate.memory_metric,
            "测试环境或内存口径不一致：基线（{}, {:?}）vs 候选（{}, {:?}）；如需跨环境参考请传 --allow-env-diff",
            baseline.environment,
            baseline.memory_metric,
            candidate.environment,
            candidate.memory_metric
        );
    }

    let base = summarize(base_client)?;
    let cand = summarize(cand_client)?;
    let runs = base_client.cold_s.len();

    let base_label = escape(&base_client.version);
    let cand_label = escape(&cand_client.version);
    let date = if baseline.date == candidate.date {
        escape(&candidate.date)
    } else {
        format!("{} / {}", escape(&baseline.date), escape(&candidate.date))
    };

    let mut md = format!(
        "# 跨版本性能对比\n\n{date} · {} · {}\n\n| 指标 | {base_label} | {cand_label} | 变化幅度 |\n|:--|--:|--:|--:|\n",
        escape(&candidate.environment),
        rounds_label(runs),
    );

    let rows: [(&str, f64, f64, bool, usize); 7] = [
        ("1080p 在线播放 · CPU（%）", base.daily.cpu, cand.daily.cpu, true, 2),
        (
            "1080p 在线播放 · 内存（MB）",
            base.daily.memory_mb,
            cand.daily.memory_mb,
            false,
            2,
        ),
        ("4K 在线播放 · CPU（%）", base.four_k.cpu, cand.four_k.cpu, true, 2),
        (
            "4K 在线播放 · 内存（MB）",
            base.four_k.memory_mb,
            cand.four_k.memory_mb,
            false,
            2,
        ),
        ("首页静置 · CPU（%）", base.home.cpu, cand.home.cpu, true, 2),
        ("首页静置 · 内存（MB）", base.home.memory_mb, cand.home.memory_mb, false, 2),
        ("启动耗时（s）", base.cold, cand.cold, false, 3),
    ];
    for (label, b, c, pp, precision) in rows {
        let change = format_change(b, c, pp, precision);
        writeln!(md, "| {label} | {b:.precision$} | {c:.precision$} | {change} |")?;
    }
    if base.client.package_mb.is_some() || cand.client.package_mb.is_some() {
        let b_str = base.client.package_mb.map_or_else(|| "—".into(), |v| format!("{v:.2}"));
        let c_str = cand.client.package_mb.map_or_else(|| "—".into(), |v| format!("{v:.2}"));
        let change = match (base.client.package_mb, cand.client.package_mb) {
            (Some(b), Some(c)) => format_change(b, c, false, 2),
            _ => "—".into(),
        };
        writeln!(md, "| 安装包（MB） | {b_str} | {c_str} | {change} |")?;
    }
    if let (Some(bs), Some(cs)) = (base.scroll, cand.scroll) {
        let scroll_rows: [(&str, f64, f64, bool); 4] = [
            ("首页滑动 · 帧耗时 P95（ms）", bs.frame_p95_ms, cs.frame_p95_ms, false),
            ("首页滑动 · 卡顿率（%）", bs.jank_percent, cs.jank_percent, true),
            ("首页滑动 · CPU（%）", bs.cpu, cs.cpu, true),
            ("首页滑动 · 内存（MB）", bs.memory_mb, cs.memory_mb, false),
        ];
        for (label, b, c, pp) in scroll_rows {
            let change = if label.contains("卡顿率") {
                let d = c - b;
                let clean = if d.abs() < 0.005 { 0.0 } else { d };
                format!("{clean:+.2} pp")
            } else {
                format_change(b, c, pp, 2)
            };
            writeln!(md, "| {label} | {b:.2} | {c:.2} | {change} |")?;
        }
    }

    let danmaku = if base_client.danmaku_off_verified {
        "均关闭弹幕。"
    } else {
        ""
    };
    let window = candidate
        .window_size
        .map(|[w, h]| {
            if candidate.is_android() {
                format!("屏幕分辨率 {w}×{h}。")
            } else {
                format!("窗口尺寸 {w}×{h}。")
            }
        })
        .unwrap_or_default();
    writeln!(
        md,
        "\n## 测试条件\n\n- 1080p 播放 {}，4K 播放 {}。统一使用 {}编码。{danmaku}{window}\n- 首页每轮预热 {HOME_SETTLE_SECS} 秒，采样 {} 秒。播放每轮预热 {} 秒，采样 {} 秒。CPU 以单核满载为 100%，{}。",
        candidate.daily,
        candidate.four_k,
        escape(&candidate.codec),
        candidate.seconds,
        cand_timing.warmup,
        cand_timing.seconds,
        memory_note(candidate.memory_metric.as_deref()),
    )?;
    if allow_env_diff && baseline.environment != candidate.environment {
        writeln!(
            md,
            "- 基线环境：{}；候选环境：{}。",
            escape(&baseline.environment),
            escape(&candidate.environment)
        )?;
    }
    Ok(md)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_benchmark(version: &str, cpu_scale: f64, mem_scale: f64, cold: f64) -> Benchmark {
        let usage = |cpu, memory_mb| Usage {
            cpu: cpu * cpu_scale,
            memory_mb: memory_mb * mem_scale,
        };
        Benchmark {
            platform: Some("linux".into()),
            commit: Some("abc1234".into()),
            window_size: Some([1280, 800]),
            memory_metric: Some("pss_mb".into()),
            environment: "Intel i7-14700 · 64 GB · Arch Linux · Wayland".into(),
            date: "2026-12-27".into(),
            daily: "BV1GJ411x7h7".into(),
            four_k: "BV1R1e4zKEh1".into(),
            codec: "H.264（AVC）".into(),
            chrome_extensions: None,
            seconds: 30,
            clients: vec![Client {
                name: TargetName::Giligili,
                version: version.into(),
                package_id: None,
                package_mb: Some(40.0 * mem_scale),
                cold_s: vec![cold - 0.01, cold, cold + 0.02],
                tab_s: Vec::new(),
                home: vec![usage(0.0, 120.0); 3],
                playback_timing: Some(PlaybackTiming {
                    warmup: PLAY_SETTLE_SECS,
                    seconds: PLAY_SAMPLE_SECS,
                }),
                danmaku_off_verified: true,
                danmaku: None,
                daily: vec![usage(20.0, 240.0); 3],
                four_k: vec![usage(40.0, 300.0); 3],
                scroll: None,
            }],
        }
    }

    fn sample_android_benchmark(with_scroll: bool) -> Benchmark {
        let make_scroll = |p95, jank, cpu, mem| {
            with_scroll.then(|| {
                vec![
                    ScrollUsage {
                        cpu,
                        memory_mb: mem,
                        frame_p95_ms: p95,
                        jank_percent: jank,
                    };
                    3
                ]
            })
        };
        Benchmark {
            platform: Some("android".into()),
            commit: Some("abc1234".into()),
            window_size: Some([1264, 2780]),
            memory_metric: Some("android_tree_pss_mb".into()),
            environment: "OnePlus PJE110 (SM8550) · 16 GB · Android 17 · 60 Hz".into(),
            date: "2026-12-28".into(),
            daily: "BV1GJ411x7h7".into(),
            four_k: "BV1R1e4zKEh1".into(),
            codec: "H.264（AVC）".into(),
            chrome_extensions: None,
            seconds: 30,
            clients: vec![
                Client {
                    name: TargetName::Giligili,
                    version: "0.2.0".into(),
                    package_id: Some("io.github.giligili".into()),
                    package_mb: Some(24.11),
                    cold_s: vec![0.320, 0.345, 0.332],
                    tab_s: Vec::new(),
                    home: vec![Usage { cpu: 0.40, memory_mb: 162.50 }; 3],
                    playback_timing: Some(PlaybackTiming {
                        warmup: PLAY_SETTLE_SECS,
                        seconds: PLAY_SAMPLE_SECS,
                    }),
                    danmaku_off_verified: true,
                    danmaku: None,
                    daily: vec![Usage { cpu: 14.20, memory_mb: 245.80 }; 3],
                    four_k: vec![Usage { cpu: 28.60, memory_mb: 312.40 }; 3],
                    scroll: make_scroll(6.40, 0.20, 44.50, 228.30),
                },
                Client {
                    name: TargetName::Bilibili,
                    version: "9.25.0".into(),
                    package_id: Some("tv.danmaku.bili".into()),
                    package_mb: Some(251.92),
                    cold_s: vec![1.280, 1.350, 1.310],
                    tab_s: Vec::new(),
                    home: vec![Usage { cpu: 5.80, memory_mb: 685.40 }; 3],
                    playback_timing: Some(PlaybackTiming {
                        warmup: PLAY_SETTLE_SECS,
                        seconds: PLAY_SAMPLE_SECS,
                    }),
                    danmaku_off_verified: true,
                    danmaku: None,
                    daily: vec![Usage { cpu: 41.50, memory_mb: 892.30 }; 3],
                    four_k: vec![Usage { cpu: 64.80, memory_mb: 1124.60 }; 3],
                    scroll: make_scroll(16.80, 4.60, 78.20, 946.50),
                },
            ],
        }
    }

    #[test]
    fn compares_matching_versions_and_uses_pp_for_sub_one_percent_cpu() -> Result<()> {
        let base = sample_benchmark("v0.1.24", 1.0, 1.0, 0.250);
        let mut cand = sample_benchmark("v0.1.25-preview.3", 0.5, 0.9, 0.200);
        cand.clients[0].home[0].cpu = 0.2;
        cand.clients[0].home[1].cpu = 0.2;
        cand.clients[0].home[2].cpu = 0.2;

        let md = render_comparison(&base, &cand, false)?;
        assert!(md.contains("| 指标 | v0.1.24 | v0.1.25-preview.3 | 变化幅度 |"));
        assert!(md.contains("| 1080p 在线播放 · CPU（%） | 20.00 | 10.00 | -10.00 (-50.0%) |"));
        assert!(md.contains("| 1080p 在线播放 · 内存（MB） | 240.00 | 216.00 | -24.00 (-10.0%) |"));
        assert!(md.contains("| 首页静置 · CPU（%） | 0.00 | 0.20 | +0.20 pp |"));
        assert!(md.contains("| 启动耗时（s） | 0.250 | 0.200 | -0.050 (-20.0%) |"));
        assert!(md.contains("| 安装包（MB） | 40.00 | 36.00 | -4.00 (-10.0%) |"));
        let macos = Benchmark::published()?;
        let linux = sample_benchmark("v0.1.25-preview.3", 1.0, 1.0, 0.200);
        let published = render_comparison(&macos, &linux, true)?;
        assert!(published.contains("| 指标 | 0.1.24 | v0.1.25-preview.3 | 变化幅度 |"));
        assert!(published.contains("| 1080p 在线播放 · CPU（%） | 8.05 | 20.00 |"));
        Ok(())
    }

    #[test]
    fn rejects_mismatched_conditions_unless_env_override_is_requested() -> Result<()> {
        let base = sample_benchmark("v0.1.24", 1.0, 1.0, 0.250);
        let mut diff_video = sample_benchmark("v0.1.25-preview.3", 1.0, 1.0, 0.250);
        diff_video.daily = "BV1yt4y1Q7SS".into();
        assert!(render_comparison(&base, &diff_video, true).is_err());

        let mut diff_env = sample_benchmark("v0.1.25-preview.3", 1.0, 1.0, 0.250);
        diff_env.environment = "Apple M5 · 16 GB · macOS 26.7.2".into();
        assert!(render_comparison(&base, &diff_env, false).is_err());
        assert!(render_comparison(&base, &diff_env, true).is_ok());
        Ok(())
    }

    #[test]
    fn android_benchmark_renders_markdown_html_and_supports_reuse_and_compare() -> Result<()> {
        let data = sample_android_benchmark(true);
        data.validate()?;
        let (md, html, height) = render::android_report(&data)?;
        assert!(md.contains("| 指标 | GiliGili | 哔哩哔哩官方 |"));
        assert!(md.contains("| 1080p 在线播放 · CPU（%） | 14.20 | 41.50 |"));
        assert!(md.contains("| 首页滑动 · 帧耗时 P95（ms） | 6.40 | 16.80 |"));
        assert!(md.contains("| 首页滑动 · 卡顿率（%） | 0.20 | 4.60 |"));
        assert!(md.contains("| 安装包（MB） | 24.11 | 251.92 |"));
        assert_eq!(html.matches("<section").count(), 12);
        assert!(html.contains("<main class='scroll'>"));
        assert!(html.contains("首页滑动"));
        assert!(height > 800);

        let no_scroll = sample_android_benchmark(false);
        let (md2, html2, height2) = render::android_report(&no_scroll)?;
        assert!(!md2.contains("首页滑动"));
        assert_eq!(html2.matches("<section").count(), 8);
        assert!(height2 < height);

        let mut cand = sample_android_benchmark(true);
        cand.clients[0].version = "0.2.1".into();
        for s in cand.clients[0].scroll.as_mut().unwrap() {
            s.jank_percent = 0.0;
            s.frame_p95_ms = 5.12;
        }
        let diff = render_comparison(&data, &cand, false)?;
        assert!(diff.contains("| 首页滑动 · 帧耗时 P95（ms） | 6.40 | 5.12 | -1.28 (-20.0%) |"));
        assert!(diff.contains("| 首页滑动 · 卡顿率（%） | 0.20 | 0.00 | -0.20 pp |"));

        let mut partial = sample_android_benchmark(true);
        partial.clients.retain(|c| c.name == TargetName::Giligili);
        partial.reuse_comparisons(sample_android_benchmark(true), 3)?;
        partial.validate()?;
        assert_eq!(partial.clients.len(), 2);
        Ok(())
    }

    #[test]
    fn reuse_keeps_only_the_other_three_clients_and_their_browser_metadata() -> Result<()> {
        let mut baseline = Benchmark::published()?;
        baseline.date = "2026-12-12 至 2026-12-13".into();
        let mut current = Benchmark::published()?;
        current.date = "2026-12-14".into();
        current.chrome_extensions = None;
        current.clients.retain(|c| c.name == TargetName::Giligili);
        current.clients[0].version = "new".into();
        current.clients[0].package_mb = None;
        let rounds = current.clients[0].cold_s.len();
        let extensions = baseline.chrome_extensions;
        let expected = serde_json::to_value(&baseline.clients[1..])?;
        baseline.clients.reverse();
        current.reuse_comparisons(baseline, rounds)?;
        current.validate()?;
        assert_eq!(current.date, "2026-12-12 至 2026-12-14");
        assert_eq!(current.chrome_extensions, extensions);
        assert_eq!(current.clients[0].version, "new");
        assert!(current.clients[0].package_mb.is_none());
        current.clients[1..].reverse();
        assert_eq!(serde_json::to_value(&current.clients[1..])?, expected);
        Ok(())
    }

    #[test]
    fn incompatible_comparisons_are_rejected_before_sampling() -> Result<()> {
        let mut current = Benchmark::published()?;
        let runs = current.clients[0].cold_s.len();
        current.clients.retain(|c| c.name == TargetName::Giligili);
        assert!(current.reuse_comparisons(Benchmark::published()?, runs + 1).is_err());
        let mut baseline = Benchmark::published()?;
        baseline.seconds += 1;
        assert!(current.reuse_comparisons(baseline, runs).is_err());
        let mut baseline = Benchmark::published()?;
        baseline.environment = "other".into();
        assert!(current.reuse_comparisons(baseline, runs).is_err());
        assert_eq!(current.clients.len(), 1);
        Ok(())
    }

    #[test]
    fn playback_timing_preserves_historical_samples() -> Result<()> {
        let mut data = Benchmark::published()?;
        let timing = PlaybackTiming {
            warmup: PLAY_SETTLE_SECS,
            seconds: PLAY_SAMPLE_SECS,
        };
        for c in &mut data.clients {
            c.playback_timing = None;
        }
        data.clients[0].playback_timing = Some(timing);
        let (md, html) = render::desktop_report(&data)?;
        assert!(md.contains("首页每轮预热 15 秒，采样 30 秒"));
        assert_eq!(md.matches("播放预热 5 秒，采样 15 秒").count(), 1);
        assert_eq!(md.matches("播放预热 15 秒，采样 30 秒").count(), 3);
        assert!(html.contains("各端播放计时不同"));
        for client in &mut data.clients {
            client.playback_timing = Some(timing);
        }
        let (md, html) = render::desktop_report(&data)?;
        assert!(md.contains("播放每轮预热 5 秒，采样 15 秒"));
        assert!(!html.contains("各端播放计时不同"));
        Ok(())
    }

    #[test]
    fn summary_uses_measured_medians_and_matches_the_published_report() -> Result<()> {
        let mut data = Benchmark::published()?;
        data.clients.reverse();
        data.validate()?;
        let (md, html) = render::desktop_report(&data)?;
        assert_eq!(md, include_str!("../../../../docs/BENCHMARK.md"));
        assert!(!html.contains("<table"));
        assert!(html.contains("安装包（MB）"));
        for value in [&data.codec, &data.daily, &data.four_k] {
            assert!(html.contains(value) && md.contains(value));
        }
        Ok(())
    }

    #[test]
    fn only_verified_comparisons_label_playback_as_danmaku_off() -> Result<()> {
        let mut data = Benchmark::published()?;
        for client in &mut data.clients {
            client.danmaku_off_verified = true;
        }
        let (md, html) = render::desktop_report(&data)?;
        assert!(md.contains("关闭弹幕") && html.contains(">关闭弹幕<"));
        let mut legacy = serde_json::to_value(data)?;
        legacy["clients"][1]
            .as_object_mut()
            .context("缺少客户端")?
            .remove("danmaku_off_verified");
        let (md, html) = render::desktop_report(&serde_json::from_value(legacy)?)?;
        assert!(!md.contains("关闭弹幕") && !html.contains("<span>关闭弹幕</span></div>"));
        Ok(())
    }

    #[test]
    fn danmaku_charts_require_separate_measurements() -> Result<()> {
        let mut data = Benchmark::published()?;
        data.clients[0].danmaku = None;
        let (_, html) = render::desktop_report(&data)?;
        assert_eq!(html.matches("<section").count(), 8);
        assert!(!html.contains("弹幕测试"));

        let usage = |cpu| Usage { cpu, memory_mb: 200. };
        data.clients[0].danmaku = Some(DanmakuComparison {
            video: "BV1yt4y1Q7SS".into(),
            start_s: 56,
            seconds: 15,
            conditions: "高密度弹幕".into(),
            counts: vec![775, 791, 780],
            off: vec![usage(8.); 3],
            on: vec![usage(49.65), usage(48.89), usage(48.25)],
        });
        let (_, html) = render::desktop_report(&data)?;
        assert_eq!(html.matches("<section").count(), 10);
        assert!(html.contains("780 条") && html.contains("<strong>48.89</strong>"));
        Ok(())
    }

    #[test]
    fn changing_samples_updates_both_formats() -> Result<()> {
        let mut data = Benchmark::published()?;
        for (sample, value) in data.clients[0].daily.iter_mut().zip([191., 150., 1.]) {
            sample.cpu = value;
        }
        data.clients[0].package_mb = Some(123.45);
        let (md, html) = render::desktop_report(&data)?;
        assert!(md.contains("| 安装包（MB） | 123.45 |") && html.contains("<strong>123.45</strong>"));
        for c in &mut data.clients {
            c.package_mb = None;
        }
        data.environment = "<script>alert(42)</script>".into();
        let (md, html) = render::desktop_report(&data)?;
        assert!(md.contains("| 150.00 |") && html.contains("<strong>150.00</strong>"));
        assert!(!html.contains("安装包"));
        assert!(!html.contains("<script>") && !md.contains("安装包"));
        Ok(())
    }

    #[test]
    fn incomplete_or_invalid_samples_are_rejected() -> Result<()> {
        let mut missing = Benchmark::published()?;
        missing.clients[0].home.pop();
        assert!(missing.validate().is_err());
        let mut duplicate = Benchmark::published()?;
        duplicate.clients[0].name = TargetName::Chrome;
        assert!(duplicate.validate().is_err());
        let mut package = Benchmark::published()?;
        package.clients[0].package_mb = Some(0.);
        assert!(package.validate().is_err());
        let mut invalid = Benchmark::published()?;
        invalid.clients[0].daily[0].cpu = -1.;
        assert!(invalid.validate().is_err());
        Ok(())
    }
}
