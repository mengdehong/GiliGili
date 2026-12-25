use app_core::{Application, NetworkPrefs, RequestError};

pub const DEFAULT_CACHE_LIMIT: u64 = 64 << 20;
pub const CACHE_LIMITS: [u64; 7] = [
    0,
    32 << 20,
    DEFAULT_CACHE_LIMIT,
    128 << 20,
    256 << 20,
    512 << 20,
    NetworkPrefs::MAX_CACHE_BYTES,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheUsage {
    pub http: u64,
    pub pages: u64,
}

pub fn usage(app: &Application) -> Result<CacheUsage, RequestError> {
    let http = app.catalog().cache_stats();
    Ok(CacheUsage {
        http: http.image_bytes.saturating_add(http.network_bytes),
        pages: app.snapshots().stats().bytes,
    })
}

pub fn clear_cache(app: &Application) -> Result<CacheUsage, RequestError> {
    crate::snapshots::invalidate();
    app.catalog().clear_cache();
    app.snapshots().clear();
    usage(app)
}

pub(crate) fn apply(app: &Application, previous: &NetworkPrefs, next: &NetworkPrefs) {
    if previous != next {
        app.set_network(next);
        if previous.cache_max_bytes != next.cache_max_bytes {
            app.catalog().set_cache_max_bytes(next.cache_max_bytes);
        }
    }
}

pub struct Node {
    pub host: String,
    pub sample: Result<app_core::streams::CdnMeasurement, RequestError>,
}

impl crate::Client {
    pub async fn test_cdn(
        &self,
        target: app_core::streams::CdnTarget,
        options: crate::playback::StreamOptions,
    ) -> Result<Vec<Node>, RequestError> {
        use app_core::network::Priority;
        let endpoints = self
            .read(Priority::Interactive, move |app| {
                target.endpoints(app, options.video, options.audio, &options.codecs)
            })
            .await?;
        let mut report = Vec::new();
        for endpoint in endpoints.into_iter().take(4) {
            let host = endpoint.host.clone();
            let sample = self
                .read(Priority::Background, move |app| {
                    app.streams().probe_cdn(&endpoint)
                })
                .await;
            report.push(Node { host, sample });
        }
        Ok(report)
    }
}
