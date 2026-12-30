use super::{
    focus::shows_focus,
    style::{SEARCH, icon, selection},
};
use crate::{
    policy::{UiContext, UiFamily},
    tokens::{self, ControlContext, TypeScale},
};
use nsh_core::prelude::*;

pub fn search_trigger(
    ctx: Memo<UiContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    if ctx.get_untracked().family() == UiFamily::Phone {
        let plate = view()
            .pointer_events(PointerEvents::None)
            .size(px(32.))
            .items_center()
            .justify_center()
            .rounded(px(tokens::radius::SM))
            .border(move || px(super::focus::focus_border_width(ctx.get())))
            .border_color(move || {
                if shows_focus(ctx.get(), focused()) {
                    tokens::FOCUS_RING.rgba()
                } else {
                    tokens::transparent()
                }
            })
            .bg(move || {
                if shows_focus(ctx.get(), focused()) {
                    tokens::FOCUS_SURFACE.rgba()
                } else {
                    tokens::transparent()
                }
            })
            .group_hover(|s| s.bg(tokens::HOVER))
            .group_active(|s| s.bg(tokens::PRESSED))
            .child(icon(SEARCH, 20., || tokens::INK.rgba()));
        return view()
            .test_id("search-open")
            .group()
            .size(move || px(ctx.get().top_bar_height().min(48.)))
            .flex_none()
            .items_center()
            .justify_center()
            .role(AccessibilityRole::Button)
            .label("搜索")
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
            .on_press(press)
            .child(plate);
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
    ui_nsh_widgets::search::input(ctx, placeholder, limit)
        .border(move || {
            px(if shows_focus(ctx.get(), focused()) {
                crate::kit::focus::focus_border_width(ctx.get())
            } else {
                1. / pixel_ratio().max(1.)
            })
        })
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
    ui_nsh_widgets::search::inline_input(ctx, placeholder, limit)
}

pub(crate) fn field_action(
    ctx: Memo<UiContext>,
    glyph: &'static str,
    name: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let side = move || (ui_nsh_widgets::search::field_height(ctx.get().controls()) - 6.).max(28.);
    let button = view()
        .flex_none()
        .size(move || px(side()))
        .hit_slop(move || {
            let extra = ((tokens::MIN_TOUCH_TARGET - side()) * 0.5).max(0.);
            EdgeInsets {
                top: px(extra),
                bottom: px(extra),
                left: px(4.),
                right: px(4.),
            }
        })
        .items_center()
        .justify_center()
        .role(AccessibilityRole::Button)
        .label(name)
        .tooltip(super::controls::icon_hint(name))
        .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
        .on_press(press)
        .child(icon(glyph, 16., move || {
            (if shows_focus(ctx.get(), focused()) {
                tokens::ACCENT
            } else {
                tokens::MUTED
            })
            .rgba()
        }));
    super::focus::focus_chrome(button, ctx, focused, || false, tokens::radius::SM)
}

pub fn search_surface(
    ctx: Memo<UiContext>,
    rows: impl Fn() -> Option<usize> + Copy + 'static,
    tabs: bool,
    dismiss: impl Fn() + 'static,
    content: View,
) -> View {
    ui_nsh_widgets::search::picker(
        ctx,
        move || {
            let p = ctx.get();
            let insets = p.overscan_padding();
            ui_nsh_widgets::search::PickerLayout {
                height: p.content_height(),
                bar: p.top_bar_height(),
                top: insets.top,
                left: insets.left,
                right: insets.right,
            }
        },
        rows,
        tabs,
        dismiss,
        content.map(crate::kit::transition::dialog(ctx)),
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
            let p = ctx.get();
            px(ui_nsh_widgets::search::field_height(p.controls()).min(p.top_bar_height() - 8.))
        })
        .flex_1()
        .min_w_0()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .px(px(10.))
        .rounded(px(tokens::radius::MD))
        .hit_slop(move || {
            if ctx.get().is_phone() {
                EdgeInsets {
                    top: px(4.),
                    bottom: px(4.),
                    left: px(2.),
                    right: px(2.),
                }
            } else {
                EdgeInsets::default()
            }
        })
        .border(move || {
            px(if shows_focus(ctx.get(), query_focused()) {
                crate::kit::focus::focus_border_width(ctx.get())
            } else {
                1. / pixel_ratio().max(1.)
            })
        })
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
                tokens::SEGMENT_TROUGH.rgba()
            }
        })
        .hover(|s| s.bg(tokens::RAISED))
        .active(|s| s.opacity(0.76))
        .role(AccessibilityRole::Button)
        .label(move || format!("编辑搜索关键词 {}", term()))
        .accessibility_state(move || selection(shows_focus(ctx.get(), query_focused())))
        .on_press(press)
        .child(icon(SEARCH, 16., move || {
            (if shows_focus(ctx.get(), query_focused()) {
                tokens::ACCENT
            } else {
                tokens::MUTED
            })
            .rgba()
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
            .h(move || {
                let p = ctx.get();
                px(
                    ui_nsh_widgets::search::field_height(p.controls())
                        .min(p.top_bar_height() - 10.),
                )
            })
            .test_id(id)
            .flex_row()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .rounded(px(tokens::radius::MD))
            .bg(tokens::SURFACE)
            .border(move || {
                px(if shows_focus(ctx.get(), focused()) {
                    crate::kit::focus::focus_border_width(ctx.get())
                } else {
                    1. / pixel_ratio().max(1.)
                })
            })
            .border_color(move || {
                if shows_focus(ctx.get(), focused()) {
                    tokens::FOCUS_RING.rgba()
                } else {
                    tokens::hairline()
                }
            })
            .hover(|v| v.bg(tokens::HOVER))
            .role(AccessibilityRole::Button)
            .label(format!("编辑搜索关键词 {term}"))
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
            .on_press(press)
            .child(icon(SEARCH, 16., || tokens::MUTED.rgba()))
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
