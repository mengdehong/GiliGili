use std::{
    collections::HashMap,
    num::{NonZeroU32, NonZeroU64},
};

use app_core::{
    Application, RequestError, VideoDetail,
    accounts::{Identity, PlaybackAccount, Purpose},
    network::ReadContext,
    pgc::{FollowStatus, Season, SeasonEpisode, SeasonLink},
    pgc_browse::{
        BrowseKind, CardPage, FollowChange, FollowFilter, FollowLibrary, FollowResume, FollowSort,
        IndexCategory, IndexFilters, IndexPageSnapshot, PgcCard,
    },
    snapshots::{self, SnapshotLoad},
    streams::{CatalogRequest, StreamCatalog},
    video::VideoIdentity,
};
use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Clone, PartialEq, Eq)]
pub struct FollowMeta {
    pub kind: BrowseKind,
    pub season: NonZeroU64,
    pub status: FollowStatus,
    pub meta: Option<String>,
    pub progress: String,
    pub has_update: bool,
    pub resume: Option<FollowResume>,
}

pub type FollowMap = HashMap<String, FollowMeta>;

#[derive(Clone, Serialize, Deserialize)]
pub struct Page {
    pub items: Vec<PgcCard>,
    pub next: Option<NonZeroU32>,
}

fn page(result: CardPage, number: NonZeroU32) -> Result<Page, RequestError> {
    let next =
        if result.has_next {
            Some(number.checked_add(1).ok_or_else(|| {
                RequestError::InvalidResponse("番剧影视分页位置超出范围。".into())
            })?)
        } else {
            None
        };
    Ok(Page {
        items: result.cards,
        next,
    })
}

pub fn recommendations(
    app: &Application,
    kind: BrowseKind,
    number: NonZeroU32,
) -> Result<Page, RequestError> {
    let cookie = app.search_cookie(false)?;
    page(
        app.season_directory()
            .pgc_recommendations(kind, number, cookie.as_ref())?,
        number,
    )
}

#[derive(PartialEq, Eq)]
pub struct RecentAnime {
    pub id: NonZeroU64,
    pub title: String,
    pub cover: Option<String>,
    pub badge: Option<String>,
    pub progress: String,
    pub has_update: bool,
    pub completion_pct: Option<u8>,
    pub resume: FollowResume,
}

fn load_follow_library(
    app: &Application,
    kind: BrowseKind,
    refresh: bool,
) -> Result<Option<(NonZeroU64, FollowLibrary, bool)>, RequestError> {
    let Some(identity) = VideoIdentity::selected(app)? else {
        return Ok(None);
    };
    let uid = identity.mid();
    let key = snapshots::follows(kind, uid);
    let mode = if refresh {
        SnapshotLoad::Refresh
    } else {
        SnapshotLoad::Open
    };
    let (cached, stale) = mode.plan(|| {
        key.read(app.snapshots())
            .and_then(|library| (library.account == uid).then_some(library))
    });
    if let Some(library) = cached {
        return Ok(Some((uid, library, stale)));
    }
    let context = ReadContext::current();
    let directory = app.season_directory();
    let account = identity.account();
    let revision = app.snapshots().revision();
    let Some(library) =
        FollowLibrary::load_with_history(directory, kind, &account, FollowFilter::All, || {
            context.cancelled()
        })?
    else {
        return Ok(None);
    };
    let complete = library.history_error.is_none();
    app.verify_reader(Purpose::Main, Identity::Saved(uid))?;
    if complete
        && key.write_at(app.snapshots(), revision, &library) != snapshots::SnapshotWrite::Skipped
    {
        snapshots::recent_follows(kind, uid).remove(app.snapshots());
    }
    Ok(Some((uid, library, false)))
}

fn recent_from_library(
    uid: NonZeroU64,
    kind: BrowseKind,
    library: &FollowLibrary,
) -> Vec<RecentAnime> {
    library
        .continue_watching()
        .into_iter()
        .map(|item| {
            let has_update = item.has_update();
            RecentAnime {
                id: item.id,
                title: item.card.title.clone(),
                cover: item.card.cover.clone(),
                badge: if has_update {
                    Some("有更新".into())
                } else {
                    item.card.badge.clone()
                },
                progress: ui_model::format::compact_follow_details(item, kind),
                has_update,
                completion_pct: item
                    .completion()
                    .map(|fraction| (fraction.clamp(0., 1.) * 100.).round() as u8),
                resume: item.resume(uid),
            }
        })
        .collect()
}

pub fn cached_recent_follows(
    app: &Application,
    kind: BrowseKind,
) -> Result<(Option<Vec<RecentAnime>>, bool), RequestError> {
    let Some(identity) = VideoIdentity::selected(app)? else {
        return Ok((Some(Vec::new()), false));
    };
    let uid = identity.mid();
    let (cached, refresh) = SnapshotLoad::Open.plan(|| {
        let read = |key: snapshots::Snapshot<FollowLibrary>| {
            key.read(app.snapshots())
                .and_then(|library| (library.account == uid).then_some(library))
        };
        match read(snapshots::recent_follows(kind, uid)) {
            snapshots::SnapshotLookup::Miss => read(snapshots::follows(kind, uid)),
            recent => recent,
        }
    });
    Ok((
        cached.map(|library| recent_from_library(uid, kind, &library)),
        refresh,
    ))
}

pub fn recent_follows(
    app: &Application,
    kind: BrowseKind,
    refresh: bool,
) -> Result<Vec<RecentAnime>, RequestError> {
    if !refresh && let (Some(items), _) = cached_recent_follows(app, kind)? {
        return Ok(items);
    }
    let Some(identity) = VideoIdentity::selected(app)? else {
        return Ok(vec![]);
    };
    let uid = identity.mid();
    let context = ReadContext::current();
    let revision = app.snapshots().revision();
    let Some(library) =
        FollowLibrary::load_recent(app.season_directory(), kind, &identity.account(), || {
            context.cancelled()
        })?
    else {
        return Ok(vec![]);
    };
    app.verify_reader(Purpose::Main, Identity::Saved(uid))?;
    if library.history_error.is_none() && !context.cancelled() {
        snapshots::recent_follows(kind, uid).write_at(app.snapshots(), revision, &library);
    }
    Ok(recent_from_library(uid, kind, &library))
}

pub(crate) struct FollowListing {
    pub cards: Vec<crate::catalog::Card>,
    pub follows: FollowMap,
    pub total: usize,
    pub identity: Identity,
    pub stale: bool,
}

pub(crate) fn following(
    app: &Application,
    kind: BrowseKind,
    filter: FollowFilter,
    updates_only: bool,
    sort: FollowSort,
    refresh: bool,
) -> Result<FollowListing, RequestError> {
    let Some((uid, library, stale)) = load_follow_library(app, kind, refresh)? else {
        return Err(RequestError::SignIn("请登录并选择主账号".into()));
    };
    let total = library.items.len();
    let mut follows = FollowMap::new();
    let mut cards = Vec::new();
    for item in library.select(filter, updates_only, sort) {
        let has_update = item.has_update();
        let progress = ui_model::format::follow_progress_label(item, kind);
        let target = crate::catalog::Target::Series(item.card.target);
        let key = target.key();
        let meta = item.meta.clone().or_else(|| {
            item.card
                .details
                .first()
                .filter(|detail| *detail != &progress)
                .cloned()
        });
        follows.insert(
            key,
            FollowMeta {
                kind,
                season: item.id,
                status: item.status,
                meta: meta.clone(),
                progress: progress.clone(),
                has_update,
                resume: Some(item.resume(uid)),
            },
        );
        let owner = if has_update {
            format!("有更新 · {progress}")
        } else {
            progress
        };
        let badge = if has_update {
            Some("有更新".into())
        } else {
            item.card.badge.clone()
        };
        cards.push(crate::catalog::Card {
            target,
            title: item.card.title.clone(),
            owner,
            badge,
            cover: item.card.cover.clone(),
            duration: None,
            views: None,
            document: None,
            post: None,
            published: None,
            owner_id: None,
            danmaku: None,
            viewed_at: None,
            history_key: None,
            progress: None,
        });
    }
    Ok(FollowListing {
        cards,
        follows,
        total,
        identity: Identity::Saved(uid),
        stale,
    })
}

pub fn set_follow_status(
    app: &Application,
    kind: BrowseKind,
    season: NonZeroU64,
    previous: FollowStatus,
    next: FollowStatus,
) -> Result<(), RequestError> {
    let user = VideoIdentity::required(app)?;
    let uid = user.mid();
    app.seasons()
        .set_season_follow(season, previous, next, &user.account())?;
    app.verify_reader(Purpose::Main, Identity::Saved(uid))?;
    FollowChange::new(uid, season, next, Some(kind))
        .write_through(app.snapshots(), app.snapshots().revision());
    Ok(())
}

fn pgc_reader(app: &Application) -> Option<NonZeroU64> {
    match app
        .accounts()
        .ok()?
        .selected(Purpose::Recommendations)
        .ok()?
    {
        Identity::Saved(uid) => Some(uid),
        Identity::Guest => None,
    }
}

pub fn index_filters(
    app: &Application,
    category: IndexCategory,
) -> Result<IndexFilters, RequestError> {
    index_filters_with_mode(app, category, SnapshotLoad::Open).map(|(filters, _)| filters)
}

pub fn index_filters_with_mode(
    app: &Application,
    category: IndexCategory,
    mode: SnapshotLoad,
) -> Result<(IndexFilters, bool), RequestError> {
    let uid = pgc_reader(app);
    let snapshot = snapshots::index_filters(category).for_reader(uid);
    let revision = app.snapshots().revision();
    let (cached, refresh) = mode.plan(|| snapshot.read(app.snapshots()));
    if let Some(filters) = cached {
        return Ok((filters, refresh));
    }
    let cookie = app.search_cookie(false)?;
    let filters = app
        .season_directory()
        .pgc_index_filters(category, cookie.as_ref())?;
    if pgc_reader(app) == uid {
        snapshot.write_at(app.snapshots(), revision, &filters);
    }
    Ok((filters, false))
}

pub fn index_page(
    app: &Application,
    category: IndexCategory,
    filters: &IndexFilters,
    number: NonZeroU32,
) -> Result<Page, RequestError> {
    index_page_with_mode(app, category, filters, number, SnapshotLoad::Open).map(|(page, _)| page)
}

pub fn index_page_with_mode(
    app: &Application,
    category: IndexCategory,
    filters: &IndexFilters,
    number: NonZeroU32,
    mode: SnapshotLoad,
) -> Result<(Page, bool), RequestError> {
    let cacheable = number == NonZeroU32::MIN && filters.is_default();
    let uid = cacheable.then(|| pgc_reader(app)).flatten();
    let snapshot = snapshots::index_page(category).for_reader(uid);
    let revision = app.snapshots().revision();
    if cacheable {
        let (cached, refresh) = mode.plan(|| {
            snapshot
                .read(app.snapshots())
                .and_then(|entry| entry.for_query(filters))
        });
        if let Some(cached) = cached {
            return Ok((page(cached, number)?, refresh));
        }
    }
    let cookie = app.search_cookie(false)?;
    let raw = app
        .season_directory()
        .pgc_index_page(category, filters, number, cookie.as_ref())?;
    if cacheable && pgc_reader(app) == uid {
        snapshot.write_at(
            app.snapshots(),
            revision,
            &IndexPageSnapshot::new(filters.clone(), raw.clone()),
        );
    }
    Ok((page(raw, number)?, false))
}

pub fn direct(input: &str) -> Option<SeasonLink> {
    let input = input.trim();
    if let Ok(url) = Url::parse(input) {
        SeasonLink::from_url(&url).or_else(|| SeasonLink::from_short_url(&url))
    } else if input.starts_with("ep") || input.starts_with("ss") {
        SeasonLink::from_url(
            &Url::parse(&format!("https://www.bilibili.com/bangumi/play/{input}")).ok()?,
        )
    } else {
        None
    }
}

pub fn selected(season: &Season) -> Option<&SeasonEpisode> {
    let (section, index) = season.selected?;
    season.sections.get(section)?.episodes.get(index)
}

pub fn episode(season: &Season, id: NonZeroU64) -> Result<&SeasonEpisode, RequestError> {
    season
        .sections
        .iter()
        .flat_map(|section| &section.episodes)
        .find(|episode| episode.id == id)
        .ok_or_else(|| RequestError::Unavailable("此作品中没有所选分集，请刷新后重试。".into()))
}

pub fn reviews(
    app: &Application,
    media_id: NonZeroU64,
    kind: app_core::pgc_reviews::ReviewKind,
    sort: app_core::pgc_reviews::ReviewSort,
    cursor: Option<app_core::pgc_reviews::ReviewCursor>,
) -> Result<app_core::pgc_reviews::ReviewPage, RequestError> {
    let viewer = VideoIdentity::selected(app)?;
    let page = app.reviews().pgc_reviews(
        media_id,
        kind,
        sort,
        cursor.as_ref(),
        viewer.as_ref().map(|v| v.account().cookie),
    )?;
    app.verify_reader(
        Purpose::Main,
        viewer
            .as_ref()
            .map_or(Identity::Guest, |v| Identity::Saved(v.mid())),
    )?;
    Ok(page)
}

pub fn own_short_review(
    app: &Application,
    media_id: NonZeroU64,
) -> Result<Option<app_core::pgc_reviews::OwnShortReview>, RequestError> {
    let viewer = VideoIdentity::required(app)?;
    let review = app
        .reviews()
        .own_pgc_short_review(media_id, viewer.account().cookie)?;
    app.verify_reader(Purpose::Main, Identity::Saved(viewer.mid()))?;
    Ok(review)
}

pub fn submit_short_review(
    app: &Application,
    media_id: NonZeroU64,
    action: app_core::pgc_reviews::ShortReviewAction,
    score: app_core::pgc_reviews::ReviewScore,
    content: String,
) -> Result<Option<app_core::pgc_reviews::OwnShortReview>, RequestError> {
    if content.chars().count() > app_core::pgc_reviews::SHORT_REVIEW_LIMIT {
        return Err(RequestError::Unavailable(format!(
            "短评不能超过 {} 个字。",
            app_core::pgc_reviews::SHORT_REVIEW_LIMIT
        )));
    }
    let viewer = VideoIdentity::required(app)?;
    let account = viewer.account();
    let csrf = account.csrf()?;
    app.reviews()
        .submit_pgc_short_review(media_id, action, score, content, account.cookie, csrf)
}

pub fn related(
    app: &Application,
    season: NonZeroU64,
) -> Result<crate::catalog::Page, RequestError> {
    use crate::catalog::{Card, Target};
    let account = app.playback_account()?;
    let cards = app
        .seasons()
        .related_seasons(season, account.cookie.as_ref())?;
    app.verify_reader(
        Purpose::Playback,
        account.uid.map_or(Identity::Guest, Identity::Saved),
    )?;
    Ok(crate::catalog::Page {
        items: cards
            .into_iter()
            .filter(|item| item.season_id != season)
            .map(|item| Card {
                target: Target::Series(SeasonLink::Season(item.season_id)),
                title: item.title,
                cover: item.cover,
                owner: item.subtitle.unwrap_or_default(),
                badge: item
                    .rating_score
                    .map(|score| format!("{score:.1} 分"))
                    .or(item.badge),
                views: match item.stat {
                    Some(app_core::pgc::RelatedSeasonStat::Views(n)) => Some(n),
                    _ => None,
                },
                document: None,
                post: None,
                published: None,
                owner_id: None,
                danmaku: None,
                viewed_at: None,
                history_key: None,
                progress: None,
                duration: None,
            })
            .collect(),
        next: None,
    })
}

pub fn episode_detail(season: &Season, id: NonZeroU64) -> Result<VideoDetail, RequestError> {
    episode(season, id)?
        .detail(season)
        .ok_or_else(|| RequestError::Unavailable("哔哩哔哩未提供此分集的视频标识。".into()))
}

fn request(
    season: &Season,
    id: NonZeroU64,
    account: PlaybackAccount,
) -> Result<CatalogRequest, RequestError> {
    let episode = episode(season, id)?;
    Ok(CatalogRequest {
        bvid: episode
            .bvid
            .clone()
            .ok_or_else(|| RequestError::Unavailable("哔哩哔哩未提供此分集的视频标识。".into()))?,
        cid: episode
            .cid
            .ok_or_else(|| RequestError::Unavailable("哔哩哔哩未提供此分集的播放标识。".into()))?,
        episode: episode.playback(season.kind),
        episode_restriction: episode.restriction,
        account,
        translation: None,
    })
}

pub fn streams(
    app: &Application,
    season: &Season,
    id: NonZeroU64,
) -> Result<StreamCatalog, RequestError> {
    request(season, id, app.playback_account()?)?.fetch(app.streams())
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::{
        links::Bvid,
        pgc::{EpisodeSection, PlaybackEpisode, SeasonKind},
        streams::PlaybackRestriction,
    };

    fn season() -> Season {
        Season {
            id: NonZeroU64::MIN,
            kind: SeasonKind::Anime,
            category: None,
            media_id: None,
            title: "番剧".into(),
            subtitle: None,
            description: "简介".into(),
            cover: None,
            areas: vec![],
            styles: vec![],
            rating: None,
            stats: Default::default(),
            update: None,
            published: None,
            seasons: vec![],
            sections: vec![EpisodeSection {
                title: "正片".into(),
                episodes: vec![SeasonEpisode {
                    id: NonZeroU64::MIN,
                    title: "第一集".into(),
                    cover: None,
                    badge: Some("会员".into()),
                    restriction: Some(PlaybackRestriction::Membership),
                    preview: Some("当前仅可试看".into()),
                    aid: Some(NonZeroU64::MIN),
                    bvid: Bvid::from_aid(NonZeroU64::MIN),
                    cid: Some(NonZeroU64::MIN),
                    duration_ms: 120000,
                }],
            }],
            selected: Some((0, 0)),
            viewing: Default::default(),
            resume: None,
            owner: None,
        }
    }

    #[test]
    fn direct_links_keep_season_and_episode_identity() {
        assert_eq!(direct(" ep1 "), Some(SeasonLink::Episode(NonZeroU64::MIN)));
        assert_eq!(direct("ss1"), Some(SeasonLink::Season(NonZeroU64::MIN)));
        assert_eq!(
            direct("https://www.bilibili.com/bangumi/play/ep1"),
            direct("ep1")
        );
        assert!(direct("ep0").is_none());
        assert!(direct("https://example.invalid/bangumi/play/ep1").is_none());
        assert_eq!(
            direct("https://www.bilibili.com/cheese/play/ep1"),
            Some(SeasonLink::Lesson(NonZeroU64::MIN))
        );
        assert_eq!(
            direct("https://www.bilibili.com/cheese/play/ss1"),
            Some(SeasonLink::Course(NonZeroU64::MIN))
        );
    }

    #[test]
    fn selection_uses_episode_identity_without_substituting_another_episode()
    -> Result<(), RequestError> {
        let mut season = season();
        let other = NonZeroU64::MIN.saturating_add(1);
        assert!(episode(&season, other).is_err());
        season.selected = Some((0, 1));
        assert!(selected(&season).is_none());
        season.selected = None;
        assert!(selected(&season).is_none());
        let detail = episode_detail(&season, NonZeroU64::MIN)?;
        assert_eq!(detail.warning.as_deref(), Some("当前仅可试看"));
        season.sections[0].episodes[0].cid = None;
        assert!(
            request(
                &season,
                NonZeroU64::MIN,
                PlaybackAccount::from_session(None, None)
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn continuing_anime_uses_the_followers_progress_when_playback_uses_another_account() {
        use app_core::{list::Progress, pgc::SeasonResume, pgc_browse::FollowPosition};
        use std::time::Duration;

        let mut info = season();
        let mut second = season().sections.remove(0).episodes.remove(0);
        second.id = NonZeroU64::MIN.saturating_add(1);
        info.sections[0].episodes.push(second);
        let main = NonZeroU64::MIN;
        let playback = main.saturating_add(1);
        info.resume = Some(SeasonResume {
            account: Some(playback),
            episode: NonZeroU64::MIN,
            progress: Some(Progress::Elapsed(Duration::from_secs(30))),
        });
        let elapsed = Some(Duration::from_secs(70));
        let resume = FollowResume {
            account: main,
            watch: None,
            position: Some(FollowPosition {
                episode: Some(NonZeroU32::MIN.saturating_add(1)),
                elapsed,
            }),
        };
        assert_eq!(resume.select(&mut info, Some(playback)), elapsed);
        assert_eq!(info.selected, Some((0, 1)));
    }

    #[test]
    fn playback_request_keeps_restrictions_and_playback_account() -> Result<(), RequestError> {
        let mut season = season();
        for restriction in [PlaybackRestriction::Membership, PlaybackRestriction::Region] {
            season.sections[0].episodes[0].restriction = Some(restriction);
            let request = request(
                &season,
                NonZeroU64::MIN,
                PlaybackAccount {
                    authenticated: true,
                    uid: Some(NonZeroU64::MIN),
                    cookie: None,
                },
            )?;
            assert!(request.account.authenticated);
            assert_eq!(request.account.uid, Some(NonZeroU64::MIN));
            assert!(request.episode == Some(PlaybackEpisode::Bangumi(NonZeroU64::MIN)));
            assert_eq!(request.episode_restriction, Some(restriction));
        }
        season.kind = SeasonKind::Course;
        season.sections[0].episodes[0].restriction = None;
        let course_request = request(
            &season,
            NonZeroU64::MIN,
            PlaybackAccount {
                authenticated: true,
                uid: Some(NonZeroU64::MIN),
                cookie: None,
            },
        )?;
        assert!(
            course_request.episode
                == Some(PlaybackEpisode::Course {
                    id: NonZeroU64::MIN,
                    aid: NonZeroU64::MIN,
                })
        );
        Ok(())
    }
}
