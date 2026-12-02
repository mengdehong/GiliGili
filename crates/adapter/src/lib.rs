mod bilibili;
mod cast;
mod cast_relay;
mod chromecast;
mod dlna;
mod offline;
mod updates;

use app_core::{NetworkPrefs, Remote, cache::ResponseCache};
use std::sync::Arc;

impl Remote for bilibili::Api {}

pub fn connect(
    prefs: &NetworkPrefs,
    cache: Arc<dyn ResponseCache>,
) -> Result<impl Remote + use<>, String> {
    bilibili::Api::with_network(prefs, cache)
}
