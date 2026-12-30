mod account;
mod comments;
mod control_lock;
mod detail;
mod downloads;
pub(super) mod feed;
mod gallery;
pub(super) mod library;
mod live;
mod output;
mod player;
mod rich;
pub(super) mod search;
mod settings;
mod shortcuts;
pub(super) mod sleep_timer;
mod statistics;
pub(crate) mod web;

use crate::kit::back::on_back_press;
use crate::*;

struct Recent<T> {
    owner: u64,
    epoch: u64,
    loaded: nsh_core::time::Instant,
    value: T,
}

impl<T> Recent<T> {
    fn new(owner: u64, epoch: u64, value: T) -> Self {
        Self {
            owner,
            epoch,
            loaded: nsh_core::time::now(),
            value,
        }
    }

    fn get(&self, owner: u64) -> Option<&T> {
        (self.owner == owner
            && self.epoch == nsh_client::snapshots::epoch()
            && nsh_core::time::now().saturating_duration_since(self.loaded)
                < std::time::Duration::from_secs(60))
        .then_some(&self.value)
    }
}

fn video_item(card: &nsh_client::catalog::Card, cover: Option<String>) -> kit::media::Video {
    use kit::media::Video;
    Video {
        title: card.display_title().into_owned(),
        owner: card.owner.clone(),
        cover,
        duration: card.duration,
        views: card.views,
        danmaku: card.danmaku,
        published: card.published_label(),
        progress: card.progress,
        history: card.history_key.is_some(),
        badge: card.badge.clone(),
        fallback: None,
    }
}

#[cfg(test)]
mod tests {
    use super::Recent;
    use std::time::Duration;

    #[test]
    fn recent_values_expire_and_stay_bound_to_the_reader_and_cache_epoch() {
        let epoch = nsh_client::snapshots::epoch();
        let mut entry = Recent::new(3, epoch, 42);
        assert_eq!(entry.get(3), Some(&42));
        assert_eq!(entry.get(4), None);
        entry.epoch = epoch.wrapping_add(1);
        assert_eq!(entry.get(3), None);
        entry.epoch = epoch;
        entry.loaded -= Duration::from_secs(60);
        assert_eq!(entry.get(3), None);
    }
}
