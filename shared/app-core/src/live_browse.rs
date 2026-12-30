use crate::RequestError;
use http::HeaderValue;
use crate::accounts::{Session, Buvid};
use std::num::{NonZeroU32, NonZeroU64};

#[derive(serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct LiveArea {
    pub id: NonZeroU32,
    pub name: String,
    pub children: Vec<LiveSubarea>,
}

#[derive(serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct LiveSubarea {
    pub id: NonZeroU32,
    pub name: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct LiveRoomPage {
    pub rooms: Vec<LiveRoomCard>,
    pub has_next: bool,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct LiveRoomCard {
    pub room: NonZeroU64,
    pub title: String,
    pub streamer_id: Option<NonZeroU64>,
    pub streamer: Option<String>,
    pub area: Option<String>,
    pub cover: Option<String>,
    pub first_frame: Option<String>,
    pub live: bool,
    pub online: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveSort {
    Popular,
    Newest,
}

pub fn followed_rooms(mut load: impl FnMut(NonZeroU32) -> Option<LiveRoomPage>) -> Vec<LiveRoomCard> {
    let mut rooms = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut page = NonZeroU32::MIN;
    while let Some(batch) = load(page) {
        let before = rooms.len();
        rooms.extend(
            batch
                .rooms
                .into_iter()
                .filter(|card| card.live && card.streamer_id.is_some_and(|uid| seen.insert(uid))),
        );
        if !batch.has_next || rooms.len() == before {
            break;
        }
        let Some(next) = page.checked_add(1) else { break };
        page = next;
    }
    rooms
}

pub trait LiveDirectory {
    fn live_hot(
        &self,
        page: NonZeroU32,
        session: Option<&Session>,
        buvid: Option<&Buvid>,
    ) -> Result<LiveRoomPage, RequestError>;

    fn live_following(
        &self,
        page: NonZeroU32,
        cookie: &HeaderValue,
    ) -> Result<LiveRoomPage, RequestError>;

    fn live_areas(&self, cookie: Option<&HeaderValue>) -> Result<Vec<LiveArea>, RequestError>;

    fn live_area_rooms(
        &self,
        parent: NonZeroU32,
        child: Option<NonZeroU32>,
        page: NonZeroU32,
        cookie: Option<&HeaderValue>,
    ) -> Result<LiveRoomPage, RequestError> {
        self.live_area_sorted(parent, child, LiveSort::Popular, page, cookie)
    }

    fn live_area_sorted(
        &self,
        parent: NonZeroU32,
        child: Option<NonZeroU32>,
        sort: LiveSort,
        page: NonZeroU32,
        cookie: Option<&HeaderValue>,
    ) -> Result<LiveRoomPage, RequestError>;
}
