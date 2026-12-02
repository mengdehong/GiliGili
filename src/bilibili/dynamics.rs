mod reactions;
pub(super) mod read;
mod write;

pub use write::*;

use std::num::NonZeroU64;

use url::Url;

use super::comments::{Picture, Subject};

pub const REFERER: &str = "https://t.bilibili.com/";
pub(crate) const FEATURES: &str = "itemOpusStyle,listOnlyfans,opusBigCover,onlyfansVote,decorationCard,onlyfansAssetsV2,forwardListHidden,ugcDelete,onlyfansQaCard,commentsNewVersion,avatarAutoTheme,sunflowerStyle,cardsEnhance,eva3CardOpus,eva3CardVideo,eva3CardComment,eva3CardVote,eva3CardUser";

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct DynamicId(pub NonZeroU64);

impl DynamicId {
    pub fn url(self) -> Url {
        Url::parse(&format!("https://www.bilibili.com/opus/{}", self.0))
            .expect("valid numeric dynamic ID")
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Person {
    pub id: NonZeroU64,
    pub name: String,
    pub avatar: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Topic {
    pub id: NonZeroU64,
    pub name: String,
}

impl Topic {
    pub fn url(&self) -> Url {
        Url::parse(&format!(
            "https://www.bilibili.com/v/topic/detail?topic_id={}",
            self.id
        ))
        .expect("valid numeric topic ID")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source {
    All,
    Video,
    Pgc,
    Followed(NonZeroU64),
    User(NonZeroU64),
    Topic { id: NonZeroU64, sort: Option<i32> },
    FoldedTopic { id: NonZeroU64, sort: Option<i32> },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Segment {
    Text(String),
    Emoji { token: String, url: Option<String> },
    Mention(Person),
    Topic(Topic),
    Link { label: String, url: Url },
}

impl Segment {
    pub fn text(&self) -> &str {
        match self {
            Self::Text(text) | Self::Emoji { token: text, .. } | Self::Link { label: text, .. } => {
                text
            }
            Self::Mention(person) => &person.name,
            Self::Topic(topic) => &topic.name,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Post {
    pub id: DynamicId,
    pub author: Option<Person>,
    pub published: String,
    pub title: String,
    pub body: Vec<Segment>,
    pub caption: Option<String>,
    pub commercial: bool,
    pub pictures: Vec<Picture>,
    pub topic: Option<Topic>,
    pub original: Option<Box<Post>>,
    pub media: Option<Media>,
    pub stats: Stats,
    pub pinned: bool,
    pub private: bool,
    pub vote: Option<NonZeroU64>,
    pub vote_title: Option<String>,
    pub reservation: Option<NonZeroU64>,
    pub comment_subject: Option<Subject>,
    pub folded: Option<String>,
    pub folded_ids: Vec<DynamicId>,
    pub full_text_in_opus: bool,
    pub comments_closed: bool,
    pub comments_selected: bool,
}

#[derive(Clone, Debug)]
pub struct Media {
    pub owner: Option<Person>,
    pub label: String,
    pub url: Option<Url>,
    pub cover: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Stats {
    pub likes: u64,
    pub liked: bool,
    pub comments: u64,
    pub forwards: u64,
}

#[derive(Clone, Debug)]
pub enum FeedItem {
    Post(Box<Post>),
    Folded(String),
}

#[derive(Clone, Debug)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next: Option<String>,
}

#[derive(Clone, Debug)]
pub struct FeedPage {
    pub items: Vec<FeedItem>,
    pub next: Option<String>,
    pub sorts: Vec<TopicSort>,
    pub default_sort: Option<i32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TopicSort {
    pub id: i32,
    pub label: String,
}

#[derive(Clone, Debug)]
pub struct TopicDetail {
    pub topic: Topic,
    pub description: String,
    pub likes: u64,
    pub liked: bool,
    pub favorite: bool,
}

#[derive(Clone, Debug)]
pub struct Reaction {
    pub person: Person,
    pub action: String,
    pub post: Option<DynamicId>,
    pub text: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Vote {
    pub title: String,
    pub options: Vec<VoteChoice>,
    pub max_choices: usize,
    pub ends_at: Option<i64>,
    pub selected: Vec<NonZeroU64>,
}

#[derive(Clone, Debug)]
pub struct VoteChoice {
    pub id: NonZeroU64,
    pub text: String,
    pub image: Option<String>,
    pub count: Option<u64>,
}
