mod sections;
mod weekly;
use mobile_client::live::Browse as LiveSection;
pub(super) use sections::Sections;
use std::sync::Arc;
use ui_model::navigation::{FilmTab, LiveTab, PgcMode};

use app_core::{
    feed::RankCategory,
    pgc::FollowStatus,
    pgc_browse::{BrowseKind, FilmCategory, IndexCategory, IndexFilters},
};
use mobile_client::{
    catalog::channels::{self as directory, BroadcastDay, FollowQuery, Year},
    series,
};

use super::*;
use crate::{
    picker::{Choice, Picker},
    tokens::{self, TypeScale},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Directory {
    Following(FollowQuery),
    Ranks,
    Weeks,
    Calendar,
    Index(IndexCategory),
}

pub(super) fn rank_queue(route: &Browse) -> bool {
    route.tab() == Some(Home::Ranking) && !route.portrait()
}

pub(super) fn controls(route: &Browse) -> Option<(usize, usize)> {
    match route.tab()? {
        Home::Ranking | Home::Weekly => Some((0, usize::from(!route.portrait()))),
        Home::Anime => Some((
            match route {
                Browse::Channel(Channel::Today | Channel::Schedule { .. }) => 1,
                Browse::Channel(Channel::Index(..)) => 2,
                _ => 0,
            },
            2,
        )),
        Home::Film => Some((usize::from(matches!(route, Browse::Channel(_))), 1)),
        _ => None,
    }
}

pub(super) fn focus_range(b: Browser, route: &Browse) -> Option<(usize, usize)> {
    if let Browse::Live(section, _) = route
        && b.shell.policy_untracked().is_tablet()
    {
        return Some((section.tab() as usize, LiveTab::TABS.len() - 1));
    }
    let (active, last) = controls(route)?;
    if b.shell.family == UiFamily::LargeScreen
        && matches!(route.tab(), Some(Home::Ranking | Home::Weekly))
    {
        return None;
    }
    if b.shell.family == UiFamily::LargeScreen
        && matches!(route.tab(), Some(Home::Anime | Home::Film))
    {
        let active = if matches!(route, Browse::Channel(Channel::Following(_))) {
            1
        } else if active > 0 {
            active + 1
        } else {
            0
        };
        return Some((active, last + 1));
    }
    Some((active, last))
}

pub(super) fn activate(b: Browser, tab: Home, index: usize) {
    if b.shell.family == UiFamily::LargeScreen && matches!(tab, Home::Anime | Home::Film) {
        if b.route.with_untracked(|route| {
            focus_range(b, route).is_some_and(|(active, _)| active == index)
        }) {
            return;
        }
        let previous = b.previous.with(|stack| {
            stack
                .iter()
                .find(|page| {
                    page.grid.route.tab() == Some(tab)
                        && focus_range(b, &page.grid.route).is_some_and(|(i, _)| i == index)
                })
                .map(|page| page.grid.route.clone())
        });
        if let Some(route) = previous {
            return b.go(route);
        }
        return b.go(channel_route(tab, index));
    }
    select(b, tab, index)
}

fn channel_route(tab: Home, index: usize) -> Browse {
    let channel = match (tab, index) {
        (_, 0) => return Browse::Home(tab),
        (_, 1) => Channel::Following(FollowQuery {
            kind: if tab == Home::Anime {
                BrowseKind::Anime
            } else {
                BrowseKind::Film
            },
            status: None,
        }),
        (Home::Anime, 2) => Channel::Today,
        (Home::Anime, _) => Channel::Index(IndexCategory::Anime, Arc::default()),
        _ => Channel::Index(IndexCategory::Film(FilmCategory::Movie), Arc::default()),
    };
    Browse::Channel(channel)
}

pub(super) fn start(
    tab: Home,
    nav: &mobile_client::preferences::navigation::Navigation,
) -> Option<Browse> {
    let index = match tab {
        Home::Anime => PgcMode::ANIME_TABS
            .iter()
            .position(|&(mode, _)| Some(mode) == nav.anime_start),
        Home::Film => FilmTab::tabs(FilmTab::DEFAULT_CATEGORY)
            .iter()
            .position(|&(mode, _)| Some(mode) == nav.film_start),
        _ => None,
    }?;
    Some(channel_route(tab, index))
}

fn select(b: Browser, tab: Home, index: usize) {
    let panel = match (tab, index) {
        (Home::Ranking | Home::Weekly, 1) => return b.offer_queue(None),
        (Home::Ranking, _) => Directory::Ranks,
        (Home::Weekly, _) => Directory::Weeks,
        (Home::Anime | Home::Film, 0) => return b.go(Browse::Home(tab)),
        (Home::Anime, 1) => Directory::Calendar,
        (Home::Anime, _) => Directory::Index(IndexCategory::Anime),
        (Home::Film, _) => Directory::Index(match b.route.get_untracked() {
            Browse::Channel(Channel::Index(category, _)) => category,
            _ => IndexCategory::Film(FilmCategory::All),
        }),
        _ => return,
    };
    b.sheet.set(Some(Sheet::Channels(panel)));
}

pub(super) fn open(b: Browser) {
    let route = b.route.get_untracked();
    if let Browse::Channel(Channel::Following(query)) = route {
        b.sheet
            .set(Some(Sheet::Channels(Directory::Following(query))));
        return;
    }
    if let Some((active, _)) = controls(&route)
        && let Some(tab) = route.tab()
    {
        select(
            b,
            tab,
            if matches!(tab, Home::Anime | Home::Film) {
                active.max(1)
            } else {
                active
            },
        );
    }
}

fn label_for(route: &Browse, i: usize) -> String {
    match route {
        Browse::Channel(Channel::Rank(category)) => format!("分区榜  ·  {}", category.label()),
        Browse::Channel(Channel::Weekly(issue)) => format!("第 {} 期", issue.number),
        Browse::Channel(Channel::Schedule { label, .. }) if i == 1 => label.clone(),
        Browse::Channel(Channel::Index(IndexCategory::Film(kind), _)) if i == 1 => {
            format!("{}  ·  索引", kind.label())
        }
        _ => match (route.tab(), i) {
            (Some(Home::Ranking), _) => "分区榜  ·  全站",
            (Some(Home::Weekly), _) => "最新一期",
            (Some(Home::Film), 1) => "影视索引",
            (Some(Home::Anime), 1) => "时间表",
            (Some(Home::Anime), 2) => "分类索引",
            _ => "推荐",
        }
        .to_owned(),
    }
}

fn context_label(route: &Browse) -> String {
    match route {
        Browse::Channel(Channel::Weekly(issue)) => {
            if issue.subject.is_empty() {
                issue.name.clone()
            } else {
                issue.subject.clone()
            }
        }
        Browse::Channel(Channel::Index(_, filters)) => filters
            .groups()
            .iter()
            .filter_map(|g| g.active_option())
            .map(|o| o.name.as_str())
            .collect::<Vec<_>>()
            .join(" · "),
        _ => String::new(),
    }
}

pub(super) fn bar(b: Browser) -> View {
    let ctx = b.shell.ui_ctx;
    let row = view()
        .flex_row()
        .flex_none()
        .items_center()
        .test_id("channel-bar")
        .h(move || px(if ctx.get().is_tv() { 56. } else { 48. }))
        .bg(tokens::CHROME)
        .border_b_1()
        .border_color(tokens::hairline)
        .pl(move || {
            px(b.left_inset()
                + if b.geometry.get().bottom {
                    tokens::space::SM
                } else {
                    tokens::space::MD
                })
        })
        .pr(move || px(ctx.get().overscan_padding().right + tokens::space::MD))
        .gap(move || {
            px(if ctx.get().is_phone() {
                tokens::space::XS
            } else {
                tokens::space::SM
            })
        });
    filters(b, row)
}

pub(super) fn large_swipe(b: Browser, swipe: Swipe) -> bool {
    let route = b.route.get_untracked();
    if !matches!(route.tab(), Some(Home::Anime | Home::Film)) && !matches!(route, Browse::Live(..))
    {
        return false;
    };
    if let Some((active, last)) = focus_range(b, &route)
        && let Some(index) = swipe.adjacent(active, last + 1)
    {
        select_tab(b, index);
    }
    true
}

pub(super) fn live_route(b: Browser, tab: LiveTab) -> Browse {
    let section = match tab {
        LiveTab::Area => {
            if let Some(route) = b.previous.with(|stack| {
                stack.iter().find_map(|page| {
                    matches!(page.grid.route, Browse::Live(LiveSection::Area { .. }, _))
                        .then(|| page.grid.route.clone())
                })
            }) {
                return route;
            }
            LiveSection::All
        }
        LiveTab::Hot => LiveSection::Hot,
        LiveTab::Following => LiveSection::Following,
    };
    Browse::Live(section, LiveTab::TABS[tab as usize].1.into())
}

pub(super) fn select_tab(b: Browser, index: usize) {
    let route = b.route.get_untracked();
    if let Browse::Live(section, _) = route {
        if let Some(&(tab, _)) = LiveTab::TABS.get(index)
            && tab != section.tab()
        {
            b.go(live_route(b, tab));
        }
    } else if let Some(tab) = route.tab() {
        activate(b, tab, index);
    }
}

pub(super) fn large_toolbar(b: Browser) -> View {
    let ctx = b.shell.ui_ctx;
    use crate::kit::tabs::{ScrollableTabs, TabItem};
    let selected = move || {
        b.route
            .with(|route| focus_range(b, route).map_or(0, |range| range.0))
    };
    ScrollableTabs::new().view(
        ctx,
        move || {
            let titles: Vec<_> = b.route.with(|route| match route {
                Browse::Live(..) => LiveTab::TABS.map(|(_, label)| label).to_vec(),
                _ if route.tab() == Some(Home::Anime) => {
                    PgcMode::ANIME_TABS.map(|(_, label)| label).to_vec()
                }
                _ => FilmTab::tabs(FilmTab::DEFAULT_CATEGORY)
                    .map(|(_, label)| label)
                    .to_vec(),
            });
            titles
                .iter()
                .enumerate()
                .map(|(i, title)| TabItem::new(*title).with_test_id(format!("channel-option-{i}")))
                .collect()
        },
        selected,
        move || match b.focus.get() {
            Focus::Filter(i) => Some(i),
            _ => None,
        },
        b.grid_tab_press(selected, move |index| select_tab(b, index)),
    )
}

fn filters(b: Browser, row: View) -> View {
    let ctx = b.shell.ui_ctx;
    row.child(dynamic(move || {
        let route = b.route.get();
        let (Some(tab), Some((active, last))) = (route.tab(), controls(&route)) else {
            return Vec::new();
        };
        let last = if matches!(tab, Home::Ranking | Home::Weekly) {
            0
        } else {
            last
        };
        (0..=last)
            .map(|i| {
                let label_text = label_for(&route, i);
                let directory = last == 0 || i > 0;
                let focused = move || b.focused(Focus::Filter(i));
                let is_active = i == active;
                crate::kit::controls::pill_button(
                    ctx,
                    directory.then_some(FILTER),
                    label_text,
                    focused,
                    move || is_active,
                    move || {
                        b.shell.note_touch_input();
                        activate(b, tab, i);
                    },
                )
                .px(move || {
                    px(if ctx.get().is_phone() {
                        tokens::space::SM
                    } else {
                        tokens::space::MD
                    })
                })
                .test_id(&format!("channel-option-{i}"))
            })
            .collect::<Vec<_>>()
    }))
    .child(
        text(move || b.route.with(context_label))
            .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
            .text_color(tokens::MUTED)
            .number_of_lines(1)
            .flex_1()
            .min_w_0(),
    )
    .child(when(
        move || {
            b.route.with(|route| {
                matches!(route.tab(), Some(Home::Ranking | Home::Weekly)) && !route.portrait()
            })
        },
        move || playlist::button(b, 1),
    ))
}

#[derive(Clone)]
enum Action {
    Visit(Browse),
    Year(usize),
    Day(usize),
    Categories,
    Category(FilmCategory),
    Group(usize),
    Set(usize, usize),
    Reset,
    Apply,
}

type Entry = (Choice, Action);

#[derive(Clone, Copy)]
struct Panel {
    browser: Browser,
    picker: Picker,
    directory: Stored<Directory>,
    request: Task,
    error: Signal<Option<String>>,
    ready: Signal<bool>,
    parent: Stored<Option<usize>>,
    entries: Stored<Vec<Action>>,
    days: Stored<Vec<BroadcastDay>>,
    years: Stored<Vec<Year>>,
    category: Stored<IndexCategory>,
    filters: Stored<IndexFilters>,
}

pub(super) fn page(b: Browser, directory: Directory) -> View {
    let p = Panel {
        browser: b,
        picker: Picker::for_shell(b.shell),
        directory: stored(directory),
        request: Task::new(),
        error: signal(None),
        ready: signal(false),
        parent: stored(None),
        entries: stored(vec![]),
        days: stored(vec![]),
        years: stored(vec![]),
        category: stored(IndexCategory::Anime),
        filters: stored(IndexFilters::default()),
    };
    p.fetch(directory);
    let back = move || p.back();
    let choose = move |i| p.choose(i);
    on_back_press(move || {
        back();
        true
    });
    on_host_event("giligili.key", move |event| {
        if let Some(key) = event.as_str() {
            if p.ready.get_untracked() {
                p.picker.key(key, back, choose);
            } else if matches!(key, "back" | "left") {
                back();
            } else if key == "ok" && p.error.get_untracked().is_some() {
                p.fetch(p.directory.get());
            }
        }
    });
    view().absolute().inset_0().child(
        when(p.ready, move || p.picker.view(back, choose)).otherwise(move || {
            crate::kit::status::pending_choices(
                b.shell,
                "频道选项",
                "正在加载选项…",
                move || p.error.get(),
                back,
                ("重试", move || p.fetch(p.directory.get())),
            )
        }),
    )
}

impl Panel {
    fn fetch(self, directory: Directory) {
        self.directory.replace(directory);
        self.ready.set(false);
        self.error.set(None);
        let shell = self.browser.shell;
        match directory {
            Directory::Ranks | Directory::Following(_) => self.root(None),
            Directory::Weeks => shell.load(
                self.request,
                Priority::Interactive,
                directory::years,
                move |result| match result {
                    Ok(years) if !years.is_empty() => {
                        self.years.replace(years);
                        self.root(None);
                    }
                    Ok(_) => self.error.set(Some("暂无往期节目".into())),
                    Err(e) => self.error.set(Some(describe(&e))),
                },
            ),
            Directory::Calendar => shell.load(
                self.request,
                Priority::Interactive,
                directory::schedule,
                move |result| match result {
                    Ok(days) if !days.is_empty() => {
                        self.days.replace(days);
                        self.root(None);
                    }
                    Ok(_) => self.error.set(Some("暂无更新安排".into())),
                    Err(e) => self.error.set(Some(describe(&e))),
                },
            ),
            Directory::Index(category) => shell.load(
                self.request,
                Priority::Interactive,
                move |app| series::index_filters(app, category),
                move |result| match result {
                    Ok(mut filters) => {
                        if let Browse::Channel(Channel::Index(current, previous)) =
                            self.browser.route.get_untracked()
                            && current == category
                        {
                            filters.retain_selections(&previous);
                        }
                        self.category.replace(category);
                        self.filters.replace(filters);
                        self.root(Some(0));
                    }
                    Err(e) => self.error.set(Some(describe(&e))),
                },
            ),
        }
    }

    fn show(
        self,
        title: impl Into<String>,
        entries: Vec<Entry>,
        parent: Option<usize>,
        initial: Option<usize>,
    ) {
        self.parent.replace(parent);
        let (choices, actions) = entries.into_iter().unzip();
        self.entries.replace(actions);
        self.picker.set(title, choices, initial);
        self.ready.set(true);
    }

    fn root(self, focus: Option<usize>) {
        let route = self.browser.route.get_untracked();
        match self.directory.get() {
            Directory::Following(query) => {
                let rows = std::iter::once(None)
                    .chain(FollowStatus::FOLLOWING.into_iter().map(Some))
                    .map(|status| {
                        (
                            Choice::new(
                                status.map_or("全部", FollowStatus::label),
                                "",
                                query.status == status,
                            ),
                            Action::Visit(Browse::Channel(Channel::Following(FollowQuery {
                                status,
                                ..query
                            }))),
                        )
                    })
                    .collect();
                self.show(
                    match query.kind {
                        BrowseKind::Anime => "我的追番",
                        BrowseKind::Film => "我的追剧",
                    },
                    rows,
                    None,
                    focus,
                );
            }
            Directory::Ranks => {
                let active = if let Browse::Channel(Channel::Rank(c)) = route {
                    c
                } else {
                    RankCategory::All
                };
                let rows = RankCategory::ALL
                    .into_iter()
                    .map(|c| {
                        let route = if c == RankCategory::All {
                            Browse::Home(Home::Ranking)
                        } else {
                            Browse::Channel(Channel::Rank(c))
                        };
                        (
                            Choice::new(c.label(), "", active == c),
                            Action::Visit(route),
                        )
                    })
                    .collect();
                self.show("排行榜分区", rows, None, focus);
            }
            Directory::Weeks => {
                let active = if let Browse::Channel(Channel::Weekly(issue)) = route {
                    Some(issue.number)
                } else {
                    None
                };
                let mut rows = vec![(
                    Choice::new("最新一期", "", active.is_none()),
                    Action::Visit(Browse::Home(Home::Weekly)),
                )];
                self.years.with(|years| {
                    rows.extend(years.iter().enumerate().map(|(i, y)| {
                        let selected = y.issues.iter().any(|issue| Some(issue.number) == active);
                        (
                            Choice::new(
                                y.label.clone(),
                                format!("{} 期", y.issues.len()),
                                selected,
                            ),
                            Action::Year(i),
                        )
                    }))
                });
                self.show("每周必看", rows, None, focus);
            }
            Directory::Calendar => {
                let active = if let Browse::Channel(Channel::Schedule { day, .. }) = route {
                    Some(day)
                } else {
                    None
                };
                let rows = self.days.with(|days| {
                    days.iter()
                        .enumerate()
                        .map(|(i, day)| {
                            (
                                Choice::new(
                                    day.label.clone(),
                                    format!("{} 部更新", day.page.items.len()),
                                    active.map_or(day.today, |d| d == day.day),
                                ),
                                Action::Day(i),
                            )
                        })
                        .collect()
                });
                self.show("番剧更新表", rows, None, focus);
            }
            Directory::Index(_) => {
                let mut rows = vec![];
                if let IndexCategory::Film(kind) = self.category.get() {
                    rows.push((
                        Choice::new("内容类型", kind.label(), false),
                        Action::Categories,
                    ));
                }
                self.filters.with(|filters| {
                    rows.extend(filters.groups().iter().enumerate().map(|(i, g)| {
                        (
                            Choice::new(
                                g.name(),
                                g.selected_option().name.clone(),
                                g.active_option().is_some(),
                            ),
                            Action::Group(i),
                        )
                    }));
                });
                rows.push((Choice::new("重置筛选", "保留排序", false), Action::Reset));
                rows.push((Choice::new("查看结果", "", false), Action::Apply));
                self.show("分类索引", rows, None, focus);
            }
        }
    }

    fn back(self) {
        self.request.cancel();
        if let Some(index) = self.parent.get() {
            self.root(Some(index));
        } else {
            self.browser.sheet.set(None);
        }
    }

    fn visit(self, route: Browse, prepared: Option<catalog::Page>) {
        let b = self.browser;
        b.sheet.set(None);
        if b.route.get_untracked() != route {
            b.navigate(route, prepared);
        }
    }

    fn choose(self, i: usize) {
        let Some(action) = self.entries.with(|items| items.get(i).cloned()) else {
            return;
        };
        match action {
            Action::Visit(route) => self.visit(route, None),
            Action::Day(index) => {
                let day = self.days.with(|days| days.remove(index));
                self.visit(
                    Browse::Channel(Channel::Schedule {
                        day: day.day,
                        label: day.label,
                    }),
                    Some(day.page),
                );
            }
            Action::Year(index) => {
                let active = match self.browser.route.get_untracked() {
                    Browse::Channel(Channel::Weekly(issue)) => Some(issue.number),
                    _ => None,
                };
                let (title, rows) = self.years.with(|years| {
                    let year = &years[index];
                    let items = year
                        .issues
                        .iter()
                        .map(|issue| {
                            let dates = issue
                                .dates
                                .map(|d| {
                                    format!(
                                        "{} – {}",
                                        d.start.format("%m.%d"),
                                        d.end.format("%m.%d")
                                    )
                                })
                                .unwrap_or_default();
                            let title = if issue.subject.is_empty() {
                                issue.name.clone()
                            } else {
                                format!("第 {} 期   {}", issue.number, issue.subject)
                            };
                            (
                                Choice::new(title, dates, Some(issue.number) == active),
                                Action::Visit(Browse::Channel(Channel::Weekly(issue.clone()))),
                            )
                        })
                        .collect();
                    (year.label.clone(), items)
                });
                self.show(title, rows, Some(i), None);
            }
            Action::Categories => {
                let rows = FilmCategory::ALL
                    .into_iter()
                    .map(|kind| {
                        (
                            Choice::new(
                                kind.label(),
                                "",
                                self.category.get() == IndexCategory::Film(kind),
                            ),
                            Action::Category(kind),
                        )
                    })
                    .collect();
                self.show("内容类型", rows, Some(i), None);
            }
            Action::Category(kind) => {
                let next = IndexCategory::Film(kind);
                if self.category.get() == next {
                    self.root(Some(0));
                } else {
                    self.fetch(Directory::Index(next));
                }
            }
            Action::Group(index) => {
                let (title, rows) = self.filters.with(|filters| {
                    let group = &filters.groups()[index];
                    let items = group
                        .options()
                        .enumerate()
                        .map(|(n, value)| {
                            (
                                Choice::new(value, "", group.selected() == n),
                                Action::Set(index, n),
                            )
                        })
                        .collect();
                    (group.name().to_owned(), items)
                });
                self.show(title, rows, Some(i), None);
            }
            Action::Set(group, option) => {
                self.filters.with(|filters| filters.select(group, option));
                let apply = self.filters.with(|f| f.groups().len())
                    + 1
                    + usize::from(matches!(self.category.get(), IndexCategory::Film(_)));
                self.root(Some(apply));
            }
            Action::Reset => {
                self.filters.with(IndexFilters::reset);
                self.root(Some(i + 1));
            }
            Action::Apply => {
                self.visit(
                    Browse::Channel(Channel::Index(
                        self.category.get(),
                        Arc::new(self.filters.get()),
                    )),
                    None,
                );
            }
        }
    }
}
