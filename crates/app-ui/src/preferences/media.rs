use serde::{Deserialize, Serialize};

use app_core::streams::{AudioQuality, Codec, LiveQuality, VideoQualityPreference};
use media_core::playlist::EndBehavior;

use media_core::playback::{
    Buffer, HardwareDecode, OutputOptions, SuperResolution, VideoSync, Volume,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkProfile {
    #[default]
    Automatic,
    Regular,
    Cellular,
}

impl NetworkProfile {
    const REGULAR_CHOICE: (Self, &'static str) = (Self::Regular, "仅常规");

    pub const CHOICES: &'static [(Self, &'static str)] = &[
        #[cfg(target_os = "linux")]
        (Self::Automatic, "自动切换"),
        Self::REGULAR_CHOICE,
        (Self::Cellular, "仅蜂窝"),
    ];

    pub fn selected_choice(self) -> (Self, &'static str) {
        Self::CHOICES
            .iter()
            .copied()
            .find(|(profile, _)| *profile == self)
            .unwrap_or(Self::REGULAR_CHOICE)
    }

    fn is_cellular(self) -> bool {
        match self {
            Self::Automatic => metered_connection(),
            Self::Regular => false,
            Self::Cellular => true,
        }
    }
}

#[cfg(target_os = "linux")]
fn metered_connection() -> bool {
    std::process::Command::new("nmcli")
        .args([
            "--wait", "1", "--terse", "--fields", "METERED", "general", "status",
        ])
        .env("LC_ALL", "C")
        .output()
        .is_ok_and(|result| {
            result.status.success()
                && matches!(
                    String::from_utf8_lossy(&result.stdout).trim(),
                    "yes" | "yes (guessed)"
                )
        })
}

#[cfg(not(target_os = "linux"))]
fn metered_connection() -> bool {
    false
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct StreamPrefs {
    #[serde(default)]
    pub video_quality: VideoQualityPreference,
    pub audio: AudioQuality,
    pub codecs: Vec<Codec>,
    pub live: LiveQuality,
}

impl Default for StreamPrefs {
    fn default() -> Self {
        Self {
            video_quality: VideoQualityPreference::Automatic,
            audio: AudioQuality::Kbps192,
            codecs: Codec::ALL.to_vec(),
            live: LiveQuality::Original,
        }
    }
}

impl StreamPrefs {
    fn normalize(&mut self) {
        for &codec in Codec::ALL {
            if !self.codecs.contains(&codec) {
                self.codecs.push(codec);
            }
        }
        let mut seen = Vec::new();
        self.codecs.retain(|codec| {
            if seen.contains(codec) {
                return false;
            }
            seen.push(*codec);
            true
        });
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct MediaPrefs {
    pub regular: StreamPrefs,
    pub cellular: StreamPrefs,
    pub network: NetworkProfile,
    pub guest_1080: bool,
    pub hardware: HardwareDecode,
    pub bangumi_super_resolution: SuperResolution,
    pub cdn_host: Option<String>,
    pub live_cdn: Option<String>,
    pub live_display: LiveDisplay,
    pub vod_buffer: Buffer,
    pub live_buffer: Buffer,
    pub sync: VideoSync,
    pub volume: Volume,
    pub wheel_volume: bool,
    pub audio_end: EndBehavior,
    pub window_audio: WindowAudio,
}

#[derive(Clone, Copy)]
pub(crate) enum CdnKind {
    Video,
    Live,
}

impl CdnKind {
    pub(crate) fn preferred(self, prefs: &MediaPrefs) -> Option<&str> {
        match self {
            Self::Video => prefs.cdn_host.as_deref(),
            Self::Live => prefs.live_cdn.as_deref(),
        }
    }

    fn set_preferred(self, prefs: &mut MediaPrefs, host: Option<String>) {
        match self {
            Self::Video => prefs.cdn_host = host,
            Self::Live => prefs.live_cdn = host,
        }
    }
}

#[derive(Clone, Default)]
pub(crate) enum CdnChoice {
    #[default]
    Preferred,
    Automatic,
    Host(String),
}

impl CdnChoice {
    pub(crate) fn host<'a>(&'a self, preferred: Option<&'a str>) -> Option<&'a str> {
        match self {
            Self::Preferred => preferred,
            Self::Automatic => None,
            Self::Host(host) => Some(host),
        }
    }
}

pub(crate) enum MediaChange {
    Volume(u16),
    PreferredCdn(CdnKind, Option<String>),
    LiveDisplay(LiveDisplay),
    AudioEnd(EndBehavior),
}

impl MediaChange {
    pub fn apply(&self, prefs: &mut MediaPrefs) {
        match self {
            Self::Volume(level) => prefs.volume.level = (*level).min(prefs.volume.limit),
            Self::PreferredCdn(kind, host) => kind.set_preferred(prefs, host.clone()),
            Self::LiveDisplay(display) => prefs.live_display = *display,
            Self::AudioEnd(behavior) => prefs.audio_end = *behavior,
        }
    }
}

impl Default for MediaPrefs {
    fn default() -> Self {
        Self {
            regular: StreamPrefs::default(),
            cellular: StreamPrefs {
                audio: AudioQuality::Kbps64,
                live: LiveQuality::Fluent,
                ..StreamPrefs::default()
            },
            network: NetworkProfile::Automatic,
            guest_1080: true,
            hardware: HardwareDecode::Auto,
            bangumi_super_resolution: SuperResolution::Off,
            cdn_host: None,
            live_cdn: None,
            live_display: LiveDisplay::default(),
            vod_buffer: Buffer::VOD,
            live_buffer: Buffer::LIVE,
            sync: VideoSync::Audio,
            volume: Volume::default(),
            wheel_volume: true,
            audio_end: EndBehavior::Advance,
            window_audio: WindowAudio::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowAudio {
    #[default]
    Foreground,
    Mix,
}

impl WindowAudio {
    pub const ALL: [(Self, &'static str); 2] =
        [(Self::Foreground, "仅当前发声"), (Self::Mix, "混合播放")];
}

impl MediaPrefs {
    pub fn stream_profile(&self) -> &StreamPrefs {
        if self.network.is_cellular() {
            &self.cellular
        } else {
            &self.regular
        }
    }

    pub fn output(&self, live: bool, super_resolution: SuperResolution) -> OutputOptions {
        OutputOptions {
            hardware: self.hardware,
            super_resolution,
            sync: self.sync,
            buffer: if live {
                self.live_buffer
            } else {
                self.vod_buffer
            },
            volume: self.volume,
        }
    }

    pub fn normalize(&mut self) {
        self.regular.normalize();
        self.cellular.normalize();
        self.vod_buffer.normalize();
        self.live_buffer.normalize();
        self.live_display.normalize();
        self.volume.normalize();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct LiveDisplay {
    pub danmaku: bool,
    pub chat_medals: ChatMedals,
    pub auto_wear_medal: bool,
    pub danmaku_opacity: u16,
    pub danmaku_size: u16,
    pub danmaku_area: u16,
    pub danmaku_duration: u16,
    pub super_chat: SuperChatDisplay,
    pub super_chat_fullscreen: bool,
    pub super_chat_width: u16,
    pub super_chat_opacity: u16,
    pub super_chat_scale: u16,
}

impl Default for LiveDisplay {
    fn default() -> Self {
        Self {
            danmaku: true,
            chat_medals: ChatMedals::All,
            auto_wear_medal: false,
            danmaku_opacity: 80,
            danmaku_size: 22,
            danmaku_area: 50,
            danmaku_duration: 7,
            super_chat: SuperChatDisplay::Active,
            super_chat_fullscreen: true,
            super_chat_width: 280,
            super_chat_opacity: 90,
            super_chat_scale: 100,
        }
    }
}

impl LiveDisplay {
    fn normalize(&mut self) {
        self.danmaku_opacity = self.danmaku_opacity.min(100);
        self.danmaku_size = self.danmaku_size.clamp(12, 36);
        self.danmaku_area = self.danmaku_area.clamp(10, 100);
        self.danmaku_duration = self.danmaku_duration.clamp(3, 15);
        self.super_chat_width = self.super_chat_width.clamp(160, 420);
        self.super_chat_opacity = self.super_chat_opacity.min(100);
        self.super_chat_scale = self.super_chat_scale.clamp(70, 160);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatMedals {
    #[default]
    All,
    Lit,
    Hidden,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SuperChatDisplay {
    #[default]
    Active,
    Keep,
    Hidden,
}

impl SuperChatDisplay {
    pub const ALL: [(Self, &'static str); 3] = [
        (Self::Active, "有效时间内显示"),
        (Self::Keep, "常驻显示"),
        (Self::Hidden, "不显示"),
    ];
}

#[cfg(test)]
mod tests {
    use super::{CdnKind, MediaChange, MediaPrefs};

    #[test]
    fn clearing_a_preferred_cdn_only_affects_its_playback_kind() {
        let mut prefs = MediaPrefs {
            cdn_host: Some("video.example".into()),
            live_cdn: Some("live.example".into()),
            ..MediaPrefs::default()
        };

        MediaChange::PreferredCdn(CdnKind::Video, None).apply(&mut prefs);
        assert_eq!(prefs.cdn_host, None);
        assert_eq!(prefs.live_cdn.as_deref(), Some("live.example"));

        MediaChange::PreferredCdn(CdnKind::Video, Some("other-video.example".into()))
            .apply(&mut prefs);
        MediaChange::PreferredCdn(CdnKind::Live, None).apply(&mut prefs);
        assert_eq!(prefs.cdn_host.as_deref(), Some("other-video.example"));
        assert_eq!(prefs.live_cdn, None);
    }
}
