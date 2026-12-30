use std::{num::NonZeroU64, sync::Arc};

use app_core::{live_events::LiveDanmaku, streams::LiveRoomInfo};
use ui_core::preferences::media::PlaybackLayout;

use super::{LiveView, anchor::Profile};

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub enum LiveVisit {
    Open(NonZeroU64),
    Restore {
        room: NonZeroU64,
        theater: bool,
    },
    Resume {
        room: NonZeroU64,
        theater: bool,
        paused: bool,
        muted: bool,
        audio_only: bool,
    },
}

impl LiveVisit {
    pub(super) fn presentation(self, layout: PlaybackLayout) -> (NonZeroU64, bool) {
        match self {
            Self::Open(room) => (room, layout == PlaybackLayout::Theater),
            Self::Restore { room, theater } | Self::Resume { room, theater, .. } => (room, theater),
        }
    }
}

pub struct LiveSnapshot {
    pub(super) room: NonZeroU64,
    pub(super) playback: Option<LiveControls>,
    pub(super) info: Arc<LiveRoomInfo>,
    pub(super) anchor: Option<Profile>,
    pub(super) chat_rows: Vec<LiveDanmaku>,
}

pub(super) struct LiveControls {
    pub(super) paused: bool,
    pub(super) muted: bool,
    pub(super) fit: media_core::playback::PictureFit,
    pub(super) quality: Option<u32>,
    pub(super) cdn: ui_core::preferences::media::CdnChoice,
}

impl LiveSnapshot {
    pub fn estimated_bytes(&self) -> usize {
        let info = &self.info;
        size_of::<Self>()
            + size_of::<LiveRoomInfo>()
            + info.title.capacity()
            + string_bytes(info.area_name.as_ref())
            + string_bytes(info.cover.as_ref())
            + self.anchor.as_ref().map_or(0, |profile| {
                profile.name.capacity()
                    + string_bytes(profile.avatar.as_ref())
                    + profile.description.capacity()
            })
            + self.chat_rows.capacity() * size_of::<LiveDanmaku>()
            + self.chat_rows.iter().map(message_bytes).sum::<usize>()
    }
}

impl LiveView {
    pub fn can_detach(&self) -> bool {
        ui_core::capabilities().multi_window
            && !self.audio_only
            && !self.player_window.in_pip()
            && self.active().is_some()
    }

    pub fn detach(&self) -> Option<(LiveVisit, LiveSnapshot)> {
        if !self.can_detach() {
            return None;
        }
        let mut snapshot = self.snapshot()?;
        snapshot.playback = Some(LiveControls {
            paused: self.active()?.paused,
            muted: self.volume.muted(),
            fit: self.fit,
            quality: self.quality,
            cdn: self.cdn.clone(),
        });
        Some((self.visit(), snapshot))
    }

    pub fn visit(&self) -> LiveVisit {
        LiveVisit::Restore { room: self.room, theater: self.theater }
    }

    pub fn save_for_update(&self, cx: &gpui_kit::App) -> Option<LiveVisit> {
        let current = super::LiveAccounts::current(cx);
        if self.accounts.playback != current.playback || self.accounts.history != current.history {
            return None;
        }
        let paused = match &self.state {
            super::State::Active(active) => active.paused,
            super::State::Loading { paused, .. } => *paused,
            _ => return None,
        };
        Some(LiveVisit::Resume {
            room: self.room,
            theater: self.theater,
            paused,
            muted: self.volume.muted(),
            audio_only: self.audio_only,
        })
    }

    pub fn snapshot(&self) -> Option<LiveSnapshot> {
        Some(LiveSnapshot {
            playback: None,
            room: self.room,
            info: self.info.clone()?,
            anchor: self.anchor.as_ref().and_then(|anchor| anchor.profile.clone()),
            chat_rows: self.messages.retained_chat(self.chat.shields()),
        })
    }
}

fn string_bytes(value: Option<&String>) -> usize {
    value.map_or(0, String::capacity)
}

fn message_bytes(message: &LiveDanmaku) -> usize {
    message.text.capacity()
        + message.sender.as_ref().map_or(0, |sender| sender.name.capacity())
        + message.medal.as_ref().map_or(0, |medal| medal.name.capacity())
        + message.image.as_ref().map_or(0, |url| url.as_str().len())
        + message.emotes.capacity() * size_of::<(String, url::Url)>()
        + message
            .emotes
            .iter()
            .map(|(text, url)| text.capacity() + url.as_str().len())
            .sum::<usize>()
        + string_bytes(message.id.as_ref())
        + message.reply_to.as_ref().map_or(0, |sender| sender.name.capacity())
}
