use super::*;
use crate::{
    kit::{
        focus::shows_focus,
        tabs::{ScrollableTabs, TabItem},
    },
    picker::{Choice, Picker},
    tokens::{self, ControlScale, TypeScale},
};
use app_core::search::{
    ArticleRegion, Category, ContentSort, UserKind, UserSort, VideoDuration, VideoRegion,
};
use mobile_client::search::Query;

pub(super) const CATEGORIES: [Category; 6] = Category::ALL;

pub(super) fn index(category: Category) -> usize {
    CATEGORIES
        .iter()
        .position(|item| *item == category)
        .unwrap_or_default()
}

fn configurable(category: Category) -> bool {
    matches!(category, Category::All | Category::User | Category::Article)
}

pub(super) fn last(category: Category) -> usize {
    CATEGORIES.len() - 1 + usize::from(configurable(category))
}

pub(super) fn select(b: Browser, query: Query, index: usize) {
    if let Some(category) = CATEGORIES.get(index) {
        b.go(Browse::Search(query.category(*category)));
    } else if configurable(query.category) {
        b.sheet.set(Some(Sheet::Filters));
    }
}

/// Single compact Search Results header row combining Back, clickable inline
/// query pill, scrollable category tabs, Filter trigger, and optional Refresh.
/// Replaces the double-stacked Search top chrome to reclaim vertical grid space.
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

    let query_focused = move || b.focused(Focus::Tool(SEARCH_TOOL));
    let query_pill = view()
        .test_id("search-open")
        .h(move || {
            px(ControlScale::for_distance(ctx.get().distance)
                .pill_height
                .min(ctx.get().top_bar_height() - 8.))
        })
        .min_w(move || {
            let p = ctx.get();
            px(if p.is_tv() {
                180.
            } else if p.is_tablet() {
                160.
            } else {
                108.
            })
        })
        .max_w(move || {
            let p = ctx.get();
            px(if p.is_tv() {
                260.
            } else if p.is_tablet() {
                240.
            } else {
                148.
            })
        })
        .flex_shrink(1.)
        .flex_row()
        .items_center()
        .gap(px(tokens::space::XS))
        .px(px(tokens::space::MD))
        .rounded(px(tokens::radius::PILL))
        .border(move || px(crate::kit::focus::focus_border_width(ctx.get())))
        .border_color(move || {
            if shows_focus(ctx.get(), query_focused()) {
                rgb(tokens::FOCUS_RING)
            } else {
                tokens::hairline()
            }
        })
        .bg(move || {
            if shows_focus(ctx.get(), query_focused()) {
                rgb(tokens::FOCUS_SURFACE)
            } else {
                rgb(tokens::SURFACE)
            }
        })
        .hover(|s| s.bg(rgb(tokens::RAISED)))
        .active(|s| s.opacity(0.76))
        .role(AccessibilityRole::Button)
        .label(move || format!("编辑搜索关键词 {}", term()))
        .accessibility_state(move || selection(shows_focus(ctx.get(), query_focused())))
        .on_press(move || {
            b.shell.note_touch_input();
            b.select_tool(SEARCH_TOOL);
        })
        .child(dynamic(move || {
            let size = ControlScale::for_distance(ctx.get().distance).icon * 0.8;
            icon(SEARCH, size, move || {
                rgb(if shows_focus(ctx.get(), query_focused()) {
                    tokens::ACCENT
                } else {
                    tokens::MUTED
                })
            })
        }))
        .child(
            text(term)
                .test_id("search-heading")
                .flex_1()
                .min_w_0()
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                .text_color(rgb(tokens::INK))
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1),
        );

    let tab_items = || {
        CATEGORIES
            .into_iter()
            .enumerate()
            .map(|(i, tab)| {
                let title = match tab {
                    Category::Live => "直播",
                    Category::User => "用户",
                    _ => tab.label(),
                };
                TabItem::new(title).with_test_id(format!("category-{i}"))
            })
            .collect()
    };
    let selected_tab = move || index(category());
    let focused_tab = move || match b.focus.get() {
        Focus::Filter(i) if b.shell.keys.get() && i < CATEGORIES.len() => Some(i),
        _ => None,
    };

    view()
        .test_id("search-categories")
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
            move || b.shell.family == UiFamily::Phone,
            move || {
                b.toolbar_button(
                    BACK,
                    "返回",
                    move || b.focused(Focus::Tool(BACK_TOOL)),
                    || false,
                    move || {
                        b.shell.note_touch_input();
                        b.back();
                    },
                )
            },
        ))
        .child((b.shell.family == UiFamily::Phone).then_some(query_pill))
        .child(tabs_ctl.view(ctx, tab_items, selected_tab, focused_tab, press_filter))
        .child(when(
            move || configurable(category()),
            move || {
                b.toolbar_button(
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
        ))
        .child(when(
            move || b.shell.family == UiFamily::Phone && ctx.get().shows_top_bar_refresh(),
            move || {
                b.toolbar_button(
                    REFRESH,
                    "刷新",
                    move || b.focused(Focus::Tool(REFRESH_TOOL)),
                    || false,
                    move || {
                        b.shell.note_touch_input();
                        b.fetch(Load::Refresh);
                    },
                )
                .test_id("refresh")
            },
        ))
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

    fn values(self) -> &'static [(&'static str, Value)] {
        match self {
            Self::ArticleOrder => &[
                ("综合排序", Value::Order(None)),
                ("最多阅读", Value::Order(Some(ContentSort::Views))),
                ("最新发布", Value::Order(Some(ContentSort::Published))),
                ("最多收藏", Value::Order(Some(ContentSort::Favorites))),
                ("最多评论", Value::Order(Some(ContentSort::Comments))),
                ("最多点赞", Value::Order(Some(ContentSort::Likes))),
            ],
            Self::ArticleRegion => &[
                ("全部", Value::Articles(None)),
                ("动画", Value::Articles(Some(ArticleRegion::Animation))),
                ("游戏", Value::Articles(Some(ArticleRegion::Games))),
                ("影视", Value::Articles(Some(ArticleRegion::Film))),
                ("生活", Value::Articles(Some(ArticleRegion::Life))),
                ("兴趣", Value::Articles(Some(ArticleRegion::Interests))),
                ("轻小说", Value::Articles(Some(ArticleRegion::LightNovels))),
                ("科技", Value::Articles(Some(ArticleRegion::Technology))),
                ("笔记", Value::Articles(Some(ArticleRegion::Notes))),
            ],
            Self::Order => &[
                ("综合排序", Value::Order(None)),
                ("最多播放", Value::Order(Some(ContentSort::Views))),
                ("最新发布", Value::Order(Some(ContentSort::Published))),
                ("最多弹幕", Value::Order(Some(ContentSort::Danmaku))),
                ("最多收藏", Value::Order(Some(ContentSort::Favorites))),
                ("最多评论", Value::Order(Some(ContentSort::Comments))),
                ("最多点赞", Value::Order(Some(ContentSort::Likes))),
            ],
            Self::Duration => &[
                ("不限", Value::Duration(None)),
                (
                    "10 分钟以内",
                    Value::Duration(Some(VideoDuration::UnderTenMinutes)),
                ),
                (
                    "10 至 30 分钟",
                    Value::Duration(Some(VideoDuration::TenToThirtyMinutes)),
                ),
                (
                    "30 至 60 分钟",
                    Value::Duration(Some(VideoDuration::ThirtyToSixtyMinutes)),
                ),
                (
                    "60 分钟以上",
                    Value::Duration(Some(VideoDuration::OverSixtyMinutes)),
                ),
            ],
            Self::Published => &[
                ("不限", Value::Days(None)),
                ("今天", Value::Days(Some(1))),
                ("近一周", Value::Days(Some(7))),
                ("近一个月", Value::Days(Some(30))),
                ("近半年", Value::Days(Some(180))),
            ],
            Self::UserOrder => &[
                ("综合排序", Value::Users(None)),
                ("粉丝从多到少", Value::Users(Some(UserSort::MostFollowers))),
                (
                    "粉丝从少到多",
                    Value::Users(Some(UserSort::FewestFollowers)),
                ),
                ("等级从高到低", Value::Users(Some(UserSort::HighestLevel))),
                ("等级从低到高", Value::Users(Some(UserSort::LowestLevel))),
            ],
            Self::UserKind => &[
                ("全部", Value::Kind(None)),
                ("UP 主", Value::Kind(Some(UserKind::Creator))),
                ("普通用户", Value::Kind(Some(UserKind::Regular))),
                ("认证用户", Value::Kind(Some(UserKind::Verified))),
            ],
            Self::Region => {
                use VideoRegion::*;
                &[
                    ("全部", Value::Region(None)),
                    ("动画", Value::Region(Some(Animation))),
                    ("番剧", Value::Region(Some(Bangumi))),
                    ("国创", Value::Region(Some(ChineseAnimation))),
                    ("音乐", Value::Region(Some(Music))),
                    ("舞蹈", Value::Region(Some(Dance))),
                    ("游戏", Value::Region(Some(Games))),
                    ("知识", Value::Region(Some(Knowledge))),
                    ("科技", Value::Region(Some(Technology))),
                    ("运动", Value::Region(Some(Sports))),
                    ("汽车", Value::Region(Some(Cars))),
                    ("生活", Value::Region(Some(Life))),
                    ("美食", Value::Region(Some(Food))),
                    ("动物", Value::Region(Some(Animals))),
                    ("鬼畜", Value::Region(Some(Kichiku))),
                    ("时尚", Value::Region(Some(Fashion))),
                    ("资讯", Value::Region(Some(News))),
                    ("娱乐", Value::Region(Some(Entertainment))),
                    ("影视", Value::Region(Some(Film))),
                    ("纪录片", Value::Region(Some(Documentaries))),
                    ("电影", Value::Region(Some(Movies))),
                    ("电视剧", Value::Region(Some(Series))),
                ]
            }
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
            .iter()
            .find(|(_, v)| *v == chosen)
            .map_or("不限", |(label, _)| *label)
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

pub(super) fn page(browser: Browser) -> View {
    let Browse::Search(query) = browser.route.get_untracked() else {
        return view();
    };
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
    on_host_event("lab.key", move |e| {
        if let Some(key) = e.as_str() {
            panel.picker.key(key, back, choose)
        }
    });
    panel.picker.view(back, choose)
}
