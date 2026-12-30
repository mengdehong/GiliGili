use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;

use app_core::history::{RemotePlaybackActivity, WatchProgress};
use app_core::list::{
    HistoryBusiness, HistoryCategory, HistoryKey, HistoryPosition, ListItem, ListKey, Progress,
};
use app_core::{pgc::SeasonLink, pgc_browse::PgcWatch};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use url::Url;

use super::super::links::{Bvid, LinkTarget, VideoId, VideoLink, is_main_host};
use super::super::{Flag, SITE, cover_url};
use super::PAGE_SIZE;

#[derive(Deserialize)]
struct Owner {
    mid: Option<u64>,
    name: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct WatchLater {
    count: Option<u64>,
    list: Option<Vec<WatchLaterEntry>>,
}

impl WatchLater {
    #[cfg(test)]
    pub(super) fn contains(&self, aid: NonZeroU64) -> bool {
        self.list.iter().flatten().any(|entry| entry.aid == Some(aid.get()))
    }

    pub(super) fn count(&self) -> Option<u64> {
        self.count
    }

    pub(super) fn aids(&self) -> impl Iterator<Item = NonZeroU64> + '_ {
        self.list
            .iter()
            .flatten()
            .filter_map(|entry| entry.aid.and_then(NonZeroU64::new))
    }

    pub(super) fn has_more(&self, page: NonZeroU32) -> bool {
        self.list.as_ref().is_some_and(|rows| {
            !rows.is_empty()
                && self.count.map_or(rows.len() as u64 == PAGE_SIZE, |count| {
                    u64::from(page.get()) * PAGE_SIZE < count
                })
        })
    }

    pub(super) fn into_items(self) -> Vec<ListItem> {
        self.list
            .into_iter()
            .flatten()
            .filter_map(WatchLaterEntry::into_item)
            .collect()
    }
}

#[derive(Deserialize)]
struct WatchLaterEntry {
    aid: Option<u64>,
    bvid: Option<String>,
    title: Option<String>,
    pic: Option<String>,
    owner: Option<Owner>,
    redirect_url: Option<String>,
    is_pgc: Option<Flag>,
    is_pugv: Option<Flag>,
    pgc_label: Option<String>,
    bangumi: Option<Episode>,
    cid: Option<u64>,
    progress: Option<i64>,
    duration: Option<u64>,
}

#[derive(Deserialize)]
struct Episode {
    ep_id: Option<u64>,
}

impl WatchLaterEntry {
    fn into_item(self) -> Option<ListItem> {
        let course = self.is_pugv.is_some_and(Flag::enabled);
        let pgc = self.is_pgc.is_some_and(Flag::enabled)
            || self.bangumi.is_some()
            || self.pgc_label.as_ref().is_some_and(|text| !text.is_empty());
        let target = if course {
            page_link("cheese/play/ss", self.aid)
        } else if pgc {
            page_link("bangumi/play/ep", self.bangumi.and_then(|episode| episode.ep_id))
                .or_else(|| self.redirect_url.as_deref().and_then(LinkTarget::parse))
        } else {
            self.redirect_url
                .as_deref()
                .and_then(LinkTarget::parse)
                .or_else(|| video(self.bvid.as_deref(), self.aid))
        };
        Some(ListItem {
            title: title(self.title?)?,
            owner_id: self
                .owner
                .as_ref()
                .and_then(|owner| owner.mid)
                .and_then(NonZeroU64::new),
            subtitle: self.owner.and_then(|owner| owner.name).unwrap_or_default(),
            cover: self.pic.as_deref().and_then(cover),
            target,
            key: self.aid.and_then(NonZeroU64::new).map(ListKey::WatchLater),
            progress: progress(self.progress),
            duration: self.duration.map(Duration::from_secs),
            viewed_at: None,
            is_live: None,
            queueable: !course && !pgc && self.cid.and_then(NonZeroU64::new).is_some(),
        })
    }
}

#[derive(Deserialize)]
struct WireHistoryPosition {
    max: u64,
    view_at: u64,
    business: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct History {
    cursor: Option<WireHistoryPosition>,
    list: Option<Vec<HistoryEntry>>,
    tab: Option<Vec<HistoryTab>>,
    has_more: Option<bool>,
}

#[derive(Deserialize)]
struct HistoryTab {
    #[serde(rename = "type")]
    kind: Option<String>,
    name: Option<String>,
}

impl History {
    pub(super) fn len(&self) -> usize {
        self.list.as_ref().map_or(0, Vec::len)
    }

    pub(super) fn has_more(&self) -> bool {
        self.has_more
            .unwrap_or_else(|| self.list.as_ref().is_some_and(|rows| !rows.is_empty()))
    }

    pub(super) fn take_categories(&mut self) -> Option<Vec<HistoryCategory>> {
        Some(
            self.tab
                .take()?
                .into_iter()
                .filter_map(|tab| {
                    let kind = title(tab.kind?)?;
                    (kind != "all").then_some(HistoryCategory { kind, name: title(tab.name?)? })
                })
                .collect(),
        )
    }

    pub(super) fn next_position(&self) -> Option<HistoryPosition> {
        let last = self.list.as_ref()?.last()?;
        let history = last.history.as_ref();
        let (item_id, viewed_at, business) = self.cursor.as_ref().map_or_else(
            || Some((last.kid.or_else(|| history?.oid)?, last.view_at?, None)),
            |position| Some((position.max, position.view_at, position.business.as_deref())),
        )?;
        let business =
            business
                .or_else(|| history?.business.as_deref())
                .and_then(|business| match business {
                    "archive" => Some(HistoryBusiness::Video),
                    "pgc" => Some(HistoryBusiness::Season),
                    "live" => Some(HistoryBusiness::Live),
                    "article" => Some(HistoryBusiness::Article),
                    "article-list" => Some(HistoryBusiness::ArticleSeries),
                    _ => None,
                });
        Some(HistoryPosition {
            item_id,
            viewed_at: NonZeroU64::new(viewed_at)?,
            business,
        })
    }

    pub(super) fn next_after(&self, after: Option<HistoryPosition>) -> Option<HistoryPosition> {
        self.has_more()
            .then(|| self.next_position())
            .flatten()
            .filter(|next| Some(*next) != after)
    }

    pub(super) fn into_items(self) -> Vec<ListItem> {
        self.list
            .into_iter()
            .flatten()
            .filter_map(HistoryEntry::into_item)
            .collect()
    }

    pub(super) fn into_watch_activity(self) -> app_core::watch_sync::RecentWatches {
        let mut watches = app_core::watch_sync::RecentWatches::default();
        for entry in self.list.into_iter().flatten() {
            if let Some(watch) = entry.pgc_watch() {
                watches.seasons.push(watch);
            } else if let Some(video) = entry.into_watch_activity() {
                watches.videos.push(video);
            }
        }
        watches
    }

    pub(super) fn into_pgc_watches(self) -> Vec<PgcWatch> {
        self.list
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.pgc_watch())
            .collect()
    }
}

#[derive(Deserialize)]
struct HistoryEntry {
    live_status: Option<u32>,
    title: Option<String>,
    show_title: Option<String>,
    author_name: Option<String>,
    author_mid: Option<u64>,
    cover: Option<String>,
    covers: Option<Vec<String>>,
    uri: Option<String>,
    history: Option<HistoryContent>,
    view_at: Option<u64>,
    kid: Option<u64>,
    progress: Option<i64>,
    duration: Option<u64>,
}

#[derive(Deserialize)]
struct HistoryContent {
    oid: Option<u64>,
    epid: Option<u64>,
    cid: Option<u64>,
    bvid: Option<String>,
    business: Option<String>,
    page: Option<u32>,
}

impl HistoryEntry {
    fn pgc_watch(&self) -> Option<PgcWatch> {
        let history = self.history.as_ref()?;
        if history.business.as_deref() != Some("pgc") {
            return None;
        }
        let season = self.kid.and_then(NonZeroU64::new).or_else(|| {
            let link = Url::parse(self.uri.as_deref()?).ok()?;
            match SeasonLink::from_url(&link)? {
                SeasonLink::Season(season) => Some(season),
                _ => None,
            }
        })?;
        Some(PgcWatch {
            season,
            episode: NonZeroU64::new(history.epid?)?,
            number: self.show_title.as_deref().and_then(|title| {
                super::super::pgc_browse::episode_number(title.trim().strip_prefix('第')?)
            }),
            viewed_at: viewed_at(self.view_at)?,
            progress: progress(self.progress),
            duration: self.duration.map(Duration::from_secs),
        })
    }

    fn into_watch_activity(self) -> Option<RemotePlaybackActivity> {
        let history = self.history?;
        let LinkTarget::Video(link) = history.target()? else {
            return None;
        };
        let bvid = match link.id {
            VideoId::Bv(bvid) => bvid,
            VideoId::Av(aid) => Bvid::from_aid(aid)?,
        };
        let progress = match progress(self.progress)? {
            Progress::Completed => WatchProgress::Completed,
            Progress::Elapsed(time) if !time.is_zero() => WatchProgress::At(time),
            Progress::Elapsed(_) => return None,
        };
        Some(RemotePlaybackActivity {
            bvid,
            part: link.part,
            cid: history.cid.and_then(NonZeroU64::new),
            watched_at: viewed_at(self.view_at)?,
            progress,
        })
    }

    fn into_item(self) -> Option<ListItem> {
        let progress = progress(self.progress);
        let key = self.history.as_ref().and_then(|history| {
            let business = history.business.as_deref()?.trim();
            if business.is_empty() || business.contains(',') {
                return None;
            }
            Some(ListKey::History(HistoryKey {
                business: business.to_owned(),
                kid: NonZeroU64::new(self.kid?)?,
            }))
        });
        let target = self
            .history
            .as_ref()
            .and_then(HistoryContent::target)
            .or_else(|| self.uri.as_deref().and_then(history_link))
            .map(|target| history_progress(target, progress));
        let name = self.title.and_then(title);
        let episode = self.show_title.and_then(title);
        let title = match (name, episode) {
            (Some(name), Some(episode))
                if self.history.as_ref().and_then(|h| h.business.as_deref()) == Some("pgc")
                    && name != episode =>
            {
                format!("{name} · {episode}")
            }
            (name, episode) => name.or(episode)?,
        };
        Some(ListItem {
            title,
            owner_id: self.author_mid.and_then(NonZeroU64::new),
            subtitle: self.author_name.unwrap_or_default(),
            cover: self
                .cover
                .as_deref()
                .and_then(cover)
                .or_else(|| self.covers.into_iter().flatten().find_map(|url| cover(&url))),
            target,
            key,
            progress,
            duration: self.duration.map(Duration::from_secs),
            viewed_at: viewed_at(self.view_at),
            is_live: match (self.history.as_ref().and_then(|h| h.business.as_deref()), self.live_status)
            {
                (Some("live"), Some(1)) => Some(true),
                (Some("live"), Some(0 | 2)) => Some(false),
                _ => None,
            },
            queueable: false,
        })
    }
}

fn viewed_at(seconds: Option<u64>) -> Option<DateTime<Utc>> {
    let seconds = NonZeroU64::new(seconds?)?;
    DateTime::from_timestamp(i64::try_from(seconds.get()).ok()?, 0)
}

impl HistoryContent {
    fn target(&self) -> Option<LinkTarget> {
        match self.business.as_deref() {
            Some("archive" | "") | None => {
                let Some(LinkTarget::Video(mut link)) = video(self.bvid.as_deref(), self.oid) else {
                    return None;
                };
                link.part = self.page.and_then(NonZeroU32::new);
                Some(LinkTarget::Video(link))
            }
            Some("pgc") => page_link("bangumi/play/ep", self.epid),
            Some("live") => NonZeroU64::new(self.oid?)
                .and_then(|id| LinkTarget::parse(&format!("https://live.bilibili.com/{id}"))),
            Some("article") => page_link("read/cv", self.oid),
            Some("article-list") => page_link("read/cv", self.cid),
            Some("cheese") => page_link("cheese/play/ep", self.epid),
            _ => None,
        }
    }
}

fn video(bvid: Option<&str>, aid: Option<u64>) -> Option<LinkTarget> {
    let id = bvid
        .and_then(Bvid::parse)
        .map(VideoId::Bv)
        .or_else(|| NonZeroU64::new(aid?).map(VideoId::Av))?;
    Some(LinkTarget::Video(VideoLink { id, part: None, start: None }))
}

fn page_link(path: &str, id: Option<u64>) -> Option<LinkTarget> {
    let id = NonZeroU64::new(id?)?;
    Url::parse(&format!("{SITE}{path}{id}")).ok().map(LinkTarget::Page)
}

pub(in crate::bilibili) fn progress(raw: Option<i64>) -> Option<Progress> {
    match raw? {
        -1 => Some(Progress::Completed),
        seconds => u64::try_from(seconds)
            .ok()
            .map(|seconds| Progress::Elapsed(Duration::from_secs(seconds))),
    }
}

fn history_progress(target: LinkTarget, progress: Option<Progress>) -> LinkTarget {
    let Some(start) = progress.map(Progress::start) else {
        return target;
    };
    match target {
        LinkTarget::Video(mut link) => {
            link.start = Some(start);
            LinkTarget::Video(link)
        }
        LinkTarget::Page(mut url) if SeasonLink::from_url(&url).is_some() => {
            url.query_pairs_mut().append_pair("t", &start.as_secs().to_string());
            LinkTarget::Page(url)
        }
        target => target,
    }
}

fn history_link(uri: &str) -> Option<LinkTarget> {
    if let Some(target) = LinkTarget::parse(uri) {
        return Some(target);
    }
    let url = Url::parse(uri).ok()?;
    let path = url.path().strip_prefix("/cheese/play/")?;
    if !is_main_host(url.host_str()?) {
        return None;
    }
    let (prefix, number) = path.split_at_checked(2)?;
    match prefix {
        "ep" => page_link("cheese/play/ep", number.parse().ok()),
        "ss" => page_link("cheese/play/ss", number.parse().ok()),
        _ => None,
    }
}

fn title(raw: String) -> Option<String> {
    let text = raw.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn cover(raw: &str) -> Option<String> {
    let url = cover_url(raw.trim())?;
    let host = url.host_str()?;
    (url.port().is_none() && (host.ends_with(".hdslb.com") || host.ends_with(".biliimg.com")))
        .then(|| url.into())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn pgc_browse_history_uses_season_cursor_and_episode_progress() {
        let history: History = serde_json::from_value(json!({
            "list": [
                {"view_at": 160, "progress": 13, "history": {"business": "archive", "oid": 11}},
                {
                    "view_at": 150, "progress": 471, "kid": 23, "show_title": "第7话 标题",
                    "history": {"business": "pgc", "oid": 2042, "epid": 42}
                }
            ]
        }))
        .unwrap();
        let cursor = history.next_position().unwrap();
        assert_eq!(cursor.item_id, 23);
        assert!(matches!(cursor.business, Some(HistoryBusiness::Season)));
        let watches = history.into_pgc_watches();
        assert_eq!(watches.len(), 1);
        assert_eq!(watches[0].season.get(), 23);
        assert_eq!(watches[0].episode.get(), 42);
        assert_eq!(watches[0].number, NonZeroU32::new(7));
        assert_eq!(watches[0].progress, Some(Progress::Elapsed(Duration::from_secs(471))));
    }

    #[test]
    fn recent_video_history_keeps_the_watched_part_and_completion() {
        let history: History = serde_json::from_value(json!({
            "list": [
                {"view_at": 150, "progress": -1, "history": {
                    "business": "archive", "bvid": "BV1xx411c7mD", "page": 2, "cid": 22
                }},
                {"view_at": 140, "progress": 16, "history": {
                    "business": "archive", "bvid": "BV1Q541167Qg", "page": 1, "cid": 33
                }},
                {"view_at": 130, "progress": 0, "history": {
                    "business": "archive", "bvid": "BV1xx411c7mD", "page": 1, "cid": 11
                }},
                {"view_at": 120, "progress": -1, "kid": 23, "history": {
                    "business": "pgc", "bvid": "BV1xx411c7mD", "epid": 42
                }},
                {"view_at": 0, "progress": -1, "history": {
                    "business": "archive", "bvid": "BV1xx411c7mD", "page": 1, "cid": 11
                }}
            ]
        }))
        .unwrap();
        let watches = history.into_watch_activity();
        let entries = watches.videos;
        let seasons = watches.seasons;
        assert_eq!(seasons.len(), 1);
        assert_eq!(seasons[0].progress, Some(Progress::Completed));
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].bvid, Bvid::parse("BV1xx411c7mD").unwrap());
        assert_eq!(entries[0].cid, NonZeroU64::new(22));
        assert_eq!(entries[0].part, NonZeroU32::new(2));
        assert_eq!(entries[0].watched_at.timestamp(), 150);
        assert_eq!(entries[0].progress, WatchProgress::Completed);
        assert_eq!(entries[1].progress, WatchProgress::At(Duration::from_secs(16)));
    }

    #[test]
    fn history_categories_are_read_from_the_response_even_when_the_list_is_empty() {
        let mut result: History = serde_json::from_value(json!({
            "list": null,
            "tab": [
                {"type": "all", "name": "全部"},
                {"type": "archive", "name": "视频"},
                {"type": "new-content", "name": "新内容"}
            ]
        }))
        .unwrap();
        assert_eq!(
            result.take_categories().unwrap(),
            vec![
                HistoryCategory { kind: "archive".into(), name: "视频".into() },
                HistoryCategory {
                    kind: "new-content".into(), name: "新内容".into()
                },
            ]
        );
        assert!(result.into_items().is_empty());
    }

    #[test]
    fn history_uses_the_server_cursor_before_the_last_row() {
        for (cursor, expected) in [
            (json!({"max": 11, "view_at": 140}), Some((11, 140))),
            (json!({"max": 11, "view_at": 0}), None),
            (json!(null), Some((42, 120))),
        ] {
            let result: History = serde_json::from_value(json!({
                "cursor": cursor,
                "list": [{"view_at": 120, "history": {"oid": 42}}]
            }))
            .unwrap();
            assert_eq!(
                result
                    .next_position()
                    .map(|position| (position.item_id, position.viewed_at.get())),
                expected
            );
        }
    }

    #[test]
    fn history_keeps_the_delete_key_and_resumes_the_recorded_part() {
        for (raw, expected, start) in [
            (
                Some(91),
                Some(Progress::Elapsed(Duration::from_secs(91))),
                Some(Duration::from_secs(91)),
            ),
            (Some(0), Some(Progress::Elapsed(Duration::ZERO)), Some(Duration::ZERO)),
            (Some(-1), Some(Progress::Completed), Some(Duration::ZERO)),
            (None, None, None),
        ] {
            let history: History = serde_json::from_value(json!({
                "list": [{
                    "title": "分 P 视频",
                    "kid": 91,
                    "progress": raw,
                    "duration": 220,
                    "view_at": 1700000000,
                    "history": {"business": "archive", "oid": 42, "page": 2}
                }]
            }))
            .unwrap();
            let mut rows = history.into_items();
            let row = rows.pop().unwrap();
            assert_eq!(
                row.key,
                Some(ListKey::History(HistoryKey {
                    business: "archive".into(),
                    kid: NonZeroU64::new(91).unwrap(),
                }))
            );
            assert_eq!(row.progress, expected);
            assert_eq!(row.viewed_at.map(|date| date.timestamp()), Some(1_700_000_000));
            assert_eq!(
                row.target,
                Some(LinkTarget::Video(VideoLink {
                    id: VideoId::Av(NonZeroU64::new(42).unwrap()),
                    part: NonZeroU32::new(2),
                    start,
                }))
            );
        }
    }

    #[test]
    fn live_history_keeps_known_status_and_does_not_guess_missing_status() {
        let history: History = serde_json::from_value(json!({"list":[
            {"title":"a","history":{"business":"live","oid":1},"live_status":1},
            {"title":"b","history":{"business":"live","oid":2},"live_status":0},
            {"title":"c","history":{"business":"live","oid":3}}
        ]}))
        .unwrap();
        assert_eq!(
            history.into_items().iter().map(|item| item.is_live).collect::<Vec<_>>(),
            [Some(true), Some(false), None]
        );
    }

    #[test]
    fn history_keeps_the_series_title_episode_and_position() {
        let history: History = serde_json::from_value(json!({
            "list": [{
                "title": "作品名", "show_title": "第 2 集", "progress": 23, "kid": 17,
                "history": {"business": "pgc", "epid": 42}
            }]
        }))
        .unwrap();
        let row = history.into_items().pop().unwrap();
        assert_eq!(row.title, "作品名 · 第 2 集");
        assert_eq!(
            row.target,
            LinkTarget::parse("https://www.bilibili.com/bangumi/play/ep42?t=23")
        );
    }

    #[test]
    fn history_course_link_carries_the_recorded_start() {
        let result: History = serde_json::from_value(json!({
            "list": [{
                "title": "课程",
                "progress": 23,
                "uri": "https://www.bilibili.com/cheese/play/ep42",
                "history": {"business": "cheese"}
            }]
        }))
        .unwrap();
        let row = result.into_items().pop().unwrap();
        assert_eq!(
            row.target,
            Some(LinkTarget::Page(
                Url::parse("https://www.bilibili.com/cheese/play/ep42?t=23").unwrap()
            ))
        );
    }

    #[test]
    fn watch_later_membership_does_not_depend_on_displayable_metadata() {
        let result: WatchLater = serde_json::from_value(json!({"list": [{"aid": 41}]})).unwrap();
        assert!(result.contains(NonZeroU64::new(41).unwrap()));
        assert!(!result.contains(NonZeroU64::new(42).unwrap()));
        assert!(result.into_items().is_empty());
    }

    #[test]
    fn watch_later_queue_preserves_playable_upload_order() {
        let result: WatchLater = serde_json::from_value(json!({
            "list": [
                {"title": "已失效", "aid": 41, "cid": 0},
                {"title": "先播", "aid": 42, "cid": 11},
                {"title": "番剧", "aid": 43, "cid": 12, "bangumi": {"ep_id": 1}},
                {"title": "课堂", "aid": 44, "cid": 13, "is_pugv": true},
                {"title": "后播", "aid": 45, "cid": 14}
            ]
        }))
        .unwrap();
        let items = result.into_items();
        assert_eq!(items[0].key, Some(ListKey::WatchLater(NonZeroU64::new(41).unwrap())));
        assert!(matches!(items[2].target, Some(LinkTarget::Page(_))));
        assert!(matches!(items[3].target, Some(LinkTarget::Page(_))));
        let titles = items
            .into_iter()
            .filter_map(ListItem::into_queued_episode)
            .map(|episode| episode.title)
            .collect::<Vec<_>>();
        assert_eq!(titles, ["先播", "后播"]);
    }
}
