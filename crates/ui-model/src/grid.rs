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

#[cfg(test)]
mod tests {
    use super::CardDensity;

    #[test]
    fn density_keeps_the_desktop_grid_widths() {
        assert_eq!(
            CardDensity::ALL.map(CardDensity::widths),
            [(186, 208), (232, 260), (278, 312)]
        );
        assert_eq!(CardDensity::default(), CardDensity::Standard);
    }
}
