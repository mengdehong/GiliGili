mod trace;

use std::{
    collections::BTreeMap,
    num::NonZeroU64,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, de::DeserializeOwned};
use reqwest::{blocking::multipart::Form, header::{self, HeaderValue}};
use url::Url;

use crate::bilibili::network::Request;
use super::{
    Api, Envelope, LIVE_API, LIVE_SITE, RequestError,
    accounts::{Buvid, Session},
    http_error, image_url,
    live_events::LiveDanmaku,
};

pub use trace::{TraceHeartbeat, TraceSession};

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

    pub fn uid(&self) -> Option<NonZeroU64> {
        self.uid
    }

    pub fn emotes(&self, room: NonZeroU64) -> Result<Vec<LiveEmote>, RequestError> {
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

    pub fn send(
        &self,
        room: NonZeroU64,
        outgoing: OutgoingDanmaku<'_>,
    ) -> Result<(), RequestError> {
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
        let form = fields
            .iter()
            .fold(Form::new(), |form, (&name, value)| form.text(name, value.clone()));
        let response = self
            .post(room, LIVE_API, "/msg/send")
            .query_pairs(&query)
            .send_multipart(form)
            .map_err(http_error)?;
        Envelope::<serde_json::Value>::read(response)?
            .checked()
            .map(|_| ())
    }

    pub fn shields(&self, room: NonZeroU64) -> Result<Shields, RequestError> {
        #[derive(Deserialize)]
        struct Data {
            shield_info: Option<WireShields>,
        }

        #[derive(Default, Deserialize)]
        struct WireShields {
            keyword_list: Option<Vec<String>>,
            shield_user_list: Option<Vec<ShieldUser>>,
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
            users: rules.shield_user_list.unwrap_or_default(),
        })
    }

    pub fn edit_shield(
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
                    return self.post_form(room, "/liveact/shield_user", fields);
                }
                "/liveact/shield_user"
            }
        };
        self.post_form::<serde_json::Value>(room, endpoint, fields)?;
        Ok(None)
    }

    pub fn report(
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
            ("reason_id", (reason as u8).to_string()),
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

    pub fn medals(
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

    pub fn wear(&self, room: NonZeroU64, medal: Option<NonZeroU64>) -> Result<(), RequestError> {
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

    pub fn medal_display(&self, room: NonZeroU64) -> Result<MedalDisplay, RequestError> {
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
                .get(option.key())
                .map(|config| config.status == 1)
        };
        Ok(MedalDisplay {
            hide_profile: flag(MedalDisplayOption::HideProfile),
            only_wearing: flag(MedalDisplayOption::OnlyWearing),
        })
    }

    pub fn set_medal_display(
        &self,
        room: NonZeroU64,
        option: MedalDisplayOption,
        value: bool,
    ) -> Result<(), RequestError> {
        let mut fields = self.csrf_fields()?;
        fields.extend([
            ("key", option.key().into()),
            ("status", u8::from(value).to_string()),
        ]);
        self.post_form::<serde_json::Value>(room, "/xlive/web-ucenter/v1/labs/EditPlugs", fields)?;
        Ok(())
    }

    pub fn ranking(
        &self,
        room: NonZeroU64,
        anchor: NonZeroU64,
        period: RankPeriod,
    ) -> Result<Vec<RankEntry>, RequestError> {
        #[derive(Deserialize)]
        struct Data {
            item: Option<Vec<RankEntry>>,
        }

        let (kind, switch) = period.params();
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
        Ok(data.item.unwrap_or_default())
    }

    pub fn prepare_like(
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
        Ok(LiveLike {
            room,
            fields: self.signed(fields)?,
        })
    }

    pub fn like(&self, prepared: LiveLike) -> Result<(), RequestError> {
        self.post_form::<serde_json::Value>(
            prepared.room,
            "/xlive/app-ucenter/v1/like_info_v3/like/likeReportV3",
            prepared.fields,
        )?;
        Ok(())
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
        self.api.sign_wbi_query(
            params
                .into_iter()
                .chain([("web_location", WEB_LOCATION.into())]),
            self.cookie.as_ref(),
        )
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

#[derive(Clone)]
pub struct LiveEmote {
    pub label: String,
    pub image: Option<Url>,
    pub action: EmoteAction,
}

#[derive(Clone)]
pub enum EmoteAction {
    Insert,
    Send(String),
}

pub struct LiveLike {
    room: NonZeroU64,
    fields: Fields,
}

#[derive(Clone)]
pub struct ReplyTo {
    pub uid: NonZeroU64,
    pub id: Option<String>,
}

pub enum OutgoingDanmaku<'a> {
    Text {
        message: &'a str,
        reply: Option<&'a ReplyTo>,
    },
    Emote(&'a str),
}

pub struct Shields {
    pub keywords: Vec<String>,
    pub users: Vec<ShieldUser>,
}

#[derive(Clone, Deserialize)]
pub struct ShieldUser {
    pub uid: NonZeroU64,
    #[serde(default, rename = "uname")]
    pub name: String,
}

#[derive(Clone)]
pub enum ShieldEdit {
    AddKeyword(String),
    RemoveKeyword(String),
    AddUser(ShieldUser),
    RemoveUser(ShieldUser),
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ReportReason {
    Illegal = 1,
    Explicit = 2,
    Spam = 3,
    Harassment = 4,
    Political = 5,
    HarmfulToMinors = 6,
    Other = 0,
}

impl ReportReason {
    pub const ALL: [Self; 7] = [
        Self::Illegal,
        Self::Explicit,
        Self::Spam,
        Self::Harassment,
        Self::Political,
        Self::HarmfulToMinors,
        Self::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Illegal => "违法违规",
            Self::Explicit => "低俗色情",
            Self::Spam => "垃圾广告",
            Self::Harassment => "辱骂引战",
            Self::Political => "政治敏感",
            Self::HarmfulToMinors => "青少年不良信息",
            Self::Other => "其他",
        }
    }
}

pub struct MedalPage {
    pub items: Vec<FanMedal>,
    pub has_more: bool,
}

pub struct FanMedal {
    pub id: NonZeroU64,
    pub anchor: Option<NonZeroU64>,
    pub anchor_name: String,
    pub name: String,
    pub level: u32,
    pub wearing: bool,
}

pub struct MedalDisplay {
    pub hide_profile: Option<bool>,
    pub only_wearing: Option<bool>,
}

#[derive(Clone, Copy)]
pub enum MedalDisplayOption {
    HideProfile,
    OnlyWearing,
}

impl MedalDisplayOption {
    pub fn key(self) -> &'static str {
        match self {
            Self::HideProfile => "close_space_medal",
            Self::OnlyWearing => "only_show_wearing",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum RankPeriod {
    #[default]
    Online,
    Day,
    Week,
    Month,
}

impl RankPeriod {
    pub const ALL: [Self; 4] = [Self::Online, Self::Day, Self::Week, Self::Month];

    pub fn label(self) -> &'static str {
        match self {
            Self::Online => "在线榜",
            Self::Day => "日榜",
            Self::Week => "周榜",
            Self::Month => "月榜",
        }
    }

    fn params(self) -> (&'static str, &'static str) {
        match self {
            Self::Online => ("online_rank", "contribution_rank"),
            Self::Day => ("daily_rank", "today_rank"),
            Self::Week => ("weekly_rank", "current_week_rank"),
            Self::Month => ("monthly_rank", "current_month_rank"),
        }
    }
}

#[derive(Deserialize)]
pub struct RankEntry {
    pub uid: Option<NonZeroU64>,
    pub name: Option<String>,
    pub score: Option<u64>,
}
