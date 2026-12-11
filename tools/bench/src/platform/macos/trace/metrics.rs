use super::xml;
use crate::local::{
    GpuExecution, GpuOwner, HitchTrace, IntervalStats, MetalTrace, TraceWindow,
    vision::{NS_PER_MS, NS_PER_SEC},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    ops::Range,
    path::Path,
};

pub fn window(path: &Path, host: Range<u64>, duration: u64) -> Result<TraceWindow> {
    let mut epoch = None;
    xml::rows(path, "time-info", |row| {
        let [numer, denom] = row.cell("timebase-info")?.timebase.as_slice() else {
            anyhow::bail!("invalid Mach clock timebase");
        };
        ensure!(*numer > 0 && *denom > 0, "invalid Mach clock timebase");
        let ticks = row.number("mabs-epoch")?;
        let nanos = u64::try_from(u128::from(ticks) * u128::from(*numer) / u128::from(*denom))?;
        ensure!(epoch.is_none_or(|e| e == nanos), "ambiguous trace clock epoch");
        epoch = Some(nanos);
        Ok(())
    })?;
    let epoch = epoch.context("missing xctrace Mach clock epoch")?;
    let start_ns = host
        .start
        .checked_sub(epoch)
        .context("trace started after steady playback began")?;
    let end_ns = host
        .end
        .checked_sub(epoch)
        .context("trace steady window ended before recording began")?;
    ensure!(
        start_ns < end_ns && end_ns <= duration,
        "trace ({duration} ns) does not cover the full steady window ({start_ns}..{end_ns} ns)"
    );
    Ok(TraceWindow { start_ns, end_ns, recording_duration_ns: duration })
}

fn stats(values: &mut [u64]) -> IntervalStats {
    values.sort_unstable();
    let q = |p: usize| {
        values
            .get((values.len() * p).div_ceil(100).saturating_sub(1))
            .map(|n| ms(*n))
    };
    IntervalStats { p50_ms: q(50), p95_ms: q(95), max_ms: q(100) }
}

fn ms(nanos: u64) -> f64 {
    nanos as f64 / NS_PER_MS
}

fn overlap(range: &Range<u64>, start: u64, length: u64) -> u64 {
    range
        .end
        .min(start.saturating_add(length))
        .saturating_sub(range.start.max(start))
}

#[derive(Default)]
struct Engine {
    durations: Vec<u64>,
    channels: BTreeMap<String, u64>,
}

pub fn metal(directory: &Path, range: Range<u64>, targets: &HashSet<i32>) -> Result<MetalTrace> {
    let mut compositor = BTreeSet::new();
    xml::rows(
        &directory.join("metal-known-compositor-process.xml"),
        "metal-known-compositor-process",
        |row| {
            if row.label("compositor-name")? == "WindowServer" {
                compositor.insert(i32::try_from(row.number("pid")?)?);
            }
            Ok(())
        },
    )?;
    ensure!(!compositor.is_empty(), "trace did not identify a WindowServer PID");
    let mut engines = BTreeMap::<GpuOwner, Engine>::new();
    xml::rows(&directory.join("metal-gpu-intervals.xml"), "metal-gpu-intervals", |row| {
        if row.number("event-depth")? != 0 || row.label("state")? != "Active" {
            return Ok(());
        }
        let length = overlap(&range, row.number("start")?, row.number("duration")?);
        if length == 0 {
            return Ok(());
        }
        let owner = match row.pid()? {
            Some(pid) if targets.contains(&pid) => GpuOwner::Target,
            Some(pid) if compositor.contains(&pid) => GpuOwner::WindowServer,
            Some(_) => GpuOwner::Other,
            None => GpuOwner::Unattributed,
        };
        let engine = engines.entry(owner).or_default();
        engine.durations.push(length);
        *engine.channels.entry(row.label("channel-name")?.into()).or_default() += length;
        Ok(())
    })?;
    let total_ns: u64 = engines.values().flat_map(|engine| &engine.durations).sum();
    ensure!(total_ns > 0, "no top-level active GPU intervals in the steady window");
    let execution = [
        GpuOwner::Target,
        GpuOwner::WindowServer,
        GpuOwner::Other,
        GpuOwner::Unattributed,
    ]
    .into_iter()
    .map(|owner| {
        let mut engine = engines.remove(&owner).unwrap_or_default();
        let nanos = engine.durations.iter().sum::<u64>();
        (
            owner,
            GpuExecution {
                intervals: engine.durations.len(),
                engine_time_ms: ms(nanos),
                share_pct: Some(nanos as f64 / total_ns as f64 * 100.0),
                interval_ms: stats(&mut engine.durations),
                engine_time_ms_by_channel: engine
                    .channels
                    .into_iter()
                    .map(|(key, ns)| (key, ms(ns)))
                    .collect(),
            },
        )
    })
    .collect();
    let mut commands = Vec::new();
    xml::rows(
        &directory.join("metal-application-command-buffer-submissions.xml"),
        "metal-application-command-buffer-submissions",
        |row| {
            if row.pid()?.is_some_and(|pid| targets.contains(&pid))
                && row.label("event-type")? == "CommandBufferSubmission"
                && range.contains(&row.number("start")?)
            {
                commands.push(row.number("duration")?);
            }
            Ok(())
        },
    )?;
    let mut labels = BTreeMap::new();
    xml::rows(
        &directory.join("metal-application-encoders-list.xml"),
        "metal-application-encoders-list",
        |row| {
            if row.pid()?.is_some_and(|pid| targets.contains(&pid))
                && range.contains(&row.number("start")?)
            {
                let label = row.label("encoder-label")?;
                if !label.is_empty() {
                    *labels.entry(label.into()).or_default() += 1;
                }
            }
            Ok(())
        },
    )?;
    let mut formats = BTreeMap::new();
    xml::rows(
        &directory.join("metal-io-surface-access.xml"),
        "metal-io-surface-access",
        |row| {
            if row.pid()?.is_some_and(|pid| targets.contains(&pid))
                && range.contains(&row.number("timestamp")?)
            {
                let format = row.label("pixel-format")?;
                if !format.is_empty() {
                    let width = row.number("width")?;
                    let height = row.number("height")?;
                    *formats.entry(format!("{format} {width}x{height}")).or_default() += 1;
                }
            }
            Ok(())
        },
    )?;
    Ok(MetalTrace {
        window_server_pids: compositor.into_iter().collect(),
        execution,
        target_command_submissions: commands.len() as u64,
        target_command_interval_ms: stats(&mut commands),
        target_encoder_labels: labels,
        target_surface_formats: formats,
    })
}

#[derive(Eq, Hash, PartialEq)]
struct Swap {
    id: u64,
    surface: u64,
}

impl Swap {
    fn from_row(row: &xml::Row<'_>) -> Result<Self> {
        Ok(Self {
            id: row.number("swap-id")?,
            surface: row.number("surface-id")?,
        })
    }
}

pub fn hitches(directory: &Path, range: Range<u64>, targets: &HashSet<i32>) -> Result<HitchTrace> {
    let mut target_swaps = HashSet::new();
    xml::rows(&directory.join("hitches-updates.xml"), "hitches-updates", |row| {
        if row.pid()?.is_some_and(|pid| targets.contains(&pid)) {
            let swap = Swap::from_row(&row)?;
            target_swaps.insert((row.label("display")?.to_owned(), swap));
        }
        Ok(())
    })?;
    let mut presented = HashSet::new();
    xml::rows(&directory.join("display-surface-swap.xml"), "display-surface-swap", |row| {
        if range.contains(&row.number("timestamp")?) {
            presented.insert(Swap::from_row(&row)?);
        }
        Ok(())
    })?;
    let mut display_frames = Vec::new();
    let mut target_frames = Vec::new();
    let mut seen = HashSet::new();
    xml::rows(
        &directory.join("hitches-frame-lifetimes.xml"),
        "hitches-frame-lifetimes",
        |row| {
            let swap = Swap::from_row(&row)?;
            if presented.contains(&swap) {
                let key = (row.label("display")?.to_owned(), swap);
                let duration = row.number("duration")?;
                if seen.insert((key.0.clone(), key.1.id, key.1.surface)) {
                    display_frames.push(duration);
                    if target_swaps.contains(&key) {
                        target_frames.push(duration);
                    }
                }
            }
            Ok(())
        },
    )?;
    ensure!(
        !display_frames.is_empty(),
        "no displayed swap matched the Animation Hitches lifecycle table in steady playback"
    );
    let mut target_hitches = Vec::new();
    let mut display_hitches = Vec::new();
    xml::rows(&directory.join("hitches.xml"), "hitches", |row| {
        let ns = overlap(&range, row.number("start")?, row.number("duration")?);
        if ns > 0 {
            display_hitches.push(ns);
            if row.pid()?.is_some_and(|pid| targets.contains(&pid)) {
                target_hitches.push(ns);
            }
        }
        Ok(())
    })?;
    let seconds = (range.end - range.start) as f64 / NS_PER_SEC as f64;
    let total = |items: &[u64]| ms(items.iter().sum());
    Ok(HitchTrace {
        target_presented_frame_count: target_frames.len(),
        target_frame_lifetime_ms: stats(&mut target_frames),
        display_presented_frame_count: display_frames.len(),
        display_frame_lifetime_ms: stats(&mut display_frames),
        target_hitch_count: target_hitches.len(),
        target_hitch_total_ms: total(&target_hitches),
        target_hitch_ratio_ms_per_sec: total(&target_hitches) / seconds,
        target_max_hitch_ms: target_hitches.into_iter().max().map(ms),
        display_hitch_count: display_hitches.len(),
        display_hitch_total_ms: total(&display_hitches),
        display_hitch_ratio_ms_per_sec: total(&display_hitches) / seconds,
        display_max_hitch_ms: display_hitches.into_iter().max().map(ms),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_gpu_and_hitch_time_to_steady_window() {
        assert_eq!(overlap(&(10..20), 8, 5), 3);
        assert_eq!(overlap(&(10..20), 18, 5), 2);
        assert_eq!(overlap(&(10..20), 20, 5), 0);
        assert_eq!(overlap(&(10..20), 7, 20), 10);
    }

    #[test]
    fn aligns_mach_epoch_and_rejects_partial_recordings() -> Result<()> {
        use std::io::Write;
        let mut time_info = tempfile::NamedTempFile::new()?;
        time_info.write_all(br#"<trace-query-result><node><schema name="time-info">
          <col><mnemonic>mabs-epoch</mnemonic></col><col><mnemonic>timebase-info</mnemonic></col>
          </schema><row><mach-absolute-time>300</mach-absolute-time><mach-timebase-info>
          <mach-timebase-info-field>125</mach-timebase-info-field><mach-timebase-info-field>3</mach-timebase-info-field>
          </mach-timebase-info></row></node></trace-query-result>"#)?;
        let steady = window(time_info.path(), 12_520..12_540, 42)?;
        assert_eq!((steady.start_ns, steady.end_ns), (20, 40));
        assert!(window(time_info.path(), 12_499..12_520, 42).is_err());
        assert!(window(time_info.path(), 12_520..12_543, 42).is_err());
        Ok(())
    }

    #[test]
    fn absent_lifetimes_are_not_zero_duration() {
        assert_eq!(stats(&mut []).p95_ms, None);
        let mut intervals = [3_000_000, 9_000_000, 1_000_000];
        let summary = stats(&mut intervals);
        assert_eq!(
            (summary.p50_ms, summary.p95_ms, summary.max_ms),
            (Some(3.0), Some(9.0), Some(9.0))
        );
    }
}
