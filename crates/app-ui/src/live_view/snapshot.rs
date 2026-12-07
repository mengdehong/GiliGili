use std::{num::NonZeroU64, sync::Arc};

use app_core::{live_events::LiveDanmaku, streams::LiveRoomInfo};

use super::{LiveView, anchor::Profile};

pub(crate) struct LiveSnapshot {
    pub(super) room: NonZeroU64,
    pub(super) info: Arc<LiveRoomInfo>,
    pub(super) anchor: Option<Profile>,
    pub(super) chat_rows: Vec<LiveDanmaku>,
}

impl LiveSnapshot {
    pub(crate) fn estimated_bytes(&self) -> usize {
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
    pub(crate) fn room_id(&self) -> NonZeroU64 {
        self.room
    }

    pub(crate) fn snapshot(&self) -> Option<LiveSnapshot> {
        Some(LiveSnapshot {
            room: self.room,
            info: self.info.clone()?,
            anchor: self
                .anchor
                .as_ref()
                .and_then(|anchor| anchor.profile.clone()),
            chat_rows: self.messages.retained_chat(self.chat.shields()),
        })
    }
}

fn string_bytes(value: Option<&String>) -> usize {
    value.map_or(0, String::capacity)
}

fn message_bytes(message: &LiveDanmaku) -> usize {
    message.text.capacity()
        + message
            .sender
            .as_ref()
            .map_or(0, |sender| sender.name.capacity())
        + message
            .medal
            .as_ref()
            .map_or(0, |medal| medal.name.capacity())
        + message.image.as_ref().map_or(0, |url| url.as_str().len())
        + message.emotes.capacity() * size_of::<(String, url::Url)>()
        + message
            .emotes
            .iter()
            .map(|(text, url)| text.capacity() + url.as_str().len())
            .sum::<usize>()
        + string_bytes(message.id.as_ref())
        + message
            .reply_to
            .as_ref()
            .map_or(0, |sender| sender.name.capacity())
}
