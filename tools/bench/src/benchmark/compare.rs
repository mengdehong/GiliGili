use super::{Benchmark, Client, HOME_SETTLE_SECS, PlaybackTiming, Usage};
use crate::metrics::median;
use anyhow::{Context, Result, ensure};
use std::{fmt::Write, fs, path::Path};

struct Summary<'a> {
    client: &'a Client,
    home: Usage,
    daily: Usage,
    four_k: Usage,
    cold: f64,
}

fn summarize(client: &Client) -> Result<Summary<'_>> {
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
        Some("pss_mb") => "内存统计进程树 PSS（smaps_rollup，无法读取时回退 VmRSS，十进制 MB）",
        Some("rss_mb") => "内存统计进程树 VmRSS（十进制 MB）",
        _ => "内存统计进程树的物理占用（十进制 MB）",
    }
}

fn format_change(base: f64, now: f64, is_cpu: bool, precision: usize) -> String {
    let delta = now - base;
    let eps = if precision == 3 { 0.0005 } else { 0.005 };
    let clean = |v: f64| if v.abs() < eps { 0.0 } else { v };
    let d = clean(delta);
    if is_cpu && base < 1.0 {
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
    for (label, b, c, is_cpu, precision) in rows {
        let change = format_change(b, c, is_cpu, precision);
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

    let danmaku = if base_client.danmaku_off_verified {
        "均关闭弹幕。"
    } else {
        ""
    };
    let window = candidate
        .window_size
        .map(|[w, h]| format!("窗口尺寸 {w}×{h}。"))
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

pub fn run(baseline: &Path, candidate: &Path, allow_env_diff: bool, out: Option<&Path>) -> Result<()> {
    let base = Benchmark::read(baseline)?;
    let cand = Benchmark::read(candidate)?;
    let md = render_comparison(&base, &cand, allow_env_diff)?;
    if let Some(path) = out {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, &md)?;
        println!("{}", path.display());
    } else {
        print!("{md}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        adapters::TargetName,
        benchmark::{PLAY_SAMPLE_SECS, PLAY_SETTLE_SECS},
    };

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
            }],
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
    fn extracts_giligili_from_published_four_client_benchmark() -> Result<()> {
        let macos = Benchmark::published()?;
        let linux = sample_benchmark("v0.1.25-preview.3", 1.0, 1.0, 0.200);
        let md = render_comparison(&macos, &linux, true)?;
        assert!(md.contains("| 指标 | 0.1.24 | v0.1.25-preview.3 | 变化幅度 |"));
        assert!(md.contains("| 1080p 在线播放 · CPU（%） | 8.05 | 20.00 |"));
        Ok(())
    }
}
