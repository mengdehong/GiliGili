use std::{num::NonZeroU64, time::SystemTime};

use async_channel::Receiver;
use http::HeaderValue;
use url::Url;

use crate::RequestError;

pub type Events = Result<LiveEvent, RequestError>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveEvent {
    Danmaku(LiveDanmaku),
    SuperChat(SuperChat),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveDanmaku {
    pub text: String,
    pub sender: Option<DanmakuSender>,
    pub medal: Option<DanmakuMedal>,
    pub image: Option<Url>,
    pub emotes: Vec<(String, Url)>,
    pub id: Option<String>,
    pub reply_to: Option<DanmakuSender>,
    pub report: Option<DanmakuReport>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DanmakuSender {
    pub uid: NonZeroU64,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DanmakuMedal {
    pub name: String,
    pub level: u64,
    pub lit: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DanmakuReport {
    pub id: String,
    pub signature: String,
    pub timestamp: u64,
    pub kind: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuperChat {
    pub id: NonZeroU64,
    pub author: String,
    pub message: String,
    pub price: u32,
    pub expires_at: SystemTime,
}

pub trait LiveEvents {
    fn live_events(
        &self,
        room: NonZeroU64,
        user: Option<NonZeroU64>,
        cookie: Option<HeaderValue>,
    ) -> Receiver<Events>;
}
