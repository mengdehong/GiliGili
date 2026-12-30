mod bilibili;
mod cast;
mod cast_relay;
mod chromecast;
mod dlna;
mod media_http;
mod offline;
mod proxy;
mod playback_relay;

pub use playback_relay::playback_relay;
pub use app_core::{sized_cover_url, width_cover_url};

use app_core::{NetworkPrefs, Remote, cache::ResponseCache};
use std::sync::Arc;

#[cfg(feature = "memory-soak")]
pub use bilibili::soak::{
    connect as memory_soak, offline as offline_replay, screenshots as screenshot_replay,
};

#[derive(Clone, Copy)]
pub enum MediaBudget {
    Standard,
    Compact,
}

impl MediaBudget {
    fn extra_limit(self, limit: usize) -> usize {
        match self {
            Self::Standard => usize::MAX,
            Self::Compact => limit,
        }
    }
}

pub fn connect(
    prefs: &NetworkPrefs,
    cache: Arc<dyn ResponseCache>,
    budget: MediaBudget,
    version: &'static str,
) -> impl Remote + use<> {
    bilibili::Api::with_network(prefs, cache, budget, version)
}
