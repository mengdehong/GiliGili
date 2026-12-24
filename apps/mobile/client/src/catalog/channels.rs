//! Nested home destinations. The selection is part of the route so the grid,
//! its pagination and the return path always refer to the same query.
use super::*;
use app_core::{
    feed::WeeklyIssue,
    pgc::FollowStatus,
    pgc_browse::{IndexCategory, IndexFilters},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FollowQuery {
    pub kind: BrowseKind,
    pub status: Option<FollowStatus>,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Channel {
    Following(FollowQuery),
    Rank(RankCategory),
    Weekly(WeeklyIssue),
    Today,
    Schedule { day: u64, label: String },
    Index(IndexCategory, Arc<IndexFilters>),
}

impl Channel {
    pub fn tab(&self) -> Home {
        match self {
            Self::Following(query) => match query.kind {
                BrowseKind::Anime => Home::Anime,
                BrowseKind::Film => Home::Film,
            },
            Self::Rank(_) => Home::Ranking,
            Self::Weekly(_) => Home::Weekly,
            Self::Today | Self::Schedule { .. } | Self::Index(IndexCategory::Anime, _) => {
                Home::Anime
            }
            Self::Index(IndexCategory::Film(_), _) => Home::Film,
        }
    }

    pub(super) fn page(
        &self,
        app: &Application,
        cursor: Option<&Cursor>,
        rules: &Filters,
    ) -> Result<Loaded, RequestError> {
        let number = page_number(cursor)?;
        if number != NonZeroU32::MIN && !matches!(self, Self::Index(..) | Self::Following(_)) {
            return Err(RequestError::Unavailable("此列表没有下一页。".into()));
        }
        let page = match self {
            Self::Following(query) => {
                let (page, identity) = series::following(app, query.kind, query.status, number)?;
                return Ok(Loaded::owned(seasons(page), identity));
            }
            Self::Rank(category) => {
                let reader = Reader::selected(app, Purpose::Recommendations)?;
                feed::list(
                    app,
                    Listing::Ranking(*category),
                    &reader,
                    PageRequest::Initial,
                    rules,
                )
            }
            Self::Weekly(issue) => {
                let reader = Reader::selected(app, Purpose::Recommendations)?;
                let listing = Listing::Weekly {
                    number: issue.number,
                    uid: reader.uid(),
                };
                feed::list(app, listing, &reader, PageRequest::Initial, rules)
            }
            Self::Today => schedule(app)?
                .into_iter()
                .find(|entry| entry.today)
                .map(|entry| entry.page)
                .ok_or_else(|| RequestError::Unavailable("暂无今日安排，请选择其他日期。".into())),
            Self::Schedule { day, .. } => schedule(app)?
                .into_iter()
                .find(|entry| entry.day == *day)
                .map(|entry| entry.page)
                .ok_or_else(|| {
                    RequestError::Unavailable("该日期已离开更新表范围，请重新选择日期。".into())
                }),
            Self::Index(category, filters) => Ok(seasons(series::index_page(
                app, *category, filters, number,
            )?)),
        }?;
        Ok(page.into())
    }
}

impl Browse {
    pub fn tab(&self) -> Option<Home> {
        match self {
            Browse::Home(tab) => Some(*tab),
            Browse::Channel(channel) => Some(channel.tab()),
            _ => None,
        }
    }

    pub fn portrait(&self) -> bool {
        match self {
            Self::Search(query) => query.portrait(),
            Self::Library(
                library::Query::Category(app_core::favorites::FavoriteCategory::Pgc(..)),
                _,
            ) => true,
            Self::Channel(Channel::Rank(category)) => matches!(
                category,
                RankCategory::Anime
                    | RankCategory::Movie
                    | RankCategory::Documentary
                    | RankCategory::Tv
                    | RankCategory::Variety
            ),
            _ => matches!(self.tab(), Some(Home::Anime | Home::Film)),
        }
    }
}

pub fn issues(app: &Application) -> Result<Vec<WeeklyIssue>, RequestError> {
    let reader = Reader::selected(app, Purpose::Recommendations)?;
    issues_for(app, &reader)
}

pub(super) fn issues_for(
    app: &Application,
    reader: &Reader,
) -> Result<Vec<WeeklyIssue>, RequestError> {
    let mut issues = app.feeds().weekly_issues(reader.cookie().as_ref())?;
    issues.sort_by_key(|issue| std::cmp::Reverse(issue.number));
    issues.dedup_by_key(|issue| issue.number);
    issues.truncate(1024);
    Ok(issues)
}

pub struct Year {
    pub label: String,
    pub issues: Vec<WeeklyIssue>,
}

pub fn years(app: &Application) -> Result<Vec<Year>, RequestError> {
    let mut groups: Vec<Year> = Vec::new();
    for issue in issues(app)? {
        let label = issue
            .dates
            .map(|dates| dates.start.format("%Y 年").to_string())
            .or_else(|| {
                issue
                    .name
                    .split_once('第')
                    .map(|s| s.0)
                    .filter(|year| year.len() == 4 && year.bytes().all(|b| b.is_ascii_digit()))
                    .map(|year| format!("{year} 年"))
            })
            .unwrap_or_else(|| "其他期数".into());
        if let Some(year) = groups.iter_mut().find(|year| year.label == label) {
            year.issues.push(issue);
        } else {
            groups.push(Year {
                label,
                issues: vec![issue],
            });
        }
    }
    Ok(groups)
}

pub(super) fn seasons(page: series::Page) -> Page {
    Page {
        items: page
            .items
            .into_iter()
            .filter(|card| !card.target.is_course())
            .map(|card| Card {
                target: Target::Series(card.target),
                title: card.title,
                owner: card.details.join(" · "),
                badge: card.badge,
                cover: card.cover,
                duration: None,
                views: None,
                document: None,
                post: None,
                published: None,
                owner_id: None,
                danmaku: None,
                history_key: None,
                progress: None,
            })
            .collect(),
        next: page.next.map(Cursor::Page),
    }
}

pub struct BroadcastDay {
    pub day: u64,
    pub label: String,
    pub today: bool,
    pub page: Page,
}

pub fn schedule(app: &Application) -> Result<Vec<BroadcastDay>, RequestError> {
    Ok(series::schedule(app)?
        .into_iter()
        .take(31)
        .map(|day| {
            let weekday = match day.weekday {
                1 => "周一",
                2 => "周二",
                3 => "周三",
                4 => "周四",
                5 => "周五",
                6 => "周六",
                7 => "周日",
                _ => "",
            };
            let label = format!("{}  {}", day.date, if day.today { "今天" } else { weekday });
            BroadcastDay {
                day: day.timestamp,
                label: label.trim().to_owned(),
                today: day.today,
                page: seasons(series::Page {
                    items: day.cards,
                    next: None,
                }),
            }
        })
        .collect())
}
