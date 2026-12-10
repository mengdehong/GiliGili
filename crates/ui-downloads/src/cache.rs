use std::num::NonZeroU64;

use app_core::{
    download::GroupKind,
    links::Bvid,
    offline::{Entry, Key, MediaAvailability, State},
};
use gpui_kit::App;
use media_core::playlist::{Order, Playlist};

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub enum GroupKey {
    Album(GroupKind, NonZeroU64),
    Video(Bvid),
}

pub fn group_key(entry: &Entry) -> GroupKey {
    entry.episode.group.as_ref().map_or_else(
        || GroupKey::Video(entry.episode.bvid.clone()),
        |group| GroupKey::Album(group.kind, group.id),
    )
}

pub fn episode_order(entry: &Entry) -> (u32, u32) {
    (
        entry.episode.group.as_ref().map_or(0, |group| group.order),
        entry.episode.part.get(),
    )
}

pub fn restore_cached_playlist(key: &Key, order: Order, cx: &App) -> Option<Playlist<Key>> {
    let queue = super::global(cx).read(cx);
    let group = group_key(queue.get(key)?);
    let mut entries = queue
        .entries()
        .ok()?
        .iter()
        .filter(|entry| {
            entry.state == State::Complete
                && entry.options.kind() == key.kind
                && group_key(entry) == group
        })
        .filter(|entry| {
            matches!(
                queue.media_availability(&entry.key()),
                Some(MediaAvailability::Available { .. })
            )
        })
        .collect::<Vec<_>>();
    entries.sort_by_key(|entry| episode_order(entry));
    let index = entries.iter().position(|entry| entry.has_key(key))?;
    let keys = entries.into_iter().map(Entry::key).collect();
    Playlist::new(keys, index, order)
}
