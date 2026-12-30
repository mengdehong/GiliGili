use app_core::{
    accounts::Purpose,
    dynamics::{FollowedAuthor, Source},
};
use gpui_kit::{
    Context, Div, ElementId,
    base::h_virtual_list,
    size,
    assets::IconName,
    component::{
        Icon, Selectable, Sizable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    px, rgb,
};

use ui_kit::ui;

use super::super::{Body, DynamicsEvent, DynamicsView, feed::Feed};

const AVATAR_SIZE: f32 = 22.;

impl DynamicsView {
    pub(super) fn followed_rail(&self, feed: &Feed, cx: &Context<Self>) -> Div {
        let followed = &feed.followed;
        let scroll = &feed.followed_scroll;
        let sizes = feed.followed_sizes.get_or_init(|| {
            let sizes = followed
                .rows
                .iter()
                .map(|author| {
                    let units = author
                        .person
                        .name
                        .chars()
                        .take(18)
                        .map(|c| if c.is_ascii() { 7. } else { 14. })
                        .sum::<f32>();
                    let badge = if author.room.is_some() { 48. } else { 0. };
                    size(px((54. + units.min(120.) + badge) * self.scale), px(30. * self.scale))
                })
                .collect::<Vec<_>>();
            std::rc::Rc::new(sizes)
        });
        let rail =
            h_virtual_list(cx.entity(), "dynamic-followed-rail", sizes.clone(), |view, range, _, cx| {
                let Body::Feed(feed) = &view.body else {
                    return Vec::new();
                };
                let source = feed.active.listing.source;
                range
                    .filter_map(|index| {
                        let author = feed.followed.rows.get(index)?;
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
                            .followed_chip(format!("dynamic-up-{id}"), source == Source::Followed(id))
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

        followed_row()
            .child(
                self.followed_chip("dynamic-all-followed", feed.active.listing.source == Source::All)
                    .label("全部")
                    .on_click(cx.listener(|view, _, _, cx| view.choose_followed_author(None, cx))),
            )
            .child(ui::browse::with_horizontal_wheel(
                div()
                    .id("dynamic-followed-scroll")
                    .relative()
                    .h_full()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .child(rail),
                scroll,
            ))
            .child(self.followed_status(feed, cx))
            .child(div().flex_none().w(px(1.)).h_4().bg(self.palette.panel_border()))
            .child(
                Button::new("dynamic-mine")
                    .ghost()
                    .small()
                    .label("我的动态")
                    .on_click(cx.listener(|view, _, _, cx| view.own_posts(cx))),
            )
    }

    fn followed_status(&self, feed: &Feed, cx: &Context<Self>) -> Div {
        let followed = &feed.followed;
        div()
            .flex()
            .items_center()
            .min_w_0()
            .children(followed.error.as_ref().map(|error| {
                let append = error.append;
                let message = error.error.to_string();
                let retry = if error.error.needs_sign_in() {
                    ui_account::login_button(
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
                    .child(self.muted(message).max_w(ui::rem(160.)).truncate())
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
        div()
            .flex()
            .items_center()
            .min_w_0()
            .gap_1p5()
            .child(avatar)
            .child(
                div()
                    .min_w_0()
                    .max_w(ui::rem(120.))
                    .truncate()
                    .child(person.name.clone()),
            )
            .when(author.room.is_some(), |row| {
                row.child(ui::badge(self.palette, "直播中", Some(self.palette.danger), false))
            })
    }
}

fn followed_row() -> Div {
    div().flex().w_full().min_w_0().h(ui::rem(40.)).items_center().gap_2()
}

fn chevron_button(id: &'static str, label: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .label(label)
        .child(Icon::new(IconName::ChevronRight).size(ui::rem(12.)))
}
