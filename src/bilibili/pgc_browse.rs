use std::{collections::BTreeMap, num::NonZeroU64};

use crate::bilibili::network::ResponseRead;
use super::{
    API, Api, RequestError, SITE, api_error, http_error,
    pgc::{FollowStatus, SeasonLink},
    sized_cover_url,
};
use serde::Deserialize;
use ureq::http::HeaderValue;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowseKind {
    Anime,
    Film,
}

impl BrowseKind {
    fn follow_type(self) -> &'static str {
        match self {
            Self::Anime => "1",
            Self::Film => "2",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum FilmCategory {
    #[default]
    All,
    Movie,
    Series,
    Documentary,
    Variety,
}

impl FilmCategory {
    pub const ALL: [Self; 5] = [
        Self::All,
        Self::Movie,
        Self::Series,
        Self::Documentary,
        Self::Variety,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Movie => "电影",
            Self::Series => "电视剧",
            Self::Documentary => "纪录片",
            Self::Variety => "综艺",
        }
    }

    fn index_type(self) -> &'static str {
        match self {
            Self::All => "102",
            Self::Movie => "2",
            Self::Series => "5",
            Self::Documentary => "3",
            Self::Variety => "7",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum IndexCategory {
    Anime,
    Film(FilmCategory),
}

impl IndexCategory {
    fn query(self) -> (&'static str, &'static str) {
        match self {
            Self::Anime => ("season_type", "1"),
            Self::Film(category) => ("index_type", category.index_type()),
        }
    }
}

pub struct PgcCard {
    pub target: SeasonLink,
    pub title: String,
    pub cover: Option<String>,
    pub badge: Option<String>,
    pub details: Vec<String>,
}

pub struct CardPage {
    pub cards: Vec<PgcCard>,
    pub has_next: bool,
}

pub struct AirDay {
    pub timestamp: u64,
    pub date: String,
    pub weekday: u8,
    pub today: bool,
    pub cards: Vec<PgcCard>,
}

#[derive(Clone)]
pub struct IndexFilters(Vec<IndexGroup>);

#[derive(Clone)]
pub struct IndexGroup {
    pub name: String,
    field: IndexField,
    options: Vec<IndexOption>,
    selected: usize,
}

#[derive(Clone)]
enum IndexField {
    Order,
    Filter(String),
}

#[derive(Clone)]
struct IndexOption {
    name: String,
    keyword: String,
    sort: Option<String>,
}

impl IndexGroup {
    pub fn options(&self) -> impl Iterator<Item = &str> {
        self.options.iter().map(|option| option.name.as_str())
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn label(&self) -> String {
        format!("{} · {}", self.name, self.options[self.selected].name)
    }
}

impl IndexFilters {
    pub fn groups(&self) -> &[IndexGroup] {
        &self.0
    }

    pub fn select(&mut self, group: usize, option: usize) -> bool {
        let Some(group) = self.0.get_mut(group) else {
            return false;
        };
        if option >= group.options.len() || option == group.selected {
            return false;
        }
        group.selected = option;
        true
    }

    fn query(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().flat_map(|group| {
            let option = &group.options[group.selected];
            let key = match &group.field {
                IndexField::Order => "order",
                IndexField::Filter(field) => field,
            };
            [(key, option.keyword.as_str())]
                .into_iter()
                .chain(option.sort.as_deref().map(|sort| ("sort", sort)))
        })
    }
}

impl Api {
    pub fn pgc_recommendations(
        &self,
        kind: BrowseKind,
        page: u32,
    ) -> Result<CardPage, RequestError> {
        let page = page.to_string();
        let query = [
            ("st", "1"),
            ("order", "3"),
            ("season_version", "-1"),
            ("spoken_language_type", "-1"),
            ("area", "-1"),
            ("is_finish", "-1"),
            ("copyright", "-1"),
            ("season_status", "-1"),
            ("season_month", "-1"),
            ("year", "-1"),
            ("style_id", "-1"),
            ("sort", "0"),
            ("season_type", "1"),
            ("pagesize", "20"),
            ("type", "1"),
            ("page", page.as_str()),
        ];
        self.pgc_index_cards(query.into_iter().chain(
            (kind == BrowseKind::Film).then(|| IndexCategory::Film(FilmCategory::All).query()),
        ))
    }

    pub fn pgc_index_filters(&self, category: IndexCategory) -> Result<IndexFilters, RequestError> {
        let response: IndexConditions = self.get(
            "/pgc/season/index/condition",
            SITE,
            &[("type", "0"), category.query()],
        )?;
        Ok(response.into_filters())
    }

    pub fn pgc_index_page(
        &self,
        category: IndexCategory,
        filters: &IndexFilters,
        page: u32,
    ) -> Result<CardPage, RequestError> {
        let page = page.to_string();
        self.pgc_index_cards(filters.query().chain([
            ("type", "0"),
            category.query(),
            ("page", page.as_str()),
            ("pagesize", "21"),
        ]))
    }

    fn pgc_index_cards<'a>(
        &self,
        query: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<CardPage, RequestError> {
        let response: IndexResponse = self
            .get_envelope("/pgc/season/index/result", SITE, query, None)?
            .into_data()?;
        let items = response.list.unwrap_or_default();
        Ok(CardPage {
            has_next: response.has_next == Some(1) && !items.is_empty(),
            cards: items.into_iter().filter_map(IndexItem::into_card).collect(),
        })
    }

    pub fn pgc_follows(
        &self,
        kind: BrowseKind,
        page: u64,
        uid: NonZeroU64,
        cookie: &HeaderValue,
        status: Option<FollowStatus>,
    ) -> Result<CardPage, RequestError> {
        const PAGE_SIZE: u64 = 20;
        let mut query = vec![
            ("vmid", uid.to_string()),
            ("type", kind.follow_type().to_owned()),
            ("pn", page.to_string()),
            ("ps", PAGE_SIZE.to_string()),
        ];
        if let Some(status) = status {
            query.push(("follow_status", status.code().to_string()));
        }
        let response: FollowResponse = self
            .get_envelope("/x/space/bangumi/follow/list", SITE, query, Some(cookie))?
            .into_data()?;
        let items = response.list.unwrap_or_default();
        let has_next = !items.is_empty()
            && response
                .total
                .map_or(items.len() >= PAGE_SIZE as usize, |total| {
                    page.saturating_mul(PAGE_SIZE) < total
                });
        Ok(CardPage {
            has_next,
            cards: items
                .into_iter()
                .filter_map(FollowItem::into_card)
                .collect(),
        })
    }

    pub fn pgc_schedule(&self) -> Result<Vec<AirDay>, RequestError> {
        let mut days = BTreeMap::new();
        for timeline in [Timeline::Anime, Timeline::ChineseAnimation] {
            for day in self.pgc_timeline(timeline)? {
                let entry = days.entry(day.date_ts).or_insert_with(|| AirDay {
                    timestamp: day.date_ts,
                    date: day.date,
                    weekday: day.day_of_week,
                    today: day.is_today == 1,
                    cards: Vec::new(),
                });
                entry.cards.extend(
                    day.episodes
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(AirEpisode::into_card),
                );
            }
        }
        for day in days.values_mut() {
            day.cards
                .sort_by(|left, right| left.details.first().cmp(&right.details.first()));
        }
        Ok(days.into_values().collect())
    }

    fn pgc_timeline(&self, timeline: Timeline) -> Result<Vec<TimelineDay>, RequestError> {
        let response: TimelineResponse = self
            .transport
            .get(format!("{API}/pgc/web/timeline"))
            .header("Referer", SITE)
            .header("Accept", "application/json")
            .query_pairs([("types", timeline.code()), ("before", "6"), ("after", "6")])
            .call()
            .map_err(http_error)?
            .read_json()
            .map_err(http_error)?;
        if response.code != 0 {
            return Err(api_error(response.code, response.message));
        }
        Ok(response.result.unwrap_or_default())
    }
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
        let groups = (!order.is_empty())
            .then_some(IndexGroup {
                name: "排序".into(),
                field: IndexField::Order,
                options: order,
                selected: 0,
            })
            .into_iter()
            .chain(
                self.filter
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|filter| {
                        let options = filter
                            .values
                            .unwrap_or_default()
                            .into_iter()
                            .map(|value| IndexOption {
                                name: value.name,
                                keyword: value.keyword,
                                sort: None,
                            })
                            .collect::<Vec<_>>();
                        (!options.is_empty()).then_some(IndexGroup {
                            name: filter.name,
                            field: IndexField::Filter(filter.field),
                            options,
                            selected: 0,
                        })
                    }),
            );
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
        Some(PgcCard {
            target: SeasonLink::Season(self.season_id.and_then(NonZeroU64::new)?),
            title: self.title,
            cover: self
                .cover
                .as_deref()
                .and_then(|cover| sized_cover_url(cover, 300, 400))
                .map(Into::into),
            badge: nonempty(self.badge),
            details: details([self.index_show, self.order]),
        })
    }
}

#[derive(Deserialize)]
struct FollowResponse {
    list: Option<Vec<FollowItem>>,
    total: Option<u64>,
}

#[derive(Deserialize)]
struct FollowItem {
    season_id: Option<u64>,
    title: String,
    cover: Option<String>,
    badge: Option<String>,
    new_ep: Option<FollowEpisode>,
    progress: Option<String>,
    renewal_time: Option<String>,
}

#[derive(Deserialize)]
struct FollowEpisode {
    index_show: Option<String>,
}

impl FollowItem {
    fn into_card(self) -> Option<PgcCard> {
        Some(PgcCard {
            target: SeasonLink::Season(self.season_id.and_then(NonZeroU64::new)?),
            title: self.title,
            cover: self
                .cover
                .as_deref()
                .and_then(|cover| sized_cover_url(cover, 300, 400))
                .map(Into::into),
            badge: nonempty(self.badge),
            details: details([
                self.new_ep.and_then(|episode| episode.index_show),
                self.progress.or(self.renewal_time),
            ]),
        })
    }
}

#[derive(Clone, Copy)]
enum Timeline {
    Anime,
    ChineseAnimation,
}

impl Timeline {
    fn code(self) -> &'static str {
        match self {
            Self::Anime => "1",
            Self::ChineseAnimation => "4",
        }
    }
}

#[derive(Deserialize)]
struct TimelineResponse {
    code: i32,
    message: Option<String>,
    result: Option<Vec<TimelineDay>>,
}

#[derive(Deserialize)]
struct TimelineDay {
    date: String,
    date_ts: u64,
    day_of_week: u8,
    is_today: u8,
    episodes: Option<Vec<AirEpisode>>,
}

#[derive(Deserialize)]
struct AirEpisode {
    season_id: Option<u64>,
    episode_id: Option<u64>,
    published: Option<u8>,
    title: String,
    cover: Option<String>,
    pub_index: Option<String>,
    pub_time: Option<String>,
    delay: Option<u8>,
    delay_reason: Option<String>,
}

impl AirEpisode {
    fn into_card(self) -> Option<PgcCard> {
        let episode = self
            .episode_id
            .and_then(NonZeroU64::new)
            .filter(|_| self.published != Some(0));
        let target = match episode {
            Some(episode) => SeasonLink::Episode(episode),
            None => SeasonLink::Season(self.season_id.and_then(NonZeroU64::new)?),
        };
        Some(PgcCard {
            target,
            title: self.title,
            cover: self
                .cover
                .as_deref()
                .and_then(|cover| sized_cover_url(cover, 300, 400))
                .map(Into::into),
            badge: (self.delay == Some(1)).then(|| "延期".into()),
            details: details([self.pub_time, self.pub_index, self.delay_reason]),
        })
    }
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
