use std::{collections::HashSet, num::NonZeroU64};

pub(super) use app_core::pgc::*;
use app_core::{
    streams::PlaybackRestriction,
    video::{Relation, TripleOutcome, VideoAccount, Vote},
};
use http::{HeaderValue, header};
use serde::{Deserialize, de::IgnoredAny};

use super::{API, Api, Envelope, Flag, RequestError, http_error, image_url, links::Bvid};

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
struct WireRecommendations {
    season: Option<Vec<WireRelatedSeason>>,
    relates: Option<Vec<IgnoredAny>>,
}

#[derive(Deserialize)]
struct WireRelatedSeason {
    season_id: Option<serde_json::Value>,
    title: Option<String>,
    cover: Option<String>,
    rating: Option<WireRelatedRating>,
    badge: Option<String>,
    badge_info: Option<WireBadge>,
    subtitle: Option<String>,
    new_ep: Option<WireRelatedEpisode>,
    stat: Option<WireRelatedStats>,
}

#[derive(Deserialize)]
struct WireRelatedRating {
    score: Option<f32>,
}

#[derive(Deserialize)]
struct WireBadge {
    text: Option<String>,
}

#[derive(Deserialize)]
struct WireRelatedEpisode {
    index_show: Option<String>,
}

#[derive(Deserialize)]
struct WireRelatedStats {
    view: Option<u64>,
    follow: Option<u64>,
}

impl WireRecommendations {
    fn into_seasons(self, current: NonZeroU64) -> Result<Vec<RelatedSeason>, RequestError> {
        let Some(seasons) = self.season else {
            return if self.relates.is_some() {
                Ok(Vec::new())
            } else {
                Err(RequestError::InvalidResponse("哔哩哔哩未返回相关推荐列表。".into()))
            };
        };
        let mut seen = HashSet::from([current]);
        Ok(seasons
            .into_iter()
            .filter_map(WireRelatedSeason::into_season)
            .filter(|season| seen.insert(season.season_id))
            .collect())
    }
}

impl WireRelatedSeason {
    fn into_season(self) -> Option<RelatedSeason> {
        let id = self.season_id?;
        let season_id = NonZeroU64::new(id.as_u64().or_else(|| id.as_str()?.parse().ok())?)?;
        let clean = |text: Option<String>| {
            text.and_then(|text| {
                let text = text.trim();
                (!text.is_empty()).then(|| text.to_owned())
            })
        };
        Some(RelatedSeason {
            season_id,
            title: clean(self.title)?,
            cover: normalized_cover(clean(self.cover)),
            rating_score: self
                .rating
                .and_then(|rating| rating.score)
                .filter(|score| *score > 0. && *score <= 10.),
            badge: clean(self.badge).or_else(|| clean(self.badge_info?.text)),
            subtitle: clean(self.subtitle).or_else(|| clean(self.new_ep?.index_show)),
            stat: self.stat.and_then(|stat| {
                stat.view
                    .filter(|&views| views > 0)
                    .map(RelatedSeasonStat::Views)
                    .or_else(|| stat.follow.map(RelatedSeasonStat::Followers))
            }),
        })
    }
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
    up_info: Option<WireOwner>,
    areas: Option<Vec<Area>>,
    styles: Option<Vec<String>>,
    rating: Option<WireRating>,
    stat: Option<WireStats>,
    new_ep: Option<NewEpisode>,
    publish: Option<Publish>,
    release_info: Option<String>,
    user_status: Option<WireAreaAccess>,
    seasons: Option<Vec<WireSeasonChoice>>,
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
struct WireOwner {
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
    rights: Option<WireAreaAccess>,
}

#[derive(Deserialize)]
struct WireAreaAccess {
    area_limit: Option<serde_json::Value>,
    progress: Option<WireSeasonResume>,
}

#[derive(Deserialize)]
struct WireSeasonResume {
    last_ep_id: Option<u64>,
    last_time: Option<i64>,
}

impl WireAreaAccess {
    fn resume(self) -> Option<SeasonResume> {
        let progress = self.progress?;
        Some(SeasonResume {
            account: None,
            episode: NonZeroU64::new(progress.last_ep_id?)?,
            progress: super::list::progress(progress.last_time),
        })
    }

    fn is_limited(&self) -> bool {
        self.area_limit
            .as_ref()
            .is_some_and(|flag| flag.as_bool() == Some(true) || flag.as_u64() == Some(1))
    }
}

fn episode_restriction(badge: Option<&str>, area_limited: bool) -> Option<PlaybackRestriction> {
    if area_limited {
        return Some(PlaybackRestriction::Region);
    }
    match badge.map(str::trim)? {
        "抢先" | "抢先看" | "会员抢先" | "会员抢先看" | "大会员抢先" | "大会员抢先看" => {
            Some(PlaybackRestriction::EarlyAccess)
        }
        "会员" | "大会员" | "会员专享" | "大会员专享" => {
            Some(PlaybackRestriction::Membership)
        }
        "付费" | "单集付费" | "付费观看" | "单独购买" => {
            Some(PlaybackRestriction::Purchase)
        }
        _ => None,
    }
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
        let area_limited = self.user_status.as_ref().is_some_and(WireAreaAccess::is_limited);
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
                    .filter_map(|episode| episode.into_episode(kind, area_limited))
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
            category: self.category.and_then(std::num::NonZeroU8::new),
            media_id: self.media_id.and_then(NonZeroU64::new),
            title: nonempty(self.season_title).unwrap_or(self.title),
            subtitle: nonempty(self.subtitle),
            description: nonempty(self.evaluate)
                .or_else(|| self.brief.and_then(|brief| nonempty(brief.content)))
                .or_else(|| self.up_info.as_ref().and_then(|owner| nonempty(owner.brief.clone())))
                .unwrap_or_default(),
            cover: normalized_cover(self.cover),
            areas: self
                .areas
                .unwrap_or_default()
                .into_iter()
                .map(|area| area.name)
                .collect(),
            styles: self.styles.unwrap_or_default(),
            rating: self
                .rating
                .map(|rating| Rating { score: rating.score, count: rating.count }),
            stats: self.stat.map_or_else(SeasonStats::default, |stats| SeasonStats {
                views: stats.views,
                danmakus: stats.danmakus,
                follow_text: stats.follow_text,
            }),
            update: self
                .new_ep
                .and_then(|episode| nonempty(episode.desc))
                .or_else(|| nonempty(self.release_info)),
            published: self.publish.and_then(|publish| nonempty(publish.pub_time_show)),
            seasons: self
                .seasons
                .into_iter()
                .flatten()
                .map(|choice| SeasonChoice {
                    id: choice.season_id,
                    title: choice.season_title,
                    progress: None,
                })
                .collect(),
            sections,
            selected,
            viewing: Default::default(),
            resume: self.user_status.and_then(WireAreaAccess::resume),
            owner: self
                .up_info
                .map(|owner| SeasonOwner { id: owner.mid, name: owner.uname }),
        })
    }
}

impl WireEpisode {
    fn into_episode(self, kind: SeasonKind, area_limited: bool) -> Option<SeasonEpisode> {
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
            restriction: episode_restriction(
                self.badge.as_deref(),
                area_limited || self.rights.as_ref().is_some_and(WireAreaAccess::is_limited),
            ),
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

#[derive(Deserialize)]
pub(super) struct SeasonStatus {
    season_id: NonZeroU64,
    user_status: Option<WireAreaAccess>,
}

impl SeasonStatus {
    pub(super) fn progress(
        self,
        target: app_core::watch_sync::SeasonWatch,
    ) -> Result<Option<app_core::list::Progress>, RequestError> {
        use app_core::list::Progress;

        if self.season_id != target.season {
            return Err(RequestError::InvalidResponse("哔哩哔哩返回了其他季度的观看进度。".into()));
        }
        let progress = self
            .user_status
            .and_then(WireAreaAccess::resume)
            .filter(|resume| resume.episode == target.episode)
            .and_then(|resume| resume.progress);
        Ok(match progress {
            Some(Progress::Elapsed(time))
                if !time.is_zero() && time.as_secs() == target.duration.as_secs() =>
            {
                Some(Progress::Completed)
            }
            _ => progress,
        })
    }
}

impl SeasonCatalog for Api {
    fn season(&self, link: SeasonLink, cookie: Option<&HeaderValue>) -> Result<Season, RequestError> {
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
        let wire: WireSeason =
            self.authenticated_get(API, endpoint, &link.address(), &[(key, &id.to_string())], cookie)?;
        if !episode && wire.season_id != id {
            return Err(RequestError::Retryable("哔哩哔哩返回了其他作品的详情。".into()));
        }
        wire.into_season(link, episode.then_some(id))
    }

    fn related_seasons(
        &self,
        season_id: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<RelatedSeason>, RequestError> {
        let wire: WireRecommendations = self.authenticated_get(
            API,
            "/pgc/season/web/related/recommend",
            &SeasonLink::Season(season_id).address(),
            &[("season_id", &season_id.to_string())],
            cookie,
        )?;
        wire.into_seasons(season_id)
    }
}

impl Seasons for Api {
    fn season_follow(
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

    fn set_season_follow(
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
                fields.push(("status", follow_code(next).to_string()));
                "/pgc/web/follow/status/update"
            }
        };
        self.web_post(endpoint, account.cookie, account.csrf.unwrap_or_default(), fields, [])
    }

    fn season_episode_relation(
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

    fn triple_season_episode(
        &self,
        episode: NonZeroU64,
        account: &VideoAccount<'_>,
    ) -> Result<TripleOutcome, RequestError> {
        let csrf = account
            .csrf
            .filter(|value| !value.is_empty())
            .ok_or_else(|| RequestError::Unavailable("当前登录缺少 CSRF 凭据，请重新登录。".into()))?;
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

pub(super) fn follow_code(status: FollowStatus) -> u8 {
    match status {
        FollowStatus::Unfollowed => 0,
        FollowStatus::Plan => 1,
        FollowStatus::Watching => 2,
        FollowStatus::Finished => 3,
    }
}

#[derive(Deserialize)]
struct WireRating {
    score: f32,
    count: Option<u64>,
}

#[derive(Deserialize)]
struct WireStats {
    #[serde(alias = "play")]
    views: Option<u64>,
    danmakus: Option<u64>,
    follow_text: Option<String>,
}

#[derive(Deserialize)]
struct WireSeasonChoice {
    season_id: NonZeroU64,
    season_title: String,
}

#[cfg(test)]
mod entitlement_tests {
    use super::*;

    #[test]
    fn completed_season_resume_is_distinct_from_starting_at_zero() {
        use app_core::list::Progress;
        for (time, expected) in [
            (-1, Progress::Completed),
            (0, Progress::Elapsed(std::time::Duration::ZERO)),
        ] {
            let wire: WireSeason = serde_json::from_value(serde_json::json!({
                "season_id": 1, "title": "作品", "episodes": [],
                "user_status": {"progress": {"last_ep_id": 21, "last_time": time}}
            }))
            .unwrap();
            let work = wire.into_season(SeasonLink::Season(NonZeroU64::MIN), None).unwrap();
            assert_eq!(work.resume.unwrap().progress, Some(expected));
        }
    }

    #[test]
    fn area_limit_accepts_boolean_flags_not_rights_masks() {
        let restricted = |area_limit| {
            serde_json::from_value::<WireAreaAccess>(serde_json::json!({"area_limit": area_limit}))
                .unwrap()
                .is_limited()
        };
        assert!(!restricted(328));
        assert!(!restricted(0));
        assert!(restricted(1));
        assert_eq!(
            episode_restriction(Some("大会员抢先看"), false),
            Some(PlaybackRestriction::EarlyAccess)
        );
        assert_eq!(
            episode_restriction(Some("单集付费"), false),
            Some(PlaybackRestriction::Purchase)
        );
        assert_eq!(episode_restriction(Some("会员"), true), Some(PlaybackRestriction::Region));
        assert_eq!(episode_restriction(Some("会员画质"), false), None);
    }
}

#[cfg(test)]
mod recommendation_tests {
    use super::*;
    use serde_json::{Value, json};

    fn recommendations(payload: Value) -> Result<Vec<RelatedSeason>, RequestError> {
        serde_json::from_value::<WireRecommendations>(payload)
            .map_err(|error| http_error(error.into()))?
            .into_seasons(NonZeroU64::MIN)
    }

    #[test]
    fn maps_related_seasons_in_order_without_invalid_current_or_duplicate_ids() {
        let rows = recommendations(json!({
            "relates": [{"item_id": 123, "type_name": "漫画"}],
            "season": [
                {"season_id": 0, "title": "Zero"},
                {"season_id": 1, "title": "Current"},
                {"season_id": -2, "title": "Negative"},
                {"season_id": "bad", "title": "Invalid"},
                {"season_id": 2, "title": "  推荐番剧  ",
                    "cover": " //i0.hdslb.com/bfs/bangumi/poster.jpg ",
                    "rating": {"score": 9.7, "count": 1234}, "badge": " ",
                    "badge_info": {"text": " 出品 "}, "subtitle": " 看点 ",
                    "stat": {"view": 140000, "follow": 6000}},
                {"season_id": 2, "title": "Duplicate"},
                {"season_id": 3, "title": " "},
                {"season_id": "4", "title": "相关影视", "cover": "file:///invalid",
                    "rating": {"score": 11}, "new_ep": {"index_show": "全1集"},
                    "stat": {"view": 0, "follow": 4000}}
            ]
        }))
        .unwrap();
        assert_eq!(
            rows,
            [
                RelatedSeason {
                    season_id: NonZeroU64::new(2).unwrap(),
                    title: "推荐番剧".into(),
                    cover: Some("https://i0.hdslb.com/bfs/bangumi/poster.jpg".into()),
                    rating_score: Some(9.7),
                    badge: Some("出品".into()),
                    subtitle: Some("看点".into()),
                    stat: Some(RelatedSeasonStat::Views(140000)),
                },
                RelatedSeason {
                    season_id: NonZeroU64::new(4).unwrap(),
                    title: "相关影视".into(),
                    cover: None,
                    rating_score: None,
                    badge: None,
                    subtitle: Some("全1集".into()),
                    stat: Some(RelatedSeasonStat::Followers(4000)),
                },
            ]
        );
    }

    #[test]
    fn distinguishes_empty_seasons_from_an_unrecognized_response() {
        for payload in [json!({"season": []}), json!({"relates": []})] {
            assert!(recommendations(payload).unwrap().is_empty());
        }
        for payload in [json!({}), json!({"season": {}, "relates": []})] {
            assert!(matches!(recommendations(payload), Err(RequestError::InvalidResponse(_))));
        }
    }
}
