use std::{
    collections::HashSet,
    num::{NonZeroU32, NonZeroU64},
};

use serde::Deserialize;
use ureq::http::{HeaderValue, header};
use url::Url;

use super::{
    API, Api, Envelope, Flag, RequestError, SITE, VideoDetail, VideoPart, http_error, image_url,
    links::{Bvid, VideoId, VideoLink, is_main_host, number, page_path},
    video::{Relation, TripleOutcome, VideoAccount, Vote},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeasonLink {
    Season(NonZeroU64),
    Episode(NonZeroU64),
    Media(NonZeroU64),
    Course(NonZeroU64),
    Lesson(NonZeroU64),
}

impl SeasonLink {
    pub fn from_url(url: &Url) -> Option<Self> {
        if !matches!(url.scheme(), "https" | "http")
            || !is_main_host(url.host_str()?)
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
        {
            return None;
        }
        let path = page_path(url.path().trim_matches('/'));
        let (kind, id) = path.rsplit_once('/')?;
        let (prefix, digits) = id.split_at_checked(2)?;
        let id = number(digits)?;
        match (kind, prefix) {
            ("bangumi/play", "ss") => Some(Self::Season(id)),
            ("bangumi/play", "ep") => Some(Self::Episode(id)),
            ("bangumi/media", "md") => Some(Self::Media(id)),
            ("cheese/play", "ss") => Some(Self::Course(id)),
            ("cheese/play", "ep") => Some(Self::Lesson(id)),
            _ => None,
        }
    }

    pub fn address(self) -> String {
        let (path, id) = match self {
            Self::Season(id) => ("bangumi/play/ss", id),
            Self::Episode(id) => ("bangumi/play/ep", id),
            Self::Media(id) => ("bangumi/media/md", id),
            Self::Course(id) => ("cheese/play/ss", id),
            Self::Lesson(id) => ("cheese/play/ep", id),
        };
        format!("{SITE}{path}{id}")
    }

    pub fn is_course(self) -> bool {
        matches!(self, Self::Course(_) | Self::Lesson(_))
    }
}

#[derive(Clone, Copy)]
pub enum PlaybackEpisode {
    Bangumi(NonZeroU64),
    Course { id: NonZeroU64, aid: NonZeroU64 },
}

impl PlaybackEpisode {
    pub(super) fn link(self) -> SeasonLink {
        match self {
            Self::Bangumi(id) => SeasonLink::Episode(id),
            Self::Course { id, .. } => SeasonLink::Lesson(id),
        }
    }

    pub(super) fn referer(self) -> String {
        self.link().address()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SeasonKind {
    Anime,
    Film,
    Course,
}

pub struct Season {
    pub id: NonZeroU64,
    pub kind: SeasonKind,
    pub media_id: Option<NonZeroU64>,
    pub title: String,
    pub subtitle: Option<String>,
    pub description: String,
    pub cover: Option<String>,
    pub areas: Vec<String>,
    pub styles: Vec<String>,
    pub rating: Option<Rating>,
    pub stats: SeasonStats,
    pub update: Option<String>,
    pub published: Option<String>,
    pub seasons: Vec<SeasonChoice>,
    pub sections: Vec<EpisodeSection>,
    pub selected: Option<(usize, usize)>,
    owner: Option<SeasonOwner>,
}

#[derive(Deserialize)]
pub struct SeasonChoice {
    #[serde(rename = "season_id")]
    pub id: NonZeroU64,
    #[serde(rename = "season_title")]
    pub title: String,
}

#[derive(Deserialize)]
pub struct Rating {
    pub score: f32,
    pub count: Option<u64>,
}

#[derive(Default, Deserialize)]
pub struct SeasonStats {
    #[serde(alias = "play")]
    pub views: Option<u64>,
    pub danmakus: Option<u64>,
    pub follow_text: Option<String>,
}

pub struct EpisodeSection {
    pub title: String,
    pub episodes: Vec<SeasonEpisode>,
}

pub struct SeasonEpisode {
    pub id: NonZeroU64,
    pub title: String,
    pub cover: Option<String>,
    pub badge: Option<String>,
    pub preview: Option<String>,
    pub aid: Option<NonZeroU64>,
    pub bvid: Option<Bvid>,
    pub cid: Option<NonZeroU64>,
    pub duration_ms: u64,
}

impl SeasonEpisode {
    pub fn video_link(&self) -> Option<VideoLink> {
        Some(VideoLink {
            id: VideoId::Bv(self.bvid.clone()?),
            part: Some(NonZeroU32::MIN),
            start: None,
        })
    }

    pub fn playback(&self, kind: SeasonKind) -> Option<PlaybackEpisode> {
        match kind {
            SeasonKind::Course => Some(PlaybackEpisode::Course {
                id: self.id,
                aid: self.aid?,
            }),
            _ => Some(PlaybackEpisode::Bangumi(self.id)),
        }
    }

    pub fn detail(&self, season: &Season) -> Option<VideoDetail> {
        let owner = season.owner.as_ref();
        Some(VideoDetail {
            bvid: self.bvid.clone()?,
            aid: self.aid,
            title: self.title.clone(),
            owner: owner
                .and_then(|owner| owner.uname.clone())
                .unwrap_or_default(),
            owner_id: owner.and_then(|owner| owner.mid),
            published_at: None,
            stats: None,
            staff: Vec::new(),
            warning: self.preview.clone(),
            description: season.description.clone(),
            cover: self.cover.clone().or_else(|| season.cover.clone()),
            collection: None,
            interactive: false,
            redirected_episode: None,
            parts: self
                .cid
                .into_iter()
                .map(|cid| VideoPart {
                    number: NonZeroU32::MIN,
                    cid,
                    title: self.title.clone(),
                })
                .collect(),
            playback: self
                .cid
                .map(|_| ())
                .ok_or("哔哩哔哩未提供此分集的播放地址。"),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FollowStatus {
    #[default]
    Unfollowed,
    Plan,
    Watching,
    Finished,
}

impl FollowStatus {
    pub const FOLLOWING: [Self; 3] = [Self::Plan, Self::Watching, Self::Finished];

    pub fn label(self) -> &'static str {
        match self {
            Self::Unfollowed => "未关注",
            Self::Plan => "想看",
            Self::Watching => "在看",
            Self::Finished => "已看",
        }
    }

    pub(super) fn code(self) -> u8 {
        match self {
            Self::Unfollowed => 0,
            Self::Plan => 1,
            Self::Watching => 2,
            Self::Finished => 3,
        }
    }
}

impl Api {
    pub fn season(
        &self,
        link: SeasonLink,
        cookie: Option<&HeaderValue>,
    ) -> Result<Season, RequestError> {
        let (key, id, endpoint, episode) = match link {
            SeasonLink::Media(id) => {
                let review: MediaReview = self.authenticated_get(
                    API,
                    "/pgc/review/user",
                    &link.address(),
                    &[("media_id", &id.to_string())],
                    cookie,
                )?;
                return self.season(SeasonLink::Season(review.media.season_id), cookie);
            }
            SeasonLink::Season(id) => ("season_id", id, "/pgc/view/web/season", false),
            SeasonLink::Episode(id) => ("ep_id", id, "/pgc/view/web/season", true),
            SeasonLink::Course(id) => ("season_id", id, "/pugv/view/web/season", false),
            SeasonLink::Lesson(id) => ("ep_id", id, "/pugv/view/web/season", true),
        };
        let wire: WireSeason = self.authenticated_get(
            API,
            endpoint,
            &link.address(),
            &[(key, &id.to_string())],
            cookie,
        )?;
        if !episode && wire.season_id != id {
            return Err(RequestError::Retryable(
                "哔哩哔哩返回了其他作品的详情。".into(),
            ));
        }
        wire.into_season(link, episode.then_some(id))
    }

    pub fn season_follow(
        &self,
        season: NonZeroU64,
        account: &VideoAccount<'_>,
    ) -> Result<FollowStatus, RequestError> {
        let status: WireFollow = self.authenticated_get(
            API,
            "/pgc/view/web/season/user/status",
            &SeasonLink::Season(season).address(),
            &[("season_id", &season.to_string())],
            Some(account.cookie),
        )?;
        Ok(match status.follow_status {
            Some(1) => FollowStatus::Plan,
            Some(2) => FollowStatus::Watching,
            Some(3) => FollowStatus::Finished,
            _ if status.follow.is_some_and(Flag::enabled) => FollowStatus::Watching,
            _ => FollowStatus::Unfollowed,
        })
    }

    pub fn set_season_follow(
        &self,
        season: NonZeroU64,
        previous: FollowStatus,
        next: FollowStatus,
        account: &VideoAccount<'_>,
    ) -> Result<(), RequestError> {
        if previous == next {
            return Ok(());
        }
        let mut fields = vec![("season_id", season.to_string())];
        let endpoint = match (previous, next) {
            (_, FollowStatus::Unfollowed) => "/pgc/web/follow/del",
            (FollowStatus::Unfollowed, _) => "/pgc/web/follow/add",
            _ => {
                fields.push(("status", next.code().to_string()));
                "/pgc/web/follow/status/update"
            }
        };
        self.web_post(
            endpoint,
            account.cookie,
            account.csrf.unwrap_or_default(),
            fields,
            [],
        )
    }

    pub fn season_episode_relation(
        &self,
        episode: NonZeroU64,
        account: &VideoAccount<'_>,
    ) -> Result<Relation, RequestError> {
        let relation: WireRelation = self
            .get_envelope(
                "/pgc/season/episode/community",
                &SeasonLink::Episode(episode).address(),
                [("ep_id", episode.to_string())],
                Some(account.cookie),
            )?
            .into_data()?;
        Ok(Relation {
            vote: if relation.like.is_some_and(Flag::enabled) {
                Vote::Like
            } else {
                Vote::None
            },
            coins: relation.coin_number.unwrap_or_default(),
            favorited: relation.favorite.is_some_and(Flag::enabled),
            season_favored: None,
        })
    }

    pub fn triple_season_episode(
        &self,
        episode: NonZeroU64,
        account: &VideoAccount<'_>,
    ) -> Result<TripleOutcome, RequestError> {
        let csrf = account
            .csrf
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                RequestError::Unavailable("当前登录缺少 CSRF 凭据，请重新登录。".into())
            })?;
        let response = self
            .transport
            .post(format!("{API}/pgc/season/episode/like/triple"))
            .header(header::COOKIE, account.cookie)
            .header(header::ORIGIN, super::WEB_ORIGIN)
            .header(header::REFERER, SeasonLink::Episode(episode).address())
            .header(header::ACCEPT, "application/json")
            .send_form([("ep_id", episode.to_string()), ("csrf", csrf.to_owned())])
            .map_err(http_error)?;
        let result: WireTriple = Envelope::read(response)?.into_data()?;
        Ok(TripleOutcome {
            liked: result.like.is_some_and(Flag::enabled),
            coined: result.coin.is_some_and(Flag::enabled),
            favorited: result.favorite.is_some_and(Flag::enabled),
            coins_added: None,
        })
    }
}

#[derive(Deserialize)]
struct MediaReview {
    media: MediaBinding,
}

#[derive(Deserialize)]
struct MediaBinding {
    season_id: NonZeroU64,
}

#[derive(Deserialize)]
struct WireFollow {
    follow: Option<Flag>,
    follow_status: Option<u8>,
}

#[derive(Deserialize)]
struct WireRelation {
    like: Option<Flag>,
    favorite: Option<Flag>,
    coin_number: Option<u8>,
}

#[derive(Deserialize)]
struct WireTriple {
    like: Option<Flag>,
    favorite: Option<Flag>,
    coin: Option<Flag>,
}

#[derive(Deserialize)]
struct WireSeason {
    season_id: NonZeroU64,
    media_id: Option<u64>,
    title: String,
    subtitle: Option<String>,
    season_title: Option<String>,
    cover: Option<String>,
    evaluate: Option<String>,
    brief: Option<SeasonBrief>,
    up_info: Option<SeasonOwner>,
    areas: Option<Vec<Area>>,
    styles: Option<Vec<String>>,
    rating: Option<Rating>,
    stat: Option<SeasonStats>,
    new_ep: Option<NewEpisode>,
    publish: Option<Publish>,
    release_info: Option<String>,
    seasons: Option<Vec<SeasonChoice>>,
    episodes: Option<Vec<WireEpisode>>,
    section: Option<Vec<WireSection>>,
    #[serde(rename = "type")]
    category: Option<u8>,
}

#[derive(Deserialize)]
struct Area {
    name: String,
}

#[derive(Deserialize)]
struct SeasonBrief {
    content: Option<String>,
}

#[derive(Deserialize)]
struct SeasonOwner {
    uname: Option<String>,
    mid: Option<NonZeroU64>,
    brief: Option<String>,
}

#[derive(Deserialize)]
struct NewEpisode {
    desc: Option<String>,
}

#[derive(Deserialize)]
struct Publish {
    pub_time_show: Option<String>,
}

#[derive(Deserialize)]
struct WireSection {
    title: Option<String>,
    episodes: Option<Vec<WireEpisode>>,
}

#[derive(Deserialize)]
struct WireEpisode {
    id: Option<u64>,
    ep_id: Option<u64>,
    bvid: Option<String>,
    aid: Option<u64>,
    cid: Option<u64>,
    title: Option<String>,
    long_title: Option<String>,
    show_title: Option<String>,
    cover: Option<String>,
    duration: Option<u64>,
    is_view_hide: Option<Flag>,
    #[serde(alias = "label")]
    badge: Option<String>,
    preview_toast: Option<String>,
}

impl WireSeason {
    fn into_season(
        self,
        link: SeasonLink,
        requested: Option<NonZeroU64>,
    ) -> Result<Season, RequestError> {
        let kind = if link.is_course() {
            SeasonKind::Course
        } else if matches!(self.category, Some(2 | 3 | 5 | 7)) {
            SeasonKind::Film
        } else {
            SeasonKind::Anime
        };
        let primary = if kind == SeasonKind::Course {
            "课时"
        } else {
            "正片"
        };
        let groups = std::iter::once(WireSection {
            title: Some(primary.to_owned()),
            episodes: self.episodes,
        })
        .chain(self.section.into_iter().flatten());
        let mut seen = HashSet::new();
        let sections: Vec<_> = groups
            .filter_map(|section| {
                let episodes: Vec<_> = section
                    .episodes?
                    .into_iter()
                    .filter_map(|episode| episode.into_episode(kind))
                    .filter(|episode| seen.insert(episode.id))
                    .collect();
                (!episodes.is_empty()).then(|| EpisodeSection {
                    title: nonempty(section.title).unwrap_or_else(|| "预告与花絮".into()),
                    episodes,
                })
            })
            .collect();
        let selected = sections.iter().enumerate().find_map(|(section, group)| {
            group
                .episodes
                .iter()
                .position(|episode| match requested {
                    Some(id) => episode.id == id,
                    None => episode.bvid.is_some() && episode.cid.is_some(),
                })
                .map(|episode| (section, episode))
        });
        if requested.is_some() && selected.is_none() {
            return Err(RequestError::Unavailable("哔哩哔哩未提供所选分集。".into()));
        }
        Ok(Season {
            id: self.season_id,
            kind,
            media_id: self.media_id.and_then(NonZeroU64::new),
            title: nonempty(self.season_title).unwrap_or(self.title),
            subtitle: nonempty(self.subtitle),
            description: nonempty(self.evaluate)
                .or_else(|| self.brief.and_then(|brief| nonempty(brief.content)))
                .or_else(|| {
                    self.up_info
                        .as_ref()
                        .and_then(|owner| nonempty(owner.brief.clone()))
                })
                .unwrap_or_default(),
            cover: normalized_cover(self.cover),
            areas: self
                .areas
                .unwrap_or_default()
                .into_iter()
                .map(|area| area.name)
                .collect(),
            styles: self.styles.unwrap_or_default(),
            rating: self.rating,
            stats: self.stat.unwrap_or_default(),
            update: self
                .new_ep
                .and_then(|episode| nonempty(episode.desc))
                .or_else(|| nonempty(self.release_info)),
            published: self
                .publish
                .and_then(|publish| nonempty(publish.pub_time_show)),
            seasons: self.seasons.unwrap_or_default(),
            sections,
            selected,
            owner: self.up_info,
        })
    }
}

impl WireEpisode {
    fn into_episode(self, kind: SeasonKind) -> Option<SeasonEpisode> {
        if self.is_view_hide.is_some_and(Flag::enabled) {
            return None;
        }
        let id = self
            .id
            .and_then(NonZeroU64::new)
            .or_else(|| self.ep_id.and_then(NonZeroU64::new))?;
        let aid = self.aid.and_then(NonZeroU64::new);
        let bvid = self
            .bvid
            .as_deref()
            .and_then(Bvid::parse)
            .or_else(|| aid.and_then(Bvid::from_aid));
        let duration = self.duration.unwrap_or_default();
        Some(SeasonEpisode {
            id,
            title: nonempty(self.show_title)
                .or_else(|| nonempty(self.long_title))
                .or_else(|| nonempty(self.title))
                .unwrap_or_else(|| format!("分集 {id}")),
            cover: normalized_cover(self.cover),
            badge: nonempty(self.badge),
            preview: nonempty(self.preview_toast),
            aid,
            bvid,
            cid: self.cid.and_then(NonZeroU64::new),
            duration_ms: if kind == SeasonKind::Course {
                duration.saturating_mul(1000)
            } else {
                duration
            },
        })
    }
}

fn nonempty(text: Option<String>) -> Option<String> {
    text.filter(|text| !text.trim().is_empty())
}

fn normalized_cover(text: Option<String>) -> Option<String> {
    text.as_deref().and_then(image_url).map(Into::into)
}
