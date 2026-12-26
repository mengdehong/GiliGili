use super::distribution;
use serde_json::{Value, json};
use std::collections::BTreeSet;

type Bins = [u64; 26];

fn histogram(text: &str) -> Option<(u64, Bins)> {
    let process = text.split("Profile data in ms:").next()?;
    let field = |key: &str| {
        let mut items = process.lines().filter_map(|line| line.strip_prefix(key).map(str::trim));
        let value = items.next()?;
        items.next().is_none().then_some(value)
    };
    let since = field("Stats since:")?.strip_suffix("ns")?.parse().ok()?;
    let mut entries = field("GPU HISTOGRAM:")?.split_whitespace();
    let mut bins = [0; 26];
    for (i, bin) in bins.iter_mut().enumerate() {
        let (label, count) = entries.next()?.split_once("ms=")?;
        if label.parse::<usize>().ok()? != if i == 25 { 4950 } else { i + 1 } || count.len() > 12 {
            return None;
        }
        *bin = count.parse().ok()?;
    }
    entries.next().is_none().then_some((since, bins))
}

fn resources(text: &str) -> Value {
    let bytes = |key: &str| {
        let rest = text
            .match_indices(key)
            .find(|(i, _)| *i == 0 || text.as_bytes()[*i - 1] == b'\n')?
            .0
            + key.len();
        text[rest..].trim_start().split_once(" bytes,")?.0.parse::<u64>().ok()
    };
    let views = text.lines().find_map(|line| {
        line.strip_prefix("Total attached Views")?
            .trim()
            .strip_prefix(':')?
            .trim()
            .parse::<u32>()
            .ok()
    });
    json!({"gpu_bytes":bytes("Total GPU memory usage:"),"cpu_bytes":bytes("Total CPU memory usage:"),"attached_views":views})
}

#[derive(Default)]
pub(super) struct Frames {
    seen: BTreeSet<(u64, u64)>,
    latest: Option<u64>,
    histogram: Option<(u64, Bins)>,
}

impl Frames {
    pub(super) fn consume(&mut self, text: &str, hz: Option<f64>, baseline: bool) -> Value {
        let prior = std::mem::replace(&mut self.histogram, histogram(text));
        let delta = prior.zip(self.histogram).and_then(|((before, old), (after, new))| {
            if before != after || baseline {
                return None;
            }
            new.iter()
                .zip(old)
                .map(|(end, start)| end.checked_sub(start))
                .collect::<Option<Vec<_>>>()
        });
        let mut durations = Vec::new();
        let mut valid = 0;
        let mut classified = 0;
        let mut missed = 0;
        let mut bounds: Option<(u64, u64)> = None;
        let mut indexes = None;
        for line in text.lines().filter(|row| row.contains(',')) {
            let row: Vec<_> = line.split(',').map(str::trim).collect();
            let column = |name| row.iter().position(|s| *s == name);
            if let (Some(flags), Some(start), Some(end)) =
                (column("Flags"), column("IntendedVsync"), column("FrameCompleted"))
            {
                indexes = Some((flags, start, end, column("FrameDeadline"), column("FrameInterval")));
                continue;
            }
            let Some((flags, start, end, deadline, interval)) = indexes else {
                continue;
            };
            let number = |i: usize| row.get(i)?.parse::<u64>().ok();
            let (Some(0), Some(start), Some(end)) = (number(flags), number(start), number(end)) else {
                continue;
            };
            const LIMIT: u64 = 9_000_000_000_000_000_000;
            if start == 0 || start >= end || end >= LIMIT {
                continue;
            }
            valid += 1;
            let (lo, hi) = bounds.get_or_insert((start, start));
            *lo = (*lo).min(start);
            *hi = (*hi).max(start);
            if !self.seen.insert((start, end)) || baseline {
                continue;
            }
            durations.push((end - start) as f64 / 1e6);
            let budget = deadline
                .and_then(number)
                .filter(|&v| v > start && v < LIMIT)
                .map(|v| v - start)
                .or_else(|| interval.and_then(number).filter(|&v| v > 0))
                .map(|v| v as f64)
                .or_else(|| hz.map(|hz| 1e9 / hz));
            if let Some(budget) = budget {
                classified += 1;
                missed += u64::from((end - start) as f64 > budget);
            }
        }
        if self.seen.len() > 4096 {
            while self.seen.len() > 2048 {
                self.seen.pop_first();
            }
        }
        let disjoint = bounds.zip(self.latest).is_some_and(|((lo, _), previous)| lo > previous);
        if let Some((_, latest)) = bounds {
            self.latest = Some(latest);
        }
        json!({"new_frames":indexes.map(|_|durations.len()),"disjoint_ring_windows":disjoint,
            "frame_duration_ms":distribution(durations),"gpu_delta":delta,"hwui":resources(text),
            "missed_deadline_frames":(classified>0).then_some(missed),"deadline_classified_frames":classified,
            "ring_rows_available":valid})
    }
}

pub(super) fn gpu_summary(rows: &[Value]) -> Value {
    let mut counts = [0_u64; 26];
    let mut intervals = 0;
    for bins in rows
        .iter()
        .filter(|row| row["state_changed"] != true)
        .filter_map(|row| row["ui"]["gpu_delta"].as_array())
    {
        for (value, cell) in counts.iter_mut().zip(bins) {
            *value += cell.as_u64().unwrap_or_default();
        }
        intervals += 1;
    }
    if intervals == 0 {
        return Value::Null;
    }
    let total = counts.iter().sum::<u64>();
    let bound = |percent: u64| {
        let mut seen = 0;
        counts[..25]
            .iter()
            .position(|n| {
                seen += *n;
                total > 0 && u128::from(seen) * 100 >= u128::from(total) * u128::from(percent)
            })
            .map(|pos| pos + 1)
    };
    json!({"intervals":intervals,"samples":total,"at_least_25ms":counts[25],
        "p50_below_ms":bound(50),"p95_below_ms":bound(95)})
}
