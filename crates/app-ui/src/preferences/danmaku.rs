use std::{collections::BTreeSet, num::NonZeroU64};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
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
