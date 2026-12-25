//! Read the public topic directory or the selected main account's timeline.
//! No mark-read, like, subscription or other write is implied by browsing.
use std::{
    collections::HashSet,
    fmt,
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

use app_core::{
    Application, RequestError,
    accounts::{Identity, Purpose},
    dynamics::{self, FeedItem, FeedPage, Person, Source, Stats, TopicSort},
    links::PageLink,
};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    article::{self, social_card},
    catalog::{Card, Cursor, Loaded, Page, Target, image_source},
};

#[derive(Clone)]
pub struct PostPreview {
    pub source: article::Source,
    pub author: Option<Person>,
    pub published: String,
    pub action: Option<String>,
    pub title: String,
    pub text: String,
    pub spans: Vec<app_core::article::ArticleSpan>,
    pub pictures: Vec<article::Image>,
    pub media: Option<PostMedia>,
    pub original: Option<Box<PostPreview>>,
    pub stats: Stats,
    pub commercial: bool,
    pub folded: Option<String>,
}

#[derive(Clone)]
pub struct PostMedia {
    pub label: String,
    pub target: Option<Target>,
    pub cover: Option<String>,
    pub duration: Option<Duration>,
    pub views: Option<String>,
    pub danmaku: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct FollowedAuthor {
    pub id: NonZeroU64,
    pub name: String,
    pub avatar: Option<String>,
    pub has_update: bool,
    pub room: Option<NonZeroU64>,
}

fn strip_authors(
    authors: Vec<dynamics::FollowedAuthor>,
    rooms: &[crate::live::LiveRoomCard],
) -> Vec<FollowedAuthor> {
    let mut seen = HashSet::new();
    authors
        .into_iter()
        .take(200)
        .filter(|author| seen.insert(author.person.id))
        .take(32)
        .map(|author| {
            let Person { id, name, avatar } = author.person;
            FollowedAuthor {
                id,
                name: name.trim().chars().take(128).collect(),
                avatar: avatar.as_deref().and_then(image_source),
                has_update: author.has_update,
                room: rooms
                    .iter()
                    .find(|room| room.live && room.streamer_id == Some(id))
                    .map(|room| room.room),
            }
        })
        .collect()
}

pub fn following_strip(app: &Application) -> Result<Vec<FollowedAuthor>, RequestError> {
    let account = app.playback_account_for(Purpose::Main)?;
    let (Some(uid), Some(cookie)) = (account.uid, account.cookie.as_ref()) else {
        return Err(RequestError::SignIn("登录主账号后可查看关注动态。".into()));
    };
    let authors = app
        .dynamic_feed()
        .dynamic_followed(None, Some(cookie))?
        .items;
    let rooms = if authors.is_empty() {
        Vec::new()
    } else {
        match app.live_directory().live_following(NonZeroU32::MIN, cookie) {
            Ok(page) => page.rooms,
            Err(error) => {
                log::warn!("followed live status unavailable ({})", error.diagnostic());
                Vec::new()
            }
        }
    };
    app.verify_reader(Purpose::Main, Identity::Saved(uid))?;
    Ok(strip_authors(authors, &rooms))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Link {
    Topic(NonZeroU64),
    Following(NonZeroU64),
}

impl Link {
    pub fn from_url(url: &Url) -> Option<Self> {
        if !matches!(url.scheme(), "https" | "http")
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return None;
        }
        match PageLink::from_url(url)? {
            PageLink::Topic(id) => Some(Self::Topic(id)),
            _ => None,
        }
    }

    pub fn key(self) -> String {
        match self {
            Self::Topic(id) => format!("topic/{id}"),
            Self::Following(id) => format!("following/{id}"),
        }
    }

    pub fn query(self, title: String) -> Query {
        let stream = match self {
            Self::Topic(id) => Stream::Topic { id, sort: None },
            Self::Following(id) => Stream::Following(id),
        };
        Query { stream, title }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Filter {
    All,
    Video,
    Pictures,
    Forward,
    Series,
}

impl From<ui_model::navigation::FeedTab> for Filter {
    fn from(tab: ui_model::navigation::FeedTab) -> Self {
        use ui_model::navigation::FeedTab;
        match tab {
            FeedTab::All => Self::All,
            FeedTab::Video => Self::Video,
            FeedTab::TextAndImage => Self::Pictures,
            FeedTab::Forward => Self::Forward,
            FeedTab::Pgc => Self::Series,
        }
    }
}

impl Filter {
    fn source(self) -> Source {
        match self {
            Self::All => Source::All,
            Self::Video => Source::Video,
            Self::Pictures => Source::TextAndImage,
            Self::Forward => Source::Forward,
            Self::Series => Source::Pgc,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部动态",
            Self::Video => "视频",
            Self::Pictures => "图文",
            Self::Forward => "转发",
            Self::Series => "番剧与影视",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stream {
    Topics(String),
    Topic { id: NonZeroU64, sort: Option<i32> },
    Timeline(Filter),
    Authors,
    Following(NonZeroU64),
}

impl Stream {
    fn needs_sign_in(&self) -> bool {
        !matches!(self, Self::Topics(_) | Self::Topic { .. })
    }

    fn feed(&self, effective_sort: Option<i32>) -> Option<Source> {
        match self {
            Self::Topic { id, sort } => Some(Source::Topic {
                id: *id,
                sort: sort.or(effective_sort),
            }),
            Self::Timeline(filter) => Some(filter.source()),
            Self::Following(id) => Some(Source::Followed(*id)),
            _ => None,
        }
    }

    pub fn link(&self) -> Option<Link> {
        match self {
            Self::Topic { id, .. } => Some(Link::Topic(*id)),
            Self::Following(id) => Some(Link::Following(*id)),
            _ => None,
        }
    }

    pub fn directory(&self) -> bool {
        matches!(self, Self::Topics(_) | Self::Authors)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Query {
    pub stream: Stream,
    pub title: String,
}

impl From<Stream> for Query {
    fn from(stream: Stream) -> Self {
        Self {
            stream,
            title: String::new(),
        }
    }
}

impl Query {
    pub fn topics(keyword: &str) -> Self {
        let keyword = keyword
            .trim()
            .trim_matches('#')
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect();
        Stream::Topics(keyword).into()
    }

    pub fn heading(&self) -> String {
        match &self.stream {
            Stream::Topics(keyword) if !keyword.is_empty() => format!("话题  ·  {keyword}"),
            Stream::Topics(_) => "动态与话题".into(),
            Stream::Timeline(filter) => format!("关注  ·  {}", filter.label()),
            Stream::Authors => "关注的 UP 主".into(),
            Stream::Following(_) if !self.title.is_empty() => format!("动态  ·  {}", self.title),
            Stream::Following(_) => "UP 主动态".into(),
            Stream::Topic { .. } if !self.title.is_empty() => {
                format!("#{}#", self.title.trim_matches('#'))
            }
            Stream::Topic { .. } => "话题动态".into(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    reader: Option<NonZeroU64>,
    stream: Stream,
    effective_sort: Option<i32>,
    page: u16,
    offset: String,
}

impl fmt::Debug for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SocialPosition")
    }
}

#[derive(Clone, Default)]
pub struct Order {
    pub sorts: Vec<TopicSort>,
    pub selected: Option<i32>,
    pub folded: bool,
}

impl Order {
    fn receive(&mut self, page: &FeedPage, requested: Option<i32>) {
        if self.sorts.is_empty() {
            for sort in page.sorts.iter().take(16) {
                if sort.label.trim().is_empty() || self.sorts.iter().any(|v| v.id == sort.id) {
                    continue;
                }
                self.sorts.push(TopicSort {
                    id: sort.id,
                    label: sort.label.trim().chars().take(20).collect(),
                });
            }
        }
        self.selected = requested.or(self.selected).or(page.default_sort);
    }
}

pub struct Heading {
    pub title: String,
    pub description: String,
    pub likes: u64,
}

pub fn topic(app: &Application, id: NonZeroU64) -> Result<Heading, RequestError> {
    let account = app.playback_account_for(Purpose::Main)?;
    let detail = app
        .dynamic_feed()
        .dynamic_topic(id, account.cookie.as_ref())?;
    app.verify_reader(
        Purpose::Main,
        account.uid.map_or(Identity::Guest, Identity::Saved),
    )?;
    Ok(Heading {
        title: detail
            .topic
            .name
            .trim()
            .trim_matches('#')
            .chars()
            .take(128)
            .collect(),
        description: detail.description.trim().chars().take(2048).collect(),
        likes: detail.likes,
    })
}

fn invalid() -> RequestError {
    RequestError::Unavailable("动态分页位置已失效，请重新加载。".into())
}

fn validate(
    reader: Option<NonZeroU64>,
    stream: &Stream,
    position: Option<&Position>,
) -> Result<(), RequestError> {
    if stream.needs_sign_in() && reader.is_none() {
        return Err(RequestError::SignIn("登录主账号后可查看关注动态。".into()));
    }
    if let Some(p) = position
        && (p.reader != reader
            || p.stream != *stream
            || matches!(stream, Stream::Topics(_))
            || p.offset.is_empty()
            || p.offset.len() > 8192
            || !(1..=256).contains(&p.page))
    {
        return Err(invalid());
    }
    Ok(())
}

fn directory_card(link: Link, title: &str, owner: &str, cover: Option<String>) -> Card {
    Card {
        target: Target::Social(link),
        title: title.trim().chars().take(128).collect(),
        owner: owner.into(),
        cover,
        duration: None,
        views: None,
        document: None,
        post: None,
        published: None,
        owner_id: None,
        danmaku: None,
        history_key: None,
        progress: None,
        badge: None,
    }
}

pub(crate) fn apply_cards(filters: &dynamics::Filters, post: &mut dynamics::Post) {
    if filters.visible_media(post).is_none() {
        post.media = None
    }
    if let Some(inner) = &mut post.original {
        apply_cards(filters, inner)
    }
}

/// The server can return a page containing only other content types.
/// Follow at most three consecutive filtered pages per explicit read.
pub fn load(
    app: &Application,
    query: &Query,
    position: Option<&Position>,
    filters: &dynamics::Filters,
) -> Result<Loaded, RequestError> {
    let account = app.playback_account_for(Purpose::Main)?;
    let reader = account.uid;
    let stream = &query.stream;
    validate(reader, stream, position)?;
    let api = app.dynamic_feed();
    let cookie = account.cookie.as_ref();
    let identity = reader.map_or(Identity::Guest, Identity::Saved);
    let blocked = if stream.directory() {
        Default::default()
    } else {
        crate::creator::blocked(app)?
    };
    let mut page_number = position.map_or(0, |p| p.page);
    let mut order = Order {
        selected: position.and_then(|p| p.effective_sort),
        ..Default::default()
    };
    let mut offset = position.map(|p| p.offset.clone());
    let mut items = vec![];
    for _ in 0..3 {
        let next =
            match stream {
                Stream::Topics(keyword) => {
                    if keyword.chars().count() > 64 || crate::search::looks_like_url(keyword) {
                        return Err(RequestError::Unavailable("请输入话题关键词。".into()));
                    }
                    let topics =
                        api.dynamic_topics((!keyword.is_empty()).then_some(keyword), cookie)?;
                    items.extend(topics.into_iter().take(100).map(|topic| {
                        directory_card(Link::Topic(topic.id), &topic.name, "话题", None)
                    }));
                    None
                }
                Stream::Authors => {
                    let page = api.dynamic_followed(offset.as_deref(), cookie)?;
                    items.extend(page.items.into_iter().take(200).map(|author| {
                        let person = author.person;
                        directory_card(
                            Link::Following(person.id),
                            &person.name,
                            if author.has_update {
                                "有新动态"
                            } else {
                                "查看动态"
                            },
                            person.avatar.as_deref().and_then(image_source),
                        )
                    }));
                    page.next
                }
                _ => {
                    let source = stream.feed(order.selected).ok_or_else(invalid)?;
                    let page = api.dynamic_feed(source, offset.as_deref(), cookie)?;
                    if let Stream::Topic { sort, .. } = stream {
                        order.receive(&page, *sort);
                    }
                    for entry in page.items.into_iter().take(100) {
                        match entry {
                            FeedItem::Post(mut post) => {
                                if filters.allows(&post, &|id| blocked.contains_key(&id)) {
                                    apply_cards(filters, &mut post);
                                    items.push(social_card(*post, identity));
                                }
                            }
                            FeedItem::Folded(_) => order.folded = true,
                        }
                    }
                    page.next
                }
            };
        app.verify_reader(Purpose::Main, identity)?;
        page_number += 1;
        offset = next.filter(|s| {
            !s.is_empty()
                && s.len() <= 8192
                && Some(s) != offset.as_ref()
                && !position.is_some_and(|p| p.offset == *s)
                && page_number <= 256
        });
        if !items.is_empty() || offset.is_none() {
            break;
        }
    }
    let next = offset.map(|offset| {
        Cursor::Social(Box::new(Position {
            reader,
            stream: stream.clone(),
            effective_sort: order.selected,
            page: page_number,
            offset,
        }))
    });
    Ok(Loaded {
        bios: Default::default(),
        favorite_ids: Default::default(),
        issue: None,
        weekly_issues: Vec::new(),
        page: Page { items, next },
        identity: Some(identity),
        order: matches!(stream, Stream::Topic { .. }).then_some(order),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_deduplicates_by_uid_and_matches_only_live_rooms() {
        let author = |uid| dynamics::FollowedAuthor {
            person: Person {
                id: NonZeroU64::new(uid).unwrap(),
                name: "同名".into(),
                avatar: Some("https://example.invalid/avatar.jpg".into()),
            },
            has_update: uid == 2,
        };
        let room = |uid, live| crate::live::LiveRoomCard {
            room: NonZeroU64::new(uid + 10).unwrap(),
            title: String::new(),
            streamer_id: NonZeroU64::new(uid),
            streamer: Some("同名".into()),
            area: None,
            cover: None,
            first_frame: None,
            live,
            online: None,
        };
        let authors = strip_authors(
            vec![author(1), author(2), author(1), author(3)],
            &[room(0, true), room(1, false), room(3, true)],
        );
        assert_eq!(authors.len(), 3);
        assert!(authors.iter().all(|author| author.avatar.is_none()));
        assert!(authors[0].room.is_none());
        assert!(authors[1].has_update && authors[1].room.is_none());
        assert_eq!(authors[2].room, NonZeroU64::new(13));
        assert_eq!(
            strip_authors((1..=100).map(author).collect(), &[]).len(),
            32
        );
    }

    #[test]
    fn cursor_is_bound_to_reader_filter_and_originating_sort() {
        let id = NonZeroU64::MIN;
        let stream = Stream::Topic { id, sort: None };
        let mut cursor = Position {
            stream: stream.clone(),
            effective_sort: Some(2),
            reader: None,
            page: 1,
            offset: "private".into(),
        };
        assert!(validate(None, &stream, Some(&cursor)).is_ok());
        assert_eq!(
            stream.feed(cursor.effective_sort),
            Some(Source::Topic { id, sort: Some(2) })
        );
        assert!(validate(Some(id), &stream, Some(&cursor)).is_err());
        assert!(validate(None, &Stream::Topic { id, sort: Some(1) }, Some(&cursor)).is_err());
        assert!(validate(None, &Stream::Topics(String::new()), Some(&cursor)).is_err());
        assert!(validate(Some(id), &Stream::Timeline(Filter::Series), Some(&cursor)).is_err());
        assert!(!format!("{cursor:?}").contains("private"));
        cursor.offset = "x".repeat(8193);
        assert!(validate(None, &stream, Some(&cursor)).is_err());
        cursor.page = 257;
        cursor.offset.clear();
        assert!(validate(None, &stream, Some(&cursor)).is_err());
    }

    #[test]
    fn private_sources_check_login_before_sending_requests() {
        for stream in [
            Stream::Timeline(Filter::All),
            Stream::Authors,
            Stream::Following(NonZeroU64::MIN),
        ] {
            assert!(validate(None, &stream, None).unwrap_err().needs_sign_in());
            assert!(validate(Some(NonZeroU64::MIN), &stream, None).is_ok());
        }
    }

    #[test]
    fn topic_links_ignore_trackers_and_reject_credentials_and_foreign_hosts() {
        let parse = |s: &str| Link::from_url(&s.parse().unwrap());
        assert_eq!(
            parse("https://www.bilibili.com/v/topic/detail?topic_id=3&from=4"),
            Some(Link::Topic(NonZeroU64::new(3).unwrap()))
        );
        assert!(parse("https://www.bilibili.com/v/topic/detail?topic_id=0").is_none());
        assert!(parse("https://user@www.bilibili.com/v/topic/detail?topic_id=3").is_none());
        assert!(parse("https://example.test/v/topic/detail?topic_id=3").is_none());
    }
}
