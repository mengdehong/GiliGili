use super::Comments;
use danmaku_core::preferences::{
    AREA_PRESETS, BlockType, MAX_FONT_SCALE, MIN_FONT_SCALE, Numeric, Prefs, Style,
};
use std::sync::{Arc, LazyLock};

static FONT_SCALES: LazyLock<Vec<u16>> =
    LazyLock::new(|| (MIN_FONT_SCALE..=MAX_FONT_SCALE).collect());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Enabled,
    Style,
    Opacity,
    Area,
    Subjects,
    Duration,
    FixedDuration,
    FixedSpeed,
    Merge,
    Convert,
    Massive,
    Weight,
    Scroll,
    Top,
    Bottom,
    Colored,
    Advanced,
    WindowSize,
    FullscreenSize,
    FontWeight,
    Outline,
    LineHeight,
}

impl Comments {
    pub fn apply_defaults(&mut self, before: &Self, mut after: Self) {
        for c in [
            Control::Enabled,
            Control::Opacity,
            Control::WindowSize,
            Control::FullscreenSize,
            Control::Duration,
            Control::Area,
            Control::Scroll,
            Control::Top,
            Control::Bottom,
            Control::Colored,
            Control::Advanced,
            Control::Weight,
            Control::Subjects,
            Control::Merge,
        ] {
            if c.numeric().is_some() {
                if c.slider_value(before) == c.slider_value(&after) {
                    c.set_slider(&mut after, c.slider_value(self));
                }
            } else if c.selected(before) == c.selected(&after) {
                c.apply(&mut after, c.selected(self));
            }
        }
        *self = after;
    }
}

impl Control {
    pub const ALL: [Self; 22] = [
        Self::Enabled,
        Self::Style,
        Self::Opacity,
        Self::Area,
        Self::Subjects,
        Self::Duration,
        Self::FixedDuration,
        Self::FixedSpeed,
        Self::Merge,
        Self::Convert,
        Self::Massive,
        Self::Weight,
        Self::Scroll,
        Self::Top,
        Self::Bottom,
        Self::Colored,
        Self::Advanced,
        Self::WindowSize,
        Self::FullscreenSize,
        Self::FontWeight,
        Self::Outline,
        Self::LineHeight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Enabled => "显示弹幕",
            Self::Style => "弹幕样式预设",
            Self::WindowSize => "窗口弹幕字号",
            Self::FullscreenSize => "全屏弹幕字号",
            Self::FontWeight => "弹幕字重",
            Self::Outline => "弹幕描边",
            Self::LineHeight => "弹幕行高",
            Self::Opacity => "弹幕不透明度",
            Self::Area => "弹幕显示区域",
            Self::Subjects => "避开画面主体",
            Self::Duration => "滚动速度",
            Self::FixedDuration => "固定弹幕时长",
            Self::FixedSpeed => "等速滚动",
            Self::Merge => "合并重复弹幕",
            Self::Convert => "顶/底类弹幕转滚动",
            Self::Massive => "密集弹幕",
            Self::Weight => "按权重屏蔽",
            Self::Scroll => "屏蔽滚动弹幕",
            Self::Top => "屏蔽顶部弹幕",
            Self::Bottom => "屏蔽底部弹幕",
            Self::Colored => "屏蔽彩色弹幕",
            Self::Advanced => "屏蔽高级弹幕",
        }
    }

    pub fn slider_range(self) -> (u16, u16) {
        match self {
            Self::Duration => (40, 120),
            _ => self.numeric().map_or((0, 0), |(kind, _)| {
                let s = kind.setting();
                (s.minimum, s.maximum)
            }),
        }
    }

    pub fn slider_value(self, config: &Comments) -> u16 {
        self.numeric()
            .map_or(0, |(kind, _)| kind.setting().value(config.prefs()))
    }

    pub fn slider_step(self) -> u16 {
        self.numeric().map_or(1, |(kind, _)| kind.setting().step)
    }

    pub fn slider_from_display(self, value: f64) -> u16 {
        let (min, max) = self.slider_range();
        self.numeric()
            .map_or(0, |(kind, _)| kind.from_display(value).clamp(min, max))
    }

    pub fn slider_label(self, raw: u16) -> String {
        self.numeric()
            .map_or_else(String::new, |(kind, _)| self.format(kind, raw))
    }

    pub fn set_slider(self, config: &mut Comments, value: u16) {
        if let Some((kind, _)) = self.numeric() {
            let (min, max) = self.slider_range();
            kind.setting()
                .set(Arc::make_mut(&mut config.prefs), value.clamp(min, max));
        }
    }

    fn numeric(self) -> Option<(Numeric, &'static [u16])> {
        Some(match self {
            Self::WindowSize => (Numeric::WindowSize, &FONT_SCALES),
            Self::FullscreenSize => (Numeric::FullscreenSize, &FONT_SCALES),
            Self::FontWeight => (
                Numeric::Weight,
                &[100, 200, 300, 400, 500, 600, 700, 800, 900],
            ),
            Self::Outline => (
                Numeric::Outline,
                &[0, 5, 10, 15, 20, 25, 30, 35, 40, 45, 50],
            ),
            Self::LineHeight => (
                Numeric::LineHeight,
                &[
                    10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 22, 24, 26, 28, 30,
                ],
            ),
            Self::Opacity => (Numeric::Opacity, &[25, 40, 55, 70, 85, 100]),
            Self::Area => (Numeric::Area, &AREA_PRESETS),
            Self::Duration => (Numeric::ScrollDuration, &[120, 100, 80, 70, 60, 50, 40]),
            Self::FixedDuration => (Numeric::FixedDuration, &[20, 30, 40, 50, 60, 80, 100]),
            Self::Weight => (Numeric::Cloud, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
            _ => return None,
        })
    }

    fn blocked(self) -> Option<BlockType> {
        Some(match self {
            Self::Scroll => BlockType::Scroll,
            Self::Top => BlockType::Top,
            Self::Bottom => BlockType::Bottom,
            Self::Colored => BlockType::Colored,
            Self::Advanced => BlockType::Advanced,
            _ => return None,
        })
    }

    pub fn toggle(self) -> bool {
        self != Self::Style && self.numeric().is_none()
    }

    fn format(self, kind: Numeric, value: u16) -> String {
        if self == Self::Duration {
            Prefs::format_scroll_speed(value)
        } else {
            (kind.setting().format)(value)
        }
    }

    pub fn labels(self, config: &Comments) -> Vec<String> {
        if let Some((kind, values)) = self.numeric() {
            return values
                .iter()
                .map(|&value| self.format(kind, value))
                .collect();
        }
        if self == Self::Style {
            let mut labels: Vec<_> = Style::PRESETS
                .iter()
                .map(|(_, name)| (*name).to_owned())
                .collect();
            if self.selected(config) == labels.len() {
                labels.push("自定义".into());
            }
            return labels;
        }
        vec!["关闭".into(), "开启".into()]
    }

    pub fn selected(self, config: &Comments) -> usize {
        let p = config.prefs();
        if let Some((kind, values)) = self.numeric() {
            let current = kind.setting().value(p);
            return values
                .iter()
                .enumerate()
                .min_by_key(|(_, v)| v.abs_diff(current))
                .map_or(0, |(i, _)| i);
        }
        if let Some(block) = self.blocked() {
            return usize::from(p.blocked.contains(&block));
        }
        usize::from(match self {
            Self::Style => {
                return Style::PRESETS
                    .iter()
                    .position(|(s, _)| *s == p.style())
                    .unwrap_or(Style::PRESETS.len());
            }
            Self::Enabled => p.enabled,
            Self::Subjects => p.avoid_subjects,
            Self::FixedSpeed => p.fixed_speed,
            Self::Merge => p.merge,
            Self::Convert => p.fixed_to_scroll,
            Self::Massive => p.massive,
            _ => false,
        })
    }

    pub fn value(self, config: &Comments) -> String {
        let p = config.prefs();
        if let Some((kind, _)) = self.numeric() {
            let setting = kind.setting();
            return self.format(kind, setting.value(p));
        }
        self.labels(config)
            .get(self.selected(config))
            .cloned()
            .unwrap_or_default()
    }

    pub fn apply(self, config: &mut Comments, index: usize) {
        let prefs: &mut Prefs = Arc::make_mut(&mut config.prefs);
        if let Some((kind, values)) = self.numeric() {
            if let Some(v) = values.get(index) {
                kind.setting().set(prefs, *v);
            }
            return;
        }
        if self == Self::Style {
            if let Some((style, _)) = Style::PRESETS.get(index) {
                prefs.set_style(*style);
            }
            return;
        }
        if index > 1 {
            return;
        }
        let on = index == 1;
        if let Some(block) = self.blocked() {
            if on {
                prefs.blocked.insert(block);
            } else {
                prefs.blocked.remove(&block);
            }
            return;
        }
        match self {
            Self::Enabled => prefs.enabled = on,
            Self::Subjects => prefs.avoid_subjects = on,
            Self::FixedSpeed => prefs.fixed_speed = on,
            Self::Merge => prefs.merge = on,
            Self::Convert => prefs.fixed_to_scroll = on,
            Self::Massive => prefs.massive = on,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_and_player_send_the_same_font_scale_to_the_overlay() {
        use crate::overlay::Style;

        for (control, full) in [
            (Control::WindowSize, false),
            (Control::FullscreenSize, true),
        ] {
            let mut config = Comments::default();
            assert_eq!(control.slider_range(), (50, 200));
            assert_eq!(control.value(&config), "100%");
            assert_eq!(control.labels(&config).len(), 151);
            for percent in 50..=200 {
                control.apply(&mut config, usize::from(percent - 50));
                assert_eq!(control.slider_value(&config), percent);
                assert_eq!(Style::new(&config, full).scale, percent);
                assert_eq!(Style::new(&config, !full).scale, 100);
                control.set_slider(&mut config, 250 - percent);
                assert_eq!(control.selected(&config), usize::from(200 - percent));
                assert_eq!(control.value(&config), format!("{}%", 250 - percent));
            }
        }
    }

    #[test]
    fn defaults_preserve_unrelated_session_edits_and_refresh_rules() {
        let before = Comments::default();
        let mut session = before.clone();
        Control::Opacity.set_slider(&mut session, 83);
        let mut after = before.clone();
        Control::Merge.apply(&mut after, 1);
        after
            .edit_rule(None, Some(super::super::Rule::Keyword("测试".into())))
            .unwrap();
        session.apply_defaults(&before, after.clone());
        assert_eq!(Control::Opacity.slider_value(&session), 83);
        assert_eq!(Control::Merge.selected(&session), 1);
        assert!(Arc::ptr_eq(&after.filter, &session.filter));
        Control::Opacity.set_slider(&mut after, 64);
        session.apply_defaults(&before, after);
        assert_eq!(Control::Opacity.slider_value(&session), 64);
    }

    #[test]
    fn all_settings_round_trip_without_changing_the_rules() {
        let mut source = Comments::default();
        source
            .edit_rule(None, Some(super::super::Rule::Keyword("样例".into())))
            .unwrap();
        for control in Control::ALL {
            for (index, label) in control.labels(&source).into_iter().enumerate() {
                let mut config = source.clone();
                control.apply(&mut config, index);
                assert_eq!(control.selected(&config), index);
                assert_eq!(control.value(&config), label);
                assert!(Arc::ptr_eq(&source.filter, &config.filter));
                assert_eq!(config.rules(), source.rules());
                let encoded = serde_json::to_string(&config).unwrap();
                assert_eq!(serde_json::from_str::<Comments>(&encoded).unwrap(), config);
            }
        }
    }
}
