use app_core::{
    accounts::Purpose,
    dynamics::{Person, Source},
    links::SpaceLink,
};
use gpui_kit::{
    Context, Div, ElementId,
    assets::IconName,
    component::{
        Icon, Selectable, Sizable,
        button::{Button, ButtonVariants},
        scroll::ScrollableMask,
    },
    div,
    prelude::*,
    px, rgb,
};

use crate::{OpenSpace, ui};

use super::super::{DynamicsView, feed::Feed};

const AVATAR_SIZE: f32 = 22.;

impl DynamicsView {
    pub(super) fn followed_picker(&self, feed: &Feed, cx: &Context<Self>) -> Div {
        let followed = &feed.followed;
        let scroll = &feed.followed_scroll;
        let source = feed.active.listing.source;
        let rail = div()
            .id("dynamic-followed-rail")
            .flex()
            .size_full()
            .min_w_0()
            .items_center()
            .gap_1()
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(scroll)
            .children(followed.rows.iter().map(|author| {
                let person = &author.person;
                let id = person.id;
                let label = if author.has_update {
                    format!("{}，有新动态", person.name)
                } else {
                    person.name.clone()
                };
                self.followed_chip(format!("dynamic-up-{id}"), source == Source::Followed(id))
                    .accessibility_label(label)
                    .tooltip(person.name.clone())
                    .child(self.followed_identity(person, author.has_update))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.choose_followed_author(Some(id), cx);
                    }))
            }))
            .children(followed.error.as_ref().map(|error| {
                let append = error.append;
                let message = error.error.to_string();
                let retry = if error.error.needs_sign_in() {
                    crate::account_view::login_button(
                        "dynamic-up-login",
                        Purpose::Main,
                        cx,
                        move |view, _, cx| view.load_followed(append, cx),
                    )
                    .secondary()
                    .into_any_element()
                } else {
                    Button::new("dynamic-up-retry")
                        .ghost()
                        .small()
                        .label("重试")
                        .tooltip(message.clone())
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.load_followed(append, cx);
                        }))
                        .into_any_element()
                };
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .child(self.muted(message).max_w(px(160.)).truncate())
                    .child(retry)
            }))
            .when(followed.request.is_some(), |rail| {
                rail.child(self.muted("正在加载关注列表…").flex_none())
            })
            .when(
                followed.loaded
                    && followed.rows.is_empty()
                    && followed.request.is_none()
                    && followed.error.is_none(),
                |rail| rail.child(self.muted("关注列表为空").flex_none()),
            )
            .when(
                followed.next.is_some() && followed.request.is_none() && followed.error.is_none(),
                |rail| {
                    rail.child(
                        chevron_button("dynamic-more-up", "更多")
                            .on_click(cx.listener(|view, _, _, cx| view.load_followed(true, cx))),
                    )
                },
            );

        followed_row()
            .child(
                self.followed_chip("dynamic-all-followed", source == Source::All)
                    .label("全部")
                    .on_click(cx.listener(|view, _, _, cx| view.choose_followed_author(None, cx))),
            )
            .child(
                div()
                    .id("dynamic-followed-scroll")
                    .relative()
                    .h_full()
                    .min_w_0()
                    .flex_1()
                    .child(rail)
                    .child(ScrollableMask::vertical_wheel(scroll))
                    .on_scroll({
                        let scroll = scroll.clone();
                        move |event, window, cx| {
                            let delta = event.delta.pixel_delta(window.line_height());
                            if event.delta.precise()
                                && !event.source.is_trackpad()
                                && delta.x == px(0.)
                                && ui::browse::scroll_by(&scroll, delta.y, window)
                            {
                                cx.stop_propagation();
                            }
                        }
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(1.))
                    .h_4()
                    .bg(rgb(self.palette.border)),
            )
            .child(
                Button::new("dynamic-mine")
                    .ghost()
                    .small()
                    .label("我的动态")
                    .on_click(cx.listener(|view, _, _, cx| view.own_posts(cx))),
            )
    }

    pub(super) fn followed_context(&self, person: &Person, cx: &Context<Self>) -> Div {
        let id = person.id;
        followed_row()
            .child(self.followed_identity(person, false))
            .child(
                chevron_button("dynamic-followed-space", "进入主页").on_click(
                    move |_, window, cx| {
                        window.dispatch_action(Box::new(OpenSpace(SpaceLink::home(id))), cx);
                    },
                ),
            )
            .child(
                Button::new("dynamic-followed-return")
                    .ghost()
                    .small()
                    .label("全部动态")
                    .on_click(cx.listener(|view, _, _, cx| view.choose_followed_author(None, cx))),
            )
    }

    fn followed_chip(&self, id: impl Into<ElementId>, selected: bool) -> Button {
        Button::new(id)
            .ghost()
            .small()
            .h(px(30.))
            .px_2()
            .rounded(px(15.))
            .cursor_pointer()
            .selected(selected)
            .toggled(selected)
            .bg(rgb(self.palette.hover).opacity(0.55))
            .when(selected, |button| {
                button
                    .bg(rgb(self.palette.selection))
                    .text_color(rgb(self.palette.accent))
            })
    }

    fn followed_identity(&self, person: &Person, has_update: bool) -> Div {
        let avatar = div()
            .relative()
            .size(px(AVATAR_SIZE))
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
                    .bg(rgb(self.palette.surface))
                    .text_color(rgb(self.palette.muted))
                    .child(Icon::new(IconName::User).size(px(14.)))
            })
            .when(has_update, |avatar| {
                avatar.child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .size(px(6.))
                        .rounded_full()
                        .bg(rgb(self.palette.accent)),
                )
            });
        div()
            .flex()
            .items_center()
            .min_w_0()
            .gap_1p5()
            .child(avatar)
            .child(
                div()
                    .min_w_0()
                    .max_w(px(120.))
                    .truncate()
                    .child(person.name.clone()),
            )
    }
}

fn followed_row() -> Div {
    div()
        .flex()
        .w_full()
        .min_w_0()
        .h(px(40.))
        .items_center()
        .gap_2()
}

fn chevron_button(id: &'static str, label: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .label(label)
        .child(Icon::new(IconName::ChevronRight).size(px(12.)))
}
