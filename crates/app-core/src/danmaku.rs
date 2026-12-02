pub mod mask;

use std::{
    num::{NonZeroU32, NonZeroU64},
    sync::Arc,
    time::Duration,
};

use http::HeaderValue;

use crate::{
    RequestError,
    accounts::{Buvid, Session},
    links::Bvid,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Index {
    pub segments: u64,
    pub closed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub closed: bool,
    pub comments: Vec<Danmaku>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Danmaku {
    pub id: NonZeroU64,
    pub position: Duration,
    pub mode: Mode,
    pub font_size: Option<NonZeroU32>,
    pub color: u32,
    pub colorful: bool,
    pub likes: u64,
    pub user_hash: Option<UserHash>,
    pub text: String,
    pub advanced: Option<Arc<Advanced>>,
    pub weight: i32,
}

impl Danmaku {
    pub fn display_text(&self) -> &str {
        self.advanced
            .as_deref()
            .map_or(&self.text, |motion| &motion.text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UserHash(u32);

impl UserHash {
    pub const fn new(code: u32) -> Self {
        Self(code)
    }

    pub fn from_uid(uid: NonZeroU64) -> Self {
        Self(crc32fast::hash(uid.to_string().as_bytes()))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Advanced {
    pub text: String,
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub alpha: (f32, f32),
    pub duration: f64,
    pub travel: f64,
    pub delay: f64,
    pub ease_in: bool,
    pub outline: bool,
    pub rotation: f32,
    pub horizontal_scale: f32,
}

impl Advanced {
    pub fn sample(&self, elapsed: f64) -> ([f32; 2], f32) {
        let fraction = if elapsed <= self.delay {
            0.
        } else if self.travel == 0. {
            1.
        } else {
            ((elapsed - self.delay) / self.travel).clamp(0., 1.) as f32
        };
        let fraction = if self.ease_in {
            fraction.powi(3)
        } else {
            fraction
        };
        let offset = std::array::from_fn(|axis| {
            self.from[axis] + (self.to[axis] - self.from[axis]) * fraction
        });
        let fade = (elapsed / self.duration).clamp(0., 1.) as f32;
        let opacity = self.alpha.0 + (self.alpha.1 - self.alpha.0) * fade;
        (offset, opacity)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Scroll,
    Bottom,
    Top,
    Reverse,
    Advanced,
    Other(i32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendMode {
    Scroll,
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendSize {
    Small,
    Standard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendColor {
    Rgb(u32),
    Vip,
}

#[derive(Debug, Clone)]
pub struct Draft {
    pub position: Duration,
    pub text: String,
    pub mode: SendMode,
    pub size: SendSize,
    pub color: SendColor,
}

pub enum Action {
    Like(bool),
    Report { reason: i32, detail: String },
    Recall,
}

#[derive(PartialEq, Eq)]
pub enum ActionResult {
    Applied,
    AlreadyApplied,
}

pub fn segment_index(position: Duration) -> u64 {
    position.as_secs() / (6 * 60) + 1
}

pub trait DanmakuService {
    fn danmaku_index(
        &self,
        bvid: &Bvid,
        aid: NonZeroU64,
        cid: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Index, RequestError>;

    fn danmaku_segment(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        index: u64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Option<Segment>, RequestError>;

    fn send_danmaku(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        draft: &Draft,
        session: &Session,
        buvid: Option<&Buvid>,
    ) -> Result<NonZeroU64, RequestError>;

    fn danmaku_action(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        id: NonZeroU64,
        action: Action,
        session: &Session,
        buvid: Option<&Buvid>,
    ) -> Result<ActionResult, RequestError>;

    fn danmaku_vip(&self, session: &Session, buvid: Option<&Buvid>) -> Result<bool, RequestError>;

    fn danmaku_mask(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Option<mask::Track>, RequestError>;

    fn decode_danmaku_segment(&self, bytes: &[u8]) -> Result<Segment, RequestError>;
}
