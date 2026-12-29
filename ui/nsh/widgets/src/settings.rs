use crate::{
    controls::{self, ButtonVariant, button},
    sheet,
    tabs::{ScrollableTabs, TabItem},
    tokens::{self, ControlContext, ControlLayout},
};
use nsh_core::prelude::*;

mod form;
pub use form::*;
mod preview;
pub use preview::*;
#[cfg(test)]
mod tests;

pub const WIDTH: f32 = 800.;
pub const RAIL_WIDTH: f32 = 124.;

pub fn detail_padding(width: f32) -> f32 {
    if width < 540. {
        tokens::space::MD
    } else {
        tokens::space::XXL
    }
}

pub fn row_padding(ctx: impl ControlContext) -> f32 {
    if ctx.controls().layout == ControlLayout::Phone {
        tokens::space::MD
    } else {
        tokens::space::LG
    }
}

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

pub fn categories(
    ctx: Memo<impl ControlContext>,
    tabs: Vec<Tab>,
    rail: bool,
    selected: impl Fn() -> usize + Copy + 'static,
    focused: impl Fn() -> Option<usize> + Copy + 'static,
    choose: impl Fn(usize) + Copy + 'static,
) -> View {
    if rail {
        return view().w(px(RAIL_WIDTH)).h_full().flex_none().child(
            scroll().flex_1().child(
                view()
                    .gap(px(4.))
                    .children(tabs.into_iter().enumerate().map(|(i, tab)| {
                        let focused = move || focused() == Some(i);
                        button(
                            ctx,
                            None,
                            tab.label,
                            ButtonVariant::Subtle,
                            focused,
                            move || selected() == i,
                            || true,
                            move || choose(i),
                        )
                        .h(move || px(ctx.get().controls().scale.button))
                        .element_ref(&crate::focus::reveal_focused(ctx, focused))
                        .test_id(tab.id)
                    })),
            ),
        );
    }
    let tabs = stored(tabs);
    let leading = ctx.get_untracked().controls().layout == ControlLayout::Phone;
    ScrollableTabs::new().leading(leading).view(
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
    let layout = ctx.get_untracked().controls().layout;
    if layout == ControlLayout::Desktop {
        let items: Vec<_> = tabs.into_iter().collect();
        return view()
            .w_full()
            .flex_none()
            .pt(px(12.))
            .border_b_1()
            .border_color(tokens::hairline_strong)
            .flex_row()
            .items_center()
            .gap(px(20.))
            .children(items.into_iter().enumerate().map(move |(i, tab)| {
                let is_selected = move || selected(i);
                let is_focused = move || focused(i);
                view()
                    .test_id(tab.id)
                    .relative()
                    .h(px(36.))
                    .hit_slop(EdgeInsets {
                        top: px(4.),
                        bottom: px(4.),
                        left: px(6.),
                        right: px(6.),
                    })
                    .items_center()
                    .justify_center()
                    .rounded(px(tokens::radius::XS))
                    .border(move || px(if is_focused() { 2. } else { 0. }))
                    .border_color(move || {
                        if is_focused() {
                            tokens::FOCUS_RING.rgba()
                        } else {
                            tokens::transparent()
                        }
                    })
                    .hover(|v| v.bg(tokens::HOVER))
                    .active(|v| v.opacity(0.75))
                    .role(AccessibilityRole::Tab)
                    .label(tab.label)
                    .accessibility_state(move || controls::selection(is_selected() || is_focused()))
                    .on_press(move || choose(i))
                    .child(
                        text(tab.label)
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || {
                                if is_selected() {
                                    tokens::INK.rgba()
                                } else {
                                    tokens::MUTED.rgba()
                                }
                            })
                            .number_of_lines(1),
                    )
                    .child(when(is_selected, || {
                        view()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(px(2.))
                            .rounded(px(1.))
                            .bg(tokens::ACCENT)
                            .pointer_events(PointerEvents::None)
                    }))
            }));
    }
    let items: Vec<_> = tabs
        .into_iter()
        .map(|tab| controls::SegmentedItem::new(tab.label).with_test_id(tab.id))
        .collect();
    let count = items.len();
    let phone = layout == ControlLayout::Phone;
    view()
        .flex_row()
        .w_full()
        .flex_none()
        .pt(px(10.))
        .pb(px(2.))
        .items_center()
        .child(
            controls::SegmentedControl::new()
                .compact(true)
                .full_width(phone)
                .equal_width(phone)
                .role(AccessibilityRole::Tab)
                .view(
                    ctx,
                    items,
                    move || (0..count).find(|&i| selected(i)),
                    focused,
                    || true,
                    choose,
                ),
        )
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
        .w_full()
        .child(
            view()
                .test_id("settings-phone-categories")
                .w_full()
                .h(px(44.))
                .px(px(12.))
                .border_b(move || px(1. / pixel_ratio().max(1.)))
                .border_b_color(tokens::hairline)
                .flex_none()
                .flex_row()
                .items_center()
                .child(categories),
        )
        .child(body.w_full())
}

#[allow(clippy::too_many_arguments)]
pub fn detail(
    width: impl Fn() -> f32 + Copy + 'static,
    scrollable: impl Fn() -> bool + 'static,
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
        .max_w(move || px(width()))
        .px(move || px(detail_padding(width())))
        .child(header)
        .child(
            scroll()
                .scrollable(scrollable)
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
        .rounded(px(tokens::radius::SM))
        .border(tokens::hairline_width)
        .border_color(tokens::BORDER)
        .bg(move || {
            if raised() {
                tokens::BG.rgba().blend(tokens::INK.rgba().opacity(0.028))
            } else {
                tokens::SURFACE.rgba()
            }
        })
        .child(content)
}

pub fn divider() -> View {
    view().w_full().child(controls::divider())
}

pub fn section(
    ctx: Memo<impl ControlContext>,
    title: Option<&'static str>,
    rows: impl IntoIterator<Item = View>,
    footer: Option<&'static str>,
    raised: impl Fn() -> bool + 'static,
) -> View {
    section_with_aside(ctx, title, None::<View>, rows, footer, raised)
}

pub fn section_with_aside(
    ctx: Memo<impl ControlContext>,
    title: Option<&'static str>,
    aside: Option<impl IntoElement>,
    rows: impl IntoIterator<Item = View>,
    footer: Option<&'static str>,
    raised: impl Fn() -> bool + 'static,
) -> View {
    let desktop = ctx.get_untracked().controls().layout == ControlLayout::Desktop;
    let header = title.map(|title| {
        view()
            .w_full()
            .max_w(px(WIDTH))
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(tokens::space::SM))
            .px(px(tokens::space::XS))
            .pb(px(tokens::space::SM))
            .child(
                text(title)
                    .min_w_0()
                    .flex_shrink(1.)
                    .text_size(move || px(ctx.get().controls().typography.meta))
                    .line_height(move || ctx.get().controls().typography.meta_line())
                    .text_color(tokens::MUTED)
                    .font_weight(FontWeight::MEDIUM)
                    .number_of_lines(1),
            )
            .children(aside)
    });
    view()
        .w_full()
        .items_center()
        .pt(px(if desktop {
            tokens::space::XXL
        } else {
            tokens::space::XL
        }))
        .children(header)
        .child(card(view().w_full().flex_col().children(rows), raised))
        .children(footer.map(|note| {
            text(note)
                .mt(px(tokens::space::SM))
                .w_full()
                .max_w(px(WIDTH))
                .line_height(move || ctx.get().controls().typography.meta_line())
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
    let desktop = ctx.get_untracked().controls().layout == ControlLayout::Desktop;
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
                .px(move || px(row_padding(ctx.get())))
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
        .children(
            show_divider
                .then(|| divider().when(!desktop, |d| d.px(move || px(row_padding(ctx.get()))))),
        )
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

pub fn choice_list(
    ctx: Memo<impl ControlContext>,
    labels: Stored<Vec<String>>,
    selected: usize,
    cursor: Signal<usize>,
    enabled: impl Fn() -> bool + Copy + 'static,
    choose: impl Fn(usize) + Copy + 'static,
    decorate: impl Fn(Position, View) -> View + 'static,
) -> List {
    let count = labels.with(|labels| labels.len());
    let height = move || px(ctx.get().controls().sheet_row_height);
    list(count, move |pos| {
        let row = sheet::option_row(
            ctx,
            None,
            move || labels.with(|l| l.get(pos.index()).cloned().unwrap_or_default()),
            "",
            move || cursor.get() == pos.index(),
            move || selected == pos.index(),
            false,
            enabled,
            move || {
                if enabled() && pos.index() < count {
                    choose(pos.index());
                }
            },
        )
        .h(height);
        decorate(pos, row)
    })
    .flex_1()
    .initial_scroll_index(cursor.get_untracked())
    .estimated_item_size(height)
}
