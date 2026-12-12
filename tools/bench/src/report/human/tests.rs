use super::*;
use crate::report::{
    Metric, MetricAggregate, Statistics,
    local::{ExecutionMetric, PlaybackMetric},
};
use serde_json::json;

pub(in crate::report) fn fixture() -> ResultFile {
    serde_json::from_value(json!({
        "schema_version": 1,
        "metadata": {
            "created_at_utc": "2026-01-01",
            "git_revision": "0123456789abcdef",
            "scenario": "cold-start",
            "cache_semantics": "Process-cold",
            "parameters": {
                "runs": 2, "settle_secs": 5, "cooldown_secs": 2, "sample_ms": 200,
                "window_poll_ms": 10, "startup_timeout_secs": 45,
                "min_window_width_pt": 120.0, "min_window_height_pt": 120.0
            },
            "environment": {
                "os": "macOS", "os_version": "26", "chip": "Apple M5", "gpus": [],
                "primary_display": {
                    "width_px": 3840, "height_px": 2160, "logical_width": 1920,
                    "logical_height": 1080, "scale": 2, "refresh_hz": 60
                }
            },
            "targets": []
        },
        "warmups": [],
        "runs": [{
            "round": 1,
            "target": "giligili",
            "before_launch": {"requested_gui_quit": true, "signaled_pids": [], "remaining_pids": []},
            "after_run": {"requested_gui_quit": true, "signaled_pids": [], "remaining_pids": []},
            "samples": [],
            "startup_window": {"x_pt": 20.0, "y_pt": 20.0, "width_pt": 1280.0, "height_pt": 800.0},
            "summary": {
                "time_to_window_ms": 242.3, "idle_steady_footprint_mb": 140.0,
                "peak_process_count": 1, "complete_footprint_samples": 4, "steady_cpu_samples": 4
            }
        }],
        "aggregates": [
            {"target": "giligili", "run_count": 2, "metrics": []},
            {"target": "piliplus", "run_count": 2, "metrics": []}
        ]
    }))
    .expect("valid benchmark fixture")
}

fn metric(id: Metric, median: f64, max: f64) -> MetricAggregate {
    MetricAggregate {
        metric: id,
        stats: Some(Statistics {
            sample_count: 2,
            median,
            min: median,
            max,
            p95: max,
        }),
    }
}

fn populated() -> ResultFile {
    let mut result = fixture();
    result.aggregates[0].metrics = vec![
        metric(Metric::TimeToWindowMs, 242.3, 250.0),
        metric(Metric::IdleSteadyFootprintMb, 150.5, 180.2),
        metric(Metric::PeakFootprintMb, 200.0, 202.0),
        metric(Metric::IdleCpuMedianPercent, 0.003, 1.0),
        metric(Metric::IdleSteadyRssMb, 180.0, 195.0),
    ];
    result.aggregates[1].metrics = vec![
        metric(Metric::TimeToWindowMs, 484.6, 490.0),
        metric(Metric::IdleSteadyFootprintMb, 301.0, 310.0),
        metric(Metric::IdleCpuMedianPercent, 0.6, 1.0),
    ];
    result
}

fn input<'a>(result: &'a ResultFile, name: &'a str) -> Input<'a> {
    Input { result, path: Path::new(name), output: None }
}

#[test]
fn formats_compact_markdown_and_keeps_secondary_metrics_and_rounds_folded() {
    let doc = render(input(&populated(), "result.json"), Format::Markdown);
    let (main, details) = doc.split_once("<details>").unwrap();
    assert!(main.starts_with("# 进程冷启动 · GiliGili / PiliPlus"));
    assert!(
        main.contains("Apple M5 · macOS 26 · 显示 3840×2160 px · 窗口 1280×800 pt · 2 轮 · Git 0123456")
    );
    assert!(main.contains("| 首窗可见 | 242.3 ms | 484.6 ms 2.00× |"));
    assert!(main.contains("| 峰值 Footprint | 200.0 MiB | — |"));
    assert!(main.contains("| 稳态 CPU | &lt;0.01% | 0.60% |"));
    assert!(!main.contains("RSS"));
    assert!(details.contains("Steady RSS"));
    assert!(details.contains("Max across runs"));
    assert!(details.contains("Peak footprint (MiB) | 202.0"));
    assert!(details.contains("Round 1 · GiliGili"));
    assert!(details.contains("<code>result.json</code>"));
    assert!(!details.contains("\"summary\""));
}

#[test]
fn renders_empty_and_partial_saved_results_without_fabricating_values() {
    let mut result = fixture();
    result.metadata.git_revision = None;
    result.metadata.environment.primary_display = None;
    result.aggregates[0].run_count = 0;
    result.aggregates[1].metrics = vec![metric(Metric::TimeToWindowMs, 242.3, 242.3)];
    let panel = Panel::single(input(&result, "result.json"));
    assert!(panel.cards().next().is_none());
    assert_eq!(panel.core_table().rows[0].values[0].text, MISSING);
    assert!(panel.core_table().rows[0].values[1].relative.is_none());
    let html = render(input(&result, "result.json"), Format::Html);
    assert!(html.contains("GiliGili · 0/2 轮"));
    assert!(!html.contains("Git "));
    assert!(html.contains("242.3 ms"));
    result.aggregates[1].metrics.clear();
    let html = render(input(&result, "result.json"), Format::Html);
    assert!(html.contains("暂无可用指标"));
    assert!(!html.contains("<figure>"));
}

#[test]
fn standalone_html_is_escaped_and_uses_only_inline_graphics() {
    let result = populated();
    let html = render(input(&result, "a<&>'\"/result.json"), Format::Html);
    assert!(html.starts_with("<!doctype html>"));
    assert!(html.contains("<style>"));
    assert!(html.contains("<svg class=\"plot-wide\""));
    assert!(html.contains("<svg class=\"plot-compact\""));
    assert!(html.contains("a&lt;&amp;&gt;&#39;&quot;/result.json"));
    assert!(html.contains("class=\"baseline\""));
    assert!(!html.contains("<script"));
    assert!(!html.contains("<link"));
    assert!(!html.contains("<details open"));
    assert!(html.contains("font-variant-numeric: tabular-nums"));
    let mut svg = String::new();
    svg::open_svg(&mut svg, "plot-wide", 900.0, 90, "</title><script>♂ & \"'");
    assert!(svg.contains("<title>&lt;/title&gt;&lt;script&gt;♂ &amp; &quot;&#39;</title>"));
    assert!(!svg.contains("<script>"));
}

#[test]
fn suite_shares_metadata_and_scope_and_lists_scenarios_in_order() -> Result<()> {
    let first = populated();
    let mut second = populated();
    second.metadata.scenario = Scenario::WarmStart;
    second.metadata.git_revision = Some("987654321".into());
    let inputs = [input(&first, "cold/result.json"), input(&second, "warm/result.json")];
    let title = "Review <&> [render](invalid)";
    let md = render_suite(&inputs, Some(title), Format::Markdown)?;
    let html = render_suite(&inputs, Some(title), Format::Html)?;
    assert_eq!(md.matches("Apple M5").count(), 1);
    assert_eq!(html.matches("Apple M5").count(), 1);
    assert_eq!(md.matches("实测外窗尺寸一致").count(), 1);
    assert_eq!(html.matches("实测外窗尺寸一致").count(), 1);
    assert!(html.contains("<title>Review &lt;&amp;&gt; [render](invalid)</title>"));
    assert!(md.contains("Review &lt;&amp;&gt; \\[render\\](invalid)"));
    assert_eq!(html.matches("class=\"scene\"").count(), 2);
    assert!(html.contains("href=\"#scene-2\""));
    assert!(md.find("## 进程冷启动").unwrap() < md.find("## 热缓存重启").unwrap());
    assert!(md.contains("Git 9876543"));
    assert!(render_suite(&inputs[..1], None, Format::Html).is_err());
    assert!(render_suite(&inputs, None, Format::Table).is_err());
    Ok(())
}

#[test]
fn single_target_uses_the_core_table_without_unstacked_charts() -> Result<()> {
    let mut result = populated();
    result.aggregates.truncate(1);
    let file = input(&result, "single/result.json");
    let html = render(file, Format::Html);
    assert!(!html.contains("<figure>"));
    assert!(html.contains("<th scope=\"row\">首窗可见</th>"));
    let suite = render_suite(&[file, file], None, Format::Html)?;
    assert!(!suite.contains("<figure>"));
    let compare = render_comparison(file, input(&result, "candidate/result.json"), Format::Html)?;
    assert!(compare.contains("<figure>"));
    Ok(())
}

#[test]
fn local_headline_uses_first_frame_only_with_stamped_media_and_matching_open_methods() -> Result<()> {
    use crate::{
        fixtures::{MediaMode, barcode::Geometry},
        local::OpenMethod,
    };
    use PlaybackMetric::{
        CaptureCpu, CombinedPower, FirstFrame, GpuPower, MpvLoaded, SteadyCpu, SteadyFootprint,
        SteadyRss, WindowPixelArea,
    };
    let mut result = fixture();
    result.metadata.scenario = Scenario::Local4kPlay;
    result.metadata.playback = Some(serde_json::from_value(json!({
        "media": {
            "path": "fixture.mp4", "sha256": "media", "ffprobe": {},
            "source_rate": {"numerator": 60, "denominator": 1},
            "mode": {"kind": "unstamped"}
        },
        "play_secs": 12, "baseline_secs": 4, "power_backend": "ioreport",
        "xctrace": "none", "guided": false, "greybox": true
    }))?);
    for target in &mut result.aggregates {
        target.metrics = [
            (FirstFrame, 8745.6),
            (SteadyFootprint, 262.8),
            (SteadyCpu, 0.60),
            (GpuPower, 0.313),
            (CombinedPower, 0.827),
            (PlaybackMetric::DeltaGpuPower, -0.100),
            (SteadyRss, 400.0),
            (WindowPixelArea, 1_000_000.0),
            (MpvLoaded, 82.0),
            (CaptureCpu, 3.0),
        ]
        .into_iter()
        .map(|(id, value)| metric(Metric::Playback(id), value, value))
        .collect();
    }
    for target in [TargetName::Giligili, TargetName::Piliplus] {
        let mut run = serde_json::to_value(&result.measurements.runs[0])?;
        run["target"] = serde_json::to_value(target)?;
        run["playback"] = json!({"open_method": "os_open_file", "resources": {}, "idle_resources": {},
            "power": {"baseline": {}, "steady": {"samples": 0, "cpu_channels": [], "gpu_channels": [],
            "ane_channels": [], "dram_channels": [], "gpu_residency_channels": []}}});
        run["playback"]["visual"] = json!({
            "onset_method": "sustained_window_motion_pts", "first_presentation_host_ns": 999999,
            "time_to_first_frame_ms": 8632.1, "source_fps": 60.0, "steady_window_secs": 12.0
        });
        run["playback"]["power"]["baseline"] = run["playback"]["power"]["steady"].clone();
        result.measurements.runs.push(serde_json::from_value(run)?);
    }
    result.measurements.runs.remove(0);
    let labels = |result: &ResultFile| -> Vec<&'static str> {
        Panel::single(input(result, "play/result.json"))
            .cards()
            .map(|card| card.label)
            .collect::<Vec<_>>()
    };
    let html = render(input(&result, "play/result.json"), Format::Html);
    let (_, details) = html.split_once("<details").context("expected folded detail")?;
    let markdown = render(input(&result, "play/result.json"), Format::Markdown);
    for heading in [
        "进程树",
        "窗口呈现",
        "整机功耗与 GPU",
        "GiliGili 灰盒分阶段计时",
        "采集质量与开销",
        "缓存口径：重启目标",
    ] {
        assert!(details.contains(heading), "{heading}");
        assert!(markdown.contains(heading), "{heading}");
    }
    assert!(!details.contains("Process-cold"));
    assert_eq!(result.metadata.cache_semantics, "Process-cold");
    assert_eq!(
        labels(&result),
        ["稳态 Footprint", "稳态 CPU", "GPU 功耗", "CPU + GPU + ANE 功耗"]
    );
    for format in [Format::Html, Format::Markdown, Format::Table] {
        let doc = render(input(&result, "play/result.json"), format);
        assert!(!doc.contains("首帧可见"));
        assert!(!doc.split("<details").next().unwrap_or_default().contains("8,632"));
        assert!(doc.contains("稳态窗口锁定点"));
        assert!(doc.contains("CPU 占比以单核满载为 100%"));
    }
    let paint = metric(Metric::Playback(PlaybackMetric::FirstPaint), 358.4, 366.1);
    result.aggregates[0].metrics.push(paint);
    let doc = render(input(&result, "play/result.json"), Format::Table);
    assert!(doc.contains("首帧绘制（灰盒）\t358.4 ms"));
    for mode in [crate::local::TraceMode::Metal, crate::local::TraceMode::Hitches] {
        result.metadata.playback.as_mut().context("config")?.xctrace = mode;
        for format in [Format::Html, Format::Markdown, Format::Table] {
            let doc = render(input(&result, "play/result.json"), format);
            let core = doc.split("<details").next().unwrap_or_default();
            assert!(!core.contains("Δ") && !core.contains("CPU + GPU + ANE 功耗"));
            assert!(core.contains("GPU 功耗"));
            if format != Format::Table {
                assert!(doc.contains("Δ GPU (W)") && doc.contains("−0.100"));
            }
        }
    }
    result.metadata.playback.as_mut().context("config")?.xctrace = crate::local::TraceMode::None;
    result.metadata.playback.as_mut().context("playback config")?.media.mode = MediaMode::Stamped {
        manifest: "manifest.json".into(),
        geometry: Geometry::default(),
        frame_count: 120,
    };
    assert!(!labels(&result).contains(&"首帧可见"));
    for run in &mut result.measurements.runs {
        let visual = run
            .playback
            .as_mut()
            .context("playback")?
            .visual
            .as_mut()
            .context("visual")?;
        visual.onset_method = crate::local::vision::OnsetMethod::CrcBarcodePts;
        visual.time_to_first_frame_ms = Some(344.0);
    }
    assert_eq!(labels(&result), ["稳态 Footprint", "稳态 CPU", "GPU 功耗", "首帧可见"]);
    result.measurements.runs[1]
        .playback
        .as_mut()
        .context("playback run")?
        .open_method = OpenMethod::PiliplusOfflineCache;
    assert_eq!(
        labels(&result),
        ["稳态 Footprint", "稳态 CPU", "GPU 功耗", "CPU + GPU + ANE 功耗"]
    );
    result.aggregates[0]
        .metrics
        .retain(|row| row.metric != Metric::Playback(CombinedPower));
    assert_eq!(labels(&result), ["稳态 Footprint", "稳态 CPU", "GPU 功耗"]);
    let bounds = json!({"x_pt": 215.0, "y_pt": 159.0, "width_pt": 1280.0, "height_pt": 832.0});
    result.metadata.viewport = Some(serde_json::from_value(json!({
        "viewport_mode": "native-4k",
        "display": {
            "id": 1, "index": 0, "name": "Built-in Retina Display", "main": true,
            "physical_px": {"width": 2560, "height": 1664},
            "backing_px": {"width": 3420, "height": 2224},
            "bounds_pt": bounds, "work_area_pt": bounds, "scale": 2.0, "refresh_hz": 60.0
        },
        "requested_backing_px": {"width": 3840, "height": 2160},
        "planned_backing_px": {"width": 2560, "height": 1664},
        "clamped": true, "player_fullscreen": false,
        "preparation_bounds_pt": bounds, "sampling_bounds_pt": bounds
    }))?);
    for playback in result
        .measurements
        .runs
        .iter_mut()
        .filter_map(|run| run.playback.as_mut())
    {
        playback.viewport = Some(serde_json::from_value(json!({
            "actual_backing_px": {"width": 2560, "height": 1664},
            "window_id": 41, "sampling_bounds_pt": bounds, "backing_scale": 2.0, "layout": "outer_window"
        }))?);
    }
    for format in [Format::Html, Format::Markdown] {
        let rendered = render(input(&result, "play/result.json"), format);
        assert!(rendered.contains("原生 4K 请求 3840×2160 px → 实测 2560×1664 px（夹紧）"));
        assert!(rendered.contains("Built-in Retina Display"));
        assert!(rendered.contains("实测视口"));
        assert!(rendered.contains("不等于纯视频视口"));
    }

    Ok(())
}

#[test]
fn archived_chrome_first_link_falls_back_to_per_round_values() {
    let mut result = populated();
    result.metadata.chrome_startup = Some(crate::report::ChromeStartup {
        official_home: true,
        mode: ChromeStartupMode::RealProfileCold,
        login_requested: true,
        login_source: crate::adapters::ChromeLoginSource::RealProfile,
    });
    result.aggregates.truncate(1);
    result.aggregates[0].target = TargetName::Chrome;
    result.measurements.runs[0].target = TargetName::Chrome;
    result.measurements.runs[0].chrome_navigation = Some(crate::report::ChromeNavigation {
        first_visible_home_link_ms: 1263.4,
        resident_baseline: None,
        delta_footprint_mib: None,
        delta_dedup_footprint_mib: None,
        delta_rss_mib: None,
    });
    let doc = render(input(&result, "chrome/result.json"), Format::Markdown);
    assert!(doc.contains("| 首页首个视频链接可见 | 1,263.4 ms |"));
    assert!(doc.contains("| 首窗可见 | 242.3 ms |"));
}

#[test]
fn metal_stacks_both_owners_and_reports_relative_total_without_mutating_aggregates() -> Result<()> {
    use crate::local::GpuOwner::{Target, WindowServer};
    let mut result = fixture();
    result.metadata.scenario = Scenario::Local4kPlay;
    for (aggregate, (target, window)) in
        result.aggregates.iter_mut().zip([(1900.0, 2100.0), (4200.0, 1800.0)])
    {
        for (owner, value) in [(Target, target), (WindowServer, window)] {
            aggregate.metrics.push(metric(
                Metric::Playback(PlaybackMetric::MetalExecution(owner, ExecutionMetric::Time)),
                value,
                value,
            ));
        }
    }
    let before = serde_json::to_value(&result)?;
    let doc = render(input(&result, "metal/result.json"), Format::Html);
    assert!(doc.contains("<rect class=\"target-bar\""));
    assert!(doc.contains("<rect class=\"window-bar\""));
    assert!(doc.contains("4,000.0 ms"));
    assert!(doc.contains("6,000.0 ms"));
    assert!(doc.contains("+50.0%"));
    assert!(doc.contains("WindowServer · 2,100.0 ms"));
    assert!(doc.contains("各引擎时段可重叠"));
    assert!(doc.contains("segment-value segment-target"));
    assert!(doc.contains("segment-value segment-window"));
    assert!(doc.contains(">1,900 ms</text>"));
    assert!(doc.contains(">2,100 ms</text>"));
    assert_eq!(serde_json::to_value(&result)?, before);
    result.aggregates.truncate(1);
    result.aggregates[0].metrics[0] = metric(
        Metric::Playback(PlaybackMetric::MetalExecution(Target, ExecutionMetric::Time)),
        1.0,
        1.0,
    );
    let single = render(input(&result, "metal/result.json"), Format::Html);
    assert!(single.contains("<figure>"));
    assert!(single.contains("<rect class=\"target-bar\""));
    assert!(!single.contains("segment-value segment-target"));
    assert!(single.contains(">2,100 ms</text>"));
    Ok(())
}

#[test]
fn comparison_preserves_signed_delta_and_checks_compatible_inputs() -> Result<()> {
    let mut before = populated();
    let mut after = populated();
    after.aggregates[0].metrics[0] = metric(Metric::TimeToWindowMs, 180.0, 192.0);
    let a = input(&before, "baseline.json");
    let b = input(&after, "candidate.json");
    let html = render_comparison(a, b, Format::Html)?;
    assert!(html.contains("−25.7%"));
    assert!(html.contains("−62.3 ms"));
    assert!(html.contains("candidate.json") && html.contains("baseline.json"));
    let md = render_comparison(a, b, Format::Markdown)?;
    assert!(md.contains("| 首窗可见 | 242.3 ms | 180.0 ms −25.7% |"));
    before.metadata.scenario = Scenario::WarmStart;
    assert!(render_comparison(input(&before, "baseline.json"), b, Format::Table).is_err());
    after.aggregates.truncate(1);
    after.aggregates[0].target = TargetName::Custom;
    before.metadata.scenario = Scenario::ColdStart;
    assert!(
        render_comparison(
            input(&before, "baseline.json"),
            input(&after, "candidate.json"),
            Format::Html
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn formats_units_finite_values_and_rounding() {
    assert_eq!(metrics::decimal(-1_234.567, 2), "−1,234.57");
    assert_eq!(metrics::decimal(-0.0001, 2), "0.00");
    assert_eq!(metrics::decimal(0.3129, 3), "0.313");
    assert_eq!(metrics::percent_change(0.672), Some("−32.8%".into()));
    assert_eq!(metrics::percent_change(1.5), Some("+50.0%".into()));
    assert!(metrics::finite(f64::NAN).is_none());
    assert!(metrics::finite(f64::INFINITY).is_none());
}

#[test]
fn explicit_output_cannot_replace_a_source() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("result.json");
    let output = dir.path().join("summary.md");
    std::fs::write(&source, "raw input")?;
    write("summary", Some(&output), &[&source])?;
    assert_eq!(std::fs::read_to_string(&output)?, "summary");
    assert!(write("summary", Some(&source), &[&source]).is_err());
    assert_eq!(std::fs::read_to_string(&source)?, "raw input");
    Ok(())
}

#[test]
fn danmaku_report_uses_per_round_evidence_and_never_upgrades_the_switch_to_verification() -> Result<()> {
    let mut result = fixture();
    result.metadata.scenario = Scenario::DanmakuMask;
    result.metadata.online = Some(serde_json::from_value(json!({
        "video": {"bvid":"BV1yt4y1Q7SS"},
        "play_secs": 12, "guided": false, "power_backend": "ioreport",
        "danmaku_mask": {
            "start_secs": 133, "preset_cid":210738676, "xctrace": "metal", "greybox":false, "mode":"mask",
            "density": {
                "cid":210738676,"duration_ms":145333,"total":7331,"per_second":[],
                "peak_second":140,"peak_second_count":99,
                "peak_window":{"start_secs":125,"end_secs":145,"count":1155}
            }
        }
    }))?);
    result.measurements.runs[0].online = Some(serde_json::from_value(json!({
        "open_method":"giligili_bilibili_deep_link", "confirmed_by_operator":false,
        "video_start_secs":133.0, "video_end_secs":145.0, "video_width":1920, "video_height":816,
        "resources": {}, "power": crate::local::Power::default(),
        "danmaku_mask":{
            "before":{"danmaku_enabled":true,"smart_mask_enabled":true},
            "middle":{"active_danmaku_nodes":26},
            "after":{"danmaku_enabled":true,"smart_mask_enabled":true},
            "steady_screenshot":"001-giligili-attempt-1/steady.png"
        }
    }))?);
    for format in [Format::Markdown, Format::Html] {
        let text = render(input(&result, "result.json"), format);
        for expected in [
            "峰值弹幕窗口 125–145 s",
            "防挡蒙版核验",
            "GiliGili 未验证",
            "001-giligili-attempt-1/steady.png",
            "26 个可见节点",
            "1920×816",
        ] {
            assert!(text.contains(expected), "{expected}");
        }
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("Users").join("fixture");
    let source = root.join("archive #1/result.json");
    let destination = root.join("review/overview.html");
    std::fs::create_dir_all(root.join("archive #1"))?;
    std::fs::write(source.with_file_name("report.html"), "scene")?;
    let online = result.measurements.runs[0].online.as_mut().context("online")?;
    online.power.raw_path = Some(source.with_file_name("ioreport.jsonl"));
    online.power.unavailable_reason = Some(format!("read {} failed", source.display()));
    let evidence = online.danmaku_mask.as_mut().context("evidence")?;
    evidence.rendering = Some(crate::danmaku_mask::Rendering {
        frames: 10,
        rendered_mean: 17.5,
        rendered_peak: 23,
        mask_hit_frames: 8,
        mask_hit_ratio: 0.8,
    });
    for format in [Format::Markdown, Format::Html] {
        let file = Input {
            result: &result,
            path: &source,
            output: Some(&destination),
        };
        let suite = render_suite(&[file, file], None, format)?;
        let heading = if format == Format::Html {
            "<h2>弹幕防挡 · Metal 归因</h2>"
        } else {
            "## 弹幕防挡 · Metal 归因\n"
        };
        assert!(suite.contains(heading));
        assert!(suite.contains("../archive%20%231/report.html"));
        for doc in [suite, render(file, format), render_comparison(file, file, format)?] {
            assert!(doc.contains("稳态均值 17.5 条 · 峰值 23 条 · 遮罩命中 80.0%"));
            assert!(!doc.contains("/Users/"));
            assert!(!doc.contains(&root.to_string_lossy().to_string()));
            if let Some(home) = std::env::home_dir() {
                assert!(!doc.contains(home.to_string_lossy().as_ref()));
            }
            assert!(doc.contains("../archive #1/ioreport.jsonl"));
            for name in ["result.json", "001-giligili-attempt-1/steady.png"] {
                let url = format!("../archive%20%231/{name}");
                let link = if format == Format::Html {
                    format!("href=\"{url}\"")
                } else {
                    format!("]({url})")
                };
                assert!(doc.contains(&link));
            }
        }
    }
    Ok(())
}

#[test]
fn warmups_are_folded_and_each_peak_uses_the_median_even_for_counts() -> Result<()> {
    let mut result = populated();
    result.aggregates.truncate(1);
    let mut warmup = fixture().measurements.runs.remove(0);
    warmup.round = None;
    warmup.summary.peak_footprint_mb = Some(900.0);
    result.measurements.warmups.push(warmup);
    for metric_id in [
        Metric::PeakRssMb,
        Metric::IdleCpuPeakPercent,
        Metric::PeakThreadCount,
        Metric::PeakProcessCount,
    ] {
        result.aggregates[0].metrics.push(metric(metric_id, 21.5, 57.0));
    }
    for format in [Format::Html, Format::Markdown] {
        let doc = render(input(&result, "result.json"), format);
        let (core, details) = doc.split_once("<details").context("missing details")?;
        assert!(core.contains("含 1 轮未计入的首次预热"));
        assert!(core.contains("21.5") && !core.contains("57.0"));
        assert!(core.contains("200.0 MiB") && !core.contains("202.0 MiB"));
        assert!(details.contains("First-Run") && details.contains("900.0"));
        assert!(details.contains("Max across runs") && details.contains("57"));
        assert!(doc.contains("峰值取各轮峰值中位数"));
    }
    Ok(())
}
