use std::{collections::BTreeSet, num::NonZeroU64};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum BlockType {
    Scroll,
    Top,
    Bottom,
    Colored,
    Advanced,
}

pub const BLOCK_TYPES: [(BlockType, &str); 5] = [
    (BlockType::Scroll, "滚动"),
    (BlockType::Top, "顶部"),
    (BlockType::Bottom, "底部"),
    (BlockType::Colored, "彩色"),
    (BlockType::Advanced, "高级"),
];
pub const AREA_PRESETS: [u16; 4] = [25, 50, 75, 100];

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RuleKind {
    Keyword,
    Regex,
    User,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    Keyword(String),
    Regex(String),
    User(NonZeroU64),
}

pub fn matching_rules<'a>(
    rules: impl IntoIterator<Item = (RuleKind, std::borrow::Cow<'a, str>)>,
    kind: Option<RuleKind>,
    query: &str,
) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    rules
        .into_iter()
        .enumerate()
        .filter_map(|(index, (category, text))| {
            (kind.is_none_or(|selected| selected == category)
                && (query.is_empty() || text.to_lowercase().contains(&query)))
            .then_some(index)
        })
        .collect()
}

impl RuleKind {
    pub const ALL: [Self; 3] = [Self::Keyword, Self::Regex, Self::User];

    pub fn label(self) -> &'static str {
        match self {
            Self::Keyword => "关键词",
            Self::Regex => "正则",
            Self::User => "UID",
        }
    }

    pub fn draft(self, text: &str) -> Result<Rule, &'static str> {
        if text.trim().is_empty() {
            return Err("请输入规则内容。");
        }
        match self {
            Self::Keyword => Ok(Rule::Keyword(text.trim().into())),
            Self::Regex => Ok(Rule::Regex(text.into())),
            Self::User => text
                .trim()
                .parse::<NonZeroU64>()
                .ok()
                .filter(|_| text.trim().bytes().all(|c| c.is_ascii_digit()))
                .map(Rule::User)
                .ok_or("请输入有效的用户 UID。"),
        }
    }
}

impl Rule {
    pub fn parts(&self) -> (RuleKind, std::borrow::Cow<'_, str>) {
        match self {
            Self::Keyword(text) => (RuleKind::Keyword, text.into()),
            Self::Regex(pattern) => (RuleKind::Regex, pattern.into()),
            Self::User(uid) => (RuleKind::User, uid.to_string().into()),
        }
    }
}

pub const MIN_FONT_SCALE: u16 = 50;
pub const MAX_FONT_SCALE: u16 = 200;
pub const DEFAULT_FONT_SCALE: u16 = 100;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(from = "StoredFontScale")]
pub struct FontScale {
    pub window_scale: u16,
    pub fullscreen_scale: u16,
}

#[derive(Deserialize)]
struct StoredFontScale {
    window_scale: Option<u16>,
    fullscreen_scale: Option<u16>,
    font_size: Option<u16>,
    fullscreen_font_size: Option<u16>,
}

impl From<StoredFontScale> for FontScale {
    fn from(saved: StoredFontScale) -> Self {
        let load = |percent: Option<u16>, pixels: Option<u16>, base| {
            percent
                .or_else(|| pixels.map(|px| Self::from_pixels(px, base)))
                .unwrap_or(DEFAULT_FONT_SCALE)
                .clamp(MIN_FONT_SCALE, MAX_FONT_SCALE)
        };
        Self {
            window_scale: load(saved.window_scale, saved.font_size, Self::WINDOW_PX),
            fullscreen_scale: load(
                saved.fullscreen_scale,
                saved.fullscreen_font_size,
                Self::FULLSCREEN_PX,
            ),
        }
    }
}

impl FontScale {
    pub const WINDOW_PX: u16 = 21;
    pub const FULLSCREEN_PX: u16 = 26;

    const fn from_pixels(size: u16, base: u16) -> u16 {
        size.saturating_mul(100) / base
    }

    const fn preset(window: u16, fullscreen: u16) -> Self {
        Self {
            window_scale: Self::from_pixels(window, Self::WINDOW_PX),
            fullscreen_scale: Self::from_pixels(fullscreen, Self::FULLSCREEN_PX),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Prefs {
    pub enabled: bool,
    pub merge: bool,
    pub avoid_subjects: bool,
    #[serde(flatten)]
    pub font_scale: FontScale,
    pub font_weight: u16,
    pub outline: u16,
    pub line_height: u16,
    pub opacity: u16,
    pub area: u16,
    pub scroll_duration: u16,
    pub fixed_duration: u16,
    pub massive: bool,
    pub fixed_to_scroll: bool,
    pub fixed_speed: bool,
    pub hover_actions: bool,
    pub blocked: BTreeSet<BlockType>,
    pub cloud_level: u16,
    pub sync_rules: bool,
    pub rules: Vec<Rule>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    font_scale: FontScale,
    font_weight: u16,
    outline: u16,
    line_height: u16,
}

impl Style {
    const STANDARD: Self = Self {
        font_scale: FontScale {
            window_scale: DEFAULT_FONT_SCALE,
            fullscreen_scale: DEFAULT_FONT_SCALE,
        },
        font_weight: 600,
        outline: 15,
        line_height: 16,
    };

    pub const STANDARD_OUTLINE: f32 = Self::STANDARD.outline as f32 / 10.;

    pub const PRESETS: [(Self, &'static str); 3] = [
        (
            Self {
                font_scale: FontScale::preset(18, 22),
                font_weight: 500,
                outline: 10,
                line_height: 15,
            },
            "精致",
        ),
        (Self::STANDARD, "标准"),
        (
            Self {
                font_scale: FontScale::preset(25, 32),
                font_weight: 700,
                outline: 20,
                line_height: 17,
            },
            "醒目",
        ),
    ];
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            enabled: true,
            merge: false,
            avoid_subjects: false,
            font_scale: Style::STANDARD.font_scale,
            font_weight: Style::STANDARD.font_weight,
            outline: Style::STANDARD.outline,
            line_height: Style::STANDARD.line_height,
            opacity: 100,
            area: 50,
            scroll_duration: 70,
            fixed_duration: 40,
            massive: false,
            fixed_to_scroll: false,
            fixed_speed: false,
            hover_actions: true,
            blocked: BTreeSet::new(),
            cloud_level: 0,
            sync_rules: true,
            rules: Vec::new(),
        }
    }
}

impl Prefs {
    pub fn style(&self) -> Style {
        Style {
            font_scale: self.font_scale,
            font_weight: self.font_weight,
            outline: self.outline,
            line_height: self.line_height,
        }
    }

    pub fn set_style(&mut self, style: Style) {
        self.font_scale = style.font_scale;
        self.font_weight = style.font_weight;
        self.outline = style.outline;
        self.line_height = style.line_height;
    }

    pub fn has_keyword(&self, keyword: &str) -> bool {
        self.rules
            .iter()
            .any(|rule| matches!(rule, Rule::Keyword(existing) if existing == keyword))
    }

    pub fn scroll_speed(duration: u16) -> f32 {
        let setting = Numeric::ScrollDuration.setting();
        let clamped = duration.clamp(setting.minimum, setting.maximum);
        f32::from(Self::default().scroll_duration) / f32::from(clamped)
    }

    pub fn format_scroll_speed(duration: u16) -> String {
        format!("{:.2}×", Self::scroll_speed(duration))
    }

    pub fn scroll_speed_tooltip(duration: u16) -> String {
        let setting = Numeric::ScrollDuration.setting();
        let clamped = duration.clamp(setting.minimum, setting.maximum);
        let base = Self::default().scroll_duration;
        if base.is_multiple_of(10) {
            format!("滚过屏幕 {}（1× = {} 秒）", seconds(clamped), base / 10)
        } else {
            format!("滚过屏幕 {}（1× = {}）", seconds(clamped), seconds(base))
        }
    }

    pub fn scroll_speed_slider_position(value: u16) -> u16 {
        let setting = Numeric::ScrollDuration.setting();
        let clamped = value.clamp(setting.minimum, setting.maximum);
        setting.minimum + setting.maximum - clamped
    }

    pub fn normalize(&mut self) {
        for kind in Numeric::ALL {
            let setting = kind.setting();
            let value = setting.value(self).clamp(setting.minimum, setting.maximum);
            setting.set(self, value);
        }
    }
}

pub struct NumericSetting {
    pub label: &'static str,
    pub minimum: u16,
    pub maximum: u16,
    pub step: u16,
    pub format: fn(u16) -> String,
    read: fn(&Prefs) -> u16,
    write: fn(&mut Prefs, u16),
}

impl NumericSetting {
    pub fn value(&self, prefs: &Prefs) -> u16 {
        (self.read)(prefs)
    }

    pub fn set(&self, prefs: &mut Prefs, value: u16) {
        (self.write)(prefs, value);
    }
}

macro_rules! define_numeric_settings {
    ($($kind:ident => $($field:ident).+, $label:literal, $min:tt..=$max:tt, $step:literal, $format:expr;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Numeric {
            $($kind,)*
        }

        impl Numeric {
            pub const ALL: &'static [Self] = &[$(Self::$kind,)*];

            pub fn setting(self) -> NumericSetting {
                match self {
                    $(Self::$kind => NumericSetting {
                        label: $label,
                        minimum: $min,
                        maximum: $max,
                        step: $step,
                        format: $format,
                        read: |prefs| prefs.$($field).+,
                        write: |prefs, value| prefs.$($field).+ = value,
                    },)*
                }
            }
        }
    };
}

define_numeric_settings! {
    WindowSize => font_scale.window_scale, "窗口弹幕字号", MIN_FONT_SCALE..=MAX_FONT_SCALE, 1, percentage;
    FullscreenSize => font_scale.fullscreen_scale, "全屏弹幕字号", MIN_FONT_SCALE..=MAX_FONT_SCALE, 1, percentage;
    Weight => font_weight, "字重", 100..=900, 100, |v| v.to_string();
    Outline => outline, "描边强度", 0..=50, 5, |v| format!("{:.0}%", 100. * f32::from(v) / f32::from(Style::STANDARD.outline));
    LineHeight => line_height, "行高", 10..=30, 1, |v| format!("{:.1}×", f32::from(v) / 10.);
    Opacity => opacity, "不透明度", 0..=100, 5, percentage;
    Area => area, "显示区域", 10..=100, 10, percentage;
    ScrollDuration => scroll_duration, "滚动弹幕时长", 10..=200, 5, seconds;
    FixedDuration => fixed_duration, "静态弹幕时长", 10..=200, 5, seconds;
    Cloud => cloud_level, "智能云屏蔽", 0..=11, 1, cloud_level;
}

impl Numeric {
    pub fn from_display(self, value: f64) -> u16 {
        let setting = self.setting();
        let steps = (setting.minimum..=setting.maximum).step_by(usize::from(setting.step));
        if self == Self::ScrollDuration {
            let base = f64::from(Prefs::default().scroll_duration);
            let distance = |duration: u16| (base / f64::from(duration) - value).abs();
            return steps
                .min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
                .unwrap_or(setting.minimum);
        }
        let raw = match self {
            Self::Outline => value * f64::from(Style::STANDARD.outline) / 100.,
            Self::FixedDuration | Self::LineHeight => value * 10.,
            _ => value,
        };
        let step = f64::from(setting.step);
        let offset = ((raw - f64::from(setting.minimum)) / step).round() * step;
        setting.minimum.saturating_add(offset as u16).min(setting.maximum)
    }
}

fn percentage(value: u16) -> String {
    format!("{value}%")
}

fn seconds(value: u16) -> String {
    format!("{:.1} 秒", f32::from(value) / 10.)
}

fn cloud_level(value: u16) -> String {
    if value == 0 {
        "关闭".into()
    } else {
        format!("{value} 级")
    }
}

#[cfg(test)]
mod tests {
    use super::{FontScale, Prefs, Rule, RuleKind, Style, matching_rules};

    #[test]
    fn numeric_edits_follow_displayed_units_and_steps() {
        use super::Numeric;
        assert_eq!(Numeric::ScrollDuration.from_display(2.), 35);
        assert_eq!(Numeric::ScrollDuration.from_display(0.), 200);
        assert_eq!(Numeric::FixedDuration.from_display(3.6), 35);
        assert_eq!(Numeric::Outline.from_display(133.), 20);
        assert_eq!(Numeric::LineHeight.from_display(1.6), 16);
        assert_eq!(Numeric::Opacity.from_display(82.), 80);
        assert_eq!(Numeric::WindowSize.from_display(250.), 200);
    }

    #[test]
    fn searching_rules_preserves_source_indices_and_treats_patterns_as_text() {
        let rules = [
            Rule::Keyword("ABC".into()),
            Rule::Regex("aBc[12]".into()),
            Rule::Keyword("abc1".into()),
        ];
        let matching = |kind, query: &str| matching_rules(rules.iter().map(Rule::parts), kind, query);
        assert_eq!(matching(None, "  aBc "), [0, 1, 2]);
        assert_eq!(matching(Some(RuleKind::Keyword), "BC"), [0, 2]);
        assert_eq!(matching(None, "[1"), [1]);
        assert!(matching(Some(RuleKind::Regex), "abc1").is_empty());
    }

    #[test]
    fn font_scale_controls_share_percent_bounds_and_default() {
        for kind in [super::Numeric::WindowSize, super::Numeric::FullscreenSize] {
            let s = kind.setting();
            assert_eq!((s.minimum, s.maximum, s.step), (50, 200, 1));
            assert_eq!((s.format)(s.value(&Prefs::default())), "100%");
        }
    }

    #[test]
    fn legacy_font_sizes_migrate_once_without_confusing_pixels_and_percent() {
        for (json, window, full) in [
            (r#"{}"#, 100, 100),
            (r#"{"font_size":21,"fullscreen_font_size":26}"#, 100, 100),
            (r#"{"font_size":8,"fullscreen_font_size":60}"#, 50, 200),
            (r#"{"font_size":50,"fullscreen_font_size":13}"#, 200, 50),
            (r#"{"font_size":18,"fullscreen_font_size":22}"#, 85, 84),
            (r#"{"window_scale":50,"fullscreen_scale":150}"#, 50, 150),
        ] {
            let prefs: Prefs = serde_json::from_str(json).unwrap();
            assert_eq!(prefs.font_scale, FontScale { window_scale: window, fullscreen_scale: full });
            let saved = serde_json::to_string(&prefs).unwrap();
            assert_eq!(serde_json::from_str::<Prefs>(&saved).unwrap(), prefs);
        }
    }

    #[test]
    fn outline_strength_is_relative_to_the_standard_preset() {
        let setting = super::Numeric::Outline.setting();
        assert_eq!((setting.format)(0), "0%");
        assert_eq!((setting.format)(Prefs::default().outline), "100%");
        assert_eq!((setting.format)(30), "200%");
    }

    #[test]
    fn scroll_speed_formats_relative_to_default_duration_and_maps_slider_reversibly() {
        let setting = super::Numeric::ScrollDuration.setting();
        let default = Prefs::default().scroll_duration;
        assert_eq!(Prefs::format_scroll_speed(default), "1.00×");
        assert_eq!(Prefs::format_scroll_speed(100), "0.70×");
        assert_eq!(Prefs::format_scroll_speed(35), "2.00×");
        assert_eq!(Prefs::scroll_speed_tooltip(100), "滚过屏幕 10.0 秒（1× = 7 秒）");
        assert_eq!(Prefs::scroll_speed_slider_position(setting.maximum), setting.minimum);
        assert_eq!(Prefs::scroll_speed_slider_position(setting.minimum), setting.maximum);
        for duration in [setting.minimum, default, 100, setting.maximum] {
            let position = Prefs::scroll_speed_slider_position(duration);
            assert_eq!(Prefs::scroll_speed_slider_position(position), duration);
        }
    }

    #[test]
    fn styles_round_trip_and_only_change_typography() {
        let mut prefs = Prefs {
            opacity: 80,
            scroll_duration: 82,
            fixed_duration: 64,
            fixed_speed: true,
            rules: vec![Rule::Keyword("剧透".into())],
            ..Prefs::default()
        };
        let original = prefs.clone();
        assert_eq!(prefs.style(), Style::STANDARD);
        for (style, _) in Style::PRESETS {
            prefs.set_style(style);
            prefs.normalize();
            assert_eq!(prefs.style(), style);
            let saved = serde_json::to_string(&prefs).unwrap();
            assert_eq!(serde_json::from_str::<Prefs>(&saved).unwrap(), prefs);
        }
        prefs.set_style(Style::STANDARD);
        assert_eq!(prefs, original);
        prefs.font_scale.window_scale += 1;
        assert!(!Style::PRESETS.iter().any(|(style, _)| *style == prefs.style()));
    }

    #[test]
    fn normalize_clamps_outliers_without_rounding_in_range_values() {
        let mut prefs = Prefs {
            font_scale: FontScale { window_scale: 49, fullscreen_scale: 201 },
            font_weight: 950,
            outline: 51,
            line_height: 9,
            opacity: 101,
            area: 25,
            scroll_duration: 73,
            fixed_duration: 201,
            cloud_level: 12,
            ..Prefs::default()
        };

        prefs.normalize();

        assert_eq!(
            prefs,
            Prefs {
                font_scale: FontScale { window_scale: 50, fullscreen_scale: 200 },
                font_weight: 900,
                outline: 50,
                line_height: 10,
                opacity: 100,
                area: 25,
                scroll_duration: 73,
                fixed_duration: 200,
                cloud_level: 11,
                ..Prefs::default()
            }
        );
    }
}
