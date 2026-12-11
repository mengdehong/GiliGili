use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs::OpenOptions, io::Read, os::unix::fs::OpenOptionsExt, path::Path};

const MAX_INPUT_BYTES: usize = 1024 * 1024;
const MAX_COOKIES: usize = 512;
const SITE: &str = "bilibili.com";

pub struct Cookies(Vec<Cookie>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cookie {
    name: String,
    value: String,
    url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    domain: Option<String>,
    path: String,
    secure: bool,
    http_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    expires: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    same_site: Option<SameSite>,
}

#[derive(Serialize)]
enum SameSite {
    Strict,
    Lax,
    None,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum JsonInput {
    Jar { cookies: Vec<serde_json::Value> },
    Array(Vec<serde_json::Value>),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    name: String,
    value: String,
    domain: String,
    #[serde(default = "root_path")]
    path: String,
    #[serde(default)]
    secure: bool,
    #[serde(default)]
    http_only: bool,
    #[serde(default, alias = "expirationDate")]
    expires: Option<f64>,
    same_site: Option<String>,
    host_only: Option<bool>,
    partition_key: Option<serde::de::IgnoredAny>,
}

fn root_path() -> String {
    "/".into()
}

impl Cookies {
    pub fn read(path: &Path) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
            .map_err(|_| anyhow::anyhow!("cannot open Chrome cookie file"))?;
        ensure!(file.metadata()?.is_file(), "Chrome cookie input must be a regular file");
        let mut raw = Vec::new();
        file.take((MAX_INPUT_BYTES + 1) as u64)
            .read_to_end(&mut raw)
            .map_err(|_| anyhow::anyhow!("cannot read Chrome cookie file"))?;
        ensure!(raw.len() <= MAX_INPUT_BYTES, "Chrome cookie input is too large");
        let text = std::str::from_utf8(&raw)
            .map_err(|_| anyhow::anyhow!("Chrome cookie input is not UTF-8"))?;
        Self::parse(text)
    }

    pub fn entries(&self) -> &[Cookie] {
        &self.0
    }

    fn parse(text: &str) -> Result<Self> {
        let text = text.trim_start_matches('\u{feff}').trim();
        let entries = if text.starts_with(['[', '{']) {
            let input: JsonInput =
                serde_json::from_str(text).map_err(|_| anyhow::anyhow!("invalid Chrome cookie JSON"))?;
            let rows = match input {
                JsonInput::Jar { cookies } | JsonInput::Array(cookies) => cookies,
            };
            rows.into_iter()
                .filter(|value| value["domain"].as_str().is_some_and(is_site))
                .map(|value| {
                    serde_json::from_value(value)
                        .map_err(|_| anyhow::anyhow!("invalid Bilibili cookie entry"))
                })
                .collect::<Result<Vec<_>>>()?
        } else if text.starts_with('#')
            || text
                .lines()
                .next()
                .and_then(|line| line.split('\t').nth(1))
                .is_some_and(|flag| matches!(flag, "TRUE" | "FALSE"))
        {
            text.lines()
                .filter_map(|line| match line.strip_prefix("#HttpOnly_") {
                    Some(line) => Some(netscape(line, true)),
                    None if line.starts_with('#') || line.trim().is_empty() => None,
                    None => Some(netscape(line, false)),
                })
                .collect::<Result<Vec<_>>>()?
        } else {
            let text = match text.split_once(':') {
                Some((key, value)) if key.eq_ignore_ascii_case("cookie") => value,
                _ => text,
            };
            text.split(';')
                .filter(|entry| !entry.trim().is_empty())
                .map(|entry| {
                    ensure!(
                        !entry.trim().contains(['\n', '\r']),
                        "invalid line break in Cookie header pair"
                    );
                    let (name, value) =
                        entry.trim().split_once('=').context("invalid Cookie header pair")?;
                    Ok(Entry {
                        name: name.trim().into(),
                        value: value.trim().into(),
                        domain: format!(".{SITE}"),
                        path: root_path(),
                        secure: true,
                        http_only: name.trim().eq_ignore_ascii_case("SESSDATA"),
                        expires: None,
                        same_site: None,
                        host_only: None,
                        partition_key: None,
                    })
                })
                .collect::<Result<Vec<_>>>()?
        };
        let mut cookies = BTreeMap::new();
        for entry in entries
            .into_iter()
            .filter(|entry| is_site(&entry.domain) && entry.partition_key.is_none())
        {
            let cookie = normalize(entry)?;
            let key = (
                cookie.name.clone(),
                cookie.domain.clone(),
                cookie.url.clone(),
                cookie.path.clone(),
            );
            cookies.insert(key, cookie);
        }
        ensure!(!cookies.is_empty(), "no eligible Bilibili cookies in the input file");
        ensure!(cookies.len() <= MAX_COOKIES, "too many Bilibili cookies in the input file");
        Ok(Self(cookies.into_values().collect()))
    }
}

fn is_site(domain: &str) -> bool {
    let domain = domain.strip_prefix('.').unwrap_or(domain).to_ascii_lowercase();
    (domain == SITE || domain.strip_suffix(SITE).is_some_and(|prefix| prefix.ends_with('.')))
        && domain.split('.').all(|label| {
            !label.is_empty() && label.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}

fn netscape(line: &str, http_only: bool) -> Result<Entry> {
    let fields = line.splitn(7, '\t').collect::<Vec<_>>();
    let [domain, include_subdomains, path, secure, expires, name, value] = fields.as_slice() else {
        anyhow::bail!("invalid Netscape cookie entry");
    };
    let boolean = |text: &str| match text {
        "TRUE" => Ok(true),
        "FALSE" => Ok(false),
        _ => anyhow::bail!("invalid Netscape cookie flag"),
    };
    let expires = expires
        .parse::<f64>()
        .map_err(|_| anyhow::anyhow!("invalid Netscape cookie expiry"))?;
    Ok(Entry {
        name: (*name).into(),
        value: (*value).into(),
        domain: (*domain).into(),
        path: (*path).into(),
        secure: boolean(secure)?,
        http_only,
        expires: Some(expires),
        same_site: None,
        host_only: Some(!boolean(include_subdomains)?),
        partition_key: None,
    })
}

fn normalize(entry: Entry) -> Result<Cookie> {
    ensure!(
        !entry.name.is_empty()
            && entry
                .name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c)),
        "invalid Bilibili cookie name"
    );
    ensure!(
        entry.value.bytes().all(|c| (0x20..0x7f).contains(&c) && c != b';')
            && entry.name.len() + entry.value.len() <= 4096,
        "invalid Bilibili cookie payload"
    );
    ensure!(
        entry.path.starts_with('/')
            && entry.path.bytes().all(|c| (0x20..0x7f).contains(&c) && c != b';'),
        "invalid Bilibili cookie path"
    );
    let same_site = match entry.same_site.as_deref().map(str::to_ascii_lowercase).as_deref() {
        Some("strict") => Some(SameSite::Strict),
        Some("lax") => Some(SameSite::Lax),
        Some("none" | "no_restriction") => Some(SameSite::None),
        None | Some("unspecified") => None,
        _ => anyhow::bail!("invalid Bilibili cookie SameSite policy"),
    };
    let host = entry.domain.trim_start_matches('.').to_ascii_lowercase();
    let host_only = entry.host_only.unwrap_or(!entry.domain.starts_with('.'));
    Ok(Cookie {
        name: entry.name,
        value: entry.value,
        url: format!("https://{host}/"),
        domain: (!host_only).then(|| format!(".{host}")),
        path: entry.path,
        secure: entry.secure,
        http_only: entry.http_only,
        expires: entry.expires.filter(|expiry| expiry.is_finite() && *expiry > 0.),
        same_site,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn imports_only_scoped_cookies_from_storage_state_and_json() -> Result<()> {
        let rows = r#"[{"name":"sid","value":"test=1","domain":".bilibili.com","path":"/","expires":-1,"httpOnly":true,"secure":true,"sameSite":"Lax"},
            {"name":"other","value":"unrelated","domain":"bilibili.com.example.org"},
            {"name":"another","value":"unrelated","domain":"notbilibili.com"},
            {"name":"partitioned","value":"unrelated","domain":"www.bilibili.com","partitionKey":"https://example.org"}]"#;
        for input in [
            rows.to_owned(),
            format!(r#"{{"cookies":{rows},"origins":[{{"origin":"https://example.org"}}]}}"#),
        ] {
            let cookies = Cookies::parse(&input)?;
            assert_eq!(
                serde_json::to_value(cookies.entries())?,
                json!([{
                    "name":"sid","value":"test=1","url":"https://bilibili.com/","domain":".bilibili.com",
                    "path":"/","httpOnly":true,"secure":true,"sameSite":"Lax"
                }])
            );
        }
        Ok(())
    }

    #[test]
    fn imports_netscape_and_cookie_header_without_widening_hosts() -> Result<()> {
        let input = "# Netscape HTTP Cookie File\n#HttpOnly_www.bilibili.com\tFALSE\t/video\tTRUE\t0\tsid\tvalue\n.example.org\tTRUE\t/\tTRUE\t0\tsid\toutofscope";
        let cookies = Cookies::parse(input)?;
        assert_eq!(
            serde_json::to_value(cookies.entries())?,
            json!([{
                "name":"sid","value":"value","url":"https://www.bilibili.com/","path":"/video","httpOnly":true,"secure":true
            }])
        );
        let cookies = Cookies::parse("Cookie: SESSDATA=synthetic%3Dkey; bili_jct=synthetic")?;
        assert_eq!(cookies.entries().len(), 2);
        assert!(
            cookies
                .entries()
                .iter()
                .all(|c| c.secure && c.domain.as_deref() == Some(".bilibili.com"))
        );
        Ok(())
    }

    #[test]
    fn invalid_input_never_echoes_credential_text() -> Result<()> {
        for input in [
            "{synthetic-sensitive",
            "Cookie: sid=synthetic-sensitive\r\nX-header: value",
            "Cookie: bad name=synthetic-sensitive",
        ] {
            let error = Cookies::parse(input).err().context("invalid input was accepted")?;
            assert!(!format!("{error:#}").contains("synthetic-sensitive"));
        }
        Ok(())
    }
    #[test]
    fn header_without_prefix_accepts_blank_lines_and_whitespace_between_pairs() -> Result<()> {
        let cookies =
            Cookies::parse(" \r\n buvid3=synthetic;\r\n\tSESSDATA=test%3Bvalue; billi=trial \r\n")?;
        let entries = cookies.entries();
        assert_eq!(entries.len(), 3);
        assert!(entries.iter().all(|entry| entry.secure
            && entry.path == "/"
            && entry.domain.as_deref() == Some(".bilibili.com")));
        Ok(())
    }
}
