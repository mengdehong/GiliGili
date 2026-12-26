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
pub enum CardList {
    Browse,
    Search,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardWidths {
    browse: Option<u16>,
    search: Option<u16>,
}

impl CardWidths {
    pub fn get(self, list: CardList) -> Option<u16> {
        match list {
            CardList::Browse => self.browse,
            CardList::Search => self.search,
        }
    }

    pub fn set(&mut self, list: CardList, value: &str) -> Result<(), &'static str> {
        let value = value.trim();
        let width = if value.is_empty() {
            None
        } else {
            let parsed = value
                .parse::<u16>()
                .ok()
                .filter(|w| CardDensity::WIDTH_RANGE.contains(w));
            Some(parsed.ok_or("请输入 160 到 520 之间的整数。")?)
        };
        match list {
            CardList::Browse => self.browse = width,
            CardList::Search => self.search = width,
        }
        Ok(())
    }

    pub fn custom(self) -> bool {
        self.browse.is_some() || self.search.is_some()
    }

    pub fn normalize(&mut self) {
        self.browse = self.browse.filter(|w| CardDensity::WIDTH_RANGE.contains(w));
        self.search = self.search.filter(|w| CardDensity::WIDTH_RANGE.contains(w));
    }

    pub fn resolve(self, density: CardDensity, list: CardList) -> u16 {
        self.get(list).unwrap_or_else(|| {
            let (browse, search) = density.widths();
            match list {
                CardList::Browse => browse,
                CardList::Search => search,
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridWidth {
    adaptive: bool,
    fill: bool,
    custom: std::num::NonZeroU16,
}

impl Default for GridWidth {
    fn default() -> Self {
        Self {
            adaptive: true,
            fill: false,
            custom: std::num::NonZeroU16::new(1100).unwrap_or(std::num::NonZeroU16::MIN),
        }
    }
}

impl GridWidth {
    pub fn resolve(self, kind: GridKind, maximum: f32) -> Option<f32> {
        if kind != GridKind::Shared && self.adaptive {
            None
        } else if self.fill {
            Some(maximum)
        } else {
            Some(f32::from(self.custom.get()))
        }
    }

    pub fn resized(mut self, kind: GridKind, value: Option<(f32, bool)>) -> Self {
        match value {
            Some((width, fill)) => {
                self.adaptive = false;
                self.fill = fill;
                if !fill && let Some(width) = std::num::NonZeroU16::new(width.round() as u16) {
                    self.custom = width;
                }
            }
            None if kind == GridKind::Shared => {
                self.fill = !self.fill;
                self.adaptive = false;
            }
            None => self.adaptive = !self.adaptive,
        }
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GridWidths {
    pub shared: GridWidth,
    pub posters: GridWidth,
}

impl GridWidths {
    pub fn get(self, kind: GridKind) -> GridWidth {
        if kind == GridKind::Posters {
            self.posters
        } else {
            self.shared
        }
    }

    pub fn set(&mut self, kind: GridKind, width: GridWidth) {
        if kind == GridKind::Posters {
            self.posters = width;
        } else {
            self.shared = width;
        }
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
    use super::{CardDensity, CardList, CardWidths, DynamicsGrid, GridKind, GridWidths};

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

    #[test]
    fn card_widths_and_grid_widths_preserve_independent_overrides() -> Result<(), serde_json::Error> {
        let mut cards: CardWidths =
            serde_json::from_value(serde_json::json!({ "browse": 159, "search": 480 }))?;
        cards.normalize();
        assert_eq!(cards.resolve(CardDensity::Compact, CardList::Browse), 186);
        assert_eq!(cards.resolve(CardDensity::Compact, CardList::Search), 480);
        assert!(cards.set(CardList::Browse, "521").is_err());
        assert!(cards.set(CardList::Browse, "240").is_ok());
        assert_eq!(cards.resolve(CardDensity::Spacious, CardList::Browse), 240);

        let mut grids = GridWidths::default();
        assert_eq!(grids.get(GridKind::Home).resolve(GridKind::Home, 1400.), None);
        grids.set(
            GridKind::Home,
            grids.get(GridKind::Home).resized(GridKind::Home, Some((960., false))),
        );
        grids.set(
            GridKind::Posters,
            grids
                .get(GridKind::Posters)
                .resized(GridKind::Posters, Some((720., false))),
        );
        let restored: GridWidths = serde_json::from_value(serde_json::to_value(grids)?)?;
        assert_eq!(restored.get(GridKind::Home).resolve(GridKind::Home, 1400.), Some(960.));
        assert_eq!(restored.get(GridKind::Posters).resolve(GridKind::Posters, 1400.), Some(720.));
        Ok(())
    }
}
