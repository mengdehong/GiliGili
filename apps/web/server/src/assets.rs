use super::*;
use axum::{
    body::{Body, Bytes},
    extract::Request,
    http::{Method, header},
};
use tower_http::services::ServeDir;

pub struct Assets {
    directory: Option<PathBuf>,
    demo: Option<PathBuf>,
    pub wasm_bytes: u64,
}

#[cfg(feature = "embedded")]
fn embedded(name: &str) -> Option<&'static [u8]> {
    macro_rules! files {
        ($($file:literal),*) => {
            match name {
                $($file => Some(include_bytes!(concat!("../../nsh/dist/",$file))),)*
                _=>None
            }
        }
    }
    files!(
        "index.html",
        "giligili-nsh.wasm",
        "giligili-nsh-host.js",
        "nsh.js",
        "nsh-bindgen.js",
        "danmaku-layer.js",
        "live-player.js",
        "vod-mse.js"
    )
}

#[cfg(not(feature = "embedded"))]
fn embedded(_: &str) -> Option<&'static [u8]> {
    None
}

impl Assets {
    pub fn load(opts: &Options) -> Result<Self, Box<dyn std::error::Error>> {
        #[cfg(feature = "embedded")]
        let directory = opts.dist.clone();
        #[cfg(not(feature = "embedded"))]
        let directory = {
            let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../nsh");
            let dir = opts.dist.clone().unwrap_or_else(|| app.join("dist"));
            let needs_build = opts.dist.is_none()
                && (!dir.join("giligili-nsh.wasm").is_file()
                    || std::fs::read(dir.join("giligili-nsh-host.js")).ok()
                        != std::fs::read(app.join("web/giligili-nsh-host.js")).ok());
            if opts.build || needs_build {
                if opts.dist.is_some() {
                    return Err("--build 与 --dist 不能同时使用".into());
                }
                if !Command::new("bash").arg(app.join("build.sh")).status()?.success() {
                    return Err("构建网页资源失败".into());
                }
            }
            Some(dir)
        };
        let wasm_bytes = if let Some(dir) = &directory {
            if !dir.join("index.html").is_file() {
                return Err("缺少网页首页 index.html".into());
            }
            std::fs::metadata(dir.join("giligili-nsh.wasm"))
                .map(|m| m.len())
                .unwrap_or(0)
        } else {
            embedded("giligili-nsh.wasm").map_or(0, |data| data.len() as u64)
        };
        let demo = opts.demo_media.clone();
        #[cfg(not(feature = "embedded"))]
        let demo = demo
            .or_else(|| Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../website/media")));
        Ok(Self { directory, demo, wasm_bytes })
    }
}

pub fn spa(path: &str) -> bool {
    let last = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    !matches!(
        path.split('/').nth(1),
        Some("bili-api" | "bili-media" | "bili-live" | "demo-media" | "_gate" | "healthz")
    ) && (!last.contains('.') || last.ends_with(".html"))
}

fn range(value: &str, len: usize) -> Option<std::ops::Range<usize>> {
    let (start, end) = value.strip_prefix("bytes=")?.split_once('-')?;
    let (start, end) = if start.is_empty() {
        (len.saturating_sub(end.parse().ok()?), len)
    } else {
        (
            start.parse().ok()?,
            if end.is_empty() {
                len
            } else {
                end.parse::<usize>().ok()?.saturating_add(1).min(len)
            },
        )
    };
    (start < end).then_some(start..end)
}

pub async fn serve(State(app): State<App>, mut req: Request) -> Response {
    if !matches!(*req.method(), Method::GET | Method::HEAD) {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let path = req.uri().path().to_owned();
    let name = if spa(&path) {
        "index.html"
    } else {
        path.trim_start_matches('/')
    };
    if let Some(rest) = path.strip_prefix("/demo-media/") {
        let Some(dir) = &app.assets.demo else {
            return StatusCode::NOT_FOUND.into_response();
        };
        let Ok(uri) = format!("/{rest}").parse() else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        *req.uri_mut() = uri;
        return disk(dir, req).await;
    }
    if let Some(dir) = &app.assets.directory {
        if name == "index.html" {
            *req.uri_mut() = axum::http::Uri::from_static("/index.html");
        }
        return disk(dir, req).await;
    }
    let Some(data) = embedded(name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mime = match name {
        "index.html" => "text/html; charset=utf-8",
        "giligili-nsh.wasm" => "application/wasm",
        _ => "text/javascript; charset=utf-8",
    };
    let mut response = Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "private, no-cache");
    let bytes = if let Some(value) = req.headers().get(header::RANGE) {
        let Some(r) = range(value.to_str().unwrap_or_default(), data.len()) else {
            return (
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{}", data.len()))],
            )
                .into_response();
        };
        response = response.status(206).header(
            header::CONTENT_RANGE,
            format!("bytes {}-{}/{}", r.start, r.end - 1, data.len()),
        );
        &data[r]
    } else {
        data
    };
    response
        .header(header::CONTENT_LENGTH, bytes.len())
        .body(if req.method() == Method::HEAD {
            Body::empty()
        } else {
            Body::from(Bytes::from_static(bytes))
        })
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn disk(dir: &std::path::Path, req: Request) -> Response {
    match ServeDir::new(dir).try_call(req).await {
        Ok(response) => response.map(Body::new),
        Err(err)
            if matches!(
                err.kind(),
                std::io::ErrorKind::NotFound
                    | std::io::ErrorKind::PermissionDenied
                    | std::io::ErrorKind::NotADirectory
            ) =>
        {
            StatusCode::NOT_FOUND.into_response()
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
