pub fn numeric_value(text: &str) -> Option<f64> {
    let text = text.trim();
    let number = [
        "%", "％", "×", "°", "px", "x", "级", "秒", "ms", "MiB", "人", "次", "分", "分钟",
    ]
    .iter()
    .find_map(|unit| text.strip_suffix(unit))
    .unwrap_or(text)
    .trim_end();
    let value = number.replace('−', "-").replace(['，', ','], ".");
    if value.contains(['e', 'E']) {
        return None;
    }
    value.parse::<f64>().ok().filter(|v| v.is_finite())
}

pub fn nearest_numeric(target: f64, choices: impl IntoIterator<Item = (u16, f64)>) -> Option<u16> {
    if !target.is_finite() {
        return None;
    }
    choices
        .into_iter()
        .filter(|(_, n)| n.is_finite())
        .min_by(|(_, a), (_, b)| (a - target).abs().total_cmp(&(b - target).abs()))
        .map(|(key, _)| key)
}

pub fn snap_numeric(value: f64, (min, max, step): (u16, u16, u16)) -> u16 {
    if value >= f64::from(max) {
        return max;
    }
    let step = f64::from(step.max(1));
    let offset = ((value - f64::from(min)) / step).round() * step;
    min.saturating_add(offset as u16).min(max)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentEdges {
    pub round_left: bool,
    pub round_right: bool,
    pub divider_left: bool,
}

impl SegmentEdges {
    pub fn for_selection(previous: Option<bool>, selected: bool, next: Option<bool>) -> Self {
        Self {
            round_left: !selected || previous != Some(true),
            round_right: !selected || next != Some(true),
            divider_left: previous == Some(selected),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SettingsSection {
    Appearance,
    Playback,
    Danmaku,
    Subtitles,
    Content,
    #[default]
    Accounts,
    General,
    Shortcuts,
    NetworkData,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum SettingsCategory {
    Appearance,
    Viewing,
    Content,
    Accounts,
    System,
}

impl SettingsCategory {
    pub const ALL: [Self; 5] = [
        Self::Accounts,
        Self::Appearance,
        Self::Viewing,
        Self::Content,
        Self::System,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Appearance => "外观",
            Self::Viewing => "观看",
            Self::Content => "内容",
            Self::Accounts => "账号",
            Self::System => "系统",
        }
    }

    pub fn tabs(self) -> &'static [SettingsSection] {
        use SettingsSection as Section;
        match self {
            Self::Appearance => &[],
            Self::Viewing => &[Section::Playback, Section::Danmaku, Section::Subtitles],
            Self::Content => &[],
            Self::Accounts => &[],
            Self::System => &[Section::General, Section::Shortcuts, Section::NetworkData],
        }
    }

    pub fn target(self, active: SettingsSection) -> SettingsSection {
        if active.category() == self {
            active
        } else if self == Self::Accounts {
            SettingsSection::Accounts
        } else if self == Self::Content {
            SettingsSection::Content
        } else {
            self.tabs().first().copied().unwrap_or(SettingsSection::Appearance)
        }
    }
}

impl SettingsSection {
    pub fn category(self) -> SettingsCategory {
        match self {
            Self::Appearance => SettingsCategory::Appearance,
            Self::Playback | Self::Danmaku | Self::Subtitles => SettingsCategory::Viewing,
            Self::Content => SettingsCategory::Content,
            Self::Accounts => SettingsCategory::Accounts,
            Self::General | Self::NetworkData | Self::Shortcuts => SettingsCategory::System,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Appearance => self.category().label(),
            Self::Playback => "播放",
            Self::Danmaku => "弹幕",
            Self::Subtitles => "字幕",
            Self::Content => self.category().label(),
            Self::Accounts => self.category().label(),
            Self::General => "通用",
            Self::Shortcuts => "快捷键",
            Self::NetworkData => "网络与数据",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SegmentEdges, SettingsCategory as Category, SettingsSection as Section};

    #[test]
    fn numeric_input_accepts_display_units_and_only_finite_values() {
        use super::{nearest_numeric, numeric_value, snap_numeric};

        for (text, value) in [
            ("110%", 110.),
            ("1,25×", 1.25),
            ("42 px", 42.),
            ("272°", 272.),
            ("−25 ms", -25.),
            ("0.5 秒", 0.5),
        ] {
            assert_eq!(numeric_value(text), Some(value));
        }
        for text in ["", "-", "NaN", "inf", "1.2.5", "42 px 10", "1e10", "30%秒"] {
            assert_eq!(numeric_value(text), None);
        }
        let range = (50, 200, 10);
        assert_eq!(snap_numeric(-5., range), 50);
        assert_eq!(snap_numeric(125., range), 130);
        assert_eq!(snap_numeric(500., range), 200);
        assert_eq!(nearest_numeric(1.42, [(100, 1.), (125, 1.25), (150, 1.5)]), Some(150));
        assert_eq!(nearest_numeric(1., []), None);
    }

    #[test]
    fn dividers_only_separate_neighbors_in_the_same_state() {
        for selected in [false, true] {
            let edges = |previous| SegmentEdges::for_selection(previous, selected, None);
            assert!(!edges(None).divider_left);
            assert!(!edges(Some(!selected)).divider_left);
            assert!(edges(Some(selected)).divider_left);
        }
    }

    #[test]
    fn toolbar_keeps_the_active_subtab() {
        for category in Category::ALL {
            let first = category.target(Section::Accounts);
            assert_eq!(first.category(), category);
            if let Some(&tab) = category.tabs().first() {
                assert_eq!(first, tab);
            }
            for &section in category.tabs() {
                assert_eq!(section.category(), category);
                assert_eq!(category.target(section), section);
            }
        }
    }
}
