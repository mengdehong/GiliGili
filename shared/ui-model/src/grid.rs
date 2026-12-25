//! Card width presets. The host supplies available space, gaps, input
//! constraints and device scale. Custom desktop widths remain in Settings.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardDensity {
    Compact,
    #[default]
    Standard,
    Spacious,
}

impl CardDensity {
    pub const ALL: [Self; 3] = [Self::Compact, Self::Standard, Self::Spacious];
    pub const WIDTH_RANGE: std::ops::RangeInclusive<u16> = 160..=520;

    pub fn label(self) -> &'static str {
        match self {
            Self::Compact => "紧凑",
            Self::Standard => "标准",
            Self::Spacious => "宽松",
        }
    }

    pub fn width_percent(self) -> u16 {
        match self {
            Self::Compact => 80,
            Self::Standard => 100,
            Self::Spacious => 120,
        }
    }

    pub fn widths(self) -> (u16, u16) {
        let percent = self.width_percent();
        let scaled = |base: u16| (base * percent + 50) / 100;
        (scaled(232), scaled(260))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridKind {
    Home,
    Live,
    Posters,
    Shared,
}

impl GridKind {
    pub fn minimum_width(self, base: u16) -> f32 {
        let base = f32::from(base);
        match self {
            Self::Posters => (base * 0.75).max(170.),
            Self::Live => base * 1.2,
            Self::Home | Self::Shared => base,
        }
    }
}

pub struct DynamicsGrid {
    pub inner: f32,
    pub gap: f32,
    pub columns: u16,
}

impl DynamicsGrid {
    pub const PADDING: f32 = 17.;

    pub fn default_width(viewport: f32, scale: f32) -> f32 {
        if viewport >= 1280. * scale {
            let card = (viewport * 0.28).clamp(644. * scale, 940. * scale);
            2. * card + (2. * Self::PADDING + crate::design::GUTTER) * scale
        } else {
            644. * scale
        }
    }

    pub fn fit(viewport: f32, width: f32, scale: f32) -> Self {
        let inner = (width - 2. * Self::PADDING * scale).max(1.);
        let gap = crate::design::GUTTER * scale;
        let minimum = (viewport * 0.22).clamp(552. * scale, 720. * scale);
        let columns = ((inner + gap) / (minimum + gap)).floor() as u16;
        Self { inner, gap, columns: columns.max(1) }
    }
}

#[cfg(test)]
mod tests {
    use super::{CardDensity, DynamicsGrid};

    #[test]
    fn reading_columns_follow_the_scaled_desktop_breakpoint() {
        for scale in [1., 1.15, 1.5] {
            for (width, columns) in [(390., 1), (1279., 1), (1280., 2), (1920., 2)] {
                let viewport = width * scale;
                let content = DynamicsGrid::default_width(viewport, scale).min(viewport);
                let grid = DynamicsGrid::fit(viewport, content, scale);
                assert_eq!(grid.columns, columns);
                assert!(grid.inner < viewport);
            }
        }
    }

    #[test]
    fn density_keeps_the_desktop_grid_widths() {
        assert_eq!(
            CardDensity::ALL.map(CardDensity::widths),
            [(186, 208), (232, 260), (278, 312)]
        );
        assert_eq!(CardDensity::default(), CardDensity::Standard);
    }
}
