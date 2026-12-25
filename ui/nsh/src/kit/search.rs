use super::{
    focus::shows_focus,
    style::{SEARCH, icon, selection},
};
use crate::{
    policy::{UiContext, UiFamily},
    tokens::{self, ControlScale, TypeScale},
};
use nsh_core::prelude::*;

pub fn search_trigger(
    ctx: Memo<UiContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    if ctx.get_untracked().family() == UiFamily::Phone {
        let button = view()
            .test_id("search-open")
            .size(px(48.))
            .flex_none()
            .items_center()
            .justify_center()
            .role(AccessibilityRole::Button)
            .label("搜索")
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
            .on_press(press)
            .child(icon(SEARCH, 20., || tokens::INK.rgba()));
        return super::focus::focus_chrome(button, ctx, focused, || false, tokens::radius::SM);
    }

    super::navigation::toolbar_button(ctx, SEARCH, "搜索", focused, || false, press)
        .test_id("search-open")
}

pub fn search_field(
    ctx: Memo<UiContext>,
    placeholder: &'static str,
    limit: u32,
    focused: impl Fn() -> bool + Copy + 'static,
) -> nsh_core::element::Input {
    search_input(ctx, placeholder, limit)
        .border(move || px(crate::kit::focus::focus_border_width(ctx.get())))
        .border_color(move || {
            if shows_focus(ctx.get(), focused()) {
                tokens::FOCUS_RING.rgba()
            } else {
                tokens::hairline()
            }
        })
}

pub(crate) fn search_input(
    ctx: Memo<UiContext>,
    placeholder: &'static str,
    limit: u32,
) -> nsh_core::element::Input {
    nsh_core::element::input()
        .min_w_0()
        .flex_1()
        .h(move || px(ControlScale::for_distance(ctx.get().distance).button))
        .px(px(tokens::space::MD))
        .rounded(px(tokens::radius::MD))
        .bg(tokens::CHROME)
        .select_text_on_focus(true)
        .max_length(limit)
        .text_color(tokens::INK)
        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body))
        .placeholder(placeholder)
        .placeholder_color(Hsla::from(tokens::MUTED.rgba()))
        .return_key_type(ReturnKeyType::Search)
}

pub fn search_surface(
    ctx: Memo<UiContext>,
    rows: impl Fn() -> Option<usize> + Copy + 'static,
    tabs: bool,
    dismiss: impl Fn() + 'static,
    content: View,
) -> View {
    let large = ctx.get_untracked().family() == UiFamily::LargeScreen;
    let gap = move || {
        if large && keyboard_height().0 == 0. && ctx.get().content_height() > 360. {
            ctx.get().top_bar_height() + 4.
        } else {
            10.
        }
    };
    let modal_height = move || {
        let p = ctx.get();
        let size = ControlScale::for_distance(p.distance).button;
        let available = p.content_height() - keyboard_height().0 - gap() - 10.;
        let wanted = match rows() {
            None => size * 2. + 84.,
            Some(count) if !tabs => size + 34. + p.sheet_row_height() * count.clamp(1, 7) as f32,
            Some(count) => {
                let chrome = size * 2. + 48.;
                if count == 0 {
                    chrome + 96.
                } else {
                    let visible = (((available - chrome - 12.) / size).floor() as usize)
                        .clamp(1, 7)
                        .min(count);
                    chrome + size * visible as f32 + 12.
                }
            }
        };
        px(wanted.min(available.max(size * 2. + 32.)))
    };
    let panel = view()
        .absolute()
        .inset_0()
        .bg(rgb(tokens::player::SCRIM).opacity(if large { 0.22 } else { 0.66 }));
    let panel = if large {
        panel.items_end()
    } else {
        panel.items_center()
    };
    panel
        .pt(move || px(ctx.get().overscan_padding().top + gap()))
        .pl(move || px(ctx.get().overscan_padding().left + tokens::space::MD))
        .pr(move || px(ctx.get().overscan_padding().right + tokens::space::MD))
        .child(view().absolute().inset_0().on_press(dismiss))
        .child(
            content
                .w_full()
                .max_w(move || {
                    px(if !large {
                        760.
                    } else if ctx.get().is_tv() {
                        560.
                    } else {
                        448.
                    })
                })
                .h(modal_height)
                .rounded(px(if large {
                    tokens::radius::SM
                } else {
                    tokens::radius::LG
                }))
                .bg(move || {
                    tokens::POPOVER
                        .rgba()
                        .opacity(tokens::player::SHEET_OPAQUE_ALPHA)
                })
                .border_1()
                .border_color(tokens::hairline)
                .p(px(tokens::space::MD))
                .gap(px(tokens::space::SM))
                .overflow_hidden(),
        )
}

pub fn query_button(
    ctx: Memo<UiContext>,
    term: impl Fn() -> String + Copy + 'static,
    query_focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    view()
        .test_id("search-open")
        .h(move || {
            px(ControlScale::for_distance(ctx.get().distance)
                .pill_height
                .min(ctx.get().top_bar_height() - 8.))
        })
        .flex_1()
        .min_w_0()
        .flex_row()
        .items_center()
        .gap(px(tokens::space::XS))
        .px(px(tokens::space::MD))
        .rounded(px(tokens::radius::PILL))
        .border(move || px(crate::kit::focus::focus_border_width(ctx.get())))
        .border_color(move || {
            if shows_focus(ctx.get(), query_focused()) {
                tokens::FOCUS_RING.rgba()
            } else {
                tokens::hairline()
            }
        })
        .bg(move || {
            if shows_focus(ctx.get(), query_focused()) {
                tokens::FOCUS_SURFACE.rgba()
            } else {
                tokens::SURFACE.rgba()
            }
        })
        .hover(|s| s.bg(tokens::RAISED))
        .active(|s| s.opacity(0.76))
        .role(AccessibilityRole::Button)
        .label(move || format!("编辑搜索关键词 {}", term()))
        .accessibility_state(move || selection(shows_focus(ctx.get(), query_focused())))
        .on_press(press)
        .child(dynamic(move || {
            let size = ControlScale::for_distance(ctx.get().distance).icon * 0.8;
            icon(SEARCH, size, move || {
                (if shows_focus(ctx.get(), query_focused()) {
                    tokens::ACCENT
                } else {
                    tokens::MUTED
                })
                .rgba()
            })
        }))
        .child(
            text(term)
                .test_id("search-heading")
                .flex_1()
                .min_w_0()
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                .text_color(tokens::INK)
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1),
        )
}

pub fn query_field(
    ctx: Memo<UiContext>,
    term: String,
    id: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    view().w_full().items_center().child(
        view()
            .w_full()
            .max_w(px(560.))
            .h(move || px(ctx.get().top_bar_height() - 12.))
            .test_id(id)
            .flex_row()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .rounded(px(4.))
            .bg(tokens::BORDER)
            .border_1()
            .border_color(move || {
                (if shows_focus(ctx.get(), focused()) {
                    tokens::FOCUS_RING
                } else {
                    tokens::INPUT
                })
                .rgba()
            })
            .hover(|v| v.bg(tokens::HOVER))
            .role(AccessibilityRole::Button)
            .label(format!("编辑搜索关键词 {term}"))
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
            .on_press(press)
            .child(icon(SEARCH, 16., || tokens::INK.rgba()))
            .child(
                text(term)
                    .test_id("search-heading")
                    .min_w_0()
                    .flex_1()
                    .number_of_lines(1)
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                    .text_color(tokens::INK),
            ),
    )
}
