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
    use super::{SettingsCategory as Category, SettingsSection as Section};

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
