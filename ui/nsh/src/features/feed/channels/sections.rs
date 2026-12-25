use super::*;
use crate::kit::{
    controls::{ButtonVariant, button, pill_button},
    navigation::SectionBar,
    sheet::{Popover, option_row, sheet_key},
};
use app_core::{feed::WeeklyIssue, pgc_browse::IndexField};
use mobile_client::live::{self, LiveArea};
use ui_model::navigation::AreaSelection;

#[derive(Clone, Copy)]
pub(in crate::features::feed) struct Sections {
    request: Task,
    areas: Stored<Vec<LiveArea>>,
    days: Stored<Vec<BroadcastDay>>,
    issues: Stored<Vec<WeeklyIssue>>,
    filters: Stored<Option<(IndexCategory, IndexFilters)>>,
    version: Signal<u64>,
    anchor: Stored<Option<ElementRef>>,
    targets: Stored<Vec<ElementRef>>,
    failed: Signal<bool>,
}

const FILMS: [FilmCategory; 4] = FilmTab::CATEGORIES;

#[derive(Clone, Copy)]
enum Entry {
    Area(usize),
    Subarea(usize),
    Rank(RankCategory),
    Day(usize),
    Follow(FollowQuery),
    Film(FilmCategory),
    Select(usize),
    Reset,
    Week,
    Step(bool),
    Queue,
    Retry,
}

impl Sections {
    pub(in crate::features::feed) fn new() -> Self {
        Self {
            request: Task::new(),
            areas: stored(Vec::new()),
            days: stored(Vec::new()),
            issues: stored(Vec::new()),
            filters: stored(None),
            version: signal(0),
            anchor: stored(None),
            targets: stored(vec![]),
            failed: signal(false),
        }
    }

    pub(in crate::features::feed) fn clear(self) {
        self.request.cancel();
        self.areas.replace(vec![]);
        self.days.replace(vec![]);
        self.issues.replace(vec![]);
        self.filters.replace(None);
        self.version.update(|n| *n += 1);
    }

    pub(in crate::features::feed) fn load(self, b: Browser, route: &Browse, refresh: bool) {
        self.request.cancel();
        self.failed.set(false);
        match route {
            Browse::Channel(Channel::Index(category, filters)) => {
                let category = *category;
                if !refresh
                    && (!filters.groups().is_empty()
                        || self
                            .filters
                            .with(|f| f.as_ref().is_some_and(|(c, _)| *c == category)))
                {
                    return;
                }
                b.shell.load(
                    self.request,
                    Priority::Interactive,
                    move |app| series::index_filters(app, category),
                    move |response| {
                        if let Ok(filters) = response {
                            self.filters.replace(Some((category, filters)));
                            self.version.update(|n| *n += 1);
                        } else {
                            self.failed.set(true);
                        }
                    },
                );
            }
            Browse::Channel(Channel::Weekly(_))
                if refresh || self.issues.with(|v| v.is_empty()) =>
            {
                b.shell.load(
                    self.request,
                    Priority::Interactive,
                    directory::issues,
                    move |response| {
                        if let Ok(issues) = response {
                            self.issues.replace(issues);
                            self.version.update(|n| *n += 1);
                        } else {
                            self.failed.set(true);
                        }
                    },
                );
            }
            _ => {}
        }
    }

    pub(in crate::features::feed) fn issues(self, issues: Vec<WeeklyIssue>) {
        self.issues.replace(issues);
        self.version.update(|n| *n += 1);
    }

    pub(in crate::features::feed) async fn schedule(
        self,
        client: &Client,
        day: Option<u64>,
        refresh: bool,
    ) -> Result<Option<catalog::Loaded>, RequestError> {
        let page = || {
            self.days.with(|days| {
                days.iter()
                    .find(|entry| day.map_or(entry.today, |d| d == entry.day))
                    .map(|entry| entry.page.clone())
            })
        };
        if !refresh && let Some(found) = page() {
            return Ok(Some(found.into()));
        }
        let days = client
            .read(Priority::Interactive, directory::schedule)
            .await?;
        self.days.replace(days);
        self.version.update(|n| *n += 1);
        page()
            .map(|page| Some(page.into()))
            .ok_or_else(|| RequestError::Unavailable("该日期暂无更新安排，请选择其他日期。".into()))
    }

    pub(in crate::features::feed) async fn live_area(
        self,
        b: Browser,
        client: &Client,
        section: LiveSection,
        refresh: bool,
    ) -> Result<Browse, RequestError> {
        if refresh || self.areas.with(|areas| areas.is_empty()) {
            let areas = client.read(Priority::Interactive, live::areas).await?;
            self.areas.replace(areas);
            self.version.update(|n| *n += 1);
        }
        let previous = match section {
            LiveSection::Area { parent, child } => Some(AreaSelection { parent, child }),
            _ => None,
        };
        let route = self
            .areas
            .with(|areas| {
                let AreaSelection { parent, child } = AreaSelection::resolve(areas, previous)?;
                let area = areas.iter().find(|area| area.id == parent)?;
                let name = area
                    .children
                    .iter()
                    .find(|item| Some(item.id) == child)
                    .map_or(&area.name, |item| &item.name);
                Some(Browse::Live(
                    LiveSection::Area { parent, child },
                    name.clone(),
                ))
            })
            .ok_or_else(|| RequestError::Unavailable("暂无直播分区".into()))?;
        if b.route.get_untracked() != route {
            b.route.set(route.clone());
            b.rows.replace(Rows::default());
            b.count.set(0);
        }
        Ok(route)
    }

    fn area(self, b: Browser, index: usize, sub: usize) {
        let route = self.areas.with(|areas| {
            let area = areas.get(index)?;
            let (child, name) = if sub == 0 {
                (None, &area.name)
            } else {
                let item = area.children.get(sub - 1)?;
                (Some(item.id), &item.name)
            };
            Some(Browse::Live(
                LiveSection::Area {
                    parent: area.id,
                    child,
                },
                name.clone(),
            ))
        });
        if let Some(route) = route {
            self.go(b, route);
        }
    }

    fn filters(self, route: &Browse) -> Option<(IndexCategory, IndexFilters)> {
        let Browse::Channel(Channel::Index(category, filters)) = route else {
            return None;
        };
        if !filters.groups().is_empty() {
            return Some((*category, filters.as_ref().clone()));
        }
        self.filters
            .with(|v| v.clone())
            .filter(|(c, _)| c == category)
    }

    fn week(self, b: Browser) -> usize {
        let number = match b.route.get_untracked() {
            Browse::Channel(Channel::Weekly(issue)) => Some(issue.number),
            _ => b.rows.with(|r| r.issue.as_ref().map(|issue| issue.number)),
        };
        self.issues.with(|issues| {
            issues
                .iter()
                .position(|issue| Some(issue.number) == number)
                .unwrap_or(0)
        })
    }

    fn entries(self, route: &Browse) -> Vec<Entry> {
        match route {
            Browse::Live(LiveSection::Area { parent, .. }, _) => self.areas.with(|areas| {
                let mut entries: Vec<_> = (0..areas.len()).map(Entry::Area).collect();
                if let Some(i) = areas
                    .iter()
                    .position(|area| area.id == *parent && !area.children.is_empty())
                {
                    entries.push(Entry::Subarea(i));
                }
                entries
            }),
            Browse::Channel(Channel::Following(query)) => std::iter::once(None)
                .chain(FollowStatus::FOLLOWING.into_iter().map(Some))
                .map(|status| Entry::Follow(FollowQuery { status, ..*query }))
                .collect(),
            Browse::Channel(Channel::Today | Channel::Schedule { .. }) => self
                .days
                .with(|days| (0..days.len()).map(Entry::Day).collect()),
            Browse::Channel(Channel::Index(category, _)) => {
                let mut entries = Vec::new();
                if matches!(category, IndexCategory::Film(_)) {
                    entries.extend(FILMS.map(Entry::Film));
                }
                if let Some((_, filters)) = self.filters(route) {
                    let mut sort = None;
                    let mut can_reset = false;
                    for (i, g) in filters.groups().iter().enumerate() {
                        if *g.field() == IndexField::Order {
                            sort = Some(Entry::Select(i));
                        } else {
                            can_reset |= g.active_option().is_some();
                            entries.push(Entry::Select(i));
                        }
                    }
                    if can_reset {
                        entries.push(Entry::Reset);
                    }
                    entries.extend(sort);
                } else if self.failed.get_untracked() {
                    entries.push(Entry::Retry);
                }
                entries
            }
            _ if route.tab() == Some(Home::Ranking) => RankCategory::ALL.map(Entry::Rank).to_vec(),
            _ if route.tab() == Some(Home::Weekly) => vec![
                Entry::Step(false),
                Entry::Week,
                Entry::Step(true),
                Entry::Queue,
            ],
            _ => Vec::new(),
        }
    }

    fn active(self, entry: Entry, route: &Browse) -> bool {
        match (entry, route) {
            (Entry::Rank(rank), Browse::Home(Home::Ranking)) => rank == RankCategory::All,
            (Entry::Rank(rank), Browse::Channel(Channel::Rank(current))) => rank == *current,
            (Entry::Follow(query), Browse::Channel(Channel::Following(current))) => {
                query == *current
            }
            (Entry::Film(kind), Browse::Channel(Channel::Index(category, _))) => {
                *category == IndexCategory::Film(kind)
            }
            (Entry::Day(i), Browse::Channel(channel)) => self.days.with(|days| {
                days.get(i).is_some_and(|day| match channel {
                    Channel::Today => day.today,
                    Channel::Schedule { day: d, .. } => day.day == *d,
                    _ => false,
                })
            }),
            (Entry::Area(i), Browse::Live(LiveSection::Area { parent, .. }, _)) => {
                self.areas.with(|areas| areas[i].id == *parent)
            }
            (Entry::Week, _) => true,
            _ => false,
        }
    }

    pub(in crate::features::feed) fn range(self, route: &Browse) -> Option<(usize, usize)> {
        let entries = self.entries(route);
        let last = entries.len().checked_sub(1)?;
        Some((
            entries
                .iter()
                .position(|e| self.active(*e, route))
                .unwrap_or(0),
            last,
        ))
    }

    fn go(self, b: Browser, route: Browse) {
        if b.route.get_untracked() != route {
            b.go(route);
        }
    }

    fn switch_week(self, b: Browser, i: usize) {
        if let Some(issue) = self.issues.with(|issues| issues.get(i).cloned()) {
            self.go(b, Browse::Channel(Channel::Weekly(issue)));
        }
    }

    pub(in crate::features::feed) fn activate(self, b: Browser, i: usize) {
        let route = b.route.get_untracked();
        let Some(entry) = self.entries(&route).get(i).copied() else {
            return;
        };
        match entry {
            Entry::Rank(rank) => self.go(
                b,
                if rank == RankCategory::All {
                    Browse::Home(Home::Ranking)
                } else {
                    Browse::Channel(Channel::Rank(rank))
                },
            ),
            Entry::Day(index) => {
                if !self.active(entry, &route)
                    && let Some(channel) = self.days.with(|days| {
                        days.get(index).map(|day| Channel::Schedule {
                            day: day.day,
                            label: day.label.clone(),
                        })
                    })
                {
                    self.go(b, Browse::Channel(channel));
                }
            }
            Entry::Follow(query) => self.go(b, Browse::Channel(Channel::Following(query))),
            Entry::Film(kind) => {
                if !self.active(entry, &route) {
                    let category = IndexCategory::Film(kind);
                    let route=b.previous.with(|entries|entries.iter().find(|v|matches!(&v.grid.route,Browse::Channel(Channel::Index(c,_)) if *c==category)).map(|v|v.grid.route.clone()));
                    self.go(
                        b,
                        route.unwrap_or_else(|| {
                            Browse::Channel(Channel::Index(category, Arc::default()))
                        }),
                    );
                }
            }
            Entry::Reset => {
                if let Some((category, mut filters)) = self.filters(&route) {
                    filters.reset();
                    self.go(
                        b,
                        Browse::Channel(Channel::Index(category, Arc::new(filters))),
                    );
                }
            }
            Entry::Week if self.issues.with(|items| items.is_empty()) => b.fetch(Load::Refresh),
            Entry::Area(i) => self.area(b, i, 0),
            Entry::Subarea(_) | Entry::Select(_) | Entry::Week => {
                self.anchor
                    .replace(self.targets.with(|refs| refs.get(i).copied()));
                b.sheet.set(Some(Sheet::Section(i)));
            }
            Entry::Step(newer) => {
                let current = self.week(b);
                if let Some(next) = if newer {
                    current.checked_sub(1)
                } else {
                    current.checked_add(1)
                } {
                    self.switch_week(b, next);
                }
            }
            Entry::Queue => b.offer_queue(None),
            Entry::Retry => self.load(b, &route, true),
        }
    }
    pub(in crate::features::feed) fn bar(self, b: Browser) -> View {
        let bar = SectionBar::new(b.shell);
        let ctx = b.shell.ui_ctx;
        view().w_full().flex_none().child(dynamic(move || {
            let route = b.route.get();
            self.version.get();
            self.failed.get();
            b.revision.get();
            let entries = self.entries(&route);
            if entries.is_empty() {
                return None;
            }
            let targets: Vec<_> = (0..entries.len()).map(|_| element_ref()).collect();
            self.targets.replace(targets.clone());
            let filters = self.filters(&route);
            let count = self.issues.with(|v| v.len());
            let week = self.week(b);
            let mut row = bar.line();
            let mut filter_index = 0;
            for (i, entry) in entries.into_iter().enumerate() {
                let active = self.active(entry, &route);
                let focused = move || b.focused(Focus::Section(i));
                let press = move || {
                    b.shell.note_touch_input();
                    self.activate(b, i);
                };
                let tab = |label: String, id: String| bar.tab(&id, label, active, focused, press);
                let control = match entry {
                    Entry::Area(index) => tab(
                        self.areas.with(|areas| areas[index].name.clone()),
                        format!("live-area-{index}"),
                    ),
                    Entry::Subarea(_) => {
                        let Browse::Live(LiveSection::Area { child, .. }, name) = &route else {
                            return None;
                        };
                        row = row.child(view().flex_1()).child(bar.divider());
                        let chosen = child.is_some();
                        pill_button(
                            ctx,
                            None,
                            if chosen {
                                name.clone()
                            } else {
                                "子分区".into()
                            },
                            focused,
                            move || chosen,
                            press,
                        )
                        .child(icon(CHEVRON_DOWN, 13., || tokens::MUTED.rgba()))
                        .test_id("live-subarea")
                    }
                    Entry::Rank(rank) => tab(rank.label().into(), format!("rank-{i}")),
                    Entry::Follow(query) => tab(
                        query.status.map_or("全部", FollowStatus::label).into(),
                        format!("follow-{i}"),
                    ),
                    Entry::Film(kind) => tab(kind.label().into(), format!("film-{i}")),
                    Entry::Day(index) => tab(
                        self.days.with(|v| v[index].label.clone()),
                        format!("schedule-{i}"),
                    ),
                    Entry::Queue => {
                        row = row.child(view().flex_1());
                        pill_button(ctx, Some(PLAY), "播放全部", focused, || true, press)
                            .test_id("play-list")
                    }
                    Entry::Step(newer) => {
                        let enabled = if newer { week > 0 } else { week + 1 < count };
                        crate::kit::controls::render_icon_button(
                            ctx,
                            if newer { CHEVRON_RIGHT } else { BACK },
                            if newer { "下一期" } else { "上一期" },
                            Some(if ctx.get_untracked().is_tv() {
                                40.
                            } else {
                                30.
                            }),
                            focused,
                            || false,
                            move || enabled,
                            press,
                        )
                        .test_id(if newer {
                            "week-next"
                        } else {
                            "week-prev"
                        })
                    }
                    Entry::Week => {
                        let issue = match &route {
                            Browse::Channel(Channel::Weekly(issue)) => Some(issue.clone()),
                            _ => b
                                .rows
                                .with(|r| r.issue.clone())
                                .or_else(|| self.issues.with(|v| v.first().cloned())),
                        };
                        let title = issue.map_or_else(
                            || "最新一期".to_string(),
                            |issue| {
                                let dates = issue
                                    .dates
                                    .map(|dates| {
                                        format!(
                                            "  {}–{}",
                                            dates.start.format("%m.%d"),
                                            dates.end.format("%m.%d")
                                        )
                                    })
                                    .unwrap_or_default();
                                format!("第 {} 期{dates}", issue.number)
                            },
                        );
                        pill_button(ctx, None, title, focused, || false, press)
                            .child(icon(CHEVRON_DOWN, 13., || tokens::MUTED.rgba()))
                            .test_id("weekly-issue")
                    }
                    Entry::Select(index) => {
                        if i == FILMS.len()
                            && matches!(
                                route,
                                Browse::Channel(Channel::Index(IndexCategory::Film(_), _))
                            )
                        {
                            row = row.child(bar.divider());
                        }
                        let group = filters.as_ref()?.1.groups().get(index)?;
                        let order = *group.field() == IndexField::Order;
                        if order {
                            row = row.child(view().flex_1());
                        }
                        let selected = group.active_option().is_some();
                        let id = if order {
                            "pgc-sort".to_owned()
                        } else {
                            let id = format!("pgc-filter-{filter_index}");
                            filter_index += 1;
                            id
                        };
                        let name = if order || selected {
                            &group.selected_option().name
                        } else if *group.field() == IndexField::Version {
                            "版本"
                        } else {
                            group.name()
                        };
                        button(
                            ctx,
                            None,
                            name.to_string(),
                            if order {
                                ButtonVariant::Ghost
                            } else {
                                ButtonVariant::Subtle
                            },
                            focused,
                            move || selected,
                            || true,
                            press,
                        )
                        .px(px(6.))
                        .gap(px(4.))
                        .child(icon(CHEVRON_DOWN, 13., || tokens::MUTED.rgba()))
                        .test_id(&id)
                    }
                    Entry::Reset => pill_button(ctx, None, "重置", focused, || false, press)
                        .test_id("pgc-reset"),
                    Entry::Retry => {
                        pill_button(ctx, None, "重新加载筛选", focused, || false, press)
                            .test_id("pgc-retry")
                    }
                };
                let target = targets[i];
                effect(move || {
                    if focused() {
                        target.reveal(
                            RevealOptions::default()
                                .horizontal(ScrollAlignment::Nearest)
                                .vertical(ScrollAlignment::Nearest)
                                .animated(false),
                        );
                    }
                });
                row = row.child(view().flex_none().element_ref(&target).child(control));
            }
            Some(
                bar.view(move || b.geometry.get().margin + TileMetrics::INSET, row)
                    .test_id("channel-bar"),
            )
        }))
    }

    pub(in crate::features::feed) fn options(self, b: Browser, index: usize) -> View {
        let ctx = b.shell.ui_ctx;
        let route = b.route.get_untracked();
        let Some(anchor) = self.anchor.get() else {
            return view();
        };
        let entry = self.entries(&route).get(index).copied();
        let (title, selected, choices) = match entry {
            Some(Entry::Subarea(i)) => {
                let Browse::Live(LiveSection::Area { child, .. }, _) = route else {
                    return view();
                };
                self.areas.with(|areas| {
                    let area = &areas[i];
                    let selected = area
                        .children
                        .iter()
                        .position(|item| Some(item.id) == child)
                        .map_or(0, |i| i + 1);
                    let choices = std::iter::once("全部".into())
                        .chain(area.children.iter().map(|item| item.name.clone()))
                        .collect();
                    (area.name.clone(), selected, choices)
                })
            }
            Some(Entry::Week) => {
                let options = self.issues.with(|issues| {
                    issues
                        .iter()
                        .map(|issue| {
                            let title = if issue.subject.is_empty() {
                                issue.name.as_str()
                            } else {
                                issue.subject.as_str()
                            };
                            format!("第 {} 期  {title}", issue.number)
                        })
                        .collect::<Vec<_>>()
                });
                ("每周必看".to_string(), self.week(b), options)
            }
            Some(Entry::Select(i)) => {
                let Some((_, filters)) = self.filters(&route) else {
                    return view();
                };
                let group = &filters.groups()[i];
                (
                    group.name().to_string(),
                    group.selected(),
                    group.options().map(str::to_owned).collect(),
                )
            }
            _ => return view(),
        };
        let n = choices.len();
        let choices = stored(choices);
        let focus = signal(selected);
        let close = move || {
            b.sheet.set(None);
            b.focus.set(Focus::Section(index));
        };
        let choose = move |i: usize| {
            close();
            if i == selected {
                return;
            }
            match entry {
                Some(Entry::Subarea(parent)) => self.area(b, parent, i),
                Some(Entry::Week) => self.switch_week(b, i),
                Some(Entry::Select(group)) => {
                    if let Some((category, mut filters)) = self.filters(&b.route.get_untracked())
                        && filters.select(group, i)
                    {
                        self.go(
                            b,
                            Browse::Channel(Channel::Index(category, Arc::new(filters))),
                        );
                    }
                }
                _ => {}
            }
        };
        on_back_press(move || {
            close();
            true
        });
        on_host_event("giligili.key", move |e| {
            if let Some(k) = e.as_str() {
                b.shell.note_key_event(k);
                sheet_key(k, focus, n, close, choose);
            }
        });
        let list_ref = element_ref();
        effect(move || {
            list_ref.scroll_to_index(focus.get() as u32, Percentage(0.4), px(0.), false)
        });
        let body = list(
            move || n,
            move |at| {
                option_row(
                    ctx,
                    None,
                    move || choices.with(|c| c.get(at.index()).cloned().unwrap_or_default()),
                    "",
                    move || b.shell.keys.get() && focus.get() == at.index(),
                    move || selected == at.index(),
                    false,
                    || true,
                    move || {
                        b.shell.note_touch_input();
                        choose(at.index());
                    },
                )
            },
        )
        .estimated_item_size(move || px(ctx.get().sheet_row_height()))
        .element_ref(&list_ref)
        .flex_1();
        Popover {
            id: "section-options",
            anchor,
            title: title.into(),
            back: false,
            width: if matches!(entry, Some(Entry::Week)) {
                390.
            } else {
                218.
            },
            rows: n + 1,
        }
        .view(ctx, body, |_| {}, close)
    }
}
