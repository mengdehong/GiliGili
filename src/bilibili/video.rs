mod insights;

use std::num::NonZeroU64;

use serde::{Deserialize, de::DeserializeOwned};
use ureq::http::{HeaderValue, header};

use super::{
    API, Api, Envelope, Flag, RequestError, SITE, http_error,
    links::{Bvid, VideoId},
    favorites::{Folder, ResourceId},
};

pub use self::insights::{AiPoint, AiSection, AiSummary, Note, NotePage};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoTarget {
    pub bvid: Bvid,
    pub aid: NonZeroU64,
}

impl VideoTarget {
    pub fn report_url(&self) -> String {
        format!("{SITE}appeal/?avid={}", self.aid)
    }
}

pub struct VideoAccount<'a> {
    pub cookie: &'a HeaderValue,
    pub mid: NonZeroU64,
    pub csrf: Option<&'a str>,
    pub access_key: Option<&'a str>,
}

impl<'a> VideoAccount<'a> {
    pub(super) fn csrf(&self) -> Result<&'a str, RequestError> {
        self.csrf
            .filter(|value| !value.is_empty())
            .ok_or_else(|| RequestError::SignIn("当前登录缺少 CSRF 凭据，请重新登录。".into()))
    }
}

#[derive(Deserialize)]
pub struct VideoStats {
    #[serde(rename = "view", default, deserialize_with = "count")]
    pub views: Option<u64>,
    #[serde(default, deserialize_with = "count")]
    pub danmaku: Option<u64>,
    #[serde(rename = "reply", default, deserialize_with = "count")]
    pub replies: Option<u64>,
    #[serde(rename = "favorite", default, deserialize_with = "count")]
    pub favorites: Option<u64>,
    #[serde(rename = "coin", default, deserialize_with = "count")]
    pub coins: Option<u64>,
    #[serde(rename = "share", default, deserialize_with = "count")]
    pub shares: Option<u64>,
    #[serde(rename = "like", default, deserialize_with = "count")]
    pub likes: Option<u64>,
}

fn count<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value.as_u64().or_else(|| value.as_str()?.parse().ok()))
}

#[derive(Deserialize)]
pub struct Staff {
    #[serde(default, deserialize_with = "member_mid")]
    pub mid: Option<NonZeroU64>,
    #[serde(default, deserialize_with = "optional_default")]
    pub name: String,
    #[serde(rename = "title", default, deserialize_with = "optional_default")]
    pub role: String,
}

fn member_mid<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<NonZeroU64>, D::Error> {
    Ok(count(deserializer)?.and_then(NonZeroU64::new))
}

fn optional_default<'de, D: serde::Deserializer<'de>, T: Deserialize<'de> + Default>(
    deserializer: D,
) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

pub struct Tag {
    pub id: NonZeroU64,
    pub name: String,
}

#[derive(Deserialize)]
struct TagEntry {
    tag_id: Option<u64>,
    tag_name: Option<String>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Vote {
    #[default]
    None,
    Like,
    Dislike,
}

#[derive(Clone, Copy, Default)]
pub struct Relation {
    pub vote: Vote,
    pub coins: u8,
    pub favorited: bool,
    pub season_favored: Option<bool>,
}

#[derive(Deserialize)]
struct RelationData {
    like: Option<Flag>,
    dislike: Option<Flag>,
    favorite: Option<Flag>,
    season_fav: Option<Flag>,
    coin: Option<u8>,
}

#[derive(Clone, Copy)]
pub enum VoteAction {
    Like,
    Unlike,
    Dislike,
    Undislike,
}

#[derive(Clone, Copy)]
pub enum CoinAmount {
    One,
    Two,
}

#[derive(Deserialize)]
pub struct TripleOutcome {
    #[serde(rename = "like")]
    pub liked: bool,
    #[serde(rename = "coin")]
    pub coined: bool,
    #[serde(rename = "fav")]
    pub favorited: bool,
    #[serde(rename = "multiply")]
    pub coins_added: Option<u8>,
}

impl Api {
    pub fn video_tags(&self, bvid: &Bvid) -> Result<Vec<Tag>, RequestError> {
        let tags = self
            .get_envelope::<Vec<TagEntry>>(
                "/x/web-interface/view/detail/tag",
                &format!("{SITE}video/{bvid}/"),
                [("bvid", bvid.as_str())],
                None,
            )?
            .checked()?
            .unwrap_or_default();
        Ok(tags
            .into_iter()
            .filter_map(|tag| {
                Some(Tag {
                    id: NonZeroU64::new(tag.tag_id?)?,
                    name: tag.tag_name.filter(|name| !name.trim().is_empty())?,
                })
            })
            .collect())
    }

    pub fn video_relation(
        &self,
        target: &VideoTarget,
        account: &VideoAccount,
    ) -> Result<Relation, RequestError> {
        let data: RelationData = self
            .get_envelope(
                "/x/web-interface/archive/relation",
                &format!("{SITE}video/{}/", target.bvid),
                [
                    ("aid", target.aid.to_string()),
                    ("bvid", target.bvid.to_string()),
                ],
                Some(account.cookie),
            )?
            .into_data()?;
        let vote = if data.dislike.is_some_and(Flag::enabled) {
            Vote::Dislike
        } else if data.like.is_some_and(Flag::enabled) {
            Vote::Like
        } else {
            Vote::None
        };
        Ok(Relation {
            vote,
            coins: data.coin.unwrap_or_default(),
            favorited: data.favorite.is_some_and(Flag::enabled),
            season_favored: data.season_fav.map(Flag::enabled),
        })
    }

    pub fn set_video_vote(
        &self,
        target: &VideoTarget,
        account: &VideoAccount,
        action: VoteAction,
    ) -> Result<(), RequestError> {
        match action {
            VoteAction::Like | VoteAction::Unlike => {
                self.post_video::<serde::de::IgnoredAny>(
                    "/x/web-interface/archive/like",
                    target,
                    account,
                    [
                        ("aid", target.aid.to_string()),
                        (
                            "like",
                            if matches!(action, VoteAction::Like) {
                                "1"
                            } else {
                                "2"
                            }
                            .into(),
                        ),
                    ],
                )?
                .checked()?;
            }
            VoteAction::Dislike | VoteAction::Undislike => {
                let access_key = account.access_key.ok_or_else(|| {
                    RequestError::Unavailable("点踩需要 App 登录凭据，请使用 App 扫码登录。".into())
                })?;
                self.web_dislike(
                    access_key,
                    target.aid,
                    matches!(action, VoteAction::Undislike),
                )?;
            }
        }
        Ok(())
    }

    pub fn coin_video(
        &self,
        target: &VideoTarget,
        account: &VideoAccount,
        amount: CoinAmount,
    ) -> Result<(), RequestError> {
        let amount = match amount {
            CoinAmount::One => "1",
            CoinAmount::Two => "2",
        };
        self.post_video::<serde::de::IgnoredAny>(
            "/x/web-interface/coin/add",
            target,
            account,
            [
                ("aid", target.aid.to_string()),
                ("multiply", amount.into()),
                ("select_like", "0".into()),
            ],
        )?
        .checked()?;
        Ok(())
    }

    pub fn triple_video(
        &self,
        target: &VideoTarget,
        account: &VideoAccount,
    ) -> Result<TripleOutcome, RequestError> {
        self.post_video(
            "/x/web-interface/archive/like/triple",
            target,
            account,
            [
                ("aid", target.aid.to_string()),
                ("eab_x", "2".into()),
                ("ramval", "0".into()),
                ("source", "web_normal".into()),
                ("ga", "1".into()),
                ("spmid", "333.788.0.0".into()),
                ("statistics", r#"{"appId":100,"platform":5}"#.into()),
            ],
        )?
        .into_data()
    }

    pub fn video_folders(
        &self,
        target: &VideoTarget,
        account: &VideoAccount,
    ) -> Result<Vec<Folder>, RequestError> {
        self.folders_for_video(account.mid, account.cookie, Some(target.aid))
    }

    pub fn set_video_folders(
        &self,
        target: &VideoTarget,
        account: &VideoAccount,
        add: &[NonZeroU64],
        remove: &[NonZeroU64],
    ) -> Result<(), RequestError> {
        self.set_favorite_resources(account, &[ResourceId::video(target.aid)], add, remove)
    }

    pub fn watch_video_later(
        &self,
        target: &VideoTarget,
        account: &VideoAccount,
    ) -> Result<(), RequestError> {
        self.watch_later(account.cookie, account.csrf()?, &VideoId::Av(target.aid))
    }

    fn post_video<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        target: &VideoTarget,
        account: &VideoAccount,
        fields: impl IntoIterator<Item = (&'static str, String)>,
    ) -> Result<Envelope<T>, RequestError> {
        let fields = fields.into_iter().chain([("csrf", account.csrf()?.into())]);
        let response = self
            .transport
            .post(format!("{API}{endpoint}"))
            .header(header::COOKIE, account.cookie)
            .header(header::ORIGIN, "https://www.bilibili.com")
            .header(header::REFERER, format!("{SITE}video/{}/", target.bvid))
            .header(header::ACCEPT, "application/json")
            .send_form(fields)
            .map_err(http_error)?;
        Envelope::read(response)
    }
}
