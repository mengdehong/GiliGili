use std::num::NonZeroU64;

use chrono::{DateTime, Local};
use serde::Deserialize;
use url::Url;

use super::{
    APP_PARAMS, CollectionId, ContentItem, ContentKind, LinkTarget, RequestError, SpaceClient,
    entries::{
        ArticleCollectionEntry, ArticleEntry, AudioEntry, CourseEntry, FavoriteEntry, Number,
        VideoCollectionEntry, VideoEntry, article_collection, comic, favorite, image, season,
        video,
    },
};

#[derive(Clone)]
pub struct Profile {
    pub uid: NonZeroU64,
    pub name: String,
    pub avatar: Option<String>,
    pub banner: Option<String>,
    pub description: String,
    pub level: Option<u8>,
    pub following: Option<u64>,
    pub followers: Option<u64>,
    pub tabs: Vec<Tab>,
    pub default_tab: Option<SpaceTab>,
    pub previews: Vec<(ContentKind, Vec<ContentItem>)>,
    pub live: Option<Live>,
    pub reservations: Vec<Reservation>,
    pub medals_visible: bool,
}

#[derive(Clone)]
pub struct Tab {
    pub kind: SpaceTab,
    pub sections: Vec<ContentKind>,
    pub collections: Vec<(String, CollectionId)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpaceTab {
    Home,
    Dynamics,
    Uploads,
    Favorites,
    Bangumi,
    Courses,
}

impl SpaceTab {
    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "主页",
            Self::Dynamics => "动态",
            Self::Uploads => "投稿",
            Self::Favorites => "收藏",
            Self::Bangumi => "番剧",
            Self::Courses => "课堂",
        }
    }

    fn from_param(param: &str) -> Option<Self> {
        Some(match param {
            "home" => Self::Home,
            "dynamic" => Self::Dynamics,
            "video" | "contribute" => Self::Uploads,
            "favorite" => Self::Favorites,
            "bangumi" => Self::Bangumi,
            "cheese" => Self::Courses,
            _ => return None,
        })
    }
}

#[derive(Clone)]
pub struct Live {
    pub room: NonZeroU64,
    pub title: String,
    pub online: bool,
}

#[derive(Clone)]
pub struct Reservation {
    pub title: String,
    pub time: Option<String>,
    pub url: Option<Url>,
}

#[derive(Clone)]
pub struct Medal {
    pub name: String,
    pub level: u32,
    pub user: Option<NonZeroU64>,
}

impl SpaceClient {
    pub fn profile(&self, uid: NonZeroU64) -> Result<Profile, RequestError> {
        let mid = uid.to_string();
        let mut query = Vec::from(APP_PARAMS);
        query.push(("vmid", &mid));
        let data: ProfileData = self.get_app("https://app.bilibili.com/x/v2/space", &query)?;
        Ok(data.into_profile(uid))
    }

    pub fn medals(&self, uid: NonZeroU64) -> Result<Vec<Medal>, RequestError> {
        self.auth()?;
        let data: MedalWall = self.get_for(
            "https://api.live.bilibili.com/xlive/web-ucenter/user/MedalWall",
            "https://live.bilibili.com/",
            &[("target_id", &uid.to_string())],
        )?;
        Ok(data
            .list
            .unwrap_or_default()
            .into_iter()
            .filter_map(Medal::from_entry)
            .collect())
    }
}

#[derive(Deserialize)]
struct ProfileData {
    card: Card,
    images: Option<HeaderImages>,
    tab2: Option<Vec<NativeTab>>,
    default_tab: Option<String>,
    live: Option<LiveInfo>,
    reservation_card_list: Option<Vec<ReservationInfo>>,
    medal: Option<u32>,
    archive: Option<PreviewList<VideoEntry>>,
    favourite2: Option<PreviewList<FavoriteEntry>>,
    coin_archive: Option<PreviewList<VideoEntry>>,
    like_archive: Option<PreviewList<VideoEntry>>,
    article: Option<ArticleSection>,
    audios: Option<PreviewList<AudioEntry>>,
    season: Option<PreviewList<VideoEntry>>,
    cheese: Option<PreviewList<CourseEntry>>,
    comic: Option<PreviewList<VideoEntry>>,
    ugc_season: Option<PreviewList<VideoCollectionEntry>>,
    series: Option<PreviewList<VideoCollectionEntry>>,
}

impl ProfileData {
    fn into_profile(self, uid: NonZeroU64) -> Profile {
        let mut previews = Vec::new();
        push_preview(&mut previews, ContentKind::Videos, self.archive, video);
        push_preview(
            &mut previews,
            ContentKind::Favorites,
            self.favourite2,
            favorite,
        );
        push_preview(
            &mut previews,
            ContentKind::RecentCoins,
            self.coin_archive,
            video,
        );
        push_preview(
            &mut previews,
            ContentKind::RecentLikes,
            self.like_archive,
            video,
        );
        let (articles, article_lists) = self
            .article
            .map_or((None, None), |section| (section.item, section.lists));
        push_items(
            &mut previews,
            ContentKind::Articles,
            articles
                .unwrap_or_default()
                .into_iter()
                .map(ArticleEntry::into_item)
                .collect(),
        );
        let has_article_collections = article_lists
            .as_ref()
            .is_some_and(|lists| !lists.is_empty());
        push_items(
            &mut previews,
            ContentKind::ArticleCollections,
            article_lists
                .unwrap_or_default()
                .into_iter()
                .filter_map(article_collection)
                .collect(),
        );
        push_preview(
            &mut previews,
            ContentKind::Audio,
            self.audios,
            AudioEntry::into_item,
        );
        push_preview(&mut previews, ContentKind::Bangumi, self.season, season);
        push_preview(
            &mut previews,
            ContentKind::Courses,
            self.cheese,
            CourseEntry::into_item,
        );
        push_preview(&mut previews, ContentKind::Comics, self.comic, comic);
        let collections = preview_items(self.ugc_season)
            .into_iter()
            .chain(preview_items(self.series))
            .filter_map(VideoCollectionEntry::into_item)
            .collect();
        push_items(&mut previews, ContentKind::Collections, collections);
        let has_collections = previews
            .iter()
            .any(|(kind, _)| *kind == ContentKind::Collections);
        let tabs = self
            .tab2
            .unwrap_or_default()
            .into_iter()
            .filter_map(|tab| tab.into_tab(has_article_collections, has_collections))
            .collect();

        Profile {
            uid,
            name: self.card.name,
            avatar: image(self.card.face),
            banner: image(self.images.and_then(|images| images.image)),
            description: self.card.sign.unwrap_or_default(),
            level: self.card.level_info.and_then(|level| level.current_level),
            following: self.card.attention,
            followers: self.card.fans,
            tabs,
            default_tab: self.default_tab.as_deref().and_then(SpaceTab::from_param),
            previews,
            live: self.live.and_then(LiveInfo::into_live),
            reservations: self
                .reservation_card_list
                .unwrap_or_default()
                .into_iter()
                .filter_map(ReservationInfo::into_reservation)
                .collect(),
            medals_visible: self.medal == Some(1),
        }
    }
}

#[derive(Deserialize)]
struct Card {
    name: String,
    face: Option<String>,
    sign: Option<String>,
    attention: Option<u64>,
    fans: Option<u64>,
    level_info: Option<Level>,
}

#[derive(Deserialize)]
struct Level {
    current_level: Option<u8>,
}

#[derive(Deserialize)]
struct HeaderImages {
    #[serde(rename = "imgUrl")]
    image: Option<String>,
}

#[derive(Deserialize)]
struct NativeTab {
    param: Option<String>,
    title: Option<String>,
    items: Option<Vec<NativeTab>>,
    season_id: Option<Number>,
    series_id: Option<Number>,
}

impl NativeTab {
    fn into_tab(self, has_article_collections: bool, has_collections: bool) -> Option<Tab> {
        let kind = SpaceTab::from_param(self.param.as_deref()?)?;
        let mut tab = Tab {
            kind,
            sections: Vec::new(),
            collections: Vec::new(),
        };
        match kind {
            SpaceTab::Home => {}
            SpaceTab::Dynamics => tab.sections.push(ContentKind::Dynamics),
            SpaceTab::Favorites => tab
                .sections
                .extend([ContentKind::Favorites, ContentKind::FavoriteSubscriptions]),
            SpaceTab::Bangumi => tab.sections.push(ContentKind::Bangumi),
            SpaceTab::Courses => tab.sections.push(ContentKind::Courses),
            SpaceTab::Uploads => {
                for section in self.items.unwrap_or_default() {
                    section.collect(&mut tab, has_article_collections);
                }
                if has_collections {
                    tab.add(ContentKind::Collections);
                }
            }
        }
        Some(tab)
    }

    fn collect(self, tab: &mut Tab, has_article_collections: bool) {
        match self.param.as_deref() {
            Some("video") => tab.add(ContentKind::Videos),
            Some("charging_video") => tab.add(ContentKind::ChargingVideos),
            Some("article" | "opus") => {
                tab.add(ContentKind::Articles);
                if has_article_collections {
                    tab.add(ContentKind::ArticleCollections);
                }
            }
            Some("audio") => tab.add(ContentKind::Audio),
            Some("comic") => tab.add(ContentKind::Comics),
            Some("ugcSeason" | "season_video" | "series") => {
                let id = self
                    .season_id
                    .as_ref()
                    .and_then(Number::get)
                    .map(CollectionId::Season)
                    .or_else(|| {
                        self.series_id
                            .as_ref()
                            .and_then(Number::get)
                            .map(CollectionId::Series)
                    });
                if let (Some(id), Some(title)) = (id, self.title) {
                    tab.collections.push((title, id));
                }
                tab.add(ContentKind::Collections);
            }
            _ => {}
        }
        for child in self.items.unwrap_or_default() {
            child.collect(tab, has_article_collections);
        }
    }
}

impl Tab {
    fn add(&mut self, kind: ContentKind) {
        if !self.sections.contains(&kind) {
            self.sections.push(kind);
        }
    }
}

#[derive(Deserialize)]
struct PreviewList<T> {
    item: Option<Vec<T>>,
}

#[derive(Deserialize)]
struct ArticleSection {
    item: Option<Vec<ArticleEntry>>,
    lists: Option<Vec<ArticleCollectionEntry>>,
}

fn preview_items<T>(list: Option<PreviewList<T>>) -> Vec<T> {
    list.and_then(|list| list.item).unwrap_or_default()
}

fn push_preview<T>(
    previews: &mut Vec<(ContentKind, Vec<ContentItem>)>,
    kind: ContentKind,
    list: Option<PreviewList<T>>,
    map: impl Fn(T) -> ContentItem,
) {
    push_items(
        previews,
        kind,
        preview_items(list).into_iter().map(map).collect(),
    );
}

fn push_items(
    previews: &mut Vec<(ContentKind, Vec<ContentItem>)>,
    kind: ContentKind,
    items: Vec<ContentItem>,
) {
    if !items.is_empty() {
        previews.push((kind, items));
    }
}

#[derive(Deserialize)]
struct LiveInfo {
    roomid: Option<u64>,
    title: Option<String>,
    #[serde(rename = "liveStatus")]
    live_status: Option<u8>,
}

impl LiveInfo {
    fn into_live(self) -> Option<Live> {
        Some(Live {
            room: NonZeroU64::new(self.roomid?)?,
            title: self.title.unwrap_or_default(),
            online: self.live_status == Some(1),
        })
    }
}

#[derive(Deserialize)]
struct ReservationInfo {
    name: Option<String>,
    live_plan_start_time: Option<i64>,
    desc_text_1: Option<ReservationText>,
    dynamic_id: Option<Number>,
}

#[derive(Deserialize)]
struct ReservationText {
    text: Option<String>,
}

impl ReservationInfo {
    fn into_reservation(self) -> Option<Reservation> {
        let time = self
            .desc_text_1
            .and_then(|description| description.text)
            .filter(|time| !time.is_empty())
            .or_else(|| {
                let timestamp = self.live_plan_start_time.filter(|time| *time > 0)?;
                Some(
                    DateTime::from_timestamp(timestamp, 0)?
                        .with_timezone(&Local)
                        .format("%Y-%m-%d %H:%M")
                        .to_string(),
                )
            });
        let url = self
            .dynamic_id
            .as_ref()
            .and_then(Number::get)
            .and_then(|id| {
                match LinkTarget::parse(&format!("https://www.bilibili.com/opus/{id}")) {
                    Some(LinkTarget::Page(url)) => Some(url),
                    _ => None,
                }
            });
        Some(Reservation {
            title: self.name?,
            time,
            url,
        })
    }
}

#[derive(Deserialize)]
struct MedalWall {
    list: Option<Vec<MedalEntry>>,
}

#[derive(Deserialize)]
struct MedalEntry {
    target_name: Option<String>,
    uinfo_medal: Option<MedalInfo>,
}

#[derive(Deserialize)]
struct MedalInfo {
    name: Option<String>,
    level: Option<u32>,
    ruid: Option<Number>,
    is_light: Option<u8>,
}

impl Medal {
    fn from_entry(entry: MedalEntry) -> Option<Self> {
        let medal = entry.uinfo_medal?;
        if medal.is_light == Some(0) {
            return None;
        }
        Some(Self {
            name: medal.name.or(entry.target_name)?,
            level: medal.level.unwrap_or_default(),
            user: medal.ruid.as_ref().and_then(Number::get),
        })
    }
}
