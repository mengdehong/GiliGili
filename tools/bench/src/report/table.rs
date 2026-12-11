use super::{
    Metric, ResultFile, Statistics, TargetAggregate,
    local::{GROUPS, PlaybackMetric},
};
use crate::{
    adapters::{ChromeLoginSource, ChromeStartupMode, TargetName},
    scenarios::Scenario,
    fixtures::MediaMode,
};
use clap::ValueEnum;
use std::fmt::Write;

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Format {
    Table,
    Markdown,
}

pub struct Row {
    pub metric: Metric,
    pub label: &'static str,
    max: bool,
    pub precision: usize,
}

impl Row {
    pub fn value(&self, stats: &Statistics) -> f64 {
        if self.max { stats.max } else { stats.median }
    }
}

const ROWS: [Row; 11] = [
    Row {
        metric: Metric::TimeToProcessMs,
        label: "Time to process (ms)",
        max: false,
        precision: 1,
    },
    Row {
        metric: Metric::TimeToWindowMs,
        label: "Time to window (ms)",
        max: false,
        precision: 1,
    },
    Row {
        metric: Metric::PeakFootprintMb,
        label: "Peak footprint (MiB)",
        max: true,
        precision: 1,
    },
    Row {
        metric: Metric::IdleSteadyFootprintMb,
        label: "Steady footprint (MiB)",
        max: false,
        precision: 1,
    },
    Row {
        metric: Metric::FootprintDedupMb,
        label: "Dedup footprint (MiB)",
        max: false,
        precision: 1,
    },
    Row {
        metric: Metric::PeakRssMb,
        label: "Peak RSS (MiB)",
        max: true,
        precision: 1,
    },
    Row {
        metric: Metric::IdleSteadyRssMb,
        label: "Steady RSS (MiB)",
        max: false,
        precision: 1,
    },
    Row {
        metric: Metric::IdleCpuMedianPercent,
        label: "Steady CPU median (%)",
        max: false,
        precision: 2,
    },
    Row {
        metric: Metric::IdleCpuPeakPercent,
        label: "Steady CPU peak (%)",
        max: true,
        precision: 2,
    },
    Row {
        metric: Metric::PeakProcessCount,
        label: "Peak processes",
        max: true,
        precision: 0,
    },
    Row {
        metric: Metric::PeakThreadCount,
        label: "Peak threads",
        max: true,
        precision: 0,
    },
];

const CHROME_PAGE: &[Row] = &[
    Row::new(Metric::ChromeVisibleHomeMs, "First visible Bilibili AX link (ms)", false, 1),
    Row::new(Metric::ChromeBlankFootprintMb, "Blank-tab footprint (MiB)", false, 1),
    Row::new(Metric::ChromeBlankDedupMb, "Blank-tab dedup footprint (MiB)", false, 1),
    Row::new(Metric::ChromeBlankRssMb, "Blank-tab RSS (MiB)", false, 1),
    Row::new(Metric::ChromeBlankCpu, "Blank-tab steady CPU (%)", false, 2),
    Row::new(Metric::ChromeDeltaFootprintMb, "Δ footprint (MiB)", false, 1),
    Row::new(Metric::ChromeDeltaDedupMb, "Δ dedup footprint (MiB)", false, 1),
    Row::new(Metric::ChromeDeltaRssMb, "Δ RSS (MiB)", false, 1),
];

impl Row {
    pub const fn new(metric: Metric, label: &'static str, max: bool, precision: usize) -> Self {
        Self { metric, label, max, precision }
    }

    pub const fn playback(
        metric: PlaybackMetric,
        label: &'static str,
        max: bool,
        precision: usize,
    ) -> Self {
        Self::new(Metric::Playback(metric), label, max, precision)
    }

    pub fn lookup(&self, target: &TargetAggregate) -> Option<f64> {
        Some(
            self.value(
                target
                    .metrics
                    .iter()
                    .find(|aggregate| aggregate.metric == self.metric)?
                    .stats
                    .as_ref()?,
            ),
        )
    }
}

pub fn groups(scenario: Scenario) -> &'static [(&'static str, &'static [Row])] {
    match scenario {
        Scenario::Local4kPlay => GROUPS,
        Scenario::OnlinePlay => super::online::GROUPS,
        Scenario::ColdStart => &[("", &ROWS), ("Live Chrome navigation", CHROME_PAGE)],
        Scenario::WarmStart => &[("", &ROWS)],
    }
}

pub fn render(report: &ResultFile, format: Format) -> String {
    let mut output = String::new();
    if matches!(format, Format::Markdown) {
        let _ = writeln!(output, "## {}\n", report.metadata.scenario);
        let _ = writeln!(output, "{}\n", report.metadata.cache_semantics);
    }
    if let Some(chrome) = &report.metadata.chrome_startup {
        let page = if chrome.official_home {
            "official Bilibili homepage"
        } else {
            "configured website"
        };
        let mode = match chrome.mode {
            ChromeStartupMode::Isolated => "isolated profile",
            ChromeStartupMode::RealProfileCold => "real-profile process cold start",
            ChromeStartupMode::ResidentTabOpen => "real-profile resident tab open (pseudo cold start)",
        };
        let _ = writeln!(output, "Chrome · {mode} · {page}. Time to window is not page load time.");
        if chrome.mode != ChromeStartupMode::Isolated {
            output.push_str("Page timing ends at the first Bilibili video link intersecting the viewport in macOS AX. It is not DOMContentLoaded, load or a paint event.\n");
        }
        if chrome.login_source == ChromeLoginSource::CookieFile {
            output.push_str("Chrome's first measured window is observed after cookie import and website navigation.\n");
        }
        if let Some(size) = report.metadata.startup_window_size {
            let _ = writeln!(output, "All targets settle in {size} pt windows.");
        }
    }
    for run in &report.measurements.runs {
        if let Some(session) = run.native_session {
            let _ = writeln!(
                output,
                "{} round {} · native session {}",
                run.target,
                run.round.unwrap_or_default(),
                session.label()
            );
        }
        if let Some(nav) = &run.chrome_navigation {
            let mib = |value: Option<f64>| value.map_or("—".to_owned(), |v| format!("{v:.1}"));
            let _ = writeln!(
                output,
                "Chrome round {} · visible home link {:.1} ms",
                run.round.unwrap_or_default(),
                nav.first_visible_home_link_ms
            );
            if let Some(baseline) = &nav.resident_baseline {
                let b = &baseline.resources;
                let _ = writeln!(
                    output,
                    "  blank tab footprint / dedup / RSS (MiB) {} / {} / {} · CPU (%) {}",
                    mib(b.steady_footprint_mb),
                    mib(b.dedup_footprint_mb),
                    mib(b.steady_rss_mb),
                    mib(b.steady_cpu_pct)
                );
                let _ = writeln!(
                    output,
                    "  Δ footprint / dedup / RSS (MiB) {} / {} / {}",
                    mib(nav.delta_footprint_mib),
                    mib(nav.delta_dedup_footprint_mib),
                    mib(nav.delta_rss_mib)
                );
            }
        }
        if let Some(web) = &run.chrome_web {
            let login = web
                .web_logged_in
                .map_or("unknown", |value| if value { "yes" } else { "no" });
            let _ = writeln!(
                output,
                "Chrome round {} · page ready {} · web logged in {login} · reused login {}",
                run.round.unwrap_or_default(),
                web.page_ready,
                web.login_reused
            );
        }
    }
    if let Some(config) = &report.metadata.playback {
        output.push_str("Local decode control. Chrome uses a bare HTML5 player, not the official Bilibili website.\n");
        let mode = if matches!(config.media.mode, MediaMode::Stamped { .. }) {
            "stamped"
        } else {
            "unstamped"
        };
        let _ = writeln!(
            output,
            "Media {} ({mode}, {:.3} FPS) · {}s steady playback after {}s warmup · {}s idle baseline with target and capture active.",
            config.media.path.display(),
            config.media.source_rate.fps(),
            config.play_secs,
            config.play_warmup_secs,
            config.baseline_secs
        );
        if let Some(size) = config.window_size {
            let _ = writeln!(
                output,
                "Requested window {size} pt. The reported area is the outer window, not the video viewport."
            );
        }
        for target in &report.metadata.targets {
            let version = target.version.as_deref().unwrap_or("unknown");
            let _ = writeln!(output, "{} v{version}", target.name);
            for run in report.measurements.runs.iter().filter(|r| r.target == target.name) {
                if let Some(p) = &run.playback {
                    let window = p.window.as_ref().map_or("no window".into(), |w| {
                        let logical = w.bounds.map_or(String::new(), |b| {
                            format!("{}×{} pt at ({}, {}) · ", b.width_pt, b.height_pt, b.x_pt, b.y_pt)
                        });
                        format!(
                            "{logical}{}×{} px → {}×{} px capture",
                            w.width_px, w.height_px, w.capture_width_px, w.capture_height_px
                        )
                    });
                    let method = method(p.open_method);
                    let _ = writeln!(
                        output,
                        "  Round {} · {method} · {window}{}",
                        run.round.unwrap_or_default(),
                        p.failure
                            .as_ref()
                            .map_or(String::new(), |e| format!(" · unavailable ({e})"))
                    );
                    if let Some(reason) = &p.open_method_reason {
                        let _ = writeln!(output, "  Open method · {reason}");
                    }
                    if let Some(offline) = &p.offline {
                        let _ = writeln!(
                            output,
                            "  Offline evidence · matched files {} · positions {:?} → {:?} s · RX/TX {:?}/{:?} bytes between {} pairs of boundary snapshots ({:?} s nominal)",
                            offline.matched_file_handles,
                            offline.start_position_secs,
                            offline.end_position_secs,
                            offline.rx_bytes,
                            offline.tx_bytes,
                            offline.network_intervals,
                            offline.network_duration_secs
                        );
                        if let Some(reason) = &offline.network_unavailable_reason {
                            let _ = writeln!(output, "  Network counters unavailable · {reason}");
                        }
                    }
                    if let Some(decoder) = &p.decoder {
                        let _ = writeln!(
                            output,
                            "  Decoder · {}×{} · codec {} · hwdec {}",
                            decoder.width,
                            decoder.height,
                            decoder.codec.as_deref().unwrap_or("unknown"),
                            decoder.hardware_decoder.as_deref().unwrap_or("unknown")
                        );
                    }
                    for warning in &p.window_warnings {
                        let _ = writeln!(output, "  Window warning · {warning}");
                    }
                    if let Some(reason) = &p.power.unavailable_reason {
                        let _ = writeln!(output, "  Power unavailable · {reason}");
                    }
                    if let Some(trace) = &p.xctrace {
                        let status = trace.unavailable_reason.clone().unwrap_or_else(|| {
                            trace
                                .exports
                                .iter()
                                .map(|e| format!("{} {} rows", e.schema, e.rows))
                                .collect::<Vec<_>>()
                                .join(", ")
                        });
                        let _ = writeln!(output, "  xctrace {} · {status}", trace.template);
                        trace_evidence(&mut output, trace);
                    }
                }
            }
        }
        if matches!(
            config.xctrace,
            crate::local::TraceMode::Metal | crate::local::TraceMode::Hitches
        ) {
            output.push_str("Trace instrumentation is active before media open and can perturb baseline and playback. Trace metrics use the same steady time window as capture and IOReport.\n");
        }
        if config.xctrace == crate::local::TraceMode::Metal {
            output.push_str("Metal sums top-level active engine intervals across channels, which can overlap. It is not system GPU utilization or power.\n");
        }
        if config.xctrace == crate::local::TraceMode::Hitches {
            output.push_str("Animation Hitches counts displayed swaps. Target frame lifetimes cover only swaps linked by the trace to an app update PID, not every video frame. A zero count means no matching evidence. Display-wide data is separate.\n");
        }
        output.push('\n');
    }
    if let Some(config) = &report.metadata.online {
        let _ = writeln!(
            output,
            "{} · {}s steady observation · {}.",
            config.video.web_url(),
            config.play_secs,
            if config.guided {
                "guided playback"
            } else {
                "automatic playback detection"
            }
        );
        if matches!(format, Format::Table) {
            let _ = writeln!(output, "{}", report.metadata.cache_semantics);
        }
        if report
            .metadata
            .targets
            .iter()
            .any(|target| target.name == TargetName::Chrome)
        {
            let profile = match config.chrome_login_source {
                ChromeLoginSource::Guest => "a fresh test profile",
                ChromeLoginSource::CookieFile => "an explicitly supplied Bilibili cookie file",
                ChromeLoginSource::TestProfile => "a dedicated persistent test profile",
                ChromeLoginSource::RealProfile => "the live Chrome profile",
            };
            let _ = writeln!(output, "Chrome used {profile}.");
        }
        for run in &report.measurements.runs {
            if let Some(playback) = &run.online {
                let _ = writeln!(
                    output,
                    "  Round {} · {} · {}{}",
                    run.round.unwrap_or_default(),
                    run.target,
                    playback.open_method.label(),
                    playback
                        .failure
                        .as_ref()
                        .map_or_else(String::new, |error| format!(" · unavailable ({error})"))
                );
                if let Some(bounds) = playback.window {
                    let _ = writeln!(output, "    window {}×{} pt", bounds.width_pt, bounds.height_pt);
                }
                if matches!(
                    playback.progress_evidence,
                    Some(crate::online::ProgressEvidence::ScreenMotion)
                ) {
                    let _ = writeln!(
                        output,
                        "    verification · video-region motion at sampling boundaries, not a media-clock measurement"
                    );
                }
                if let Some((width, height)) = playback.video_width.zip(playback.video_height) {
                    let _ = writeln!(output, "    observed video {width}×{height}");
                }
                if let Some(quality) = playback.native_quality {
                    let _ =
                        writeln!(output, "    player quality {}", crate::online::quality_label(quality));
                }
                if let Some(reason) = &playback.native_quality_unavailable_reason {
                    let _ = writeln!(output, "    quality observation incomplete ({reason})");
                }
                if let Some(quality) =
                    playback.chrome_quality.as_ref().or(playback.desktop_quality.as_ref())
                {
                    let selected = quality.selected.map_or("unreported", crate::online::quality_label);
                    let offered = quality
                        .eligible
                        .iter()
                        .map(|code| crate::online::quality_label(*code))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let _ = writeln!(
                        output,
                        "    player quality {selected} · available HD {offered} · {} checks",
                        quality.checked_samples
                    );
                }
                if let Some(reason) = &playback.power.unavailable_reason {
                    let _ = writeln!(output, "  Power unavailable · {reason}");
                }
            }
        }
        output.push('\n');
    }
    for &(title, metrics) in groups(report.metadata.scenario) {
        if !metrics
            .iter()
            .any(|row| report.aggregates.iter().any(|target| row.lookup(target).is_some()))
        {
            continue;
        }
        let mut rows = vec![
            std::iter::once("Metric".into())
                .chain(report.aggregates.iter().map(|a| column(report, a.target, a.run_count)))
                .collect(),
        ];
        for row in metrics {
            let vals = report
                .aggregates
                .iter()
                .map(|target| row.lookup(target))
                .collect::<Vec<_>>();
            let base = vals.first().copied().flatten();
            let cells = vals.into_iter().enumerate().map(|(index, v)| {
                let Some(value) = v else {
                    return "—".into();
                };
                let precision = row.precision;
                let mut cell = format!("{value:.precision$}");
                if let Some(base) = base
                    && base > 0.0
                    && value >= 0.0
                    && index > 0
                {
                    let _ = write!(cell, " ({:.2}×)", value / base);
                }
                cell
            });
            rows.push(std::iter::once(row.label.into()).chain(cells).collect());
        }
        section(&mut output, format, title, &rows);
    }

    output.push_str("Median across runs, except peak rows use the maximum. Ratios vs. first target.\n");
    if report.metadata.playback.is_some() {
        let mut methods = report
            .measurements
            .runs
            .iter()
            .filter_map(|r| r.playback.as_ref())
            .map(|p| p.open_method);
        if let Some(first) = methods.next()
            && methods.any(|method| method != first)
        {
            output.push_str("Startup open methods differ.\n");
        }
        output.push_str("Sequence gaps are not attributable to the player alone. Window capture observes composited frames, not decode or scanout.\n");
        output.push_str(
            "IOReport is system-wide. CPU+GPU+ANE is a rail sum, not total package or wall power.\n",
        );
    }
    output
}

fn column(report: &ResultFile, target: TargetName, count: usize) -> String {
    if report.metadata.playback.is_none() && report.metadata.online.is_none() {
        return format!("{target} (n={count})");
    }
    let valid = report
        .measurements
        .runs
        .iter()
        .filter(|r| {
            r.target == target
                && (r.playback.as_ref().is_some_and(|p| p.failure.is_none())
                    || r.online.as_ref().is_some_and(|p| p.failure.is_none()))
        })
        .count();
    format!("{target} (n={valid}/{count})")
}

pub fn method(method: crate::local::OpenMethod) -> &'static str {
    use crate::local::OpenMethod::*;
    match method {
        OsOpenFile => "os_open_file",
        AxFileDialog => "ax_file_dialog",
        ChromeLocalHttpVideo => "chrome_local_http_video",
        PiliplusOfflineCache => "piliplus_offline_cache",
        Guided => "guided",
    }
}

fn evidence(output: &mut String, label: &str, values: &std::collections::BTreeMap<String, u64>) {
    if values.is_empty() {
        return;
    }
    let mut ranked: Vec<_> = values.iter().collect();
    ranked.sort_by_key(|(name, count)| (std::cmp::Reverse(**count), *name));
    let top = ranked
        .iter()
        .take(8)
        .map(|(key, n)| format!("{key} ({n})"))
        .collect::<Vec<_>>()
        .join(", ");
    let _ = writeln!(output, "  {label} · {top} ({} distinct, full counts in JSON)", values.len());
}

pub(super) fn trace_evidence(output: &mut String, trace: &crate::local::Trace) {
    let Some(metal) = &trace.metal else { return };
    let _ = writeln!(
        output,
        "  Trace PIDs · target {:?}, WindowServer {:?}",
        trace.target_pids, metal.window_server_pids
    );
    evidence(output, "Encoder labels", &metal.target_encoder_labels);
    evidence(output, "IOSurface format and dimensions", &metal.target_surface_formats);
    for (owner, result) in &metal.execution {
        if !result.engine_time_ms_by_channel.is_empty() {
            let _ = writeln!(
                output,
                "  {owner:?} GPU engine ms by channel · {:?}",
                result.engine_time_ms_by_channel
            );
        }
    }
}

pub fn section(output: &mut String, format: Format, title: &str, rows: &[Vec<String>]) {
    if !title.is_empty() {
        let prefix = if matches!(format, Format::Markdown) {
            "### "
        } else {
            ""
        };
        let _ = writeln!(output, "{prefix}{title}\n");
    }
    match format {
        Format::Table => {
            let mut widths = vec![0; rows[0].len()];
            for row in rows {
                for (index, cell) in row.iter().enumerate() {
                    widths[index] = widths[index].max(cell.chars().count());
                }
            }
            for (index, row) in rows.iter().enumerate() {
                for (column, (cell, width)) in row.iter().zip(&widths).enumerate() {
                    if column == 0 {
                        let _ = write!(output, "{cell:<width$}");
                    } else {
                        let _ = write!(output, "  {cell:>width$}");
                    }
                }
                output.push('\n');
                if index == 0 {
                    output
                        .push_str(&widths.iter().map(|w| "─".repeat(*w)).collect::<Vec<_>>().join("  "));
                    output.push('\n');
                }
            }
        }
        Format::Markdown => {
            for (index, row) in rows.iter().enumerate() {
                let _ = writeln!(
                    output,
                    "| {} |",
                    row.iter()
                        .map(|c| c.replace('|', "\\|"))
                        .collect::<Vec<_>>()
                        .join(" | ")
                );
                if index == 0 {
                    let _ = writeln!(output, "| --- | {} |", vec!["---:"; row.len() - 1].join(" | "));
                }
            }
        }
    }
    output.push('\n');
}
