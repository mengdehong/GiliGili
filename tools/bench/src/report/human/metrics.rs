use super::{Column, Scene};
use crate::{
    fixtures::MediaMode,
    local::vision::OnsetMethod,
    local::{GpuOwner, PowerBackend},
    metrics::median,
    report::{
        Metric, RunRecord, table,
        local::{ExecutionMetric, PlaybackMetric as Local, PresentationMetric, PresentationScope},
        online::OnlineMetric as Online,
    },
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Measure {
    Recorded(Metric),
    MetalTotal,
}

const TARGET_GPU: Metric =
    Metric::Playback(Local::MetalExecution(GpuOwner::Target, ExecutionMetric::Time));
const WINDOW_GPU: Metric =
    Metric::Playback(Local::MetalExecution(GpuOwner::WindowServer, ExecutionMetric::Time));

#[derive(Clone, Copy)]
pub(super) struct MetricSpec {
    pub measure: Measure,
    pub label: &'static str,
    unit: Unit,
    pub lower: bool,
}

#[derive(Clone, Copy)]
enum Unit {
    Ms,
    MiB,
    Percent,
    Watts,
    Fps,
    MsPerSec,
    Count,
}

impl MetricSpec {
    pub fn format(self, value: f64) -> String {
        let (mut precision, suffix) = self.presentation();
        if matches!(self.unit, Unit::Count) && value.fract() != 0.0 {
            precision = 1;
        }
        let threshold = self.display_resolution();
        if value > 0.0 && value < threshold && !matches!(self.unit, Unit::Count) {
            return format!("<{}{suffix}", decimal(threshold, precision));
        }
        format!("{}{suffix}", decimal(value, precision))
    }

    fn presentation(self) -> (usize, &'static str) {
        match self.unit {
            Unit::Ms => (1, " ms"),
            Unit::MiB => (1, " MiB"),
            Unit::Percent => (2, "%"),
            Unit::Watts => (3, " W"),
            Unit::Fps => (2, " fps"),
            Unit::MsPerSec => (2, " ms/s"),
            Unit::Count => (0, ""),
        }
    }

    pub fn display_resolution(self) -> f64 {
        10.0_f64.powi(-(self.presentation().0 as i32))
    }

    pub fn percent_ratio(self, value: f64, base: f64) -> Option<f64> {
        if base < self.display_resolution() || (value != 0.0 && value < self.display_resolution()) {
            return None;
        }
        ratio(value, base)
    }

    pub fn delta(self, before: f64, after: f64) -> Option<String> {
        let value = finite(after - before)?;
        if value == 0.0 {
            return None;
        }
        let sign = if value < 0.0 { "−" } else { "+" };
        Some(format!("{sign}{}", self.format(value.abs())))
    }

    pub fn value(self, column: Column<'_>) -> Option<f64> {
        if !visible(self, column) {
            return None;
        }
        match self.measure {
            Measure::Recorded(metric) => {
                let row = table::groups(column.input.result.metadata.scenario)
                    .iter()
                    .flat_map(|(_, rows)| *rows)
                    .find(|row| row.metric == metric)?;
                recorded(row, column)
            }
            Measure::MetalTotal => {
                let (target, window) = metal_segments(column)?;
                finite(target + window)
            }
        }
    }

    pub fn per_run(self, run: &RunRecord) -> Option<f64> {
        match self.measure {
            Measure::Recorded(metric) => metric.read_run(run).and_then(finite),
            Measure::MetalTotal => finite(TARGET_GPU.read_run(run)? + WINDOW_GPU.read_run(run)?),
        }
    }
}

pub(super) fn recorded(row: &table::Row, column: Column<'_>) -> Option<f64> {
    let runs = || {
        median(
            column
                .runs()
                .filter_map(|run| row.metric.read_run(run).and_then(finite)),
        )
    };
    match row.metric {
        Metric::Playback(Local::FirstFrame | Local::MotionLock) => runs(),
        Metric::ChromeVisibleHomeMs | Metric::Playback(Local::FirstPaint) => {
            row.lookup(column.aggregate).and_then(finite).or_else(runs)
        }
        _ => row.lookup(column.aggregate).and_then(finite),
    }
}

fn visible(spec: MetricSpec, column: Column<'_>) -> bool {
    if spec.measure == FIRST_PAINT.measure {
        return motion_onset(column);
    }
    if matches!(
        spec.measure,
        Measure::Recorded(
            Metric::Playback(
                Local::CombinedPower
                    | Local::DeltaCombinedPower
                    | Local::DeltaCpuPower
                    | Local::DeltaGpuPower
            ) | Metric::Online(Online::SocPower)
        )
    ) {
        return !column.traced();
    }
    true
}

pub(super) fn motion_onset(column: Column<'_>) -> bool {
    column
        .runs()
        .filter_map(|run| run.playback.as_ref()?.visual.as_ref())
        .any(|v| !matches!(v.onset_method, OnsetMethod::CrcBarcodePts))
}

pub(super) fn finite(value: f64) -> Option<f64> {
    value.is_finite().then_some(value)
}

pub(super) fn decimal(value: f64, precision: usize) -> String {
    if value.abs() >= 1e12 {
        return format!("{value:.precision$e}");
    }
    let magnitude = format!("{:.precision$}", value.abs());
    let mut result = String::new();
    if value.is_sign_negative() && magnitude.bytes().any(|b| b.is_ascii_digit() && b != b'0') {
        result.push('−');
    }
    let (whole, fraction) = magnitude.split_once('.').unwrap_or((&magnitude, ""));
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            result.push(',');
        }
        result.push(digit);
    }
    if !fraction.is_empty() {
        result.push('.');
        result.push_str(fraction);
    }
    result
}

fn ratio(value: f64, base: f64) -> Option<f64> {
    if base > 0.0 && value >= 0.0 {
        finite(value / base)
    } else {
        None
    }
}

pub(super) fn percent_change(ratio: f64) -> Option<String> {
    let change = finite((ratio - 1.0) * 100.0)?;
    let magnitude = decimal(change.abs(), 1);
    let sign = if magnitude == "0.0" {
        ""
    } else if change < 0.0 {
        "−"
    } else {
        "+"
    };
    Some(format!("{sign}{magnitude}%"))
}

const fn metric(metric: Metric, label: &'static str, unit: Unit) -> MetricSpec {
    MetricSpec {
        measure: Measure::Recorded(metric),
        label,
        unit,
        lower: true,
    }
}

const fn local(metric_id: Local, label: &'static str, unit: Unit) -> MetricSpec {
    metric(Metric::Playback(metric_id), label, unit)
}

const fn online(metric_id: Online, label: &'static str, unit: Unit) -> MetricSpec {
    metric(Metric::Online(metric_id), label, unit)
}

const FIRST_WINDOW: MetricSpec = metric(Metric::TimeToWindowMs, "首窗可见", Unit::Ms);
const HOME_VISIBLE: MetricSpec = metric(Metric::ChromeVisibleHomeMs, "首页首个视频链接可见", Unit::Ms);
const START_FOOT: MetricSpec = metric(Metric::IdleSteadyFootprintMb, "稳态 Footprint", Unit::MiB);
const START_CPU: MetricSpec = metric(Metric::IdleCpuMedianPercent, "稳态 CPU", Unit::Percent);
const DELTA_FOOT: MetricSpec = metric(Metric::ChromeDeltaFootprintMb, "开页新增 Footprint", Unit::MiB);
const BLANK_FOOT: MetricSpec = metric(Metric::ChromeBlankFootprintMb, "空白页 Footprint", Unit::MiB);
const LOCAL_FOOT: MetricSpec = local(Local::SteadyFootprint, "稳态 Footprint", Unit::MiB);
const LOCAL_CPU: MetricSpec = local(Local::SteadyCpu, "稳态 CPU", Unit::Percent);
const LOCAL_GPU: MetricSpec = local(Local::GpuPower, "GPU 功耗", Unit::Watts);
const ONLINE_FOOT: MetricSpec = online(Online::SteadyFootprint, "稳态 Footprint", Unit::MiB);
const ONLINE_CPU: MetricSpec = online(Online::Cpu, "稳态 CPU", Unit::Percent);
const ONLINE_GPU: MetricSpec = online(Online::GpuPower, "GPU 功耗", Unit::Watts);
const ONLINE_PROCESS: MetricSpec = online(Online::PeakProcesses, "峰值进程数", Unit::Count);
const ONLINE_THREADS: MetricSpec = online(Online::PeakThreads, "峰值线程数", Unit::Count);
const ONLINE_SOC: MetricSpec = online(Online::SocPower, "CPU + GPU + ANE 功耗", Unit::Watts);
const LOCAL_SOC: MetricSpec = local(Local::CombinedPower, ONLINE_SOC.label, Unit::Watts);
const LOCAL_PEAK: MetricSpec = local(Local::PeakFootprint, "峰值 Footprint", Unit::MiB);
const FIRST_FRAME: MetricSpec = local(Local::FirstFrame, "首帧可见", Unit::Ms);
const FIRST_PAINT: MetricSpec = local(Local::FirstPaint, "首帧绘制（灰盒）", Unit::Ms);
const FPS: MetricSpec = MetricSpec {
    lower: false,
    ..local(Local::RenderedFps, "捕获视频帧率", Unit::Fps)
};
const HITCHES: MetricSpec = local(
    Local::Presentation(PresentationScope::Target, PresentationMetric::Hitches),
    "目标进程 Hitches",
    Unit::Count,
);
const METAL_SUM: MetricSpec = MetricSpec {
    measure: Measure::MetalTotal,
    label: "GPU 引擎时间合计",
    unit: Unit::Ms,
    lower: true,
};
const METAL_TARGET: MetricSpec = metric(TARGET_GPU, "目标进程树 GPU", Unit::Ms);
const METAL_WINDOW: MetricSpec = metric(WINDOW_GPU, "WindowServer GPU", Unit::Ms);

const START_CORE: &[MetricSpec] = &[
    START_FOOT,
    metric(Metric::PeakFootprintMb, "峰值 Footprint", Unit::MiB),
    metric(Metric::FootprintDedupMb, "去重 Footprint", Unit::MiB),
    START_CPU,
    metric(Metric::PeakProcessCount, "峰值进程数", Unit::Count),
    metric(Metric::PeakThreadCount, "峰值线程数", Unit::Count),
];

const LOCAL_CORE: &[MetricSpec] = &[
    FIRST_FRAME,
    FIRST_PAINT,
    LOCAL_FOOT,
    LOCAL_PEAK,
    local(Local::DedupFootprint, "去重 Footprint", Unit::MiB),
    LOCAL_CPU,
    LOCAL_GPU,
    HITCHES,
    FPS,
    local(Local::PeakProcesses, "峰值进程数", Unit::Count),
    local(Local::PeakThreads, "峰值线程数", Unit::Count),
];

const ONLINE_CORE: &[MetricSpec] = &[
    ONLINE_FOOT,
    online(Online::PeakFootprint, "峰值 Footprint", Unit::MiB),
    online(Online::DedupFootprint, "去重 Footprint", Unit::MiB),
    ONLINE_CPU,
    ONLINE_GPU,
    ONLINE_SOC,
    ONLINE_PROCESS,
    ONLINE_THREADS,
];

const FRAGMENT: MetricSpec = metric(
    Metric::Playback(Local::MetalFragment(GpuOwner::Target)),
    "App Fragment",
    Unit::Ms,
);
const APP_HITCH: MetricSpec = metric(
    Metric::Playback(Local::Presentation(PresentationScope::Target, PresentationMetric::HitchRatio)),
    "App Hitch Ratio",
    Unit::MsPerSec,
);
const DISPLAY_HITCH: MetricSpec = metric(
    Metric::Playback(Local::Presentation(
        PresentationScope::Display,
        PresentationMetric::HitchRatio,
    )),
    "Display Hitch Ratio",
    Unit::MsPerSec,
);

pub(super) fn core(scene: Scene) -> impl Iterator<Item = MetricSpec> {
    let (prefix, remaining): (&[_], &[_]) = match scene {
        Scene::Cold | Scene::Warm => (&[FIRST_WINDOW], START_CORE),
        Scene::ChromeCold => (&[HOME_VISIBLE, FIRST_WINDOW], START_CORE),
        Scene::ChromeResident => (&[HOME_VISIBLE, DELTA_FOOT, BLANK_FOOT], START_CORE),
        Scene::Local { .. } => (LOCAL_CORE, &[]),
        Scene::Metal { .. } => (
            &[
                METAL_SUM,
                METAL_TARGET,
                METAL_WINDOW,
                LOCAL_GPU,
                LOCAL_FOOT,
                LOCAL_PEAK,
                LOCAL_CPU,
            ],
            &[],
        ),
        Scene::DanmakuMask(crate::local::TraceMode::Metal) => {
            (&[METAL_SUM, METAL_TARGET, FRAGMENT, METAL_WINDOW, ONLINE_GPU], ONLINE_CORE)
        }
        Scene::DanmakuMask(crate::local::TraceMode::Hitches) => {
            (&[APP_HITCH, DISPLAY_HITCH, ONLINE_GPU], ONLINE_CORE)
        }
        Scene::Online { .. } | Scene::DanmakuMask(_) => (ONLINE_CORE, &[]),
    };
    prefix.iter().chain(remaining).copied()
}

pub(super) fn charts(scene: Scene) -> &'static [MetricSpec] {
    match scene {
        Scene::Cold | Scene::Warm => &[FIRST_WINDOW, START_FOOT],
        Scene::ChromeCold => &[HOME_VISIBLE, FIRST_WINDOW, START_FOOT],
        Scene::ChromeResident => &[HOME_VISIBLE, START_FOOT, DELTA_FOOT],
        Scene::Local { .. } => &[LOCAL_FOOT, LOCAL_CPU, LOCAL_GPU],
        Scene::Metal { .. } => &[METAL_SUM],
        Scene::DanmakuMask(crate::local::TraceMode::Metal) => &[METAL_SUM],
        Scene::DanmakuMask(crate::local::TraceMode::Hitches) => &[APP_HITCH, DISPLAY_HITCH],
        Scene::Online { .. } | Scene::DanmakuMask(_) => &[ONLINE_FOOT, ONLINE_CPU, ONLINE_GPU],
    }
}

pub(super) fn highlights(
    scene: Scene,
    comparable_first_frame: impl FnOnce() -> bool,
) -> &'static [MetricSpec] {
    match scene {
        Scene::Cold | Scene::Warm => &[FIRST_WINDOW, START_FOOT, START_CPU],
        Scene::ChromeCold => &[HOME_VISIBLE, FIRST_WINDOW, START_FOOT],
        Scene::ChromeResident => &[HOME_VISIBLE, DELTA_FOOT, START_FOOT],
        Scene::Local { .. } if comparable_first_frame() => {
            &[LOCAL_FOOT, LOCAL_CPU, LOCAL_GPU, FIRST_FRAME]
        }
        Scene::Local { .. } => &[LOCAL_FOOT, LOCAL_CPU, LOCAL_GPU, LOCAL_SOC],
        Scene::Metal { .. } => &[METAL_SUM, METAL_TARGET, METAL_WINDOW, LOCAL_GPU],
        Scene::DanmakuMask(crate::local::TraceMode::Metal) => &[METAL_TARGET, FRAGMENT, METAL_WINDOW],
        Scene::DanmakuMask(crate::local::TraceMode::Hitches) => &[APP_HITCH, DISPLAY_HITCH],
        Scene::Online { .. } | Scene::DanmakuMask(_) => {
            &[ONLINE_FOOT, ONLINE_CPU, ONLINE_GPU, ONLINE_SOC]
        }
    }
}

pub(super) fn comparable_first_frame(columns: &[Column<'_>]) -> bool {
    let mut shared_method = None;
    columns.iter().copied().all(|column| {
        if motion_onset(column)
            || !column
                .input
                .result
                .metadata
                .playback
                .as_ref()
                .is_some_and(|config| matches!(config.media.mode, MediaMode::Stamped { .. }))
        {
            return false;
        }
        let mut methods = column.runs().filter_map(|run| {
            run.playback
                .as_ref()
                .filter(|p| p.failure.is_none())
                .map(|p| p.open_method)
        });
        let Some(first) = methods.next() else { return false };
        first == *shared_method.get_or_insert(first) && methods.all(|method| method == first)
    })
}

pub(super) fn metal_segments(column: Column<'_>) -> Option<(f64, f64)> {
    let target = METAL_TARGET.value(column)?;
    let window = METAL_WINDOW.value(column)?;
    (target >= 0.0 && window >= 0.0).then_some((target, window))
}

pub(super) fn is_gpu_power(spec: MetricSpec) -> bool {
    matches!(
        spec.measure,
        Measure::Recorded(Metric::Playback(Local::GpuPower) | Metric::Online(Online::GpuPower))
    )
}

pub(super) fn power_backend(column: Column<'_>) -> Option<PowerBackend> {
    let mut backends = column.runs().filter_map(|run| {
        let power = run
            .playback
            .as_ref()
            .filter(|p| p.failure.is_none())
            .map(|p| &p.power)
            .or_else(|| run.online.as_ref().filter(|p| p.failure.is_none()).map(|p| &p.power))?;
        power.steady.gpu_power_w.and(power.backend)
    });
    let first = backends.next()?;
    backends.all(|backend| backend == first).then_some(first)
}
