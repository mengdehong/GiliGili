use crate::{RequestError, live_events::LiveDanmaku, streams::LiveArea};
use std::{num::NonZeroU64, sync::Arc, time::Duration};
use url::Url;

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

#[derive(Clone)]
pub struct ShieldUser {
    pub uid: NonZeroU64,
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
pub enum ReportReason {
    Illegal,
    Explicit,
    Spam,
    Harassment,
    Political,
    HarmfulToMinors,
    Other,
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
}

pub struct RankEntry {
    pub uid: Option<NonZeroU64>,
    pub name: Option<String>,
    pub score: Option<u64>,
}

pub type LiveClient = Arc<dyn LiveInteraction>;

pub trait LiveInteraction: Send + Sync {
    fn uid(&self) -> Option<NonZeroU64>;
    fn emotes(&self, room: NonZeroU64) -> Result<Vec<LiveEmote>, RequestError>;
    fn send(&self, room: NonZeroU64, outgoing: OutgoingDanmaku<'_>) -> Result<(), RequestError>;
    fn shields(&self, room: NonZeroU64) -> Result<Shields, RequestError>;
    fn edit_shield(
        &self,
        room: NonZeroU64,
        edit: &ShieldEdit,
    ) -> Result<Option<ShieldUser>, RequestError>;
    fn report(
        &self,
        room: NonZeroU64,
        message: &LiveDanmaku,
        reason: ReportReason,
    ) -> Result<(), RequestError>;
    fn medals(
        &self,
        room: NonZeroU64,
        anchor: Option<NonZeroU64>,
        page: u32,
    ) -> Result<MedalPage, RequestError>;
    fn wear(&self, room: NonZeroU64, medal: Option<NonZeroU64>) -> Result<(), RequestError>;
    fn medal_display(&self, room: NonZeroU64) -> Result<MedalDisplay, RequestError>;
    fn set_medal_display(
        &self,
        room: NonZeroU64,
        option: MedalDisplayOption,
        value: bool,
    ) -> Result<(), RequestError>;
    fn ranking(
        &self,
        room: NonZeroU64,
        anchor: NonZeroU64,
        period: RankPeriod,
    ) -> Result<Vec<RankEntry>, RequestError>;
    fn prepare_like(
        &self,
        room: NonZeroU64,
        anchor: Option<NonZeroU64>,
        count: u32,
    ) -> Result<LiveLike, RequestError>;
    fn begin_trace(
        &self,
        room: NonZeroU64,
        anchor: NonZeroU64,
        area: LiveArea,
    ) -> Result<Box<dyn TraceSession>, RequestError>;
}

pub type LiveLike = Box<dyn FnOnce() -> Result<(), RequestError> + Send>;
pub type PendingTrace =
    Box<dyn FnOnce() -> Result<(Box<dyn TraceSession>, Duration), RequestError> + Send>;

pub trait TraceSession: Send {
    fn prepare(self: Box<Self>) -> Result<PendingTrace, RequestError>;
}
