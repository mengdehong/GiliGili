mod actions;
mod response;

use std::{collections::HashSet, num::NonZeroU64};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use reqwest::{blocking::Response, header::{self, HeaderValue}};
use url::Url;

use crate::bilibili::network::{HttpError, ResponseRead};
use super::{
    API, Api, Envelope, RequestError, SITE,
    accounts::Buvid,
    api_error, http_error,
    links::{Bvid, VideoId},
    signing::sign_app_query,
};
use response::{app_card, app_cursor, array, season_card, video_card, weekly_issue};

const APP: &str = "https://app.bilibili.com";
const APP_AGENT: &str = "Mozilla/5.0 BiliDroid/2.0.1 (bbcallen@gmail.com) os/android model/android_hd mobi_app/android_hd build/2001100 channel/master innerVer/2001100 osVer/15 network/2";
const POPULAR_SIZE: usize = 20;
const HISTORY_SIZE: usize = 100;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    App,
    #[default]
    Web,
    Desktop,
}

impl Source {
    pub const ALL: [Self; 3] = [Self::App, Self::Web, Self::Desktop];

    pub fn label(self) -> &'static str {
        match self {
            Self::App => "App 端",
            Self::Web => "Web 端",
            Self::Desktop => "桌面端 / PC",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageRequest {
    Initial,
    Refresh(u32),
    More(u32),
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum CardTarget {
    Video(VideoId),
    Season(Url),
    Dynamic(Url),
}

#[derive(Clone, Debug)]
pub struct Card {
    pub target: CardTarget,
    pub title: String,
    pub cover: Option<String>,
    pub owner: String,
    pub owner_id: Option<NonZeroU64>,
    pub aid: Option<NonZeroU64>,
    pub cid: Option<NonZeroU64>,
    pub duration: Option<u64>,
    pub views: Option<u64>,
    pub danmaku: Option<u64>,
    pub likes: Option<u64>,
    pub published: Option<i64>,
    pub category: Option<String>,
    pub reason: Option<String>,
    pub badge: Option<String>,
    pub followed: bool,
    pub app_feedback: Option<AppFeedback>,
}

impl Card {
    pub fn bvid(&self) -> Option<Bvid> {
        match &self.target {
            CardTarget::Video(VideoId::Bv(bvid)) => Some(bvid.clone()),
            CardTarget::Video(VideoId::Av(aid)) => response::av_to_bv(*aid),
            _ => None,
        }
    }

    pub fn preview(&self) -> Option<super::VideoCard> {
        Some(super::VideoCard {
            bvid: self.bvid()?,
            title: self.title.clone(),
            owner: self.owner.clone(),
            owner_id: self.owner_id,
            cover: self.cover.clone(),
        })
    }
}

#[derive(Clone, Debug)]
pub struct Page {
    pub cards: Vec<Card>,
    pub next: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum RankCategory {
    #[default]
    All,
    Anime,
    Guochuang,
    Douga,
    Music,
    Dance,
    Game,
    Knowledge,
    Tech,
    Sports,
    Car,
    Food,
    Animal,
    Kichiku,
    Fashion,
    Ent,
    Cinephile,
    Documentary,
    Movie,
    Tv,
    Variety,
}

#[derive(Clone, Copy)]
enum RankId {
    Region(u16),
    Season(u8),
}

impl RankCategory {
    pub const ALL: [Self; 21] = [
        Self::All,
        Self::Anime,
        Self::Guochuang,
        Self::Douga,
        Self::Music,
        Self::Dance,
        Self::Game,
        Self::Knowledge,
        Self::Tech,
        Self::Sports,
        Self::Car,
        Self::Food,
        Self::Animal,
        Self::Kichiku,
        Self::Fashion,
        Self::Ent,
        Self::Cinephile,
        Self::Documentary,
        Self::Movie,
        Self::Tv,
        Self::Variety,
    ];

    pub fn label(self) -> &'static str {
        self.entry().0
    }

    fn entry(self) -> (&'static str, RankId) {
        use RankId::{Region, Season};
        match self {
            Self::All => ("全站", Region(0)),
            Self::Anime => ("番剧", Season(1)),
            Self::Guochuang => ("国创", Season(4)),
            Self::Douga => ("动画", Region(1005)),
            Self::Music => ("音乐", Region(1003)),
            Self::Dance => ("舞蹈", Region(1004)),
            Self::Game => ("游戏", Region(1008)),
            Self::Knowledge => ("知识", Region(1010)),
            Self::Tech => ("科技", Region(1012)),
            Self::Sports => ("运动", Region(1018)),
            Self::Car => ("汽车", Region(1013)),
            Self::Food => ("美食", Region(1020)),
            Self::Animal => ("动物", Region(1024)),
            Self::Kichiku => ("鬼畜", Region(1007)),
            Self::Fashion => ("时尚", Region(1014)),
            Self::Ent => ("娱乐", Region(1002)),
            Self::Cinephile => ("影视", Region(1001)),
            Self::Documentary => ("纪录片", Season(3)),
            Self::Movie => ("电影", Season(2)),
            Self::Tv => ("剧集", Season(5)),
            Self::Variety => ("综艺", Season(7)),
        }
    }
}

#[derive(Clone, Debug)]
pub struct WeeklyIssue {
    pub number: u32,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct AppFeedback {
    goto: String,
    id: NonZeroU64,
    pub reasons: Vec<FeedbackReason>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeedbackReason {
    pub label: String,
    kind: FeedbackKind,
    id: NonZeroU64,
    extend: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FeedbackKind {
    Dislike,
    Report,
}

impl Api {
    pub fn recommendations(
        &self,
        source: Source,
        request: PageRequest,
        cookie: Option<&HeaderValue>,
        access_key: Option<&str>,
        buvid: Option<&Buvid>,
    ) -> Result<Page, RequestError> {
        if source == Source::App {
            return self.app_recommendations(request, access_key, buvid);
        }
        let (index, operation) = match request {
            PageRequest::Initial => (0, "0"),
            PageRequest::Refresh(index) => (index, "3"),
            PageRequest::More(index) => (index, "4"),
        };
        let index_param = index.to_string();
        let mut params = vec![
            ("fresh_idx", index_param.clone()),
            ("fresh_type", operation.into()),
        ];
        params.extend(match source {
            Source::App => unreachable!(),
            Source::Web => [
                ("version", "1".into()),
                ("feed_version", "V8".into()),
                ("homepage_ver", "1".into()),
                ("ps", "20".into()),
                ("brush", index_param),
            ]
            .to_vec(),
            Source::Desktop => [
                ("plat", "1".into()),
                ("feed_version", "V1".into()),
                ("ps", "30".into()),
                ("x_num", "3".into()),
                ("y_num", "4".into()),
                ("pc_wx_install", "0".into()),
                ("pc_wx_gm_install", "0".into()),
            ]
            .to_vec(),
        });
        let data = self.wbi_feed(
            "/x/web-interface/wbi/index/top/feed/rcmd",
            params,
            SITE,
            cookie,
        )?;
        let rows = array(&data["item"])?;
        Ok(Page {
            cards: rows.iter().filter_map(video_card).collect(),
            next: if rows.is_empty() {
                None
            } else {
                index.checked_add(1)
            },
        })
    }

    fn app_recommendations(
        &self,
        request: PageRequest,
        access_key: Option<&str>,
        buvid: Option<&Buvid>,
    ) -> Result<Page, RequestError> {
        let (index, pull) = match request {
            PageRequest::Initial | PageRequest::Refresh(_) => (0, "true"),
            PageRequest::More(index) => (index, "false"),
        };
        let mut params = [
            ("build", "8430300"),
            ("c_locale", "zh_CN"),
            ("channel", "master"),
            ("column", "2"),
            ("device", "phone"),
            ("device_name", "android"),
            ("device_type", "0"),
            ("disable_rcmd", "0"),
            ("flush", "8"),
            ("fnval", "976"),
            ("fnver", "0"),
            ("force_host", "2"),
            ("fourk", "1"),
            ("guidance", "1"),
            ("https_url_req", "1"),
            ("idx", &index.to_string()),
            ("mobi_app", "android_i"),
            ("network", "wifi"),
            ("platform", "android"),
            ("player_net", "1"),
            ("pull", pull),
            ("qn", "32"),
            ("recsys_mode", "0"),
            ("s_locale", "zh_CN"),
            ("splash_id", ""),
            (
                "statistics",
                r#"{"appId":1,"platform":3,"version":"8.43.0","abtest":""}"#,
            ),
            ("voice_balance", "0"),
        ]
        .map(|(key, value)| (key, value.to_owned()))
        .to_vec();
        if let Some(access_key) = access_key {
            params.push(("access_key", access_key.into()));
        }
        let mut request = self
            .transport
            .get(format!("{APP}/x/v2/feed/index"))
            .no_redirect()
            .header(header::ACCEPT, "application/json")
            .header(header::USER_AGENT, APP_AGENT)
            .header("app-key", "android_hd")
            .header("env", "prod")
            .query_pairs(sign_app_query(params)?);
        if let Some(buvid) = buvid {
            request = request.header("buvid", buvid.as_str());
        }
        let data = feed_data(read_response(request.call())?)?;
        let rows = array(&data["items"])?;
        Ok(Page {
            cards: rows.iter().filter_map(app_card).collect(),
            next: app_cursor(rows).filter(|cursor| *cursor != index),
        })
    }

    pub fn popular_page(&self, page: u32) -> Result<Page, RequestError> {
        let page = page.max(1);
        let data: Value = self
            .public_envelope(
                super::PublicEndpoint::Popular,
                [("pn", page.to_string()), ("ps", POPULAR_SIZE.to_string())],
            )?
            .into_data()?;
        let rows = array(&data["list"])?;
        let has_more = !rows.is_empty()
            && data["no_more"]
                .as_bool()
                .map_or(rows.len() >= POPULAR_SIZE, |value| !value);
        Ok(Page {
            cards: rows.iter().filter_map(video_card).collect(),
            next: if has_more { page.checked_add(1) } else { None },
        })
    }

    pub fn classics(&self, page: u32) -> Result<Page, RequestError> {
        let page = page.max(1);
        let data = self.wbi_feed(
            "/x/web-interface/popular/precious",
            [
                ("page", page.to_string()),
                ("page_size", HISTORY_SIZE.to_string()),
                ("web_location", "333.934".into()),
            ],
            "https://www.bilibili.com/v/popular/history",
            None,
        )?;
        let rows = array(&data["list"])?;
        Ok(Page {
            cards: rows.iter().filter_map(video_card).collect(),
            next: None,
        })
    }

    pub fn ranking_cards(&self, category: RankCategory) -> Result<Vec<Card>, RequestError> {
        match category.entry().1 {
            RankId::Region(id) => {
                let data = self.wbi_feed(
                    "/x/web-interface/ranking/v2",
                    [("rid", id.to_string()), ("type", "all".into())],
                    SITE,
                    None,
                )?;
                Ok(array(&data["list"])?
                    .iter()
                    .filter_map(video_card)
                    .collect())
            }
            RankId::Season(kind) => {
                let endpoint = if kind == 1 {
                    "/pgc/web/rank/list"
                } else {
                    "/pgc/season/rank/web/list"
                };
                let data = self.wbi_feed(
                    endpoint,
                    [("season_type", kind.to_string()), ("day", "3".into())],
                    SITE,
                    None,
                )?;
                Ok(array(&data["list"])?
                    .iter()
                    .filter_map(season_card)
                    .collect())
            }
        }
    }

    pub fn weekly_issues(&self) -> Result<Vec<WeeklyIssue>, RequestError> {
        let data = self.wbi_feed(
            "/x/web-interface/popular/series/list",
            [("web_location", "333.934".into())],
            "https://www.bilibili.com/v/popular/weekly",
            None,
        )?;
        Ok(array(&data["list"])?
            .iter()
            .filter_map(weekly_issue)
            .collect())
    }

    pub fn weekly(&self, number: u32) -> Result<Vec<Card>, RequestError> {
        let data = self.wbi_feed(
            "/x/web-interface/popular/series/one",
            [
                ("number", number.to_string()),
                ("web_location", "333.934".into()),
            ],
            &format!("https://www.bilibili.com/v/popular/weekly?num={number}"),
            None,
        )?;
        Ok(array(&data["list"])?
            .iter()
            .filter_map(video_card)
            .collect())
    }

    pub fn related_cards(&self, bvid: &Bvid) -> Result<Vec<Card>, RequestError> {
        let data = feed_data(self.feed_get(
            "/x/web-interface/archive/related",
            [("bvid", bvid.to_string())],
            &format!("{SITE}video/{bvid}/"),
            None,
        )?)?;
        let mut seen = HashSet::new();
        Ok(array(&data)?
            .iter()
            .filter_map(video_card)
            .filter(|card| card.bvid().as_ref() != Some(bvid) && seen.insert(card.target.clone()))
            .collect())
    }

    fn wbi_feed(
        &self,
        endpoint: &str,
        params: impl IntoIterator<Item = (&'static str, String)>,
        referer: &str,
        cookie: Option<&HeaderValue>,
    ) -> Result<Value, RequestError> {
        let params = self.sign_wbi_query(params, cookie)?;
        feed_data(self.feed_get(endpoint, params, referer, cookie)?)
    }

    fn feed_get(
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
            .header(header::REFERER, referer)
            .header(header::ORIGIN, super::WEB_ORIGIN)
            .header(header::ACCEPT, "application/json")
            .query_pairs(params);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        read_response(request.call())
    }
}

fn read_response(response: Result<Response, HttpError>) -> Result<Value, RequestError> {
    response
        .map_err(http_error)?
        .read_json()
        .map_err(http_error)
}

fn checked(response: &Value) -> Result<(), RequestError> {
    let status =
        Envelope::<serde::de::IgnoredAny>::deserialize(response).map_err(|_| missing_data())?;
    if status.code == 0 {
        Ok(())
    } else {
        Err(api_error(status.code, status.message))
    }
}

fn feed_data(mut response: Value) -> Result<Value, RequestError> {
    checked(&response)?;
    for key in ["data", "result"] {
        if let Some(value) = response.get_mut(key).filter(|value| !value.is_null()) {
            return Ok(value.take());
        }
    }
    Err(missing_data())
}

fn missing_data() -> RequestError {
    RequestError::Retryable("哔哩哔哩未返回所需的列表数据。".into())
}
