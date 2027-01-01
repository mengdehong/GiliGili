pub(in crate::bilibili) mod response;

use std::{collections::HashSet, num::NonZeroU64};

use app_core::dynamics::{DynamicPortal, DynamicRead, FollowedAuthor};
use http::{HeaderValue, header};
use serde::Deserialize;
use serde_json::Value;

use super::{
    AlbumId, DetailTarget, DynamicId, FEATURES, FeedPage, Page, Person, Post, REFERER, Reaction, Source,
    Topic, TopicDetail, Vote, VoteChoice,
};
use crate::bilibili::network::{HttpError, ResponseRead};
use crate::bilibili::{API, Api, Envelope, RequestError, SITE, http_error};

use self::response::{
    apply_opus, array, asset, feed_page, first_text, flag, ident, matching_item, missing_post, next,
    number, person, post, post_from_opus, private_opus, topic,
};

const DETAIL: &str = "/x/polymer/web-dynamic/v1/detail";
const DETAIL_FEATURES: &str = "itemOpusStyle,opusBigCover,onlyfansVote,endFooterHidden,decorationCard,onlyfansAssetsV2,ugcDelete,onlyfansQaCard,editable,opusPrivateVisible,avatarAutoTheme,sunflowerStyle,cardsEnhance,eva3CardOpus,eva3CardVideo,eva3CardComment,eva3CardVote,eva3CardUser";
const OPUS_FEATURES: &str = "onlyfansVote,onlyfansAssetsV2,onlyfansOpusCard,decorationCard,htmlNewStyle,ugcDelete,editable,opusPrivateVisible,opusTribeeApprovedThread,opusTribeeRejectThread,opusTribeeFeatured,opusTribeeModifyCategory,opusTribeeRemoveThread,opusTribeeCoin,tribeeEdit,avatarAutoTheme,avatarTypeOpus,sunflowerStyle,articleEnhance,cardsEnhance,eva3CardOpus,eva3CardVideo,eva3CardComment,eva3CardVote,eva3CardUser";

#[derive(Deserialize)]
struct FeedUpdate {
    update_num: u64,
}

fn feed_type(source: Source) -> Option<&'static str> {
    match source {
        Source::All | Source::TextAndImage | Source::Forward => Some("all"),
        Source::Video => Some("video"),
        Source::Pgc => Some("pgc"),
        Source::Followed(_) | Source::User(_) | Source::Topic { .. } | Source::FoldedTopic { .. } => {
            None
        }
    }
}

fn followed_page(data: &Value, offset: Option<&str>) -> Result<Page<FollowedAuthor>, RequestError> {
    let list = if offset.is_some() {
        data.get("uplist").unwrap_or(data)
    } else {
        &data["up_list"]
    };
    let items = list["items"]
        .as_array()
        .ok_or_else(|| RequestError::InvalidResponse("关注列表缺少 UP 主数据。".into()))?;
    Ok(Page {
        items: items
            .iter()
            .filter_map(|item| {
                Some(FollowedAuthor {
                    person: person(item)?,
                    has_update: flag(&item["has_update"]),
                    room: None,
                })
            })
            .collect(),
        next: next(list, offset),
    })
}

fn parse_portal(data: &Value) -> DynamicPortal {
    DynamicPortal {
        authors: followed_page(data, None),
        live: portal_live(data),
    }
}

fn portal_live(data: &Value) -> Result<Vec<FollowedAuthor>, RequestError> {
    let live = &data["live_users"];
    let invalid = || RequestError::InvalidResponse("动态页直播列表格式有误。".into());
    let count = number(&live["count"]);
    let items = match &live["items"] {
        Value::Array(items) => items,
        Value::Null if count == Some(0) => return Ok(Vec::new()),
        _ => return Err(invalid()),
    };
    let mut seen = HashSet::new();
    let rows: Vec<_> = items
        .iter()
        .filter_map(|item| {
            let room = ident(&item["room_id"])?;
            let person = person(item)?;
            seen.insert(person.id).then_some(FollowedAuthor {
                person,
                has_update: false,
                room: Some(room),
            })
        })
        .collect();
    if rows.is_empty() && (!items.is_empty() || count.is_some_and(|n| n > 0)) {
        return Err(invalid());
    }
    Ok(rows)
}

impl Api {
    fn portal_data(&self, cookie: Option<&HeaderValue>) -> Result<Value, RequestError> {
        self.get_envelope(
            "/x/polymer/web-dynamic/v1/portal",
            REFERER,
            [("up_list_more", "1"), ("web_location", "333.1365")],
            cookie,
        )?
        .into_data()
    }

    fn dynamic_user(
        &self,
        id: NonZeroU64,
        offset: Option<&str>,
        cookie: Option<&HeaderValue>,
    ) -> Result<FeedPage, RequestError> {
        let query = self.sign_wbi_query(
            [
                ("host_mid", id.to_string()),
                ("offset", offset.unwrap_or_default().into()),
                ("timezone_offset", "-480".into()),
                ("features", FEATURES.into()),
                ("platform", "web".into()),
                ("web_location", "333.1387".into()),
                ("dm_img_list", "[]".into()),
                ("dm_img_inter", r#"{"ds":[],"wh":[0,0,0],"of":[0,0,0]}"#.into()),
                (
                    "x-bili-device-req-json",
                    r#"{"platform":"web","device":"pc","spmid":"333.1387"}"#.into(),
                ),
            ],
            cookie,
        )?;
        let mut request = self
            .transport
            .get(format!("{API}/x/polymer/web-dynamic/v1/feed/space"))
            .no_redirect()
            .header(header::ORIGIN, "https://space.bilibili.com")
            .header(header::REFERER, format!("https://space.bilibili.com/{id}/dynamic"))
            .header(header::ACCEPT, "application/json")
            .query_pairs(query);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        let data: Value = Envelope::read(request.call().map_err(http_error)?)?.into_data()?;
        Ok(feed_page(&data, offset, Source::User(id)))
    }

    fn dynamic_detail_response(
        &self,
        target: DetailTarget,
        cookie: Option<&HeaderValue>,
    ) -> Result<Envelope<Value>, RequestError> {
        let mut query = vec![
            ("timezone_offset", "-480".into()),
            ("features", DETAIL_FEATURES.into()),
            ("gaia_source", "Athena".into()),
            ("web_location", "333.1330".into()),
            (
                "x-bili-device-req-json",
                r#"{"platform":"web","device":"pc","spmid":"333.1330"}"#.into(),
            ),
        ];
        let referer = match target {
            DetailTarget::Dynamic(id) => {
                query.push(("id", id.0.to_string()));
                id.url()
            }
            DetailTarget::Album(id) => {
                query.extend([("rid", id.0.to_string()), ("type", AlbumId::QUERY_TYPE.into())]);
                id.url()
            }
        };
        if let Some(csrf) = cookie.and_then(|cookie| cookie.to_str().ok()).and_then(|cookie| {
            cookie
                .split(';')
                .map(str::trim)
                .find_map(|pair| pair.strip_prefix("bili_jct="))
        }) {
            query.push(("csrf", csrf.into()));
        }
        self.get_envelope(DETAIL, referer.as_str(), query, cookie)
    }

    fn dynamic_opus(&self, id: DynamicId, cookie: Option<&HeaderValue>) -> Result<Value, RequestError> {
        let mut data = self.opus_detail_response(id, cookie)?;
        matching_item(data["item"].take(), id)
    }

    pub(in crate::bilibili) fn opus_detail_response(
        &self,
        id: DynamicId,
        cookie: Option<&HeaderValue>,
    ) -> Result<Value, RequestError> {
        let query = self.sign_wbi_query(
            [
                ("id", id.0.to_string()),
                ("timezone_offset", "-480".into()),
                ("features", OPUS_FEATURES.into()),
            ],
            cookie,
        )?;
        self.get_envelope("/x/polymer/web-dynamic/v1/opus/detail", id.url().as_str(), query, cookie)?
            .into_data()
    }

    pub(in crate::bilibili) fn dynamic_opus_page(
        &self,
        id: DynamicId,
        cookie: Option<&HeaderValue>,
    ) -> Result<Value, RequestError> {
        self.dynamic_opus_document(id, cookie)?
            .ok_or_else(|| RequestError::Unavailable("此动态未公开。".into()))
    }

    fn dynamic_opus_document(
        &self,
        id: DynamicId,
        cookie: Option<&HeaderValue>,
    ) -> Result<Option<Value>, RequestError> {
        let url = id.url();
        let mut request = self
            .transport
            .get(url.as_str())
            .no_redirect()
            .header(header::REFERER, SITE)
            .header(header::ACCEPT, "text/html");
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        let mut response = match request.call() {
            Ok(response) if response.status().is_success() => response,
            Err(HttpError::StatusCode(404 | 410)) => return Ok(None),
            Ok(response) => {
                return Err(http_error(HttpError::StatusCode(response.status().as_u16())));
            }
            Err(error) => return Err(http_error(error)),
        };
        let html = response.read_text(8 * 1024 * 1024).map_err(http_error)?;
        let (_, state) = html.split_once("window.__INITIAL_STATE__=").ok_or_else(missing_post)?;
        let mut state = Value::deserialize(&mut serde_json::Deserializer::from_str(state))
            .map_err(|_| missing_post())?;
        matching_item(state["detail"].take(), id).map(Some)
    }
}

impl DynamicRead for Api {
    fn dynamic_feed(
        &self,
        source: Source,
        offset: Option<&str>,
        cookie: Option<&HeaderValue>,
    ) -> Result<FeedPage, RequestError> {
        let mut query = Vec::new();
        let endpoint = match source {
            Source::All
            | Source::Video
            | Source::TextAndImage
            | Source::Forward
            | Source::Pgc
            | Source::Followed(_) => {
                query.push(("features", FEATURES.into()));
                if let Some(typ) = feed_type(source) {
                    query.push(("type", typ.into()));
                }
                if let Source::Followed(id) = source {
                    query.push(("host_mid", id.to_string()));
                }
                "/x/polymer/web-dynamic/v1/feed/all"
            }
            Source::User(id) => return self.dynamic_user(id, offset, cookie),
            Source::Topic { id, sort } => {
                query.extend([
                    ("topic_id", id.to_string()),
                    ("sort_by", sort.unwrap_or_default().to_string()),
                    ("page_size", "20".into()),
                    ("source", "Web".into()),
                    ("features", FEATURES.into()),
                ]);
                "/x/polymer/web-dynamic/v1/feed/topic"
            }
            Source::FoldedTopic { id, sort } => {
                query.extend([
                    ("topic_id", id.to_string()),
                    ("sort_by", sort.unwrap_or_default().to_string()),
                ]);
                "/x/topic/web/details/fold"
            }
        };
        if let Some(offset) = offset.filter(|_| !matches!(source, Source::FoldedTopic { .. })) {
            query.push(("offset", offset.into()));
        }
        let response: Envelope<Value> = self.get_envelope(endpoint, REFERER, query, cookie)?;
        if response.code == 4101132 {
            return Ok(feed_page(&Value::Null, offset, source));
        }
        let data = response.checked()?.unwrap_or_default();
        Ok(feed_page(&data, offset, source))
    }

    fn has_dynamic_feed_updates(
        &self,
        source: Source,
        baseline: &str,
        cookie: Option<&HeaderValue>,
    ) -> Result<Option<bool>, RequestError> {
        let Some(typ) = feed_type(source) else {
            return Ok(None);
        };
        let update: FeedUpdate = self
            .get_envelope(
                "/x/polymer/web-dynamic/v1/feed/all/update",
                REFERER,
                [("type", typ), ("update_baseline", baseline)],
                cookie,
            )?
            .into_data()?;
        Ok(Some(update.update_num > 0))
    }

    fn dynamic_detail(
        &self,
        target: DetailTarget,
        cookie: Option<&HeaderValue>,
    ) -> Result<Post, RequestError> {
        let data = match self
            .dynamic_detail_response(target, cookie)
            .and_then(Envelope::into_data)
        {
            Ok(data) => data,
            Err(error) => {
                return match target {
                    DetailTarget::Dynamic(id) => self
                        .dynamic_opus_page(id, cookie)
                        .and_then(|item| post_from_opus(&item))
                        .or(Err(error)),
                    DetailTarget::Album(_) => Err(error),
                };
            }
        };
        let item = &data["item"];
        let mut post = post(item)
            .filter(|post| match target {
                DetailTarget::Dynamic(id) => post.id == id,
                DetailTarget::Album(id) => {
                    ident(&item["basic"]["rid_str"]).is_none_or(|rid| rid == id.0)
                }
            })
            .ok_or_else(missing_post)?;
        if post.full_text_in_opus {
            let item = self
                .dynamic_opus(post.id, cookie)
                .or_else(|error| self.dynamic_opus_page(post.id, cookie).or(Err(error)))?;
            apply_opus(&mut post, &item)?;
        }
        Ok(post)
    }

    fn check_dynamic_visibility(&self, id: DynamicId) -> Result<bool, RequestError> {
        match self.dynamic_opus_document(id, None) {
            Ok(Some(item)) if private_opus(&item) => return Ok(false),
            Ok(Some(item)) if post_from_opus(&item).is_ok() => return Ok(true),
            Ok(None) => return Ok(false),
            _ => {}
        }
        let result = self.dynamic_detail_response(DetailTarget::Dynamic(id), None)?;
        if result.code == -404 {
            return Ok(false);
        }
        let data = result.into_data()?;
        let post = post(&data["item"])
            .filter(|post| post.id == id)
            .ok_or_else(missing_post)?;
        Ok(!post.private)
    }

    fn dynamic_portal(&self, cookie: Option<&HeaderValue>) -> Result<DynamicPortal, RequestError> {
        let data = self.portal_data(cookie)?;
        Ok(parse_portal(&data))
    }

    fn dynamic_followed(
        &self,
        offset: Option<&str>,
        cookie: Option<&HeaderValue>,
    ) -> Result<Page<FollowedAuthor>, RequestError> {
        let data: Value = if let Some(offset) = offset {
            self.get_envelope(
                "/x/polymer/web-dynamic/v1/uplist",
                REFERER,
                [("offset", offset), ("platform", "web"), ("web_location", "333.1365")],
                cookie,
            )?
            .into_data()?
        } else {
            self.portal_data(cookie)?
        };
        followed_page(&data, offset)
    }

    fn dynamic_topics(
        &self,
        keyword: Option<&str>,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<Topic>, RequestError> {
        let data: Value = self
            .get_envelope(
                "/x/topic/pub/search",
                REFERER,
                [
                    ("keywords", keyword.unwrap_or_default().trim()),
                    ("content", ""),
                    ("page_size", "20"),
                    ("page_num", "1"),
                    ("web_location", "333.1365"),
                ],
                cookie,
            )?
            .into_data()?;
        Ok(array(&data["topic_items"]).iter().filter_map(topic).collect())
    }

    fn dynamic_topic(
        &self,
        id: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<TopicDetail, RequestError> {
        let data: Value = self
            .get_envelope(
                "/x/topic/web/details/top",
                REFERER,
                [("topic_id", id.to_string()), ("source", "Web".into())],
                cookie,
            )?
            .into_data()?;
        let item = &data["top_details"]["topic_item"];
        Ok(TopicDetail {
            topic: topic(item)
                .filter(|topic| topic.id == id)
                .ok_or_else(|| RequestError::Unavailable("哔哩哔哩未返回此话题的详情。".into()))?,
            description: item["description"].as_str().unwrap_or_default().into(),
            likes: number(&item["like"]).unwrap_or_default(),
            liked: flag(&item["is_like"]),
            favorite: flag(&item["is_fav"]),
        })
    }

    fn dynamic_reactions(
        &self,
        id: DynamicId,
        offset: Option<&str>,
        cookie: Option<&HeaderValue>,
    ) -> Result<Page<Reaction>, RequestError> {
        let query = [("id", id.0.to_string()), ("web_location", "333.1369".into())]
            .into_iter()
            .chain(offset.map(|offset| ("offset", offset.into())));
        let data: Value = self
            .get_envelope("/x/polymer/web-dynamic/v1/detail/reaction", REFERER, query, cookie)?
            .into_data()?;
        let items = array(&data["items"])
            .iter()
            .filter_map(|item| {
                Some(Reaction {
                    person: person(item)?,
                    action: item["action"].as_str().unwrap_or_default().into(),
                    post: None,
                    text: None,
                })
            })
            .collect();
        Ok(Page { items, next: next(&data, offset) })
    }

    fn dynamic_mentions(
        &self,
        keyword: Option<&str>,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<Person>, RequestError> {
        let query = [("web_location", "333.1365")].into_iter().chain(
            keyword
                .map(str::trim)
                .filter(|keyword| !keyword.is_empty())
                .map(|keyword| ("keyword", keyword)),
        );
        let data: Value = self
            .get_envelope("/x/polymer/web-dynamic/v1/mention/search", REFERER, query, cookie)?
            .into_data()?;
        let mut ids = HashSet::new();
        Ok(array(&data["groups"])
            .iter()
            .flat_map(|group| array(&group["items"]))
            .filter_map(person)
            .filter(|person| ids.insert(person.id))
            .collect())
    }

    fn dynamic_vote(&self, id: NonZeroU64, cookie: Option<&HeaderValue>) -> Result<Vote, RequestError> {
        let data: Value = self
            .get_envelope("/x/vote/vote_info", REFERER, [("vote_id", id.to_string())], cookie)?
            .into_data()?;
        let info = &data["vote_info"];
        if ident(&info["vote_id"]) != Some(id) {
            return Err(RequestError::Unavailable("哔哩哔哩未返回此投票的详情。".into()));
        }
        Ok(Vote {
            title: first_text(&[&info["title"], &info["desc"]]).unwrap_or_default().into(),
            options: array(&info["options"])
                .iter()
                .filter_map(|option| {
                    Some(VoteChoice {
                        id: ident(&option["opt_idx"])?,
                        text: option["opt_desc"].as_str().unwrap_or_default().into(),
                        image: asset(&option["img_url"]),
                        count: number(&option["cnt"]),
                    })
                })
                .collect(),
            max_choices: number(&info["choice_cnt"])
                .and_then(|value| usize::try_from(value).ok())
                .unwrap_or(1)
                .max(1),
            ends_at: number(&info["end_time"])
                .and_then(|value| i64::try_from(value).ok())
                .filter(|value| *value > 0),
            selected: array(&data["my_votes"]).iter().filter_map(ident).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn followed_pages_decode_update_flags_and_cursors() {
        let list = serde_json::json!({
            "items": [
                {"mid": 11, "name": "十一", "face": "//i.example.com/avatar.jpg", "has_update": true},
                {"mid": 12, "name": "十二", "has_update": 1},
                {"mid": 13, "name": "十三", "has_update": false},
                {"mid": 14, "name": "十四", "has_update": 0},
                {"mid": 15, "name": "十五"},
                {"mid": 0, "has_update": true}
            ],
            "has_more": true,
            "offset": "next"
        });
        for (data, offset) in [
            (serde_json::json!({"up_list": list}), None),
            (serde_json::json!({"uplist": list}), Some("previous")),
            (list.clone(), Some("previous")),
        ] {
            let page = followed_page(&data, offset).unwrap();
            let flags: Vec<_> = page
                .items
                .iter()
                .map(|author| (author.person.id.get(), author.has_update))
                .collect();
            assert_eq!(flags, [(11, true), (12, true), (13, false), (14, false), (15, false)]);
            assert_eq!(page.items[0].person.name, "十一");
            assert!(page.items[0].person.avatar.is_some());
            assert_eq!(page.next.as_deref(), Some("next"));
        }
        assert_eq!(followed_page(&list, Some("next")).unwrap().next, None);
    }

    #[test]
    fn followed_page_distinguishes_empty_and_malformed_lists() {
        let empty = serde_json::json!({"up_list": {"items": [], "has_more": false}});
        assert!(followed_page(&empty, None).unwrap().items.is_empty());
        let malformed = serde_json::json!({"uplist": {"items": {}}});
        assert!(matches!(
            followed_page(&malformed, Some("cursor")),
            Err(RequestError::InvalidResponse(_))
        ));
    }

    #[test]
    fn update_count_distinguishes_zero_from_malformed_data() {
        let decode = |json| {
            Envelope::<FeedUpdate>::decode(serde_json::from_str(json).unwrap())
                .and_then(Envelope::into_data)
        };
        for (json, expected) in [
            (r#"{"code":0,"data":{"update_num":0}}"#, 0),
            (r#"{"code":0,"data":{"update_num":3}}"#, 3),
        ] {
            assert_eq!(decode(json).unwrap().update_num, expected);
        }
        for json in [
            r#"{"code":0,"data":null}"#,
            r#"{"code":0,"data":{}}"#,
            r#"{"code":0,"data":{"update_num":-1}}"#,
            r#"{"code":0,"data":{"update_num":"0"}}"#,
        ] {
            assert!(matches!(decode(json), Err(RequestError::InvalidResponse(_))));
        }
    }
}
