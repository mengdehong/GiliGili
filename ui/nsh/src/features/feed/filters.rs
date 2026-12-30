use super::*;
use crate::tokens::TypeScale;
use crate::{
    kit::tabs::{ScrollableTabs, TabItem},
    picker::{Choice, Picker},
    tokens,
};
use app_core::search::{
    ArticleRegion, Category, ContentSort, UserKind, UserSort, VideoDuration, VideoRegion,
};
use nsh_client::search::Query;

type ResultTab = ui_nsh_widgets::search::ResultTab<Category>;
pub(super) const CATEGORIES: [ResultTab; 7] = ResultTab::items(Category::ALL);

fn categories(tv: bool) -> &'static [ResultTab] {
    if tv {
        &CATEGORIES[..6]
    } else {
        &CATEGORIES[..]
    }
}

pub(super) fn tab(q: &Query) -> ResultTab {
    ResultTab::selected(q.category, Category::All, q.filters.order.is_some())
}

pub(super) fn index(query: &Query) -> usize {
    CATEGORIES
        .iter()
        .position(|item| *item == tab(query))
        .unwrap_or_default()
}

pub(super) fn slide(old: &Query, new: &Query) -> f32 {
    if old.term == new.term {
        crate::kit::transition::ordered(&index(old), &index(new))
    } else {
        0.
    }
}

fn configurable(category: Category) -> bool {
    matches!(category, Category::All | Category::User | Category::Article)
}

fn quick(ctx: UiContext) -> bool {
    ctx.family() == UiFamily::LargeScreen
}

fn can_reset(ctx: UiContext, query: &Query) -> bool {
    ctx.is_tablet() && configurable(query.category) && query.filtered()
}

pub(super) fn last(ctx: UiContext, query: &Query) -> usize {
    categories(ctx.is_tv()).len() - 1
        + if quick(ctx) {
            Group::direct(query.category).len() + usize::from(can_reset(ctx, query))
        } else {
            usize::from(configurable(query.category))
        }
}

pub(super) fn select(b: Browser, query: Query, index: usize) {
    let available = categories(b.shell.tv);
    if let Some(&target) = available.get(index) {
        if target == tab(&query) {
            return;
        }
        if b.shell.family == UiFamily::LargeScreen
            && let Some(route) = b.previous.with(|pages| {
                pages
                    .iter()
                    .map_while(|p| match &p.grid.route {
                        Browse::Search(q) if q.term == query.term => Some(q),
                        _ => None,
                    })
                    .find(|q| tab(q) == target)
                    .cloned()
                    .map(Browse::Search)
            })
        {
            return b.go(route);
        }
        let category = match target {
            ResultTab::Video => {
                let mut videos = query.category(Category::All);
                videos.filters.order = Some(ContentSort::Views);
                return b.go(Browse::Search(videos));
            }
            ResultTab::Category(Category::All) if query.category == Category::All => {
                let mut all = query;
                all.reset_filters();
                return b.go(Browse::Search(all));
            }
            ResultTab::Category(category) => category,
        };
        b.go(Browse::Search(query.category(category)));
    } else if configurable(query.category) {
        let ctx = b.shell.policy_untracked();
        let group = index - available.len();
        let count = Group::direct(query.category).len();
        if !quick(ctx) {
            b.sheet.set(Some(Sheet::Filters(None)));
        } else if group < count {
            b.sheet.set(Some(Sheet::Filters(Some(group))));
        } else if group == count && can_reset(ctx, &query) {
            let mut reset = query;
            reset.reset_filters();
            let active = self::index(&reset);
            b.go(Browse::Search(reset));
            b.focus.set(Focus::Filter(active));
        }
    }
}

pub(super) fn search_toolbar(b: Browser, tabs_ctl: ScrollableTabs) -> View {
    let ctx = b.shell.ui_ctx;
    let category = move || {
        b.route.with(|r| match r {
            Browse::Search(q) => q.category,
            _ => Category::All,
        })
    };
    let term = move || {
        b.route.with(|r| match r {
            Browse::Search(q) => q.term.clone(),
            _ => String::new(),
        })
    };
    let press_filter = move |i: usize| {
        b.shell.note_touch_input();
        if let Browse::Search(query) = b.route.get_untracked() {
            select(b, query, i);
        }
    };

    let query_pill = move || {
        crate::kit::search::query_button(
            ctx,
            term,
            move || b.focused(Focus::Tool(SEARCH_TOOL)),
            move || {
                b.shell.note_touch_input();
                b.select_tool(SEARCH_TOOL);
            },
        )
    };
    if b.shell.family == UiFamily::LargeScreen {
        return large_toolbar(b);
    }
    let tab_items = move || {
        CATEGORIES
            .into_iter()
            .enumerate()
            .map(|(i, tab)| TabItem::new(tab.label(Category::label)).with_test_id(ResultTab::id(i)))
            .collect()
    };
    let selected_tab = move || {
        b.route.with(|r| match r {
            Browse::Search(q) => index(q),
            _ => 0,
        })
    };
    let focused_tab = move || match b.focus.get() {
        Focus::Filter(i) if b.shell.keys.get() && i < CATEGORIES.len() => Some(i),
        _ => None,
    };

    let tools = view()
        .flex_row()
        .items_center()
        .gap(px(tokens::space::XS))
        .h(move || px(ctx.get().top_bar_height()))
        .child(crate::kit::navigation::toolbar_button(
            b.shell.ui_ctx,
            BACK,
            "返回",
            move || b.focused(Focus::Tool(BACK_TOOL)),
            || false,
            move || {
                b.shell.note_touch_input();
                b.back();
            },
        ))
        .child(query_pill())
        .child(when(
            move || configurable(category()),
            move || {
                crate::kit::navigation::toolbar_button(
                    b.shell.ui_ctx,
                    FILTER,
                    "筛选搜索结果",
                    move || b.focused(Focus::Filter(CATEGORIES.len())),
                    move || {
                        b.route
                            .with(|r| matches!(r, Browse::Search(q) if q.filtered()))
                    },
                    move || press_filter(CATEGORIES.len()),
                )
                .test_id("search-filters")
            },
        ));
    view()
        .test_id("search-categories")
        .w_full()
        .child(tools)
        .child(
            view().flex_row().items_center().h(px(42.)).child(
                when(
                    move || ctx.get().safe_width() < 300.,
                    move || tabs_ctl.view(ctx, tab_items, selected_tab, focused_tab, press_filter),
                )
                .otherwise(move || {
                    view().flex_row().flex_1().h_full().children(
                        CATEGORIES.into_iter().enumerate().map(move |(i, tab)| {
                            crate::kit::tabs::fixed_tab(
                                b.shell,
                                tab.label(Category::label),
                                move || selected_tab() == i,
                                move || focused_tab() == Some(i),
                                move || press_filter(i),
                            )
                            .test_id(&ResultTab::id(i))
                        }),
                    )
                }),
            ),
        )
}

fn large_toolbar(b: Browser) -> View {
    use crate::kit::navigation::SectionBar;
    let ctx = b.shell.ui_ctx;
    let bar = SectionBar::new(b.shell);
    let compact = computed(move || ctx.get().content_width() < 1050.);
    let press_tab = b.grid_tab_press(
        move || {
            b.route.with_untracked(|r| match r {
                Browse::Search(q) => index(q),
                _ => usize::MAX,
            })
        },
        move |i| {
            if let Browse::Search(q) = b.route.get_untracked() {
                select(b, q, i);
            }
        },
    );
    view()
        .flex_none()
        .min_w_0()
        .test_id("search-categories")
        .child(dynamic(move || {
            let Browse::Search(query) = b.route.get() else {
                return view();
            };
            let press = move |i| {
                b.shell.note_touch_input();
                if let Browse::Search(q) = b.route.get_untracked() {
                    select(b, q, i);
                }
            };
            let reset = can_reset(ctx.get_untracked(), &query);
            let compact = compact.get();
            let tight = compact && reset;
            let mut actions = None;
            let mut line = bar.line();
            for (i, category) in categories(b.shell.tv).iter().copied().enumerate() {
                line = line.child(ui_nsh_widgets::browse::tab(
                    ctx,
                    &ResultTab::id(i),
                    category.label(Category::label),
                    tab(&query) == category,
                    move || b.focused(Focus::Filter(i)),
                    move || press_tab(i),
                ));
            }
            let groups = Group::direct(query.category);
            if !groups.is_empty() {
                line = line.child(bar.divider());
            }
            for (i, group) in groups.iter().copied().enumerate() {
                let selected = group.selected(&query);
                let label = match (group, selected) {
                    (Group::Duration, Value::Duration(None)) if compact => "时长",
                    (Group::Published, Value::Days(None)) if compact => "日期",
                    (Group::Region, Value::Region(None))
                    | (Group::ArticleRegion, Value::Articles(None))
                        if compact =>
                    {
                        "分区"
                    }
                    (Group::Duration, Value::Duration(Some(VideoDuration::UnderTenMinutes))) => {
                        "10 分内"
                    }
                    (Group::Duration, Value::Duration(Some(VideoDuration::TenToThirtyMinutes))) => {
                        "10–30 分"
                    }
                    (
                        Group::Duration,
                        Value::Duration(Some(VideoDuration::ThirtyToSixtyMinutes)),
                    ) => "30–60 分",
                    (Group::Duration, Value::Duration(Some(VideoDuration::OverSixtyMinutes))) => {
                        "60 分以上"
                    }
                    (Group::Duration, Value::Duration(None)) => "全部时长",
                    (Group::Published, Value::Days(None)) => "全部日期",
                    (Group::Region, Value::Region(None))
                    | (Group::ArticleRegion, Value::Articles(None)) => "全部分区",
                    (Group::UserKind, Value::Kind(None)) => "全部类型",
                    (
                        Group::Order | Group::ArticleOrder | Group::UserOrder,
                        Value::Order(None) | Value::Users(None),
                    ) if tight => "排序",
                    (
                        Group::Order | Group::ArticleOrder | Group::UserOrder,
                        Value::Order(None) | Value::Users(None),
                    ) => "默认排序",
                    _ => group.current_label(&query),
                };
                let idx = categories(b.shell.tv).len() + i;
                let focused = move || b.focused(Focus::Filter(idx));
                let anchor = b.filter_anchors[i];
                effect(move || {
                    if focused() {
                        anchor.reveal(
                            RevealOptions::default()
                                .horizontal(ScrollAlignment::Nearest)
                                .vertical(ScrollAlignment::Nearest)
                                .animated(false),
                        );
                    }
                });
                let sort = i + 1 == groups.len();
                if sort && !reset {
                    line = line.child(view().flex_1());
                }
                let chosen = !selected.is_default();
                let control = ui_nsh_widgets::browse::Filter::new(label, chosen, sort)
                    .view(ctx, focused, move || press(idx))
                    .element_ref(&anchor)
                    .test_id(&format!("search-filter-{i}"))
                    .px(px(if compact { 3. } else { 6. }))
                    .when(tight, |v| v.px(|| px(tokens::space::XS)).gap(px(0.)));
                if sort && reset {
                    let idx = idx + 1;
                    let button = crate::kit::pill_button(
                        ctx,
                        None,
                        "重置",
                        move || b.focused(Focus::Filter(idx)),
                        || false,
                        move || press(idx),
                    )
                    .h(move || px(tokens::ControlScale::for_distance(ctx.get().distance).button))
                    .when(compact, |v| v.px(px(tokens::space::SM)))
                    .test_id("search-reset");
                    actions = Some(
                        view()
                            .flex_row()
                            .items_center()
                            .when(tight, |v| v.pl(px(tokens::space::XS)))
                            .child(control)
                            .child(button),
                    );
                } else {
                    line = line.child(control);
                }
            }
            bar.with_actions(
                move || b.geometry.get().margin + TileMetrics::INSET,
                line,
                actions,
            )
        }))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Order,
    Duration,
    Region,
    Published,
    UserKind,
    UserOrder,
    ArticleOrder,
    ArticleRegion,
}

impl Group {
    fn label(self) -> &'static str {
        match self {
            Self::Order | Self::ArticleOrder | Self::UserOrder => "排序",
            Self::Duration => "视频时长",
            Self::Region | Self::ArticleRegion => "内容分区",
            Self::Published => "发布时间",
            Self::UserKind => "用户类型",
        }
    }

    fn all(category: Category) -> &'static [Self] {
        match category {
            Category::All => &[Self::Order, Self::Duration, Self::Region, Self::Published],
            Category::User => &[Self::UserOrder, Self::UserKind],
            Category::Article => &[Self::ArticleOrder, Self::ArticleRegion],
            _ => &[],
        }
    }

    fn direct(category: Category) -> &'static [Self] {
        match category {
            Category::All => &[Self::Duration, Self::Region, Self::Published, Self::Order],
            Category::User => &[Self::UserKind, Self::UserOrder],
            Category::Article => &[Self::ArticleRegion, Self::ArticleOrder],
            _ => &[],
        }
    }

    fn values(self) -> Vec<(&'static str, Value)> {
        match self {
            Self::ArticleOrder => vec![
                ("综合排序", Value::Order(None)),
                ("最多阅读", Value::Order(Some(ContentSort::Views))),
                ("最新发布", Value::Order(Some(ContentSort::Published))),
                ("最多收藏", Value::Order(Some(ContentSort::Favorites))),
                ("最多评论", Value::Order(Some(ContentSort::Comments))),
                ("最多点赞", Value::Order(Some(ContentSort::Likes))),
            ],
            Self::ArticleRegion => std::iter::once(("全部", Value::Articles(None)))
                .chain(
                    ArticleRegion::ALL
                        .into_iter()
                        .map(|v| (v.label(), Value::Articles(Some(v)))),
                )
                .collect(),
            Self::Order => vec![
                ("综合排序", Value::Order(None)),
                ("最多播放", Value::Order(Some(ContentSort::Views))),
                ("最新发布", Value::Order(Some(ContentSort::Published))),
                ("最多弹幕", Value::Order(Some(ContentSort::Danmaku))),
                ("最多收藏", Value::Order(Some(ContentSort::Favorites))),
                ("最多评论", Value::Order(Some(ContentSort::Comments))),
                ("最多点赞", Value::Order(Some(ContentSort::Likes))),
            ],
            Self::Duration => std::iter::once(("不限", Value::Duration(None)))
                .chain(
                    VideoDuration::ALL
                        .into_iter()
                        .map(|v| (v.label(), Value::Duration(Some(v)))),
                )
                .collect(),
            Self::Published => vec![
                ("不限", Value::Days(None)),
                ("今天", Value::Days(Some(1))),
                ("近一周", Value::Days(Some(7))),
                ("近一个月", Value::Days(Some(30))),
                ("近半年", Value::Days(Some(180))),
            ],
            Self::UserOrder => std::iter::once(("综合排序", Value::Users(None)))
                .chain(
                    UserSort::ALL
                        .into_iter()
                        .map(|v| (v.label(), Value::Users(Some(v)))),
                )
                .collect(),
            Self::UserKind => std::iter::once(("全部", Value::Kind(None)))
                .chain(
                    UserKind::ALL
                        .into_iter()
                        .map(|v| (v.label(), Value::Kind(Some(v)))),
                )
                .collect(),
            Self::Region => std::iter::once(("全部", Value::Region(None)))
                .chain(
                    VideoRegion::ALL
                        .into_iter()
                        .map(|v| (v.label(), Value::Region(Some(v)))),
                )
                .collect(),
        }
    }

    fn selected(self, query: &Query) -> Value {
        let filters = query.filters;
        match self {
            Self::ArticleRegion => Value::Articles(filters.article_region),
            Self::Order | Self::ArticleOrder => Value::Order(filters.order),
            Self::Duration => Value::Duration(filters.duration),
            Self::Region => Value::Region(filters.video_region),
            Self::Published => Value::Days(query.recent_days),
            Self::UserOrder => Value::Users(filters.user_sort),
            Self::UserKind => Value::Kind(filters.user_kind),
        }
    }

    fn current_label(self, query: &Query) -> &'static str {
        let chosen = self.selected(query);
        self.values()
            .into_iter()
            .find(|(_, v)| *v == chosen)
            .map_or("不限", |(label, _)| label)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Value {
    Order(Option<ContentSort>),
    Duration(Option<VideoDuration>),
    Region(Option<VideoRegion>),
    Articles(Option<ArticleRegion>),
    Days(Option<u64>),
    Kind(Option<UserKind>),
    Users(Option<UserSort>),
}

impl Value {
    fn is_default(self) -> bool {
        matches!(
            self,
            Self::Order(None)
                | Self::Duration(None)
                | Self::Region(None)
                | Self::Articles(None)
                | Self::Days(None)
                | Self::Kind(None)
                | Self::Users(None)
        )
    }

    fn apply(self, query: &mut Query) {
        match self {
            Self::Order(v) => query.filters.order = v,
            Self::Duration(v) => query.filters.duration = v,
            Self::Region(v) => query.filters.video_region = v,
            Self::Articles(v) => query.filters.article_region = v,
            Self::Days(v) => query.published(v),
            Self::Kind(v) => query.filters.user_kind = v,
            Self::Users(v) => query.filters.user_sort = v,
        }
    }
}

#[derive(Clone, Copy)]
struct Panel {
    browser: Browser,
    picker: Picker,
    draft: Stored<Query>,
    child: Stored<Option<Group>>,
}

impl Panel {
    fn root(self, focus: Option<usize>) {
        self.child.replace(None);
        let query = self.draft.get();
        let mut items: Vec<_> = Group::all(query.category)
            .iter()
            .map(|g| Choice::new(g.label(), g.current_label(&query), false))
            .collect();
        items.push(Choice::new("重置筛选", "", false));
        items.push(Choice::new("查看结果", "", true));
        self.picker.set("筛选", items, focus);
    }
    fn back(self) {
        if let Some(group) = self.child.get() {
            let position = Group::all(self.draft.get().category)
                .iter()
                .position(|g| *g == group);
            self.root(position);
        } else {
            self.browser.sheet.set(None);
        }
    }
    fn choose(self, index: usize) {
        let query = self.draft.get();
        let groups = Group::all(query.category);
        if let Some(group) = self.child.get() {
            if let Some((_, value)) = group.values().get(index) {
                self.draft.with(|q| value.apply(q));
                self.root(Some(groups.len() + 1));
            }
        } else if let Some(group) = groups.get(index) {
            let selected = group.selected(&query);
            self.child.replace(Some(*group));
            let options = group
                .values()
                .iter()
                .map(|(label, choice)| Choice::new(*label, "", *choice == selected))
                .collect();
            self.picker.set(group.label(), options, None);
        } else if index == groups.len() {
            self.draft.with(Query::reset_filters);
            self.root(Some(groups.len() + 1));
        } else {
            self.browser.sheet.set(None);
            self.browser.go(Browse::Search(query));
        }
    }
}

pub(super) fn page(browser: Browser, direct: Option<usize>) -> View {
    let Browse::Search(query) = browser.route.get_untracked() else {
        return view();
    };
    if let Some(index) = direct
        && let Some(&group) = Group::direct(query.category).get(index)
    {
        return quick_options(browser, query, index, group);
    }
    let panel = Panel {
        browser,
        picker: Picker::for_shell(browser.shell),
        draft: stored(query),
        child: stored(None),
    };
    panel.root(Some(0));
    let back = move || panel.back();
    let choose = move |i| panel.choose(i);
    on_back_press(move || {
        back();
        true
    });
    browser
        .shell
        .on_key(move |key| panel.picker.key(key, back, choose));
    panel.picker.view(back, choose)
}

fn quick_options(browser: Browser, query: Query, index: usize, group: Group) -> View {
    use crate::kit::sheet::{Popover, option_row, sheet_key};
    let ctx = browser.shell.ui_ctx;
    let values = group.values();
    let selected = values
        .iter()
        .position(|(_, v)| *v == group.selected(&query))
        .unwrap_or_default();
    let focus = signal(selected);
    let close = move || browser.sheet.set(None);
    let viewport = ctx.get_untracked().viewport;
    let offset = categories(browser.shell.tv).len();
    effect(move || {
        if ctx.get().viewport != viewport {
            close();
            browser.focus.set(Focus::Filter(offset + index));
        }
    });
    let draft = stored(query);
    let count = values.len();
    let choose = move |at: usize| {
        close();
        if at != selected
            && let Some((_, v)) = group.values().get(at)
        {
            let mut query = draft.get();
            v.apply(&mut query);
            browser.go(Browse::Search(query));
            browser.focus.set(Focus::Filter(offset + index));
        }
    };
    on_back_press(move || {
        close();
        true
    });
    browser.shell.on_key(move |key| {
        browser.shell.note_key_event(key);
        sheet_key(key, focus, count, close, choose);
    });
    let rows =
        scroll()
            .flex_1()
            .child(view().w_full().children(values.into_iter().enumerate().map(
                move |(i, (title, _))| {
                    let focused = move || browser.shell.keys.get() && focus.get() == i;
                    option_row(
                        ctx,
                        None,
                        title,
                        "",
                        focused,
                        move || i == selected,
                        false,
                        || true,
                        move || {
                            browser.shell.note_touch_input();
                            choose(i)
                        },
                    )
                    .element_ref(&crate::kit::focus::reveal_focused(ctx, focused))
                    .test_id(&format!("search-option-{i}"))
                },
            )));
    Popover {
        id: "search-options",
        anchor: browser.filter_anchors[index],
        title: group.label().into(),
        back: false,
        width: 228.,
        rows: count + 1,
    }
    .view(ctx, rows, |_| {}, close)
}

pub(super) fn open_related(b: Browser, more: bool) {
    b.focus.set(Focus::Related(more));
    if more {
        if let Browse::Search(q) = b.route.get_untracked() {
            b.go(Browse::Search(q.category(Category::User)));
        }
    } else if let Some(target) = b
        .rows
        .with(|r| r.related.as_ref().map(|user| user.target.clone()))
    {
        b.open(target);
    }
}

pub(super) fn users(route: &Browse) -> bool {
    matches!(route,Browse::Search(q) if q.category==Category::User)
}

pub(super) fn user_card(
    b: Browser,
    user: Rc<Card>,
    focused: impl Fn() -> bool + Copy + 'static,
    open: impl Fn() + 'static,
) -> View {
    let ctx = b.shell.ui_ctx;
    let scale = TypeScale::for_distance(ctx.get_untracked().distance);
    let bio = user
        .owner_id
        .and_then(|uid| b.rows.with(|r| r.bios.get(&uid).cloned()));
    let row = ui_nsh_widgets::search::user(
        46.,
        scale.body,
        scale.meta,
        rich::avatar(user.cover.as_deref(), 46.),
        user.title.clone(),
        user.owner.clone(),
        bio,
    )
    .flex_1()
    .accessibility_state(move || selection(focused()))
    .on_press(move || {
        b.shell.note_touch_input();
        open()
    });
    let card = view()
        .flex_row()
        .w_full()
        .items_center()
        .gap(px(6.))
        .p(px(10.))
        .bg(tokens::SURFACE)
        .child(row)
        .child(
            user.owner_id
                .filter(|_| ctx.get_untracked().is_tablet())
                .map(|uid| b.follows.button(b, uid)),
        );
    crate::kit::focus::focus_chrome(card, ctx, focused, || false, 6.)
}

pub(super) fn related(b: Browser, user: Rc<Card>) -> View {
    let ctx = b.shell.ui_ctx;
    let scale = TypeScale::for_distance(ctx.get_untracked().distance);
    let row = user_card(
        b,
        user,
        move || b.focused(Focus::Related(false)),
        move || open_related(b, false),
    )
    .test_id("search-related-user");
    view()
        .w_full()
        .gap(px(8.))
        .pb(px(8.))
        .child(
            view()
                .flex_row()
                .items_center()
                .child(label("相关用户", scale.label, tokens::MUTED))
                .child(view().flex_1())
                .child(
                    crate::kit::controls::pill_button(
                        ctx,
                        None,
                        "查看更多",
                        move || b.focused(Focus::Related(true)),
                        || false,
                        move || {
                            b.shell.note_touch_input();
                            open_related(b, true);
                        },
                    )
                    .test_id("search-more-users"),
                ),
        )
        .child(row)
        .child(label("相关视频", scale.label, tokens::MUTED))
}
