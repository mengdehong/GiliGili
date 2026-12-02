pub(crate) use app_core::links::*;

use url::Url;

use super::{Api, RequestError, http_error};

impl LinkResolver for Api {
    fn resolve_short_link(&self, input: &Url) -> Result<LinkTarget, RequestError> {
        let unavailable =
            || RequestError::Unavailable("短链接没有指向可识别的哔哩哔哩内容。".into());
        let Some(LinkTarget::Short(mut short)) = LinkTarget::from_web(input.as_str()) else {
            return Err(unavailable());
        };
        for _ in 0..4 {
            let response = self
                .transport
                .get(short.as_str())
                .no_redirect()
                .call()
                .map_err(http_error)?;
            if !response.status().is_redirection() {
                return Err(unavailable());
            }
            let location = response
                .headers()
                .get("location")
                .and_then(|location| location.to_str().ok())
                .ok_or_else(unavailable)?;
            let location = if location.starts_with("//") || location.contains("://") {
                location.to_owned()
            } else {
                short.join(location).map_err(|_| unavailable())?.to_string()
            };
            match LinkTarget::from_web(&location).ok_or_else(unavailable)? {
                LinkTarget::Short(next) if next != short => short = next,
                LinkTarget::Short(_) => break,
                target => return Ok(target),
            }
        }
        Err(unavailable())
    }
}
