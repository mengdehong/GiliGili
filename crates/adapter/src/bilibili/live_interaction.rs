use app_core::live_events::LiveDanmaku;
pub(super) use app_core::live_interaction::*;

mod trace;

use std::{
    collections::BTreeMap,
    num::NonZeroU64,
    time::{SystemTime, UNIX_EPOCH},
};

use reqwest::{
    blocking::multipart::Form,
    header::{self, HeaderValue},
};
use serde::{Deserialize, de::DeserializeOwned};

use super::{
    Api, Envelope, LIVE_API, LIVE_SITE, RequestError,
    accounts::{Buvid, Session},
    http_error, image_url,
};
use crate::bilibili::network::Request;
use trace::TraceState;

const WEB_LOCATION: &str = "444.8";
const MEDALS: &str = "/xlive/app-ucenter/v1/fansMedal";
type Fields = BTreeMap<&'static str, String>;

#[derive(Clone)]
pub struct LiveClient {
    api: Api,
    cookie: Option<HeaderValue>,
    uid: Option<NonZeroU64>,
    csrf: Option<String>,
}

impl LiveClient {
    pub fn new(api: Api, session: Option<&Session>, buvid: Option<&Buvid>) -> Self {
        Self {
            api,
            uid: session.map(|session| session.account().mid),
            cookie: session
                .map(|session| session.cookie_header(buvid))
                .or_else(|| {
                    buvid.and_then(|buvid| {
                        HeaderValue::from_str(&format!("buvid3={}", buvid.as_str())).ok()
                    })
                }),
            csrf: session.and_then(Session::csrf).map(str::to_owned),
        }
    }

    fn get<T: DeserializeOwned>(
        &self,
        room: NonZeroU64,
        endpoint: &str,
        query: impl IntoIterator<Item = (&'static str, String)>,
    ) -> Result<T, RequestError> {
        let query = query.into_iter().collect::<Vec<_>>();
        let refs = query
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect::<Vec<_>>();
        self.api.authenticated_get(
            LIVE_API,
            endpoint,
            &referer(room),
            &refs,
            self.cookie.as_ref(),
        )
    }

    fn post(&self, room: NonZeroU64, origin: &str, endpoint: &str) -> Request<'_> {
        let mut request = self
            .api
            .transport
            .post(format!("{origin}{endpoint}"))
            .header(header::REFERER, referer(room))
            .header(header::ORIGIN, LIVE_SITE)
            .header(header::ACCEPT, "application/json");
        if let Some(cookie) = &self.cookie {
            request = request.header(header::COOKIE, cookie);
        }
        request
    }

    fn post_form<T: DeserializeOwned>(
        &self,
        room: NonZeroU64,
        endpoint: &str,
        fields: Fields,
    ) -> Result<Option<T>, RequestError> {
        let response = self
            .post(room, LIVE_API, endpoint)
            .send_form(&fields)
            .map_err(http_error)?;
        Envelope::<T>::read(response)?.checked()
    }

    fn signed(
        &self,
        params: impl IntoIterator<Item = (&'static str, String)>,
    ) -> Result<Fields, RequestError> {
        self.api
            .sign_wbi_query(
                params
                    .into_iter()
                    .chain([("web_location", WEB_LOCATION.into())]),
                self.cookie.as_ref(),
            )
            .map_err(Into::into)
    }

    fn csrf(&self) -> Result<&str, RequestError> {
        if self.uid.is_none() {
            return Err(login_required());
        }
        self.csrf
            .as_deref()
            .filter(|csrf| !csrf.is_empty())
            .ok_or_else(|| RequestError::Unavailable("当前登录缺少 CSRF 凭据，请重新登录。".into()))
    }

    fn csrf_fields(&self) -> Result<Fields, RequestError> {
        let csrf = self.csrf()?;
        Ok([("csrf", csrf.into()), ("csrf_token", csrf.into())].into())
    }
}

fn referer(room: NonZeroU64) -> String {
    format!("{LIVE_SITE}/{room}")
}

fn login_required() -> RequestError {
    RequestError::Unavailable("请先登录对应的账号。".into())
}

fn unix_millis() -> Result<u128, RequestError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|time| time.as_millis())
        .map_err(|_| RequestError::Retryable("系统时间无效，无法签名请求。".into()))
}

fn medal_key(value: MedalDisplayOption) -> &'static str {
    match value {
        MedalDisplayOption::HideProfile => "close_space_medal",
        MedalDisplayOption::OnlyWearing => "only_show_wearing",
    }
}

fn rank_params(value: RankPeriod) -> (&'static str, &'static str) {
    match value {
        RankPeriod::Online => ("online_rank", "contribution_rank"),
        RankPeriod::Day => ("daily_rank", "today_rank"),
        RankPeriod::Week => ("weekly_rank", "current_week_rank"),
        RankPeriod::Month => ("monthly_rank", "current_month_rank"),
    }
}

impl LiveInteraction for LiveClient {
    fn uid(&self) -> Option<NonZeroU64> {
        self.uid
    }

    fn emotes(&self, room: NonZeroU64) -> Result<Vec<LiveEmote>, RequestError> {
        #[derive(Deserialize)]
        struct Packages {
            data: Option<Vec<Package>>,
        }

        #[derive(Deserialize)]
        struct Package {
            pkg_type: Option<u8>,
            emoticons: Option<Vec<WireEmote>>,
        }

        #[derive(Deserialize)]
        struct WireEmote {
            emoji: String,
            url: Option<String>,
            emoticon_unique: Option<String>,
        }

        let data: Packages = self.get(
            room,
            "/xlive/web-ucenter/v2/emoticon/GetEmoticons",
            [("platform", "pc".into()), ("room_id", room.to_string())],
        )?;
        Ok(data
            .data
            .into_iter()
            .flatten()
            .flat_map(|package| {
                let inline = package.pkg_type == Some(3);
                package
                    .emoticons
                    .into_iter()
                    .flatten()
                    .filter_map(move |emote| {
                        if emote.emoji.is_empty() {
                            return None;
                        }
                        let action = if inline {
                            EmoteAction::Insert
                        } else {
                            EmoteAction::Send(
                                emote.emoticon_unique.filter(|value| !value.is_empty())?,
                            )
                        };
                        Some(LiveEmote {
                            label: emote.emoji,
                            image: emote.url.as_deref().and_then(image_url),
                            action,
                        })
                    })
            })
            .collect())
    }

    fn send(&self, room: NonZeroU64, outgoing: OutgoingDanmaku<'_>) -> Result<(), RequestError> {
        let mut fields = self.csrf_fields()?;
        fields.extend([
            ("bubble", "0".into()),
            ("color", "16777215".into()),
            ("mode", "1".into()),
            ("fontsize", "25".into()),
            ("rnd", (unix_millis()? / 1000).to_string()),
            ("roomid", room.to_string()),
        ]);
        match outgoing {
            OutgoingDanmaku::Text { message, reply } => {
                fields.extend([
                    ("msg", message.into()),
                    ("room_type", "0".into()),
                    ("jumpfrom", "0".into()),
                    (
                        "reply_mid",
                        reply.map_or_else(|| "0".into(), |reply| reply.uid.to_string()),
                    ),
                    ("reply_attr", "0".into()),
                    (
                        "replay_dmid",
                        reply
                            .and_then(|reply| reply.id.as_deref())
                            .unwrap_or_default()
                            .into(),
                    ),
                    ("statistics", r#"{"appId":100,"platform":5}"#.into()),
                    ("reply_type", "0".into()),
                    ("reply_uname", String::new()),
                ]);
            }
            OutgoingDanmaku::Emote(unique) => {
                fields.extend([
                    ("msg", unique.into()),
                    ("dm_type", "1".into()),
                    ("emoticonOptions", "[object Object]".into()),
                ]);
            }
        }
        let query = self.signed([])?;
        let form = fields.iter().fold(Form::new(), |form, (&name, value)| {
            form.text(name, value.clone())
        });
        let response = self
            .post(room, LIVE_API, "/msg/send")
            .query_pairs(&query)
            .send_multipart(form)
            .map_err(http_error)?;
        Envelope::<serde_json::Value>::read(response)?
            .checked()
            .map(|_| ())
    }

    fn shields(&self, room: NonZeroU64) -> Result<Shields, RequestError> {
        #[derive(Deserialize)]
        struct Data {
            shield_info: Option<WireShields>,
        }

        #[derive(Default, Deserialize)]
        struct WireShields {
            keyword_list: Option<Vec<String>>,
            shield_user_list: Option<Vec<WireShieldUser>>,
        }

        let query = self.signed([
            ("room_id", room.to_string()),
            ("from", "0".into()),
            ("not_mock_enter_effect", "1".into()),
        ])?;
        let data: Data = self.get(room, "/xlive/web-room/v1/index/getInfoByUser", query)?;
        let rules = data.shield_info.unwrap_or_default();
        Ok(Shields {
            keywords: rules.keyword_list.unwrap_or_default(),
            users: rules
                .shield_user_list
                .unwrap_or_default()
                .into_iter()
                .map(Into::into)
                .collect(),
        })
    }

    fn edit_shield(
        &self,
        room: NonZeroU64,
        edit: &ShieldEdit,
    ) -> Result<Option<ShieldUser>, RequestError> {
        let mut fields = self.csrf_fields()?;
        let endpoint = match edit {
            ShieldEdit::AddKeyword(keyword) | ShieldEdit::RemoveKeyword(keyword) => {
                fields.insert("keyword", keyword.clone());
                match edit {
                    ShieldEdit::AddKeyword(_) => "/xlive/web-ucenter/v1/banned/AddShieldKeyword",
                    _ => "/xlive/web-ucenter/v1/banned/DelShieldKeyword",
                }
            }
            ShieldEdit::AddUser(user) | ShieldEdit::RemoveUser(user) => {
                let add = matches!(edit, ShieldEdit::AddUser(_));
                fields.extend([
                    ("uid", user.uid.to_string()),
                    ("roomid", room.to_string()),
                    ("type", u8::from(add).to_string()),
                ]);
                if add {
                    return self
                        .post_form::<WireShieldUser>(room, "/liveact/shield_user", fields)
                        .map(|user| user.map(Into::into));
                }
                "/liveact/shield_user"
            }
        };
        self.post_form::<serde_json::Value>(room, endpoint, fields)?;
        Ok(None)
    }

    fn report(
        &self,
        room: NonZeroU64,
        message: &LiveDanmaku,
        reason: ReportReason,
    ) -> Result<(), RequestError> {
        let (Some(sender), Some(report)) = (message.sender.as_ref(), message.report.as_ref())
        else {
            return Err(RequestError::Unavailable("这条弹幕缺少举报凭据。".into()));
        };
        let mut fields = self.csrf_fields()?;
        fields.extend([
            ("id", "0".into()),
            ("roomid", room.to_string()),
            ("tuid", sender.uid.to_string()),
            ("msg", message.text.clone()),
            ("reason", reason.label().into()),
            ("reason_id", report_code(reason).into()),
            ("ts", report.timestamp.to_string()),
            ("sign", report.signature.clone()),
            ("token", String::new()),
            ("dm_type", report.kind.to_string()),
            ("id_str", report.id.clone()),
            ("visit_id", String::new()),
        ]);
        self.post_form::<serde_json::Value>(room, "/xlive/web-ucenter/v1/dMReport/Report", fields)?;
        Ok(())
    }

    fn medals(
        &self,
        room: NonZeroU64,
        anchor: Option<NonZeroU64>,
        page: u32,
    ) -> Result<MedalPage, RequestError> {
        #[derive(Deserialize)]
        struct Data {
            special_list: Option<Vec<WireMedal>>,
            list: Option<Vec<WireMedal>>,
            page_info: Option<PageInfo>,
        }

        #[derive(Deserialize)]
        struct PageInfo {
            #[serde(default)]
            has_more: bool,
        }

        #[derive(Deserialize)]
        struct WireMedal {
            medal: Wearing,
            anchor_info: Anchor,
            uinfo_medal: MedalInfo,
        }

        #[derive(Deserialize)]
        struct Wearing {
            #[serde(default)]
            wearing_status: u8,
        }

        #[derive(Deserialize)]
        struct Anchor {
            #[serde(default)]
            nick_name: String,
        }

        #[derive(Deserialize)]
        struct MedalInfo {
            id: NonZeroU64,
            ruid: Option<NonZeroU64>,
            name: String,
            level: u32,
        }

        let mut query = vec![
            ("page", page.to_string()),
            ("page_size", "20".into()),
            ("room_id", room.to_string()),
        ];
        if let Some(anchor) = anchor {
            query.push(("target_id", anchor.to_string()));
        }
        let data: Data = self.get(room, &format!("{MEDALS}/panel"), query)?;
        let mut items = Vec::new();
        for item in data
            .special_list
            .into_iter()
            .flatten()
            .chain(data.list.into_iter().flatten())
        {
            if !items
                .iter()
                .any(|medal: &FanMedal| medal.id == item.uinfo_medal.id)
            {
                items.push(FanMedal {
                    id: item.uinfo_medal.id,
                    anchor: item.uinfo_medal.ruid,
                    anchor_name: item.anchor_info.nick_name,
                    name: item.uinfo_medal.name,
                    level: item.uinfo_medal.level,
                    wearing: item.medal.wearing_status == 1,
                });
            }
        }
        Ok(MedalPage {
            items,
            has_more: data.page_info.is_some_and(|page| page.has_more),
        })
    }

    fn wear(&self, room: NonZeroU64, medal: Option<NonZeroU64>) -> Result<(), RequestError> {
        let mut fields = self.csrf_fields()?;
        fields.extend([("target_id", "0".into()), ("room_id", "0".into())]);
        let action = if let Some(id) = medal {
            fields.insert("medal_id", id.to_string());
            "wear"
        } else {
            "take_off"
        };
        self.post_form::<serde_json::Value>(room, &format!("{MEDALS}/{action}"), fields)?;
        Ok(())
    }

    fn medal_display(&self, room: NonZeroU64) -> Result<MedalDisplay, RequestError> {
        #[derive(Deserialize)]
        struct Data {
            configs: BTreeMap<String, Config>,
        }

        #[derive(Deserialize)]
        struct Config {
            status: u8,
        }

        let data: Data = self.get(room, "/xlive/web-ucenter/v1/labs/ConfigPlugs", [])?;
        let flag = |option: MedalDisplayOption| {
            data.configs
                .get(medal_key(option))
                .map(|config| config.status == 1)
        };
        Ok(MedalDisplay {
            hide_profile: flag(MedalDisplayOption::HideProfile),
            only_wearing: flag(MedalDisplayOption::OnlyWearing),
        })
    }

    fn set_medal_display(
        &self,
        room: NonZeroU64,
        option: MedalDisplayOption,
        value: bool,
    ) -> Result<(), RequestError> {
        let mut fields = self.csrf_fields()?;
        fields.extend([
            ("key", medal_key(option).into()),
            ("status", u8::from(value).to_string()),
        ]);
        self.post_form::<serde_json::Value>(room, "/xlive/web-ucenter/v1/labs/EditPlugs", fields)?;
        Ok(())
    }

    fn ranking(
        &self,
        room: NonZeroU64,
        anchor: NonZeroU64,
        period: RankPeriod,
    ) -> Result<Vec<RankEntry>, RequestError> {
        #[derive(Deserialize)]
        struct Data {
            item: Option<Vec<WireRankEntry>>,
        }

        let (kind, switch) = rank_params(period);
        let query = self.signed([
            ("ruid", anchor.to_string()),
            ("room_id", room.to_string()),
            ("page", "1".into()),
            ("page_size", "100".into()),
            ("type", kind.into()),
            ("switch", switch.into()),
            ("platform", "web".into()),
        ])?;
        let data: Data = self.get(
            room,
            "/xlive/general-interface/v1/rank/queryContributionRank",
            query,
        )?;
        Ok(data
            .item
            .unwrap_or_default()
            .into_iter()
            .map(Into::into)
            .collect())
    }

    fn prepare_like(
        &self,
        room: NonZeroU64,
        anchor: Option<NonZeroU64>,
        count: u32,
    ) -> Result<LiveLike, RequestError> {
        let Some(uid) = self.uid else {
            return Err(login_required());
        };
        let mut fields = vec![
            ("click_time", count.to_string()),
            ("room_id", room.to_string()),
            ("uid", uid.to_string()),
            ("csrf", self.csrf()?.into()),
        ];
        if let Some(anchor) = anchor {
            fields.push(("anchor_id", anchor.to_string()));
        }
        let fields = self.signed(fields)?;
        let client = self.clone();
        Ok(Box::new(move || {
            client.post_form::<serde_json::Value>(
                room,
                "/xlive/app-ucenter/v1/like_info_v3/like/likeReportV3",
                fields,
            )?;
            Ok(())
        }))
    }

    fn begin_trace(
        &self,
        room: NonZeroU64,
        anchor: NonZeroU64,
        area: app_core::streams::LiveArea,
    ) -> Result<Box<dyn TraceSession>, RequestError> {
        Self::begin_trace(self.clone(), room, anchor, area)
            .map(|trace| Box::new(TraceState::new(trace)) as Box<dyn TraceSession>)
    }
}

#[derive(Clone, Deserialize)]
struct WireShieldUser {
    uid: NonZeroU64,
    #[serde(default, rename = "uname")]
    name: String,
}
impl From<WireShieldUser> for ShieldUser {
    fn from(value: WireShieldUser) -> Self {
        Self {
            uid: value.uid,
            name: value.name,
        }
    }
}

#[derive(Deserialize)]
struct WireRankEntry {
    uid: Option<NonZeroU64>,
    name: Option<String>,
    score: Option<u64>,
}
impl From<WireRankEntry> for RankEntry {
    fn from(value: WireRankEntry) -> Self {
        Self {
            uid: value.uid,
            name: value.name,
            score: value.score,
        }
    }
}

fn report_code(reason: ReportReason) -> &'static str {
    match reason {
        ReportReason::Illegal => "1",
        ReportReason::Explicit => "2",
        ReportReason::Spam => "3",
        ReportReason::Harassment => "4",
        ReportReason::Political => "5",
        ReportReason::HarmfulToMinors => "6",
        ReportReason::Other => "0",
    }
}
