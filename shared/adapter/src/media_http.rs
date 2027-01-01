use std::{convert::Infallible, net::IpAddr, time::Duration};
use app_core::offline::MediaContent;
use http::{HeaderMap, HeaderValue, Request, Response, StatusCode, header};
use hyper::{body::Incoming, server::conn::http1, service::service_fn};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::task::JoinSet;
use url::Url;
use reqwest::{Client, redirect::Policy};
use crate::bilibili::USER_AGENT;

pub(crate) fn cdn_client(connect_timeout: Duration) -> reqwest::ClientBuilder {
    crate::ensure_tls_provider();
    Client::builder()
        .https_only(true)
        .user_agent(USER_AGENT)
        .no_proxy()
        .no_gzip()
        .redirect(Policy::none())
        .referer(false)
        .retry(reqwest::retry::never())
        .connect_timeout(connect_timeout)
        .pool_idle_timeout(Duration::from_secs(15))
        .pool_max_idle_per_host(3)
}

pub(crate) fn media_url(mut url: Url) -> Option<Url> {
    url.set_password(None).ok()?;
    url.set_username("").ok()?;
    Some(url)
}

pub(crate) fn is_redirect(status: StatusCode) -> bool {
    status.is_redirection() && status != StatusCode::NOT_MODIFIED
}

pub(crate) fn redirect_url(url: &Url, headers: &HeaderMap) -> Option<Url> {
    let location = headers.get_all(header::LOCATION).iter().next_back()?;
    media_url(url.join(location.to_str().ok()?).ok()?)
}

pub(crate) fn is_identity(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::CONTENT_ENCODING)
        .iter()
        .all(|encoding| encoding == "identity")
}

pub(crate) fn parse_range(value: &HeaderValue) -> Option<MediaContent> {
    let (range, total) = value.to_str().ok()?.strip_prefix("bytes ")?.split_once('/')?;
    let (start, end) = range.split_once('-')?;
    let (start, end, total) = (start.parse().ok()?, end.parse().ok()?, total.parse().ok()?);
    (start <= end && end < total).then_some(MediaContent::Partial { start, end, total })
}

pub(crate) async fn serve<F, B>(
    listener: tokio::net::TcpListener,
    peer_ip: IpAddr,
    closed: async_channel::Receiver<()>,
    respond: impl Fn(Request<Incoming>) -> F + Clone + Send + 'static,
) where
    F: Future<Output = Result<Response<B>, Infallible>> + Send + 'static,
    B: hyper::body::Body + Send + 'static,
    B::Data: Send,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _ = closed.recv() => return,
            _ = connections.join_next(), if !connections.is_empty() => {},
            incoming = listener.accept(), if connections.len() < 8 => {
                let Ok((connection, peer)) = incoming else { return; };
                if peer.ip() == peer_ip {
                    let respond = respond.clone();
                    connections.spawn(async move {
                        let _ = http1::Builder::new()
                            .keep_alive(false)
                            .timer(TokioTimer::new())
                            .header_read_timeout(Duration::from_secs(5))
                            .serve_connection(TokioIo::new(connection), service_fn(respond))
                            .await;
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 128,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn parse_range_enforces_strict_bounds_on_arbitrary_headers(
            raw in prop_oneof![
                "[ -~]{0,48}",
                (any::<u64>(), any::<u64>(), any::<u64>())
                    .prop_map(|(a, b, c)| format!("bytes {a}-{b}/{c}")),
                (0u64..=100_000, 0u64..=100_000, 0u64..=100_000)
                    .prop_map(|(a, b, c)| format!("bytes {a}-{b}/{c}")),
            ],
        ) {
            if let Ok(value) = HeaderValue::from_str(&raw)
                && let Some(MediaContent::Partial { start, end, total }) = parse_range(&value)
            {
                prop_assert!(start <= end && end < total);
            }
        }

        #[test]
        fn parse_range_round_trips_valid_ranges_and_rejects_invalid_ones(
            start in 0u64..=1_000_000u64,
            span in 0u64..=1_000_000u64,
            extra in 1u64..=1_000_000u64,
        ) {
            let end = start + span;
            let total = end + extra;
            let valid = HeaderValue::from_str(&format!("bytes {start}-{end}/{total}")).unwrap();
            let matched = matches!(
                parse_range(&valid),
                Some(MediaContent::Partial { start: s, end: e, total: t })
                    if s == start && e == end && t == total
            );
            prop_assert!(matched);
            let bad_total = HeaderValue::from_str(&format!("bytes {start}-{end}/{end}")).unwrap();
            prop_assert!(parse_range(&bad_total).is_none());
            if span > 0 {
                let reversed = HeaderValue::from_str(&format!("bytes {end}-{start}/{total}")).unwrap();
                prop_assert!(parse_range(&reversed).is_none());
            }
        }

        #[test]
        fn media_url_strips_userinfo_without_panicking(
            scheme in prop_oneof![Just("http"), Just("https")],
            user in "[a-z0-9]{0,8}",
            pass in "[a-z0-9]{0,8}",
            host in prop_oneof![Just("example.com"), Just("cdn.bilivideo.com"), Just("127.0.0.1")],
            path in "[a-z0-9/_-]{0,20}",
        ) {
            let auth = if user.is_empty() && pass.is_empty() {
                String::new()
            } else if pass.is_empty() {
                format!("{user}@")
            } else {
                format!("{user}:{pass}@")
            };
            let url = Url::parse(&format!("{scheme}://{auth}{host}/{path}")).unwrap();
            if let Some(clean) = media_url(url) {
                prop_assert!(clean.username().is_empty());
                prop_assert!(clean.password().is_none());
            }
        }
    }
}
