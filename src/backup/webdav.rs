use std::{path::Path, time::Duration};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use ureq::{
    Agent, Body,
    http::{HeaderValue, Method, Request, Response, StatusCode, header},
    tls::{RootCerts, TlsConfig, TlsProvider},
};
use url::Url;

use super::{Format, Import, MAX_JSON_BYTES, Settings, read_bounded};

const PROPFIND_BODY: &str = r#"<propfind xmlns="DAV:"><prop><resourcetype/></prop></propfind>"#;
const MAX_PROPFIND_BYTES: usize = 64 * 1024;
const INVALID_ADDRESS: &str = "请输入有效的 HTTP 或 HTTPS WebDAV 地址。";

#[derive(Clone, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub(crate) struct WebDavPrefs {
    pub address: String,
    pub username: String,
    pub password: String,
    pub directory: String,
}

impl WebDavPrefs {
    pub fn check(&self) -> Result<(), String> {
        let directory = self.destination(false)?;
        let method = Method::from_bytes(b"PROPFIND").expect("PROPFIND is an HTTP method");
        let mut response = self.request(
            method,
            &directory,
            Some("application/xml; charset=utf-8"),
            PROPFIND_BODY.as_bytes(),
        )?;
        if response.status() != StatusCode::MULTI_STATUS {
            return Err("服务器未返回 WebDAV 目录信息。".to_owned());
        }
        let bytes = read_bounded(response.body_mut().as_reader(), MAX_PROPFIND_BYTES)?;
        if !is_collection(&bytes) {
            return Err("WebDAV 路径不是可访问的目录。".to_owned());
        }
        Ok(())
    }

    pub fn upload(&self, settings: &Settings, data_dir: &Path) -> Result<(), String> {
        let destination = self.destination(true)?;
        let bytes = Format::Settings.encode(settings, data_dir)?;
        self.request(Method::PUT, &destination, Some("application/json"), &bytes)?;
        Ok(())
    }

    pub fn download(&self) -> Result<Import, String> {
        let destination = self.destination(true)?;
        let mut response = self.request(Method::GET, &destination, None, &[])?;
        let bytes = read_bounded(response.body_mut().as_reader(), MAX_JSON_BYTES)?;
        Format::Settings.decode(&bytes)
    }

    fn destination(&self, file: bool) -> Result<Url, String> {
        let mut destination = Url::parse(self.address.trim()).map_err(|_| INVALID_ADDRESS)?;
        if !matches!(destination.scheme(), "http" | "https") || destination.host().is_none() {
            return Err(INVALID_ADDRESS.to_owned());
        }
        if destination.query().is_some() || destination.fragment().is_some() {
            return Err("WebDAV 地址不能包含查询参数或片段。".to_owned());
        }
        destination
            .set_password(None)
            .map_err(|_| INVALID_ADDRESS)?;
        destination.set_username("").map_err(|_| INVALID_ADDRESS)?;
        let mut path = destination
            .path_segments_mut()
            .map_err(|_| INVALID_ADDRESS)?;
        path.pop_if_empty();
        for segment in self
            .directory
            .trim()
            .split('/')
            .filter(|part| !part.is_empty())
        {
            if matches!(segment, "." | "..") || segment.contains(['\\', '\0']) {
                return Err("WebDAV 目录路径有误。".to_owned());
            }
            path.push(segment);
        }
        path.push(if file {
            Format::Settings.filename()
        } else {
            ""
        });
        drop(path);
        Ok(destination)
    }

    fn request(
        &self,
        method: Method,
        url: &Url,
        content_type: Option<&str>,
        body: &[u8],
    ) -> Result<Response<Body>, String> {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let agent = Agent::config_builder()
            .allow_non_standard_methods(true)
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(15)))
            .tls_config(tls)
            .build()
            .new_agent();
        let mut request = Request::builder().uri(url.as_str());
        if method.as_str() == "PROPFIND" {
            request = request.header("depth", "0");
        }
        if let Some(content_type) = content_type {
            request = request.header(header::CONTENT_TYPE, content_type);
        }

        if !self.username.is_empty() || !self.password.is_empty() {
            if self.username.contains(':')
                || self
                    .username
                    .chars()
                    .chain(self.password.chars())
                    .any(char::is_control)
            {
                return Err("WebDAV 用户名或密码含无效字符。".to_owned());
            }
            let encoded = STANDARD.encode(format!("{}:{}", self.username, self.password));
            let mut auth = HeaderValue::from_str(&format!("Basic {encoded}"))
                .expect("base64 output is an HTTP header");
            auth.set_sensitive(true);
            request = request.header(header::AUTHORIZATION, auth);
        }
        let request = request
            .method(method)
            .body(body)
            .map_err(|_| INVALID_ADDRESS)?;
        let response = agent.run(request).map_err(|_| "无法连接 WebDAV 服务器。")?;
        let status = response.status();
        if !status.is_success() {
            return Err(match status {
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                    "WebDAV 拒绝访问，请检查账号或目录权限。".to_owned()
                }
                StatusCode::NOT_FOUND => "WebDAV 未找到指定的目录或文件。".to_owned(),
                status if status.is_redirection() => {
                    "WebDAV 地址发生重定向，请输入服务器的最终地址。".to_owned()
                }
                status => format!("WebDAV 请求失败（HTTP {}）。", status.as_u16()),
            });
        }
        Ok(response)
    }
}

fn is_collection(bytes: &[u8]) -> bool {
    let Some(document) = std::str::from_utf8(bytes)
        .ok()
        .and_then(|xml| roxmltree::Document::parse(xml).ok())
    else {
        return false;
    };
    let root = document.root_element();
    root.has_tag_name(("DAV:", "multistatus"))
        && root
            .children()
            .filter(|node| node.has_tag_name(("DAV:", "response")))
            .flat_map(|node| {
                node.children()
                    .filter(|node| node.has_tag_name(("DAV:", "propstat")))
            })
            .any(|node| {
                let status = node
                    .children()
                    .find(|node| node.has_tag_name(("DAV:", "status")))
                    .and_then(|node| node.text())
                    .and_then(|status| status.split_ascii_whitespace().nth(1))
                    .and_then(|code| code.parse::<u16>().ok());
                status.is_some_and(|code| (200..300).contains(&code))
                    && node
                        .children()
                        .filter(|node| node.has_tag_name(("DAV:", "prop")))
                        .flat_map(|node| {
                            node.children()
                                .filter(|node| node.has_tag_name(("DAV:", "resourcetype")))
                        })
                        .any(|node| {
                            node.children()
                                .any(|node| node.has_tag_name(("DAV:", "collection")))
                        })
            })
}
