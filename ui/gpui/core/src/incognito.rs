use gpui_kit::Global;

use crate::preferences::Settings;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Incognito {
    Off,
    Temporary,
    Persistent,
}

impl Global for Incognito {}

impl Incognito {
    pub fn from_settings(settings: &Settings) -> Self {
        if settings.persistent_incognito {
            Self::Persistent
        } else {
            Self::Off
        }
    }

    pub fn is_enabled(self) -> bool {
        self != Self::Off
    }

    pub fn toggled(self) -> Self {
        if self.is_enabled() {
            Self::Off
        } else {
            Self::Temporary
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "无痕模式",
            Self::Temporary => "临时无痕模式",
            Self::Persistent => "永久无痕模式",
        }
    }
}
