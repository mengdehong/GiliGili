//! Topics work without a saved account. Personal feeds and the followed
//! author list are offered only on a host with protected account storage.
mod large_screen;
pub(in crate::features) mod modals;
use std::num::NonZeroU64;
use ui_model::navigation::FeedTab;

use app_core::dynamics::{DynamicAction, DynamicId, Reservation, Topic, TopicAction};
use nsh_client::social::{self, Filter, Heading, Link, Order, PostPreview, Query, Stream};
use nsh_core::ResizeMode;

use super::*;
use crate::{
    kit::focus::{focus_card_chrome, shows_focus},
    picker::{Choice, Picker},
    policy::UiContext,
    tokens::{self, TypeScale},
};

pub(super) fn large_geometry(
    geo: &mut Geometry,
    ctx: UiContext,
    timeline: bool,
    manual: Option<f32>,
) {
    use ui_model::grid::DynamicsGrid;
    let width = geo.width;
    if ctx.is_tablet() {
        let target = manual.map_or_else(
            || {
                if timeline && width >= 1280. {
                    DynamicsGrid::default_width(width, 1.).min(width)
                } else {
                    width.min(748.)
                }
            },
            |w| w.clamp(440_f32.min(width), width),
        );
        if timeline {
            let grid = DynamicsGrid::fit(width, target, 1.);
            if grid.columns > 1 {
                geo.columns = usize::from(grid.columns);
                geo.margin = (width - target) * 0.5;
                geo.spacing = grid.gap;
                geo.width = (target - (geo.columns - 1) as f32 * geo.spacing) / geo.columns as f32;
                return;
            }
        }
        geo.columns = 1;
        geo.width = target;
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

pub(super) fn tv_start() -> Browse {
    Browse::Social(Query::video_timeline())
}

pub(super) fn restrict_tv(query: &mut Query) {
    match query.stream {
        Stream::Following(_) => query.video_only = true,
        Stream::Timeline(_) => {
            query.stream = Stream::Timeline(Filter::Video);
            query.video_only = true;
        }
        Stream::Authors | Stream::Topics(_) | Stream::Topic { .. } => {}
    }
}

pub(super) fn start(personal: bool, filter: Filter) -> Browse {
    Browse::Social(if personal {
        Stream::Timeline(filter).into()
    } else {
        Query::topics("")
    })
}

pub(super) fn reset_account(route: &Browse, personal: bool, tv: bool) -> Option<Browse> {
    if let Browse::Social(q) = route
        && matches!(
            q.stream,
            Stream::Authors | Stream::Following(_) | Stream::Timeline(_)
        )
    {
        return Some(if tv {
            tv_start()
        } else {
            start(personal, Filter::All)
        });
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
    matches!(route, Browse::Social(q) if !q.stream.directory() && !q.video_only)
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
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .min_w_0()
                        .child(
                            text(title)
                                .text_color(tokens::INK)
                                .font_weight(FontWeight::MEDIUM)
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).card_title)
                                })
                                .number_of_lines(2)
                                .flex_shrink(1.)
                                .min_w_0(),
                        )
                        .child(dynamic(move || {
                            let badge = read()?.badge.clone()?;
                            Some(
                                view()
                                    .flex_none()
                                    .px(px(6.))
                                    .py(px(2.))
                                    .rounded(px(tokens::radius::SM))
                                    .bg(tokens::ACCENT.rgba().opacity(0.16))
                                    .child(
                                        text(badge).text_size(px(11.)).text_color(tokens::ACCENT),
                                    ),
                            )
                        })),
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
    modal: Signal<Option<modals::DynamicModal>>,
    topic_busy: Signal<bool>,
    card_busy: Signal<HashSet<DynamicId>>,
    generation: Stored<u64>,
}

impl Header {
    pub(super) fn new() -> Self {
        Self {
            id: stored(None),
            data: signal_with(None, SignalEquals::Never),
            request: Task::new(),
            modal: signal_with(None, SignalEquals::Never),
            topic_busy: signal(false),
            card_busy: signal(HashSet::new()),
            generation: stored(0),
        }
    }

    pub(super) fn reset(self) {
        self.request.cancel();
        self.id.replace(None);
        self.data.set(None);
        self.modal.set(None);
        self.topic_busy.set(false);
        self.card_busy.update(HashSet::clear);
        self.generation
            .replace(self.generation.get().wrapping_add(1));
    }

    pub(super) fn open_modal(self, b: Browser, modal: modals::DynamicModal) {
        self.modal.set(Some(modal));
        b.sheet.set(Some(Sheet::Social));
    }

    pub(super) fn open_compose(self, b: Browser, topic: Option<Topic>) {
        if !b.shell.caps.secure_storage {
            b.notify("登录主账号后可发布动态");
            return;
        }
        self.open_modal(
            b,
            modals::DynamicModal::Compose {
                edit: None,
                initial_topic: topic,
            },
        );
    }

    pub(super) fn compose_button(self, b: Browser) -> View {
        let ctx = b.shell.ui_ctx;
        crate::kit::controls::sized_icon_button(
            ctx,
            EDIT,
            "发布动态",
            40.,
            || false,
            || false,
            move || {
                b.shell.note_touch_input();
                self.open_compose(b, None);
            },
        )
        .test_id("social-compose")
    }

    pub(super) fn toggle_topic_action(self, b: Browser, action: TopicAction) {
        let Some(current) = self.data.get_untracked() else {
            return;
        };
        if !current.signed_in || !b.shell.caps.secure_storage {
            b.notify("登录主账号后可操作话题");
            return;
        }
        if self.topic_busy.get_untracked() {
            return;
        }
        let id = current.id;
        self.topic_busy.set(true);
        let client = b.shell.client.get();
        let epoch = b.shell.identity_epoch.get_untracked();
        let generation = self.generation.get();
        spawn_in(self.request.owner, async move {
            let result = client
                .write(move |app| social::topic_action(app, id, action))
                .await;
            if self.generation.get() != generation
                || b.shell.identity_epoch.get_untracked() != epoch
            {
                return;
            }
            self.topic_busy.set(false);
            if self.id.get() != Some(id) {
                return;
            }
            match result {
                Ok(()) => {
                    if let Some(prev) = self.data.get_untracked() {
                        let mut next = (*prev).clone();
                        match action {
                            TopicAction::Like(liked) if next.liked != liked => {
                                next.liked = liked;
                                next.likes = if liked {
                                    next.likes.saturating_add(1)
                                } else {
                                    next.likes.saturating_sub(1)
                                };
                            }
                            TopicAction::Favorite(favorite) => {
                                next.favorite = favorite;
                            }
                            _ => {}
                        }
                        self.data.set(Some(Rc::new(next)));
                    }
                    b.notify(match action {
                        TopicAction::Like(true) => "已点赞话题",
                        TopicAction::Like(false) => "已取消话题点赞",
                        TopicAction::Favorite(true) => "已收藏话题",
                        TopicAction::Favorite(false) => "已取消收藏话题",
                    });
                }
                Err(error) => b.notify(modals::dynamic_error(&error)),
            }
        });
    }

    pub(super) fn report_topic(self, b: Browser) {
        let Some(data) = self.data.get_untracked() else {
            return;
        };
        let url = social::topic_report_url(data.id, &data.title);
        b.shell.open_web(
            crate::features::web::WebRequest::bilibili(url.to_string())
                .title("举报话题")
                .on_error(move |msg| b.notify(msg.to_owned())),
        );
    }

    pub(super) fn topic_actions_row(self, b: Browser) -> View {
        let ctx = b.shell.ui_ctx;
        view().w_full().child(dynamic(move || {
            let data = self.data.get()?;
            let liked = data.liked;
            let favorite = data.favorite;
            let likes = data.likes;
            let topic_tag = Topic {
                id: data.id,
                name: data.title.clone(),
            };
            Some(
                view()
                    .test_id("topic-actions")
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap(px(tokens::space::XS))
                    .pb(px(6.))
                    .child(
                        crate::kit::controls::pill_button(
                            ctx,
                            Some(THUMB),
                            format!("{} {}", if liked { "已赞" } else { "点赞" }, number(likes)),
                            || false,
                            move || liked,
                            move || {
                                b.shell.note_touch_input();
                                self.toggle_topic_action(b, TopicAction::Like(!liked));
                            },
                        )
                        .test_id("topic-like"),
                    )
                    .child(
                        crate::kit::controls::pill_button(
                            ctx,
                            Some(STAR),
                            if favorite {
                                "已收藏"
                            } else {
                                "收藏话题"
                            },
                            || false,
                            move || favorite,
                            move || {
                                b.shell.note_touch_input();
                                self.toggle_topic_action(b, TopicAction::Favorite(!favorite));
                            },
                        )
                        .test_id("topic-favorite"),
                    )
                    .child(b.shell.caps.secure_storage.then(move || {
                        let tag = topic_tag.clone();
                        crate::kit::controls::pill_button(
                            ctx,
                            Some(EDIT),
                            "发布动态",
                            || false,
                            || false,
                            move || {
                                b.shell.note_touch_input();
                                self.open_compose(b, Some(tag.clone()));
                            },
                        )
                        .test_id("topic-compose")
                    }))
                    .child(
                        crate::kit::controls::pill_button(
                            ctx,
                            Some(SHIELD),
                            "举报话题",
                            || false,
                            || false,
                            move || {
                                b.shell.note_touch_input();
                                self.report_topic(b);
                            },
                        )
                        .test_id("topic-report"),
                    ),
            )
        }))
    }

    fn write_post<T: Send + 'static>(
        self,
        b: Browser,
        id: DynamicId,
        write: impl FnOnce(&app_core::Application) -> Result<T, RequestError> + Send + 'static,
        apply: impl FnOnce(T) + 'static,
    ) {
        if self
            .card_busy
            .with_untracked(|pending| pending.contains(&id))
        {
            return;
        }
        self.card_busy.update(|pending| {
            pending.insert(id);
        });
        let client = b.shell.client.get();
        let epoch = b.shell.identity_epoch.get_untracked();
        let generation = self.generation.get();
        let route = b.route.get_untracked();
        spawn_in(self.request.owner, async move {
            let result = client.write(write).await;
            if self.generation.get() != generation {
                return;
            }
            self.card_busy.update(|pending| {
                pending.remove(&id);
            });
            if b.shell.identity_epoch.get_untracked() != epoch || b.route.get_untracked() != route {
                return;
            }
            match result {
                Ok(value) => apply(value),
                Err(error) => b.notify(modals::dynamic_error(&error)),
            }
        });
    }

    pub(super) fn like_post(self, b: Browser, id: DynamicId, liked: bool) {
        if !b.shell.caps.secure_storage {
            b.notify("登录主账号后可点赞动态");
            return;
        }
        self.write_post(
            b,
            id,
            move |app| social::action(app, id, DynamicAction::Like(liked)),
            move |()| {
                update_row_post(b, id, |post| {
                    if post.stats.liked != liked {
                        post.stats.liked = liked;
                        post.stats.likes = if liked {
                            post.stats.likes.saturating_add(1)
                        } else {
                            post.stats.likes.saturating_sub(1)
                        };
                    }
                })
            },
        );
    }

    pub(super) fn set_post_access(
        self,
        b: Browser,
        id: DynamicId,
        access: app_core::dynamics::Access,
    ) {
        self.write_post(
            b,
            id,
            move |app| social::action(app, id, DynamicAction::Access(access)),
            move |()| {
                let private = access == app_core::dynamics::Access::Private;
                update_row_post(b, id, |post| post.private = private);
                b.notify(if private {
                    "已设为仅自己可见"
                } else {
                    "已设为所有人可见"
                });
            },
        );
    }

    pub(super) fn pin_post(self, b: Browser, id: DynamicId, pinned: bool) {
        self.write_post(
            b,
            id,
            move |app| social::action(app, id, DynamicAction::Pin(pinned)),
            move |()| {
                update_row_post(b, id, |post| post.pinned = pinned);
                b.notify(if pinned {
                    "已置顶动态"
                } else {
                    "已取消置顶"
                });
                b.fetch(Load::Refresh);
            },
        );
    }

    pub(super) fn toggle_reservation(
        self,
        b: Browser,
        post_id: DynamicId,
        reservation: Reservation,
    ) {
        if !b.shell.caps.secure_storage {
            b.notify("登录主账号后可预约直播");
            return;
        }
        let res_id = reservation.id;
        self.write_post(
            b,
            post_id,
            move |app| social::toggle_reservation(app, post_id, &reservation),
            move |update| {
                update_row_reservation(b, res_id, &update);
                b.notify("已更新直播预约状态");
            },
        );
    }

    pub(super) fn is_card_busy(self, id: DynamicId) -> bool {
        self.card_busy.with(|pending| pending.contains(&id))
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

    pub(super) fn view(self, b: Browser) -> View {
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
            .flex_none()
            .test_id("social-header")
            .border_b_1()
            .border_color(tokens::hairline)
            .child(when(
                move || self.data.with(Option::is_some),
                move || {
                    view()
                        .w_full()
                        .child(
                            text(subtitle)
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).meta)
                                })
                                .text_color(tokens::MUTED)
                                .number_of_lines(2)
                                .pl(move || px(b.left_inset() + tokens::space::LG))
                                .pr(move || {
                                    px(ctx.get().overscan_padding().right + tokens::space::LG)
                                })
                                .mt(px(5.))
                                .mb(px(6.))
                                .text_center()
                                .test_id("topic-description"),
                        )
                        .child(self.topic_actions_row(b))
                },
            ))
            .child(dynamic(move || {
                let Browse::Social(query) = b.route.get() else {
                    return None;
                };
                b.revision.get();
                b.count.get();
                let order = b.rows.with(|rows| rows.order.clone()).unwrap_or_default();
                let (tabs, current) = tabs(&query, &order, b.shell.caps.secure_storage);
                let folded = order.folded;
                Some(
                    view()
                        .child(
                            view()
                                .flex_row()
                                .justify_center()
                                .items_center()
                                .h(px(46.))
                                .pl(move || px(b.left_inset() + tokens::space::SM))
                                .pr(move || {
                                    px(ctx.get().overscan_padding().right + tokens::space::SM)
                                })
                                .gap(px(tokens::space::XS))
                                .child(ui_nsh_widgets::dynamics::category_bar(
                                    ctx,
                                    tabs.into_iter().map(|tab| tab.label).collect(),
                                    move || current,
                                    move |i| b.focused(Focus::Filter(i)),
                                    move |i| {
                                        b.shell.note_touch_input();
                                        activate(b, i);
                                    },
                                )),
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
            b.shell.caps.secure_storage,
        )
    })
}

fn swipe_topic(b: Browser, query: &Query, swipe: Swipe) {
    let Stream::Topic { sort, .. } = query.stream else {
        return;
    };
    let order = b.rows.with(|rows| rows.order.clone()).unwrap_or_default();
    let visible = if b.shell.family == UiFamily::Phone {
        order.sorts.len().min(3)
    } else {
        order.sorts.len()
    };
    let Some(current) = order
        .sorts
        .iter()
        .position(|item| Some(item.id) == sort.or(order.selected))
        .filter(|&index| index < visible)
    else {
        return;
    };
    if let Some(index) = swipe.adjacent(current, visible) {
        b.sort_topic(query.clone(), order.sorts[index].id, index);
    }
}

pub(super) fn swipe(b: Browser, query: &Query, swipe: Swipe) {
    if matches!(query.stream, Stream::Topic { .. }) {
        swipe_topic(b, query, swipe);
        return;
    }
    if b.shell.family == crate::policy::UiFamily::Phone {
        if let Some(current) = b.route.with_untracked(phone_index)
            && let Some(index) = swipe.adjacent(current, PHONE_FILTERS.len())
        {
            activate(b, index);
        }
        return;
    }
    if !b.shell.caps.secure_storage {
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
            && b.shell.caps.secure_storage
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
    let (buttons, _) = tabs(&q, &order, b.shell.caps.secure_storage);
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
                    if b.shell.caps.secure_storage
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
        Action::More => {
            b.social.modal.set(None);
            b.sheet.set(Some(Sheet::Social));
        }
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
        if self.shell.tv {
            self.go(tv_start());
            return;
        }
        if self.shell.family == crate::policy::UiFamily::Phone {
            if self
                .route
                .with_untracked(|r| timeline(r) || (!self.shell.caps.secure_storage && topics(r)))
            {
                return;
            }
            let last = self.tabs.with(|tabs| tabs.social.unwrap_or(Filter::All));
            self.go(start(self.shell.caps.secure_storage, last));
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
            self.go(start(self.shell.caps.secure_storage, filter));
        }
    }

    pub(super) fn search_topics(self, term: &str) {
        if self.shell.tv {
            return;
        }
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
    if let Some(modal) = b.social.modal.get_untracked() {
        let cb = modals::DynamicCallbacks {
            on_close: Rc::new(move || {
                b.social.modal.set(None);
                b.sheet.set(None);
            }),
            on_feedback: Rc::new(move |message| b.notify(message)),
            on_open_target: Rc::new(move |target| b.open(target)),
            on_published: Rc::new(move || b.fetch(Load::Refresh)),
            on_edited: Rc::new(move |_| b.fetch(Load::Refresh)),
            on_deleted: Rc::new(move |id| remove_row_post(b, id)),
        };
        return modals::render_modal(b.shell, modal, cb);
    }
    let Some(q) = b.route.with_untracked(|route| match route {
        Browse::Social(query) => Some(query.clone()),
        _ => None,
    }) else {
        return view();
    };
    let picker = Picker::for_shell(b.shell);
    let order = b.rows.with(|rows| rows.order.clone()).unwrap_or_default();
    picker.set(
        "话题排序",
        order
            .sorts
            .iter()
            .map(|s| Choice::new(s.label.clone(), "", Some(s.id) == order.selected))
            .collect(),
        None,
    );
    let close = move || b.sheet.set(None);
    let select = stored((q, order));
    let choose = move |i: usize| {
        close();
        select.with(|(q, order)| {
            if let Some(sort) = order.sorts.get(i) {
                b.sort_topic(q.clone(), sort.id, i.min(3));
            }
        });
    };
    menu(b.shell, picker, close, choose)
}

pub(super) fn post_menu(b: Browser, index: usize) -> View {
    #[derive(Clone, Copy)]
    enum Entry {
        Open,
        Reactions,
        Repost,
        ExportImage,
        Edit,
        Pin(bool),
        Access(app_core::dynamics::Access),
        Delete,
        Report,
        BlockAuthor,
        Author,
        Copy,
    }
    let close = move || b.sheet.set(None);
    let Some(post) = b
        .rows
        .with(|r| r.items.get(index).and_then(|c| c.post.clone()))
    else {
        return view();
    };
    let picker = Picker::for_shell(b.shell);
    let mut choices = Vec::new();
    let mut entries = Vec::new();
    let mut push = |entry: Entry, label: &str| {
        use crate::theme::icons::*;
        let icon = match entry {
            Entry::Open => SOCIAL,
            Entry::Reactions => THUMB,
            Entry::Repost => REPOST,
            Entry::ExportImage => MEDIA_IMAGE,
            Entry::Edit => EDIT,
            Entry::Pin(true) => MOVE_UP,
            Entry::Pin(false) => MOVE_DOWN,
            Entry::Access(app_core::dynamics::Access::Public) => EYE,
            Entry::Access(app_core::dynamics::Access::Private) => HIDDEN,
            Entry::Delete => ERASE,
            Entry::Report => FLAG,
            Entry::BlockAuthor => BLOCK,
            Entry::Author => PROFILE,
            Entry::Copy => LINK,
        };
        choices.push(Choice::new(label, "", false).icon(icon));
        entries.push(entry);
    };
    let dynamic_id = post.source.dynamic_id();
    let author = post.author.clone();
    let inline =
        b.shell.policy_untracked().is_phone() && post.folded.is_none() && dynamic_id.is_some();
    if !inline {
        push(Entry::Open, "查看动态");
    }
    if dynamic_id.is_some() {
        push(Entry::Reactions, "赞转名单");
        if !inline && b.shell.caps.secure_storage {
            push(Entry::Repost, "转发动态");
        }
        if b.shell.caps.media_export && post.post.is_some() {
            push(Entry::ExportImage, "保存为 PNG");
        }
        if post.owned && b.shell.caps.secure_storage {
            if post.post.is_some() {
                push(Entry::Edit, "编辑");
            }
            push(
                Entry::Pin(!post.pinned),
                if post.pinned {
                    "取消置顶"
                } else {
                    "置顶"
                },
            );
            push(
                Entry::Access(if post.private {
                    app_core::dynamics::Access::Public
                } else {
                    app_core::dynamics::Access::Private
                }),
                if post.private {
                    "设为所有人可见"
                } else {
                    "设为仅自己可见"
                },
            );
            push(Entry::Delete, "删除");
        } else if author.is_some() {
            if b.shell.caps.secure_storage {
                push(Entry::Report, "举报动态");
            }
            push(Entry::BlockAuthor, "屏蔽作者");
        }
    }
    if !inline && author.is_some() {
        push(Entry::Author, "作者主页");
    }
    if b.shell.caps.clipboard {
        push(Entry::Copy, "复制动态链接");
    }
    picker.set("动态", choices, None);
    let entries = stored(entries);
    let post = stored(post);
    menu(b.shell, picker, close, move |i| {
        let Some(entry) = entries.with(|list| list.get(i).copied()) else {
            close();
            return;
        };
        let snapshot = post.get();
        let source = snapshot.source;
        let id = source.dynamic_id();
        match entry {
            Entry::Open => {
                close();
                b.show(index);
            }
            Entry::Reactions => {
                if let Some(id) = id {
                    b.social.open_modal(
                        b,
                        modals::DynamicModal::Reactions {
                            id,
                            initial: social::ReactionKind::Likes,
                        },
                    );
                } else {
                    close();
                }
            }
            Entry::Repost => {
                if let Some(id) = id {
                    let author_name = snapshot
                        .author
                        .as_ref()
                        .map(|p| p.name.clone())
                        .unwrap_or_default();
                    let snippet = if !snapshot.title.is_empty() {
                        snapshot.title.clone()
                    } else {
                        snapshot.text.clone()
                    };
                    b.social.open_modal(
                        b,
                        modals::DynamicModal::Repost {
                            id,
                            author: author_name,
                            snippet,
                        },
                    );
                } else {
                    close();
                }
            }
            Entry::ExportImage => {
                close();
                if let Some(raw) = snapshot.post.clone() {
                    modals::export_long_image(b.shell, b.social.request.owner, raw, move |msg| {
                        b.notify(msg)
                    });
                }
            }
            Entry::Edit => {
                if let (Some(id), Some(raw)) = (id, snapshot.post.clone()) {
                    b.social.open_modal(
                        b,
                        modals::DynamicModal::Compose {
                            edit: Some((id, raw)),
                            initial_topic: None,
                        },
                    );
                } else {
                    close();
                }
            }
            Entry::Pin(pinned) => {
                close();
                if let Some(id) = id {
                    b.social.pin_post(b, id, pinned);
                }
            }
            Entry::Access(access) => {
                close();
                if let Some(id) = id {
                    b.social.set_post_access(b, id, access);
                }
            }
            Entry::Delete => {
                if let Some(id) = id {
                    b.social
                        .open_modal(b, modals::DynamicModal::DeleteConfirm { id });
                } else {
                    close();
                }
            }
            Entry::Report => {
                if let (Some(id), Some(person)) = (id, snapshot.author.as_ref()) {
                    b.social.open_modal(
                        b,
                        modals::DynamicModal::Report {
                            id,
                            author: person.id,
                            author_name: person.name.clone(),
                        },
                    );
                } else {
                    close();
                }
            }
            Entry::BlockAuthor => {
                close();
                if let Some(person) = &snapshot.author {
                    let uid = person.id;
                    let name = person.name.clone();
                    b.shell.change_block(
                        b.shell.owner,
                        crate::library::CreatorChange {
                            scope: nsh_client::blocks::Scope::Local,
                            uid,
                            hidden: true,
                        },
                        None,
                        move |result| match result {
                            Ok(()) => {
                                b.notify(format!("已屏蔽 {name}"));
                                b.fetch(Load::Refresh);
                            }
                            Err(_) => b.notify("屏蔽作者失败，请重试"),
                        },
                    );
                }
            }
            Entry::Author => {
                close();
                if let Some(person) = &snapshot.author {
                    b.open(Target::Creator(person.id.into()));
                }
            }
            Entry::Copy => {
                close();
                if b.shell.caps.clipboard {
                    b.copy(source.url().to_string());
                }
            }
        }
    })
}

fn update_row_post(b: Browser, id: DynamicId, update: impl Fn(&mut PostPreview)) {
    let mut changed = false;
    b.rows.with(|rows| {
        for item in &mut rows.items {
            if item.post.as_ref().and_then(|p| p.source.dynamic_id()) == Some(id) {
                let mut card = (**item).clone();
                if let Some(prev) = &card.post {
                    let mut next = (**prev).clone();
                    update(&mut next);
                    card.post = Some(std::sync::Arc::new(next));
                    *item = Rc::new(card);
                    changed = true;
                }
            }
        }
    });
    if changed {
        b.revision.update(|r| *r = r.wrapping_add(1));
    }
}

fn update_row_reservation(
    b: Browser,
    reservation_id: NonZeroU64,
    update: &app_core::dynamics::ReservationUpdate,
) {
    fn patch_preview(
        preview: &mut PostPreview,
        reservation_id: NonZeroU64,
        update: &app_core::dynamics::ReservationUpdate,
    ) -> bool {
        let mut changed = false;
        if let Some(res) = preview.reservation.as_mut()
            && res.id == reservation_id
        {
            social::apply_reservation_update(res, update);
            changed = true;
        }
        if let Some(orig) = preview.original.as_deref_mut() {
            changed |= patch_preview(orig, reservation_id, update);
        }
        changed
    }
    let mut changed = false;
    b.rows.with(|rows| {
        for item in &mut rows.items {
            if let Some(prev) = &item.post {
                let mut next = (**prev).clone();
                if patch_preview(&mut next, reservation_id, update) {
                    let mut card = (**item).clone();
                    card.post = Some(std::sync::Arc::new(next));
                    *item = Rc::new(card);
                    changed = true;
                }
            }
        }
    });
    if changed {
        b.revision.update(|r| *r = r.wrapping_add(1));
    }
}

fn remove_row_post(b: Browser, id: DynamicId) {
    let before = b.rows.with(|rows| rows.items.len());
    let key = nsh_client::article::Source::post(id).key();
    let after = b.rows.with(|rows| {
        rows.items
            .retain(|item| item.post.as_ref().and_then(|p| p.source.dynamic_id()) != Some(id));
        rows.keys.remove(&key);
        rows.items.len()
    });
    if after != before {
        b.count.set(after);
        b.revision.update(|r| *r = r.wrapping_add(1));
    }
}

fn menu(
    shell: Shell,
    picker: Picker,
    close: impl Fn() + Copy + 'static,
    choose: impl Fn(usize) + Copy + 'static,
) -> View {
    on_back_press(move || {
        close();
        true
    });
    shell.on_key(move |key| {
        picker.key(key, close, choose);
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
            reset_account(&Browse::Social(q.clone()), true, false)
                .as_ref()
                .and_then(phone_index),
            Some(0)
        );
        assert!(
            matches!(reset_account(&Browse::Social(q.clone()), false, false), Some(Browse::Social(q)) if q.stream.directory())
        );
        assert!(
            matches!(reset_account(&Browse::Social(q.clone()), false, true), Some(Browse::Social(q)) if q.video_only && q.stream == Stream::Timeline(Filter::Video))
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

    #[test]
    fn restrict_tv_forces_followed_and_timeline_streams_to_video_only() {
        let mut followed = Link::Following(NonZeroU64::MIN).query("UP".into());
        assert!(posts(&Browse::Social(followed.clone())));
        restrict_tv(&mut followed);
        assert!(followed.video_only);
        assert!(!posts(&Browse::Social(followed)));

        let mut timeline = Query::from(Stream::Timeline(Filter::All));
        restrict_tv(&mut timeline);
        assert!(timeline.stream == Stream::Timeline(Filter::Video));
        assert!(timeline.video_only);
        assert!(!posts(&Browse::Social(timeline)));

        let mut authors = Query::from(Stream::Authors);
        restrict_tv(&mut authors);
        assert!(authors.stream == Stream::Authors);
        assert!(!authors.video_only);
    }

    #[test]
    fn tablet_large_geometry_keeps_total_width_continuous_across_column_threshold() {
        let ctx = crate::policy::UiContext::from_metrics(
            crate::policy::DeviceKind::Handheld,
            crate::policy::InputMode::Touch,
            Size {
                width: px(1400.),
                height: px(900.),
            },
            Default::default(),
            Some(800.),
        );
        for target in [748., 950., 1050., 1200.] {
            let mut geo =
                Geometry::from_policy(ctx, false, 5, ui_model::grid::CardDensity::Standard);
            geo.width = 1400.;
            large_geometry(&mut geo, ctx, true, Some(target));
            let content = geo.columns as f32 * geo.width
                + (geo.columns.saturating_sub(1)) as f32 * geo.spacing;
            assert!(
                (content - target).abs() < 0.01,
                "target={target}: content={content}, geo={geo:?}"
            );
            assert!(
                (geo.margin * 2. + content - 1400.).abs() < 0.01,
                "target={target}: margin={}, content={content}",
                geo.margin
            );
        }
    }
}
