mod danmaku;
mod html;
mod markdown;
mod metrics;
mod paths;
mod scope;
mod svg;

#[cfg(test)]
pub(super) mod tests;

use super::{ResultFile, RunRecord, TargetAggregate, table};
use crate::{
    adapters::{ChromeStartupMode, TargetName},
    scenarios::Scenario,
};
use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use metrics::{Measure, MetricSpec, finite, percent_change};
use std::{
    fmt::Write as _,
    io::{self, Write as _},
    path::Path,
};

const CORE_LIMIT: usize = 8;
const DETAIL_LABEL: &str = "逐轮与采集明细";
const METHOD: &str = "常规指标取各轮中位数，峰值取各轮峰值中位数。CPU 占比以单核满载为 100%，按实际墙钟时间归一化。倍数以首列为基准，— 表示无数据。";
const MISSING: &str = "—";

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum Format {
    Table,
    Markdown,
    Html,
}

#[derive(Clone, Copy)]
pub struct Input<'a> {
    pub result: &'a ResultFile,
    pub path: &'a Path,
    pub output: Option<&'a Path>,
}

pub fn render(input: Input<'_>, format: Format) -> String {
    let panel = Panel::single(input);
    let subjects = panel.targets();
    let title = format!("{} · {subjects}", panel.title);
    render_page(Page::new(title, vec![panel], PageKind::Single), format)
}

pub fn render_suite(inputs: &[Input<'_>], title: Option<&str>, format: Format) -> Result<String> {
    ensure!(inputs.len() >= 2, "--suite requires at least two results");
    ensure!(format != Format::Table, "--suite supports markdown or html");
    let panels = inputs.iter().copied().map(Panel::single).collect();
    let title = title.unwrap_or("桌面性能总览").to_owned();
    Ok(render_page(Page::new(title, panels, PageKind::Suite), format))
}

pub fn render_comparison(baseline: Input<'_>, candidate: Input<'_>, format: Format) -> Result<String> {
    let scenario = baseline.result.metadata.scenario;
    ensure!(
        scenario == candidate.result.metadata.scenario,
        "cannot compare different scenarios"
    );
    let panels: Vec<_> = baseline
        .result
        .aggregates
        .iter()
        .filter_map(|base| {
            let next = candidate
                .result
                .aggregates
                .iter()
                .find(|agg| agg.target == base.target)?;
            Some(Panel::comparison(baseline, base, candidate, next))
        })
        .collect();
    ensure!(!panels.is_empty(), "results have no matching targets");
    let base_scene = Scene::detect(baseline.result);
    let next_scene = Scene::detect(candidate.result);
    let scene = if base_scene == next_scene {
        base_scene.title().to_owned()
    } else {
        format!("{} → {}", base_scene.title(), next_scene.title())
    };
    let title = format!(
        "{scene} · 版本对照 · {}",
        panels
            .iter()
            .map(|panel| panel.title.as_str())
            .collect::<Vec<_>>()
            .join(" / ")
    );
    Ok(render_page(Page::new(title, panels, PageKind::Comparison), format))
}

pub fn write(output: &str, destination: Option<&Path>, sources: &[&Path]) -> Result<()> {
    let Some(path) = destination else {
        return Ok(io::stdout().lock().write_all(output.as_bytes())?);
    };
    if let Ok(existing) = path.canonicalize() {
        ensure!(
            !sources
                .iter()
                .any(|source| source.canonicalize().is_ok_and(|source| source == existing)),
            "report output must not overwrite an input result: {}",
            path.display()
        );
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("prepare {}", path.display()))?;
    file.write_all(output.as_bytes())
        .with_context(|| format!("write {}", path.display()))?;
    file.persist(path)
        .with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Scene {
    Cold,
    Warm,
    ChromeCold,
    ChromeResident,
    Local { same_stream: bool },
    Metal { same_stream: bool },
    Online { observed_4k: bool },
    DanmakuMask(crate::local::TraceMode),
}

impl Scene {
    fn detect(result: &ResultFile) -> Self {
        match result.metadata.scenario {
            Scenario::ColdStart => match result.metadata.chrome_startup.as_ref().map(|c| c.mode) {
                Some(ChromeStartupMode::RealProfileCold) => Self::ChromeCold,
                Some(ChromeStartupMode::ResidentTabOpen) => Self::ChromeResident,
                _ => Self::Cold,
            },
            Scenario::WarmStart => Self::Warm,
            Scenario::Local4kPlay => {
                let same_stream = scope::matched_media(result);
                let traced = result.measurements.runs.iter().any(|run| {
                    run.playback
                        .as_ref()
                        .and_then(|p| p.xctrace.as_ref())
                        .is_some_and(|trace| trace.metal.is_some())
                }) || result.aggregates.iter().any(|target| {
                    target.metrics.iter().any(|row| {
                        matches!(
                            row.metric,
                            super::Metric::Playback(super::local::PlaybackMetric::MetalExecution(_, _))
                        ) && row.stats.is_some()
                    })
                });
                if traced {
                    Self::Metal { same_stream }
                } else {
                    Self::Local { same_stream }
                }
            }
            Scenario::OnlinePlay => Self::Online { observed_4k: scope::observed_4k(result) },
            Scenario::DanmakuMask => Self::DanmakuMask(
                result
                    .metadata
                    .online
                    .as_ref()
                    .and_then(|p| p.danmaku_mask.as_ref())
                    .map_or(crate::local::TraceMode::None, |p| p.xctrace),
            ),
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Cold => "进程冷启动",
            Self::Warm => "热缓存重启",
            Self::ChromeCold => "Chrome 真实 Profile 冷启",
            Self::ChromeResident => "Chrome 常驻开页",
            Self::Local { same_stream: true } => "逐比特同码流 4K 播放",
            Self::Local { same_stream: false } => "本地 4K 播放",
            Self::Metal { same_stream: true } => "同码流 4K · Metal 归因",
            Self::Metal { same_stream: false } => "4K 播放 · Metal 归因",
            Self::Online { observed_4k: true } => "4K 在线播放",
            Self::Online { observed_4k: false } => "在线播放",
            Self::DanmakuMask(crate::local::TraceMode::Metal) => "弹幕防挡 · Metal 归因",
            Self::DanmakuMask(crate::local::TraceMode::Hitches) => "弹幕防挡 · Animation Hitches",
            Self::DanmakuMask(_) => "高密度弹幕与智能防挡",
        }
    }

    fn panel_title(self, result: &ResultFile) -> String {
        let Some(playback) = &result.metadata.playback else {
            return self.title().into();
        };
        let Some(label) = playback.media.stream_label() else {
            return self.title().into();
        };
        let mode = result
            .metadata
            .viewport
            .as_ref()
            .map_or(crate::viewport::Mode::Windowed, |p| p.viewport_mode);
        let trace = match playback.xctrace {
            crate::local::TraceMode::Metal => " · Metal",
            crate::local::TraceMode::Hitches => " · Animation Hitches",
            _ => "",
        };
        let viewport = if mode == crate::viewport::Mode::Fullscreen {
            "真全屏"
        } else {
            mode.label()
        };
        format!("{label} · 4K{:.0} {viewport}{trace}", playback.media.source_rate.fps())
    }

    fn family(self) -> Family {
        match self {
            Self::Cold | Self::Warm | Self::ChromeCold | Self::ChromeResident => Family::Startup,
            Self::Local { .. } => Family::Local,
            Self::Metal { .. } => Family::Metal,
            Self::Online { .. } | Self::DanmakuMask(_) => Family::Online,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Family {
    Startup,
    Local,
    Metal,
    Online,
}

#[derive(Clone, Copy)]
struct Column<'a> {
    input: Input<'a>,
    aggregate: &'a TargetAggregate,
    version: Option<Version>,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Version {
    Baseline,
    Candidate,
}

impl<'a> Column<'a> {
    fn target(self) -> TargetName {
        self.aggregate.target
    }

    fn label(self) -> &'static str {
        match self.version {
            Some(Version::Baseline) => "基准",
            Some(Version::Candidate) => "候选",
            None => target_label(self.target()),
        }
    }

    fn runs(self) -> impl Iterator<Item = &'a RunRecord> {
        self.input
            .result
            .measurements
            .runs
            .iter()
            .filter(move |run| run.target == self.target())
    }

    fn traced(self) -> bool {
        use crate::local::TraceMode;
        let metadata = &self.input.result.metadata;
        let mode = metadata
            .playback
            .as_ref()
            .map(|p| p.xctrace)
            .or_else(|| Some(metadata.online.as_ref()?.danmaku_mask.as_ref()?.xctrace));
        matches!(mode, Some(TraceMode::Metal | TraceMode::Hitches))
            || self.runs().any(|run| {
                run.playback.as_ref().is_some_and(|p| p.xctrace.is_some())
                    || run.online.as_ref().is_some_and(|p| p.xctrace.is_some())
            })
    }

    fn incomplete(self) -> Option<String> {
        let failed = self.runs().filter(|run| failure(run).is_some()).count();
        let measured = self.aggregate.run_count.saturating_sub(failed);
        let planned = self.input.result.metadata.parameters.runs as usize;
        (measured < planned).then(|| format!("{measured}/{planned} 轮"))
    }
}

fn target_label(target: TargetName) -> &'static str {
    match target {
        TargetName::Giligili => "GiliGili",
        TargetName::Bilibili => "哔哩哔哩",
        TargetName::Chrome => "Chrome",
        TargetName::Piliplus => "PiliPlus",
        TargetName::Safari => "Safari",
        TargetName::Custom => "Custom",
    }
}

fn failure(run: &RunRecord) -> Option<&str> {
    run.playback
        .as_ref()
        .and_then(|p| p.failure.as_deref())
        .or_else(|| run.online.as_ref().and_then(|p| p.failure.as_deref()))
}

struct Panel<'a> {
    scene: Scene,
    title: String,
    columns: Vec<Column<'a>>,
    environment: scope::EnvironmentLine,
    primary: Vec<MetricSpec>,
    charts: Vec<MetricSpec>,
    scope: Vec<String>,
    comparison: bool,
}

impl<'a> Panel<'a> {
    fn single(input: Input<'a>) -> Self {
        let scene = Scene::detect(input.result);
        let columns = input
            .result
            .aggregates
            .iter()
            .map(|aggregate| Column { input, aggregate, version: None })
            .collect();
        Self::new(
            scene,
            scene.panel_title(input.result),
            columns,
            scope::EnvironmentLine::from_result(input.result),
            None,
        )
    }

    fn comparison(
        baseline: Input<'a>,
        base: &'a TargetAggregate,
        candidate: Input<'a>,
        next: &'a TargetAggregate,
    ) -> Self {
        let scene = Scene::detect(candidate.result);
        Self::new(
            scene,
            target_label(base.target).into(),
            vec![
                Column {
                    input: baseline,
                    aggregate: base,
                    version: Some(Version::Baseline),
                },
                Column {
                    input: candidate,
                    aggregate: next,
                    version: Some(Version::Candidate),
                },
            ],
            scope::EnvironmentLine::comparison(baseline.result, candidate.result),
            Some(Scene::detect(baseline.result)),
        )
    }

    fn new(
        scene: Scene,
        title: String,
        columns: Vec<Column<'a>>,
        environment: scope::EnvironmentLine,
        baseline: Option<Scene>,
    ) -> Self {
        let comparison = baseline.is_some();
        let has = |spec: &MetricSpec| columns.iter().copied().any(|column| spec.value(column).is_some());
        let collect = |choices: &mut dyn Iterator<Item = MetricSpec>, limit| {
            let mut selected: Vec<MetricSpec> = Vec::new();
            for spec in choices.filter(has) {
                if selected.iter().any(|row| row.measure == spec.measure) {
                    continue;
                }
                selected.push(spec);
                if selected.len() == limit {
                    break;
                }
            }
            selected
        };
        let primary = collect(
            &mut metrics::core(scene).chain(baseline.into_iter().flat_map(metrics::core)),
            CORE_LIMIT,
        );
        let charts = collect(
            &mut metrics::charts(scene)
                .iter()
                .copied()
                .chain(baseline.into_iter().flat_map(metrics::charts).copied())
                .filter(|spec| columns.len() > 1 || spec.measure == Measure::MetalTotal),
            3,
        );
        let scope = scope::notes(scene, baseline, &columns);
        let mut panel = Self {
            scene,
            title,
            columns,
            environment,
            primary,
            charts,
            scope,
            comparison,
        };
        if let Some(status) = danmaku::statuses(&panel) {
            panel.scope.insert(1.min(panel.scope.len()), status);
        }
        panel
    }

    fn targets(&self) -> String {
        self.columns
            .iter()
            .map(|column| column.label())
            .collect::<Vec<_>>()
            .join(" / ")
    }

    fn base(&self, metric: MetricSpec) -> Option<f64> {
        metric.value(*self.columns.first()?)
    }

    fn ratio(&self, spec: MetricSpec, column: usize, value: f64) -> Option<f64> {
        if column == 0 || !self.ratio_is_comparable(spec, column) {
            return None;
        }
        spec.percent_ratio(value, self.base(spec)?)
    }

    fn multiple(&self, spec: MetricSpec, column: usize, value: f64) -> Option<String> {
        let multiple = metrics::decimal(self.ratio(spec, column, value)?, 2);
        (multiple != "1.00").then(|| format!("{multiple}×"))
    }

    fn change(&self, spec: MetricSpec, column: usize, value: f64) -> Option<String> {
        if column == 0 || !self.ratio_is_comparable(spec, column) {
            return None;
        }
        let percent = self.ratio(spec, column, value).and_then(percent_change);
        if percent.as_deref().is_some_and(|text| text != "0.0%") {
            return percent;
        }
        self.comparison.then(|| spec.delta(self.base(spec)?, value)).flatten()
    }

    fn ratio_is_comparable(&self, spec: MetricSpec, column: usize) -> bool {
        if matches!(self.scene, Scene::DanmakuMask(_)) && !danmaku::comparable(self, column) {
            return false;
        }
        if matches!(
            spec.measure,
            Measure::Recorded(super::Metric::TimeToWindowMs | super::Metric::ChromeVisibleHomeMs)
        ) {
            let timing = |column: Column<'_>| {
                column
                    .input
                    .result
                    .metadata
                    .chrome_startup
                    .as_ref()
                    .filter(|_| column.target() == TargetName::Chrome)
                    .map(|config| {
                        (
                            config.mode,
                            config.login_source == crate::adapters::ChromeLoginSource::CookieFile,
                        )
                    })
            };
            let first = timing(self.columns[0]);
            let other = timing(self.columns[column]);
            if self.comparison {
                if first != other {
                    return false;
                }
            } else if first.is_some_and(|(_, cookie)| cookie) != other.is_some_and(|(_, cookie)| cookie)
            {
                return false;
            }
        }
        if metrics::is_gpu_power(spec)
            && let (Some(first), Some(other)) = (
                metrics::power_backend(self.columns[0]),
                metrics::power_backend(self.columns[column]),
            )
            && first != other
        {
            return false;
        }
        true
    }

    fn cards(&self) -> impl Iterator<Item = Card> + '_ {
        let anchor = usize::from(self.comparison);
        let column = self.columns[anchor];
        metrics::highlights(self.scene, || metrics::comparable_first_frame(&self.columns))
            .iter()
            .copied()
            .filter_map(move |metric| {
                let value = metric.value(column)?;
                let comparison = if self.comparison {
                    self.change(metric, anchor, value)
                        .map(|change| format!("{change} vs 基准"))
                } else {
                    self.columns.iter().copied().enumerate().skip(1).find_map(|(i, other)| {
                        if !self.ratio_is_comparable(metric, i) {
                            return None;
                        }
                        let change = percent_change(metric.percent_ratio(value, metric.value(other)?)?)?;
                        if change == "0.0%" {
                            return None;
                        }
                        Some(format!("{change} vs {}", other.label()))
                    })
                };
                Some(Card {
                    label: metric.label,
                    value: metric.format(value),
                    target: if self.comparison {
                        format!("{} · 候选", self.title)
                    } else {
                        column.label().into()
                    },
                    comparison,
                    tone: svg::tone(column.target()),
                })
            })
    }

    fn core_table(&self) -> Table {
        Table {
            headers: self.headers(),
            rows: self.primary.iter().map(|&spec| self.metric_row(spec)).collect(),
        }
    }

    fn comparison_deltas(&self) -> Option<Table> {
        if !self.comparison {
            return None;
        }
        let rows = self
            .primary
            .iter()
            .filter_map(|&spec| {
                let before = self.base(spec)?;
                let after = spec.value(self.columns[1])?;
                if !self.ratio_is_comparable(spec, 1) {
                    return None;
                }
                Some(TableRow {
                    label: spec.label.into(),
                    values: vec![
                        if before == after {
                            Cell::new(spec.format(0.0))
                        } else {
                            spec.delta(before, after).map_or_else(Cell::missing, Cell::new)
                        },
                        self.ratio(spec, 1, after)
                            .and_then(percent_change)
                            .map_or_else(Cell::missing, Cell::new),
                    ],
                })
            })
            .collect::<Vec<_>>();
        (!rows.is_empty()).then(|| Table {
            headers: ["指标", "绝对变化", "相对变化"].map(str::to_owned).to_vec(),
            rows,
        })
    }

    fn headers(&self) -> Vec<String> {
        std::iter::once("指标".into())
            .chain(self.columns.iter().map(|column| {
                column.incomplete().map_or_else(
                    || column.label().into(),
                    |status| format!("{} · {status}", column.label()),
                )
            }))
            .collect()
    }

    fn metric_row(&self, spec: MetricSpec) -> TableRow {
        let values = self
            .columns
            .iter()
            .copied()
            .enumerate()
            .map(|(i, column)| {
                let Some(value) = spec.value(column) else {
                    return Cell::missing();
                };
                let relative = if self.comparison || spec.measure == Measure::MetalTotal {
                    self.change(spec, i, value)
                } else {
                    self.multiple(spec, i, value)
                };
                Cell { text: spec.format(value), relative, link: None }
            })
            .collect();
        TableRow { label: spec.label.into(), values }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum PageKind {
    Single,
    Suite,
    Comparison,
}

struct Page<'a> {
    title: String,
    kind: PageKind,
    environment: scope::EnvironmentLine,
    panels: Vec<Panel<'a>>,
    shared_scope: Vec<String>,
    cards: Vec<(usize, Card)>,
}

impl<'a> Page<'a> {
    fn new(title: String, mut panels: Vec<Panel<'a>>, kind: PageKind) -> Self {
        let environment = scope::EnvironmentLine::shared(panels.iter().map(|panel| &panel.environment));
        let mut cards = Vec::new();
        let mut featured = Vec::new();
        let mut shared_scope = Vec::new();
        for (index, panel) in panels.iter().enumerate() {
            match kind {
                PageKind::Single => cards.extend(panel.cards().take(4).map(|card| (index, card))),
                PageKind::Suite => {
                    if !featured.contains(&panel.scene.family())
                        && let Some(card) = panel.cards().next()
                    {
                        featured.push(panel.scene.family());
                        cards.push((index, card));
                    }
                }
                PageKind::Comparison => {
                    if panels.len() == 1 {
                        cards.extend(panel.cards().take(4).map(|card| (index, card)));
                    } else if cards.len() < 4
                        && let Some(card) = panel.cards().next()
                    {
                        cards.push((index, card));
                    }
                }
            }
            if panels.len() > 1 {
                for note in &panel.scope {
                    let common = if kind == PageKind::Suite {
                        panels.iter().filter(|panel| panel.scope.contains(note)).count() > 1
                    } else {
                        panels.iter().all(|panel| panel.scope.contains(note))
                    };
                    if shared_scope.len() < 4 && common && !shared_scope.contains(note) {
                        shared_scope.push(note.clone());
                    }
                }
            }
        }
        for panel in &mut panels {
            panel.scope.retain(|note| !shared_scope.contains(note));
        }
        Self {
            title,
            kind,
            environment,
            panels,
            shared_scope,
            cards,
        }
    }

    fn panel_heading(&self, index: usize) -> bool {
        self.kind == PageKind::Suite || self.panels.len() > 1 || index > 0
    }

    fn environment_line(&self) -> String {
        let mut parts = Vec::new();
        if self.kind == PageKind::Suite {
            let mut targets = Vec::new();
            for column in self.panels.iter().flat_map(|panel| &panel.columns) {
                let name = target_label(column.target());
                if !targets.contains(&name) {
                    targets.push(name);
                }
            }
            parts.push(format!("{} 个场景", self.panels.len()));
            parts.push(targets.join(" / "));
        }
        parts.push(self.environment.full());
        parts.retain(|part| !part.is_empty());
        parts.join(" · ")
    }
}

struct Card {
    label: &'static str,
    value: String,
    target: String,
    comparison: Option<String>,
    tone: svg::Tone,
}

struct Cell {
    text: String,
    relative: Option<String>,
    link: Option<String>,
}

impl Cell {
    fn new(text: String) -> Self {
        Self { text, relative: None, link: None }
    }

    fn missing() -> Self {
        Self::new(MISSING.into())
    }
}

struct TableRow {
    label: String,
    values: Vec<Cell>,
}

struct Table {
    headers: Vec<String>,
    rows: Vec<TableRow>,
}

struct DetailTable {
    label: String,
    table: Table,
}

impl Panel<'_> {
    fn secondary(&self) -> impl Iterator<Item = DetailTable> + '_ {
        table::groups(self.columns[0].input.result.metadata.scenario)
            .iter()
            .filter_map(|&(group, rows)| {
                let displayed: Vec<_> = rows
                    .iter()
                    .filter(|row| {
                        !self
                            .primary
                            .iter()
                            .any(|spec| spec.measure == Measure::Recorded(row.metric))
                    })
                    .filter_map(|row| {
                        let data: Vec<_> = self
                            .columns
                            .iter()
                            .map(|column| metrics::recorded(row, *column))
                            .collect();
                        data.iter().any(Option::is_some).then(|| TableRow {
                            label: row.label.into(),
                            values: data
                                .into_iter()
                                .map(|value| {
                                    value.map_or_else(Cell::missing, |v| {
                                        Cell::new(metrics::decimal(
                                            v,
                                            row.precision.max(usize::from(v.fract() != 0.0)),
                                        ))
                                    })
                                })
                                .collect(),
                        })
                    })
                    .collect();
                (!displayed.is_empty()).then(|| DetailTable {
                    label: if group.is_empty() {
                        "其他启动指标".into()
                    } else {
                        group.into()
                    },
                    table: Table { headers: self.headers(), rows: displayed },
                })
            })
            .chain(self.peak_maxima())
    }

    fn peak_maxima(&self) -> Option<DetailTable> {
        let rows = table::groups(self.columns[0].input.result.metadata.scenario)
            .iter()
            .flat_map(|(group, rows)| rows.iter().map(move |row| (group, row)))
            .filter(|(_, row)| row.is_peak())
            .filter_map(|(group, row)| {
                let maxima = self
                    .columns
                    .iter()
                    .map(|column| finite(row.stats(column.aggregate)?.max))
                    .collect::<Vec<_>>();
                maxima.iter().any(Option::is_some).then(|| TableRow {
                    label: if group.is_empty() {
                        row.label.into()
                    } else {
                        format!("{group} · {}", row.label)
                    },
                    values: maxima
                        .into_iter()
                        .map(|v| {
                            v.map_or_else(Cell::missing, |v| {
                                Cell::new(metrics::decimal(v, row.precision))
                            })
                        })
                        .collect(),
                })
            })
            .collect::<Vec<_>>();
        (!rows.is_empty()).then(|| DetailTable {
            label: "各轮峰值的全局最大值（Max across runs）".into(),
            table: Table { headers: self.headers(), rows },
        })
    }

    fn rounds(&self) -> Vec<Round<'_>> {
        let mut runs: Vec<_> = self
            .columns
            .iter()
            .flat_map(|column| {
                column
                    .input
                    .result
                    .measurements
                    .warmups
                    .iter()
                    .filter(|run| run.target == column.target())
                    .enumerate()
                    .map(|(i, run)| Round { column: *column, run, warmup: Some(i + 1) })
                    .chain(column.runs().map(|run| Round { column: *column, run, warmup: None }))
            })
            .collect();
        runs.sort_by_key(|round| {
            (round.column.version, round.warmup.is_none(), round.warmup, round.run.round)
        });
        runs
    }

    fn round_table(&self, rounds: &[Round<'_>]) -> Table {
        let viewport = rounds
            .iter()
            .any(|round| round.column.input.result.metadata.viewport.is_some());
        let metrics: Vec<_> = self
            .primary
            .iter()
            .filter(|spec| rounds.iter().any(|round| spec.per_run(round.run).is_some()))
            .collect();
        Table {
            headers: std::iter::once("轮次 / 目标".into())
                .chain(viewport.then(|| "实测视口".into()))
                .chain(metrics.iter().map(|spec| spec.label.into()))
                .collect(),
            rows: rounds
                .iter()
                .map(|round| TableRow {
                    label: round.label(),
                    values: viewport
                        .then(|| round.viewport_cell())
                        .into_iter()
                        .chain(metrics.iter().map(|spec| {
                            spec.per_run(round.run)
                                .map_or_else(Cell::missing, |value| Cell::new(spec.format(value)))
                        }))
                        .collect(),
                })
                .collect(),
        }
    }

    fn sources(&self) -> Vec<Column<'_>> {
        let mut sources = Vec::<Column<'_>>::new();
        for &column in &self.columns {
            if !sources.iter().any(|source| source.input.path == column.input.path) {
                sources.push(column);
            }
        }
        sources
    }
}

struct Round<'a> {
    column: Column<'a>,
    run: &'a RunRecord,
    warmup: Option<usize>,
}

impl Round<'_> {
    fn label(&self) -> String {
        let name = if let Some(index) = self.warmup {
            format!("First-Run 预热 {index}")
        } else {
            self.run.round.map_or("未编号".into(), |round| format!("Round {round}"))
        };
        let status = if failure(self.run).is_some() {
            " · 未完成"
        } else {
            ""
        };
        format!("{name} · {}{status}", self.column.label())
    }

    fn viewport_cell(&self) -> Cell {
        let Some(plan) = &self.column.input.result.metadata.viewport else {
            return Cell::missing();
        };
        let observed = scope::viewport_evidence(self.run).map(|e| e.actual_backing_px.to_string());
        Cell::new(format!(
            "{} · #{}{}",
            scope::viewport_label_for(plan, observed.as_deref()),
            plan.display.index,
            if scope::viewport_evidence(self.run).is_some_and(|e| e.fullscreen_exited == Some(false)) {
                " · 退出全屏未确认"
            } else {
                ""
            },
        ))
    }

    fn evidence(&self) -> String {
        let run = self.run;
        if self.warmup.is_some() {
            return self.render_evidence(serde_json::json!({"warmup": run}));
        }
        let mut details = serde_json::Map::new();
        fn add<T: serde::Serialize>(
            details: &mut serde_json::Map<String, serde_json::Value>,
            label: &str,
            value: Option<&T>,
        ) {
            if let Some(value) = value.and_then(|value| serde_json::to_value(value).ok()) {
                details.insert(label.into(), value);
            }
        }
        add(
            &mut details,
            "viewport_plan",
            self.column.input.result.metadata.viewport.as_ref(),
        );
        add(&mut details, "viewport_observed", scope::viewport_evidence(run));
        add(&mut details, "summary", Some(&run.summary));
        add(&mut details, "footprint", run.footprint.as_ref());
        add(&mut details, "startup_window", run.startup_window.as_ref());
        add(&mut details, "chrome_web", run.chrome_web.as_ref());
        add(&mut details, "native_session", run.native_session.as_ref());
        if let Some(nav) = &run.chrome_navigation {
            details.insert(
                "chrome_navigation".into(),
                serde_json::json!({
                    "first_visible_home_link_ms": nav.first_visible_home_link_ms,
                    "blank_tab": nav.resident_baseline.as_ref().map(|baseline| &baseline.resources),
                    "delta_footprint_mib": nav.delta_footprint_mib,
                    "delta_dedup_footprint_mib": nav.delta_dedup_footprint_mib,
                    "delta_rss_mib": nav.delta_rss_mib,
                }),
            );
        }
        if let Some(p) = &run.playback {
            add(&mut details, "open_method", Some(&p.open_method));
            add(&mut details, "window", p.window.as_ref());
            add(
                &mut details,
                "window_warnings",
                (!p.window_warnings.is_empty()).then_some(&p.window_warnings),
            );
            add(&mut details, "resources", Some(&p.resources));
            add(&mut details, "visual", p.visual.as_ref());
            add(&mut details, "capture", p.capture.as_ref());
            add(&mut details, "frame_observations", p.frame_observations.as_ref());
            add(&mut details, "greybox", p.greybox.as_ref());
            add(&mut details, "decoder", p.decoder.as_ref());
            add(&mut details, "offline", p.offline.as_ref());
            add(&mut details, "power", Some(&p.power));
            add(&mut details, "xctrace", p.xctrace.as_ref());
            add(&mut details, "failure", p.failure.as_ref());
        }
        add(&mut details, "online", run.online.as_ref());
        self.render_evidence(serde_json::Value::Object(details))
    }

    fn render_evidence(&self, mut details: serde_json::Value) -> String {
        self.column.input.rebase_evidence(&mut details);
        serde_json::to_string_pretty(&details).unwrap_or_else(|_| "逐轮采集证据不可用。".into())
    }
}

fn render_page(page: Page<'_>, format: Format) -> String {
    match format {
        Format::Html => html::render(&page),
        Format::Markdown => markdown::render(&page),
        Format::Table => terminal(&page),
    }
}

fn terminal(page: &Page<'_>) -> String {
    let mut out = format!("{}\n{}\n", page.title, page.environment_line());
    for panel in &page.panels {
        if page.panels.len() > 1 {
            let _ = writeln!(out, "\n{}", panel.title);
        }
        let table = panel.core_table();
        if table.rows.is_empty() {
            out.push_str("\n暂无可用核心指标。\n");
        } else {
            let _ = writeln!(out, "\n{}", table.headers.join("\t"));
            for row in &table.rows {
                let _ = write!(out, "{}", row.label);
                for cell in &row.values {
                    let _ = write!(out, "\t{}", cell.text);
                    if let Some(relative) = &cell.relative {
                        let _ = write!(out, " {relative}");
                    }
                }
                out.push('\n');
            }
        }
        for note in &panel.scope {
            let _ = writeln!(out, "• {note}");
        }
    }
    for note in &page.shared_scope {
        let _ = writeln!(out, "• {note}");
    }
    let _ = writeln!(out, "{METHOD}");
    out
}
