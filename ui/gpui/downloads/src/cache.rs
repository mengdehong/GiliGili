use app_core::offline::{Entry, Key, MediaAvailability, State};
use gpui_kit::App;
use media_core::playlist::{Order, Playlist};

pub fn restore_cached_playlist(key: &Key, order: Order, cx: &App) -> Option<Playlist<Key>> {
    let queue = super::global(cx).read(cx);
    let group = queue.get(key)?.group_key();
    let mut entries = queue
        .entries()
        .ok()?
        .iter()
        .filter(|entry| {
            entry.state == State::Complete
                && entry.options.kind() == key.kind
                && entry.group_key() == group
        })
        .filter(|entry| {
            matches!(
                queue.media_availability(&entry.key()),
                Some(MediaAvailability::Available { .. })
            )
        })
        .collect::<Vec<_>>();
    entries.sort_by_key(|entry| entry.episode_order());
    let index = entries.iter().position(|entry| entry.has_key(key))?;
    let keys = entries.into_iter().map(Entry::key).collect();
    Playlist::new(keys, index, order)
}
