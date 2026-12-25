use crate::{
    controls::{self, ButtonVariant, button},
    tabs::{ScrollableTabs, TabItem},
    tokens::{self, ControlContext, ControlLayout},
};
use nsh_core::prelude::*;

mod editor;
pub use editor::*;
mod panel;
pub use panel::*;
mod form;
pub use form::*;
mod preview;
pub use preview::*;
#[cfg(test)]
mod tests;

pub const WIDTH: f32 = 800.;

pub fn destination(index: usize, delta: isize, len: usize) -> Option<usize> {
    index
        .checked_add_signed(delta)
        .filter(|&to| index < len && to < len)
}

pub fn neighbor<T: Copy + Eq>(items: &[T], current: T, key: &str) -> Option<T> {
    let index = items.iter().position(|item| *item == current)?;
    let next = match key {
        "up" | "left" => index.checked_sub(1)?,
        "pageUp" => index.saturating_sub(4),
        "pageDown" => (index + 4).min(items.len() - 1),
        "down" => (index + 1).min(items.len() - 1),
        "right" => index + 1,
        _ => return None,
    };
    items.get(next).copied()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tab {
    pub id: &'static str,
    pub label: &'static str,
}

pub fn navigation(
    items: Vec<Tab>,
    selected: impl Fn() -> usize + Copy + 'static,
    choose: impl Fn(usize) + Copy + 'static,
) -> View {
    let count = items.len();
    let cursor = stored(selected());
    effect(move || {
        cursor.replace(selected());
    });
    let activate = move |i| {
        cursor.replace(i);
        choose(i);
    };
    view()
        .w_full()
        .flex_row()
        .gap(px(18.))
        .border_b_1()
        .border_color(tokens::BORDER)
        .focusable(true)
        .on_key_down(move |event: &KeyEvent| {
            let next = match event.key.as_str() {
                "ArrowRight" => destination(cursor.get(), 1, count),
                "ArrowLeft" => destination(cursor.get(), -1, count),
                "Home" if count > 0 => Some(0),
                "End" => count.checked_sub(1),
                _ => None,
            };
            if let Some(next) = next {
                activate(next);
            }
        })
        .children(items.into_iter().enumerate().map(move |(i, tab)| {
            let active = move || selected() == i;
            view()
                .h(px(31.))
                .justify_center()
                .role(AccessibilityRole::Tab)
                .test_id(tab.id)
                .label(tab.label)
                .accessibility_state(move || controls::selection(active()))
                .on_press(move || activate(i))
                .hover(|s| s.bg(tokens::HOVER))
                .focus_visible(|s| s.bg(tokens::SELECTION))
                .child(
                    text(tab.label)
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(16.))
                        .text_color(move || {
                            if active() {
                                tokens::ACCENT
                            } else {
                                tokens::MUTED
                            }
                            .rgba()
                        }),
                )
                .child(view().absolute().bottom_0().w_full().h(px(2.)).bg(move || {
                    if active() {
                        tokens::ACCENT.rgba()
                    } else {
                        tokens::transparent()
                    }
                }))
        }))
}

pub fn categories(
    ctx: Memo<impl ControlContext>,
    tabs: Vec<Tab>,
    rail: bool,
    selected: impl Fn() -> usize + Copy + 'static,
    focused: impl Fn() -> Option<usize> + Copy + 'static,
    choose: impl Fn(usize) + Copy + 'static,
) -> View {
    if rail {
        return view().w(px(124.)).flex_none().child(
            scroll().flex_1().child(
                view()
                    .gap(px(4.))
                    .children(tabs.into_iter().enumerate().map(|(i, tab)| {
                        button(
                            ctx,
                            None,
                            tab.label,
                            ButtonVariant::Subtle,
                            move || focused() == Some(i),
                            move || selected() == i,
                            || true,
                            move || choose(i),
                        )
                        .test_id(tab.id)
                    })),
            ),
        );
    }
    let tabs = stored(tabs);
    ScrollableTabs::new().view(
        ctx,
        move || {
            tabs.with(|items| {
                items
                    .iter()
                    .map(|tab| TabItem::new(tab.label).with_test_id(tab.id))
                    .collect()
            })
        },
        selected,
        focused,
        choose,
    )
}

pub fn tabs(
    ctx: Memo<impl ControlContext>,
    tabs: impl IntoIterator<Item = Tab>,
    selected: impl Fn(usize) -> bool + Copy + 'static,
    focused: impl Fn(usize) -> bool + Copy + 'static,
    choose: impl Fn(usize) + Copy + 'static,
) -> View {
    view()
        .flex_row()
        .w_full()
        .flex_none()
        .pt(px(8.))
        .h(move || px(ctx.get().controls().sheet_row_height))
        .items_center()
        .gap(px(tokens::space::XS))
        .children(tabs.into_iter().enumerate().map(move |(i, tab)| {
            button(
                ctx,
                None,
                tab.label,
                ButtonVariant::Subtle,
                move || focused(i),
                move || selected(i),
                || true,
                move || choose(i),
            )
            .h(move || {
                px(if ctx.get().controls().layout == ControlLayout::Tv {
                    44.
                } else {
                    30.
                })
            })
            .test_id(tab.id)
        }))
}

pub fn shell(rail: Option<View>, detail: View) -> View {
    view()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .flex_row()
        .children(rail)
        .child(detail)
}

pub fn phone(categories: View, body: View) -> View {
    view()
        .flex_1()
        .min_h_0()
        .items_center()
        .child(
            view()
                .w_full()
                .max_w(px(298.))
                .h(px(44.))
                .flex_none()
                .flex_row()
                .items_center()
                .child(categories),
        )
        .child(body.w_full())
}

pub fn detail(
    width: impl Fn() -> f32 + 'static,
    header: impl IntoElement + 'static,
    list: ElementRef,
    offset: Stored<Points>,
    drag: impl Fn() + 'static,
    content: impl IntoElement + 'static,
) -> View {
    view()
        .w_full()
        .flex_1()
        .min_h_0()
        .max_w(px(WIDTH + 2. * tokens::space::XXL))
        .px(move || {
            px(if width() < 540. {
                12.
            } else {
                tokens::space::XXL
            })
        })
        .child(header)
        .child(
            scroll()
                .on_scroll(move |e: &ScrollEvent| {
                    offset.replace(e.offset.y);
                })
                .element_ref(&list)
                .flex_1()
                .on_scroll_drag_start(move |_: &Point<Points>| drag())
                .child(view().w_full().pb(px(40.)).child(content)),
        )
}

pub fn card(content: impl IntoElement + 'static, raised: impl Fn() -> bool + 'static) -> View {
    view()
        .w_full()
        .flex_col()
        .overflow_hidden()
        .max_w(px(WIDTH))
        .rounded(px(tokens::radius::XL))
        .bg(move || {
            if raised() {
                tokens::RAISED.rgba()
            } else {
                tokens::SURFACE.rgba()
            }
        })
        .child(content)
}

pub fn divider() -> View {
    view()
        .w_full()
        .px(px(18.))
        .child(view().h(px(0.5)).bg(|| tokens::INK.rgba().opacity(0.065)))
}

pub fn section(
    ctx: Memo<impl ControlContext>,
    title: Option<&'static str>,
    rows: impl IntoIterator<Item = View>,
    footer: Option<&'static str>,
    raised: impl Fn() -> bool + 'static,
) -> View {
    view()
        .w_full()
        .items_center()
        .pt(px(22.))
        .children(title.map(|title| {
            controls::section_header(title, ctx)
                .w_full()
                .max_w(px(WIDTH))
                .px(px(0.))
                .pt(px(0.))
        }))
        .child(card(view().w_full().flex_col().children(rows), raised))
        .children(footer.map(|note| {
            text(note)
                .mt(px(6.))
                .w_full()
                .text_color(tokens::MUTED)
                .text_size(move || px(ctx.get().controls().typography.meta))
        }))
}

pub fn row(
    ctx: Memo<impl ControlContext>,
    id: &'static str,
    target: ElementRef,
    highlighted: impl Fn() -> bool + 'static,
    show_divider: bool,
    content: View,
) -> View {
    view()
        .w_full()
        .flex_col()
        .bg(move || {
            if highlighted() {
                tokens::active_fill_rgba()
            } else {
                tokens::transparent()
            }
        })
        .element_ref(&target)
        .child(
            content
                .px(px(16.))
                .py(px(5.))
                .min_h(move || {
                    px(if ctx.get().controls().layout == ControlLayout::Tv {
                        56.
                    } else {
                        48.
                    })
                })
                .test_id(id),
        )
        .children(show_divider.then(divider))
}

pub fn diagnostics(
    ctx: Memo<impl ControlContext>,
    rows: impl IntoIterator<Item = (&'static str, String)>,
) -> View {
    view()
        .w_full()
        .children(rows.into_iter().enumerate().map(move |(i, (key, value))| {
            let size = move || px(ctx.get().controls().typography.body);
            view().w_full().children((i > 0).then(divider)).child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .min_h(move || px(ctx.get().controls().sheet_row_height))
                    .py(px(tokens::space::XS))
                    .px(px(tokens::space::MD))
                    .gap(px(tokens::space::MD))
                    .child(text(key).text_color(tokens::MUTED).text_size(size))
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .items_end()
                            .child(text(value).text_color(tokens::INK).text_size(size)),
                    ),
            )
        }))
}
