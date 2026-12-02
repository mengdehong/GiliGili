mod response;

use std::{
    collections::BTreeMap,
    num::NonZeroU64,
    path::Path,
};

use serde::Deserialize;
use serde_json::{Value, json};
use reqwest::{blocking::{Response, multipart::Form}, header::{self, HeaderValue}};
use url::Url;

use crate::bilibili::network::{HttpError, ResponseRead};
use self::response::{album, article, dynamic, emotes, list, number, page, picture, reply};
use super::links::{is_main_host, number as path_id, page_path};
use super::{API, Api, Envelope, RequestError, SITE, api_error, http_error};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Subject {
    pub kind: u32,
    pub oid: NonZeroU64,
}

impl Subject {
    fn params(self) -> [(&'static str, String); 2] {
        [
            ("type", self.kind.to_string()),
            ("oid", self.oid.to_string()),
        ]
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Sort {
    #[default]
    Hot,
    New,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Vote {
    #[default]
    None,
    Like,
    Dislike,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pin {
    Owner,
    Platform,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Comment {
    pub id: NonZeroU64,
    pub root: Option<NonZeroU64>,
    pub parent: Option<NonZeroU64>,
    pub author: Author,
    pub message: String,
    pub posted_at: u64,
    pub likes: u64,
    pub vote: Vote,
    pub reply_count: u64,
    pub pictures: Vec<Picture>,
    pub emotes: BTreeMap<String, Emote>,
    pub mentions: BTreeMap<String, NonZeroU64>,
    pub links: BTreeMap<String, String>,
    pub folded: bool,
    pub pin: Option<Pin>,
    pub author_liked: bool,
    pub commercial: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Author {
    pub id: Option<NonZeroU64>,
    pub name: String,
    pub avatar: Option<String>,
    pub level: Option<u32>,
    pub vip: bool,
    pub verified: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Picture {
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub motion: Option<Url>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Emote {
    pub token: String,
    pub url: String,
    pub label: String,
}

#[derive(Clone, Debug)]
pub struct Page {
    pub items: Vec<Comment>,
    pub next: Option<String>,
    pub total: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct Replies {
    pub root: Comment,
    pub items: Vec<Comment>,
    pub next: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source {
    Episode(NonZeroU64),
    Season(NonZeroU64),
    Media(NonZeroU64),
    Dynamic(NonZeroU64),
    Article(NonZeroU64),
}

impl Source {
    pub fn from_url(url: &Url) -> Option<Self> {
        let host = url.host_str()?;
        let path = url.path().trim_matches('/');
        if host == "t.bilibili.com" {
            return path_id(path).map(Self::Dynamic);
        }
        if !is_main_host(host) {
            return None;
        }
        let (kind, id) = page_path(path).rsplit_once('/')?;
        match kind {
            "opus" | "dynamic" => path_id(id).map(Self::Dynamic),
            "read" => path_id(id.strip_prefix("cv")?).map(Self::Article),
            "bangumi/media" => path_id(id.strip_prefix("md")?).map(Self::Media),
            "bangumi/play" => {
                if let Some(id) = id.strip_prefix("ep") {
                    path_id(id).map(Self::Episode)
                } else {
                    path_id(id.strip_prefix("ss")?).map(Self::Season)
                }
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Content {
    pub subject: Subject,
    pub title: String,
    pub owner: Option<NonZeroU64>,
    pub description: String,
    pub episodes: Vec<(NonZeroU64, String)>,
    pub emotes: BTreeMap<String, Emote>,
}

#[derive(Clone)]
pub struct CommentAccount {
    pub cookie: HeaderValue,
    pub csrf: String,
}

#[derive(Clone, Debug, Default)]
pub struct NewComment {
    pub message: String,
    pub reply_to: Option<(NonZeroU64, NonZeroU64)>,
    pub pictures: Vec<Picture>,
    pub mentions: BTreeMap<String, NonZeroU64>,
}

#[derive(Clone, Debug)]
pub enum Action {
    Vote { previous: Vote, next: Vote },
    Delete,
    Pin(bool),
    Report { reason: u32, detail: String },
}

impl Api {
    pub fn comment_content(
        &self,
        source: Source,
        cookie: Option<&HeaderValue>,
    ) -> Result<Content, RequestError> {
        match source {
            Source::Episode(id) | Source::Season(id) => {
                let (key, prefix, episode) = match source {
                    Source::Episode(_) => ("ep_id", "ep", Some(id)),
                    _ => ("season_id", "ss", None),
                };
                let referer = format!("{SITE}bangumi/play/{prefix}{id}");
                let envelope = self.comment_get(
                    "/pgc/view/web/season",
                    [(key, id.to_string())],
                    &referer,
                    cookie,
                )?;
                album(&data(envelope, "result")?, episode)
            }
            Source::Media(id) => {
                let referer = format!("{SITE}bangumi/media/md{id}");
                let envelope = self.comment_get(
                    "/pgc/review/user",
                    [("media_id", id.to_string())],
                    &referer,
                    cookie,
                )?;
                let result = data(envelope, "result")?;
                let season = number(&result["media"]["season_id"])
                    .and_then(NonZeroU64::new)
                    .ok_or_else(|| {
                        RequestError::Unavailable("此番剧没有可用的分集评论。".into())
                    })?;
                self.comment_content(Source::Season(season), cookie)
            }
            Source::Dynamic(id) => self.comment_dynamic(id, cookie),
            Source::Article(id) => {
                let referer = format!("{SITE}read/cv{id}");
                let envelope = self.comment_get(
                    "/x/article/viewinfo",
                    [
                        ("id", id.to_string()),
                        ("mobi_app", "pc".into()),
                        ("from", "web".into()),
                        ("gaia_source", "main_web".into()),
                    ],
                    &referer,
                    cookie,
                )?;
                Ok(article(&required_data(envelope)?, id))
            }
        }
    }

    pub fn comments(
        &self,
        subject: Subject,
        sort: Sort,
        offset: Option<&str>,
        cookie: Option<&HeaderValue>,
    ) -> Result<Page, RequestError> {
        let mode = match sort {
            Sort::Hot => "3",
            Sort::New => "2",
        };
        let params = subject.params().into_iter().chain([
            ("mode", mode.into()),
            ("plat", "1".into()),
            ("seek_rpid", "0".into()),
            (
                "pagination_str",
                json!({"offset": offset.unwrap_or_default()}).to_string(),
            ),
            ("web_location", "1315875".into()),
        ]);
        let params = self.sign_wbi_query(params, cookie)?;
        let envelope = self.comment_get("/x/v2/reply/wbi/main", params, SITE, cookie)?;
        Ok(page(&required_data(envelope)?, offset))
    }

    pub fn comment_at(
        &self,
        subject: Subject,
        id: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Comment, RequestError> {
        let params = subject
            .params()
            .into_iter()
            .chain([("root", id.to_string()), ("rpid", id.to_string())]);
        let envelope = self.comment_get("/x/v2/reply/detail", params, SITE, cookie)?;
        let value = required_data(envelope)?;
        let root = &value["root"];
        reply(root)
            .filter(|reply| reply.id == id && (cookie.is_some() || root["invisible"] != true))
            .ok_or_else(comment_unavailable)
    }

    pub fn replies(
        &self,
        subject: Subject,
        root: NonZeroU64,
        page: u32,
        cookie: Option<&HeaderValue>,
    ) -> Result<Replies, RequestError> {
        const SIZE: u32 = 20;
        let page = page.max(1);
        let params = subject.params().into_iter().chain([
            ("root", root.to_string()),
            ("pn", page.to_string()),
            ("ps", SIZE.to_string()),
        ]);
        let envelope = self.comment_get("/x/v2/reply/reply", params, SITE, cookie)?;
        let value = required_data(envelope)?;
        let root = reply(&value["root"]).ok_or_else(comment_unavailable)?;
        let items: Vec<_> = list(&value["replies"]).iter().filter_map(reply).collect();
        let pagination = &value["page"];
        let current = number(&pagination["num"]).unwrap_or(u64::from(page));
        let size = number(&pagination["size"]).unwrap_or(u64::from(SIZE));
        let count = number(&pagination["count"]).unwrap_or(root.reply_count);
        let next = (!items.is_empty() && current.saturating_mul(size) < count)
            .then(|| page.checked_add(1))
            .flatten();
        Ok(Replies { root, items, next })
    }

    pub fn comment_emotes(&self, cookie: Option<&HeaderValue>) -> Result<Vec<Emote>, RequestError> {
        let signed_in = cookie
            .and_then(|cookie| cookie.to_str().ok())
            .is_some_and(|cookie| {
                cookie
                    .split(';')
                    .any(|field| field.trim_start().starts_with("SESSDATA="))
            });
        let (endpoint, option) = if signed_in {
            ("/x/emote/user/panel/web", ("web_location", "333.1245"))
        } else {
            ("/x/emote/package", ("ids", "1"))
        };
        let envelope = self.comment_get(
            endpoint,
            [("business", "reply".into()), (option.0, option.1.into())],
            SITE,
            cookie,
        )?;
        Ok(emotes(&required_data(envelope)?))
    }

    pub fn post_comment(
        &self,
        subject: Subject,
        draft: NewComment,
        account: &CommentAccount,
    ) -> Result<Option<Comment>, RequestError> {
        let mut fields = Vec::from(subject.params());
        fields.push(("message", draft.message));
        if let Some((root, parent)) = draft.reply_to {
            fields.extend([("root", root.to_string()), ("parent", parent.to_string())]);
        }
        if !draft.pictures.is_empty() {
            let pictures: Vec<_> = draft
                .pictures
                .into_iter()
                .map(|picture| {
                    json!({
                        "img_src": picture.url,
                        "img_width": picture.width,
                        "img_height": picture.height,
                    })
                })
                .collect();
            fields.push(("pictures", json!(pictures).to_string()));
        }
        if !draft.mentions.is_empty() {
            fields.push(("at_name_to_mid", json!(draft.mentions).to_string()));
        }
        let envelope = self.comment_post("/x/v2/reply/add", fields, account)?;
        Ok(reply(&envelope["data"]["reply"]))
    }

    pub fn upload_comment_picture(
        &self,
        path: &Path,
        account: &CommentAccount,
    ) -> Result<Picture, RequestError> {
        self.upload_picture(path, account, "new_dyn")
    }

    pub(super) fn upload_picture(
        &self,
        path: &Path,
        account: &CommentAccount,
        business: &str,
    ) -> Result<Picture, RequestError> {
        let csrf = csrf(account)?;
        if !path.is_file() {
            return Err(RequestError::Unavailable("请选择本地图片文件。".into()));
        }
        let form = Form::new()
            .text("category", "daily")
            .text("biz", business.to_owned())
            .text("csrf", csrf.to_owned())
            .file("file_up", path)
            .map_err(|error| RequestError::Unavailable(format!("无法打开图片（{error}）。")))?;
        let response = self
            .transport
            .post(format!("{API}/x/dynamic/feed/draw/upload_bfs"))
            .header(header::COOKIE, &account.cookie)
            .header(header::ORIGIN, "https://www.bilibili.com")
            .header(header::REFERER, SITE)
            .header(header::ACCEPT, "application/json")
            .send_multipart(form);
        let envelope = comment_response(response)?;
        picture(&required_data(envelope)?, "image").ok_or_else(missing_data)
    }

    pub fn comment_action(
        &self,
        subject: Subject,
        id: NonZeroU64,
        action: Action,
        account: &CommentAccount,
    ) -> Result<(), RequestError> {
        let mut fields = Vec::from(subject.params());
        fields.push(("rpid", id.to_string()));
        let endpoint = match action {
            Action::Vote { previous, next } if previous == next => return Ok(()),
            Action::Vote { previous, next } => {
                let target = if next == Vote::None { previous } else { next };
                fields.push(("action", u8::from(next != Vote::None).to_string()));
                match target {
                    Vote::Like => "/x/v2/reply/action",
                    Vote::Dislike => "/x/v2/reply/hate",
                    Vote::None => return Ok(()),
                }
            }
            Action::Delete => "/x/v2/reply/del",
            Action::Pin(pinned) => {
                fields.push(("action", u8::from(pinned).to_string()));
                "/x/v2/reply/top"
            }
            Action::Report { reason, detail } => {
                fields.extend([
                    ("reason", reason.to_string()),
                    ("content", detail),
                    ("add_blacklist", "false".into()),
                    ("scene", "main".into()),
                    ("platform", "web".into()),
                    ("gaia_source", "main_web".into()),
                ]);
                "/x/v2/reply/report"
            }
        };
        self.comment_post(endpoint, fields, account).map(|_| ())
    }

    fn comment_dynamic(
        &self,
        id: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Content, RequestError> {
        let mut request = self
            .transport
            .get(format!("{SITE}opus/{id}"))
            .no_redirect()
            .header(header::REFERER, SITE)
            .header(header::ACCEPT, "text/html");
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        let html = checked_response(request.call())?
            .read_text(8 * 1024 * 1024)
            .map_err(http_error)?;
        dynamic(&html, id)
    }

    fn comment_get(
        &self,
        endpoint: &str,
        params: impl IntoIterator<Item = (&'static str, String)>,
        referer: &str,
        cookie: Option<&HeaderValue>,
    ) -> Result<Value, RequestError> {
        let mut request = self
            .transport
            .get(format!("{API}{endpoint}"))
            .no_redirect()
            .query_pairs(params)
            .header(header::REFERER, referer)
            .header(header::ACCEPT, "application/json");
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        comment_response(request.call())
    }

    fn comment_post(
        &self,
        endpoint: &str,
        mut fields: Vec<(&'static str, String)>,
        account: &CommentAccount,
    ) -> Result<Value, RequestError> {
        fields.push(("csrf", csrf(account)?.into()));
        let envelope = comment_response(
            self.transport
                .post(format!("{API}{endpoint}"))
                .header(header::COOKIE, &account.cookie)
                .header(header::ORIGIN, "https://www.bilibili.com")
                .header(header::REFERER, SITE)
                .header(header::ACCEPT, "application/json")
                .send_form(fields),
        )?;
        checked(&envelope)?;
        Ok(envelope)
    }
}

fn csrf(account: &CommentAccount) -> Result<&str, RequestError> {
    if account.csrf.is_empty() {
        return Err(RequestError::Unavailable(
            "当前登录缺少 CSRF 凭据，请重新登录。".into(),
        ));
    }
    Ok(&account.csrf)
}

fn comment_response(response: Result<Response, HttpError>) -> Result<Value, RequestError> {
    checked_response(response)?
        .read_json()
        .map_err(http_error)
}

fn checked_response(
    response: Result<Response, HttpError>,
) -> Result<Response, RequestError> {
    let response = response.map_err(|error| match error {
        HttpError::StatusCode(401 | 403) => {
            RequestError::Retryable("哔哩哔哩限制了评论访问，请检查登录状态。".into())
        }
        _ => http_error(error),
    })?;
    if response.status().is_redirection() {
        return Err(RequestError::Retryable("哔哩哔哩重定向了评论请求。".into()));
    }
    Ok(response)
}

fn required_data(envelope: Value) -> Result<Value, RequestError> {
    data(envelope, "data")
}

fn data(mut envelope: Value, key: &str) -> Result<Value, RequestError> {
    checked(&envelope)?;
    envelope
        .get_mut(key)
        .filter(|value| !value.is_null())
        .map(Value::take)
        .ok_or_else(missing_data)
}

fn checked(envelope: &Value) -> Result<(), RequestError> {
    let status =
        Envelope::<serde::de::IgnoredAny>::deserialize(envelope).map_err(|_| missing_data())?;
    match status.code {
        0 => Ok(()),
        12006 | 12089 => Err(comment_unavailable()),
        -403 => Err(RequestError::Retryable("哔哩哔哩限制了评论访问。".into())),
        code => Err(api_error(code, status.message)),
    }
}

fn comment_unavailable() -> RequestError {
    RequestError::Unavailable("该评论在此评论区不可用。".into())
}

fn missing_data() -> RequestError {
    RequestError::Retryable("哔哩哔哩未返回所需的评论数据。".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_comment_is_distinct_from_denied_requests() {
        for code in [12006, 12089] {
            assert!(matches!(
                required_data(json!({ "code": code })),
                Err(RequestError::Unavailable(_))
            ));
        }
        assert!(matches!(
            required_data(json!({ "code": -101 })),
            Err(RequestError::SignIn(_))
        ));
        for code in [-352, -403] {
            assert!(matches!(
                required_data(json!({ "code": code })),
                Err(RequestError::Retryable(_))
            ));
        }
    }
}
