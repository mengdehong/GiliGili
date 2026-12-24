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
    full_pill: impl Fn() -> bool + Copy + 'static,
    caption: impl Fn() -> String + Copy + 'static,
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
            .child(icon(SEARCH, 20., || rgb(tokens::INK)));
        return super::focus::focus_chrome(button, ctx, focused, || false, tokens::radius::SM);
    }

    view()
        .test_id("search-open")
        .h(move || {
            px(if full_pill() {
                36.
            } else {
                ControlScale::for_distance(ctx.get().distance).button
            })
        })
        .flex_none()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(tokens::space::XS + 2.))
        .w(move || {
            let p = ctx.get();
            px(if full_pill() {
                (p.content_width() * 0.20).clamp(112., 236.)
            } else {
                ControlScale::for_distance(p.distance).button
            })
        })
        .px(move || {
            px(if full_pill() {
                tokens::space::MD
            } else {
                tokens::space::SM + 2.
            })
        })
        .rounded(px(tokens::radius::SM))
        .border(move || {
            px(if shows_focus(ctx.get(), focused()) {
                crate::kit::focus::focus_border_width(ctx.get())
            } else {
                1.
            })
        })
        .border_color(move || {
            if shows_focus(ctx.get(), focused()) {
                rgb(tokens::FOCUS_RING)
            } else if full_pill() {
                rgb(tokens::INPUT).opacity(0.55)
            } else {
                tokens::transparent()
            }
        })
        .bg(move || {
            if shows_focus(ctx.get(), focused()) {
                rgb(tokens::FOCUS_SURFACE)
            } else if full_pill() {
                rgb(tokens::SURFACE)
            } else {
                tokens::transparent()
            }
        })
        .hover(|s| s.bg(rgb(tokens::RAISED)))
        .active(|s| s.opacity(0.76))
        .role(AccessibilityRole::Button)
        .label("搜索")
        .tooltip(super::controls::icon_hint("搜索"))
        .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
        .on_press(press)
        .child(dynamic(move || {
            let size = if full_pill() {
                16.
            } else {
                ControlScale::for_distance(ctx.get().distance).icon
            };
            icon(SEARCH, size, move || {
                rgb(if shows_focus(ctx.get(), focused()) {
                    tokens::ACCENT
                } else {
                    tokens::MUTED
                })
            })
        }))
        .child(when(full_pill, move || {
            text(caption)
                .flex_shrink(1.)
                .min_w_0()
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                .text_color(rgb(tokens::META))
                .number_of_lines(1)
        }))
}

pub fn search_field(
    ctx: Memo<UiContext>,
    placeholder: &'static str,
    limit: u32,
    focused: impl Fn() -> bool + Copy + 'static,
) -> nsh_core::element::Input {
    nsh_core::element::input()
        .min_w_0()
        .flex_1()
        .h(move || px(ControlScale::for_distance(ctx.get().distance).button))
        .px(px(tokens::space::MD))
        .rounded(px(tokens::radius::MD))
        .bg(rgb(tokens::CHROME))
        .border(move || px(crate::kit::focus::focus_border_width(ctx.get())))
        .border_color(move || {
            if shows_focus(ctx.get(), focused()) {
                rgb(tokens::FOCUS_RING)
            } else {
                tokens::hairline()
            }
        })
        .select_text_on_focus(true)
        .max_length(limit)
        .text_color(rgb(tokens::INK))
        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body))
        .placeholder(placeholder)
        .placeholder_color(Hsla::from(rgb(tokens::MUTED)))
        .return_key_type(ReturnKeyType::Search)
}

pub fn search_surface(
    ctx: Memo<UiContext>,
    rows: impl Fn() -> Option<usize> + Copy + 'static,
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
                .bg(rgb(tokens::POPOVER).opacity(tokens::player::SHEET_OPAQUE_ALPHA))
                .border_1()
                .border_color(tokens::hairline())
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
        .min_w(px(108.))
        .max_w(px(148.))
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
        .on_press(press)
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
        )
}
