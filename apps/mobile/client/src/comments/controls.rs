use super::Comments;
use danmaku_core::preferences::{AREA_PRESETS, BlockType, Numeric, Prefs, Style};
use std::sync::Arc;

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
}

impl Control {
    pub const ALL: [Self; 16] = [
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
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Enabled => "显示弹幕",
            Self::Style => "弹幕字体",
            Self::Opacity => "弹幕不透明度",
            Self::Area => "弹幕显示区域",
            Self::Subjects => "避开画面主体",
            Self::Duration => "滚动弹幕时长",
            Self::FixedDuration => "固定弹幕时长",
            Self::FixedSpeed => "等速滚动",
            Self::Merge => "合并重复弹幕",
            Self::Convert => "固定转滚动",
            Self::Massive => "密集弹幕",
            Self::Weight => "按权重屏蔽",
            Self::Scroll => "屏蔽滚动弹幕",
            Self::Top => "屏蔽顶部弹幕",
            Self::Bottom => "屏蔽底部弹幕",
            Self::Colored => "屏蔽彩色弹幕",
        }
    }

    fn numeric(self) -> Option<(Numeric, &'static [u16])> {
        Some(match self {
            Self::Opacity => (Numeric::Opacity, &[25, 40, 55, 70, 85, 100]),
            Self::Area => (Numeric::Area, &AREA_PRESETS),
            Self::Duration => (Numeric::ScrollDuration, &[40, 50, 60, 70, 80, 100, 120]),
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
            _ => return None,
        })
    }

    pub fn toggle(self) -> bool {
        self != Self::Style && self.numeric().is_none()
    }

    pub fn labels(self) -> Vec<String> {
        if let Some((kind, values)) = self.numeric() {
            let fmt = kind.setting().format;
            return values.iter().map(|&value| fmt(value)).collect();
        }
        if self == Self::Style {
            return Style::PRESETS
                .iter()
                .map(|(_, name)| (*name).to_owned())
                .collect();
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
                    .unwrap_or(1);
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
            return (setting.format)(setting.value(p));
        }
        self.labels()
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
    fn all_settings_round_trip_without_changing_the_rules() {
        let mut source = Comments::default();
        source
            .edit_rule(None, Some(super::super::Rule::Keyword("样例".into())))
            .unwrap();
        for control in Control::ALL {
            for (index, label) in control.labels().into_iter().enumerate() {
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
