use crate::local::WindowBounds;
#[cfg(target_os = "macos")]
use crate::local::WindowSize;
#[cfg(target_os = "macos")]
use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    #[default]
    Windowed,
    Fullscreen,
    #[value(name = "native-4k")]
    #[serde(rename = "native-4k")]
    Native4k,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Windowed => "窗口",
            Self::Fullscreen => "全屏",
            Self::Native4k => "原生 4K",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Selection {
    #[default]
    Main,
    Largest,
    Index(usize),
}

impl FromStr for Selection {
    type Err = &'static str;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        match value {
            "main" => Ok(Self::Main),
            "largest" => Ok(Self::Largest),
            _ => value
                .parse()
                .map(Self::Index)
                .map_err(|_| "expected main, largest or a zero-based display index"),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
}

impl fmt::Display for Pixels {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}×{} px", self.width, self.height)
    }
}

#[cfg(target_os = "macos")]
impl Pixels {
    const UHD: Self = Self { width: 3840, height: 2160 };

    pub fn in_bounds(bounds: WindowBounds, scale: f64) -> Self {
        Self {
            width: (bounds.width_pt * scale).round() as u32,
            height: (bounds.height_pt * scale).round() as u32,
        }
    }

    fn limit(self, max: Self) -> Self {
        Self {
            width: self.width.min(max.width),
            height: self.height.min(max.height),
        }
    }

    fn area(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Display {
    pub id: u32,
    pub index: usize,
    pub name: String,
    pub main: bool,
    pub physical_px: Option<Pixels>,
    pub backing_px: Pixels,
    pub bounds_pt: WindowBounds,
    pub work_area_pt: WindowBounds,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fullscreen_safe_area_pt: Option<WindowBounds>,
    pub scale: f64,
    pub refresh_hz: Option<f64>,
    pub max_refresh_hz: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Plan {
    pub viewport_mode: Mode,
    pub display: Display,
    pub requested_backing_px: Pixels,
    pub planned_backing_px: Pixels,
    pub clamped: bool,
    pub player_fullscreen: bool,
    pub preparation_bounds_pt: WindowBounds,
    pub sampling_bounds_pt: WindowBounds,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Evidence {
    pub actual_backing_px: Pixels,
    pub window_id: u32,
    pub sampling_bounds_pt: WindowBounds,
    pub backing_scale: f64,
    pub layout: Layout,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_window_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fullscreen_exited: Option<bool>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    OuterWindow,
    PlayerFullscreen,
    BarcodeVerifiedPlayerFullscreen,
}

#[cfg(target_os = "macos")]
impl Plan {
    pub fn resolve(
        mode: Mode,
        selection: Selection,
        displays: &[Display],
        size: WindowSize,
        allow_clamp: bool,
    ) -> Result<Self> {
        let largest = displays.iter().max_by_key(|d| {
            (
                d.physical_px.map(Pixels::area),
                d.backing_px.area(),
                std::cmp::Reverse(d.index),
            )
        });
        let display = match selection {
            Selection::Main => displays.iter().find(|d| d.main).context("no active main display")?,
            Selection::Largest => largest.context("no active displays")?,
            Selection::Index(index) => displays
                .iter()
                .find(|d| d.index == index)
                .with_context(|| format!("no active display with index {index}; run bench displays"))?,
        };
        let full = display.bounds_pt;
        let work = display.work_area_pt;
        let mut player_fullscreen = mode == Mode::Fullscreen;
        let mut clamped = false;
        let mut pre = centered(work, f64::from(size.width_pt), f64::from(size.height_pt));
        let (requested, sampling) = match mode {
            Mode::Windowed => {
                ensure!(
                    pre.width_pt <= work.width_pt && pre.height_pt <= work.height_pt,
                    "requested window does not fit display #{}; choose a smaller --window-size",
                    display.index
                );
                (Pixels::in_bounds(pre, display.scale), pre)
            }
            Mode::Fullscreen => (display.backing_px, full),
            Mode::Native4k => {
                let physical = display.physical_px.with_context(|| format!(
                    "panel resolution not reported for display #{}; cannot verify physical 3840×2160 eligibility",
                    display.index
                ))?;
                let uhd = Pixels::UHD;
                let budget = display.backing_px.limit(physical);
                if budget.limit(uhd) != uhd {
                    let best = largest
                        .and_then(|d| d.physical_px)
                        .map_or_else(|| "unknown".into(), |p| p.to_string());
                    ensure!(
                        allow_clamp,
                        "native-4k requires 3840×2160 px in both the physical panel and active backing mode; selected display #{} has physical {physical} and backing {} (largest active physical display: {best}). Use --display largest or explicitly pass --allow-display-clamp",
                        display.index,
                        display.backing_px
                    );
                    clamped = true;
                }
                let exact_w = f64::from(uhd.width) / display.scale;
                let exact_h = f64::from(uhd.height) / display.scale;
                if !clamped
                    && display.backing_px == uhd
                    && (exact_w > work.width_pt || exact_h > work.height_pt)
                {
                    player_fullscreen = true;
                    (uhd, full)
                } else {
                    let capacity = Pixels::in_bounds(work, display.scale).limit(budget);
                    if capacity.limit(uhd) != uhd {
                        ensure!(
                            allow_clamp,
                            "native-4k window does not fit display #{}'s usable desktop ({capacity}); explicitly pass --allow-display-clamp",
                            display.index
                        );
                        clamped = true;
                    }
                    let planned = uhd.limit(capacity);
                    let w = f64::from(planned.width) / display.scale;
                    let h = f64::from(planned.height) / display.scale;
                    pre = centered(work, w, h);
                    (uhd, pre)
                }
            }
        };
        if player_fullscreen {
            pre = centered(work, pre.width_pt.min(work.width_pt), pre.height_pt.min(work.height_pt));
        }
        Ok(Self {
            viewport_mode: mode,
            display: display.clone(),
            requested_backing_px: requested,
            planned_backing_px: Pixels::in_bounds(sampling, display.scale),
            clamped,
            player_fullscreen,
            preparation_bounds_pt: pre,
            sampling_bounds_pt: sampling,
        })
    }

    pub fn verify(&self, id: u32, bounds: WindowBounds, scale: f64) -> Result<Evidence> {
        let actual_backing_px = Pixels::in_bounds(bounds, scale);
        let notch_safe = self.viewport_mode == Mode::Fullscreen
            && self.display.fullscreen_safe_area_pt.is_some_and(|safe| {
                let edges =
                    |b: WindowBounds| [b.x_pt, b.y_pt, b.x_pt + b.width_pt, b.y_pt + b.height_pt];
                edges(bounds)
                    .into_iter()
                    .zip(edges(safe))
                    .all(|(a, b)| (a - b).abs() <= 1.0)
            });
        ensure!(
            scale == self.display.scale
                && ((bounds == self.sampling_bounds_pt && actual_backing_px == self.planned_backing_px)
                    || notch_safe),
            "viewport geometry or scale mismatch: planned {:?} @ {}× ({}), observed {bounds:?} @ {scale}× ({actual_backing_px})",
            self.sampling_bounds_pt,
            self.display.scale,
            self.planned_backing_px
        );
        Ok(Evidence {
            actual_backing_px,
            window_id: id,
            sampling_bounds_pt: bounds,
            backing_scale: scale,
            layout: if self.player_fullscreen {
                Layout::PlayerFullscreen
            } else {
                Layout::OuterWindow
            },
            initial_window_id: None,
            fullscreen_exited: None,
        })
    }
}

#[cfg(target_os = "macos")]
fn centered(area: WindowBounds, width_pt: f64, height_pt: f64) -> WindowBounds {
    WindowBounds {
        x_pt: (area.x_pt + (area.width_pt - width_pt) / 2.0).floor(),
        y_pt: (area.y_pt + (area.height_pt - height_pt) / 2.0).floor(),
        width_pt,
        height_pt,
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    fn display(index: usize, x: f64, backing: (u32, u32), physical: (u32, u32), scale: f64) -> Display {
        let bounds_pt = WindowBounds {
            x_pt: x,
            y_pt: 0.0,
            width_pt: f64::from(backing.0) / scale,
            height_pt: f64::from(backing.1) / scale,
        };
        Display {
            id: index as u32 + 1,
            index,
            name: format!("Display {index}"),
            main: index == 0,
            physical_px: Some(Pixels { width: physical.0, height: physical.1 }),
            backing_px: Pixels { width: backing.0, height: backing.1 },
            bounds_pt,
            work_area_pt: bounds_pt,
            fullscreen_safe_area_pt: None,
            scale,
            refresh_hz: Some(60.0),
            max_refresh_hz: Some(60.0),
        }
    }

    #[test]
    fn selects_physical_largest_and_places_native_4k_at_two_x() -> Result<()> {
        let internal = display(0, 0.0, (6016, 3384), (2560, 1664), 2.0);
        let mut five_k = display(1, -2560.0, (5120, 2880), (5120, 2880), 2.0);
        five_k.work_area_pt.y_pt = 25.0;
        five_k.work_area_pt.height_pt -= 25.0;
        let displays = [internal, five_k];
        let plan =
            Plan::resolve(Mode::Native4k, Selection::Largest, &displays, WindowSize::DEFAULT, false)?;
        assert_eq!(plan.display.index, 1);
        assert_eq!(plan.sampling_bounds_pt.width_pt, 1920.0);
        assert_eq!(plan.sampling_bounds_pt.height_pt, 1080.0);
        assert_eq!(plan.sampling_bounds_pt.x_pt, -2240.0);
        assert_eq!(plan.planned_backing_px, Pixels::UHD);
        assert!(!plan.clamped);
        assert!(!plan.player_fullscreen);
        assert!(plan.verify(41, plan.sampling_bounds_pt, 2.0).is_ok());
        assert!(plan.verify(41, plan.sampling_bounds_pt, 1.0).is_err());
        assert!(
            Plan::resolve(Mode::Fullscreen, Selection::Index(2), &displays, WindowSize::DEFAULT, false)
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn one_x_is_exact_or_uses_player_fullscreen_when_desktop_chrome_takes_space() -> Result<()> {
        let mut screen = display(0, 0.0, (3840, 2160), (3840, 2160), 1.0);
        let exact = Plan::resolve(
            Mode::Native4k,
            Selection::Main,
            std::slice::from_ref(&screen),
            WindowSize::DEFAULT,
            false,
        )?;
        assert_eq!(exact.sampling_bounds_pt.width_pt, 3840.0);
        assert_eq!(exact.sampling_bounds_pt.height_pt, 2160.0);
        assert!(!exact.player_fullscreen);
        screen.work_area_pt.y_pt = 24.0;
        screen.work_area_pt.height_pt -= 24.0;
        let full =
            Plan::resolve(Mode::Native4k, Selection::Index(0), &[screen], WindowSize::DEFAULT, false)?;
        assert_eq!(full.planned_backing_px, Pixels::UHD);
        assert!(full.player_fullscreen);
        assert!(!full.clamped);
        assert_eq!(full.preparation_bounds_pt.height_pt, 800.0);
        Ok(())
    }

    #[test]
    fn rejects_or_clamps_internal_and_never_treats_scaled_backing_as_physical_4k() -> Result<()> {
        let internal = display(0, 0.0, (3420, 2224), (2560, 1664), 2.0);
        let err = Plan::resolve(
            Mode::Native4k,
            Selection::Main,
            std::slice::from_ref(&internal),
            WindowSize::DEFAULT,
            false,
        )
        .unwrap_err();
        assert!(
            err.to_string()
                .contains("largest active physical display: 2560×1664 px")
        );
        let plan = Plan::resolve(
            Mode::Native4k,
            Selection::Main,
            std::slice::from_ref(&internal),
            WindowSize::DEFAULT,
            true,
        )?;
        assert_eq!(plan.requested_backing_px, Pixels::UHD);
        assert_eq!(plan.planned_backing_px, Pixels { width: 2560, height: 1664 });
        assert!(plan.clamped);
        assert!(!plan.player_fullscreen);
        let full =
            Plan::resolve(Mode::Fullscreen, Selection::Main, &[internal], WindowSize::DEFAULT, false)?;
        assert_eq!(full.planned_backing_px, Pixels { width: 3420, height: 2224 });
        assert!(full.player_fullscreen);
        assert!(full.verify(41, full.preparation_bounds_pt, 2.0).is_err());
        Ok(())
    }

    #[test]
    fn fullscreen_records_notch_safe_backing_without_calling_it_native_clamp() -> Result<()> {
        let mut internal = display(0, 0.0, (3420, 2224), (2560, 1664), 2.0);
        let mut safe = internal.bounds_pt;
        safe.y_pt = 39.0;
        safe.height_pt -= safe.y_pt;
        internal.fullscreen_safe_area_pt = Some(WindowBounds {
            y_pt: safe.y_pt - 1.0,
            height_pt: safe.height_pt + 1.0,
            ..safe
        });
        let plan =
            Plan::resolve(Mode::Fullscreen, Selection::Main, &[internal], WindowSize::DEFAULT, false)?;
        assert_eq!(plan.requested_backing_px, Pixels { width: 3420, height: 2224 });
        let actual = plan.verify(42, safe, 2.0)?;
        assert_eq!(actual.actual_backing_px, Pixels { width: 3420, height: 2146 });
        assert!(!plan.clamped);
        assert!(plan.verify(42, WindowBounds { y_pt: 42.0, ..safe }, 2.0).is_err());
        Ok(())
    }

    #[test]
    fn clamp_respects_usable_area_and_each_axis_independently() -> Result<()> {
        let mut input = display(0, 0.0, (5120, 2880), (5120, 2048), 2.0);
        input.work_area_pt.width_pt = 1800.0;
        let plan = Plan::resolve(Mode::Native4k, Selection::Main, &[input], WindowSize::DEFAULT, true)?;
        assert_eq!(plan.planned_backing_px, Pixels { width: 3600, height: 2048 });
        assert!(plan.clamped);
        Ok(())
    }
}
