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

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Prefs {
    pub enabled: bool,
    pub merge: bool,
    pub avoid_subjects: bool,
    pub font_size: u16,
    pub fullscreen_font_size: u16,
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
    pub stable_glyphs: bool,
    pub hover_actions: bool,
    pub blocked: BTreeSet<BlockType>,
    pub cloud_level: u16,
    pub rules: Vec<Rule>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            enabled: true,
            merge: false,
            avoid_subjects: false,
            font_size: 21,
            fullscreen_font_size: 26,
            font_weight: 600,
            outline: 15,
            line_height: 16,
            opacity: 100,
            area: 50,
            scroll_duration: 70,
            fixed_duration: 40,
            massive: false,
            fixed_to_scroll: false,
            fixed_speed: false,
            stable_glyphs: false,
            hover_actions: true,
            blocked: BTreeSet::new(),
            cloud_level: 0,
            rules: Vec::new(),
        }
    }
}

impl Prefs {
    pub(crate) fn has_keyword(&self, keyword: &str) -> bool {
        self.rules
            .iter()
            .any(|rule| matches!(rule, Rule::Keyword(existing) if existing == keyword))
    }

    pub fn normalize(&mut self) {
        self.font_size = self.font_size.clamp(8, 60);
        self.fullscreen_font_size = self.fullscreen_font_size.clamp(8, 60);
        self.font_weight = self.font_weight.clamp(100, 900);
        self.outline = self.outline.min(50);
        self.line_height = self.line_height.clamp(10, 30);
        self.opacity = self.opacity.min(100);
        self.area = self.area.clamp(10, 100);
        self.scroll_duration = self.scroll_duration.clamp(10, 200);
        self.fixed_duration = self.fixed_duration.clamp(10, 200);
        self.cloud_level = self.cloud_level.min(11);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Numeric {
    WindowSize,
    FullscreenSize,
    Weight,
    Outline,
    LineHeight,
    Opacity,
    Area,
    ScrollDuration,
    FixedDuration,
    Cloud,
}

pub(crate) struct NumericSetting {
    pub(crate) kind: Numeric,
    pub(crate) label: &'static str,
    pub(crate) value: u16,
    pub(crate) minimum: u16,
    pub(crate) maximum: u16,
    pub(crate) step: u16,
    pub(crate) format: fn(u16) -> String,
    pub(crate) field: fn(&mut Prefs) -> &mut u16,
}

pub(crate) fn numeric_settings(prefs: &Prefs) -> [NumericSetting; 10] {
    [
        NumericSetting {
            kind: Numeric::WindowSize,
            label: "普通字号",
            value: prefs.font_size,
            minimum: 8,
            maximum: 60,
            step: 1,
            format: |v| format!("{v} px"),
            field: |prefs| &mut prefs.font_size,
        },
        NumericSetting {
            kind: Numeric::FullscreenSize,
            label: "全屏字号",
            value: prefs.fullscreen_font_size,
            minimum: 8,
            maximum: 60,
            step: 1,
            format: |v| format!("{v} px"),
            field: |prefs| &mut prefs.fullscreen_font_size,
        },
        NumericSetting {
            kind: Numeric::Weight,
            label: "字重",
            value: prefs.font_weight,
            minimum: 100,
            maximum: 900,
            step: 100,
            format: |v| v.to_string(),
            field: |prefs| &mut prefs.font_weight,
        },
        NumericSetting {
            kind: Numeric::Outline,
            label: "描边",
            value: prefs.outline,
            minimum: 0,
            maximum: 50,
            step: 5,
            format: |v| format!("{:.1} px", f32::from(v) / 10.),
            field: |prefs| &mut prefs.outline,
        },
        NumericSetting {
            kind: Numeric::LineHeight,
            label: "行高",
            value: prefs.line_height,
            minimum: 10,
            maximum: 30,
            step: 1,
            format: |v| format!("{:.1}×", f32::from(v) / 10.),
            field: |prefs| &mut prefs.line_height,
        },
        NumericSetting {
            kind: Numeric::Opacity,
            label: "不透明度",
            value: prefs.opacity,
            minimum: 0,
            maximum: 100,
            step: 5,
            format: |v| format!("{v}%"),
            field: |prefs| &mut prefs.opacity,
        },
        NumericSetting {
            kind: Numeric::Area,
            label: "显示区域",
            value: prefs.area,
            minimum: 10,
            maximum: 100,
            step: 10,
            format: |v| format!("{v}%"),
            field: |prefs| &mut prefs.area,
        },
        NumericSetting {
            kind: Numeric::ScrollDuration,
            label: "滚动弹幕时长",
            value: prefs.scroll_duration,
            minimum: 10,
            maximum: 200,
            step: 5,
            format: |v| format!("{:.1} 秒", f32::from(v) / 10.),
            field: |prefs| &mut prefs.scroll_duration,
        },
        NumericSetting {
            kind: Numeric::FixedDuration,
            label: "静态弹幕时长",
            value: prefs.fixed_duration,
            minimum: 10,
            maximum: 200,
            step: 5,
            format: |v| format!("{:.1} 秒", f32::from(v) / 10.),
            field: |prefs| &mut prefs.fixed_duration,
        },
        NumericSetting {
            kind: Numeric::Cloud,
            label: "智能云屏蔽",
            value: prefs.cloud_level,
            minimum: 0,
            maximum: 11,
            step: 1,
            format: |v| format!("{v} 级"),
            field: |prefs| &mut prefs.cloud_level,
        },
    ]
}
