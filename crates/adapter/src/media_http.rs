use app_core::network::ProxyEnvironment;
use http::{HeaderMap, StatusCode, header};
use reqwest::Proxy;
use url::Url;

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

pub(crate) fn environment_proxy() -> Option<Proxy> {
    let proxy = ProxyEnvironment::resolve(|name| std::env::var(name).ok())?;
    Some(Proxy::custom(move |url| proxy.for_target(url)))
}
