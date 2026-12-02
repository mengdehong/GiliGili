use std::num::NonZeroU64;

use serde::{Deserialize, de::IgnoredAny};
use ureq::http::HeaderValue;
use url::Url;

use super::{Api, LinkTarget, RequestError, SITE, VideoAccount, image, page_target};
use crate::bilibili::{
    article::ArticleSource,
    pgc::{FollowStatus, SeasonLink},
    pgc_browse::BrowseKind,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FavoriteCategory {
    Pgc(BrowseKind, FollowStatus),
    Articles,
    Notes(NoteKind),
    Topics,
    Courses,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    Private,
    Published,
}

#[derive(Clone, Copy)]
pub enum FavoriteEntryTarget {
    Pgc {
        season: NonZeroU64,
        status: FollowStatus,
    },
    Article(NonZeroU64),
    Note { kind: NoteKind, id: NonZeroU64 },
    Topic(NonZeroU64),
    Course(NonZeroU64),
}

pub struct FavoriteEntry {
    pub title: String,
    pub subtitle: String,
    pub cover: Option<String>,
    pub link: Option<LinkTarget>,
    pub action: Option<FavoriteEntryTarget>,
}

pub struct FavoriteEntryPage {
    pub items: Vec<FavoriteEntry>,
    pub has_more: bool,
}

impl Api {
    pub fn favorite_entries(
        &self,
        category: FavoriteCategory,
        page: u64,
        owner: NonZeroU64,
        cookie: &HeaderValue,
        csrf: Option<&str>,
    ) -> Result<FavoriteEntryPage, RequestError> {
        const WEB_LOCATION: &str = "333.1387";
        match category {
            FavoriteCategory::Pgc(kind, status) => {
                let page = self.pgc_follows(kind, page, owner, cookie, Some(status))?;
                Ok(FavoriteEntryPage {
                    has_more: page.has_next,
                    items: page
                        .cards
                        .into_iter()
                        .filter_map(|card| {
                            let SeasonLink::Season(season) = card.target else {
                                return None;
                            };
                            Some(FavoriteEntry {
                                title: card.title,
                                subtitle: card.details.join(" · "),
                                cover: image(card.cover.as_deref()),
                                link: Some(page_target("bangumi/play/ss", season)),
                                action: Some(FavoriteEntryTarget::Pgc { season, status }),
                            })
                        })
                        .collect(),
                })
            }
            FavoriteCategory::Articles => {
                let data: WireItems<Article> = self
                    .get_envelope(
                        "/x/polymer/web-dynamic/v1/opus/feed/fav",
                        SITE,
                        [("page_size", "20".into()), ("page", page.to_string())],
                        Some(cookie),
                    )?
                    .into_data()?;
                Ok(FavoriteEntryPage {
                    has_more: data.has_more.unwrap_or_default(),
                    items: data
                        .items
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|item| {
                            let id = item.opus_id?.parse().ok()?;
                            Some(FavoriteEntry {
                                title: item
                                    .content
                                    .filter(|text| !text.trim().is_empty())
                                    .unwrap_or_else(|| "专栏".into()),
                                subtitle: item
                                    .author
                                    .and_then(|author| author.name)
                                    .unwrap_or_default(),
                                cover: image(item.cover.and_then(|cover| cover.url).as_deref()),
                                link: Some(page_target("opus/", id)),
                                action: Some(FavoriteEntryTarget::Article(id)),
                            })
                        })
                        .collect(),
                })
            }
            FavoriteCategory::Notes(kind) => {
                let per_page = 10;
                let endpoint = match kind {
                    NoteKind::Private => "/x/note/list",
                    NoteKind::Published => "/x/note/publish/list/user",
                };
                let data = self
                    .get_envelope::<Notes>(
                        endpoint,
                        SITE,
                        [
                            ("pn", page.to_string()),
                            ("ps", per_page.to_string()),
                            ("csrf", csrf.unwrap_or_default().into()),
                        ],
                        Some(cookie),
                    )?
                    .checked()?;
                let notes = data.and_then(|data| data.list).unwrap_or_default();
                Ok(FavoriteEntryPage {
                    has_more: notes.len() >= per_page,
                    items: notes
                        .into_iter()
                        .map(|note| note.into_entry(kind))
                        .collect(),
                })
            }
            FavoriteCategory::Topics => {
                let data: Topics = self
                    .get_envelope(
                        "/x/topic/web/fav/list",
                        SITE,
                        [
                            ("page_size", "24".into()),
                            ("page_num", page.to_string()),
                            ("web_location", WEB_LOCATION.into()),
                        ],
                        Some(cookie),
                    )?
                    .into_data()?;
                let Some(data) = data.topic_list else {
                    return Ok(FavoriteEntryPage {
                        items: Vec::new(),
                        has_more: false,
                    });
                };
                let topics = data.topic_items.unwrap_or_default();
                let more = data
                    .page_info
                    .and_then(|info| info.total)
                    .map_or(topics.len() >= 24, |total| page.saturating_mul(24) < total);
                Ok(FavoriteEntryPage {
                    has_more: !topics.is_empty() && more,
                    items: topics
                        .into_iter()
                        .filter_map(|topic| {
                            let id = topic.id.and_then(NonZeroU64::new)?;
                            let mut url =
                                url::Url::parse("https://www.bilibili.com/v/topic/detail/")
                                    .expect("Bilibili topic URL");
                            url.query_pairs_mut()
                                .append_pair("topic_id", &id.to_string());
                            Some(FavoriteEntry {
                                title: topic.name.unwrap_or_else(|| "话题".into()),
                                subtitle: String::new(),
                                cover: None,
                                link: Some(LinkTarget::Page(url)),
                                action: Some(FavoriteEntryTarget::Topic(id)),
                            })
                        })
                        .collect(),
                })
            }
            FavoriteCategory::Courses => {
                let data: WireItems<Course> = self
                    .get_envelope(
                        "/pugv/app/web/favorite/page",
                        SITE,
                        [
                            ("mid", owner.to_string()),
                            ("ps", "20".into()),
                            ("pn", page.to_string()),
                            ("web_location", WEB_LOCATION.into()),
                        ],
                        Some(cookie),
                    )?
                    .into_data()?;
                Ok(FavoriteEntryPage {
                    has_more: data.page.and_then(|page| page.next).unwrap_or_default(),
                    items: data
                        .items
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|course| {
                            let id = course.season_id.and_then(NonZeroU64::new)?;
                            Some(FavoriteEntry {
                                title: course.title.unwrap_or_else(|| "课程".into()),
                                subtitle: course.status.unwrap_or_default(),
                                cover: image(course.cover.as_deref()),
                                link: Some(page_target("cheese/play/ss", id)),
                                action: Some(FavoriteEntryTarget::Course(id)),
                            })
                        })
                        .collect(),
                })
            }
        }
    }

    pub fn remove_favorite_entry(
        &self,
        account: &VideoAccount<'_>,
        entry: FavoriteEntryTarget,
    ) -> Result<(), RequestError> {
        let (endpoint, key, id) = match entry {
            FavoriteEntryTarget::Pgc { season, status } => {
                return self.set_season_follow(season, status, FollowStatus::Unfollowed, account);
            }
            FavoriteEntryTarget::Article(id) => {
                return self.set_article_favorite(ArticleSource::Opus(id), false, account);
            }
            FavoriteEntryTarget::Note { kind, id } => return self.delete_notes(account, kind, &[id]),
            FavoriteEntryTarget::Topic(id) => ("/x/topic/fav/sub/cancel", "topic_id", id),
            FavoriteEntryTarget::Course(id) => ("/pugv/app/web/favorite/del", "season_id", id),
        };
        self.web_post(
            endpoint,
            account.cookie,
            account.csrf()?,
            [(key, id.to_string())],
            [],
        )
    }

    pub fn delete_notes(
        &self,
        account: &VideoAccount<'_>,
        kind: NoteKind,
        ids: &[NonZeroU64],
    ) -> Result<(), RequestError> {
        if ids.is_empty() {
            return Ok(());
        }
        let (endpoint, parameter) = match kind {
            NoteKind::Private => ("/x/note/del", "note_ids"),
            NoteKind::Published => ("/x/note/publish/del", "cvids"),
        };
        let ids = ids
            .iter()
            .map(NonZeroU64::to_string)
            .collect::<Vec<_>>()
            .join(",");
        self.web_post(endpoint, account.cookie, account.csrf()?, [(parameter, ids)], [])
    }
}

#[derive(Deserialize)]
struct WireItems<T> {
    items: Option<Vec<T>>,
    has_more: Option<bool>,
    page: Option<WirePage>,
}

#[derive(Deserialize)]
struct WirePage {
    total: Option<u64>,
    next: Option<bool>,
}

#[derive(Deserialize)]
struct Article {
    opus_id: Option<String>,
    content: Option<String>,
    author: Option<Author>,
    cover: Option<Cover>,
}

#[derive(Deserialize)]
struct Author {
    name: Option<String>,
}

#[derive(Deserialize)]
struct Cover {
    url: Option<String>,
}

#[derive(Deserialize)]
struct Notes {
    list: Option<Vec<Note>>,
}

#[derive(Deserialize)]
struct Note {
    web_url: Option<String>,
    title: Option<String>,
    summary: Option<String>,
    message: Option<String>,
    arc: Option<NoteVideo>,
    cvid: Option<NoteId>,
    note_id: Option<NoteId>,
}

impl Note {
    fn into_entry(self, kind: NoteKind) -> FavoriteEntry {
        let id = match kind {
            NoteKind::Private => self.note_id.and_then(NoteId::get),
            NoteKind::Published => self.cvid.and_then(NoteId::get),
        };
        let link = if kind == NoteKind::Published && let Some(id) = id {
            Some(LinkTarget::Page(ArticleSource::Read(id).url()))
        } else {
            self.web_url.as_deref().and_then(note_link)
        };
        FavoriteEntry {
            title: self.title
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| "笔记".into()),
            subtitle: self.summary
                .filter(|summary| !summary.is_empty())
                .or(self.message)
                .unwrap_or_default(),
            cover: image(self.arc.and_then(|arc| arc.pic).as_deref()),
            link,
            action: id.map(|id| FavoriteEntryTarget::Note { kind, id }),
        }
    }
}

fn note_link(address: &str) -> Option<LinkTarget> {
    let address = address.trim();
    if address.is_empty() {
        return None;
    }
    if let Some(link) = LinkTarget::parse(address) {
        return Some(link);
    }
    let url = Url::parse(SITE).ok()?.join(address).ok()?;
    (url.scheme() == "https"
        && matches!(url.host_str(), Some("www.bilibili.com" | "bilibili.com"))
        && url.username().is_empty()
        && url.password().is_none())
        .then_some(LinkTarget::Page(url))
}

#[derive(Deserialize)]
#[serde(untagged)]
enum NoteId {
    Number(u64),
    Text(String),
    Invalid(IgnoredAny),
}

impl NoteId {
    fn get(self) -> Option<NonZeroU64> {
        match self {
            Self::Number(id) => NonZeroU64::new(id),
            Self::Text(id) => id.parse().ok(),
            Self::Invalid(_) => None,
        }
    }
}

#[derive(Deserialize)]
struct NoteVideo {
    pic: Option<String>,
}

#[derive(Deserialize)]
struct Topics {
    topic_list: Option<TopicList>,
}

#[derive(Deserialize)]
struct TopicList {
    topic_items: Option<Vec<Topic>>,
    page_info: Option<WirePage>,
}

#[derive(Deserialize)]
struct Topic {
    id: Option<u64>,
    name: Option<String>,
}

#[derive(Deserialize)]
struct Course {
    season_id: Option<u64>,
    title: Option<String>,
    cover: Option<String>,
    status: Option<String>,
}
