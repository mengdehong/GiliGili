//! Topics work without a saved account. Personal feeds and the followed
//! author list are offered only on a host with protected account storage.
mod large_screen;
use std::num::NonZeroU64;
use ui_model::navigation::FeedTab;

use mobile_client::social::{self, Filter, Heading, Link, Order, Query, Stream};
use nsh_core::ResizeMode;

use super::*;
use crate::{
    kit::focus::{focus_card_chrome, shows_focus},
    picker::{Choice, Picker},
    policy::UiContext,
    tokens::{self, TypeScale},
};

pub(super) fn large_geometry(geo: &mut Geometry, ctx: UiContext, timeline: bool) {
    use ui_model::grid::DynamicsGrid;
    let width = geo.width;
    if ctx.is_tablet() {
        geo.columns = 1;
        geo.width = width.min(748.);
        geo.margin = (width - geo.width) * 0.5;
        geo.spacing = 0.;
        return;
    }
    let scale = if ctx.is_tv() { 1.15 } else { 1. };
    let max = if timeline {
        DynamicsGrid::default_width(width, scale)
    } else {
        720. * scale
    };
    let grid = DynamicsGrid::fit(width, max.min(width), scale);
    geo.columns = usize::from(grid.columns);
    geo.margin = (width - grid.inner) * 0.5;
    geo.spacing = grid.gap;
    geo.width = (grid.inner - (geo.columns - 1) as f32 * geo.spacing) / geo.columns as f32;
}

pub(super) const PHONE_FILTERS: [Filter; 5] = [
    Filter::All,
    Filter::Video,
    Filter::Pictures,
    Filter::Forward,
    Filter::Series,
];

pub(super) fn timeline(route: &Browse) -> bool {
    matches!(
        route,
        Browse::Social(Query {
            stream: Stream::Timeline(_) | Stream::Following(_),
            ..
        })
    )
}

pub(super) fn topic(route: &Browse) -> bool {
    matches!(
        route,
        Browse::Social(Query {
            stream: Stream::Topic { .. },
            ..
        })
    )
}

pub(super) fn start(personal: bool, filter: Filter) -> Browse {
    Browse::Social(if personal {
        Stream::Timeline(filter).into()
    } else {
        Query::topics("")
    })
}

pub(super) fn reset_account(route: &Browse, personal: bool) -> Option<Browse> {
    if let Browse::Social(q) = route
        && matches!(
            q.stream,
            Stream::Authors | Stream::Following(_) | Stream::Timeline(_)
        )
    {
        return Some(start(personal, Filter::All));
    }
    None
}

pub(super) fn phone_index(route: &Browse) -> Option<usize> {
    match route {
        Browse::Social(Query {
            stream: Stream::Timeline(filter),
            ..
        }) => PHONE_FILTERS.iter().position(|f| f == filter),
        _ => None,
    }
}

pub(super) fn filtered(route: &Browse) -> bool {
    matches!(route, Browse::Social(Query{stream: Stream::Topics(term),..}) if !term.is_empty())
}

pub(super) fn posts(route: &Browse) -> bool {
    matches!(route, Browse::Social(q) if !q.stream.directory())
        || matches!(route, Browse::Creator(q) if q.at.shelf.posts())
}

pub(super) fn directory(route: &Browse) -> bool {
    matches!(route, Browse::Social(q) if q.stream.directory())
        || matches!(route, Browse::Creator(q) if q.at.shelf.directory())
}

pub(super) fn directory_height(ctx: UiContext) -> f32 {
    if ctx.is_tv() { 92. } else { 76. }
}

pub(super) fn tile(
    b: Browser,
    at: Position,
    read: impl Fn() -> Option<Rc<Card>> + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
) -> View {
    let ctx = b.shell.ui_ctx;
    let person = move || {
        read().is_some_and(|c| {
            matches!(
                c.target,
                Target::Social(Link::Following(_)) | Target::Creator(_)
            )
        })
    };
    let title = move || read().map_or_else(String::new, |c| c.title.clone());
    let base = view()
        .w_full()
        .h(move || px(directory_height(ctx.get())))
        .flex_row()
        .items_center()
        .gap(px(tokens::space::MD))
        .px(move || px(if ctx.get().is_tv() { 14. } else { 11. }))
        .role(AccessibilityRole::Button)
        .bind_test_id(move || format!("social-card-{}", at.index()))
        .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
        .label(title)
        .on_press(move || {
            b.shell.note_touch_input();
            b.show(at.index());
        })
        .child(
            when(person, move || {
                image(move || {
                    ImageSrc::from(
                        read()
                            .and_then(|c| catalog::cover_url(c.cover.as_deref(), 160, false))
                            .unwrap_or_default(),
                    )
                })
                .object_fit(ResizeMode::Cover)
                .size(move || px(if ctx.get().is_tv() { 54. } else { 44. }))
                .rounded_full()
                .overflow_hidden()
            })
            .otherwise(move || {
                view()
                    .size(move || px(if ctx.get().is_tv() { 54. } else { 44. }))
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .bg(tokens::CHROME)
                    .rounded_full()
                    .child(dynamic(move || {
                        let icon_size = if ctx.get().is_tv() { 30. } else { 24. };
                        icon(SOCIAL, icon_size, || tokens::ACCENT.rgba())
                    }))
            }),
        )
        .child(
            view()
                .flex_1()
                .min_w_0()
                .gap(px(3.))
                .child(
                    text(title)
                        .text_color(tokens::INK)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(move || {
                            px(TypeScale::for_distance(ctx.get().distance).card_title)
                        })
                        .number_of_lines(2),
                )
                .child(when(person, move || {
                    text(move || read().map_or_else(String::new, |c| c.owner.clone()))
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                        .text_color(tokens::MUTED)
                        .number_of_lines(1)
                })),
        );
    focus_card_chrome(base, ctx, focused, tokens::radius::MD)
}

#[derive(Clone, Copy)]
pub(super) struct Header {
    id: Stored<Option<NonZeroU64>>,
    data: Signal<Option<Rc<Heading>>>,
    request: Task,
}

impl Header {
    pub(super) fn new() -> Self {
        Self {
            id: stored(None),
            data: signal_with(None, SignalEquals::Never),
            request: Task::new(),
        }
    }

    pub(super) fn reset(self) {
        self.request.cancel();
        self.id.replace(None);
        self.data.set(None);
    }

    pub(super) fn load(self, shell: Shell, query: &Query, refresh: bool) {
        let Stream::Topic { id, .. } = query.stream else {
            self.reset();
            return;
        };
        if self.id.get() == Some(id) && !refresh {
            return;
        }
        if self.id.replace(Some(id)) != Some(id) {
            self.data.set(None);
        }
        shell.load(
            self.request,
            Priority::Background,
            move |app| social::topic(app, id),
            move |result| {
                if self.id.get() == Some(id)
                    && let Ok(heading) = result
                {
                    self.data.set(Some(Rc::new(heading)));
                }
            },
        );
    }

    pub(super) fn title(self, query: &Query) -> String {
        if let Stream::Topic { id, .. } = query.stream
            && self.id.get() == Some(id)
            && let Some(data) = self.data.get()
            && !data.title.is_empty()
        {
            format!("#{}#", data.title)
        } else {
            query.heading()
        }
    }

    pub(super) fn view(self, b: Browser, inline: bool) -> View {
        let ctx = b.shell.ui_ctx;
        let subtitle = move || {
            self.data.get().map_or_else(String::new, |data| {
                let likes = format!("{} 赞", number(data.likes));
                if data.description.is_empty() {
                    likes
                } else {
                    format!("{likes} · {}", data.description)
                }
            })
        };
        view()
            .bg(tokens::CHROME)
            .flex_none()
            .test_id("social-header")
            .when(!inline, |v| v.border_b_1())
            .border_color(tokens::hairline)
            .child(when(
                move || self.data.with(Option::is_some),
                move || {
                    text(subtitle)
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                        .text_color(tokens::MUTED)
                        .number_of_lines(1)
                        .pl(move || px(b.left_inset() + tokens::space::LG))
                        .pr(move || px(ctx.get().overscan_padding().right + tokens::space::LG))
                        .mt(px(5.))
                        .mb(px(6.))
                        .text_center()
                        .test_id("topic-description")
                },
            ))
            .child(dynamic(move || {
                let Browse::Social(query) = b.route.get() else {
                    return None;
                };
                b.revision.get();
                b.count.get();
                let order = b.rows.with(|rows| rows.order.clone()).unwrap_or_default();
                let (tabs, current) = tabs(&query, &order, b.shell.secure_storage);
                let folded = order.folded;
                Some(
                    view()
                        .child(
                            view()
                                .flex_row()
                                .justify_center()
                                .items_center()
                                .h(move || {
                                    px(if inline {
                                        ctx.get().top_bar_height() - 2.
                                    } else if ctx.get().is_tv() {
                                        56.
                                    } else {
                                        46.
                                    })
                                })
                                .pl(move || px(b.left_inset() + tokens::space::SM))
                                .pr(move || {
                                    px(ctx.get().overscan_padding().right + tokens::space::SM)
                                })
                                .gap(px(tokens::space::XS))
                                .child(tabs.into_iter().enumerate().map(move |(i, tab)| {
                                    let active = i == current;
                                    let focus = move || b.focused(Focus::Filter(i));
                                    ui_nsh_widgets::dynamics::category_tab(
                                        ctx,
                                        i,
                                        tab.label,
                                        active,
                                        focus,
                                        move || {
                                            b.shell.note_touch_input();
                                            activate(b, i);
                                        },
                                    )
                                })),
                        )
                        .when(folded, |v| {
                            v.child(
                                text("部分动态已折叠")
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).meta)
                                    })
                                    .text_color(tokens::MUTED)
                                    .number_of_lines(1)
                                    .px(px(tokens::space::MD))
                                    .mb(px(5.)),
                            )
                        }),
                )
            }))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Topics,
    Search,
    Feed(Filter),
    Sort(i32),
    More,
}

struct Button {
    label: String,
    action: Action,
}

impl Button {
    fn new(label: &str, action: Action) -> Self {
        Self {
            label: label.to_owned(),
            action,
        }
    }
}

fn range(query: &Query, order: &Order, personal: bool) -> (usize, usize) {
    if let Stream::Topic { sort, .. } = query.stream {
        let selected = sort.or(order.selected);
        let index = order
            .sorts
            .iter()
            .position(|s| Some(s.id) == selected)
            .unwrap_or_default()
            .min(3);
        return (index, order.sorts.len().min(4));
    }
    if !personal {
        return (0, 1);
    }
    let index = match query.stream {
        Stream::Timeline(filter) => FeedTab::TABS
            .iter()
            .position(|(tab, _)| Filter::from(*tab) == filter)
            .unwrap_or_default(),
        Stream::Following(_) | Stream::Authors => 0,
        _ => FeedTab::TABS.len(),
    };
    (index, FeedTab::TABS.len())
}

fn tabs(query: &Query, order: &Order, personal: bool) -> (Vec<Button>, usize) {
    let (index, last) = range(query, order, personal);
    let mut buttons = Vec::with_capacity(last + 1);
    if matches!(query.stream, Stream::Topic { .. }) {
        buttons.extend(
            order
                .sorts
                .iter()
                .take(3)
                .map(|item| Button::new(&item.label, Action::Sort(item.id))),
        );
        if order.sorts.len() > 3 {
            buttons.push(Button::new("更多排序", Action::More));
        }
        buttons.push(Button::new("话题广场", Action::Topics));
    } else if personal {
        buttons
            .extend(FeedTab::TABS.map(|(tab, title)| Button::new(title, Action::Feed(tab.into()))));
        buttons.push(Button::new("话题广场", Action::Topics));
    } else {
        buttons.push(Button::new("话题广场", Action::Topics));
        buttons.push(Button::new("搜索话题", Action::Search));
    }
    (buttons, index)
}

pub(super) fn controls(b: Browser, query: &Query) -> (usize, usize) {
    if b.shell.family == UiFamily::LargeScreen {
        if let Stream::Topic { sort, .. } = query.stream {
            return b.rows.with(|r| {
                r.order.as_ref().map_or((0, 0), |o| {
                    (
                        o.sorts
                            .iter()
                            .position(|item| Some(item.id) == sort.or(o.selected))
                            .unwrap_or_default(),
                        o.sorts.len().saturating_sub(1),
                    )
                })
            });
        }
        if matches!(query.stream, Stream::Topics(_)) {
            return (0, 0);
        }
        if timeline(&Browse::Social(query.clone())) {
            return (
                range(query, &Order::default(), true).0,
                FeedTab::TABS.len() - 1,
            );
        }
    }
    b.rows.with(|rows| {
        range(
            query,
            rows.order.as_ref().unwrap_or(&Order::default()),
            b.shell.secure_storage,
        )
    })
}

pub(super) fn swipe(b: Browser, query: &Query, swipe: Swipe) {
    if b.shell.family == crate::policy::UiFamily::Phone {
        if let Some(current) = b.route.with_untracked(phone_index)
            && let Some(index) = swipe.adjacent(current, PHONE_FILTERS.len())
        {
            activate(b, index);
        }
        return;
    }
    if !b.shell.secure_storage || matches!(query.stream, Stream::Topic { .. }) {
        return;
    }
    let (current, more) = controls(b, query);
    if let Some(index) = swipe.adjacent(current, more + 1) {
        activate(b, index);
    }
}

pub(super) fn activate(b: Browser, index: usize) {
    let Browse::Social(q) = b.route.get_untracked() else {
        return;
    };
    if b.shell.family == crate::policy::UiFamily::Phone && !matches!(q.stream, Stream::Topic { .. })
    {
        if let Some(&filter) = PHONE_FILTERS.get(index)
            && b.shell.secure_storage
            && q.stream != Stream::Timeline(filter)
        {
            b.go(start(true, filter));
        }
        return;
    }
    let order = b.rows.with(|rows| rows.order.clone()).unwrap_or_default();
    if b.shell.family == UiFamily::LargeScreen && matches!(q.stream, Stream::Topic { .. }) {
        if let Some(sort) = order.sorts.get(index) {
            b.sort_topic(q, sort.id, index);
        }
        return;
    }
    let (buttons, _) = tabs(&q, &order, b.shell.secure_storage);
    let Some(button) = buttons.get(index) else {
        return;
    };
    match button.action {
        Action::Topics => {
            if matches!(q.stream, Stream::Topic { .. })
                && b.previous.with(|parents| {
                    parents
                        .front()
                        .is_some_and(|p| p.video.is_none() && topics(&p.grid.route))
                })
            {
                b.back();
                return;
            }
            b.view_social(
                Query::topics(""),
                Focus::Filter(
                    if b.shell.secure_storage
                        && b.shell.family == crate::policy::UiFamily::LargeScreen
                    {
                        FeedTab::TABS.len()
                    } else {
                        0
                    },
                ),
            );
        }
        Action::Search => b.sheet.set(Some(Sheet::Find)),
        Action::Feed(filter) => {
            b.view_social(Stream::Timeline(filter).into(), Focus::Filter(index))
        }
        Action::Sort(sort) => b.sort_topic(q, sort, index),
        Action::More => b.sheet.set(Some(Sheet::Social)),
    }
}

pub(super) fn topics(route: &Browse) -> bool {
    matches!(
        route,
        Browse::Social(Query {
            stream: Stream::Topics(_),
            ..
        })
    )
}

impl Browser {
    fn view_social(self, query: Query, focus: Focus) {
        let route = Browse::Social(query);
        if self.route.get_untracked() == route && self.load.with_untracked(|l| l.error().is_none())
        {
            self.focus.set(focus);
            self.anchor.replace(0);
            self.list.scroll_to_offset(px(0.), true);
            return;
        }
        if self.shell.family == crate::policy::UiFamily::LargeScreen {
            self.go(route);
            self.focus.set(focus);
            return;
        }
        self.reset_grid();
        self.route.set(route);
        self.focus.set(focus);
        self.fetch(Load::Open);
    }

    fn sort_topic(self, mut query: Query, sort: i32, index: usize) {
        let Stream::Topic {
            sort: requested, ..
        } = &mut query.stream
        else {
            return;
        };
        let Some(mut order) = self.rows.with(|rows| rows.order.clone()) else {
            return;
        };
        if order.selected == Some(sort) && self.load.with_untracked(|l| l.error().is_none()) {
            self.list.scroll_to_offset(px(0.), true);
            return;
        }
        *requested = Some(sort);
        order.selected = Some(sort);
        order.folded = false;
        if self.shell.family == crate::policy::UiFamily::LargeScreen {
            self.go(Browse::Social(query));
            self.rows.with(|r| r.order = Some(order));
            self.focus.set(Focus::Filter(index));
            return;
        }
        self.reset_grid();
        self.rows.with(|r| r.order = Some(order));
        self.route.set(Browse::Social(query));
        self.focus.set(Focus::Filter(index));
        self.fetch(Load::Open);
    }

    pub(super) fn social_page(self) {
        if self.shell.family == crate::policy::UiFamily::Phone {
            if self
                .route
                .with_untracked(|r| timeline(r) || (!self.shell.secure_storage && topics(r)))
            {
                return;
            }
            let last = self.tabs.with(|tabs| tabs.social.unwrap_or(Filter::All));
            self.go(start(self.shell.secure_storage, last));
        } else {
            let filter = if self.shell.policy_untracked().is_tablet() {
                self.shell
                    .preferences
                    .with_untracked(|p| p.navigation.dynamics_start)
                    .map(Filter::from)
                    .or_else(|| {
                        self.previous.with(|stack| {
                            stack.iter().find_map(|page| match &page.grid.route {
                                Browse::Social(Query {
                                    stream: Stream::Timeline(filter),
                                    ..
                                }) => Some(*filter),
                                _ => None,
                            })
                        })
                    })
                    .unwrap_or(Filter::All)
            } else {
                Filter::All
            };
            self.go(start(self.shell.secure_storage, filter));
        }
    }

    pub(super) fn search_topics(self, term: &str) {
        let query = Query::topics(term);
        let previous = self.route.get_untracked();
        if topics(&previous) {
            self.view_social(query, Focus::Card(0));
        } else if matches!(previous, Browse::Social(_)) {
            self.open_grid(Browse::Social(query), None);
        }
    }
}

pub(super) fn more(b: Browser) -> View {
    let Some(q) = b.route.with_untracked(|route| match route {
        Browse::Social(query) => Some(query.clone()),
        _ => None,
    }) else {
        return view();
    };
    let picker = Picker::for_shell(b.shell);
    let topic = matches!(q.stream, Stream::Topic { .. });
    let order = b.rows.with(|rows| rows.order.clone()).unwrap_or_default();
    let options = [
        Stream::Authors,
        Stream::Timeline(Filter::Forward),
        Stream::Timeline(Filter::Series),
    ];
    if topic {
        picker.set(
            "话题排序",
            order
                .sorts
                .iter()
                .map(|s| Choice::new(s.label.clone(), "", Some(s.id) == order.selected))
                .collect(),
            None,
        );
    } else {
        picker.set(
            "关注动态",
            options
                .iter()
                .map(|stream| {
                    let label = match stream {
                        Stream::Timeline(f) => f.label(),
                        _ => "关注的 UP 主",
                    };
                    Choice::new(label, "", q.stream == *stream)
                })
                .collect(),
            None,
        );
    }
    let close = move || b.sheet.set(None);
    let select = stored((q, order, options));
    let choose = move |i: usize| {
        close();
        select.with(|(q, order, options)| {
            if topic {
                if let Some(sort) = order.sorts.get(i) {
                    b.sort_topic(q.clone(), sort.id, i.min(3));
                }
            } else if let Some(stream) = options.get(i) {
                b.view_social(stream.clone().into(), Focus::Filter(4));
            }
        });
    };
    menu(picker, close, choose)
}

pub(super) fn post_menu(b: Browser, index: usize) -> View {
    let close = move || b.sheet.set(None);
    let Some(post) = b
        .rows
        .with(|r| r.items.get(index).and_then(|c| c.post.clone()))
    else {
        return view();
    };
    let picker = Picker::for_shell(b.shell);
    let mut choices = vec![Choice::new("查看动态", "", false)];
    let author = post.author.as_ref().map(|p| p.id);
    if author.is_some() {
        choices.push(Choice::new("作者主页", "", false));
    }
    if b.shell.clipboard {
        choices.push(Choice::new("复制链接", "", false));
    }
    picker.set("动态", choices, None);
    let source = post.source;
    menu(picker, close, move |i| {
        close();
        if i == 0 {
            b.show(index);
        } else if i == 1
            && let Some(uid) = author
        {
            b.open(Target::Creator(uid.into()));
        } else if b.shell.clipboard {
            mine::space::copy(b, source.url().to_string());
        }
    })
}

fn menu(
    picker: Picker,
    close: impl Fn() + Copy + 'static,
    choose: impl Fn(usize) + Copy + 'static,
) -> View {
    on_back_press(move || {
        close();
        true
    });
    on_host_event("giligili.key", move |event| {
        if let Some(key) = event.as_str() {
            picker.key(key, close, choose);
        }
    });
    picker.view(close, choose)
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::dynamics::TopicSort;

    #[test]
    fn visible_buttons_match_keyboard_bounds_and_account_capabilities() {
        let order = Order::default();
        let q = Query::topics("");
        let (guest, index) = tabs(&q, &order, false);
        assert_eq!(guest.len(), 2);
        assert_eq!(guest[index].action, Action::Topics);
        assert_eq!(guest[1].action, Action::Search);
        let q = Query::from(Stream::Timeline(Filter::Pictures));
        let (member, index) = tabs(&q, &order, true);
        assert_eq!(member[index].action, Action::Feed(Filter::Pictures));
        assert_eq!(member.len(), range(&q, &order, true).1 + 1);
        assert_eq!(phone_index(&Browse::Social(q.clone())), Some(2));
        assert_eq!(
            reset_account(&Browse::Social(q.clone()), true)
                .as_ref()
                .and_then(phone_index),
            Some(0)
        );
        assert!(
            matches!(reset_account(&Browse::Social(q.clone()),false),Some(Browse::Social(q)) if q.stream.directory())
        );
    }

    #[test]
    fn overflow_sorts_remain_reachable_and_do_not_shift_directory_focus() {
        let mut query = Link::Topic(NonZeroU64::MIN).query("test".into());
        let mut order = Order::default();
        for count in 0..=8 {
            order.sorts = (0..count)
                .map(|id| TopicSort {
                    id,
                    label: id.to_string(),
                })
                .collect();
            order.selected = Some(count - 1);
            let (buttons, active) = tabs(&query, &order, true);
            assert_eq!(buttons.last().map(|b| b.action), Some(Action::Topics));
            assert_eq!(range(&query, &order, true), (active, buttons.len() - 1));
            if count > 3 {
                assert_eq!(buttons[active].action, Action::More);
            }
        }
        query.stream = Stream::Topic {
            id: NonZeroU64::MIN,
            sort: Some(1),
        };
        assert_eq!(range(&query, &order, true), (1, 4));
    }
}
