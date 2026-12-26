use std::num::{NonZeroU32, NonZeroU64};

use app_core::{
    Application, RequestError, VideoDetail,
    accounts::{Identity, PlaybackAccount, Purpose},
    feed::Reader,
    network::ReadContext,
    pgc::{FollowStatus, Season, SeasonEpisode, SeasonKind, SeasonLink},
    pgc_browse::{
        AirDay, BrowseKind, CardPage, FollowFilter, FollowLibrary, FollowResume, IndexCategory,
        IndexFilters, PgcCard,
    },
    streams::{CatalogRequest, StreamCatalog},
    video::VideoIdentity,
};
use serde::{Deserialize, Serialize};
use url::Url;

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
    pub resume: FollowResume,
}

pub fn recent_anime(app: &Application) -> Result<Vec<RecentAnime>, RequestError> {
    let Some(identity) = VideoIdentity::selected(app)? else {
        return Ok(vec![]);
    };
    let context = ReadContext::current();
    let directory = app.season_directory();
    let account = identity.account();
    let Some(mut library) = FollowLibrary::load(
        directory,
        BrowseKind::Anime,
        &account,
        FollowFilter::Watching,
        || context.cancelled(),
    )?
    else {
        return Ok(vec![]);
    };
    let seasons = library.items.iter().map(|item| item.id).collect();
    library.merge_history(FollowLibrary::watch_history(
        directory,
        account.cookie,
        seasons,
        || context.cancelled(),
    ));
    app.verify_reader(Purpose::Main, Identity::Saved(account.mid))?;
    if let Some(error) = library.history_error {
        return Err(error);
    }
    Ok(library
        .continue_watching()
        .into_iter()
        .map(|item| RecentAnime {
            id: item.id,
            title: item.card.title.clone(),
            cover: item.card.cover.clone(),
            badge: item.card.badge.clone(),
            progress: ui_model::format::compact_follow_details(item, BrowseKind::Anime),
            resume: item.resume(account.mid),
        })
        .collect())
}

pub(crate) fn following(
    app: &Application,
    kind: BrowseKind,
    status: Option<FollowStatus>,
    number: NonZeroU32,
) -> Result<(Page, Identity), RequestError> {
    let reader = Reader::selected(app, Purpose::Main)?;
    let (Some(uid), Some(cookie)) = (reader.uid(), reader.cookie()) else {
        return Err(RequestError::SignIn("请登录并选择主账号".into()));
    };
    let result =
        app.season_directory()
            .pgc_follows(kind, u64::from(number.get()), uid, &cookie, status)?;
    let identity = Identity::Saved(uid);
    app.verify_reader(Purpose::Main, identity)?;
    let cards = result
        .items
        .into_iter()
        .map(|item| {
            let update = item.has_update();
            let mut card = item.card;
            if update {
                card.details.insert(0, "有更新".into());
            }
            card
        })
        .collect();
    let loaded = page(
        CardPage {
            cards,
            has_next: result.has_next,
        },
        number,
    )?;
    Ok((loaded, identity))
}

pub fn index_filters(
    app: &Application,
    category: IndexCategory,
) -> Result<IndexFilters, RequestError> {
    let cookie = app.search_cookie(false)?;
    app.season_directory()
        .pgc_index_filters(category, cookie.as_ref())
}

pub fn index_page(
    app: &Application,
    category: IndexCategory,
    filters: &IndexFilters,
    number: NonZeroU32,
) -> Result<Page, RequestError> {
    let cookie = app.search_cookie(false)?;
    page(
        app.season_directory()
            .pgc_index_page(category, filters, number, cookie.as_ref())?,
        number,
    )
}

pub fn schedule(app: &Application) -> Result<Vec<AirDay>, RequestError> {
    let cookie = app.search_cookie(false)?;
    app.season_directory().pgc_schedule(cookie.as_ref())
}

pub fn direct(input: &str) -> Option<SeasonLink> {
    let input = input.trim();
    let link = if let Ok(url) = Url::parse(input) {
        SeasonLink::from_url(&url).or_else(|| SeasonLink::from_short_url(&url))
    } else if input.starts_with("ep") || input.starts_with("ss") {
        SeasonLink::from_url(
            &Url::parse(&format!("https://www.bilibili.com/bangumi/play/{input}")).ok()?,
        )
    } else {
        None
    }?;
    (!link.is_course()).then_some(link)
}

pub fn detail(app: &Application, link: SeasonLink) -> Result<Season, RequestError> {
    if link.is_course() {
        return Err(RequestError::Unavailable("此入口仅支持番剧和影视。".into()));
    }
    let account = app.playback_account()?;
    app.seasons().season(link, account.cookie.as_ref())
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
    if season.kind == SeasonKind::Course {
        return Err(RequestError::Unavailable("此入口仅支持番剧和影视。".into()));
    }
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
        pgc::{EpisodeSection, PlaybackEpisode},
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
        assert!(direct("https://www.bilibili.com/cheese/play/ep1").is_none());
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
                episode: NonZeroU32::MIN.saturating_add(1),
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
        Ok(())
    }
}
