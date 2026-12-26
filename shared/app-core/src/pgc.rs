use std::num::{NonZeroU32, NonZeroU64};

use http::HeaderValue;
use url::Url;

use crate::{
    RequestError, SITE, VideoDetail, VideoPart,
    links::{Bvid, VideoId, VideoLink, is_main_host, number, page_path, web_page},
    streams::PlaybackRestriction,
    video::{Relation, TripleOutcome, VideoAccount},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SeasonLink {
    Season(NonZeroU64),
    Episode(NonZeroU64),
    Media(NonZeroU64),
    Course(NonZeroU64),
    Lesson(NonZeroU64),
}

impl SeasonLink {
    pub fn from_short_url(url: &Url) -> Option<Self> {
        let ("b23.tv", path) = web_page(url)? else {
            return None;
        };
        let (prefix, digits) = path.strip_suffix('/').unwrap_or(path).split_at_checked(2)?;
        let id = number(digits)?;
        match prefix {
            "ss" => Some(Self::Season(id)),
            "ep" => Some(Self::Episode(id)),
            _ => None,
        }
    }

    pub fn from_url(url: &Url) -> Option<Self> {
        let (host, path) = web_page(url)?;
        if !is_main_host(host) {
            return None;
        }
        let path = page_path(path.trim_matches('/'));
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PlaybackEpisode {
    Bangumi(NonZeroU64),
    Course { id: NonZeroU64, aid: NonZeroU64 },
}

impl PlaybackEpisode {
    fn link(self) -> SeasonLink {
        match self {
            Self::Bangumi(id) => SeasonLink::Episode(id),
            Self::Course { id, .. } => SeasonLink::Lesson(id),
        }
    }

    pub fn referer(self) -> String {
        self.link().address()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SeasonKind {
    Anime,
    Film,
    Course,
}

pub struct Season {
    pub id: NonZeroU64,
    pub kind: SeasonKind,
    pub category: Option<std::num::NonZeroU8>,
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
    pub resume: Option<SeasonResume>,
    pub viewing: SeasonViewing,
    pub owner: Option<SeasonOwner>,
}

#[derive(Clone, Copy)]
pub struct SeasonResume {
    pub account: Option<NonZeroU64>,
    pub episode: NonZeroU64,
    pub progress: Option<crate::list::Progress>,
}

#[derive(Default)]
pub struct SeasonViewing {
    pub history: crate::list::EpisodeHistory,
    pub earlier_season: bool,
    pub start: Option<std::time::Duration>,
}

impl crate::Application {
    pub fn viewing_season(
        &self,
        link: SeasonLink,
        remember: bool,
        sync: bool,
        follow: Option<crate::pgc_browse::FollowResume>,
        automatic: bool,
    ) -> Result<Season, RequestError> {
        use crate::{accounts::Identity, list::EpisodeHistory};
        let account = self.playback_account()?;
        let mut work = self.seasons().playback_season(link, &account)?;
        if !remember || link.is_course() {
            return Ok(work);
        }
        let uid = self.watch_sync_uid()?;
        let identity = uid.map_or(Identity::Guest, Identity::Saved);
        let Ok(store) = self.playback_reader() else {
            return Ok(work);
        };
        let mut remote = uid
            .filter(|_| sync)
            .and_then(|id| self.latest_watches(id).ok())
            .unwrap_or_default();
        if let Some(watch) = follow.filter(|f| Some(f.account) == uid).and_then(|f| f.watch) {
            remote.seasons.push(watch);
        }
        let mut ids: Vec<_> = work.seasons.iter().map(|choice| choice.id).collect();
        if !ids.contains(&work.id) {
            ids.push(work.id);
        }
        let local = store.season_activity(identity, &ids).unwrap_or_default();
        let mut by_season = std::collections::HashMap::new();
        for entry in local.iter().map(|(entry, _)| entry).chain(&remote.seasons) {
            let slot = by_season.entry(entry.season).or_insert(entry);
            if slot.viewed_at < entry.viewed_at {
                *slot = entry;
            }
        }
        let latest = ids
            .iter()
            .filter_map(|id| by_season.get(id))
            .max_by_key(|entry| entry.viewed_at)
            .map(|entry| entry.season);
        if automatic
            && matches!(link, SeasonLink::Media(_))
            && let Some(id) = latest.filter(|id| *id != work.id)
            && let Ok(other) = self.seasons().playback_season(SeasonLink::Season(id), &account)
            && other.selected.is_some()
        {
            work = other;
        }
        let mut newest = None;
        let mut current = None;
        for (index, choice) in work.seasons.iter_mut().enumerate() {
            if Some(choice.id) == latest {
                newest = Some(index);
            }
            if choice.id == work.id {
                current = Some(index);
            }
            let total = local
                .iter()
                .find(|(entry, _)| entry.season == choice.id)
                .map(|(_, total)| *total);
            let recent = by_season.get(&choice.id);
            choice.progress = recent.and_then(|entry| {
                Some(SeasonProgress {
                    number: entry.number?,
                    total,
                    completed: entry.progress == Some(crate::list::Progress::Completed),
                })
            });
        }
        work.viewing.earlier_season = current.zip(newest).is_some_and(|(a, b)| a < b);
        let allowed = sync || follow.is_some_and(|f| Some(f.account) == uid);
        let history =
            EpisodeHistory::season_sections(&work, identity, store.as_ref(), Some(&remote), allowed, 1)
                .unwrap_or_default();
        work.viewing.history = history;
        if let Some(index) = work.viewing.history.latest()
            && let Some(choice) = work.seasons.iter_mut().find(|choice| choice.id == work.id)
            && let Some(number) = u32::try_from(index + 1).ok().and_then(NonZeroU32::new)
        {
            choice.progress = Some(SeasonProgress {
                number,
                total: work
                    .sections
                    .first()
                    .and_then(|main| NonZeroU32::new(u32::try_from(main.episodes.len()).ok()?)),
                completed: work.viewing.history.status(index) == Some(crate::list::Progress::Completed),
            });
        }
        if automatic && matches!(link, SeasonLink::Season(_) | SeasonLink::Media(_)) {
            work.select_continuation(follow, account.uid);
        }
        if self.watch_sync_uid()? != uid {
            return Err(RequestError::Retryable("观看记录账号已切换，请重新打开作品。".into()));
        }
        Ok(work)
    }
}

impl Season {
    pub fn select_continuation(
        &mut self,
        follow: Option<crate::pgc_browse::FollowResume>,
        playback: Option<NonZeroU64>,
    ) {
        use crate::list::Continuation;
        let Some(main) = self.sections.first().filter(|group| group.title == "正片") else {
            return;
        };
        let mut target = self.viewing.history.continuation();
        if target == Continuation::First {
            if let Some(follow) = follow {
                self.viewing.start = follow.select(self, playback);
            }
            return;
        }
        if let Continuation::Resume { index, position, .. } = target
            && main.episodes.get(index).is_some_and(|ep| {
                ep.duration_ms > 0 && position.as_millis() > u128::from(ep.duration_ms)
            })
        {
            target = Continuation::Next(index);
        }
        let Some(episode) = main.episodes.get(target.index()) else {
            return;
        };
        if episode.bvid.is_none() || episode.cid.is_none() || episode.preview.is_some() {
            return;
        }
        self.selected = Some((0, target.index()));
        self.viewing.start = target.position();
    }
}

pub struct SeasonOwner {
    pub name: Option<String>,
    pub id: Option<NonZeroU64>,
}

#[derive(Clone, Copy)]
pub struct SeasonProgress {
    pub number: NonZeroU32,
    pub total: Option<NonZeroU32>,
    pub completed: bool,
}

pub struct SeasonChoice {
    pub progress: Option<SeasonProgress>,
    pub id: NonZeroU64,
    pub title: String,
}

#[derive(Debug, PartialEq)]
pub struct RelatedSeason {
    pub season_id: NonZeroU64,
    pub title: String,
    pub cover: Option<String>,
    pub rating_score: Option<f32>,
    pub badge: Option<String>,
    pub subtitle: Option<String>,
    pub stat: Option<RelatedSeasonStat>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelatedSeasonStat {
    Views(u64),
    Followers(u64),
}

#[derive(Clone, Copy)]
pub struct Rating {
    pub score: f32,
    pub count: Option<u64>,
}

#[derive(Default)]
pub struct SeasonStats {
    pub views: Option<u64>,
    pub danmakus: Option<u64>,
    pub follow_text: Option<String>,
}

impl SeasonChoice {
    pub fn progress_label(&self) -> Option<String> {
        let SeasonProgress { number, total, completed } = self.progress?;
        Some(match total {
            Some(total) if completed && total == number => "已看完".into(),
            Some(total) => format!("{number}/{total} 集"),
            None => format!("看到第 {number} 集"),
        })
    }
}

impl Season {
    pub fn can_advance(&self) -> bool {
        let Some((0, index)) = self.selected else {
            return false;
        };
        self.sections
            .first()
            .filter(|group| group.title == "正片")
            .and_then(|group| group.episodes.get(index))
            .is_some_and(|ep| {
                ep.bvid.is_some() && ep.cid.is_some() && ep.preview.is_none() && ep.restriction.is_none()
            })
    }

    pub fn next_season(&self, episode: NonZeroU64) -> Option<&SeasonChoice> {
        if self.kind == SeasonKind::Course
            || self.sections.first()?.title != "正片"
            || self.sections.first()?.episodes.last()?.id != episode
        {
            return None;
        }
        let current = self.seasons.iter().position(|choice| choice.id == self.id)?;
        let next = self.seasons.get(current + 1)?;
        let (title, number) = season_number(&self.seasons[current].title)?;
        let (next_title, next_number) = season_number(&next.title)?;
        (title == next_title && number.checked_add(1)? == next_number && next.id != self.id)
            .then_some(next)
    }

    pub fn entry(&self, episode: NonZeroU64) -> Option<crate::history::SeasonEntry> {
        let section = self.sections.first().filter(|group| group.title == "正片")?;
        let index = section.episodes.iter().position(|item| item.id == episode)?;
        Some(crate::history::SeasonEntry {
            season: self.id,
            episode,
            number: NonZeroU32::new(u32::try_from(index + 1).ok()?)?,
            total: NonZeroU32::new(u32::try_from(section.episodes.len()).ok()?)?,
        })
    }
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
    pub restriction: Option<PlaybackRestriction>,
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
            SeasonKind::Course => Some(PlaybackEpisode::Course { id: self.id, aid: self.aid? }),
            _ => Some(PlaybackEpisode::Bangumi(self.id)),
        }
    }

    pub fn detail(&self, season: &Season) -> Option<VideoDetail> {
        let owner = season.owner.as_ref();
        Some(VideoDetail {
            bvid: self.bvid.clone()?,
            aid: self.aid,
            title: self.title.clone(),
            owner: owner.and_then(|owner| owner.name.clone()).unwrap_or_default(),
            owner_id: owner.and_then(|owner| owner.id),
            owner_avatar: None,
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
                    duration: (self.duration_ms > 0)
                        .then(|| std::time::Duration::from_millis(self.duration_ms)),
                })
                .collect(),
            playback: self.cid.map(|_| ()).ok_or("哔哩哔哩未提供此分集的播放地址。"),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
}

pub trait SeasonCatalog {
    fn playback_season(
        &self,
        link: SeasonLink,
        account: &crate::accounts::PlaybackAccount,
    ) -> Result<Season, RequestError> {
        let mut work = self.season(link, account.cookie.as_ref())?;
        if let Some(resume) = &mut work.resume {
            resume.account = account.uid;
        }
        Ok(work)
    }

    fn season(&self, link: SeasonLink, cookie: Option<&HeaderValue>) -> Result<Season, RequestError>;

    fn related_seasons(
        &self,
        season_id: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<RelatedSeason>, RequestError>;
}

pub trait Seasons: SeasonCatalog {
    fn season_follow(
        &self,
        season: NonZeroU64,
        account: &VideoAccount<'_>,
    ) -> Result<FollowStatus, RequestError>;

    fn set_season_follow(
        &self,
        season: NonZeroU64,
        previous: FollowStatus,
        next: FollowStatus,
        account: &VideoAccount<'_>,
    ) -> Result<(), RequestError>;

    fn season_episode_relation(
        &self,
        episode: NonZeroU64,
        account: &VideoAccount<'_>,
    ) -> Result<Relation, RequestError>;

    fn triple_season_episode(
        &self,
        episode: NonZeroU64,
        account: &VideoAccount<'_>,
    ) -> Result<TripleOutcome, RequestError>;
}

fn season_number(title: &str) -> Option<(&str, u32)> {
    let (name, number) = title.trim().strip_suffix('季')?.rsplit_once('第')?;
    let number = match number.trim() {
        "一" => 1,
        "二" => 2,
        "三" => 3,
        "四" => 4,
        "五" => 5,
        "六" => 6,
        "七" => 7,
        "八" => 8,
        "九" => 9,
        "十" => 10,
        value => value.parse::<NonZeroU32>().ok()?.get(),
    };
    Some((name.trim(), number))
}
