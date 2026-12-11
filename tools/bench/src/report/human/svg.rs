use super::{
    Panel, Version,
    html::escape,
    metrics::{self, Measure, MetricSpec},
};
use crate::adapters::TargetName;
use std::fmt::Write;

#[derive(Clone, Copy)]
pub(super) enum Tone {
    Blue,
    Green,
    Gold,
    Purple,
}

impl Tone {
    pub(super) fn class(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Green => "green",
            Self::Gold => "gold",
            Self::Purple => "purple",
        }
    }
}

pub(super) fn tone(target: TargetName) -> Tone {
    match target {
        TargetName::Giligili | TargetName::Safari => Tone::Blue,
        TargetName::Piliplus | TargetName::Custom => Tone::Green,
        TargetName::Bilibili => Tone::Gold,
        TargetName::Chrome => Tone::Purple,
    }
}

struct Bar {
    total: f64,
    segments: Option<(f64, f64)>,
    label: String,
    relative: Option<String>,
}

pub(super) fn chart(out: &mut String, panel: &Panel<'_>, spec: MetricSpec) {
    let stacked = spec.measure == Measure::MetalTotal;
    let bars: Vec<_> = panel
        .columns
        .iter()
        .copied()
        .enumerate()
        .map(|(index, column)| {
            let total = spec.value(column)?;
            let segments = stacked.then(|| metrics::metal_segments(column)).flatten();
            let relative = if stacked && index == 0 {
                Some("基准".into())
            } else if stacked || panel.comparison {
                panel.change(spec, index, total)
            } else {
                panel.multiple(spec, index, total)
            };
            Some(Bar {
                total,
                segments,
                label: spec.format(total),
                relative,
            })
        })
        .collect();
    if bars.iter().all(Option::is_none) {
        return;
    }
    let direction = if spec.lower {
        "越低越好"
    } else {
        "越高越好"
    };
    let name = if metrics::is_gpu_power(spec)
        && panel
            .columns
            .iter()
            .copied()
            .filter(|column| spec.value(*column).is_some())
            .all(|column| metrics::power_backend(column) == Some(crate::local::PowerBackend::Ioreport))
    {
        format!("{} · IOReport", spec.label)
    } else {
        spec.label.into()
    };
    let _ = write!(
        out,
        "<figure><figcaption><strong>{}</strong><span>{direction}</span></figcaption>",
        escape(&name)
    );
    if stacked {
        out.push_str("<div class=\"legend\"><span><i class=\"tree-key\"></i>目标进程树</span><span><i class=\"window-key\"></i>WindowServer</span><span>变化相对首列</span></div>");
    }

    plot(out, panel, spec, &name, &bars, Layout::Wide);
    plot(out, panel, spec, &name, &bars, Layout::Compact);
    out.push_str("</figure>");
}

#[derive(Clone, Copy)]
enum Layout {
    Wide,
    Compact,
}

fn plot(
    out: &mut String,
    panel: &Panel<'_>,
    spec: MetricSpec,
    name: &str,
    bars: &[Option<Bar>],
    layout: Layout,
) {
    const ROW: usize = 32;
    let (class, width, label_width, glyph, gap) = match layout {
        Layout::Wide => ("plot-wide", 900.0, 112.0, 9.0, 12.0),
        Layout::Compact => ("plot-compact", 380.0, 72.0, 8.0, 8.0),
    };
    let padding = bars
        .iter()
        .flatten()
        .map(|bar| {
            bar.label.chars().count()
                + bar.relative.as_ref().map_or(0, |delta| {
                    delta.chars().map(|ch| if ch.is_ascii() { 1 } else { 2 }).sum::<usize>() + 2
                })
        })
        .max()
        .unwrap_or_default() as f64
        * glyph
        + 20.0;
    let plot_width = (width - label_width - padding).max(12.0_f64);
    let min = bars.iter().flatten().map(|bar| bar.total).fold(0.0, f64::min);
    let max = bars.iter().flatten().map(|bar| bar.total).fold(0.0, f64::max);
    let scale = max.abs().max(min.abs());
    let position = |value: f64| {
        if scale == 0.0 {
            return label_width;
        }
        label_width + (value / scale - min / scale) / (max / scale - min / scale) * plot_width
    };
    let zero = position(0.0);
    let height = bars.len() * ROW + 6;
    open_svg(out, class, width, height, name);
    let _ = write!(out, "<path class=\"zero\" d=\"M{zero:.2} 1 V{}\"/>", height - 3);

    for (i, (column, bar)) in panel.columns.iter().zip(bars).enumerate() {
        let mid = i * ROW + 18;
        let y = mid - 9;
        let text_y = mid + 4;
        let variant = if matches!(column.version, Some(Version::Baseline))
            && spec.measure != Measure::MetalTotal
        {
            " ghost"
        } else {
            ""
        };
        let class = tone(column.target()).class();
        let _ = write!(
            out,
            "<g class=\"{class}{variant}\"><text class=\"plot-name\" x=\"0\" y=\"{text_y}\">{}</text>",
            escape(column.label())
        );
        if let Some(bar) = bar {
            let endpoint = position(bar.total);
            if let Some((target, window)) = bar.segments {
                let split = position(target);
                MetalSegment::Target.paint(out, zero, split, mid, spec, target);
                MetalSegment::WindowServer.paint(out, split, endpoint, mid, spec, window);
            } else {
                rect(out, endpoint.min(zero), y, (endpoint - zero).abs(), "target-bar", 4, None);
            }
            let label_x = endpoint.max(zero) + gap;
            let _ = write!(
                out,
                "<text class=\"plot-value\" x=\"{label_x:.2}\" y=\"{text_y}\">{}",
                escape(&bar.label)
            );
            if let Some(relative) = &bar.relative {
                let _ =
                    write!(out, "<tspan class=\"plot-relative\" dx=\"10\">{}</tspan>", escape(relative));
            }
            out.push_str("</text>");
        } else {
            let x = zero + gap;
            let _ = write!(out, "<text class=\"plot-relative\" x=\"{x:.2}\" y=\"{text_y}\">—</text>");
        }
        out.push_str("</g>");
    }
    out.push_str("</svg>");
}

pub(super) fn open_svg(out: &mut String, class: &str, width: f64, height: usize, label: &str) {
    let label = escape(label);
    let _ = write!(
        out,
        "<svg class=\"{class}\" viewBox=\"0 0 {width} {height}\" xmlns=\"http://www.w3.org/2000/svg\" role=\"img\" aria-label=\"{label}\"><title>{label}</title>"
    );
}

enum MetalSegment {
    Target,
    WindowServer,
}

impl MetalSegment {
    fn paint(self, out: &mut String, start: f64, end: f64, mid: usize, spec: MetricSpec, value: f64) {
        let (bar_class, label_class, owner) = match self {
            Self::Target => ("target-bar", "segment-target", "目标进程树"),
            Self::WindowServer => ("window-bar", "segment-window", "WindowServer"),
        };
        let width = end - start;
        let tooltip = format!("{owner} · {}", spec.format(value));
        rect(out, start, mid - 9, width, bar_class, 0, Some(&tooltip));
        let label = format!("{} ms", metrics::decimal(value, 0));
        let font_size = 11;
        let side_padding = 6.0;
        let text_width = label.chars().count() as f64 * f64::from(font_size) * 0.7;
        if width >= text_width + 2.0 * side_padding {
            let x = start + width / 2.0;
            let _ = write!(
                out,
                "<text class=\"segment-value {label_class}\" x=\"{x:.2}\" y=\"{mid}\" text-anchor=\"middle\" dominant-baseline=\"central\" font-size=\"{font_size}\">{}</text>",
                escape(&label)
            );
        }
    }
}

fn rect(
    out: &mut String,
    x: f64,
    y: usize,
    width: f64,
    class: &str,
    radius: usize,
    label: Option<&str>,
) {
    if width <= 0.0 {
        return;
    }
    let _ = write!(
        out,
        "<rect class=\"{class}\" x=\"{x:.2}\" y=\"{y}\" width=\"{width:.2}\" height=\"18\" rx=\"{radius}\">"
    );
    if let Some(label) = label {
        let _ = write!(out, "<title>{}</title>", escape(label));
    }
    out.push_str("</rect>");
}
