use app_core::{
    list::HistoryPosition,
    pgc_browse::{
        BrowseKind, CardPage, FilmCategory, FollowPage, FollowPosition, FollowedSeason, IndexCategory,
        IndexField, IndexFilters, IndexGroup, IndexOption, PgcCard, PgcWatchPage, SeasonDirectory,
    },
};
use std::{
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

use super::{
    Api, Flag, RequestError, SITE,
    pgc::{FollowStatus, SeasonLink},
    image_url,
};

use chrono::{FixedOffset, NaiveDateTime};
use serde::Deserialize;

use http::HeaderValue;

const REGION_KEY: &str = "area";
const STYLE_KEY: &str = "style_id";
const YEAR_KEY: &str = "year";
const STATUS_KEY: &str = "is_finish";
const VERSION_KEY: &str = "season_version";

impl Api {
    fn pgc_index_cards<'a>(
        &self,
        query: impl IntoIterator<Item = (&'a str, &'a str)>,
        cookie: Option<&HeaderValue>,
    ) -> Result<CardPage, RequestError> {
        let response: IndexResponse = self
            .get_envelope("/pgc/season/index/result", SITE, query, cookie)?
            .into_data()?;
        let items = response.list.unwrap_or_default();
        Ok(CardPage {
            has_next: response.has_next == Some(1) && !items.is_empty(),
            cards: items.into_iter().filter_map(IndexItem::into_card).collect(),
        })
    }
}

impl SeasonDirectory for Api {
    fn pgc_recommendations(
        &self,
        kind: BrowseKind,
        page: NonZeroU32,
        cookie: Option<&HeaderValue>,
    ) -> Result<CardPage, RequestError> {
        let page = page.to_string();
        let query = [
            ("st", "1"),
            ("order", "3"),
            (VERSION_KEY, "-1"),
            ("spoken_language_type", "-1"),
            (REGION_KEY, "-1"),
            (STATUS_KEY, "-1"),
            ("copyright", "-1"),
            ("season_status", "-1"),
            ("season_month", "-1"),
            (YEAR_KEY, "-1"),
            (STYLE_KEY, "-1"),
            ("sort", "0"),
            ("season_type", "1"),
            ("pagesize", "20"),
            ("type", "1"),
            ("page", page.as_str()),
        ];
        self.pgc_index_cards(
            query.into_iter().chain(
                (kind == BrowseKind::Film)
                    .then(|| category_query(IndexCategory::Film(FilmCategory::All))),
            ),
            cookie,
        )
    }

    fn pgc_index_filters(
        &self,
        category: IndexCategory,
        cookie: Option<&HeaderValue>,
    ) -> Result<IndexFilters, RequestError> {
        let response: IndexConditions = self
            .get_envelope(
                "/pgc/season/index/condition",
                SITE,
                [("type", "0"), category_query(category)],
                cookie,
            )?
            .into_data()?;
        Ok(response.into_filters())
    }

    fn pgc_index_page(
        &self,
        category: IndexCategory,
        filters: &IndexFilters,
        page: NonZeroU32,
        cookie: Option<&HeaderValue>,
    ) -> Result<CardPage, RequestError> {
        if filters.has_multiple() {
            return Err(RequestError::Unavailable("索引多选需要分批查询。".into()));
        }
        let page = page.to_string();
        self.pgc_index_cards(
            filter_query(filters).chain([
                ("type", "0"),
                category_query(category),
                ("page", page.as_str()),
                ("pagesize", "21"),
            ]),
            cookie,
        )
    }

    fn pgc_follows(
        &self,
        kind: BrowseKind,
        page: u64,
        uid: NonZeroU64,
        cookie: &HeaderValue,
        status: Option<FollowStatus>,
    ) -> Result<FollowPage, RequestError> {
        const PAGE_SIZE: u64 = 30;
        let query = [
            ("vmid", uid.to_string()),
            ("type", follow_type(kind).to_owned()),
            ("pn", page.to_string()),
            ("ps", PAGE_SIZE.to_string()),
            ("follow_status", status.map_or(0, super::pgc::follow_code).to_string()),
        ];
        let response: FollowResponse = self
            .get_envelope("/x/space/bangumi/follow/list", SITE, query, Some(cookie))?
            .into_data()?;
        let items = response.list.unwrap_or_default();
        let page_size = response.ps.filter(|&ps| ps > 0).unwrap_or(PAGE_SIZE);
        let has_next = !items.is_empty()
            && response.total.map_or(items.len() as u64 >= page_size, |total| {
                page.saturating_mul(page_size) < total
            });
        Ok(FollowPage {
            has_next,
            total: response.total,
            items: items
                .into_iter()
                .map(|item| item.into_follow(status))
                .collect::<Result<_, _>>()?,
        })
    }

    fn pgc_watch_page(
        &self,
        after: Option<HistoryPosition>,
        cookie: &HeaderValue,
    ) -> Result<PgcWatchPage, RequestError> {
        self.season_watch_history(after, cookie)
    }
}

fn follow_type(kind: BrowseKind) -> &'static str {
    match kind {
        BrowseKind::Anime => "1",
        BrowseKind::Film => "2",
    }
}

fn category_query(category: IndexCategory) -> (&'static str, &'static str) {
    match category {
        IndexCategory::Anime => ("season_type", "1"),
        IndexCategory::Film(category) => (
            "index_type",
            match category {
                FilmCategory::All => "102",
                FilmCategory::Movie => "2",
                FilmCategory::Series => "5",
                FilmCategory::Documentary => "3",
                FilmCategory::Variety => "7",
            },
        ),
    }
}

fn filter_query(filters: &IndexFilters) -> impl Iterator<Item = (&str, &str)> {
    filters.groups().iter().flat_map(|group| {
        let option = group.selected_option();
        let key = match group.field() {
            IndexField::Order => "order",
            IndexField::Region => REGION_KEY,
            IndexField::Style => STYLE_KEY,
            IndexField::Year => YEAR_KEY,
            IndexField::ReleaseDate => "release_date",
            IndexField::Status => STATUS_KEY,
            IndexField::Version => VERSION_KEY,
            IndexField::Filter(field) => field,
        };
        [(key, option.keyword.as_str())]
            .into_iter()
            .chain(option.sort.as_deref().map(|sort| ("sort", sort)))
    })
}

#[derive(Deserialize)]
struct IndexConditions {
    filter: Option<Vec<FilterCondition>>,
    order: Option<Vec<SortCondition>>,
}

impl IndexConditions {
    fn into_filters(self) -> IndexFilters {
        let order = self
            .order
            .unwrap_or_default()
            .into_iter()
            .map(|order| IndexOption {
                name: order.name,
                keyword: order.field,
                sort: order.sort,
            })
            .collect::<Vec<_>>();
        let groups = IndexGroup::new("排序".into(), IndexField::Order, order)
            .into_iter()
            .chain(self.filter.unwrap_or_default().into_iter().filter_map(|filter| {
                let options = filter
                    .values
                    .unwrap_or_default()
                    .into_iter()
                    .map(|value| IndexOption {
                        name: value.name,
                        keyword: value.keyword,
                        sort: None,
                    })
                    .collect();
                let field = match filter.field.as_str() {
                    REGION_KEY => IndexField::Region,
                    STYLE_KEY => IndexField::Style,
                    YEAR_KEY => IndexField::Year,
                    "release_date" => IndexField::ReleaseDate,
                    STATUS_KEY => IndexField::Status,
                    VERSION_KEY => IndexField::Version,
                    _ => IndexField::Filter(filter.field),
                };
                IndexGroup::new(filter.name, field, options)
            }));
        IndexFilters(groups.collect())
    }
}

#[derive(Deserialize)]
struct FilterCondition {
    field: String,
    name: String,
    values: Option<Vec<FilterValue>>,
}

#[derive(Deserialize)]
struct FilterValue {
    keyword: String,
    name: String,
}

#[derive(Deserialize)]
struct SortCondition {
    field: String,
    name: String,
    sort: Option<String>,
}

#[derive(Deserialize)]
struct IndexResponse {
    has_next: Option<u8>,
    list: Option<Vec<IndexItem>>,
}

#[derive(Deserialize)]
struct IndexItem {
    season_id: Option<u64>,
    title: String,
    cover: Option<String>,
    badge: Option<String>,
    index_show: Option<String>,
    order: Option<String>,
}

impl IndexItem {
    fn into_card(self) -> Option<PgcCard> {
        let season = self.season_id.and_then(NonZeroU64::new)?;
        Some(PgcCard {
            target: SeasonLink::Season(season),
            season_id: Some(season),
            title: self.title,
            cover: self.cover.as_deref().and_then(image_url).map(Into::into),
            badge: nonempty(self.badge),
            details: details([self.index_show, self.order]),
        })
    }
}

#[derive(Deserialize)]
struct FollowResponse {
    list: Option<Vec<FollowItem>>,
    ps: Option<u64>,
    total: Option<u64>,
}

#[derive(Deserialize)]
struct FollowArea {
    name: String,
}

#[derive(Deserialize)]
struct FollowItem {
    season_id: Option<u64>,
    title: String,
    cover: Option<String>,
    badge: Option<String>,
    season_type_name: Option<String>,
    areas: Option<Vec<FollowArea>>,
    new_ep: Option<FollowEpisode>,
    progress: Option<String>,
    renewal_time: Option<String>,
    follow_status: Option<u8>,
    is_finish: Option<Flag>,
    is_new: Option<Flag>,
    total_count: Option<i64>,
}

#[derive(Deserialize)]
struct FollowEpisode {
    index_show: Option<String>,
    title: Option<String>,
    pub_time: Option<String>,
}

impl FollowItem {
    fn into_follow(self, requested: Option<FollowStatus>) -> Result<FollowedSeason, RequestError> {
        let id = self
            .season_id
            .and_then(NonZeroU64::new)
            .ok_or_else(|| RequestError::InvalidResponse("哔哩哔哩返回了没有作品编号的追番。".into()))?;
        let status = match self.follow_status {
            Some(1) => Some(FollowStatus::Plan),
            Some(2) => Some(FollowStatus::Watching),
            Some(3) => Some(FollowStatus::Finished),
            Some(0) | None => Some(requested.unwrap_or(FollowStatus::Watching)),
            _ => requested,
        }
        .ok_or_else(|| RequestError::InvalidResponse("哔哩哔哩返回了未知的追番状态。".into()))?;
        let episode = self.new_ep.as_ref();
        let index = episode.and_then(|ep| ep.index_show.as_deref());
        let complete = index.and_then(|text| episode_number(text.strip_prefix('全')?));
        let latest = index
            .and_then(|text| episode_number(text.strip_prefix("更新至第")?))
            .or_else(|| episode.and_then(|ep| ep.title.as_deref()?.parse().ok()));
        let updated_at = episode.and_then(|ep| {
            let time =
                NaiveDateTime::parse_from_str(ep.pub_time.as_deref()?, "%Y-%m-%d %H:%M:%S").ok()?;
            let offset = FixedOffset::east_opt(8 * 3600)?;
            Some(time.and_local_timezone(offset).single()?.to_utc())
        });
        let progress_text = nonempty(self.progress);
        let position = progress_text.as_deref().and_then(follow_position);
        let index_show = self.new_ep.and_then(|episode| nonempty(episode.index_show));
        let area = self
            .areas
            .into_iter()
            .flatten()
            .find_map(|area| nonempty(Some(area.name)));
        let type_name = nonempty(self.season_type_name);
        let meta = follow_meta(type_name.as_deref(), area.as_deref(), index_show.as_deref());
        Ok(FollowedSeason {
            id,
            status,
            total: complete.or_else(|| NonZeroU32::new(u32::try_from(self.total_count?).ok()?)),
            latest,
            ongoing: complete.is_none() && self.is_finish.is_none_or(|flag| !flag.enabled()),
            unread: self.is_new.is_some_and(Flag::enabled),
            updated_at,
            position,
            watch: None,
            meta,
            progress_text: progress_text.clone(),
            card: PgcCard {
                target: SeasonLink::Season(id),
                season_id: Some(id),
                title: self.title,
                cover: self.cover.as_deref().and_then(image_url).map(Into::into),
                badge: nonempty(self.badge),
                details: details([index_show, progress_text.or(self.renewal_time)]),
            },
        })
    }
}

fn follow_meta(type_name: Option<&str>, area: Option<&str>, index_show: Option<&str>) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(kind) = type_name {
        parts.push(kind);
    }
    if let Some(area) = area
        && !parts.contains(&area)
    {
        parts.push(area);
    }
    if let Some(show) = index_show {
        let release_only = show.trim().ends_with("上映");
        if (!release_only || parts.is_empty()) && !parts.contains(&show) {
            parts.push(show);
        }
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

pub(super) fn episode_number(text: &str) -> Option<NonZeroU32> {
    let end = text.find(['话', '集', '期', '節', '节'])?;
    text[..end].trim().parse().ok()
}

fn parse_elapsed(text: &str) -> Option<Duration> {
    let token = text.split_whitespace().rev().find(|part| part.contains(':'))?;
    let parts = token.trim().split(':').collect::<Vec<_>>();
    let (hours, minutes, seconds) = match parts.as_slice() {
        [minutes, seconds] => (0, minutes.parse::<u64>().ok()?, seconds.parse::<u64>().ok()?),
        [hours, minutes, seconds] => (
            hours.parse::<u64>().ok()?,
            minutes.parse::<u64>().ok()?,
            seconds.parse::<u64>().ok()?,
        ),
        _ => return None,
    };
    if seconds >= 60 || (parts.len() == 3 && minutes >= 60) {
        return None;
    }
    Some(Duration::from_secs(
        hours
            .checked_mul(3600)?
            .checked_add(minutes.checked_mul(60)?)?
            .checked_add(seconds)?,
    ))
}

fn follow_position(text: &str) -> Option<FollowPosition> {
    let trimmed = text.trim();
    if let Some(rest) = trimmed.strip_prefix("看到第") {
        let episode = episode_number(rest)?;
        let elapsed = rest
            .split_once(['话', '集', '期', '節', '节'])
            .and_then(|(_, time)| parse_elapsed(time));
        return Some(FollowPosition { episode: Some(episode), elapsed });
    }
    if let Some(rest) = trimmed.strip_prefix("看到") {
        let elapsed = parse_elapsed(rest)?;
        return Some(FollowPosition { episode: None, elapsed: Some(elapsed) });
    }
    None
}

fn details<const N: usize>(fields: [Option<String>; N]) -> Vec<String> {
    let mut details = Vec::new();
    for value in fields.into_iter().filter_map(nonempty) {
        if !details.contains(&value) {
            details.push(value);
        }
    }
    details
}

fn nonempty(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn followed_season_distinguishes_unwatched_updates_from_caught_up_and_ended_seasons() {
        for (finished, latest, expected) in [
            (false, "更新至第8话", true),
            (false, "更新至第7话", false),
            (true, "全12话", false),
        ] {
            let wire: FollowItem = serde_json::from_value(serde_json::json!({
                "season_id": 42,
                "title": "追番测试",
                "follow_status": 2,
                "total_count": 12,
                "is_finish": finished,
                "is_new": 1,
                "new_ep": {"index_show": latest, "pub_time": "2026-12-08 09:00:00"},
                "progress": "看到第07话 07:51"
            }))
            .unwrap();
            let item = wire.into_follow(None).unwrap();
            assert_eq!(item.status, FollowStatus::Watching);
            assert_eq!(item.total.unwrap().get(), 12);
            assert_eq!(item.position().unwrap().episode.unwrap().get(), 7);
            assert_eq!(item.position().unwrap().elapsed, Some(Duration::from_secs(471)));
            assert_eq!(item.has_update(), expected);
        }
    }

    #[test]
    fn followed_movie_parses_timestamp_only_progress_and_metadata_without_failing_zero_status() {
        let wire: FollowItem = serde_json::from_value(serde_json::json!({
            "season_id": 99,
            "title": "刀剑神域进击篇：无星之夜",
            "season_type_name": "电影",
            "areas": [{"name": "日本"}],
            "follow_status": 0,
            "total_count": 1,
            "is_finish": 1,
            "new_ep": {"index_show": "2021-10-30上映"},
            "progress": "看到 0:01"
        }))
        .unwrap();
        let item = wire.into_follow(None).unwrap();
        assert_eq!(item.status, FollowStatus::Watching);
        assert_eq!(item.meta.as_deref(), Some("电影 · 日本"));
        assert_eq!(item.progress_text.as_deref(), Some("看到 0:01"));
        assert_eq!(
            item.position(),
            Some(FollowPosition {
                episode: None,
                elapsed: Some(Duration::from_secs(1))
            })
        );
    }

    #[test]
    fn directory_filters_keep_dynamic_fields_and_reset_without_changing_sort() {
        let conditions: IndexConditions = serde_json::from_value(serde_json::json!({
            "order": [
                {"field": "recent", "name": "最新", "sort": "0"},
                {"field": "view", "name": "最多播放", "sort": "1"}
            ],
            "filter": [
                {"field": "empty", "name": "无选项", "values": []},
                {"field": "area", "name": "地区", "values": [
                    {"keyword": "-1", "name": "全部"},
                    {"keyword": "2", "name": "日本"}
                ]},
                {"field": "future_field", "name": "地区", "values": [
                    {"keyword": "-1", "name": "全部"},
                    {"keyword": "新地区", "name": "新地区"}
                ]}
            ]
        }))
        .unwrap();
        let mut filters = conditions.into_filters();
        assert_eq!(filters.groups().len(), 3);
        assert!(matches!(filters.groups()[1].field(), IndexField::Region));
        assert_eq!(filters.groups()[1].name(), "地区");
        assert!(filters.groups()[1].active_option().is_none());
        assert!(
            matches!(filters.groups()[2].field(), IndexField::Filter(field) if field == "future_field")
        );
        assert!(!filters.select(1, 2));
        assert_eq!(
            filter_query(&filters).collect::<Vec<_>>(),
            [
                ("order", "recent"),
                ("sort", "0"),
                ("area", "-1"),
                ("future_field", "-1")
            ]
        );
        assert!(filters.select(0, 1));
        assert!(filters.select(1, 1));
        assert!(filters.select(2, 1));
        assert_eq!(filters.groups()[1].active_option().unwrap().name, "日本");
        assert_eq!(
            filter_query(&filters).collect::<Vec<_>>(),
            [
                ("order", "view"),
                ("sort", "1"),
                ("area", "2"),
                ("future_field", "新地区")
            ]
        );
        assert!(filters.reset());
        assert!(filters.groups()[1].active_option().is_none());
        assert_eq!(
            filter_query(&filters).collect::<Vec<_>>(),
            [("order", "view"), ("sort", "1"), ("area", "-1"), ("future_field", "-1")]
        );
        assert!(!filters.reset());
    }
}
