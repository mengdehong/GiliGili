use crate::{
    RequestError,
    dynamics::AlbumId,
    links::{is_main_host, number as path_id, page_path},
};
use http::HeaderValue;
use std::{
    collections::BTreeMap,
    num::{NonZeroU32, NonZeroU64},
    path::Path,
};
use url::Url;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Subject {
    pub kind: SubjectKind,
    pub oid: NonZeroU64,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SubjectKind {
    Video,
    Album,
    Article,
    Other(u32),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Sort {
    #[default]
    Hot,
    New,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Vote {
    #[default]
    None,
    Like,
    Dislike,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pin {
    Owner,
    Platform,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Comment {
    pub id: NonZeroU64,
    pub root: Option<NonZeroU64>,
    pub parent: Option<NonZeroU64>,
    pub author: Author,
    pub message: String,
    pub posted_at: u64,
    pub likes: u64,
    pub vote: Vote,
    pub reply_count: u64,
    pub pictures: Vec<Picture>,
    pub emotes: BTreeMap<String, Emote>,
    pub mentions: BTreeMap<String, NonZeroU64>,
    pub links: BTreeMap<String, String>,
    pub folded: bool,
    pub pin: Option<Pin>,
    pub author_liked: bool,
    pub commercial: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Author {
    pub id: Option<NonZeroU64>,
    pub name: String,
    pub avatar: Option<String>,
    pub level: Option<u32>,
    pub vip: bool,
    pub verified: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Picture {
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub motion: Option<Url>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Emote {
    pub token: String,
    pub url: String,
    pub label: String,
    pub size: EmoteSize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EmoteSize {
    Small,
    Large,
}

#[derive(Clone, Debug)]
pub struct Page {
    pub items: Vec<Comment>,
    pub next: Option<String>,
    pub total: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct Replies {
    pub root: Comment,
    pub items: Vec<Comment>,
    pub next: Option<NonZeroU32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source {
    Episode(NonZeroU64),
    Season(NonZeroU64),
    Media(NonZeroU64),
    Dynamic(NonZeroU64),
    Article(NonZeroU64),
}

impl Source {
    pub fn from_url(url: &Url) -> Option<Self> {
        let host = url.host_str()?;
        let path = url.path().trim_matches('/');
        if host == "t.bilibili.com" {
            return path_id(path)
                .filter(|_| AlbumId::from_url(url).is_none())
                .map(Self::Dynamic);
        }
        if !is_main_host(host) {
            return None;
        }
        let (kind, id) = page_path(path).rsplit_once('/')?;
        match kind {
            "opus" | "dynamic" => path_id(id).map(Self::Dynamic),
            "read" => path_id(id.strip_prefix("cv")?).map(Self::Article),
            "bangumi/media" => path_id(id.strip_prefix("md")?).map(Self::Media),
            "bangumi/play" => {
                if let Some(id) = id.strip_prefix("ep") {
                    path_id(id).map(Self::Episode)
                } else {
                    path_id(id.strip_prefix("ss")?).map(Self::Season)
                }
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Content {
    pub subject: Subject,
    pub title: String,
    pub owner: Option<NonZeroU64>,
    pub description: String,
    pub episodes: Vec<(NonZeroU64, String)>,
    pub emotes: BTreeMap<String, Emote>,
}

#[derive(Clone)]
pub struct CommentAccount {
    pub cookie: HeaderValue,
    pub csrf: String,
}

#[derive(Clone, Debug, Default)]
pub struct NewComment {
    pub message: String,
    pub reply_to: Option<(NonZeroU64, NonZeroU64)>,
    pub pictures: Vec<Picture>,
    pub mentions: BTreeMap<String, NonZeroU64>,
}

#[derive(Clone, Debug)]
pub enum Action {
    Vote { previous: Vote, next: Vote },
    Delete,
    Pin(bool),
    Report { reason: u32, detail: String },
}

pub trait Comments {
    fn comment_content(
        &self,
        source: Source,
        cookie: Option<&HeaderValue>,
    ) -> Result<Content, RequestError>;

    fn comments(
        &self,
        subject: Subject,
        sort: Sort,
        offset: Option<&str>,
        cookie: Option<&HeaderValue>,
    ) -> Result<Page, RequestError>;

    fn comment_at(
        &self,
        subject: Subject,
        id: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Comment, RequestError>;

    fn replies(
        &self,
        subject: Subject,
        root: NonZeroU64,
        page: NonZeroU32,
        cookie: Option<&HeaderValue>,
    ) -> Result<Replies, RequestError>;

    fn comment_emotes(&self, cookie: Option<&HeaderValue>) -> Result<Vec<Emote>, RequestError>;

    fn post_comment(
        &self,
        subject: Subject,
        draft: NewComment,
        account: &CommentAccount,
    ) -> Result<Option<Comment>, RequestError>;

    fn upload_comment_picture(
        &self,
        path: &Path,
        account: &CommentAccount,
    ) -> Result<Picture, RequestError>;

    fn comment_action(
        &self,
        subject: Subject,
        id: NonZeroU64,
        action: Action,
        account: &CommentAccount,
    ) -> Result<(), RequestError>;
}
