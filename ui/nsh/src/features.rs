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
mod search;
mod settings;
mod shortcuts;
pub(super) mod sleep_timer;
mod statistics;

use crate::*;

fn video_item(card: &mobile_client::catalog::Card, cover: Option<String>) -> kit::media::Video {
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
