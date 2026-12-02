use app_core::updates::{ReleaseMetadata, Updates};
use serde::Deserialize;
use url::Url;

use crate::bilibili::Api;

const RELEASE_LIMIT: u64 = 1024 * 1024;

#[derive(Deserialize)]
struct ReleaseResponse {
    tag_name: String,
    html_url: String,
}

impl Updates for Api {
    fn latest_release(&self, endpoint: &Url) -> Result<ReleaseMetadata, String> {
        let release: ReleaseResponse = self.public_json(endpoint, RELEASE_LIMIT)?;
        Ok(ReleaseMetadata {
            tag: release.tag_name,
            page: release.html_url,
        })
    }
}
