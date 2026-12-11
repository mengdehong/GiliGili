use super::{
    Format, ResultFile,
    table::{groups, method, section, trace_evidence},
};
use anyhow::{Result, ensure};
use std::fmt::Write;

#[derive(Debug, PartialEq)]
struct Delta {
    absolute: f64,
    ratio: Option<f64>,
}

fn delta(base: f64, next: f64) -> Delta {
    Delta {
        absolute: next - base,
        ratio: (base > 0.0 && next >= 0.0).then(|| next / base),
    }
}

pub fn compare(baseline: &ResultFile, candidate: &ResultFile, format: Format) -> Result<String> {
    let scenario = baseline.metadata.scenario;
    ensure!(scenario == candidate.metadata.scenario, "cannot compare different scenarios");
    let mut output = format!(
        "{}Compare {scenario}\n\n",
        if matches!(format, Format::Markdown) {
            "## "
        } else {
            ""
        }
    );
    if let Some((a, b)) = baseline
        .metadata
        .playback
        .as_ref()
        .zip(candidate.metadata.playback.as_ref())
    {
        if a.media.sha256 != b.media.sha256 {
            let _ = writeln!(output, "Media differs. Deltas include the media/encoding change.");
        }
        if (
            a.play_secs,
            a.play_warmup_secs,
            a.window_size,
            a.baseline_secs,
            a.xctrace,
            a.power_backend,
            a.guided,
        ) != (
            b.play_secs,
            b.play_warmup_secs,
            b.window_size,
            b.baseline_secs,
            b.xctrace,
            b.power_backend,
            b.guided,
        ) {
            let _ = writeln!(
                output,
                "Playback observation settings differ. Deltas are not strictly like-for-like."
            );
        }
    }
    if scenario == crate::scenarios::Scenario::OnlinePlay {
        let _ = writeln!(
            output,
            "Network, login, selected quality and codec are uncontrolled. Deltas are observational.\n"
        );
    }
    if baseline
        .metadata
        .chrome_startup
        .as_ref()
        .map(|c| (c.official_home, c.login_requested, c.login_source, c.mode))
        != candidate
            .metadata
            .chrome_startup
            .as_ref()
            .map(|c| (c.official_home, c.login_requested, c.login_source, c.mode))
        || baseline.metadata.startup_window_size != candidate.metadata.startup_window_size
    {
        let _ = writeln!(
            output,
            "Chrome startup website/profile or requested window dimensions differ. Deltas are not like-for-like.\n"
        );
    }
    let mut common = 0;
    for a in &baseline.aggregates {
        let Some(b) = candidate.aggregates.iter().find(|b| b.target == a.target) else {
            continue;
        };
        common += 1;
        let conditions = |result: &ResultFile| {
            result
                .measurements
                .runs
                .iter()
                .filter(|run| run.target == a.target)
                .filter_map(|run| {
                    let p = run.playback.as_ref()?;
                    let size = p.window.map_or_else(
                        || "no window".into(),
                        |w| format!("{}×{} px", w.width_px, w.height_px),
                    );
                    Some(format!("{} · {size}", method(p.open_method)))
                })
                .collect::<std::collections::BTreeSet<_>>()
        };
        let (before, after) = (conditions(baseline), conditions(candidate));
        if !before.is_empty() || !after.is_empty() {
            let alignment = if before == after {
                ""
            } else {
                " · actual open method or backing dimensions differ"
            };
            let _ = writeln!(
                output,
                "{} · {} → {}{alignment}\n",
                a.target,
                before.into_iter().collect::<Vec<_>>().join(", "),
                after.into_iter().collect::<Vec<_>>().join(", ")
            );
        }
        for &(group, metrics) in groups(scenario) {
            if !metrics
                .iter()
                .any(|row| row.lookup(a).is_some() || row.lookup(b).is_some())
            {
                continue;
            }
            let title = if group.is_empty() {
                a.target.to_string()
            } else {
                format!("{} · {group}", a.target)
            };
            let mut rows = vec![
                ["Metric", "Baseline", "Candidate", "Δ", "Ratio", "Change"]
                    .map(str::to_owned)
                    .to_vec(),
            ];
            for row in metrics {
                let (base, next) = (row.lookup(a), row.lookup(b));
                let precision = row.precision;
                let fmt = |v: Option<f64>| v.map_or("—".into(), |v| format!("{v:.precision$}"));
                let change = base.zip(next).map(|(a, b)| delta(a, b));
                let absolute = change
                    .as_ref()
                    .map_or("—".into(), |d| format!("{:+.precision$}", d.absolute));
                let ratio = change.and_then(|d| d.ratio);
                rows.push(vec![
                    row.label.into(),
                    fmt(base),
                    fmt(next),
                    absolute,
                    ratio.map_or("—".into(), |r| format!("{r:.3}×")),
                    ratio.map_or("—".into(), |r| format!("{:+.2}%", (r - 1.0) * 100.0)),
                ]);
            }
            section(&mut output, format, &title, &rows);
        }
        for (label, result) in [("Baseline", baseline), ("Candidate", candidate)] {
            for run in result.measurements.runs.iter().filter(|run| run.target == a.target) {
                let Some(trace) = run.playback.as_ref().and_then(|p| p.xctrace.as_ref()) else {
                    continue;
                };
                if trace.metal.is_some() || trace.unavailable_reason.is_some() {
                    let _ = writeln!(
                        output,
                        "{label} · {} · round {} · {}",
                        a.target,
                        run.round.unwrap_or_default(),
                        trace.template
                    );
                    if let Some(reason) = &trace.unavailable_reason {
                        let _ = writeln!(output, "  Trace unavailable · {reason}");
                    }
                    trace_evidence(&mut output, trace);
                    output.push('\n');
                }
            }
        }
    }
    ensure!(common > 0, "results have no matching targets");
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_signed_change_and_only_meaningful_ratios() {
        assert_eq!(delta(20.0, 15.0), Delta { absolute: -5.0, ratio: Some(0.75) });
        assert_eq!(delta(0.0, 2.0), Delta { absolute: 2.0, ratio: None });
        assert_eq!(delta(-2.0, -1.0), Delta { absolute: 1.0, ratio: None });
    }
}
