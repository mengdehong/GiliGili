mod sections;
mod weekly;
use mobile_client::live::Browse as LiveSection;
pub(super) use sections::Sections;
use std::sync::Arc;
use ui_model::navigation::{FilmTab, LiveTab, PgcMode};

use app_core::{
    feed::RankCategory,
    pgc::FollowStatus,
    pgc_browse::{FilmCategory, IndexCategory, IndexFilters},
};
use mobile_client::{
    catalog::channels::{self as directory, Year},
    series,
};

use super::*;
use crate::picker::{Choice, Picker};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Directory {
    Ranks,
    Weeks,
}

pub(super) fn rank_queue(route: &Browse) -> bool {
    route.tab() == Some(Home::Ranking) && !route.portrait()
}

pub(super) fn controls(route: &Browse) -> Option<(usize, usize)> {
    match route.tab()? {
        Home::Ranking | Home::Weekly => Some((0, 0)),
        Home::Anime | Home::Film => match route {
            Browse::Channel(Channel::Following(_)) => None,
            Browse::Channel(Channel::Index(..)) => Some((1, 1)),
            _ => Some((0, 1)),
        },
        _ => None,
    }
}

pub(super) fn has_picker(route: &Browse) -> bool {
    matches!(
        route,
        Browse::Home(Home::Ranking | Home::Weekly)
            | Browse::Channel(Channel::Rank(_) | Channel::Weekly(_))
    )
}

pub(super) fn focus_range(b: Browser, route: &Browse) -> Option<(usize, usize)> {
    if let Browse::Live(section, _) = route {
        return (b.shell.family == UiFamily::LargeScreen)
            .then(|| Some((section.tab().tab_index()?, LiveTab::TABS.len() - 1)))
            .flatten();
    }
    let (active, last) = controls(route)?;
    match (b.shell.family, route.tab()) {
        (UiFamily::LargeScreen, Some(Home::Ranking | Home::Weekly)) => None,
        (UiFamily::Phone, Some(Home::Anime | Home::Film)) => None,
        _ => Some((active, last)),
    }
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
        (Home::Ranking, _) => Directory::Ranks,
        (Home::Weekly, _) => Directory::Weeks,
        (Home::Anime | Home::Film, 0) => {
            let target = Browse::Home(tab);
            if b.route.get_untracked() != target {
                b.go(target);
            }
            return;
        }
        (Home::Anime | Home::Film, _) => return open_index(b, Tab::Feed(tab)),
        _ => return,
    };
    b.sheet.set(Some(Sheet::Channels(panel)));
}

pub(super) fn open_index(b: Browser, tab: Tab) {
    let category = match tab {
        Tab::Live => return b.sheet.set(Some(Sheet::Index(index::Page::Live))),
        Tab::Feed(Home::Anime) => IndexCategory::Anime,
        Tab::Feed(Home::Film) => match b.route.get_untracked() {
            Browse::Channel(Channel::Index(category @ IndexCategory::Film(_), _)) => category,
            _ => IndexCategory::Film(FilmCategory::All),
        },
        _ => return,
    };
    b.sheet
        .set(Some(Sheet::Index(index::Page::Series(category))));
}

pub(super) fn open(b: Browser) {
    let route = b.route.get_untracked();
    if let Some((active, _)) = controls(&route)
        && let Some(tab) = route.tab()
    {
        select(
            b,
            tab,
            if matches!(tab, Home::Anime | Home::Film) {
                active.max(2)
            } else {
                active
            },
        );
    }
}

pub(super) fn swipe_following(
    b: Browser,
    query: mobile_client::catalog::channels::FollowQuery,
    swipe: Swipe,
) {
    if let Some(index) = swipe.index(&sections::FOLLOW_STATUSES, query.status) {
        let status = sections::FOLLOW_STATUSES[index];
        b.go(Browse::Channel(Channel::Following(
            mobile_client::catalog::channels::FollowQuery { status, ..query },
        )));
    }
}

pub(super) fn follow_slide(
    old: &mobile_client::catalog::channels::FollowQuery,
    new: &mobile_client::catalog::channels::FollowQuery,
) -> Option<f32> {
    if old.kind != new.kind || old.status == new.status {
        return None;
    }
    let old_index = sections::FOLLOW_STATUSES
        .iter()
        .position(|status| *status == old.status)?;
    let new_index = sections::FOLLOW_STATUSES
        .iter()
        .position(|status| *status == new.status)?;
    let delta = crate::kit::transition::ordered(&old_index, &new_index);
    (delta != 0.).then_some(delta)
}

pub(super) fn large_swipe(b: Browser, swipe: Swipe) -> bool {
    let route = b.route.get_untracked();
    if let Browse::Channel(Channel::Following(query)) = route {
        swipe_following(b, query, swipe);
        return true;
    }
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
    Browse::Live(section, tab.label().into())
}

pub(super) fn select_tab(b: Browser, index: usize) {
    let route = b.route.get_untracked();
    if let Browse::Live(section, _) = route {
        if b.shell.family == UiFamily::LargeScreen
            && let Some(&(tab, _)) = LiveTab::TABS.get(index)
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

#[derive(Clone)]
enum Action {
    Visit(Browse),
    Year(usize),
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
    years: Stored<Vec<Year>>,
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
        years: stored(vec![]),
    };
    p.fetch(directory);
    let back = move || p.back();
    let choose = move |i| p.choose(i);
    on_back_press(move || {
        back();
        true
    });
    b.shell.on_key(move |key| {
        if p.ready.get_untracked() {
            p.picker.key(key, back, choose);
        } else if matches!(key, "back" | "left") {
            back();
        } else if key == "ok" && p.error.get_untracked().is_some() {
            p.fetch(p.directory.get());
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
            Directory::Ranks => self.root(None),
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
        }
    }
}
