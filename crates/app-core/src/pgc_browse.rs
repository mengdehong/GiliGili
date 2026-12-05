use crate::{
    RequestError,
    pgc::{FollowStatus, SeasonLink},
};
use http::HeaderValue;
use std::num::{NonZeroU32, NonZeroU64};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowseKind {
    Anime,
    Film,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum IndexCategory {
    Anime,
    Film(FilmCategory),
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
pub struct IndexFilters(pub Vec<IndexGroup>);

#[derive(Clone)]
pub struct IndexGroup {
    name: String,
    field: IndexField,
    options: Vec<IndexOption>,
    selected: usize,
}

#[derive(Clone)]
pub enum IndexField {
    Order,
    Region,
    Style,
    Year,
    Status,
    Version,
    Filter(String),
}

#[derive(Clone)]
pub struct IndexOption {
    pub name: String,
    pub keyword: String,
    pub sort: Option<String>,
}

impl IndexGroup {
    const DEFAULT_SELECTION: usize = 0;

    pub fn new(name: String, field: IndexField, options: Vec<IndexOption>) -> Option<Self> {
        if options.is_empty() {
            return None;
        }
        Some(Self {
            name,
            field,
            options,
            selected: Self::DEFAULT_SELECTION,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn field(&self) -> &IndexField {
        &self.field
    }

    pub fn selected_option(&self) -> &IndexOption {
        &self.options[self.selected]
    }

    pub fn active_option(&self) -> Option<&IndexOption> {
        (self.selected != Self::DEFAULT_SELECTION).then(|| self.selected_option())
    }

    pub fn options(&self) -> impl Iterator<Item = &str> {
        self.options.iter().map(|option| option.name.as_str())
    }

    pub fn selected(&self) -> usize {
        self.selected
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

    pub fn reset(&mut self) -> bool {
        let mut changed = false;
        for group in &mut self.0 {
            if !matches!(group.field, IndexField::Order) && group.active_option().is_some() {
                group.selected = IndexGroup::DEFAULT_SELECTION;
                changed = true;
            }
        }
        changed
    }
}

pub trait SeasonDirectory {
    fn pgc_recommendations(
        &self,
        kind: BrowseKind,
        page: NonZeroU32,
    ) -> Result<CardPage, RequestError>;

    fn pgc_index_filters(&self, category: IndexCategory) -> Result<IndexFilters, RequestError>;

    fn pgc_index_page(
        &self,
        category: IndexCategory,
        filters: &IndexFilters,
        page: NonZeroU32,
    ) -> Result<CardPage, RequestError>;

    fn pgc_follows(
        &self,
        kind: BrowseKind,
        page: u64,
        uid: NonZeroU64,
        cookie: &HeaderValue,
        status: Option<FollowStatus>,
    ) -> Result<CardPage, RequestError>;

    fn pgc_schedule(&self) -> Result<Vec<AirDay>, RequestError>;
}
