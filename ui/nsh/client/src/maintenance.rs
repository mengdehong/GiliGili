use crate::preferences::Network;
use app_core::{Application, RequestError, accounts::Identity};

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

pub fn clear_account_and_cache_data(app: &Application) {
    crate::snapshots::invalidate();
    app.catalog().clear_cache();
    app.snapshots().clear();
    let accounts = crate::account::snapshot(app).ok();
    if let Ok(history) = app.history() {
        let _ = history.delete_local_history(Identity::Guest, None);
        if let Some(snapshot) = &accounts {
            for account in &snapshot.accounts {
                let _ = history.delete_local_history(Identity::Saved(account.mid), None);
            }
        }
        let _ = history.clear_search_history();
    }
    if let Some(snapshot) = accounts {
        for account in snapshot.accounts {
            let _ = crate::account::forget_local(app, account.mid);
        }
    }
    crate::history::invalidate();
}

pub fn apply(app: &Application, previous: &Network, next: &Network) {
    if previous != next {
        app.set_network(&next.requests());
    }
}

pub struct Node {
    pub host: String,
    pub sample: Result<app_core::streams::CdnMeasurement, RequestError>,
}

const MAX_CDN_PROBES: usize = 4;

fn probe_endpoints<F>(endpoints: Vec<app_core::streams::CdnEndpoint>, probe: F) -> Vec<Node>
where
    F: Fn(
            &app_core::streams::CdnEndpoint,
        ) -> Result<app_core::streams::CdnMeasurement, RequestError>
        + Sync,
{
    let endpoints: Vec<_> = endpoints.into_iter().take(MAX_CDN_PROBES).collect();
    if endpoints.is_empty() {
        return Vec::new();
    }
    let context = app_core::network::ReadContext::current();
    let run = |endpoint: &app_core::streams::CdnEndpoint| {
        if context.cancelled() {
            return Err(RequestError::Unavailable("请求已取消。".into()));
        }
        context.run(|| probe(endpoint))
    };
    #[cfg(target_arch = "wasm32")]
    {
        return endpoints
            .into_iter()
            .map(|endpoint| {
                let sample = run(&endpoint);
                Node {
                    host: endpoint.host,
                    sample,
                }
            })
            .collect();
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        if endpoints.len() == 1 {
            return endpoints
                .into_iter()
                .map(|endpoint| {
                    let sample = run(&endpoint);
                    Node {
                        host: endpoint.host,
                        sample,
                    }
                })
                .collect();
        }
        let samples = std::thread::scope(|threads| {
            let mut handles = Vec::with_capacity(endpoints.len().saturating_sub(1));
            for endpoint in &endpoints[1..] {
                let run = &run;
                handles.push(threads.spawn(move || run(endpoint)));
            }
            let mut samples = Vec::with_capacity(endpoints.len());
            if let Some(first) = endpoints.first() {
                samples.push(run(first));
            }
            for handle in handles {
                samples.push(handle.join().unwrap_or_else(|_| {
                    Err(RequestError::Retryable("测速任务执行失败，请重试。".into()))
                }));
            }
            samples
        });
        endpoints
            .into_iter()
            .zip(samples)
            .map(|(endpoint, sample)| Node {
                host: endpoint.host,
                sample,
            })
            .collect()
    }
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
        if endpoints.is_empty() {
            return Ok(Vec::new());
        }
        self.read(Priority::Background, move |app| {
            Ok(probe_endpoints(endpoints, |endpoint| {
                app.streams().probe_cdn(endpoint)
            }))
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_endpoints_runs_up_to_four_probes_in_parallel_preserving_host_order() {
        use std::sync::{
            Barrier,
            atomic::{AtomicUsize, Ordering},
        };
        use std::time::Duration;

        let endpoints: Vec<_> = (1..=5)
            .map(|i| app_core::streams::CdnEndpoint {
                host: format!("cdn-{i}.bilivideo.com"),
                url: format!("https://cdn-{i}.bilivideo.com/stream.m4s"),
                referer: "https://www.bilibili.com/".to_owned(),
            })
            .collect();

        let barrier = Barrier::new(4);
        let calls = AtomicUsize::new(0);
        let nodes = probe_endpoints(endpoints.clone(), |endpoint| {
            calls.fetch_add(1, Ordering::SeqCst);
            barrier.wait();
            if endpoint.host.starts_with("cdn-2") || endpoint.host.starts_with("cdn-4") {
                Err(RequestError::Network(
                    app_core::network::NetworkFailure::Timeout,
                ))
            } else {
                Ok(app_core::streams::CdnMeasurement {
                    latency: Duration::from_millis(25),
                    bytes_per_second: 10_000_000,
                })
            }
        });
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        assert_eq!(
            nodes.iter().map(|n| n.host.as_str()).collect::<Vec<_>>(),
            [
                "cdn-1.bilivideo.com",
                "cdn-2.bilivideo.com",
                "cdn-3.bilivideo.com",
                "cdn-4.bilivideo.com",
            ]
        );
        assert!(nodes[0].sample.is_ok());
        assert!(nodes[1].sample.is_err());
        assert!(nodes[2].sample.is_ok());
        assert!(nodes[3].sample.is_err());

        let scope = app_core::network::ReadScope::default();
        let ctx = scope.context(app_core::network::Priority::Background);
        scope.cancel();
        let skipped = AtomicUsize::new(0);
        let cancelled = ctx.run(|| {
            probe_endpoints(endpoints, |_| {
                skipped.fetch_add(1, Ordering::SeqCst);
                Ok(app_core::streams::CdnMeasurement {
                    latency: Duration::ZERO,
                    bytes_per_second: 0,
                })
            })
        });
        assert_eq!(skipped.load(Ordering::SeqCst), 0);
        assert_eq!(cancelled.len(), 4);
        assert!(cancelled.iter().all(|node| node.sample.is_err()));
    }
}
