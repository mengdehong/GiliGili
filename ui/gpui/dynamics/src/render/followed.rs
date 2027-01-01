use app_core::{
    RequestError,
    accounts::Purpose,
    dynamics::{FollowedAuthor, Source},
};
use gpui_kit::{
    Context, Div, ElementId, Stateful,
    base::h_virtual_list,
    size,
    assets::IconName,
    component::{
        Disableable, Icon, Selectable, Sizable,
        spinner::Spinner,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    px, rgb,
};

use ui_kit::ui;

use super::super::{
    Body, DynamicsEvent, DynamicsView, PageError,
    feed::{Feed, PortalRequest},
};

const AVATAR_SIZE: f32 = 22.;

#[derive(Clone, Copy)]
enum RailRetry {
    Authors(PortalRequest),
    More,
}

impl RailRetry {
    fn run(self, view: &mut DynamicsView, cx: &mut Context<DynamicsView>) {
        match self {
            Self::Authors(request) => view.request_portal(request, cx),
            Self::More => view.more_followed(cx),
        }
    }
}

impl DynamicsView {
    pub(super) fn followed_rail(&self, feed: &Feed, cx: &Context<Self>) -> Div {
        let authors = followed_row()
            .child(
                self.followed_chip("dynamic-all-followed", feed.active.listing.source == Source::All)
                    .label("全部")
                    .on_click(cx.listener(|view, _, _, cx| view.choose_followed_author(None, cx))),
            )
            .when(!feed.followed.rows.is_empty(), |row| {
                row.child(self.author_strip(feed, false, cx))
            })
            .child(self.followed_status(feed, cx))
            .when(feed.followed.rows.is_empty(), |row| row.child(div().flex_1()))
            .child(div().flex_none().w(px(1.)).h_4().bg(self.palette.panel_border()))
            .child(
                Button::new("dynamic-mine")
                    .ghost()
                    .small()
                    .label("我的动态")
                    .on_click(cx.listener(|view, _, _, cx| view.own_posts(cx))),
            );
        div()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .child(authors)
            .when(feed.live.is_visible(), |rails| {
                rails.child(
                    followed_row()
                        .child(ui::badge(self.palette, "直播中", Some(self.palette.danger), false))
                        .child(self.author_strip(feed, true, cx)),
                )
            })
    }

    fn author_strip(&self, feed: &Feed, live: bool, cx: &Context<Self>) -> Stateful<Div> {
        let (authors, layout, rail_id, scroll_id) = if live {
            (&feed.live.rows, &feed.live.rail, "dynamic-live-rail", "dynamic-live-scroll")
        } else {
            (
                &feed.followed.rows,
                &feed.followed_rail,
                "dynamic-followed-rail",
                "dynamic-followed-scroll",
            )
        };
        let scroll = &layout.scroll;
        let sizes = layout.sizes.get_or_init(|| {
            let sizes = authors
                .iter()
                .map(|author| {
                    let units = author
                        .person
                        .name
                        .chars()
                        .take(18)
                        .map(|c| if c.is_ascii() { 7. } else { 14. })
                        .sum::<f32>();
                    size(px((54. + units.min(120.)) * self.scale), px(30. * self.scale))
                })
                .collect::<Vec<_>>();
            std::rc::Rc::new(sizes)
        });
        let rail = h_virtual_list(cx.entity(), rail_id, sizes.clone(), move |view, range, _, cx| {
            let Body::Feed(feed) = &view.body else {
                return Vec::new();
            };
            let authors = if live {
                &feed.live.rows
            } else {
                &feed.followed.rows
            };
            let source = feed.active.listing.source;
            range
                .filter_map(|index| {
                    let author = authors.get(index)?;
                    let person = &author.person;
                    let id = person.id;
                    let room = author.room;
                    let label = if room.is_some() {
                        format!("{}，直播中，进入直播间", person.name)
                    } else if author.has_update {
                        format!("{}，有新动态", person.name)
                    } else {
                        person.name.clone()
                    };
                    let chip = view
                        .followed_chip(
                            format!("{rail_id}-{id}"),
                            !live && source == Source::Followed(id),
                        )
                        .accessibility_label(label.clone())
                        .tooltip(label)
                        .child(view.followed_identity(author))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Some(room) = room {
                                cx.emit(DynamicsEvent::Live(room));
                            } else {
                                view.choose_followed_author(Some(id), cx);
                            }
                        }));
                    Some(div().w_full().min_w_0().pr_1().child(chip.max_w_full()))
                })
                .collect()
        })
        .track_scroll(scroll)
        .h(ui::rem(30.))
        .w_full();

        ui::browse::with_horizontal_wheel(
            div()
                .id(scroll_id)
                .relative()
                .h_full()
                .min_w_0()
                .flex_1()
                .flex()
                .items_center()
                .child(rail),
            scroll,
        )
    }

    fn followed_status(&self, feed: &Feed, cx: &Context<Self>) -> Div {
        let followed = &feed.followed;
        let mut status = div().flex().items_center().min_w_0().gap_1();
        if followed.rows.is_empty() {
            if feed.loading_followed_head() {
                status = status.child(loading_button("dynamic-up-retry", "正在加载关注列表"));
            } else if let Some((error, request)) = feed.portal_retry() {
                status = status.child(self.rail_error(RailRetry::Authors(request), error, cx));
            } else if let Some(error) = &followed.error {
                return status.child(self.rail_error(RailRetry::More, &error.error, cx));
            } else if followed.loaded && followed.next.is_none() {
                status = status.child(self.muted("关注列表为空").flex_none());
            }
        }

        if feed.can_load_more_followed() {
            let needs_login = followed.error.as_ref().is_some_and(|error| error.error.needs_sign_in());
            status = status.child(
                more_button()
                    .when_some(more_tooltip(followed.error.as_ref()), |button, hint| {
                        button.tooltip(hint)
                    })
                    .child(Icon::new(IconName::ChevronRight).size(ui::rem(12.)))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if needs_login {
                            view.sign_in_then(window, cx, Self::more_followed);
                        } else {
                            view.more_followed(cx);
                        }
                    })),
            );
        } else if followed.request.is_some() {
            status = status.child(
                more_button()
                    .disabled(true)
                    .accessibility_label("正在加载更多关注的 UP 主")
                    .child(Spinner::new().icon(IconName::RefreshCw).with_size(px(14. * self.scale))),
            );
        }
        status
    }

    fn rail_error(&self, retry: RailRetry, error: &RequestError, cx: &Context<Self>) -> Div {
        let (id, message, action) = match retry {
            RailRetry::Authors(_) => ("dynamic-up-retry", "关注列表加载失败", "重新加载关注列表"),
            RailRetry::More => ("dynamic-more-up", "加载更多失败", "重新加载更多关注的 UP 主"),
        };
        let row = div()
            .flex()
            .items_center()
            .min_w_0()
            .gap_1()
            .child(self.muted(message).truncate());
        if error.needs_sign_in() {
            return row.child(
                ui_account::login_button(id, Purpose::Main, cx, move |view, _, cx| retry.run(view, cx))
                    .secondary(),
            );
        }
        row.child(
            Button::new(id)
                .ghost()
                .small()
                .icon(IconName::RefreshCw)
                .accessibility_label(action)
                .tooltip(format!("{message}，点击重试\n{error}"))
                .on_click(cx.listener(move |view, _, _, cx| retry.run(view, cx))),
        )
    }

    fn followed_chip(&self, id: impl Into<ElementId>, selected: bool) -> Button {
        Button::new(id)
            .ghost()
            .small()
            .h(ui::rem(30.))
            .px_2()
            .rounded(px(15. * self.scale))
            .cursor_pointer()
            .selected(selected)
            .toggled(selected)
            .bg(self.palette.subtle_fill().opacity(0.55))
            .when(selected, |button| {
                button
                    .bg(self.palette.selection_fill())
                    .text_color(rgb(self.palette.selection_ink()))
            })
    }

    fn followed_identity(&self, author: &FollowedAuthor) -> Div {
        let person = &author.person;
        let avatar = div()
            .relative()
            .size(ui::rem(AVATAR_SIZE))
            .flex_none()
            .child(if person.avatar.is_some() {
                ui::avatar(person.avatar.as_ref())
            } else {
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(self.palette.surface_fill())
                    .text_color(rgb(self.palette.muted))
                    .child(Icon::new(IconName::User).size(ui::rem(14.)))
            })
            .when(author.room.is_none() && author.has_update, |avatar| {
                avatar.child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .size(ui::rem(6.))
                        .rounded_full()
                        .bg(rgb(self.palette.primary_fill())),
                )
            });
        div().flex().items_center().min_w_0().gap_1p5().child(avatar).child(
            div()
                .min_w_0()
                .max_w(ui::rem(120.))
                .truncate()
                .child(person.name.clone()),
        )
    }
}

fn followed_row() -> Div {
    div().flex().w_full().min_w_0().h(ui::rem(40.)).items_center().gap_2()
}

fn more_button() -> Button {
    Button::new("dynamic-more-up").ghost().small().label("更多")
}

fn more_tooltip(error: Option<&PageError>) -> Option<&'static str> {
    let error = error.filter(|error| error.append)?;
    Some(if error.error.needs_sign_in() {
        "请重新登录后继续加载"
    } else {
        "加载失败，点击重试"
    })
}

fn loading_button(id: &'static str, label: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .icon(IconName::RefreshCw)
        .loading_icon(IconName::RefreshCw)
        .loading(true)
        .accessibility_label(label)
        .tooltip(label)
}
