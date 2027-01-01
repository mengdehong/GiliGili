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
pub use bilibili::updates::component_package;

use app_core::{NetworkPrefs, Remote, cache::ResponseCache};
use std::sync::Arc;

#[cfg(feature = "memory-soak")]
pub use bilibili::soak::{
    BenchFixture, benchmark, connect as memory_soak, offline as offline_replay,
    screenshots as screenshot_replay,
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

#[cfg(target_os = "linux")]
pub(crate) fn ensure_tls_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn ensure_tls_provider() {}

pub fn connect(
    prefs: &NetworkPrefs,
    cache: Arc<dyn ResponseCache>,
    budget: MediaBudget,
    version: &'static str,
) -> impl Remote + use<> {
    bilibili::Api::with_network(prefs, cache, budget, version)
}
