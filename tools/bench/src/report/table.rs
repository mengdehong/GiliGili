use super::{
    Metric, Statistics, TargetAggregate,
    local::{GROUPS, PlaybackMetric},
};
use crate::scenarios::Scenario;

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
        Scenario::DanmakuMask => super::online::DANMAKU_GROUPS,
        Scenario::ColdStart => &[("", &ROWS), ("Chrome 首页导航", CHROME_PAGE)],
        Scenario::WarmStart => &[("", &ROWS)],
    }
}
