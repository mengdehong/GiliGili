//! Shared interactive buttons, pills, grouped settings surfaces, dividers, headers,
//! and cover scrim atoms.

use nsh_core::prelude::*;

use crate::{
    focus::{focus_border_width, focus_chrome, shows_focus},
    icons::icon,
    tokens::{self, ControlContext, ControlLayout},
};

mod button;
pub use button::{
    ButtonVariant, action_pill, button, check_button, checks_fit, icon_button, icon_button_base,
    icon_hint, pill_button, render_icon_button, sized_icon_button,
};

/// Subtle bottom linear gradient scrim overlaid on video/live covers so duration
/// badges remain legible over bright thumbnails.
pub fn cover_scrim(height: f32) -> View {
    view()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(height))
        .bg_linear_to_t()
        .gradient_from(rgb(tokens::player::SCRIM).opacity(tokens::player::COVER_SCRIM_ALPHA))
        .gradient_to(tokens::transparent())
        .pointer_events(PointerEvents::None)
}

/// Consistent section header label for Settings, Sheets, and Detail panels.
pub fn section_header(
    title: impl IntoReactive<SharedString>,
    ctx: Memo<impl ControlContext>,
) -> View {
    view()
        .px(px(tokens::space::LG))
        .pt(px(tokens::space::LG))
        .pb(px(tokens::space::SM))
        .child(
            text(title)
                .text_size(move || px(ctx.get().controls().typography.meta))
                .text_color(tokens::MUTED)
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1),
        )
}

/// Whisper-thin horizontal hairline divider (`~9%` white).
pub fn divider() -> View {
    view().h(px(1.)).w_full().flex_none().bg(tokens::hairline)
}

/// Internal inset hairline divider placed between rows inside [`grouped_surface`].
pub fn inset_divider(inset_left: f32) -> View {
    view()
        .w_full()
        .flex_none()
        .pl(px(inset_left))
        .pr(px(tokens::space::LG))
        .child(view().h(px(1.)).w_full().bg(tokens::hairline))
}

/// Single rounded obsidian card grouping related Settings or menu rows with one outer
/// whisper hairline and a comfortable `720dp` max reading width (eliminating individual boxes).
pub fn grouped_surface(
    ctx: Memo<impl ControlContext>,
    content: impl IntoElement + 'static,
) -> View {
    view()
        .w_full()
        .max_w(px(tokens::space::SETTINGS_MAX_WIDTH))
        .flex_col()
        .rounded(move || {
            let style = ctx.get().controls();
            px(if style.layout == ControlLayout::Phone {
                style.radii.medium
            } else {
                style.radii.small
            })
        })
        .bg(tokens::SURFACE)
        .border_1()
        .border_color(tokens::hairline)
        .overflow_hidden()
        .child(content)
}

/// Borderless row placed inside [`grouped_surface`], separated by an optional inset `1px`
/// hairline and highlighted with a calm neutral surface lift + focus ring only on TV/keyboard.
#[allow(clippy::too_many_arguments)]
pub fn grouped_row(
    ctx: Memo<impl ControlContext>,
    leading_icon: Option<&'static str>,
    title: impl IntoReactive<SharedString>,
    subtitle: Option<SharedString>,
    trailing: impl IntoElement + 'static,
    show_divider: bool,
    divider_inset: f32,
    focused: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    let row = control_row(ctx, leading_icon, title, subtitle, trailing, focused, false)
        .role(AccessibilityRole::Button)
        .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
        .on_press(on_press);
    row.children(show_divider.then(|| inset_divider(divider_inset).absolute().left_0().bottom_0()))
}

pub fn switch_state(checked: bool, focused: bool, enabled: bool) -> AccessibilityState {
    AccessibilityState {
        checked: Some(if checked {
            nsh_core::Checked::True
        } else {
            nsh_core::Checked::False
        }),
        selected: focused,
        disabled: !enabled,
        ..Default::default()
    }
}

pub fn switch_indicator(
    ctx: Memo<impl ControlContext>,
    checked: impl Fn() -> bool + Copy + 'static,
) -> View {
    let height = move || match ctx.get().controls().layout {
        ControlLayout::Phone => 20.,
        ControlLayout::Tv => 22.,
        ControlLayout::Desktop => 16.,
    };
    let desktop = move || ctx.get().controls().layout == ControlLayout::Desktop;
    let travel = move || if desktop() { 13. } else { height() * 0.8 };
    view()
        .flex_none()
        .w(move || px(height() + travel()))
        .h(move || px(height()))
        .rounded(px(tokens::radius::PILL))
        .bg(move || {
            if desktop() {
                if checked() {
                    tokens::ACCENT.rgba().opacity(0.6)
                } else {
                    tokens::INK.rgba().opacity(0.12)
                }
            } else if checked() {
                tokens::ACCENT.rgba()
            } else if ctx.get().controls().layout == ControlLayout::Tv {
                tokens::MUTED.rgba().opacity(0.35)
            } else {
                tokens::INPUT.rgba()
            }
        })
        .p(px(2.))
        .child(
            view()
                .flex_none()
                .size(move || px(height() - 4.))
                .ml(move || px(if checked() { travel() } else { 0. }))
                .rounded(px(tokens::radius::PILL))
                .bg(move || {
                    if desktop() || checked() {
                        tokens::ON_ACCENT.rgba()
                    } else {
                        tokens::INK.rgba()
                    }
                }),
        )
}

pub enum RowNote {
    Subtitle(Option<SharedString>),
    Help(&'static str, &'static str),
}

impl From<Option<SharedString>> for RowNote {
    fn from(value: Option<SharedString>) -> Self {
        Self::Subtitle(value)
    }
}

fn help_button(ctx: Memo<impl ControlContext>, id: &'static str, help: &'static str) -> View {
    let anchor = element_ref();
    let open = signal(false);
    let panel = move || {
        view()
            .w(move || px(264_f32.min(ctx.get().controls().safe_width - 24.)))
            .px(px(12.))
            .py(px(9.))
            .bg(tokens::POPOVER)
            .rounded(px(9.))
            .border(move || px(1. / pixel_ratio().max(1.)))
            .border_color(tokens::hairline_strong)
            .child(
                text(help)
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .text_color(tokens::INK),
            )
    };
    view()
        .test_id(&format!("{id}-help"))
        .role(AccessibilityRole::Button)
        .label(format!("说明，{help}"))
        .element_ref(&anchor)
        .flex_none()
        .size(px(26.))
        .items_center()
        .justify_center()
        .tooltip(panel())
        .on_press(move || open.set(!open.get_untracked()))
        .child(icon(tokens::icons::INFO, 14., || tokens::META.rgba()))
        .child(when(
            move || open.get(),
            move || {
                view().absolute().child(
                    overlay()
                        .anchor(&anchor)
                        .placement(Placement::Bottom)
                        .offset(px(3.))
                        .margin(px(8.))
                        .on_press_outside(move |_: &Point<Points>| open.set(false))
                        .on_cancel(move || open.set(false))
                        .child(panel().test_id("settings-help-popover")),
                )
            },
        ))
}

#[allow(clippy::too_many_arguments)]
pub fn switch_row(
    ctx: Memo<impl ControlContext>,
    leading_icon: Option<&'static str>,
    title: impl IntoReactive<SharedString>,
    subtitle: impl Into<RowNote>,
    focused: impl Fn() -> bool + Copy + 'static,
    checked: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    control_row(
        ctx,
        leading_icon,
        title,
        subtitle,
        switch_indicator(ctx, checked),
        focused,
        false,
    )
    .role(AccessibilityRole::Switch)
    .disabled(move || !enabled())
    .opacity(move || if enabled() { 1. } else { 0.45_f32 })
    .accessibility_state(move || {
        switch_state(checked(), shows_focus(ctx.get(), focused()), enabled())
    })
    .on_press(on_press)
}

pub fn control_row(
    ctx: Memo<impl ControlContext>,
    leading_icon: Option<&'static str>,
    title: impl IntoReactive<SharedString>,
    subtitle: impl Into<RowNote>,
    trailing: impl IntoElement + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    stacked: bool,
) -> View {
    let title = title.into_reactive();
    let label_a11y = title.clone();
    let note = subtitle.into();
    let remote_help = matches!(note, RowNote::Help(..))
        && ctx.get_untracked().controls().layout == ControlLayout::Tv;
    let (subtitle, help) = match note {
        RowNote::Subtitle(sub) => (sub, None),
        RowNote::Help(_, help) if remote_help => (Some(help.into()), None),
        RowNote::Help(id, help) => (None, Some(help_button(ctx, id, help))),
    };
    view()
        .w_full()
        .when(!stacked, |v| v.flex_row().items_center())
        .when(stacked, |v| v.flex_col().items_start())
        .gap(px(tokens::space::MD))
        .min_h(move || {
            px(match ctx.get().controls().layout {
                ControlLayout::Tv => 56.,
                ControlLayout::Desktop => 44.,
                ControlLayout::Phone => 48.,
            })
        })
        .px(px(tokens::space::LG - 4.))
        .py(px(6.))
        .rounded(move || px(ctx.get().controls().radii.medium))
        .border(move || px(focus_border_width(ctx.get())))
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
        .hover(|s| s.bg(move || tokens::HOVER.rgba().opacity(0.6)))
        .active(|s| s.bg(move || tokens::PRESSED.rgba().opacity(0.6)))
        .label(move || label_a11y.get())
        .children(leading_icon.map(|source| {
            dynamic(move || {
                let icon_size = ctx.get().controls().scale.icon * 0.85;
                icon(source, icon_size, move || {
                    (if shows_focus(ctx.get(), focused()) {
                        tokens::ACCENT
                    } else {
                        tokens::MUTED
                    })
                    .rgba()
                })
            })
        }))
        .child(
            view()
                .when(!stacked, |v| v.flex_1())
                .when(stacked, |v| v.w_full())
                .min_w_0()
                .flex_col()
                .gap(px(2.))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .child(
                            text(title)
                                .min_w_0()
                                .flex_shrink(1.)
                                .text_size(move || px(ctx.get().controls().typography.body))
                                .text_color(tokens::INK)
                                .number_of_lines(1),
                        )
                        .children(help),
                )
                .children(subtitle.map(|sub| {
                    when(
                        move || !remote_help || focused(),
                        move || {
                            text(sub.clone())
                                .text_size(move || px(ctx.get().controls().typography.meta))
                                .text_color(tokens::MUTED)
                                .number_of_lines(4)
                        },
                    )
                })),
        )
        .child(
            view()
                .flex_none()
                .flex_row()
                .when(stacked, |v| v.w_full())
                .items_center()
                .child(trailing),
        )
}

pub fn segmented(
    ctx: Memo<impl ControlContext>,
    id: &'static str,
    labels: Vec<String>,
    selected: Memo<usize>,
    enabled: impl Fn() -> bool + Copy + 'static,
    choose: impl Fn(usize) + Copy + 'static,
) -> View {
    view()
        .flex_none()
        .flex_row()
        .bg(tokens::POPOVER)
        .rounded(move || px(ctx.get().controls().radii.medium))
        .border_1()
        .border_color(tokens::hairline_strong)
        .p(px(1.))
        .children(labels.into_iter().enumerate().map(move |(index, label)| {
            button(
                ctx,
                None,
                label,
                ButtonVariant::Subtle,
                || false,
                move || selected.get() == index,
                enabled,
                move || choose(index),
            )
            .min_w(px(48.))
            .bg(move || {
                if selected.get() == index {
                    tokens::INK.rgba().opacity(0.08)
                } else {
                    tokens::transparent()
                }
            })
            .min_h(px(32.))
            .rounded(move || px(ctx.get().controls().radii.small))
            .test_id(&format!("{id}-option-{index}"))
        }))
}

pub fn selection(selected: bool) -> AccessibilityState {
    AccessibilityState {
        selected,
        ..Default::default()
    }
}
