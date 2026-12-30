use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    num::NonZeroU64,
    time::Duration,
};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
};

use app_core::{
    Application, RequestError,
    accounts::{AccountScope, AccountSelection, Identity, Purpose},
    links::{Bvid, LinkTarget, VideoId, VideoLink},
    list::{List, ListKey, Progress},
    network::ReadContext,
    pgc::SeasonLink,
    pgc_browse::{
        BrowseKind, FollowFilter, FollowLibrary, FollowResume, FollowWatchTargets, FollowedSeason,
    },
    snapshots::SnapshotLoad,
    video::VideoIdentity,
};
use chrono::{DateTime, Utc};

use crate::{catalog::Target, history};

pub const MAX_ITEMS: usize = 12;

#[derive(Clone, PartialEq, Eq)]
pub enum ResumeAction {
    Video(VideoLink),
    Season {
        id: NonZeroU64,
        resume: FollowResume,
    },
    Target(Target),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Item {
    pub key: String,
    pub title: String,
    pub subtitle: String,
    pub cover: Option<String>,
    pub duration: Option<Duration>,
    pub progress: Option<Progress>,
    pub badge: Option<String>,
    pub is_update: bool,
    pub action: ResumeAction,
}

#[derive(Clone)]
pub struct LocalEntry {
    pub bvid: Bvid,
    pub link: VideoLink,
    pub recency: NonZeroU64,
    pub title: String,
    pub owner: String,
    pub cover: Option<String>,
    pub duration: Option<Duration>,
    pub progress: Option<Progress>,
    pub viewed_at: Option<DateTime<Utc>>,
    pub season_id: Option<NonZeroU64>,
}

#[derive(Clone, Default)]
pub struct LocalData {
    pub identity: Option<Identity>,
    pub items: Vec<LocalEntry>,
}

#[derive(Clone)]
pub struct SeasonEntry {
    pub id: NonZeroU64,
    pub title: String,
    pub subtitle: String,
    pub cover: Option<String>,
    pub duration: Option<Duration>,
    pub progress: Option<Progress>,
    pub badge: String,
    pub has_update: bool,
    pub viewed_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    pub watch_episode: Option<NonZeroU64>,
    pub resume: FollowResume,
}

#[derive(Clone)]
pub struct CloudEntry {
    pub target: Target,
    pub title: String,
    pub owner: String,
    pub cover: Option<String>,
    pub duration: Option<Duration>,
    pub progress: Option<Progress>,
    pub viewed_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Default)]
pub struct RemoteData {
    pub main_uid: Option<NonZeroU64>,
    pub history_uid: Option<NonZeroU64>,
    pub seasons: Vec<SeasonEntry>,
    pub cloud_videos: Vec<CloudEntry>,
}

pub fn read_local(app: &Application) -> Result<LocalData, RequestError> {
    let (identity, page) = match history::page(app, "", None) {
        Ok(loaded) => loaded,
        Err(RequestError::SignIn(_)) => return Ok(LocalData::default()),
        Err(error) => return Err(error),
    };
    let bvids: Vec<Bvid> = page
        .items
        .iter()
        .filter_map(|item| match &item.target {
            Some(LinkTarget::Video(link)) => link.id.bvid().map(|b| b.into_owned()),
            _ => None,
        })
        .collect();
    let seasons = app
        .history()
        .ok()
        .and_then(|store| store.season_ids_for_bvids(&bvids).ok())
        .unwrap_or_default();
    let items = page
        .items
        .into_iter()
        .filter_map(|item| {
            let LinkTarget::Video(link) = item.target? else {
                return None;
            };
            let bvid = link.id.bvid()?.into_owned();
            let recency = match item.key {
                Some(ListKey::History(key)) => key.kid,
                _ => return None,
            };
            let title = ui_model::playlist::history_title(&item.title, link.part).into_owned();
            let season_id = seasons.get(&bvid).copied();
            Some(LocalEntry {
                bvid,
                link,
                recency,
                title,
                owner: item.subtitle,
                cover: item.cover,
                duration: item.duration,
                progress: item.progress,
                viewed_at: item.viewed_at,
                season_id,
            })
        })
        .collect();
    Ok(LocalData {
        identity: Some(identity),
        items,
    })
}

pub fn read_remote(app: &Application, watch_sync: bool) -> Result<RemoteData, RequestError> {
    let mut data = RemoteData::default();
    if let Ok(Some(identity)) = VideoIdentity::selected(app) {
        let mid = identity.mid();
        data.main_uid = Some(mid);
        match read_follow_seasons(app, &identity) {
            Ok(seasons) => data.seasons = seasons,
            Err(error) => log::warn!("continue watching follows: {}", error.diagnostic()),
        }
    }
    if watch_sync {
        match read_cloud_history(app) {
            Ok(Some((uid, entries))) => {
                data.history_uid = Some(uid);
                data.cloud_videos = entries;
            }
            Ok(None) => {}
            Err(error) => log::warn!("continue watching cloud history: {}", error.diagnostic()),
        }
    }
    Ok(data)
}

fn read_follow_seasons(
    app: &Application,
    identity: &VideoIdentity,
) -> Result<Vec<SeasonEntry>, RequestError> {
    let context = ReadContext::current();
    if context.cancelled() {
        return Ok(Vec::new());
    }
    let directory = app.season_directory();
    let account = identity.account();
    let targets = FollowWatchTargets::default();
    #[cfg(target_arch = "wasm32")]
    let (anime, film, history) = {
        let anime = FollowLibrary::load(
            directory,
            BrowseKind::Anime,
            &account,
            FollowFilter::Watching,
            || context.cancelled(),
        );
        if matches!(&anime, Ok(Some(_))) && !context.cancelled() {
            let film = FollowLibrary::load(
                directory,
                BrowseKind::Film,
                &account,
                FollowFilter::Watching,
                || context.cancelled(),
            );
            if let Ok(Some(anime_lib)) = &anime {
                let mut season_ids: HashSet<_> =
                    anime_lib.items.iter().map(|item| item.id).collect();
                if let Ok(Some(film_lib)) = &film {
                    season_ids.extend(film_lib.items.iter().map(|item| item.id));
                }
                targets.set(season_ids);
            }
            let history = (!context.cancelled()).then(|| {
                FollowLibrary::watch_history_for(directory, account.cookie, &targets, || {
                    context.cancelled()
                })
            });
            (anime, film, history)
        } else {
            (anime, Ok(None), None)
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    let (anime, film, history) = {
        let stop_others = AtomicBool::new(false);
        thread::scope(|scope| {
            let history_task = scope.spawn(|| {
                context.run(|| {
                    FollowLibrary::watch_history_for(directory, account.cookie, &targets, || {
                        context.cancelled() || stop_others.load(Ordering::Relaxed)
                    })
                })
            });
            let film_task = scope.spawn(|| {
                context.run(|| {
                    FollowLibrary::load(
                        directory,
                        BrowseKind::Film,
                        &account,
                        FollowFilter::Watching,
                        || context.cancelled() || stop_others.load(Ordering::Relaxed),
                    )
                })
            });
            let anime = FollowLibrary::load(
                directory,
                BrowseKind::Anime,
                &account,
                FollowFilter::Watching,
                || context.cancelled(),
            );
            if !matches!(&anime, Ok(Some(_))) || context.cancelled() {
                stop_others.store(true, Ordering::Relaxed);
            }
            let film = match film_task.join() {
                Ok(result) => result,
                Err(_) => Ok(None),
            };
            match &anime {
                Ok(Some(anime_lib)) if !context.cancelled() => {
                    let mut season_ids: HashSet<_> =
                        anime_lib.items.iter().map(|item| item.id).collect();
                    if let Ok(Some(film_lib)) = &film {
                        season_ids.extend(film_lib.items.iter().map(|item| item.id));
                    }
                    targets.set(season_ids);
                }
                _ => {
                    stop_others.store(true, Ordering::Relaxed);
                }
            }
            let history = history_task.join().ok();
            (anime, film, history)
        })
    };
    let mut libraries = Vec::with_capacity(2);
    match anime {
        Ok(Some(library)) => libraries.push((BrowseKind::Anime, library)),
        Ok(None) => return Ok(Vec::new()),
        Err(error) => return Err(error),
    }
    match film {
        Ok(Some(library)) => libraries.push((BrowseKind::Film, library)),
        Ok(None) => return Ok(Vec::new()),
        Err(error) => {
            log::warn!("continue watching film follows: {}", error.diagnostic());
        }
    }
    if libraries.is_empty() || context.cancelled() {
        return Ok(Vec::new());
    }
    app.verify_reader(Purpose::Main, Identity::Saved(account.mid))?;
    let mut entries = Vec::new();
    for (kind, mut library) in libraries {
        if let Some(history) = &history {
            for item in &mut library.items {
                item.watch = history.get(item.id);
            }
        }
        entries.extend(
            library
                .items
                .iter()
                .filter(|item| {
                    !item.is_complete()
                        && (item.has_update() || item.watch.is_some() || item.position().is_some())
                })
                .map(|item| season_entry_from_follow(item, kind, account.mid)),
        );
    }
    Ok(entries)
}

fn season_entry_from_follow(
    item: &FollowedSeason,
    kind: BrowseKind,
    mid: NonZeroU64,
) -> SeasonEntry {
    let has_update = item.has_update();
    let kind_label = match kind {
        BrowseKind::Anime => "追番",
        BrowseKind::Film => "追剧",
    };
    let badge = if has_update {
        "有更新".to_owned()
    } else {
        kind_label.to_owned()
    };
    let unit = ui_model::format::episode_unit(kind);
    let subtitle = if has_update {
        match (item.latest, item.position().and_then(|pos| pos.episode)) {
            (Some(latest), Some(ep)) => format!("更新至第{latest}{unit} · 看到第{ep}{unit}"),
            (Some(latest), None) => format!("更新至第{latest}{unit}"),
            (None, Some(ep)) => format!("有更新 · 看到第{ep}{unit}"),
            (None, None) => "有更新".to_owned(),
        }
    } else {
        ui_model::format::compact_follow_details(item, kind)
    };
    let (duration, progress) = match item.watch {
        Some(watch) => match watch.progress {
            Some(Progress::Elapsed(elapsed)) if !elapsed.is_zero() => {
                (watch.duration, Some(Progress::Elapsed(elapsed)))
            }
            _ => (None, None),
        },
        None => match item.position().and_then(|pos| pos.elapsed) {
            Some(elapsed) if !elapsed.is_zero() => (None, Some(Progress::Elapsed(elapsed))),
            _ => (None, None),
        },
    };
    SeasonEntry {
        id: item.id,
        title: item.card.title.clone(),
        subtitle,
        cover: item.card.cover.clone(),
        duration,
        progress,
        badge,
        has_update,
        viewed_at: item.watch.map(|watch| watch.viewed_at),
        updated_at: item.updated_at,
        watch_episode: item.watch.map(|watch| watch.episode),
        resume: item.resume(mid),
    }
}

fn read_cloud_history(
    app: &Application,
) -> Result<Option<(NonZeroU64, Vec<CloudEntry>)>, RequestError> {
    let accounts = app
        .accounts()
        .map_err(|_| RequestError::Retryable("无法读取观看记录账号。".into()))?;
    let selected =
        AccountSelection::read(accounts.as_ref(), Purpose::History, AccountScope::SavedOnly)
            .map_err(|_| RequestError::Retryable("无法读取观看记录账号。".into()))?;
    let Identity::Saved(uid) = selected.identity else {
        return Ok(None);
    };
    let Some(session) = selected.session.filter(|s| s.account().mid == uid) else {
        return Ok(None);
    };
    let cookie = session.cookie_header(selected.buvid.as_ref());
    let (page, _) =
        app.library_first_page(List::History(None), "", &cookie, uid, SnapshotLoad::Open)?;
    if accounts
        .selected(Purpose::History)
        .map_err(|_| RequestError::Retryable("无法验证观看记录账号。".into()))?
        != Identity::Saved(uid)
    {
        return Ok(None);
    }
    let items = page
        .items
        .into_iter()
        .filter_map(|item| {
            let Progress::Elapsed(elapsed) = item.progress? else {
                return None;
            };
            if elapsed.is_zero() {
                return None;
            }
            let target = Target::from_link(item.target?)?;
            if !matches!(
                target,
                Target::Online(_) | Target::Series(_) | Target::TimedSeries(_, _)
            ) {
                return None;
            }
            Some(CloudEntry {
                target,
                title: item.title,
                owner: item.subtitle,
                cover: item.cover,
                duration: item.duration,
                progress: item.progress,
                viewed_at: item.viewed_at,
            })
        })
        .collect();
    Ok(Some((uid, items)))
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum DedupKey {
    Video(String),
    Season(NonZeroU64),
    Episode(NonZeroU64),
}

struct Candidate {
    item: Item,
    sort_at: Option<DateTime<Utc>>,
    recency: Option<NonZeroU64>,
}

struct LocalSeasonOverlay {
    viewed_at: Option<DateTime<Utc>>,
    recency: NonZeroU64,
    duration: Option<Duration>,
    progress: Option<Progress>,
}

fn is_unfinished(progress: Option<Progress>) -> bool {
    matches!(progress, Some(Progress::Elapsed(elapsed)) if !elapsed.is_zero())
}

fn video_canonical_key(id: &VideoId) -> String {
    match id.bvid() {
        Some(bvid) => bvid.to_string(),
        None => match id {
            VideoId::Bv(bvid) => bvid.to_string(),
            VideoId::Av(aid) => format!("av{aid}"),
        },
    }
}

pub fn merge(local: Option<&LocalData>, remote: Option<&RemoteData>) -> Vec<Item> {
    let followed_ids: HashSet<NonZeroU64> = remote
        .into_iter()
        .flat_map(|r| r.seasons.iter().map(|s| s.id))
        .collect();
    let followed_episodes: HashSet<NonZeroU64> = remote
        .into_iter()
        .flat_map(|r| r.seasons.iter().filter_map(|s| s.watch_episode))
        .collect();

    let mut local_season_overlay: HashMap<NonZeroU64, LocalSeasonOverlay> = HashMap::new();
    let mut candidates: HashMap<DedupKey, Candidate> = HashMap::new();
    let mut seen_local_bvids: HashSet<Bvid> = HashSet::new();

    if let Some(local) = local {
        for entry in &local.items {
            if !seen_local_bvids.insert(entry.bvid.clone()) {
                continue;
            }
            if let Some(season_id) = entry.season_id
                && followed_ids.contains(&season_id)
            {
                local_season_overlay
                    .entry(season_id)
                    .or_insert(LocalSeasonOverlay {
                        viewed_at: entry.viewed_at,
                        recency: entry.recency,
                        duration: entry.duration,
                        progress: entry.progress,
                    });
                continue;
            }
            if !is_unfinished(entry.progress) {
                continue;
            }
            let canonical = entry.bvid.to_string();
            candidates.insert(
                DedupKey::Video(canonical.clone()),
                Candidate {
                    item: Item {
                        key: format!("video:{canonical}"),
                        title: entry.title.clone(),
                        subtitle: entry.owner.clone(),
                        cover: entry.cover.clone(),
                        duration: entry.duration,
                        progress: entry.progress,
                        badge: None,
                        is_update: false,
                        action: ResumeAction::Video(entry.link.clone()),
                    },
                    sort_at: entry.viewed_at,
                    recency: Some(entry.recency),
                },
            );
        }
    }

    if let Some(remote) = remote {
        for season in &remote.seasons {
            let overlay = local_season_overlay.get(&season.id);
            let viewed_at = match (season.viewed_at, overlay.and_then(|o| o.viewed_at)) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            let update_at = season.has_update.then_some(season.updated_at).flatten();
            let sort_at = match (viewed_at, update_at) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            let local_newer = overlay.is_some_and(|o| match (o.viewed_at, season.viewed_at) {
                (Some(local_t), Some(remote_t)) => local_t >= remote_t,
                (Some(_), None) => true,
                _ => false,
            });
            let (duration, progress) = if local_newer {
                let Some(o) = overlay else {
                    continue;
                };
                if is_unfinished(o.progress) {
                    (o.duration, o.progress)
                } else {
                    (None, None)
                }
            } else {
                (season.duration, season.progress)
            };
            candidates.insert(
                DedupKey::Season(season.id),
                Candidate {
                    item: Item {
                        key: format!("season:{}", season.id),
                        title: season.title.clone(),
                        subtitle: season.subtitle.clone(),
                        cover: season.cover.clone(),
                        duration,
                        progress,
                        badge: Some(season.badge.clone()),
                        is_update: season.has_update,
                        action: ResumeAction::Season {
                            id: season.id,
                            resume: season.resume,
                        },
                    },
                    sort_at,
                    recency: overlay.map(|o| o.recency),
                },
            );
        }

        for cloud in &remote.cloud_videos {
            if !is_unfinished(cloud.progress) {
                continue;
            }
            match &cloud.target {
                Target::Online(link) => {
                    let canonical = video_canonical_key(&link.id);
                    let dedup = DedupKey::Video(canonical.clone());
                    let replace = match candidates.get(&dedup) {
                        None => true,
                        Some(existing) => match (cloud.viewed_at, existing.sort_at) {
                            (Some(cloud_t), Some(local_t)) => cloud_t > local_t,
                            (Some(_), None) => true,
                            _ => false,
                        },
                    };
                    if replace {
                        candidates.insert(
                            dedup,
                            Candidate {
                                item: Item {
                                    key: format!("video:{canonical}"),
                                    title: cloud.title.clone(),
                                    subtitle: cloud.owner.clone(),
                                    cover: cloud.cover.clone(),
                                    duration: cloud.duration,
                                    progress: cloud.progress,
                                    badge: None,
                                    is_update: false,
                                    action: ResumeAction::Video(link.clone()),
                                },
                                sort_at: cloud.viewed_at,
                                recency: None,
                            },
                        );
                    }
                }
                Target::Series(link) | Target::TimedSeries(link, _) => match *link {
                    SeasonLink::Season(sid) => {
                        if let Some(existing) = candidates.get_mut(&DedupKey::Season(sid)) {
                            if let Some(cloud_t) = cloud.viewed_at
                                && existing.sort_at.is_none_or(|cur| cloud_t > cur)
                            {
                                existing.sort_at = Some(cloud_t);
                            }
                        } else {
                            candidates.insert(
                                DedupKey::Season(sid),
                                Candidate {
                                    item: Item {
                                        key: format!("season:{sid}"),
                                        title: cloud.title.clone(),
                                        subtitle: cloud.owner.clone(),
                                        cover: cloud.cover.clone(),
                                        duration: cloud.duration,
                                        progress: cloud.progress,
                                        badge: Some("追番".into()),
                                        is_update: false,
                                        action: ResumeAction::Target(cloud.target.clone()),
                                    },
                                    sort_at: cloud.viewed_at,
                                    recency: None,
                                },
                            );
                        }
                    }
                    SeasonLink::Episode(ep) => {
                        if followed_episodes.contains(&ep) {
                            continue;
                        }
                        candidates
                            .entry(DedupKey::Episode(ep))
                            .or_insert_with(|| Candidate {
                                item: Item {
                                    key: format!("episode:{ep}"),
                                    title: cloud.title.clone(),
                                    subtitle: cloud.owner.clone(),
                                    cover: cloud.cover.clone(),
                                    duration: cloud.duration,
                                    progress: cloud.progress,
                                    badge: Some("追番".into()),
                                    is_update: false,
                                    action: ResumeAction::Target(cloud.target.clone()),
                                },
                                sort_at: cloud.viewed_at,
                                recency: None,
                            });
                    }
                    SeasonLink::Media(_) | SeasonLink::Lesson(_) | SeasonLink::Course(_) => {}
                },
                _ => {}
            }
        }
    }

    let mut list: Vec<Candidate> = candidates.into_values().collect();
    list.sort_by(|a, b| {
        Reverse(a.sort_at)
            .cmp(&Reverse(b.sort_at))
            .then_with(|| Reverse(a.recency).cmp(&Reverse(b.recency)))
            .then_with(|| Reverse(a.item.is_update).cmp(&Reverse(b.item.is_update)))
            .then_with(|| a.item.key.cmp(&b.item.key))
    });
    list.truncate(MAX_ITEMS);
    list.into_iter().map(|c| c.item).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use app_core::{
        pgc::FollowStatus,
        pgc_browse::{FollowPosition, PgcCard, PgcWatch},
    };
    use std::num::NonZeroU32;

    fn ts(secs: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(secs, 0).unwrap()
    }

    fn local_entry(
        bvid: &str,
        part: u32,
        recency: u64,
        viewed_secs: i64,
        progress: Progress,
        season_id: Option<u64>,
    ) -> LocalEntry {
        let bvid = Bvid::parse(bvid).unwrap();
        LocalEntry {
            bvid: bvid.clone(),
            link: VideoLink {
                id: VideoId::Bv(bvid),
                part: NonZeroU32::new(part),
                start: Some(progress.start()),
            },
            recency: NonZeroU64::new(recency).unwrap(),
            title: format!("Video P{part}"),
            owner: "UP".into(),
            cover: None,
            duration: Some(Duration::from_secs(600)),
            progress: Some(progress),
            viewed_at: Some(ts(viewed_secs)),
            season_id: season_id.and_then(NonZeroU64::new),
        }
    }

    fn followed_season(
        id: u64,
        title: &str,
        latest: Option<u32>,
        watched_ep: Option<u32>,
        viewed_secs: Option<i64>,
        updated_secs: Option<i64>,
        ongoing: bool,
    ) -> SeasonEntry {
        let sid = NonZeroU64::new(id).unwrap();
        let watch = viewed_secs.map(|s| PgcWatch {
            season: sid,
            episode: NonZeroU64::new(id * 100 + u64::from(watched_ep.unwrap_or(1))).unwrap(),
            number: watched_ep.and_then(NonZeroU32::new),
            viewed_at: ts(s),
            progress: Some(Progress::Elapsed(Duration::from_secs(120))),
            duration: Some(Duration::from_secs(1440)),
        });
        let followed = FollowedSeason {
            id: sid,
            card: PgcCard {
                target: SeasonLink::Season(sid),
                season_id: Some(sid),
                title: title.into(),
                cover: None,
                badge: None,
                details: vec![],
            },
            status: FollowStatus::Watching,
            total: NonZeroU32::new(12),
            latest: latest.and_then(NonZeroU32::new),
            ongoing,
            unread: latest.is_some() && watched_ep.is_none(),
            updated_at: updated_secs.map(ts),
            position: watched_ep
                .and_then(NonZeroU32::new)
                .map(|episode| FollowPosition {
                    episode: Some(episode),
                    elapsed: Some(Duration::from_secs(120)),
                }),
            watch,
            meta: None,
            progress_text: None,
        };
        season_entry_from_follow(&followed, BrowseKind::Anime, NonZeroU64::MIN)
    }

    #[test]
    fn film_season_uses_drama_badge_and_timestamp_only_progress() {
        let sid = NonZeroU64::new(77).unwrap();
        let followed = FollowedSeason {
            id: sid,
            card: PgcCard {
                target: SeasonLink::Season(sid),
                season_id: Some(sid),
                title: "剧场版电影".into(),
                cover: None,
                badge: None,
                details: vec![],
            },
            status: FollowStatus::Watching,
            total: NonZeroU32::new(1),
            latest: None,
            ongoing: false,
            unread: false,
            updated_at: None,
            position: Some(FollowPosition {
                episode: None,
                elapsed: Some(Duration::from_secs(95)),
            }),
            watch: None,
            meta: Some("电影 · 日本".into()),
            progress_text: Some("看到 1:35".into()),
        };
        let entry = season_entry_from_follow(&followed, BrowseKind::Film, NonZeroU64::MIN);
        assert_eq!(entry.badge, "追剧");
        assert_eq!(entry.subtitle, "看到 1:35");
        assert_eq!(
            entry.progress,
            Some(Progress::Elapsed(Duration::from_secs(95)))
        );
    }

    #[test]
    fn filters_completed_and_deduplicates_multipart_local_videos() {
        let local = LocalData {
            identity: Some(Identity::Guest),
            items: vec![
                local_entry(
                    "BV1B7411m7LV",
                    2,
                    20,
                    2000,
                    Progress::Elapsed(Duration::from_secs(45)),
                    None,
                ),
                local_entry(
                    "BV1B7411m7LV",
                    1,
                    15,
                    1500,
                    Progress::Elapsed(Duration::from_secs(300)),
                    None,
                ),
                local_entry("BV1et411b73Z", 1, 25, 2500, Progress::Completed, None),
            ],
        };
        let items = merge(Some(&local), None);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].key, "video:BV1B7411m7LV");
        assert_eq!(items[0].title, "Video P2");
        assert_eq!(
            items[0].progress,
            Some(Progress::Elapsed(Duration::from_secs(45)))
        );
    }

    #[test]
    fn merges_local_bangumi_with_follow_update_without_duplicates_and_sorts_by_activity() {
        let local = LocalData {
            identity: Some(Identity::Saved(NonZeroU64::MIN)),
            items: vec![
                local_entry(
                    "BV1B7411m7LV",
                    1,
                    30,
                    3000,
                    Progress::Elapsed(Duration::from_secs(200)),
                    Some(88),
                ),
                local_entry(
                    "BV1et411b73Z",
                    1,
                    25,
                    2500,
                    Progress::Elapsed(Duration::from_secs(90)),
                    None,
                ),
            ],
        };
        let remote = RemoteData {
            main_uid: Some(NonZeroU64::MIN),
            history_uid: None,
            seasons: vec![
                followed_season(
                    88,
                    "正在追的番",
                    Some(6),
                    Some(5),
                    Some(1000),
                    Some(4000),
                    true,
                ),
                followed_season(99, "刚更新的新番", Some(4), None, None, Some(3500), true),
            ],
            cloud_videos: vec![],
        };
        let items = merge(Some(&local), Some(&remote));
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].key, "season:88");
        assert!(items[0].is_update);
        assert_eq!(items[0].badge.as_deref(), Some("有更新"));
        assert_eq!(
            items[0].progress,
            Some(Progress::Elapsed(Duration::from_secs(200)))
        );
        assert_eq!(items[1].key, "season:99");
        assert!(items[1].is_update);
        assert_eq!(items[1].subtitle, "更新至第4话");
        assert_eq!(items[2].key, "video:BV1et411b73Z");
    }

    #[test]
    fn cloud_history_overrides_older_local_and_respects_max_items() {
        let local = LocalData {
            identity: Some(Identity::Saved(NonZeroU64::MIN)),
            items: vec![local_entry(
                "BV1B7411m7LV",
                1,
                10,
                1000,
                Progress::Elapsed(Duration::from_secs(30)),
                None,
            )],
        };
        let cloud_bvid = Bvid::parse("BV1B7411m7LV").unwrap();
        let mut seasons = Vec::new();
        for i in 1..=15 {
            seasons.push(followed_season(
                i,
                &format!("番剧 {i}"),
                Some(3),
                Some(2),
                Some(2000 + i as i64),
                None,
                true,
            ));
        }
        let remote = RemoteData {
            main_uid: Some(NonZeroU64::MIN),
            history_uid: Some(NonZeroU64::MIN),
            seasons,
            cloud_videos: vec![CloudEntry {
                target: Target::Online(VideoLink {
                    id: VideoId::Bv(cloud_bvid),
                    part: NonZeroU32::new(1),
                    start: Some(Duration::from_secs(180)),
                }),
                title: "Cloud Newer".into(),
                owner: "Cloud UP".into(),
                cover: None,
                duration: Some(Duration::from_secs(600)),
                progress: Some(Progress::Elapsed(Duration::from_secs(180))),
                viewed_at: Some(ts(9999)),
            }],
        };
        let items = merge(Some(&local), Some(&remote));
        assert_eq!(items.len(), MAX_ITEMS);
        assert_eq!(items[0].key, "video:BV1B7411m7LV");
        assert_eq!(items[0].title, "Cloud Newer");
        assert_eq!(
            items[0].progress,
            Some(Progress::Elapsed(Duration::from_secs(180)))
        );
        assert!(merge(None, None).is_empty());
        assert!(merge(Some(&LocalData::default()), Some(&RemoteData::default())).is_empty());
    }
}
