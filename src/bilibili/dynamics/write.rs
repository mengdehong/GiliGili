mod attachment;

use std::{
    hash::{BuildHasher, RandomState},
    num::NonZeroU64,
    ops::RangeInclusive,
    path::Path,
};

use chrono::Utc;
use serde::Deserialize;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde_json::{Value, json};
use reqwest::header::{self, HeaderValue};
use url::Url;

use crate::bilibili::network::Request;
use super::{DynamicId, Segment, Topic};
use crate::bilibili::{
    API, Api, Envelope, RequestError, SITE, WEB_ORIGIN,
    accounts::Session,
    comments::{CommentAccount, Picture},
    http_error,
};

pub use attachment::{
    ATTACHMENT_DELAY, RESERVATION_TITLE_LIMIT, ReservationDraft, VOTE_DESCRIPTION_LIMIT,
    VOTE_OPTION_LIMIT, VOTE_OPTIONS, VOTE_TITLE_LIMIT, VoteDraft, VoteOptionDraft,
};

pub const TITLE_LIMIT: usize = 20;
pub const PICTURE_LIMIT: usize = 18;
pub const SCHEDULE_DELAY: RangeInclusive<i64> = 360..=604_800;
pub const OTHER_REPORT_REASON: u32 = 0;
pub const DYNAMIC_REPORT_REASONS: &[(u32, &str)] = &[
    (4, "垃圾广告"),
    (8, "引战"),
    (1, "色情"),
    (5, "人身攻击"),
    (3, "违法信息"),
    (9, "涉政谣言"),
    (10, "涉社会事件谣言"),
    (12, "虚假不实信息"),
    (13, "违法信息外链"),
    (OTHER_REPORT_REASON, "其他"),
];

const DYNAMIC_REFERER: &str = "https://t.bilibili.com";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Access {
    #[default]
    Public,
    Private,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CommentMode {
    #[default]
    Open,
    Closed,
    Selected,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Attachment {
    Vote { id: NonZeroU64, title: String },
    Reservation(NonZeroU64),
}

#[derive(Clone, Debug, Default)]
pub struct Draft {
    pub title: String,
    pub body: Vec<Segment>,
    pub pictures: Vec<Picture>,
    pub topic: Option<Topic>,
    pub access: Access,
    pub comments: CommentMode,
    pub scheduled_at: Option<i64>,
    pub vote: Option<(NonZeroU64, String)>,
    pub reservation: Option<NonZeroU64>,
    pub repost: Option<DynamicId>,
}

#[derive(Clone, Debug)]
pub enum DynamicAction {
    Like(bool),
    Delete,
    Pin(bool),
    Access(Access),
    Report {
        author: NonZeroU64,
        reason: u32,
        detail: String,
    },
}

#[derive(Clone, Copy, Debug)]
pub enum TopicAction {
    Like(bool),
    Favorite(bool),
}

impl Draft {
    pub fn validate(&self) -> Result<(), RequestError> {
        self.validate_at(Utc::now().timestamp())
    }

    fn validate_at(&self, now: i64) -> Result<(), RequestError> {
        if self.title.chars().count() > TITLE_LIMIT {
            return Err(unavailable(format!("动态标题最多 {TITLE_LIMIT} 字。")));
        }
        if self.pictures.len() > PICTURE_LIMIT {
            return Err(unavailable(format!(
                "动态最多添加 {PICTURE_LIMIT} 张图片。"
            )));
        }
        if self.repost.is_none()
            && self.pictures.is_empty()
            && self.vote.is_none()
            && self.reservation.is_none()
            && self
                .body
                .iter()
                .all(|segment| matches!(segment, Segment::Text(text) if text.trim().is_empty()))
        {
            return Err(unavailable("请输入动态正文或添加图片。"));
        }
        if let Some(scheduled_at) = self.scheduled_at {
            if self.access == Access::Private {
                return Err(unavailable("只有公开动态可以定时发布。"));
            }
            if !SCHEDULE_DELAY.contains(&scheduled_at.saturating_sub(now)) {
                return Err(unavailable("请选择 6 分钟后至 7 天内的发布时间。"));
            }
        }
        Ok(())
    }

    fn payload(self, upload_id: &str, meta: Value, is_edit: bool) -> Value {
        let mut contents: Vec<_> = self.body.into_iter().map(content_node).collect();
        if let Some((id, title)) = self.vote {
            if !is_edit {
                contents.push(node(" 我发起了一个投票 ", 1, String::new()));
            }
            contents.push(node(title, 4, id.to_string()));
            contents.push(node(" ", 1, String::new()));
        }
        let attach_card = self.reservation.map(|id| {
            json!({
                "common_card": {
                    "type": 14,
                    "biz_id": id,
                    "reserve_source": 0,
                    "reserve_lottery": 0,
                },
            })
        });
        if contents.is_empty() {
            contents.push(node("", 1, String::new()));
        }
        let scene = if self.repost.is_some() {
            4
        } else if !self.pictures.is_empty() {
            2
        } else {
            1
        };
        let mut payload = json!({
            "dyn_req": {
                "content": { "contents": contents },
                "option": {},
                "scene": scene,
                "attach_card": attach_card,
                "upload_id": upload_id,
                "meta": meta,
            },
        });
        if let Some(repost) = self.repost {
            payload["web_repost_src"] = json!({ "dyn_id_str": repost.0.to_string() });
        }
        let request = &mut payload["dyn_req"];
        if !self.title.is_empty() {
            request["content"]["title"] = json!(self.title);
        }
        if !self.pictures.is_empty() {
            let pictures: Vec<_> = self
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
            request["pics"] = json!(pictures);
        }
        if let Some(topic) = self.topic {
            request["topic"] = json!({
                "id": topic.id,
                "name": topic.name,
                "from_source": "dyn.web.list",
                "from_topic_id": 0,
            });
        }
        let options = &mut request["option"];
        if self.access == Access::Private {
            options["private_pub"] = json!(1);
        }
        match self.comments {
            CommentMode::Open => {}
            CommentMode::Closed => options["close_comment"] = json!(1),
            CommentMode::Selected => options["up_choose_comment"] = json!(1),
        }
        if let Some(scheduled_at) = self.scheduled_at {
            options["timer_pub_time"] = json!(scheduled_at);
        }
        payload
    }
}

impl Api {
    pub fn publish_dynamic(
        &self,
        account: &Session,
        cookie: &HeaderValue,
        draft: Draft,
    ) -> Result<Option<DynamicId>, RequestError> {
        draft.validate()?;
        let query = [
            ("platform", "web"),
            ("csrf", csrf(account)?),
            (
                "x-bili-device-req-json",
                r#"{"platform": "web", "device": "pc"}"#,
            ),
            ("x-bili-web-req-json", r#"{"spm_id": "333.999"}"#),
        ];
        let payload = draft.payload(&upload_id(account), app_meta(), false);
        let response: Option<PublishedDynamic> =
            self.dynamic_json("/x/dynamic/feed/create/dyn", cookie, SITE, query, payload)?;
        Ok(response
            .and_then(|data| data.dyn_id?.nonzero())
            .map(DynamicId))
    }

    pub fn edit_dynamic(
        &self,
        account: &Session,
        cookie: &HeaderValue,
        id: DynamicId,
        draft: Draft,
    ) -> Result<(), RequestError> {
        if draft.scheduled_at.is_some() {
            return Err(unavailable("已发布的动态无法设置定时发布。"));
        }
        draft.validate()?;
        let upload_id = upload_id(account);
        let meta = app_meta();
        let query = self.sign_wbi_query(
            [
                ("platform", "web".into()),
                ("csrf", csrf(account)?.into()),
                (
                    "x-bili-device-req-json",
                    r#"{"platform":"web","device":"pc","spmid":"333.1368"}"#.into(),
                ),
                ("w_dyn_req.upload_id", upload_id.clone()),
                ("w_dyn_req.meta", meta.to_string()),
            ],
            Some(cookie),
        )?;
        let mut payload = draft.payload(&upload_id, meta, true);
        payload["dyn_id_str"] = json!(id.0.to_string());
        self.dynamic_json::<IgnoredAny>("/x/dynamic/feed/edit/dyn", cookie, SITE, query, payload)?;
        Ok(())
    }

    pub fn upload_dynamic_picture(
        &self,
        account: &Session,
        cookie: &HeaderValue,
        path: &Path,
    ) -> Result<Picture, RequestError> {
        self.upload_picture(path, &comment_account(account, cookie)?, "new_dyn")
    }

    pub fn dynamic_action(
        &self,
        account: &Session,
        cookie: &HeaderValue,
        id: DynamicId,
        action: DynamicAction,
    ) -> Result<(), RequestError> {
        let csrf = csrf(account)?;
        let id = id.0.to_string();
        let mut query = vec![("csrf", csrf)];
        let (endpoint, referer, payload) = match action {
            DynamicAction::Like(like) => (
                "/x/dynamic/feed/dyn/thumb",
                DYNAMIC_REFERER,
                json!({ "dyn_id_str": id, "up": if like { 1 } else { 2 }, "spmid": "333.1365.0.0" }),
            ),
            DynamicAction::Delete => {
                query.push(("platform", "web"));
                (
                    "/x/dynamic/feed/operate/remove",
                    SITE,
                    json!({ "dyn_id_str": id }),
                )
            }
            DynamicAction::Pin(pin) => {
                let endpoint = if pin {
                    "/x/dynamic/feed/space/set_top"
                } else {
                    "/x/dynamic/feed/space/rm_top"
                };
                (endpoint, SITE, json!({ "dyn_str": id }))
            }
            DynamicAction::Access(access) => {
                query.push(("platform", "web"));
                let action = match access {
                    Access::Public => "public_pub",
                    Access::Private => "private_pub",
                };
                (
                    "/x/dynamic/feed/dyn/private_pub_setting",
                    SITE,
                    json!({ "object_id": json!({ "dyn_id": id }).to_string(), "action": action }),
                )
            }
            DynamicAction::Report {
                author,
                reason,
                detail,
            } => {
                if !DYNAMIC_REPORT_REASONS.iter().any(|(id, _)| *id == reason) {
                    return Err(unavailable("请选择举报理由。"));
                }
                if reason == OTHER_REPORT_REASON && detail.trim().is_empty() {
                    return Err(unavailable("请补充举报说明。"));
                }
                let response = self
                    .dynamic_request("/x/dynamic/feed/dynamic_report/add", cookie, SITE)
                    .query_pairs(query)
                    .send_form([
                        ("accused_uid", author.to_string()),
                        ("dynamic_id", id),
                        ("reason_type", reason.to_string()),
                        ("reason_desc", detail),
                    ])
                    .map_err(http_error)?;
                Envelope::<IgnoredAny>::read(response)?.checked()?;
                return Ok(());
            }
        };
        self.dynamic_json::<IgnoredAny>(endpoint, cookie, referer, query, payload)?;
        Ok(())
    }

    pub fn dynamic_topic_action(
        &self,
        account: &Session,
        cookie: &HeaderValue,
        id: NonZeroU64,
        action: TopicAction,
    ) -> Result<(), RequestError> {
        let mut fields = vec![("topic_id", id.to_string())];
        let endpoint = match action {
            TopicAction::Like(like) => {
                fields.extend([
                    ("action", if like { "like" } else { "cancel_like" }.into()),
                    ("up_mid", account.account().mid.to_string()),
                    ("business", "topic".into()),
                ]);
                "/x/topic/like"
            }
            TopicAction::Favorite(true) => "/x/topic/fav/sub/add",
            TopicAction::Favorite(false) => "/x/topic/fav/sub/cancel",
        };
        self.web_post(endpoint, cookie, csrf(account)?, fields, [])
    }

    fn dynamic_request(
        &self,
        endpoint: &str,
        cookie: &HeaderValue,
        referer: &str,
    ) -> Request<'_> {
        self.transport
            .post(format!("{API}{endpoint}"))
            .header(header::COOKIE, cookie)
            .header(header::ORIGIN, WEB_ORIGIN)
            .header(header::REFERER, referer)
            .header(header::ACCEPT, "application/json")
    }

    fn dynamic_json<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        cookie: &HeaderValue,
        referer: &str,
        query: impl IntoIterator<Item = (impl AsRef<str>, impl AsRef<str>)>,
        payload: Value,
    ) -> Result<Option<T>, RequestError> {
        let response = self
            .dynamic_request(endpoint, cookie, referer)
            .query_pairs(query)
            .send_json(payload)
            .map_err(http_error)?;
        Envelope::read(response)?.checked()
    }
}

pub fn topic_report_url(topic: &Topic) -> Url {
    let mut url = Url::parse("https://www.bilibili.com/h5/topic-active/topic-report").unwrap();
    url.query_pairs_mut()
        .append_pair("topic_id", &topic.id.to_string())
        .append_pair("topic_name", &topic.name);
    url
}

fn app_meta() -> Value {
    json!({ "app_meta": { "from": "create.dynamic.web", "mobi_app": "web" } })
}

fn content_node(segment: Segment) -> Value {
    match segment {
        Segment::Text(text) => node(text, 1, String::new()),
        Segment::Emoji { token, .. } => node(token, 9, String::new()),
        Segment::Mention(person) => node(format!("@{}", person.name), 2, person.id.to_string()),
        Segment::Topic(topic) => node(format!("#{}#", topic.name), 1, String::new()),
        Segment::Link { url, .. } => node(url.as_str(), 1, String::new()),
    }
}

fn node(text: impl AsRef<str>, kind: u8, biz_id: String) -> Value {
    json!({ "raw_text": text.as_ref(), "type": kind, "biz_id": biz_id })
}

fn upload_id(account: &Session) -> String {
    let now = Utc::now();
    let suffix = RandomState::new().hash_one(now.timestamp_subsec_nanos()) % 9000 + 1000;
    format!("{}_{}_{suffix}", account.account().mid, now.timestamp())
}

fn csrf(account: &Session) -> Result<&str, RequestError> {
    account
        .csrf()
        .ok_or_else(|| unavailable("当前登录缺少 CSRF 凭据，请重新登录。"))
}

fn comment_account(
    account: &Session,
    cookie: &HeaderValue,
) -> Result<CommentAccount, RequestError> {
    Ok(CommentAccount {
        cookie: cookie.clone(),
        csrf: csrf(account)?.into(),
    })
}

fn unavailable(message: impl Into<String>) -> RequestError {
    RequestError::Unavailable(message.into())
}

#[derive(Deserialize)]
struct PublishedDynamic {
    dyn_id: Option<WireId>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum WireId {
    Number(u64),
    Text(String),
}

impl WireId {
    fn nonzero(self) -> Option<NonZeroU64> {
        match self {
            Self::Number(id) => NonZeroU64::new(id),
            Self::Text(id) => id.parse().ok(),
        }
    }
}
