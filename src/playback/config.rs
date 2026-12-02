use serde::{Deserialize, Serialize};

use super::{HardwareDecode, SuperResolution};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum VideoSync {
    #[default]
    Audio,
    Desync,
}

impl VideoSync {
    pub const ALL: [(Self, &'static str); 2] =
        [(Self::Audio, "以音频为准"), (Self::Desync, "不校正")];

    pub const fn option(self) -> &'static str {
        match self {
            Self::Audio => "audio",
            Self::Desync => "desync",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Buffer {
    pub mib: u16,
    pub seconds: u16,
}

impl Buffer {
    pub const VOD: Self = Self {
        mib: 64,
        seconds: 30,
    };
    pub const LIVE: Self = Self {
        mib: 32,
        seconds: 5,
    };
    pub const MIB_RANGE: (u16, u16, u16) = (8, 512, 8);
    pub const SECONDS_RANGE: (u16, u16, u16) = (1, 300, 1);

    pub fn normalize(&mut self) {
        self.mib = self.mib.clamp(Self::MIB_RANGE.0, Self::MIB_RANGE.1);
        self.seconds = self
            .seconds
            .clamp(Self::SECONDS_RANGE.0, Self::SECONDS_RANGE.1);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Volume {
    pub level: u16,
    pub limit: u16,
}

impl Default for Volume {
    fn default() -> Self {
        Self {
            level: 100,
            limit: 100,
        }
    }
}

impl Volume {
    pub const LIMIT_RANGE: (u16, u16, u16) = (100, 300, 1);

    pub fn normalize(&mut self) {
        self.limit = self.limit.clamp(Self::LIMIT_RANGE.0, Self::LIMIT_RANGE.1);
        self.level = self.level.min(self.limit);
    }
}

#[derive(Clone, Copy)]
pub struct OutputOptions {
    pub hardware: HardwareDecode,
    pub super_resolution: SuperResolution,
    pub sync: VideoSync,
    pub buffer: Buffer,
    pub volume: Volume,
}
