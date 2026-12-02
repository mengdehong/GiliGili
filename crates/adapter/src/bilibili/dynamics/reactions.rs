use std::num::NonZeroU64;

use app_core::dynamics::DynamicReactions;
use prost::Message;
use ureq::http::header;

use super::{DynamicId, Page, Person, Reaction};
use crate::bilibili::network::ResponseRead;
use crate::bilibili::{Api, RequestError, api_error, http_error, image_url};

const APP_RPC: &str = "https://app.bilibili.com/bilibili.app.dynamic.v2.Dynamic";
const APP_USER_AGENT: &str = "Mozilla/5.0 BiliDroid/8.43.0 (bbcallen@gmail.com) os/android model/android mobi_app/android build/8430300 channel/master innerVer/8430300 osVer/15 network/2";

impl Api {
    fn dynamic_reaction_rpc<T: Message + Default>(
        &self,
        method: &str,
        payload: impl Message,
        access_key: Option<&str>,
    ) -> Result<T, RequestError> {
        let body = payload.encode_to_vec();
        let size = u32::try_from(body.len()).map_err(|_| invalid_response())?;
        let mut frame = Vec::with_capacity(5 + body.len());
        frame.push(0);
        frame.extend_from_slice(&size.to_be_bytes());
        frame.extend_from_slice(&body);
        let mut request = self
            .transport
            .grpc_post(format!("{APP_RPC}/{method}"))
            .header(header::USER_AGENT, APP_USER_AGENT)
            .header("te", "trailers")
            .header("env", "prod")
            .header("app-key", "android64")
            .header("x-bili-aurora-zone", "sh001");
        if let Some(access_key) = access_key {
            request = request.header(header::AUTHORIZATION, format!("identify_v1 {access_key}"));
        }
        let mut response = request.send(frame).map_err(http_error)?;
        let response_header = |name| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
        };
        if response_header("grpc-status") != Some("0") {
            if let Some(code) = response_header("bili-status-code")
                .and_then(|value| value.parse().ok())
                .filter(|code| *code != 0)
            {
                return Err(api_error(code, None));
            }
            return Err(invalid_response());
        }
        let body = response.read_bytes(2 * 1024 * 1024).map_err(http_error)?;
        let ([flag, size @ ..], payload) =
            body.split_first_chunk::<5>().ok_or_else(invalid_response)?;
        if *flag != 0 || u32::from_be_bytes(*size) as usize != payload.len() {
            return Err(invalid_response());
        }
        T::decode(payload).map_err(|_| invalid_response())
    }
}

fn invalid_response() -> RequestError {
    RequestError::Retryable("哔哩哔哩未返回可读取的动态互动列表。".into())
}

#[derive(Message)]
struct LikeRequest {
    #[prost(string, tag = "1")]
    dynamic_id: String,
    #[prost(uint64, tag = "4")]
    uid_offset: u64,
    #[prost(uint32, tag = "5")]
    page: u32,
}

#[derive(Message)]
struct LikeResponse {
    #[prost(message, repeated, tag = "1")]
    users: Vec<RpcAuthor>,
    #[prost(bool, tag = "2")]
    has_more: bool,
}

#[derive(Message)]
struct RepostRequest {
    #[prost(string, tag = "1")]
    dynamic_id: String,
    #[prost(string, tag = "4")]
    offset: String,
    #[prost(uint32, tag = "6")]
    repost_type: u32,
}

#[derive(Message)]
struct RepostResponse {
    #[prost(message, repeated, tag = "1")]
    items: Vec<RepostItem>,
    #[prost(string, tag = "2")]
    offset: String,
    #[prost(bool, tag = "3")]
    has_more: bool,
}

#[derive(Message)]
struct RpcAuthor {
    #[prost(uint64, tag = "1")]
    mid: u64,
    #[prost(message, optional, tag = "3")]
    info: Option<RpcPerson>,
}

impl RpcAuthor {
    fn person(self) -> Option<Person> {
        let info = self.info.unwrap_or_default();
        let id = NonZeroU64::new(self.mid).or_else(|| NonZeroU64::new(info.mid))?;
        Some(Person {
            id,
            name: if info.name.is_empty() {
                id.to_string()
            } else {
                info.name
            },
            avatar: image_url(&info.face).map(Into::into),
        })
    }
}

#[derive(Message)]
struct RpcPerson {
    #[prost(uint64, tag = "1")]
    mid: u64,
    #[prost(string, tag = "2")]
    name: String,
    #[prost(string, tag = "3")]
    face: String,
}

#[derive(Message)]
struct RepostItem {
    #[prost(message, repeated, tag = "3")]
    modules: Vec<RpcModule>,
    #[prost(message, optional, tag = "4")]
    extend: Option<RpcExtend>,
}

impl RepostItem {
    fn reaction(self) -> Option<Reaction> {
        let extend = self.extend.unwrap_or_default();
        let mut author = None;
        let mut description = None;
        let mut summary = extend.summary;
        for module in self.modules {
            author = module.author.or(author);
            description = module.description.or(description);
            summary = summary.or(module.summary);
        }
        let text = summary
            .and_then(RpcOpusSummary::text)
            .or_else(|| description.and_then(RpcDescription::text))
            .or_else(|| join_text(extend.description.into_iter().map(|item| item.text)));
        Some(Reaction {
            person: author?.person()?,
            action: "转发".into(),
            post: extend.dynamic_id.parse().ok().map(DynamicId),
            text,
        })
    }
}

#[derive(Message)]
struct RpcModule {
    #[prost(message, optional, tag = "2")]
    author: Option<RpcAuthor>,
    #[prost(message, optional, tag = "4")]
    description: Option<RpcDescription>,
    #[prost(message, optional, tag = "30")]
    summary: Option<RpcOpusSummary>,
}

#[derive(Message)]
struct RpcExtend {
    #[prost(string, tag = "1")]
    dynamic_id: String,
    #[prost(message, repeated, tag = "7")]
    description: Vec<RpcText>,
    #[prost(message, optional, tag = "20")]
    summary: Option<RpcOpusSummary>,
}

#[derive(Message)]
struct RpcDescription {
    #[prost(message, repeated, tag = "1")]
    nodes: Vec<RpcText>,
    #[prost(string, tag = "3")]
    text: String,
}

impl RpcDescription {
    fn text(self) -> Option<String> {
        if self.text.is_empty() {
            join_text(self.nodes.into_iter().map(|node| node.text))
        } else {
            Some(self.text)
        }
    }
}

#[derive(Message)]
struct RpcText {
    #[prost(string, tag = "1")]
    text: String,
}

#[derive(Message)]
struct RpcOpusSummary {
    #[prost(message, optional, tag = "2")]
    summary: Option<RpcParagraph>,
}

impl RpcOpusSummary {
    fn text(self) -> Option<String> {
        join_text(self.summary?.text?.nodes.into_iter().map(|node| {
            if node.raw_text.is_empty() {
                node.word.map(|word| word.text).unwrap_or_default()
            } else {
                node.raw_text
            }
        }))
    }
}

#[derive(Message)]
struct RpcParagraph {
    #[prost(message, optional, tag = "3")]
    text: Option<RpcTextNodes>,
}

#[derive(Message)]
struct RpcTextNodes {
    #[prost(message, repeated, tag = "1")]
    nodes: Vec<RpcTextNode>,
}

#[derive(Message)]
struct RpcTextNode {
    #[prost(string, tag = "2")]
    raw_text: String,
    #[prost(message, optional, tag = "3")]
    word: Option<RpcText>,
}

fn join_text(nodes: impl Iterator<Item = String>) -> Option<String> {
    let text: String = nodes.collect();
    (!text.trim().is_empty()).then_some(text)
}

impl DynamicReactions for Api {
    fn dynamic_likes(
        &self,
        id: DynamicId,
        offset: Option<&str>,
        access_key: Option<&str>,
    ) -> Result<Page<Reaction>, RequestError> {
        let (page, uid_offset) = match offset {
            Some(offset) => offset
                .split_once(':')
                .and_then(|(page, id)| Some((page.parse::<u32>().ok()?, id.parse::<u64>().ok()?)))
                .ok_or_else(invalid_response)?,
            None => (1, 0),
        };
        let response: LikeResponse = self.dynamic_reaction_rpc(
            "LikeList",
            LikeRequest {
                dynamic_id: id.0.to_string(),
                uid_offset,
                page,
            },
            access_key,
        )?;
        let next = response
            .has_more
            .then(|| {
                let last = response.users.last()?;
                let mid = NonZeroU64::new(last.mid)
                    .or_else(|| NonZeroU64::new(last.info.as_ref()?.mid))?;
                Some(format!("{}:{mid}", page.checked_add(1)?))
            })
            .flatten();
        Ok(Page {
            items: response
                .users
                .into_iter()
                .filter_map(|author| {
                    Some(Reaction {
                        person: author.person()?,
                        action: "点赞".into(),
                        post: None,
                        text: None,
                    })
                })
                .collect(),
            next,
        })
    }

    fn dynamic_reposts(
        &self,
        id: DynamicId,
        offset: Option<&str>,
        access_key: Option<&str>,
    ) -> Result<Page<Reaction>, RequestError> {
        let result: RepostResponse = self.dynamic_reaction_rpc(
            "RepostList",
            RepostRequest {
                dynamic_id: id.0.to_string(),
                offset: offset.unwrap_or_default().into(),
                repost_type: 1,
            },
            access_key,
        )?;
        let next = (result.has_more
            && !result.offset.is_empty()
            && Some(result.offset.as_str()) != offset)
            .then_some(result.offset);
        Ok(Page {
            items: result
                .items
                .into_iter()
                .filter_map(RepostItem::reaction)
                .collect(),
            next,
        })
    }
}
