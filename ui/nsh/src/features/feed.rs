mod actions;
mod areas;
mod card;
mod channels;
mod confirm;
mod creator;
mod filters;
mod following;
mod history;
mod incoming;
mod keyboard;
mod library;
#[cfg(test)]
mod listen_test;
mod mine;
mod navigation;
mod phone_tabs;
use navigation::Chrome;
mod playlist;
mod social;
mod social_card;

use std::{
    collections::{HashSet, VecDeque},
    rc::Rc,
};

use app_core::{feed::preferences::FeedPrefs, snapshots::SnapshotLoad};
use mobile_client::catalog::{self, Browse, Card, Channel, Cursor, Home, Target};
use mobile_client::preferences::CardDensity;
use mobile_client::snapshots;
use nsh_core::element::ImageSrc;

use super::*;
use crate::{
    kit::tabs::{ScrollableTabs, Swipe, swipe_from},
    layouts::feed::Geometry,
    policy::UiContext,
    tokens::{self, TypeScale},
};

const MAX_CARDS: usize = 4096;
const LIVE_TOOL: usize = Home::ALL.len();
const SEARCH_TOOL: usize = LIVE_TOOL + 1;
const AREAS_TOOL: usize = SEARCH_TOOL + 5;
const REFRESH_TOOL: usize = SEARCH_TOOL + 1;
const BACK_TOOL: usize = SEARCH_TOOL + 2;
const FIND_TOOL: usize = SEARCH_TOOL + 3;
const FEED_TOOL: usize = SEARCH_TOOL + 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sheet {
    Library,
    Space,
    Social,
    Find,
    Channels(channels::Directory),
    Playlist(Option<usize>),
    Card(usize),
    Shortcuts,
    Filters,
    Areas,
    Downloads,
    Account,
    Settings,
    Feed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    Rail(Primary),
    Mine(mine::Entry),
    Tool(usize),
    Filter(usize),
    Popular(usize),
    Author(usize),
    Topics,
    Card(usize),
}

#[derive(Default)]
struct Rows {
    issue: Option<app_core::feed::WeeklyIssue>,
    order: Option<mobile_client::social::Order>,
    paused: bool,
    documents: mobile_client::article::PostCache,
    items: Vec<Rc<Card>>,
    keys: HashSet<String>,
    next: Option<Cursor>,
}

impl Rows {
    fn append(&mut self, page: catalog::Page) {
        let before = self.items.len();
        let empty = page.items.is_empty();
        for mut card in page.items {
            if self.items.len() == MAX_CARDS {
                break;
            }
            if self.keys.insert(card.target.key()) {
                if let Some(document) = card.document.take() {
                    self.documents.insert(document);
                }
                self.items.push(Rc::new(card));
            }
        }
        let added = self.items.len() > before;
        // A page can be entirely filtered. Keep its cursor, but never let
        // layout repeatedly issue reads in search of a visible entry.
        self.paused = !added
            && self.items.len() < MAX_CARDS
            && (matches!(page.next, Some(Cursor::Social(_)))
                || (empty
                    && matches!(page.next, Some(Cursor::Recommendation(_) | Cursor::Page(_)))))
            && page.next != self.next;
        self.next = page
            .next
            .filter(|_| (added || self.paused) && self.items.len() < MAX_CARDS);
    }

    fn prepend_recommendations(&mut self, page: catalog::Page) {
        let older = std::mem::take(self).items;
        self.append(page);
        for card in older {
            if self.items.len() >= app_core::feed::MAX_FEED_CARDS {
                break;
            }
            if self.keys.insert(card.target.key()) {
                self.items.push(card);
            }
        }
    }
}

struct Origin {
    grid: SavedTab,
    video: Option<detail::ReturnPath>,
}

struct SavedTab {
    identity: Option<app_core::accounts::Identity>,
    route: Browse,
    rows: Rows,
    geometry: Geometry,
    anchor: usize,
    first: usize,
    offset: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Feed(Home),
    Live,
}

const PHONE_TABS: [Tab; 5] = [
    Tab::Live,
    Tab::Feed(Home::Recommended),
    Tab::Feed(Home::Popular),
    Tab::Feed(Home::Anime),
    Tab::Feed(Home::Film),
];
const CHARTS: [Home; 3] = [Home::Ranking, Home::Weekly, Home::Classics];

fn chart(route: &Browse) -> bool {
    route.tab().is_some_and(|tab| CHARTS.contains(&tab))
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Self::Live => "直播",
            Self::Feed(home) => home.label(),
        }
    }

    fn primary(self) -> Self {
        match self {
            Self::Feed(home) if CHARTS.contains(&home) => Self::Feed(Home::Popular),
            _ => self,
        }
    }

    fn of(route: &Browse) -> Option<Self> {
        match route {
            Browse::Live(..) => Some(Self::Live),
            _ => route.tab().map(Self::Feed),
        }
    }

    fn root(self) -> Browse {
        match self {
            Self::Feed(tab) => Browse::Home(tab),
            Self::Live => Browse::Live(mobile_client::live::Browse::Hot, "热门".into()),
        }
    }
}

impl Default for Tab {
    fn default() -> Self {
        Self::Feed(Home::default())
    }
}

#[derive(Default)]
struct Tabs {
    active: Tab,
    last_feed: Home,
    social: Option<mobile_client::social::Filter>,
    saved: VecDeque<SavedTab>,
}

impl Tabs {
    fn stash(&mut self, entry: SavedTab) {
        self.saved.retain(|page| page.route != entry.route);
        if entry.rows.items.is_empty() {
            return;
        }
        self.saved.push_front(entry);
        let mut cards = 0;
        let keep = self
            .saved
            .iter()
            .take(3)
            .take_while(|page| {
                cards += page.rows.items.len();
                cards <= MAX_CARDS
            })
            .count();
        self.saved.truncate(keep);
    }

    fn last(&self, tab: Tab) -> Browse {
        self.saved
            .iter()
            .find(|entry| Tab::of(&entry.route) == Some(tab))
            .map_or_else(|| tab.root(), |entry| entry.route.clone())
    }

    fn take(&mut self, route: &Browse) -> Option<SavedTab> {
        if let Some(tab) = Tab::of(route) {
            self.active = tab;
        }
        if let Some(Tab::Feed(home)) = Tab::of(route) {
            self.last_feed = home;
        }
        let index = self.saved.iter().position(|entry| entry.route == *route)?;
        self.saved.remove(index)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Open,
    Refresh,
    More,
}

#[derive(Clone, Copy)]
struct Browser {
    shell: Shell,
    route: Signal<Browse>,
    rows: Stored<Rows>,
    tabs: Stored<Tabs>,
    home_tabs: ScrollableTabs,
    search_tabs: ScrollableTabs,
    previous: Stored<VecDeque<Origin>>,
    creator: creator::Header,
    social: social::Header,
    following: following::Following,
    offset: Stored<f32>,
    away: Signal<bool>,
    restore: Task,
    retry: Stored<Load>,
    history: history::Manager,
    confirm: confirm::Confirm,
    count: Signal<usize>,
    revision: Signal<u64>,
    list: ElementRef,
    visible: Stored<Option<(usize, usize)>>,
    geometry: Memo<Geometry>,
    chrome: Memo<Rc<Chrome>>,
    focus: Signal<Focus>,
    mine_state: mine::State,
    mine_focus: Stored<Option<Focus>>,
    error: Signal<Option<String>>,
    locked: Signal<bool>,
    loading: Signal<bool>,
    refreshing: Signal<bool>,
    request: Task,
    search: Signal<bool>,
    detail: detail::Navigation,
    gallery: gallery::Gallery,
    sheet: Signal<Option<Sheet>>,
    banner: Signal<Option<String>>,
    banner_timeout: Task,
    anchor: Stored<usize>,
}

pub(crate) fn page(shell: Shell) -> View {
    let chrome = computed(move || {
        shell.preferences.with(|prefs| {
            Rc::new(Chrome::new(
                &prefs.navigation,
                !shell.phone_navigation,
                |item| shell.supports(item),
            ))
        })
    });
    let start = chrome.with_untracked(|c| c.start);
    let route = signal(Browse::Home(start));
    let in_chart = computed(move || shell.phone_navigation && route.with(chart));
    let b = Browser {
        shell,
        route,
        rows: stored(Rows::default()),
        tabs: stored(Tabs {
            active: Tab::Feed(start),
            last_feed: start,
            ..Default::default()
        }),
        home_tabs: ScrollableTabs::new(),
        search_tabs: ScrollableTabs::new(),
        chrome,
        previous: stored(VecDeque::new()),
        creator: creator::Header::new(),
        social: social::Header::new(),
        following: following::Following::new(),
        offset: stored(0.),
        away: signal(false),
        restore: Task::new(),
        retry: stored(Load::Refresh),
        history: history::Manager::new(),
        confirm: confirm::Confirm::new(),
        count: signal(0),
        revision: signal(0),
        list: element_ref(),
        visible: stored(None),
        geometry: computed(move || {
            let ctx = shell.policy();
            let directory = route.with(social::directory);
            let density = if directory {
                CardDensity::Standard
            } else {
                shell.preferences.with(|p| p.card_density)
            };
            let (layout, primary_count) = chrome.with(|nav| (nav.layout, nav.primary.len()));
            let mut geometry = Geometry::from_policy(
                ctx,
                route.with(Browse::portrait),
                layout,
                if in_chart.get() { 0 } else { primary_count },
                density,
            );
            if shell.phone_navigation && route.with(social::posts) {
                geometry.columns = 1;
                geometry.spacing = 0.;
                geometry.margin = 0.;
                geometry.width = ctx.content_width()
                    - if geometry.bottom {
                        0.
                    } else {
                        ctx.rail_width()
                    };
                geometry.estimated = geometry.width * 0.56 + 146.;
            } else if directory {
                geometry.columns = if geometry.compact {
                    1
                } else {
                    geometry.columns.min(3)
                };
                geometry.estimated = social::directory_height(ctx);
            }
            geometry
        }),
        focus: signal(Focus::Card(0)),
        mine_state: mine::State::new(),
        mine_focus: stored(None),
        error: signal(None),
        locked: signal(false),
        loading: signal(false),
        refreshing: signal(false),
        request: Task::new(),
        search: signal(false),
        detail: detail::Navigation::new(),
        gallery: gallery::Gallery::new(shell),
        sheet: signal(None),
        banner: signal(None),
        banner_timeout: Task::new(),
        anchor: stored(0),
    };
    b.confirm.listen(b);
    b.history.listen(b);
    b.listen_for_shortcuts();
    b.fetch(Load::Open);
    effect(move || {
        let ctx = shell.policy();
        let nav = b.chrome.get();
        let current = b.focus.get_untracked();
        match current {
            Focus::Tool(REFRESH_TOOL)
                if b.route.with(Browse::tab).is_some() && !ctx.shows_top_bar_refresh() =>
            {
                let tab = b
                    .route
                    .with_untracked(Tab::of)
                    .unwrap_or(Tab::Feed(nav.start));
                b.focus.set(Focus::Tool(navigation::tool(tab)));
            }
            Focus::Rail(item) => {
                let resolved = nav.focus(ctx, item);
                if resolved != current {
                    b.focus.set(resolved);
                }
            }
            _ => {}
        }
    });
    // NSH preserves the first visible item on a column change. A keyboard
    // selection can sit several rows below it and fall outside the new page.
    let columns = stored(untracked(|| b.geometry.get().columns));
    effect(move || {
        let count = b.geometry.get().columns;
        if columns.replace(count) != count
            && shell.keys.get_untracked()
            && let Focus::Card(index) = b.focus.get_untracked()
            && index < b.count.get_untracked()
        {
            b.list
                .scroll_to_index(index as u32, Percentage(0.4), px(0.), false);
        }
    });
    let previous = stored(chrome.get_untracked());
    effect(move || {
        if b.sheet.get().is_none() {
            let current = chrome.get();
            if previous.get() != current {
                untracked(|| b.reconcile_navigation(&current));
                previous.replace(current);
            }
        }
    });
    let mode = stored(shell.preferences.with_untracked(|p| p.history_mode));
    effect(move || {
        if b.sheet.get().is_none() {
            let next = shell.preferences.with(|p| p.history_mode);
            if mode.replace(next) != next {
                // Avoid restoring a cached home page from another recording
                // policy. Keep the currently visible grid and its focus.
                b.tabs.with(|tabs| tabs.saved.clear());
                b.notify(format!("本机观看和搜索记录 · {}", next.label()));
            }
        }
    });
    let feed = stored(shell.preferences.with_untracked(|p| p.feed.clone()));
    effect(move || {
        if b.sheet.get().is_none() {
            shell.preferences.with(|prefs| {
                feed.with(|previous| {
                    if *previous != prefs.feed {
                        untracked(|| b.feed_changed(previous, &prefs.feed));
                        *previous = prefs.feed.clone();
                    }
                })
            });
        }
    });
    if shell.incoming {
        incoming::listen(b);
    }
    if shell.system_menu {
        let can_back = computed(move || {
            b.detail.current.get().is_some()
                || b.gallery.visible()
                || b.sheet.get().is_some()
                || b.search.get()
                || b.away.get()
                || in_chart.get()
                || !matches!(b.route.get(), Browse::Home(_))
        });
        effect(move || host_post("lab.canBack", Value::Bool(can_back.get())));
    }
    effect(move || {
        if shell.identity_epoch.get() > 0 {
            untracked(|| {
                shell.saved.set(None);
                b.tabs.with(|tabs| tabs.saved.clear());
                b.tabs.with(|tabs| tabs.social = None);
                b.following.clear();
                b.previous.with(VecDeque::clear);
                if let Some(reset) = b.route.with_untracked(|r| {
                    social::reset_account(r, shell.phone_navigation && shell.secure_storage)
                        .or_else(|| library::reset_account(r))
                }) {
                    b.route.set(reset);
                }
                b.reset();
                b.fetch(Load::Open);
            });
        }
    });
    effect(move || {
        if let Some(change) = shell.creator_change.get() {
            untracked(|| b.creator_changed(change));
        }
    });
    effect(move || {
        if let Some((id, state)) = shell.saved.get() {
            untracked(|| b.saved_changed(id, state));
        }
    });
    on_host_event("lab.key", move |event| {
        if b.detail.current.get_untracked().is_some()
            || b.sheet.get_untracked().is_some()
            || b.search.get_untracked()
        {
            return;
        }
        if let Some(key) = event.as_str() {
            b.key(key);
        }
    });
    on_back_press(move || b.back());

    // B12: Hide Browse container with `.invisible()` (View.INVISIBLE on Android)
    // when covered by opaque fullscreen overlays so scroll/focus state is
    // preserved while preventing uiautomator node bleed-through. Keep Browse
    // visible behind translucent sheets and dialogs.
    let opaque_covered = move || {
        b.detail.current.get().is_some()
            || b.gallery.visible()
            || matches!(
                b.sheet.get(),
                Some(Sheet::Downloads | Sheet::Settings | Sheet::Account)
            )
    };
    let ctx = shell.ui_ctx;
    let inline = computed(move || b.inline_sections());

    view()
        .size_full()
        .bg(rgb(tokens::BG))
        .child(
            view()
                .flex_1()
                .flex_col()
                .accessibility_elements_hidden(move || b.covered())
                .style_when(opaque_covered, |s| s.invisible())
                .child(
                    view()
                        .flex_1()
                        .min_h_0()
                        .flex_row()
                        .child(when(
                            move || !b.geometry.get().bottom && !in_chart.get(),
                            move || dynamic(move || b.rail(false)),
                        ))
                        .child(
                            view()
                                .flex_1()
                                .min_w_0()
                                .flex_col()
                                .pt(move || {
                                    px(if route.get() == Browse::Mine {
                                        ctx.get().overscan_padding().top
                                    } else {
                                        0.
                                    })
                                })
                                .child(when(
                                    move || route.get() != Browse::Mine && !in_chart.get(),
                                    move || {
                                        when(
                                            move || {
                                                shell.phone_navigation
                                                    && route.with(Tab::of).is_some()
                                            },
                                            move || b.phone_header(false),
                                        )
                                        .otherwise(
                                            move || {
                                                when(
                                                    move || {
                                                        shell.phone_navigation
                                                            && route
                                                                .with(social::phone_index)
                                                                .is_some()
                                                    },
                                                    move || b.phone_header(true),
                                                )
                                                .otherwise(move || b.toolbar(inline))
                                            },
                                        )
                                    },
                                ))
                                .child(when(in_chart, move || b.chart_header()))
                                .child(when(
                                    move || {
                                        !inline.get()
                                            && route.with(|r| library::keyword(r).is_some())
                                    },
                                    move || library::bar(b, false),
                                ))
                                .child(when(
                                    move || {
                                        !in_chart.get()
                                            && route.with(|r| channels::controls(r).is_some())
                                    },
                                    move || channels::bar(b),
                                ))
                                .child(when(
                                    move || matches!(route.get(), Browse::Creator(_)),
                                    move || b.creator.view(b),
                                ))
                                .child(when(
                                    move || {
                                        !inline.get()
                                            && route.with(|r| {
                                                matches!(r, Browse::Social(_))
                                                    && (!shell.phone_navigation || social::topic(r))
                                            })
                                    },
                                    move || b.social.view(b, false),
                                ))
                                .child(when(
                                    move || {
                                        b.error.get().is_some()
                                            && b.count.get() > 0
                                            && b.retry.get() != Load::More
                                    },
                                    move || {
                                        view()
                                            .test_id("refresh-failed")
                                            .w_full()
                                            .min_h(move || {
                                                px(if ctx.get().is_tv() { 50. } else { 44. })
                                            })
                                            .flex_row()
                                            .items_center()
                                            .justify_center()
                                            .gap(px(tokens::space::MD))
                                            .pl(move || px(b.left_inset() + tokens::space::MD))
                                            .pr(move || {
                                                px(ctx.get().overscan_padding().right
                                                    + tokens::space::MD)
                                            })
                                            .bg(rgb(tokens::RAISED))
                                            .role(AccessibilityRole::Button)
                                            .label("更新失败，已保留原内容。重试")
                                            .on_press(move || b.fetch(Load::Refresh))
                                            .child(
                                                text("更新失败，已保留原内容")
                                                    .text_size(move || {
                                                        px(TypeScale::for_distance(
                                                            ctx.get().distance,
                                                        )
                                                        .label)
                                                    })
                                                    .text_color(rgb(tokens::INK))
                                                    .number_of_lines(1)
                                                    .flex_shrink(1.),
                                            )
                                            .child(
                                                text("重试")
                                                    .text_size(move || {
                                                        px(TypeScale::for_distance(
                                                            ctx.get().distance,
                                                        )
                                                        .label)
                                                    })
                                                    .text_color(rgb(tokens::ACCENT))
                                                    .number_of_lines(1),
                                            )
                                    },
                                ))
                                .child(when(
                                    move || shell.phone_navigation && route.with(social::timeline),
                                    move || b.following.strip(b),
                                ))
                                .child(
                                    view()
                                        .flex_1()
                                        .min_w_0()
                                        .min_h_0()
                                        .pl(move || {
                                            if b.geometry.get().bottom || in_chart.get() {
                                                px(ctx.get().overscan_padding().left)
                                            } else {
                                                px(0.)
                                            }
                                        })
                                        .pr(move || px(ctx.get().overscan_padding().right))
                                        .pb(move || {
                                            if b.geometry.get().bottom {
                                                px(0.)
                                            } else {
                                                px(ctx.get().overscan_padding().bottom)
                                            }
                                        })
                                        .child(
                                            when(
                                                move || route.get() == Browse::Mine,
                                                move || b.mine(),
                                            )
                                            .otherwise(move || {
                                                swipe_from(shell, move |swipe, x| b.swipe(swipe, x))
                                                    .flex_1()
                                                    .min_w_0()
                                                    .min_h_0()
                                                    .child(
                                                        when(
                                                            move || route.with(social::directory),
                                                            move || b.grid(true, false),
                                                        )
                                                        .otherwise(move || {
                                                            when(
                                                                move || {
                                                                    shell.phone_navigation
                                                                        && route.with(social::posts)
                                                                },
                                                                move || b.grid(false, true),
                                                            )
                                                            .otherwise(move || b.grid(false, false))
                                                        }),
                                                    )
                                            }),
                                        ),
                                ),
                        ),
                )
                .child(when(
                    move || b.geometry.get().bottom,
                    move || dynamic(move || b.rail(true)),
                )),
        )
        .child(dynamic(move || {
            let message = b.banner.get()?;
            Some(
                view()
                    .absolute()
                    .inset_0()
                    .items_center()
                    .justify_end()
                    .pointer_events(PointerEvents::None)
                    .pb(move || px(ctx.get().overscan_padding().bottom + 74.))
                    .child(
                        view()
                            .rounded(px(tokens::radius::LG))
                            .px(px(18.))
                            .py(px(tokens::space::MD))
                            .bg(rgb(tokens::player::SCRIM).opacity(0.94))
                            .border_1()
                            .border_color(tokens::hairline())
                            .child(
                                text(message)
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).body)
                                    })
                                    .text_color(rgb(tokens::INK))
                                    .number_of_lines(2),
                            ),
                    ),
            )
        }))
        .child(b.history.dialog(b))
        .child(when(b.search, move || b.global_search()))
        .child(dynamic(move || {
            let close = move || b.sheet.set(None);
            b.sheet.get().map(|sheet| {
                untracked(|| {
                    let content = match sheet {
                        Sheet::Find => b.find().into_element(),
                        Sheet::Library => library::page(b).into_element(),
                        Sheet::Space => creator::more(b).into_element(),
                        Sheet::Social => social::more(b).into_element(),
                        Sheet::Areas => areas::page(b).into_element(),
                        Sheet::Channels(directory) => channels::page(b, directory).into_element(),
                        Sheet::Card(index) => actions::page(b, index).into_element(),
                        Sheet::Playlist(index) => playlist::page(b, index).into_element(),
                        Sheet::Filters => filters::page(b).into_element(),
                        Sheet::Downloads => downloads::page(
                            shell,
                            move || b.detail.current.get().is_some(),
                            b.detail,
                            close,
                        )
                        .into_element(),
                        Sheet::Feed => settings::feed::page(shell, close).into_element(),
                        Sheet::Settings => settings::page(shell, close).into_element(),
                        Sheet::Shortcuts => keyboard::help(b).into_element(),
                        Sheet::Account => account::page(
                            shell,
                            shell.phone_navigation
                                && b.locked.get_untracked()
                                && b.route.with_untracked(social::timeline),
                            close,
                        )
                        .into_element(),
                    };
                    view()
                        .absolute()
                        .inset_0()
                        .when(
                            matches!(sheet, Sheet::Downloads | Sheet::Settings | Sheet::Account),
                            |v| v.bg(rgb(tokens::BG)),
                        )
                        .child(content)
                })
            })
        }))
        .child(dynamic(move || {
            b.detail.current.get().map(|link| {
                untracked(|| match link {
                    Target::Live(room) => live::page(
                        shell,
                        move || b.detail.pop(),
                        |leave| b.detail.on_leave(move || leave()),
                        room,
                        b.adjacent(room, false).is_some(),
                        b.adjacent(room, true).is_some(),
                        move |forward| b.change_room(room, forward),
                    ),
                    link => detail::page(shell, link, b.detail, move |route, path| {
                        b.open_grid(route, Some(path))
                    }),
                })
            })
        }))
        .child(b.gallery.view())
}

impl Browser {
    fn adjacent(&self, room: std::num::NonZeroU64, forward: bool) -> Option<usize> {
        self.rows.with(|rows| {
            let current = rows
                .items
                .iter()
                .position(|c| c.target == Target::Live(room))?;
            let is_room = |index: &usize| matches!(rows.items[*index].target, Target::Live(_));
            if forward {
                (current + 1..rows.items.len()).find(is_room)
            } else {
                (0..current).rev().find(is_room)
            }
        })
    }

    fn change_room(self, room: std::num::NonZeroU64, forward: bool) {
        if let Some(index) = self.adjacent(room, forward) {
            self.anchor.replace(index);
            self.list
                .scroll_to_index(index as u32, Percentage(0.5), px(0.), false);
            self.show(index);
            if index + 3 >= self.count.get_untracked() {
                self.fetch(Load::More);
            }
        }
    }

    fn scrolled(self, offset: f32) {
        self.offset.replace(offset.max(0.));
        self.away.set(offset > 4.);
    }

    fn reset(self) {
        self.creator.reset();
        self.social.reset();
        self.reset_grid();
    }

    fn reset_grid(self) {
        self.confirm.cancel();
        self.history.reset();
        self.request.cancel();
        self.restore.cancel();
        self.rows.replace(Rows::default());
        self.count.set(0);
        self.visible.replace(None);
        self.anchor.replace(0);
        self.scrolled(0.);
        self.error.set(None);
        self.locked.set(false);
        self.loading.set(false);
        self.refreshing.set(false);
        self.focus.set(Focus::Card(0));
        self.list.scroll_to_offset(px(0.), false);
    }

    fn feed_changed(self, before: &FeedPrefs, after: &FeedPrefs) {
        let changed = |route: &Browse| match route.tab() {
            Some(Home::Recommended) => {
                before.source != after.source || before.filters != after.filters
            }
            Some(Home::Popular | Home::Ranking | Home::Weekly | Home::Classics) => {
                before.filters != after.filters
            }
            _ => false,
        };
        self.tabs
            .with(|tabs| tabs.saved.retain(|saved| !changed(&saved.route)));
        self.previous.with(|stack| {
            for origin in stack {
                if changed(&origin.grid.route) {
                    origin.grid.rows = Rows::default();
                }
            }
        });
        if self.route.with_untracked(changed) {
            self.reset_grid();
            self.fetch(Load::Open);
        }
    }

    fn load_header(self, route: &Browse, refresh: bool) {
        match route {
            Browse::Creator(query) => self.creator.load(self.shell, query.at.uid, refresh),
            Browse::Social(query) => {
                if self.shell.phone_navigation
                    && self.shell.secure_storage
                    && social::timeline(route)
                {
                    self.following.load(self.shell, refresh);
                }
                self.social.load(self.shell, query, refresh);
            }
            _ => {}
        }
    }

    fn fetch(self, mode: Load) {
        if self.route.get_untracked() == Browse::Mine {
            self.focus
                .set(self.mine_focus.get().unwrap_or_else(|| self.mine_start()));
            return;
        }
        let append = mode == Load::More;
        let cursor = if append {
            if self.loading.get_untracked() || self.count.get_untracked() >= MAX_CARDS {
                return;
            }
            let Some(next) = self.rows.with(|rows| rows.next.clone()) else {
                return;
            };
            Some(next)
        } else {
            None
        };
        let route = self.route.get_untracked();
        if !append {
            self.history.cancel_update();
            self.load_header(&route, mode == Load::Refresh);
        }
        self.error.set(None);
        self.locked.set(false);
        self.retry
            .replace(if append { Load::More } else { Load::Refresh });
        self.loading.set(true);
        self.refreshing
            .set(!append && self.count.get_untracked() > 0);
        let client = self.shell.client.get();
        let prefs = self
            .shell
            .preferences
            .with_untracked(|prefs| prefs.feed.clone());
        self.request.start(async move {
            let result = match route {
                Browse::Home(tab) if !append => self.load_home(&client, tab, mode, prefs).await,
                _ => catalog::load(&client, route, cursor, prefs)
                    .await
                    .and_then(|loaded| {
                        let identity = loaded.identity;
                        if append && self.history.identity.get() != identity {
                            return Err(RequestError::Unavailable(
                                "内容库账号已切换，请刷新".into(),
                            ));
                        }
                        self.history.identity.replace(identity);
                        Ok(Some(loaded))
                    }),
            };
            match result {
                Err(error) => {
                    log::warn!("browse: {}", error.diagnostic());
                    if error.needs_sign_in()
                        && matches!(
                            self.route.get_untracked(),
                            Browse::Library(..) | Browse::Social(_)
                        )
                    {
                        self.rows.replace(Rows::default());
                        self.count.set(0);
                        self.focus.set(Focus::Card(0));
                        if self.route.with_untracked(social::timeline) {
                            self.following.clear();
                        }
                        self.locked.set(true);
                    }
                    self.error.set(Some(describe(&error)));
                }
                Ok(Some(page)) => self.display(page, mode),
                Ok(None) => {}
            }
            // Rows and retry are stored values. Publish the loading transition
            // last so empty views and footers see the newly committed cursor
            // even when the visible item count did not change.
            self.refreshing.set(false);
            self.loading.set(false);
        });
    }

    async fn load_home(
        self,
        client: &Client,
        tab: Home,
        mode: Load,
        prefs: FeedPrefs,
    ) -> Result<Option<catalog::Loaded>, RequestError> {
        let refresh = (mode == Load::Refresh).then(|| {
            self.rows.with(|rows| match rows.next {
                Some(Cursor::Recommendation(index)) => index,
                _ => 1,
            })
        });
        let selection = prefs.clone();
        let mode = if mode == Load::Open {
            SnapshotLoad::Open
        } else {
            SnapshotLoad::Refresh
        };
        let opening = client
            .read(Priority::Interactive, move |app| {
                snapshots::open(app, tab, mode, &selection)
            })
            .await?;
        if let Some(page) = opening.cached {
            log::info!("home snapshot stale={}", opening.stale);
            if self.shell.initial_page.get().is_some() {
                let source = if opening.stale { "stale" } else { "snapshot" };
                self.shell.initial_page.replace(Some(source));
            }
            self.display(page, Load::Open);
        }
        if !opening.refresh {
            return Ok(None);
        }
        let page = client
            .read(Priority::Interactive, move |app| {
                snapshots::fetch(app, opening.ticket, prefs, refresh)
            })
            .await?;
        // A background refresh can prime the next open without moving the
        // card under the viewer or replacing a grid behind the player.
        let engaged = self.detail.current.get_untracked().is_some()
            || self.away.get_untracked()
            || !matches!(self.focus.get_untracked(), Focus::Card(0));
        Ok((!opening.stale || !engaged).then_some(page))
    }

    fn display(self, loaded: catalog::Loaded, mode: Load) {
        let append = mode == Load::More;
        if !append
            && matches!(
                self.sheet.get_untracked(),
                Some(Sheet::Card(_) | Sheet::Playlist(_))
            )
        {
            return;
        }
        let retain = mode == Load::Refresh
            && self.route.with_untracked(Browse::tab) == Some(Home::Recommended)
            && self
                .shell
                .preferences
                .with_untracked(|prefs| prefs.feed.keep_on_refresh);
        let count = self.rows.with(|rows| {
            if retain {
                rows.prepend_recommendations(loaded.page);
                return rows.items.len();
            }
            if !append {
                *rows = Rows::default();
                rows.issue = loaded.issue;
            }
            if let Some(order) = loaded.order {
                if let Some(previous) = rows.order.as_mut() {
                    previous.folded |= order.folded;
                } else {
                    rows.order = Some(order);
                }
            }
            rows.append(loaded.page);
            rows.items.len()
        });
        if !append {
            self.revision.update(|n| *n += 1);
            self.list.scroll_to_offset(px(0.), false);
            self.anchor.replace(0);
            self.scrolled(0.);
            if matches!(self.focus.get_untracked(), Focus::Card(_)) {
                self.focus.set(Focus::Card(0));
            }
        }
        self.count.set(count);
        log::info!("browse ready items={count}");
    }

    fn capture(self, route: Browse) -> SavedTab {
        let rows = self.rows.replace(Rows::default());
        let (first, last) = self.visible.get().unwrap_or((0, rows.items.len()));
        let anchor = match self.focus.get_untracked() {
            Focus::Card(index) => index,
            _ => self.anchor.get(),
        };
        let anchor = if (first..=last).contains(&anchor) {
            anchor
        } else {
            first
        };
        SavedTab {
            identity: self.history.identity.get(),
            route,
            rows,
            geometry: untracked(|| self.geometry.get()),
            first,
            anchor,
            offset: self.offset.get(),
        }
    }

    fn recall(self, saved: SavedTab) {
        let count = saved.rows.items.len();
        let anchor = saved.anchor.min(count.saturating_sub(1));
        self.history.identity.replace(saved.identity);
        self.rows.replace(saved.rows);
        self.focus.set(Focus::Card(anchor));
        self.anchor.replace(anchor);
        self.count.set(count);
        self.revision.update(|n| *n += 1);
        self.restore.start(async move {
            next_frame().await;
            if untracked(|| self.geometry.get()) == saved.geometry {
                self.list.scroll_to_offset(px(saved.offset), false);
            } else {
                let index = if self.shell.keys.get_untracked() {
                    anchor
                } else {
                    saved.first
                };
                self.list
                    .scroll_to_index(index as u32, Percentage(0.25), px(0.), false);
            }
        });
        log::info!("grid restored items={count} anchor={anchor}");
    }

    fn go(self, route: Browse) {
        self.navigate(route, None)
    }

    fn covered(self) -> bool {
        self.detail.current.get().is_some()
            || self.gallery.visible()
            || self.search.get()
            || self.sheet.get().is_some()
            || self.history.confirming()
    }

    fn swipe(self, swipe: Swipe, x: f32) {
        if self.covered() {
            return;
        }
        let route = self.route.get_untracked();
        if self.shell.phone_navigation && chart(&route) {
            if swipe == Swipe::Previous
                && x <= self.shell.policy_untracked().overscan_padding().left + 24.
            {
                self.back();
            }
            return;
        }
        if let Some(tab) = Tab::of(&route) {
            let nav = self.chrome.get_untracked();
            if let Some(index) = swipe.index(&nav.tabs, nav.primary_tab(tab)) {
                self.home(nav.tabs[index]);
            }
        } else if let Some((current, _)) = library::controls(&route, self.shell.secure_storage) {
            if let Some(index) =
                swipe.adjacent(current, library::sections(self.shell.secure_storage))
            {
                library::select(self, index);
            }
        } else {
            match route {
                Browse::Search(q) => {
                    if let Some(index) = swipe.index(&filters::CATEGORIES, q.category) {
                        filters::select(self, q, index);
                    }
                }
                Browse::Creator(q) => {
                    if let Some(index) =
                        swipe.index(&mobile_client::creator::Shelf::MAIN, q.at.shelf.parent())
                    {
                        self.creator.activate(self, index);
                    }
                }
                Browse::Social(q) => social::swipe(self, &q, swipe),
                _ => {}
            }
        }
    }

    fn home(self, tab: Tab) {
        let route = if self.route.with_untracked(Tab::of) == Some(tab) {
            tab.root()
        } else {
            self.tabs.with(|tabs| tabs.last(tab))
        };
        self.go(route);
    }

    fn navigate(self, route: Browse, prepared: Option<catalog::Page>) {
        self.search.set(false);
        let old = self.route.get_untracked();
        if old == Browse::Mine && route == old {
            self.focus.set(self.mine_start());
            return;
        }
        if old == route {
            self.focus.set(Focus::Card(0));
            self.anchor.replace(0);
            if self.away.get_untracked() {
                self.list.scroll_to_offset(px(0.), true);
            } else {
                self.fetch(Load::Refresh);
            }
            return;
        }
        if self.shell.phone_navigation && chart(&route) && chart(&old) {
            self.reset_grid();
            self.route.set(route);
            self.fetch(Load::Open);
            return;
        }
        self.previous.with(VecDeque::clear);
        if old == Browse::Mine
            && let focus @ Focus::Mine(_) = self.focus.get_untracked()
        {
            self.mine_focus.replace(Some(focus));
        }
        if old.tab().is_some()
            || (self.shell.phone_navigation
                && (matches!(old, Browse::Live(..)) || social::phone_index(&old).is_some()))
        {
            let saved = self.capture(old);
            self.tabs.with(|tabs| tabs.stash(saved));
        }
        self.reset();
        self.route.set(route.clone());
        if self.shell.phone_navigation
            && let Browse::Social(mobile_client::social::Query {
                stream: mobile_client::social::Stream::Timeline(filter),
                ..
            }) = &route
        {
            self.tabs.with(|tabs| tabs.social = Some(*filter));
        }
        if (self.shell.phone_navigation || !matches!(route, Browse::Live(..)))
            && let Some(saved) = self.tabs.with(|tabs| tabs.take(&route))
        {
            self.load_header(&route, false);
            self.recall(saved);
        } else if let Some(page) = prepared {
            self.display(page.into(), Load::Open);
        } else {
            self.fetch(Load::Open);
        }
    }

    fn open_grid(self, mut route: Browse, video: Option<detail::ReturnPath>) {
        let old = self.route.get_untracked();
        if matches!((&old,&route),(Browse::Creator(a),Browse::Creator(b)) if a.at == b.at)
            && video.is_none()
        {
            return;
        }
        let title_for = |target| {
            self.rows.with(|rows| {
                rows.items
                    .iter()
                    .find(|c| c.target == target)
                    .map(|c| c.title.clone())
                    .unwrap_or_default()
            })
        };
        match &mut route {
            Browse::Creator(q) if matches!(q.at.shelf, mobile_client::creator::Shelf::List(_)) => {
                q.caption = title_for(Target::Creator(q.at));
            }
            Browse::Social(q) => {
                if q.title.is_empty()
                    && let Some(link) = q.stream.link()
                {
                    q.title = title_for(Target::Social(link));
                }
            }
            _ => {}
        }
        let origin = Origin {
            grid: self.capture(old),
            video,
        };
        self.previous.with(|prior| {
            prior.push_front(origin);
            let mut total = 0;
            let keep = prior
                .iter()
                .take(3)
                .take_while(|item| {
                    total += item.grid.rows.items.len();
                    total <= MAX_CARDS
                })
                .count();
            prior.truncate(keep);
        });
        if !matches!(route, Browse::Creator(_)) {
            self.creator.reset();
        }
        if !matches!(route, Browse::Social(_)) {
            self.social.reset();
        }
        self.reset_grid();
        self.route.set(route);
        self.fetch(Load::Open);
    }

    fn open(self, target: Target) {
        if let Some(route) = target.grid() {
            self.open_grid(route, None);
        } else {
            self.detail.start(target);
        }
    }

    fn show(self, index: usize) {
        if self.history.editing.get_untracked() {
            self.ask_remove(index);
            return;
        }
        if self.history.opening(index) {
            return;
        }
        if let Some(target) = self
            .rows
            .with(|rows| rows.items.get(index).map(|item| item.target.clone()))
        {
            self.focus.set(Focus::Card(index));
            if let Target::Reading(source) = &target
                && let Some(document) = self.rows.with(|rows| rows.documents.get(*source))
            {
                self.detail.read(document);
            } else {
                self.open(target);
            }
        } else if self.count.get_untracked() == 0 && !self.loading.get_untracked() {
            self.empty_action();
        }
    }

    fn empty_action(self) {
        let route = self.route.get_untracked();
        if self.locked.get_untracked() && self.shell.secure_storage {
            self.sheet.set(Some(Sheet::Account));
        } else if self.error.get_untracked().is_some() {
            self.fetch(self.retry.get());
        } else if self.rows.with(|rows| rows.paused) {
            self.fetch(Load::More);
        } else if self.shell.phone_navigation && social::timeline(&route) && self.following.empty()
        {
            self.search.set(true);
        } else if social::filtered(&route) {
            self.search_topics("");
        } else if matches!(&route,Browse::Creator(q) if !q.keyword.is_empty()) {
            self.search_space("");
        } else if library::keyword(&route).is_some_and(|s| !s.is_empty()) {
            self.go(library::with_keyword(route, ""));
        } else if matches!(route, Browse::History(_) | Browse::Saved(_)) {
            self.home(self.tabs.with(|tabs| tabs.active));
        } else {
            self.fetch(Load::Refresh);
        }
    }

    fn ask_remove(self, index: usize) {
        if self.history.removing(index) {
            return;
        }
        if let Some(card) = self.rows.with(|rows| rows.items.get(index).cloned())
            && card.history_key.is_some()
        {
            self.focus.set(Focus::Card(index));
            self.history.ask(Some(&card));
        }
    }

    fn back(self) -> bool {
        if self.gallery.key("back") {
            return true;
        }
        if self.detail.current.get_untracked().is_some() {
            self.detail.pop();
        } else if self.sheet.get_untracked().is_some() {
            self.sheet.set(None);
        } else if self.search.get_untracked() {
            self.search.set(false);
            dismiss_keyboard();
        } else if self.history.back() {
            return true;
        } else if self.route.with_untracked(social::filtered) {
            self.search_topics("");
        } else if self
            .route
            .with_untracked(|r| matches!(r,Browse::Creator(q) if !q.keyword.is_empty()))
        {
            self.search_space("");
        } else if self
            .route
            .with_untracked(|r| library::keyword(r).is_some_and(|s| !s.is_empty()))
        {
            self.go(library::with_keyword(self.route.get_untracked(), ""));
        } else if let Some(previous) = self.previous.with(VecDeque::pop_front) {
            self.reset();
            self.route.set(previous.grid.route.clone());

            if previous.grid.rows.items.is_empty() {
                self.fetch(Load::Open);
            } else {
                self.load_header(&previous.grid.route, false);
                self.recall(previous.grid);
            }
            if let Some(path) = previous.video {
                self.detail.restore(path);
            }
        } else if self.shell.phone_navigation && self.route.with_untracked(chart) {
            self.home(Tab::Feed(Home::Popular));
        } else if let Browse::Channel(channel) = self.route.get_untracked() {
            self.go(Browse::Home(channel.tab()));
        } else if self.shell.phone_navigation
            && self
                .route
                .with_untracked(|r| navigation::destination(r) == Primary::History)
        {
            self.go(Browse::Mine);
        } else if self.shell.phone_navigation
            && matches!(self.route.get_untracked(), Browse::Live(..))
        {
            let last = self.tabs.with(|tabs| tabs.last_feed);
            self.home(Tab::Feed(last));
        } else if !matches!(self.route.get_untracked(), Browse::Home(_)) {
            self.home(self.tabs.with(|tabs| tabs.active));
        } else if self.away.get_untracked() {
            self.focus.set(Focus::Card(0));
            self.list.scroll_to_offset(px(0.), true);
        } else {
            return false;
        }
        true
    }

    fn select_tool(self, index: usize) {
        match index {
            FEED_TOOL => self.sheet.set(Some(Sheet::Feed)),
            FIND_TOOL => self.sheet.set(Some(Sheet::Find)),
            SEARCH_TOOL if matches!(self.route.get_untracked(), Browse::History(_)) => {
                if self.count.get_untracked() > 0 {
                    self.history.editing.update(|edit| *edit = !*edit);
                    if self.history.editing.get_untracked() {
                        self.focus.set(Focus::Card(
                            self.anchor.get().min(self.count.get_untracked() - 1),
                        ));
                    }
                }
            }
            LIVE_TOOL => self.home(Tab::Live),
            AREAS_TOOL => self.sheet.set(Some(Sheet::Areas)),
            SEARCH_TOOL
                if !self.shell.phone_navigation
                    && matches!(self.route.get_untracked(), Browse::Live(..)) =>
            {
                self.sheet.set(Some(Sheet::Areas))
            }
            SEARCH_TOOL
                if self.route.with_untracked(|r| {
                    creator::searchable(r)
                        || (!self.shell.phone_navigation && matches!(r, Browse::Social(_)))
                }) =>
            {
                self.sheet.set(Some(Sheet::Find))
            }
            SEARCH_TOOL if self.route.with_untracked(|r| library::keyword(r).is_some()) => {
                self.sheet.set(Some(Sheet::Find))
            }
            SEARCH_TOOL => self.search.set(true),
            REFRESH_TOOL if self.history.editing.get_untracked() => self.history.ask(None),
            REFRESH_TOOL => self.fetch(Load::Refresh),
            BACK_TOOL => {
                self.back();
            }
            _ => {
                if let Some(home) = Home::ALL.get(index) {
                    self.home(Tab::Feed(*home));
                }
            }
        }
    }

    fn shows_feed_button(self, ctx: UiContext, route: &Browse) -> bool {
        ctx.is_tv() && matches!(route.tab(), Some(Home::Recommended | Home::Popular))
    }

    fn home_tools(self, ctx: UiContext, nav: &Chrome, route: &Browse) -> Vec<usize> {
        let mut list: Vec<usize> = nav.tabs.iter().copied().map(navigation::tool).collect();
        if matches!(route, Browse::Live(..)) {
            list.push(AREAS_TOOL);
        }
        if self.shows_feed_button(ctx, route) {
            list.push(FEED_TOOL);
        }
        list.push(SEARCH_TOOL);
        if ctx.shows_top_bar_refresh() {
            list.push(REFRESH_TOOL);
        }
        list
    }

    fn key(self, key: &str) {
        if self.gallery.key(key) {
            return;
        }
        if key != "ok" {
            self.confirm.cancel();
        }
        let had_keys = self.shell.keys.get_untracked();
        self.shell.note_key_event(key);
        if key == "back" {
            if !self.back() {
                host_post("lab.finish", Value::Null);
            }
            return;
        }
        if self.search.get_untracked() || self.history.intercept(self, step_key(key, true)) {
            return;
        }
        let ctx = self.shell.policy_untracked();
        let current = self.focus.get_untracked();
        let n = self.count.get_untracked();
        let geo = untracked(|| self.geometry.get());
        let columns = geo.columns;
        let route = self.route.get_untracked();
        if route == Browse::Mine {
            if key == "search" {
                self.search.set(true);
            } else {
                self.mine_key(key);
            }
            return;
        }
        let popular =
            (self.shell.phone_navigation && route == Browse::Home(Home::Popular)).then_some(0);
        let is_search_results = matches!(route, Browse::Search(_));
        let filter = match &route {
            Browse::Search(query) => Some((
                filters::index(query.category),
                filters::last(query.category),
            )),
            Browse::Creator(q) => Some(self.creator.controls(q.at.shelf)),
            Browse::Social(q) if !self.shell.phone_navigation || social::topic(&route) => {
                Some(social::controls(self, q))
            }
            Browse::Social(_) => social::phone_index(&route).map(|i| (i, 2)),
            _ => library::focus_range(self, &route).or_else(|| channels::controls(&route)),
        };
        let active_rail = navigation::destination(&route);
        let nav = self.chrome.get_untracked();
        let rail_focus = match nav.focus(ctx, active_rail) {
            Focus::Tool(_) if !geo.bottom => nav
                .side_rail_groups()
                .0
                .into_iter()
                .next()
                .map_or(Focus::Rail(Primary::Home), Focus::Rail),
            other => other,
        };
        let timeline = self.shell.phone_navigation && social::timeline(&route);
        let timeline_tab = social::phone_index(&route).filter(|_| timeline);
        let authors = if timeline {
            self.following.last()
        } else {
            None
        };
        let guest = timeline && self.locked.get_untracked();
        let tools: Vec<usize> = if timeline_tab.is_some() {
            vec![SEARCH_TOOL]
        } else if matches!(route, Browse::History(_)) && !self.history.editing.get_untracked() {
            let mut list = vec![BACK_TOOL, FIND_TOOL, SEARCH_TOOL];
            if ctx.shows_top_bar_refresh() {
                list.push(REFRESH_TOOL);
            }
            list
        } else if active_rail != Primary::Home
            && (!self.shell.phone_navigation || active_rail != Primary::Live)
        {
            let mut list = vec![BACK_TOOL, SEARCH_TOOL];
            if ctx.shows_top_bar_refresh() {
                list.push(REFRESH_TOOL);
            }
            list
        } else {
            self.home_tools(ctx, &nav, &route)
        };
        let top = match active_rail {
            Primary::Live if self.shell.phone_navigation => LIVE_TOOL,
            Primary::Home => Tab::of(&route)
                .map(|t| nav.primary_tab(t))
                .map_or_else(|| tools.first().copied().unwrap_or(0), navigation::tool),
            Primary::History => BACK_TOOL,
            _ => SEARCH_TOOL,
        };
        let restore = || {
            let index = self.anchor.get().min(n.saturating_sub(1));
            let (start, end) = self.visible.get().unwrap_or((0, n));
            Focus::Card(if index < start || index > end {
                start.min(n.saturating_sub(1))
            } else {
                index
            })
        };
        let inline = timeline_tab.is_some() || untracked(|| self.inline_sections());
        let toolbar = || {
            let mut row: Vec<_> = tools.iter().copied().map(Focus::Tool).collect();
            if popular.is_some() {
                row.extend((0..CHARTS.len()).map(Focus::Popular));
            }
            if let Some((_, last)) = filter {
                let index = if timeline_tab.is_some() {
                    0
                } else if inline {
                    1
                } else {
                    row.len()
                };
                row.splice(index..index, (0..=last).map(Focus::Filter));
            }
            row
        };
        let next = match (current, key) {
            _ if self.shell.phone_navigation && chart(&route) => {
                let Some(next) = self.chart_key(key, &route, current, restore()) else {
                    return;
                };
                next
            }
            (_, "tab" | "shiftTab") if !had_keys => restore(),
            (_, "tab" | "shiftTab") => {
                let mut chrome: Vec<_> = if is_search_results {
                    let mut row = if ctx.is_tv() {
                        vec![Focus::Tool(SEARCH_TOOL)]
                    } else {
                        vec![Focus::Tool(BACK_TOOL), Focus::Tool(SEARCH_TOOL)]
                    };
                    if let Some((_, last)) = filter {
                        row.extend((0..=last).map(Focus::Filter));
                    }
                    if ctx.shows_top_bar_refresh() {
                        row.push(Focus::Tool(REFRESH_TOOL));
                    }
                    row
                } else {
                    toolbar()
                };
                if let Some(last) = authors {
                    chrome.extend((0..=last).map(Focus::Author));
                }
                if guest {
                    chrome.push(Focus::Topics);
                }
                chrome.extend(nav.primary.iter().copied().map(Focus::Rail));
                tab_move(current, key == "tab", n, &chrome)
            }
            (_, "search")
                if active_rail == Primary::History
                    || (active_rail == Primary::Social && !self.shell.phone_navigation)
                    || creator::searchable(&route) =>
            {
                return self.select_tool(FIND_TOOL);
            }
            (_, "search") => return self.search.set(true),
            (Focus::Tool(i), "menu")
                if matches!(Home::ALL.get(i), Some(Home::Recommended | Home::Popular)) =>
            {
                return self.sheet.set(Some(Sheet::Feed));
            }
            (_, "menu") if channels::controls(&route).is_some() => return channels::open(self),
            (Focus::Card(i), "menu") if matches!(route, Browse::History(_)) && n > 0 => {
                return self.ask_remove(i);
            }
            (Focus::Card(i), "menu")
                if self.rows.with(|r| {
                    r.items
                        .get(i)
                        .is_some_and(|c| matches!(c.target, Target::Online(_)))
                }) =>
            {
                return self.options(i);
            }
            (_, "menu") => return self.fetch(Load::Refresh),
            (Focus::Card(i), "down" | "pageDown")
                if ((self.retry.get() == Load::More && self.error.get_untracked().is_some())
                    || self.rows.with(|rows| rows.paused))
                    && i / columns == n.saturating_sub(1) / columns =>
            {
                return self.fetch(Load::More);
            }
            (Focus::Topics, "ok") if guest => return self.search_topics(""),
            (Focus::Topics, "left" | "down") => restore(),
            (Focus::Topics, "up") => Focus::Filter(timeline_tab.unwrap_or_default()),
            (Focus::Card(_), "right") if guest => Focus::Topics,
            (Focus::Author(i), "ok") => return self.following.open(self, i),
            (Focus::Author(i), "left") => Focus::Author(i.saturating_sub(1)),
            (Focus::Author(i), "right") => Focus::Author((i + 1).min(authors.unwrap_or_default())),
            (Focus::Author(_), "up") => timeline_tab.map_or(Focus::Tool(BACK_TOOL), Focus::Filter),
            (Focus::Author(_), "down") => restore(),
            (Focus::Card(0), "up") if authors.is_some() => Focus::Author(0),
            (Focus::Tool(_) | Focus::Filter(_), "down") if authors.is_some() => Focus::Author(0),
            (Focus::Card(i), "ok") => return self.confirm.down(self, i),
            (Focus::Card(i), "toggle") => return self.show(i),
            (Focus::Tool(i), "ok") => return self.select_tool(i),
            (Focus::Popular(i), "ok") => return self.open_grid(Browse::Home(CHARTS[i]), None),
            (Focus::Popular(i), "left") => Focus::Popular(i.saturating_sub(1)),
            (Focus::Popular(i), "right") => Focus::Popular((i + 1).min(CHARTS.len() - 1)),
            (Focus::Popular(_), "up") => Focus::Tool(top),
            (Focus::Popular(_), "down") => filter.map_or_else(restore, |(i, _)| Focus::Filter(i)),
            (Focus::Tool(_), "down") if popular.is_some() => {
                Focus::Popular(popular.unwrap_or_default())
            }
            (Focus::Rail(i), "ok") => return self.select_rail(i),
            (Focus::Rail(_), "left") if geo.bottom => nav.adjacent(ctx, current, false),
            (Focus::Rail(_), "right") if geo.bottom => nav.adjacent(ctx, current, true),
            (Focus::Rail(_), "up") if geo.bottom => restore(),
            (Focus::Rail(Primary::Home), "up") => {
                if is_search_results {
                    if ctx.is_tv() {
                        Focus::Tool(SEARCH_TOOL)
                    } else {
                        Focus::Tool(BACK_TOOL)
                    }
                } else {
                    Focus::Tool(top)
                }
            }
            (Focus::Rail(_), "up") => nav.adjacent(ctx, current, false),
            (Focus::Rail(_), "down") if !geo.bottom => nav.adjacent(ctx, current, true),
            (Focus::Rail(_), "right") => restore(),
            (Focus::Tool(_) | Focus::Filter(_), "left" | "right") if inline => {
                let row = toolbar();
                let Some(at) = row.iter().position(|&entry| entry == current) else {
                    return;
                };
                if key == "left" {
                    if at == 0 { rail_focus } else { row[at - 1] }
                } else {
                    row.get(at + 1).copied().unwrap_or(current)
                }
            }
            (Focus::Tool(_), "down") if inline => restore(),
            (Focus::Filter(_), "up") if inline => current,
            // Single-row Search Results header: Back -> Query Pill -> Categories..Filter -> Refresh
            (Focus::Tool(BACK_TOOL), "left") if is_search_results => rail_focus,
            (Focus::Tool(BACK_TOOL), "right") if is_search_results => Focus::Tool(SEARCH_TOOL),
            (Focus::Tool(SEARCH_TOOL), "left") if is_search_results => {
                if ctx.is_tv() {
                    rail_focus
                } else {
                    Focus::Tool(BACK_TOOL)
                }
            }
            (Focus::Tool(SEARCH_TOOL), "right") if is_search_results => Focus::Filter(0),
            (Focus::Tool(REFRESH_TOOL), "left") if is_search_results => {
                filter.map_or(Focus::Tool(SEARCH_TOOL), |(_, last)| Focus::Filter(last))
            }
            (Focus::Tool(REFRESH_TOOL), "right") if is_search_results => Focus::Tool(REFRESH_TOOL),
            (Focus::Tool(_), "down") if is_search_results => restore(),
            (Focus::Filter(0), "left") if is_search_results => Focus::Tool(SEARCH_TOOL),
            (Focus::Filter(i), "right")
                if is_search_results && Some(i) == filter.map(|(_, last)| last) =>
            {
                if ctx.shows_top_bar_refresh() {
                    Focus::Tool(REFRESH_TOOL)
                } else {
                    Focus::Filter(i)
                }
            }
            (Focus::Filter(_), "up") if is_search_results => current,
            // Standard two-row (toolbar + optional sub-bar) header traversal
            (Focus::Tool(i), "left" | "right") => {
                let at = tools
                    .iter()
                    .position(|choice| *choice == i)
                    .unwrap_or_default();
                if tools.is_empty() || (at == 0 && key == "left") {
                    rail_focus
                } else {
                    Focus::Tool(
                        tools[if key == "left" {
                            at.saturating_sub(1)
                        } else {
                            (at + 1).min(tools.len() - 1)
                        }],
                    )
                }
            }
            (Focus::Tool(_), "down") => {
                filter.map_or_else(restore, |(active, _)| Focus::Filter(active))
            }
            (Focus::Filter(i), "left") => {
                if i == 0 {
                    rail_focus
                } else {
                    Focus::Filter(i - 1)
                }
            }
            (Focus::Filter(i), "right") => Focus::Filter((i + 1).min(filter.map_or(0, |f| f.1))),
            (Focus::Filter(i), "ok") => {
                if active_rail == Primary::History {
                    library::select(self, i);
                } else if let Browse::Search(query) = route {
                    filters::select(self, query, i);
                } else if let Some(tab) = route.tab() {
                    channels::activate(self, tab, i);
                } else if matches!(route, Browse::Creator(_)) {
                    self.creator.activate(self, i);
                } else if matches!(route, Browse::Social(_)) {
                    social::activate(self, i);
                }
                return;
            }
            (Focus::Filter(_), "up") => popular.map_or(Focus::Tool(top), Focus::Popular),
            (Focus::Filter(_), "down") => restore(),
            (Focus::Card(i), "up") if i < columns => filter.map_or_else(
                || popular.map_or(Focus::Tool(top), Focus::Popular),
                |(active, _)| Focus::Filter(active),
            ),
            (Focus::Card(i), "left") if i.is_multiple_of(columns) => rail_focus,
            (Focus::Card(i), "down")
                if geo.bottom
                    && (n == 0
                        || (i / columns == (n - 1) / columns
                            && self.rows.with(|r| r.next.is_none()))) =>
            {
                rail_focus
            }
            (Focus::Card(i), _) if n > 0 => Focus::Card(grid_move(i, n, columns, key)),
            _ => return,
        };
        if matches!(next, Focus::Popular(_)) {
            self.list.scroll_to_offset(px(0.), false);
        }
        if let Focus::Card(i) = current {
            self.anchor.replace(i);
        }
        self.focus.set(next);
        if next != current {
            log::debug!("focus {next:?}");
        }
        if let Focus::Card(index) = next {
            let (first, last) = self.visible.get().unwrap_or((0, 0));
            if index < first + columns && first > 0 || index + columns > last {
                self.list.scroll_to_index(
                    index as u32,
                    Percentage(if index < first + columns { 0.12 } else { 0.82 }),
                    px(0.),
                    false,
                );
            }
            if index + columns * 2 >= n && self.error.get_untracked().is_none() {
                self.fetch(Load::More);
            }
        }
    }

    fn focused(self, target: Focus) -> bool {
        self.shell.keys.get() && self.focus.get() == target
    }

    fn global_search(self) -> View {
        use mobile_client::search::Destination;
        use search::Selection;

        let query = self.route.with_untracked(|route| match route {
            Browse::Search(query) => query.clone(),
            _ => Default::default(),
        });
        search::global(self.shell, query, move |result| match result {
            None => self.search.set(false),
            Some(Selection::Topics(term)) => {
                self.search.set(false);
                self.open_grid(
                    Browse::Social(mobile_client::social::Query::topics(&term)),
                    None,
                );
            }
            Some(Selection::Content(Destination::Open(target))) => {
                self.search.set(false);
                self.open(target);
            }
            Some(Selection::Content(Destination::Results(query))) => {
                self.search.set(false);
                self.go(Browse::Search(query));
            }
        })
    }

    fn find(self) -> View {
        use search::Area;

        let (area, initial) = self.route.with_untracked(|route| match route {
            Browse::Social(q) => (
                Area::Topics,
                match &q.stream {
                    mobile_client::social::Stream::Topics(keyword) => keyword.clone(),
                    _ => String::new(),
                },
            ),
            Browse::Creator(q) => (Area::Creator, q.keyword.clone()),
            _ => (
                Area::Library,
                library::keyword(route).unwrap_or_default().to_owned(),
            ),
        });
        search::within(self.shell, area, initial, move |term| {
            self.sheet.set(None);
            let Some(term) = term else { return };
            match area {
                Area::Topics => self.search_topics(term),
                Area::Creator => self.search_space(term),
                Area::Library => self.go(library::with_keyword(self.route.get_untracked(), term)),
            }
        })
    }

    fn inline_sections(self) -> bool {
        let p = self.shell.policy();
        let rail = if self.geometry.get().bottom {
            0.
        } else {
            p.rail_width()
        };
        if p.content_width() - rail < 660. || self.history.editing.get() {
            return false;
        }
        self.route.with(|r| match r {
            Browse::Social(q) => {
                !self.shell.phone_navigation && matches!(&q.stream, mobile_client::social::Stream::Topics(term) if term.is_empty())
            }
            _ => library::controls(r, self.shell.secure_storage)
                .is_some_and(|(i, _)| r == &library::section(i)),
        })
    }

    fn left_inset(self) -> f32 {
        if self.geometry.get().bottom {
            self.shell.policy().overscan_padding().left
        } else {
            0.
        }
    }

    fn phone_header(self, social: bool) -> View {
        let ctx = self.shell.ui_ctx;
        let live = move || matches!(self.route.get(), Browse::Live(..));
        let private = move || !self.shell.preferences.with(|prefs| prefs.remember());
        view()
            .w_full()
            .flex_none()
            .bg(rgb(tokens::CHROME))
            .border_b_1()
            .border_color(tokens::hairline())
            .pt(move || px(ctx.get().overscan_padding().top))
            .pl(move || px(self.left_inset()))
            .pr(move || px(ctx.get().overscan_padding().right))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .h(px(48.))
                    .child(self.phone_tabs(social))
                    .child(self.phone_search()),
            )
            .child(when(
                move || !social && (live() || private()),
                move || {
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(tokens::space::MD))
                        .px(px(tokens::space::SM))
                        .pb(px(tokens::space::XS))
                        .child(when(live, move || {
                            self.toolbar_pill(
                                Some(FILTER),
                                move || match self.route.get() {
                                    Browse::Live(
                                        mobile_client::live::Browse::Area { .. },
                                        name,
                                    ) => name.chars().take(10).collect::<String>(),
                                    _ => "直播分区".to_owned(),
                                },
                                move || self.focused(Focus::Tool(AREAS_TOOL)),
                                || false,
                                move || {
                                    self.shell.note_touch_input();
                                    self.select_tool(AREAS_TOOL);
                                },
                            )
                            .test_id("areas-open")
                        }))
                        .child(when(private, move || {
                            text(move || self.shell.preferences.with(|p| p.history_mode.label()))
                                .text_color(rgb(tokens::status::WARNING))
                                .text_size(px(13.))
                        }))
                },
            ))
    }

    fn toolbar(self, inline: Memo<bool>) -> View {
        let ctx = self.shell.ui_ctx;
        let home = computed(move || {
            self.route.with(|r| {
                r.tab().is_some() || (self.shell.phone_navigation && matches!(r, Browse::Live(..)))
            })
        });
        let search_route = computed(move || matches!(self.route.get(), Browse::Search(_)));
        let private = computed(move || self.shell.preferences.with(|prefs| !prefs.remember()));
        let show_feed = computed(move || {
            let p = ctx.get();
            self.route.with(|r| self.shows_feed_button(p, r))
        });

        // Edge-to-edge CHROME background bleeding to top/left/right screen edges,
        // with overscan-safe inner padding.
        view()
            .flex_none()
            .w_full()
            .bg(rgb(tokens::CHROME))
            .border_b_1()
            .border_color(tokens::hairline())
            .pt(move || px(ctx.get().overscan_padding().top))
            .pl(move || {
                let p = ctx.get();
                let extra = if p.is_phone() {
                    tokens::space::XS
                } else if p.is_tv() {
                    tokens::space::MD
                } else {
                    tokens::space::SM
                };
                px(self.left_inset() + extra)
            })
            .pr(move || {
                let p = ctx.get();
                let extra = if p.is_phone() {
                    tokens::space::XS
                } else if p.is_tv() {
                    tokens::space::MD
                } else {
                    tokens::space::SM
                };
                px(p.overscan_padding().right + extra)
            })
            .child(
                view()
                    .flex_row()
                    .w_full()
                    .h(move || px(ctx.get().top_bar_height()))
                    .items_center()
                    .gap(move || {
                        px(if ctx.get().is_phone() {
                            tokens::space::XS
                        } else {
                            tokens::space::SM
                        })
                    })
                    .child(when(search_route, move || {
                        filters::search_toolbar(self, self.search_tabs)
                    }))
                    .child(when(
                        move || !search_route.get(),
                        move || {
                            view()
                                .flex_row()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap(move || {
                                    px(if ctx.get().is_phone() {
                                        tokens::space::XS
                                    } else {
                                        tokens::space::SM
                                    })
                                })
                                .child(when(
                                    move || !home.get() || private.get(),
                                    move || {
                                        when(home, move || {
                                            view().flex_none().pr(px(tokens::space::XS)).child(
                                                text(move || {
                                                    self.shell
                                                        .preferences
                                                        .with(|p| p.history_mode.label())
                                                })
                                                .text_size(move || {
                                                    px(TypeScale::for_distance(ctx.get().distance)
                                                        .section)
                                                })
                                                .text_color(rgb(tokens::status::WARNING))
                                                .font_weight(FontWeight::BOLD)
                                                .number_of_lines(1),
                                            )
                                        })
                                        .otherwise(
                                            move || {
                                                self.toolbar_button(
                                                    BACK,
                                                    "返回",
                                                    move || self.focused(Focus::Tool(BACK_TOOL)),
                                                    || false,
                                                    move || {
                                                        self.shell.note_touch_input();
                                                        self.back();
                                                    },
                                                )
                                            },
                                        )
                                    },
                                ))
                                .child(
                                    when(home, move || self.tab_strip(self.home_tabs)).otherwise(
                                        move || {
                                            when(inline, move || {
                                                view().flex_1().min_w_0().child(
                                                    when(
                                                        move || {
                                                            matches!(
                                                                self.route.get(),
                                                                Browse::Social(_)
                                                            )
                                                        },
                                                        move || {
                                                            view()
                                                                .test_id("social-heading")
                                                                .child(self.social.view(self, true))
                                                        },
                                                    )
                                                    .otherwise(move || {
                                                        view()
                                                            .test_id("history-heading")
                                                            .child(library::bar(self, true))
                                                    }),
                                                )
                                            })
                                            .otherwise(move || {
                                                dynamic(move || {
                                                    let (heading, id) = match self.route.get() {
                                                        Browse::Mine
                                                        | Browse::Home(_)
                                                        | Browse::Channel(_)
                                                        | Browse::Search(_) => return None,
                                                        Browse::Creator(query) => {
                                                            (query.title(), "creator-heading")
                                                        }
                                                        Browse::Social(q) => (
                                                            if self.shell.phone_navigation && matches!(&q.stream, mobile_client::social::Stream::Topics(term) if term.is_empty()) {
                                                                "话题广场".to_owned()
                                                            } else {self.social.title(&q)},
                                                            "social-heading",
                                                        ),
                                                        Browse::Live(_, name) => (
                                                            format!("直播  ·  {name}"),
                                                            "live-heading",
                                                        ),
                                                        Browse::History(_)
                                                            if self.history.editing.get() =>
                                                        {
                                                            (
                                                                "选择记录移除".into(),
                                                                "history-heading",
                                                            )
                                                        }
                                                        route @ (Browse::Library(..)
                                                        | Browse::Saved(_)
                                                        | Browse::History(_)) => (
                                                            library::heading(&route),
                                                            "history-heading",
                                                        ),
                                                    };
                                                    Some(
                                                        text(heading)
                                                            .test_id(id)
                                                            .flex_1()
                                                            .min_w_0()
                                                            .text_size(move || {
                                                                px(TypeScale::for_distance(
                                                                    ctx.get().distance,
                                                                )
                                                                .section)
                                                            })
                                                            .text_color(rgb(tokens::INK))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .number_of_lines(1),
                                                    )
                                                })
                                            })
                                        },
                                    ),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .flex_none()
                                        .items_center()
                                        .gap(px(tokens::space::XS))
                                        .child(when(show_feed, move || {
                                            let active = move || {
                                                self.shell
                                                    .preferences
                                                    .with(|p| p.feed.filters.active())
                                            };
                                            self.toolbar_pill(
                                                Some(FILTER),
                                                "过滤",
                                                move || self.focused(Focus::Tool(FEED_TOOL)),
                                                active,
                                                move || {
                                                    self.shell.note_touch_input();
                                                    self.select_tool(FEED_TOOL);
                                                },
                                            )
                                            .test_id("feed-filter-open")
                                        }))
                                        .child(when(
                                            move || {
                                                matches!(self.route.get(), Browse::History(_))
                                                    && !self.history.editing.get()
                                            },
                                            move || {
                                                self.toolbar_button(
                                                    SEARCH,
                                                    "搜索本机历史",
                                                    move || self.focused(Focus::Tool(FIND_TOOL)),
                                                    || false,
                                                    move || {
                                                        self.shell.note_touch_input();
                                                        self.select_tool(FIND_TOOL);
                                                    },
                                                )
                                                .test_id("history-find")
                                            },
                                        ))
                                        .child({
                                            let focused =
                                                move || self.focused(Focus::Tool(SEARCH_TOOL));
                                            let activate = move || {
                                                self.shell.note_touch_input();
                                                self.select_tool(SEARCH_TOOL);
                                            };
                                            when(
                                                move || {
                                                    matches!(self.route.get(), Browse::History(_))
                                                },
                                                move || {
                                                    when(self.history.editing, move || {
                                                        self.toolbar_button(
                                                            DONE,
                                                            "完成",
                                                            focused,
                                                            || true,
                                                            activate,
                                                        )
                                                        .test_id("history-done")
                                                    })
                                                    .otherwise(move || {
                                                        self.toolbar_button(
                                                            EDIT,
                                                            "管理历史",
                                                            focused,
                                                            || false,
                                                            activate,
                                                        )
                                                        .test_id("history-edit")
                                                    })
                                                },
                                            )
                                            .otherwise(
                                                move || {
                                                    when(
                                                        move || {
                                                            !self.shell.phone_navigation
                                                                && matches!(
                                                                    self.route.get(),
                                                                    Browse::Live(..)
                                                                )
                                                        },
                                                        move || {
                                                            self.toolbar_button(
                                                                FILTER,
                                                                "直播分区",
                                                                focused,
                                                                || false,
                                                                activate,
                                                            )
                                                            .test_id("areas-open")
                                                        },
                                                    )
                                                    .otherwise(move || {
                                                        when(
                                                            move || {
                                                                home.get()
                                                                    && ctx
                                                                        .get()
                                                                        .uses_top_search_pill()
                                                            },
                                                            move || {
                                                                self.search_pill(focused, activate)
                                                            },
                                                        )
                                                        .otherwise(move || {
                                                            self.toolbar_button(
                                                                SEARCH,
                                                                "搜索",
                                                                focused,
                                                                || false,
                                                                activate,
                                                            )
                                                            .label(move || {
                                                                if matches!(
                                                                    self.route.get(),
                                                                    Browse::Social(_)
                                                                ) {
                                                                    if self.shell.phone_navigation { "搜索" } else { "搜索话题" }
                                                                } else if self
                                                                    .route
                                                                    .with(creator::searchable)
                                                                {
                                                                    "在此栏目搜索"
                                                                } else {
                                                                    "搜索"
                                                                }
                                                            })
                                                            .test_id("search-open")
                                                        })
                                                    })
                                                },
                                            )
                                        })
                                        .child(when(
                                            move || {
                                                self.history.editing.get()
                                                    || ctx.get().shows_top_bar_refresh()
                                            },
                                            move || {
                                                when(self.history.editing, move || {
                                                    self.toolbar_button(
                                                        ERASE,
                                                        "清空本机历史",
                                                        move || {
                                                            self.focused(Focus::Tool(REFRESH_TOOL))
                                                        },
                                                        || false,
                                                        move || {
                                                            self.shell.note_touch_input();
                                                            self.select_tool(REFRESH_TOOL);
                                                        },
                                                    )
                                                    .test_id("history-clear")
                                                })
                                                .otherwise(move || {
                                                    self.toolbar_button(
                                                        REFRESH,
                                                        "刷新",
                                                        move || {
                                                            self.focused(Focus::Tool(REFRESH_TOOL))
                                                        },
                                                        || false,
                                                        move || {
                                                            self.shell.note_touch_input();
                                                            self.fetch(Load::Refresh);
                                                        },
                                                    )
                                                    .test_id("refresh")
                                                })
                                            },
                                        )),
                                )
                        },
                    )),
            )
    }

    fn grid(self, directory: bool, posts: bool) -> View {
        let geo = self.geometry;
        let items = list(
            move || self.count.get(),
            move |at| {
                if posts {
                    self.social_card(at)
                } else {
                    self.card(at, directory)
                }
            },
        )
        .element_ref(&self.list)
        .test_id("videos")
        .flex_1()
        .columns(move || geo.get().columns as u32)
        .estimated_item_size(move || px(geo.get().estimated))
        .content_padding_x(move || px(geo.get().margin))
        .content_padding_y(move || {
            px(if posts {
                0.
            } else if geo.get().compact {
                10.
            } else {
                18.
            })
        })
        .column_gap(move || px(geo.get().spacing))
        .row_gap(move || px(geo.get().spacing))
        .key_at(move |i| self.rows.with(|r| r.items.get(i).map(|c| c.target.key())))
        .on_viewable_items_change(move |v: &ViewableItems| {
            // List visibility follows layout. A successful response by
            // itself does not mean the first card can be selected yet.
            let previous = self.visible.replace(v.viewable);
            if previous.is_none()
                && v.viewable.is_some()
                && let Some(source) = self.shell.initial_page.replace(None)
                && self.route.with_untracked(|r| matches!(r, Browse::Home(_)))
            {
                host_post("lab.homeVisible", Value::String(source.into()));
            }
        })
        .event_throttle(100.)
        .on_scroll(move |e: &ScrollEvent| self.scrolled(e.offset.y.0))
        .on_scroll_end(move |offset: &Point<Points>| self.scrolled(offset.y.0))
        .on_scroll_drag_start(move |_: &Point<Points>| {
            self.restore.cancel();
            self.shell.note_touch_input();
        })
        .refreshing(self.refreshing)
        .on_refresh(move || self.fetch(Load::Refresh))
        .load_more_threshold(0.75)
        .on_load_more(move || {
            if self.error.get_untracked().is_none()
                && !self.rows.with(|r| r.paused)
                && self.detail.current.get_untracked().is_none()
                && self.sheet.get_untracked().is_none()
            {
                self.fetch(Load::More);
            }
        })
        .header(when(
            move || {
                self.shell.phone_navigation
                    && self.route.get() == Browse::Home(Home::Popular)
                    && self.count.get() > 0
            },
            move || self.popular_entries(),
        ))
        .footer(dynamic(move || {
            if self.count.get() == 0 {
                return None;
            }
            let error = self.error.get().filter(|_| self.retry.get() == Load::More);
            let loading = self.loading.get() && self.retry.get() == Load::More;
            let paused = self.rows.with(|r| r.paused) && !loading;
            (loading || error.is_some() || paused).then(move || {
                view()
                    .h(px(54.))
                    .items_center()
                    .justify_center()
                    .on_press(move || {
                        if !self.loading.get_untracked() {
                            self.fetch(Load::More);
                        }
                    })
                    .child(label(
                        error.map_or_else(
                            || {
                                if paused {
                                    "继续查找匹配内容".into()
                                } else {
                                    "正在加载…".into()
                                }
                            },
                            |e| format!("{e} · 重试"),
                        ),
                        14.,
                        tokens::MUTED,
                    ))
            })
        }));
        view().flex_1().child(items).child(when(
            move || self.count.get() == 0,
            move || {
                view()
                    .absolute()
                    .inset_0()
                    .bg(rgb(tokens::BG))
                    .child(when(
                        move || {
                            self.shell.phone_navigation
                                && self.route.get() == Browse::Home(Home::Popular)
                        },
                        move || {
                            view()
                                .px(move || px(geo.get().margin))
                                .pt(px(10.))
                                .child(self.popular_entries())
                        },
                    ))
                    .child(dynamic(move || {
                        if self.loading.get() {
                            return waiting("正在加载…").into_element();
                        }
                        if self.locked.get() && self.shell.secure_storage {
                            if posts && self.route.with(social::timeline) {
                                return following::guest(self).into_element();
                            }
                            let message = self.route.with(|route| match route {
                                Browse::Library(
                                    mobile_client::library::Query::History { .. },
                                    _,
                                ) => "请选择用于「观看记录」的账号",
                                _ => "请登录并选择主账号",
                            });
                            return notice(
                                message.into(),
                                Some(("账号管理", move || self.empty_action())),
                            )
                            .test_id("library-sign-in")
                            .into_element();
                        }
                        if self.rows.with(|rows| rows.paused) && self.error.get().is_none() {
                            let social = self.route.with(|r| matches!(r, Browse::Social(_)));
                            return notice(
                                if social {
                                    "暂无匹配的动态"
                                } else {
                                    "本页没有符合条件的内容"
                                }
                                .into(),
                                Some(("继续查找", move || self.empty_action())),
                            )
                            .test_id(if social {
                                "social-continue"
                            } else {
                                "feed-continue"
                            })
                            .into_element();
                        }
                        let message = self.error.get().unwrap_or_else(|| {
                            self.route.with(|r| match r {
                                _ if library::keyword(r).is_some_and(|s| !s.is_empty()) => {
                                    "没有符合条件的条目".into()
                                }
                                Browse::History(_) => "还没有观看记录".into(),
                                Browse::Saved(_) => {
                                    "在视频卡片的更多菜单或详情页加入本机片单".into()
                                }
                                Browse::Library(..) => "这个列表暂无可播放的内容".into(),
                                Browse::Live(..) => "这个分区暂时没有直播".into(),
                                Browse::Search(_) => "没有找到相关内容".into(),
                                Browse::Social(_)
                                    if posts
                                        && self.route.with(social::timeline)
                                        && self.following.empty() =>
                                {
                                    "还没有关注的 UP 主".into()
                                }
                                Browse::Social(q) if q.stream.directory() => {
                                    "没有找到相关条目".into()
                                }
                                Browse::Social(_) => "暂无可查看的动态".into(),
                                Browse::Creator(q) if !q.keyword.is_empty() => {
                                    "此栏目没有匹配结果".into()
                                }
                                Browse::Creator(q) => {
                                    format!("{}中暂无可查看的内容", q.at.shelf.label())
                                }
                                Browse::Home(_) | Browse::Channel(_)
                                    if self.shell.preferences.with(|p| p.feed.filters.active())
                                        && !matches!(r.tab(), Some(Home::Anime | Home::Film)) =>
                                {
                                    "没有符合条件的内容，可在设置中调整过滤规则".into()
                                }
                                _ => "暂无内容".into(),
                            })
                        });
                        let caption = if self.error.get().is_some() {
                            "重试"
                        } else {
                            self.route.with(|r| match r {
                                _ if library::keyword(r).is_some_and(|s| !s.is_empty()) => {
                                    "查看全部"
                                }
                                Browse::Creator(q) if !q.keyword.is_empty() => "查看全部",
                                r if social::filtered(r) => "查看全部话题",
                                Browse::History(_) | Browse::Saved(_) => "回到首页",
                                r if posts && social::timeline(r) && self.following.empty() => {
                                    "搜索 UP 主"
                                }
                                _ => "重新加载",
                            })
                        };
                        notice(message, Some((caption, move || self.empty_action())))
                            .test_id("grid-empty")
                            .into_element()
                    }))
            },
        ))
    }
}

fn tab_move(current: Focus, forward: bool, count: usize, chrome: &[Focus]) -> Focus {
    let end = chrome.len() + count.max(1);
    let index = match current {
        Focus::Card(i) => chrome.len() + i.min(count.saturating_sub(1)),
        _ => chrome.iter().position(|e| *e == current).unwrap_or(0),
    };
    let next = (index + if forward { 1 } else { end - 1 }) % end;
    chrome
        .get(next)
        .copied()
        .unwrap_or_else(|| Focus::Card(next - chrome.len()))
}

fn grid_move(index: usize, count: usize, columns: usize, key: &str) -> usize {
    let last = count.saturating_sub(1);
    match key {
        "down" if index / columns < last / columns => (index + columns).min(last),
        "up" => index.saturating_sub(columns),
        "left" => index.saturating_sub(1),
        "right" if !(index + 1).is_multiple_of(columns) => (index + 1).min(last),
        "pageUp" => index.saturating_sub(columns * 3),
        "pageDown" => (index + columns * 3).min(last),
        _ => index.min(last),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::{DeviceKind, Inset};
    use ui_model::navigation::NavigationLayout;

    fn test_ctx(width: f32, height: f32, tv: bool) -> UiContext {
        let device = if tv {
            DeviceKind::AndroidTv
        } else {
            DeviceKind::Handheld
        };
        UiContext::from_metrics(
            device,
            device.default_input(),
            Size {
                width: px(width),
                height: px(height),
            },
            Inset::ZERO,
            None,
        )
    }

    #[allow(clippy::unwrap_used)]
    pub(super) fn sample_page(id: u64) -> catalog::Page {
        use app_core::links::{VideoId, VideoLink};
        use std::num::{NonZeroU32, NonZeroU64};
        let card = Card {
            target: Target::Online(VideoLink {
                id: VideoId::Av(NonZeroU64::new(id).unwrap()),
                part: None,
                start: None,
            }),
            title: String::new(),
            owner: String::new(),
            cover: None,
            views: None,
            duration: None,
            progress: None,
            document: None,
            post: None,
            owner_id: None,
            danmaku: None,
            history_key: None,
            badge: None,
        };
        catalog::Page {
            items: vec![card],
            next: Some(Cursor::Page(NonZeroU32::new(2).unwrap())),
        }
    }

    #[test]
    fn density_adapts_to_the_available_content_width() {
        let columns = |width, height, tv| {
            let c = test_ctx(width, height, tv);
            CardDensity::ALL
                .map(|d| Geometry::from_policy(c, false, NavigationLayout::Sidebar, 7, d).columns)
        };
        assert_eq!(columns(412., 915., false), [3, 2, 1]);
        assert_eq!(columns(1280., 800., false), [5, 4, 3]);
        assert_eq!(columns(960., 540., true), [4, 3, 2]);
        assert_eq!(columns(1920., 1080., true), [6, 5, 4]);
        for width in (300..=2200).step_by(11) {
            for tv in [false, true] {
                for portrait in [false, true] {
                    let c = test_ctx(width as f32, 800., tv);
                    let [dense, normal, wide] = CardDensity::ALL.map(|d| {
                        Geometry::from_policy(c, portrait, NavigationLayout::Sidebar, 7, d)
                    });
                    assert!(dense.columns >= normal.columns && normal.columns >= wide.columns);
                    assert!(
                        dense.width > 0.
                            && dense.width <= normal.width
                            && normal.width <= wide.width
                    );
                    assert!(dense.estimated.is_finite());
                }
            }
        }
    }

    #[test]
    fn refreshed_recommendations_are_unique_and_empty_filtered_pages_need_a_user_step() {
        let mut rows = Rows::default();
        for id in 1..=450 {
            rows.append(sample_page(id));
        }
        let mut page = sample_page(100);
        page.items.extend(sample_page(999).items);
        rows.prepend_recommendations(page);
        assert_eq!(rows.items.len(), 384);
        assert_eq!(rows.keys.len(), rows.items.len());
        assert_eq!(rows.items[0].target.key(), "av100/1");
        assert_eq!(rows.items[1].target.key(), "av999/1");
        assert_eq!(rows.items[2].target.key(), "av1/1");
        let page = catalog::Page {
            items: vec![],
            next: Some(Cursor::Recommendation(13)),
        };
        rows.append(page.clone());
        assert!(rows.paused && rows.next.is_some());
        rows.append(page);
        assert!(!rows.paused && rows.next.is_none());
    }

    #[test]
    fn filtered_social_pages_require_a_user_step_and_cannot_spin_on_the_same_cursor() {
        let next = serde_json::from_value::<Cursor>(serde_json::json!({
            "Social":{"reader":null, "stream":{"Timeline":"Pictures"}, "effective_sort":null, "page":3, "offset":"test"}
        })).expect("test continuation");
        let mut rows = Rows::default();
        let page = catalog::Page {
            items: Vec::new(),
            next: Some(next.clone()),
        };
        rows.append(page.clone());
        assert!(rows.paused);
        assert_eq!(rows.next, Some(next));
        rows.append(page);
        assert!(!rows.paused);
        assert!(rows.next.is_none());
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn duplicate_continuation_stops_and_restoring_a_tab_keeps_its_page() {
        let mut tabs = Tabs::default();
        let mut rows = Rows::default();
        rows.append(sample_page(7));
        rows.append(sample_page(8));
        assert_eq!(rows.items.len(), 2);
        assert!(rows.next.is_some());
        tabs.stash(SavedTab {
            identity: None,
            route: Browse::Home(Home::Popular),
            rows,
            geometry: Geometry::from_policy(
                test_ctx(1080., 608., true),
                false,
                NavigationLayout::Sidebar,
                7,
                CardDensity::Standard,
            ),
            anchor: 1,
            first: 0,
            offset: 75.,
        });
        assert!(tabs.take(&Browse::Home(Home::Film)).is_none());
        let mut saved = tabs.take(&Browse::Home(Home::Popular)).unwrap();
        assert_eq!(saved.rows.items[saved.anchor].target.key(), "av8/1");
        assert_eq!(saved.offset, 75.);
        saved.rows.append(sample_page(8));
        assert_eq!(saved.rows.items.len(), 2);
        assert_eq!(saved.rows.next, None);
    }

    #[test]
    fn switching_tabs_remembers_the_active_channel_without_overwriting_its_parent() {
        let mut tabs = Tabs::default();
        let parent = Browse::Home(Home::Ranking);
        let channel = Browse::Channel(Channel::Rank(app_core::feed::RankCategory::Tech));
        for (route, id) in [(parent.clone(), 1), (channel.clone(), 2)] {
            let mut rows = Rows::default();
            rows.append(sample_page(id));
            tabs.stash(SavedTab {
                identity: None,
                route,
                rows,
                geometry: Geometry::from_policy(
                    test_ctx(960., 540., true),
                    false,
                    NavigationLayout::Sidebar,
                    7,
                    CardDensity::Standard,
                ),
                anchor: 0,
                first: 0,
                offset: 0.,
            });
        }
        assert!(tabs.take(&Browse::Home(Home::Weekly)).is_none());
        assert_eq!(tabs.active, Tab::Feed(Home::Weekly));
        assert!(tabs.last(Tab::Feed(Home::Ranking)) == channel);
        let saved = tabs.take(&channel).expect("channel grid");
        assert_eq!(saved.rows.items[0].target.key(), "av2/1");
        assert_eq!(tabs.active, Tab::Feed(Home::Ranking));
        assert!(tabs.last(Tab::Feed(Home::Ranking)) == parent);
        let original = tabs.take(&parent).expect("parent grid");
        assert_eq!(original.rows.items[0].target.key(), "av1/1");
    }

    #[test]
    fn tab_uses_the_same_card_identity_as_enter_across_rows_and_disabled_rails() {
        use Focus::*;
        let chrome = [
            Tool(1),
            Filter(0),
            Rail(Primary::Home),
            Rail(Primary::History),
        ];
        assert_eq!(tab_move(Card(0), true, 4, &chrome), Card(1));
        assert_eq!(tab_move(Card(0), false, 4, &chrome), Rail(Primary::History));
        assert_eq!(
            tab_move(Rail(Primary::Home), true, 4, &chrome),
            Rail(Primary::History)
        );
        assert_eq!(tab_move(Card(3), true, 4, &chrome), Tool(1));
        assert_eq!(tab_move(Tool(1), false, 4, &chrome), Card(3));
    }

    #[test]
    fn dpad_keeps_columns_and_reaches_a_short_last_row() {
        assert_eq!(grid_move(3, 10, 4, "right"), 3);
        assert_eq!(grid_move(7, 10, 4, "down"), 9);
        assert_eq!(grid_move(8, 10, 4, "down"), 8);
        assert_eq!(grid_move(9, 10, 4, "up"), 5);
        assert_eq!(grid_move(7, 1000, 4, "pageDown"), 19);
    }
}
