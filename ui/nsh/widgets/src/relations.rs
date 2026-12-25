use crate::{
    UserCard,
    controls::selection,
    focus::{focus_chrome, reveal_focused},
    icons::*,
    tokens::{self, ControlContext},
};
use nsh_core::prelude::*;
use std::num::NonZeroU64;
#[derive(Clone, PartialEq)]
pub struct Author {
    pub id: NonZeroU64,
    pub name: String,
    pub avatar: Option<String>,
    pub room: Option<NonZeroU64>,
    pub has_update: bool,
}
pub fn following_strip(
    ctx: Memo<impl ControlContext>,
    large: bool,
    authors: &[Author],
    selected: Option<NonZeroU64>,
    focus: impl Fn(usize) -> bool + Copy + 'static,
    press: impl Fn(usize) + Copy + 'static,
) -> View {
    if !large {
        return view().w_full().h(px(82.)).child(
            scroll()
                .horizontal()
                .scrollbar(false)
                .w_full()
                .h(px(82.))
                .test_id("following-strip")
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .px(px(tokens::space::SM))
                        .children((0..=authors.len() + 1).map(move |index| {
                            let person = index.checked_sub(1).and_then(|i| authors.get(i));
                            let active = if index == 0 {
                                selected.is_none()
                            } else {
                                person.is_some_and(|a| Some(a.id) == selected)
                            };
                            let live = person.is_some_and(|a| a.room.is_some());
                            let update = person.is_some_and(|a| a.has_update);
                            let name = person.map_or_else(
                                || {
                                    if index == 0 {
                                        "全部".to_owned()
                                    } else {
                                        "全部关注".to_owned()
                                    }
                                },
                                |a| a.name.clone(),
                            );
                            let focused = move || focus(index);
                            let face = view()
                                .size(px(46.))
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .border(px(2.))
                                .border_color(if live {
                                    tokens::ACCENT.rgba()
                                } else if active {
                                    tokens::INK.rgba().opacity(0.38)
                                } else {
                                    tokens::transparent()
                                })
                                .child(if let Some(author) = person {
                                    UserCard::avatar(author.avatar.clone(), 38.).into_element()
                                } else {
                                    icon(LIST, 23., || tokens::MUTED.rgba()).into_element()
                                })
                                .children(live.then(|| {
                                    view()
                                        .absolute()
                                        .bottom(px(-3.))
                                        .bg(tokens::ACCENT)
                                        .rounded(px(tokens::radius::SM))
                                        .px(px(4.))
                                        .child(
                                            text("直播中")
                                                .text_size(px(10.))
                                                .text_color(rgb(0xffffff)),
                                        )
                                }))
                                .children((!live && update).then(|| {
                                    view()
                                        .absolute()
                                        .right(px(0.))
                                        .top(px(0.))
                                        .size(px(7.))
                                        .rounded_full()
                                        .bg(rgb(0xe65360))
                                }));
                            let base = view()
                                .w(px(66.))
                                .h(px(78.))
                                .items_center()
                                .justify_center()
                                .gap(px(5.))
                                .test_id(&format!("following-{index}"))
                                .element_ref(&reveal_focused(ctx, focused))
                                .role(AccessibilityRole::Button)
                                .label(if live {
                                    format!("{name}，直播中")
                                } else if update {
                                    format!("{name}，有新动态")
                                } else {
                                    name.clone()
                                })
                                .accessibility_state(move || selection(active || focused()))
                                .on_press(move || {
                                    press(index);
                                })
                                .child(face)
                                .child(
                                    text(name)
                                        .text_size(px(12.))
                                        .text_color(if active {
                                            tokens::INK
                                        } else {
                                            tokens::MUTED
                                        })
                                        .number_of_lines(1)
                                        .max_w(px(62.)),
                                );
                            focus_chrome(base, ctx, focused, || false, tokens::radius::SM)
                        })),
                ),
        );
    }
    let scale = ctx.get().controls().typography;
    let chip = move |i: usize, name: String, person: Option<&Author>, active: bool| {
        let focused = move || focus(i);
        let base = view()
            .test_id(&format!("following-{i}"))
            .h(px(
                if ctx.get_untracked().controls().layout == tokens::ControlLayout::Tv {
                    40.
                } else {
                    36.
                },
            ))
            .flex_none()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .px(px(10.))
            .element_ref(&reveal_focused(ctx, focused))
            .role(AccessibilityRole::Button)
            .label(name.clone())
            .accessibility_state(move || selection(active || focused()))
            .on_press(move || {
                press(i);
            })
            .child(person.map(|person| {
                view()
                    .child(UserCard::avatar(person.avatar.clone(), scale.body * 1.55))
                    .child(person.has_update.then(|| {
                        view()
                            .absolute()
                            .top_0()
                            .right_0()
                            .size(px(7.))
                            .rounded_full()
                            .bg(rgb(0xe65360))
                    }))
            }))
            .child(
                text(name)
                    .max_w(px(132.))
                    .number_of_lines(1)
                    .text_color(tokens::INK)
                    .text_size(px(scale.label)),
            );
        focus_chrome(
            base.when(active, |v| v.bg(tokens::RAISED)),
            ctx,
            focused,
            || false,
            tokens::radius::SM,
        )
    };
    view()
        .test_id("following-strip")
        .px(px(12.))
        .h(px(52.))
        .flex_row()
        .items_center()
        .gap(px(4.))
        .child(chip(0, "全部动态".into(), None, selected.is_none()))
        .child(
            view()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .mr(px(10.))
                .child(
                    scroll()
                        .horizontal()
                        .w_full()
                        .min_w_0()
                        .scrollbar(false)
                        .child(view().flex_row().gap(px(6.)).children(
                            authors.iter().enumerate().map(|(i, author)| {
                                chip(
                                    i + 1,
                                    author.name.clone(),
                                    Some(author),
                                    selected == Some(author.id),
                                )
                            }),
                        )),
                )
                .child(
                    view()
                        .absolute()
                        .right_0()
                        .top_0()
                        .bottom_0()
                        .w(px(32.))
                        .pointer_events(PointerEvents::None)
                        .bg_linear_to_r()
                        .gradient_from(move || tokens::BG.rgba().opacity(0.))
                        .gradient_to(move || tokens::BG.rgba()),
                ),
        )
        .child(chip(authors.len() + 1, "更多".into(), None, false))
        .child(view().w(px(1.)).h(px(16.)).bg(tokens::hairline))
        .child(chip(authors.len() + 2, "我的动态".into(), None, false))
}

#[derive(Clone, Copy, PartialEq)]
pub enum ConnectionAction {
    Follow,
    Unfollow,
}
pub fn follow_button(
    ctx: Memo<impl ControlContext>,
    following: impl Fn() -> bool + Copy + 'static,
    busy: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    press: impl Fn(ConnectionAction) + 'static,
) -> View {
    UserCard::follow_button(ctx, following, busy, enabled, move || {
        press(if following() {
            ConnectionAction::Unfollow
        } else {
            ConnectionAction::Follow
        })
    })
}

pub fn profile_field(title: &'static str) -> View {
    view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .px(px(14.))
        .py(px(8.))
        .child(
            text(title)
                .number_of_lines(1)
                .text_color(tokens::INK)
                .text_size(px(14.))
                .w(px(68.)),
        )
}
pub fn record(title: String, details: String) -> View {
    view()
        .w_full()
        .p(px(12.))
        .border_b_1()
        .border_color(tokens::hairline)
        .min_w_0()
        .gap(px(4.))
        .child(text(title).text_color(tokens::INK).text_size(px(14.)))
        .child(
            (!details.is_empty())
                .then(|| text(details).text_color(tokens::MUTED).text_size(px(13.))),
        )
}
