use semver::Version;
use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Clone, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct UpdatePrefs {
    pub release_url: String,
    pub check_at_startup: bool,
}

pub struct ReleaseMetadata {
    pub tag: String,
    pub page: String,
}

pub struct Release {
    pub version: Version,
    pub page: Url,
}

pub trait Updates {
    fn latest_release(&self, endpoint: &Url) -> Result<ReleaseMetadata, String>;
}

pub fn release_url(value: &str) -> Result<Url, String> {
    Url::parse(value.trim())
        .ok()
        .filter(|url| {
            url.scheme() == "https"
                && url.host().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.fragment().is_none()
        })
        .ok_or_else(|| "请输入不含登录凭据的 HTTPS 发布地址。".into())
}

pub fn check_update(
    updates: &(impl Updates + ?Sized),
    address: &str,
    current: &str,
) -> Result<Option<Release>, String> {
    let endpoint = release_url(address)?;
    let release = updates.latest_release(&endpoint)?;
    let tag = release.tag.trim().trim_start_matches(['v', 'V']);
    let version = Version::parse(tag).map_err(|_| "发布源返回了无效的版本号。".to_owned())?;
    let current = Version::parse(current).expect("Cargo package version");
    if version.cmp_precedence(&current).is_gt() {
        let page = release_url(&release.page).map_err(|_| "发布页面地址无效。".to_owned())?;
        return Ok(Some(Release { version, page }));
    }
    Ok(None)
}
