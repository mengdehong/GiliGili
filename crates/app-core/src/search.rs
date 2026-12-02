use crate::{RequestError, links::LinkTarget};
use http::HeaderValue;
use std::num::NonZeroU64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Category {
    #[default]
    All,
    Bangumi,
    Film,
    Live,
    User,
    Article,
}

impl Category {
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::Bangumi,
        Self::Film,
        Self::Live,
        Self::User,
        Self::Article,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            Self::All => "综合",
            Self::Bangumi => "番剧",
            Self::Film => "影视",
            Self::Live => "直播间",
            Self::User => "用户",
            Self::Article => "专栏",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentSort {
    Views,
    Published,
    Danmaku,
    Favorites,
    Comments,
    Likes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoDuration {
    UnderTenMinutes,
    TenToThirtyMinutes,
    ThirtyToSixtyMinutes,
    OverSixtyMinutes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoRegion {
    Animation,
    Bangumi,
    ChineseAnimation,
    Music,
    Dance,
    Games,
    Knowledge,
    Technology,
    Sports,
    Cars,
    Life,
    Food,
    Animals,
    Kichiku,
    Fashion,
    News,
    Entertainment,
    Film,
    Documentaries,
    Movies,
    Series,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArticleRegion {
    Animation,
    Games,
    Film,
    Life,
    Interests,
    LightNovels,
    Technology,
    Notes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserKind {
    Creator,
    Regular,
    Verified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserSort {
    MostFollowers,
    FewestFollowers,
    HighestLevel,
    LowestLevel,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filters {
    pub order: Option<ContentSort>,
    pub duration: Option<VideoDuration>,
    pub video_region: Option<VideoRegion>,
    pub published: Option<(u64, u64)>,
    pub user_kind: Option<UserKind>,
    pub user_sort: Option<UserSort>,
    pub article_region: Option<ArticleRegion>,
}

pub struct SearchItem {
    pub target: LinkTarget,
    pub title: String,
    pub subtitle: String,
    pub author: Option<String>,
    pub cover: Option<String>,
    pub uid: Option<NonZeroU64>,
}

pub struct SearchPage {
    pub items: Vec<SearchItem>,
    pub has_next: bool,
}

pub trait Search {
    fn search(
        &self,
        keyword: &str,
        category: Category,
        filters: Filters,
        page: u32,
        cookie: Option<&HeaderValue>,
    ) -> Result<SearchPage, RequestError>;

    fn search_suggestions(
        &self,
        keyword: &str,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<String>, RequestError>;

    fn search_hot(&self, cookie: Option<&HeaderValue>) -> Result<Vec<String>, RequestError>;

    fn search_discovery(&self, cookie: Option<&HeaderValue>) -> Result<Vec<String>, RequestError>;

    fn search_default(&self, cookie: Option<&HeaderValue>) -> Result<Option<String>, RequestError>;
}
