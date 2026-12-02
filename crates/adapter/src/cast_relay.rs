use std::{
    convert::Infallible,
    io::{self, Read},
    net::{IpAddr, TcpListener},
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    thread,
    time::Duration,
};

use hyper::{
    Method, Request, Response, StatusCode,
    body::{Body, Bytes, Frame, Incoming},
    header::{self, HeaderValue},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use media_core::source::Media;
use tokio::{
    runtime,
    sync::{mpsc, oneshot},
    task::JoinSet,
};
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig, TlsProvider},
};

use crate::bilibili::USER_AGENT;

pub(crate) const CONTENT_FEATURES: &str = "DLNA.ORG_OP=01;DLNA.ORG_CI=0";
pub(crate) const MIME_TYPE: &str = "video/mp4";
const PROBE_RANGE: HeaderValue = HeaderValue::from_static("bytes=0-0");

pub(crate) struct Relay {
    uri: String,
    close: async_channel::Sender<()>,
}

pub(crate) fn cdn_agent() -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    Agent::config_builder()
        .https_only(true)
        .tls_config(tls)
        .user_agent(USER_AGENT)
        .max_redirects(2)
        .http_status_as_error(false)
        .timeout_resolve(Some(Duration::from_secs(3)))
        .timeout_connect(Some(Duration::from_secs(4)))
        .timeout_recv_response(Some(Duration::from_secs(5)))
        .timeout_per_read(Some(Duration::from_secs(8)))
        .timeout_per_write(Some(Duration::from_secs(5)))
        .build()
        .new_agent()
}

impl Relay {
    pub(crate) fn start(
        local: IpAddr,
        renderer: IpAddr,
        media: Media,
        agent: Agent,
    ) -> Result<Self, String> {
        let upstream = Upstream::new(media, agent)?;
        let listener =
            TcpListener::bind((local, 0)).map_err(|_| "无法在局域网接口上启动投屏服务。")?;
        let address = listener
            .local_addr()
            .map_err(|_| "无法读取投屏服务的地址。")?;
        listener
            .set_nonblocking(true)
            .map_err(|_| "无法配置投屏服务。")?;
        let runtime = runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(8)
            .build()
            .map_err(|_| "无法启动投屏服务。")?;
        let listener = {
            let _runtime = runtime.enter();
            tokio::net::TcpListener::from_std(listener).map_err(|_| "无法启动投屏服务。")?
        };
        let path = format!("/{}.mp4", uuid::Uuid::new_v4().simple());
        let uri = format!("http://{address}{path}");
        let (close, closed) = async_channel::bounded(1);
        thread::Builder::new()
            .name("giligili-cast-relay".into())
            .spawn(move || {
                runtime.block_on(serve(
                    listener,
                    renderer,
                    path.into(),
                    upstream.into(),
                    closed,
                ));
                runtime.shutdown_background();
            })
            .map_err(|_| "无法启动投屏服务。")?;
        Ok(Self { uri, close })
    }

    pub(crate) fn uri(&self) -> &str {
        &self.uri
    }

    pub(crate) fn close(&self) -> bool {
        self.close.close()
    }
}

async fn serve(
    listener: tokio::net::TcpListener,
    renderer: IpAddr,
    path: Arc<str>,
    upstream: Arc<Upstream>,
    closed: async_channel::Receiver<()>,
) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _ = closed.recv() => return,
            _ = connections.join_next(), if !connections.is_empty() => {},
            incoming = listener.accept(), if connections.len() < 8 => {
                let Ok((connection, peer)) = incoming else { return; };
                if peer.ip() == renderer {
                    let path = path.clone();
                    let upstream = upstream.clone();
                    connections.spawn(async move {
                        let _ = http1::Builder::new()
                            .keep_alive(false)
                            .timer(TokioTimer::new())
                            .header_read_timeout(Duration::from_secs(5))
                            .serve_connection(TokioIo::new(connection), service_fn(move |request| {
                                respond(request, path.clone(), upstream.clone())
                            }))
                            .await;
                    });
                }
            }
        }
    }
}

async fn respond(
    request: Request<Incoming>,
    path: Arc<str>,
    upstream: Arc<Upstream>,
) -> Result<Response<RelayBody>, Infallible> {
    if request.uri().path_and_query().map(|value| value.as_str()) != Some(path.as_ref()) {
        return Ok(reply(StatusCode::NOT_FOUND));
    }
    let method = request.method().clone();
    if method == Method::OPTIONS {
        let mut response = reply(StatusCode::NO_CONTENT);
        let headers = response.headers_mut();
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, HEAD, OPTIONS"),
        );
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("Range"),
        );
        return Ok(response);
    }
    if method != Method::GET && method != Method::HEAD {
        let mut response = reply(StatusCode::METHOD_NOT_ALLOWED);
        response.headers_mut().insert(
            header::ALLOW,
            HeaderValue::from_static("GET, HEAD, OPTIONS"),
        );
        return Ok(response);
    }
    let range = request.headers().get(header::RANGE).cloned();
    let (send, ready) = oneshot::channel();
    tokio::task::spawn_blocking(move || {
        if let Some(response) = upstream.fetch(&method, range.as_ref(), || send.is_closed()) {
            send_media(response, method, send);
        }
    });
    Ok(ready
        .await
        .unwrap_or_else(|_| reply(StatusCode::BAD_GATEWAY)))
}

fn send_media(
    remote: Response<ureq::Body>,
    method: Method,
    ready: oneshot::Sender<Response<RelayBody>>,
) {
    let status = remote.status();
    let mut response = reply(status);
    let headers = response.headers_mut();
    if let Some(range) = remote.headers().get(header::CONTENT_RANGE) {
        headers.insert(header::CONTENT_RANGE, range.clone());
    }
    if status == StatusCode::RANGE_NOT_SATISFIABLE {
        let _ = ready.send(response);
        return;
    }
    if let Some(length) = remote.headers().get(header::CONTENT_LENGTH) {
        headers.insert(header::CONTENT_LENGTH, length.clone());
    }
    let content_type = remote
        .headers()
        .get(header::CONTENT_TYPE)
        .filter(|value| value.as_bytes().starts_with(b"multipart/byteranges;"))
        .cloned()
        .unwrap_or_else(|| HeaderValue::from_static(MIME_TYPE));
    headers.insert(header::CONTENT_TYPE, content_type);
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    headers.insert(
        "contentfeatures.dlna.org",
        HeaderValue::from_static(CONTENT_FEATURES),
    );
    headers.insert(
        "transfermode.dlna.org",
        HeaderValue::from_static("Streaming"),
    );
    if method == Method::HEAD {
        let _ = ready.send(response);
        return;
    }
    let (chunks, body) = mpsc::channel(2);
    *response.body_mut() = RelayBody(Some(body));
    if ready.send(response).is_err() {
        return;
    }
    let mut reader = remote.into_body().into_reader();
    let mut buffer = [0; 64 * 1024];
    while !chunks.is_closed() {
        match reader.read(&mut buffer) {
            Ok(0) => return,
            Ok(size) => {
                if chunks
                    .blocking_send(Ok(Frame::data(Bytes::copy_from_slice(&buffer[..size]))))
                    .is_err()
                {
                    return;
                }
            }
            Err(error) => {
                let _ = chunks.blocking_send(Err(error));
                return;
            }
        }
    }
}

struct RelayBody(Option<mpsc::Receiver<Result<Frame<Bytes>, io::Error>>>);

impl Body for RelayBody {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
        match self.0.as_mut() {
            Some(chunks) => chunks.poll_recv(cx),
            None => Poll::Ready(None),
        }
    }

    fn is_end_stream(&self) -> bool {
        self.0.is_none()
    }
}

fn reply(status: StatusCode) -> Response<RelayBody> {
    let mut response = Response::new(RelayBody(None));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    headers.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("Accept-Ranges, Content-Length, Content-Range"),
    );
    response
}

struct Upstream {
    agent: Agent,
    urls: Vec<String>,
    referer: String,
}

impl Upstream {
    fn new(media: Media, agent: Agent) -> Result<Self, String> {
        let mut upstream = Self {
            agent,
            urls: media
                .candidates
                .into_iter()
                .filter(|candidate| candidate.audio.is_none())
                .map(|candidate| candidate.url)
                .collect(),
            referer: media.referer,
        };
        let working = upstream
            .urls
            .iter()
            .position(|url| {
                upstream
                    .request(url, &Method::GET, Some(&PROBE_RANGE))
                    .is_some_and(|response| response.status() == StatusCode::PARTIAL_CONTENT)
            })
            .ok_or_else(|| "无法读取可投屏的哔哩哔哩视频流。".to_owned())?;
        upstream.urls[..=working].rotate_right(1);
        Ok(upstream)
    }

    fn fetch(
        &self,
        method: &Method,
        range: Option<&HeaderValue>,
        cancelled: impl Fn() -> bool,
    ) -> Option<Response<ureq::Body>> {
        let mut unsatisfiable = None;
        let expected = if range.is_some() {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        };
        for url in &self.urls {
            if cancelled() {
                return None;
            }
            if let Some(response) = self.request(url, method, range) {
                if response.status() == expected
                    && (method != Method::HEAD
                        || response.headers().contains_key(header::CONTENT_LENGTH))
                {
                    return Some(response);
                }
                if response.status() == StatusCode::RANGE_NOT_SATISFIABLE && range.is_some() {
                    unsatisfiable = Some(response);
                }
            }
            if method == Method::HEAD
                && !cancelled()
                && let Some(mut probe) =
                    self.request(url, &Method::GET, range.or(Some(&PROBE_RANGE)))
            {
                if probe.status() == StatusCode::RANGE_NOT_SATISFIABLE && range.is_some() {
                    unsatisfiable = Some(probe);
                    continue;
                }
                if probe.status() != StatusCode::PARTIAL_CONTENT {
                    continue;
                }
                if range.is_none() {
                    let Some(length) = probe
                        .headers()
                        .get(header::CONTENT_RANGE)
                        .and_then(|value| value.to_str().ok())
                        .and_then(|value| value.rsplit_once('/'))
                        .and_then(|(_, size)| size.parse::<u64>().ok())
                    else {
                        continue;
                    };
                    probe.headers_mut().remove(header::CONTENT_RANGE);
                    probe
                        .headers_mut()
                        .insert(header::CONTENT_LENGTH, HeaderValue::from(length));
                    *probe.status_mut() = StatusCode::OK;
                }
                return Some(probe);
            }
        }
        unsatisfiable
    }

    fn request(
        &self,
        url: &str,
        method: &Method,
        range: Option<&HeaderValue>,
    ) -> Option<Response<ureq::Body>> {
        let request = if method == Method::HEAD {
            self.agent.head(url)
        } else {
            self.agent.get(url)
        };
        let mut request = request
            .header(header::REFERER, &self.referer)
            .header(header::ACCEPT_ENCODING, "identity");
        if let Some(range) = range {
            request = request.header(header::RANGE, range);
        }
        request.call().ok()
    }
}
