//! Shared interactive buttons, pills, grouped settings surfaces, dividers, headers,
//! and cover scrim atoms.

use nsh_core::prelude::*;
use std::rc::Rc;

use crate::{
    focus::{focus_border_width, shows_focus},
    icons::icon,
    tokens::{self, ControlContext, ControlLayout},
};

mod button;
mod filter_strip;
mod segmented;
pub use button::{
    ButtonVariant, action_pill, button, check_button, checks_fit, icon_button, icon_button_base,
    icon_hint, pill_button, render_icon_button, sized_icon_button,
};
pub(crate) use button::{phone_hit_slop, render_icon_button_outer};
pub use filter_strip::{FilterItem, FilterStrip};
pub(crate) use segmented::hold_feedback;
pub use segmented::{SegmentedControl, SegmentedItem, segment_thumb_layer};

pub(crate) trait ControlState {
    fn style(&self) -> tokens::ControlStyle;
    fn focused(&self) -> bool;
    fn active(&self) -> bool;
    fn enabled(&self) -> bool;

    fn ring(&self) -> bool {
        shows_focus(self.style(), self.focused())
    }
}

struct Inputs<C, F, A, E> {
    ctx: Memo<C>,
    focused: F,
    active: A,
    enabled: E,
}

impl<C: ControlContext, F: Fn() -> bool, A: Fn() -> bool, E: Fn() -> bool> ControlState
    for Inputs<C, F, A, E>
{
    fn style(&self) -> tokens::ControlStyle {
        self.ctx.get().controls()
    }
    fn focused(&self) -> bool {
        (self.focused)()
    }
    fn active(&self) -> bool {
        (self.active)()
    }
    fn enabled(&self) -> bool {
        (self.enabled)()
    }
}

#[derive(Clone)]
pub(crate) struct Control(Rc<dyn ControlState>);

impl Control {
    pub(crate) fn new(
        ctx: Memo<impl ControlContext>,
        focused: impl Fn() -> bool + 'static,
        active: impl Fn() -> bool + 'static,
        enabled: impl Fn() -> bool + 'static,
    ) -> Self {
        Self(Rc::new(Inputs {
            ctx,
            focused,
            active,
            enabled,
        }))
    }

    pub(crate) fn bind<T, F: Fn(&dyn ControlState) -> T + Clone + 'static>(
        &self,
        read: F,
    ) -> impl Fn() -> T + Clone + use<T, F> {
        let state = self.0.clone();
        move || read(&*state)
    }

    pub(crate) fn leading_icon(&self, target: View, source: &'static str) -> View {
        let tint = self.bind(|s| {
            (if s.ring() || s.active() {
                tokens::ACCENT
            } else {
                tokens::MUTED
            })
            .rgba()
        });
        self.with_icon(target, source, 0.85, tint)
    }

    pub(crate) fn chrome(&self, base: View, radius: Reactive<f32>) -> View {
        crate::focus::chrome(
            base,
            radius,
            self.bind(|s| px(s.style().scale.focus_border))
                .into_reactive(),
            self.bind(|s| s.ring()),
            self.bind(|s| {
                let style = s.style();
                crate::focus::focus_fill(style, shows_focus(style, s.focused()), || s.active())
            }),
        )
    }

    pub(crate) fn press(&self, press: impl Fn() + 'static) -> Listener<PressEvent> {
        let state = self.0.clone();
        (move || {
            if state.enabled() {
                press()
            }
        })
        .into_listener()
    }
}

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
    section_header_inner(
        title.into_reactive(),
        (move || px(ctx.get().controls().typography.meta)).into_reactive(),
    )
}

fn section_header_inner(title: Reactive<SharedString>, size: Reactive<Length>) -> View {
    view()
        .px(px(tokens::space::LG))
        .pt(px(tokens::space::LG))
        .pb(px(tokens::space::SM))
        .child(
            text(title)
                .text_size(size)
                .text_color(tokens::MUTED)
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1),
        )
}

pub fn with_card_menu(card: View, open: impl Fn() + Copy + 'static) -> View {
    card_menu_inner(
        card,
        open.into_listener(),
        (move |_: &ContextMenuEvent| open()).into_listener(),
    )
}

fn card_menu_inner(
    card: View,
    press: Listener<PressEvent>,
    menu: Listener<ContextMenuEvent>,
) -> View {
    card.on_long_press(press).on_context_menu(menu)
}

pub fn divider() -> View {
    view()
        .h(tokens::hairline_width)
        .w_full()
        .flex_none()
        .bg(tokens::hairline)
}

/// Internal inset hairline divider placed between rows inside [`grouped_surface`].
pub fn inset_divider(inset_left: f32) -> View {
    view()
        .w_full()
        .flex_none()
        .pl(px(inset_left))
        .pr(px(tokens::space::LG))
        .child(
            view()
                .h(tokens::hairline_width)
                .w_full()
                .bg(tokens::hairline),
        )
}

pub fn grouped_surface(
    ctx: Memo<impl ControlContext>,
    content: impl IntoElement + 'static,
) -> View {
    grouped_surface_inner(ctx, content.into_element())
}
fn grouped_surface_inner(ctx: Memo<impl ControlContext>, content: AnyElement) -> View {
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
        .border(tokens::hairline_width)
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

pub(crate) fn touch_insets(
    ctx: impl ControlContext,
    height: f32,
    horizontal: Option<f32>,
) -> EdgeInsets {
    if ctx.controls().layout == ControlLayout::Tv {
        return EdgeInsets::default();
    }
    touch_insets_for_height(height, horizontal)
}

pub(crate) fn touch_insets_for_height(height: f32, horizontal: Option<f32>) -> EdgeInsets {
    let vertical = px(((tokens::MIN_TOUCH_TARGET - height) * 0.5).max(0.));
    let horizontal = horizontal.map_or(vertical, px);
    EdgeInsets {
        top: vertical,
        bottom: vertical,
        left: horizontal,
        right: horizontal,
    }
}

pub fn field_surface(
    input: nsh_core::element::Input,
    ctx: Memo<impl ControlContext>,
    focused: impl Fn() -> bool + Copy + 'static,
) -> nsh_core::element::Input {
    input
        .min_w_0()
        .px(px(tokens::space::MD))
        .rounded(move || px(ctx.get().controls().radii.small))
        .border(move || {
            if shows_focus(ctx.get(), focused()) {
                px(focus_border_width(ctx.get()))
            } else {
                tokens::hairline_width()
            }
        })
        .border_color(move || {
            if shows_focus(ctx.get(), focused()) {
                tokens::FOCUS_RING
            } else {
                tokens::BORDER
            }
            .rgba()
        })
        .bg(tokens::BG)
        .focus(|s| s.border_color(tokens::FOCUS_RING).bg(tokens::SURFACE))
        .transition_colors()
        .duration(tokens::motion::FEEDBACK_MS)
        .ease_out()
}

pub fn selector(
    ctx: Memo<impl ControlContext>,
    value: impl IntoReactive<SharedString>,
    max_text_width: impl Fn() -> f32 + 'static,
    height: impl Fn() -> f32 + 'static,
) -> View {
    view()
        .flex_row()
        .items_center()
        .min_w_0()
        .min_h(move || px(height()))
        .px(px(tokens::space::SM))
        .gap(px(tokens::space::MD))
        .rounded(move || px(ctx.get().controls().radii.small))
        .border(tokens::hairline_width)
        .border_color(tokens::BORDER)
        .bg(tokens::BG)
        .group_hover(|v| v.bg(tokens::HOVER))
        .group_active(|v| v.bg(tokens::PRESSED))
        .group_focus_visible(|v| v.border_color(tokens::FOCUS_RING))
        .map(crate::focus::feedback)
        .child(
            text(value)
                .min_w_0()
                .flex_shrink(1.)
                .max_w(move || px(max_text_width()))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens::INK)
                .text_size(move || px(ctx.get().controls().typography.label))
                .number_of_lines(1),
        )
        .child(dynamic(move || {
            icon(
                tokens::icons::CHEVRON_DOWN,
                ctx.get().controls().scale.icon * 0.75,
                || tokens::MUTED.rgba(),
            )
        }))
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

pub const SPINNER_PERIOD_MS: f32 = 900.;

pub(crate) fn switch_colors(palette: &tokens::UiPalette, checked: bool) -> (Rgba, Rgba) {
    if let Some(fill) = palette.accent_fill {
        return (
            if checked { fill } else { palette.input },
            palette.on_accent,
        );
    }
    let tint = if checked {
        palette.accent.opacity(0.62)
    } else {
        palette.ink.opacity(0.24)
    };
    let thumb = if palette.is_dark {
        palette.ink
    } else {
        palette.surface
    };
    (palette.background.blend(tint), thumb)
}

pub fn loading_spinner(size: f32, color: impl Fn() -> Rgba + Copy + 'static) -> View {
    let turn = animated_value(0.0);
    let spin = Animation::timing(&turn, 360.0, Timing::new(SPINNER_PERIOD_MS, Easing::Linear))
        .looped(None);
    let running = spin.clone();
    effect(move || {
        if reduce_motion() {
            running.stop();
            turn.set(0.0);
        } else {
            turn.set(0.0);
            let _ = running.start();
        }
    });
    cleanup(move || spin.stop());

    let center = size * 0.5;
    let stroke = 1.75_f32;
    let radius = (center - stroke).max(1.);
    let start = -std::f32::consts::FRAC_PI_2;
    let end = start + 0.75 * std::f32::consts::TAU;
    view()
        .test_id("loading-spinner")
        .size(px(size))
        .flex_none()
        .bind_rotate(&turn)
        .child(
            canvas(move || {
                Painter::new()
                    .stroke_color(color())
                    .line_width(px(stroke))
                    .line_cap(nsh_core::canvas::LineCap::Round)
                    .begin_path()
                    .arc(
                        px(center),
                        px(center),
                        px(radius),
                        radians(start),
                        radians(end),
                    )
                    .stroke()
            })
            .size(px(size)),
        )
}

pub fn switch_indicator(
    ctx: Memo<impl ControlContext>,
    checked: impl Fn() -> bool + Copy + 'static,
) -> View {
    let state = Control::new(ctx, || false, checked, || true);
    switch_indicator_inner(&state)
}

fn switch_indicator_inner(state: &Control) -> View {
    let height = |s: &dyn ControlState| match s.style().layout {
        ControlLayout::Phone => 20.,
        ControlLayout::Tv => 22.,
        ControlLayout::Desktop => 16.,
    };
    let desktop = |s: &dyn ControlState| s.style().layout == ControlLayout::Desktop;
    let travel = move |s: &dyn ControlState| if desktop(s) { 13. } else { height(s) * 0.8 };
    let colors =
        move |s: &dyn ControlState| crate::palette::with_palette(|p| switch_colors(p, s.active()));
    view()
        .flex_none()
        .w(state.bind(move |s| px(height(s) + travel(s))))
        .h(state.bind(move |s| px(height(s))))
        .rounded(px(tokens::radius::PILL))
        .bg(state.bind(move |s| colors(s).0))
        .transition_colors()
        .duration(140.)
        .ease_out()
        .p(px(2.))
        .child(
            view()
                .flex_none()
                .size(state.bind(move |s| px(height(s) - 4.)))
                .translate_x(state.bind(move |s| px(if s.active() { travel(s) } else { 0. })))
                .transition_transform()
                .ease_spring(tokens::motion::selection())
                .rounded(px(tokens::radius::PILL))
                .bg(state.bind(move |s| colors(s).1)),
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
        crate::sheet::popover_surface(view())
            .w(move || px((ctx.get().controls().safe_width - 24.).clamp(0., 264.)))
            .px(px(tokens::space::MD))
            .py(px(tokens::space::SM))
            .child(
                text(help)
                    .text_size(move || px(ctx.get().controls().typography.label))
                    .line_height(move || ctx.get().controls().typography.body_line())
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
        .hit_slop(move || touch_insets(ctx.get(), 26., None))
        .rounded(px(tokens::radius::PILL))
        .active(|s| s.bg(tokens::PRESSED))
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
    .on_press(move || {
        if enabled() {
            on_press();
        }
    })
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
    let note = subtitle.into();
    let remote_help = matches!(note, RowNote::Help(..))
        && ctx.get_untracked().controls().layout == ControlLayout::Tv;
    let (subtitle, help) = match note {
        RowNote::Subtitle(sub) => (sub, None),
        RowNote::Help(_, help) if remote_help => (Some(help.into()), None),
        RowNote::Help(id, help) => (None, Some(help_button(ctx, id, help))),
    };
    let state = Control::new(ctx, focused, || false, || true);
    control_row_inner(
        &state,
        leading_icon,
        title,
        subtitle,
        help,
        remote_help,
        trailing.into_element(),
        stacked,
    )
}

#[allow(clippy::too_many_arguments)]
fn control_row_inner(
    state: &Control,
    leading_icon: Option<&'static str>,
    title: Reactive<SharedString>,
    subtitle: Option<SharedString>,
    help: Option<View>,
    remote_help: bool,
    trailing: AnyElement,
    stacked: bool,
) -> View {
    view()
        .group()
        .w_full()
        .when(!stacked, |v| v.flex_row().items_center())
        .when(stacked, |v| v.flex_col().items_start())
        .gap(px(if stacked {
            tokens::space::SM
        } else {
            tokens::space::SM + 2.
        }))
        .min_h(state.bind(|s| {
            px(match s.style().layout {
                ControlLayout::Tv => 56.,
                ControlLayout::Desktop => 44.,
                ControlLayout::Phone => 48.,
            })
        }))
        .px(px(tokens::space::MD))
        .py(px(6.))
        .rounded(state.bind(|s| px(s.style().radii.small)))
        .border(state.bind(|s| px(s.style().scale.focus_border)))
        .border_color(state.bind(|s| {
            if s.ring() {
                tokens::FOCUS_RING.rgba()
            } else {
                tokens::transparent()
            }
        }))
        .bg(state.bind(|s| {
            if s.ring() {
                tokens::FOCUS_SURFACE.rgba()
            } else {
                tokens::transparent()
            }
        }))
        .hover(|s| s.bg(move || tokens::HOVER.rgba().opacity(0.6)))
        .active(|s| s.bg(tokens::PRESSED))
        .map(crate::focus::feedback)
        .label(title.clone())
        .when_some(leading_icon, |v, source| state.leading_icon(v, source))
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
                                .text_size(state.bind(|s| px(s.style().typography.body)))
                                .line_height(state.bind(|s| s.style().typography.body_line()))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens::INK)
                                .number_of_lines(1),
                        )
                        .children(help),
                )
                .children(subtitle.map(|sub| {
                    when(state.bind(move |s| !remote_help || s.focused()), {
                        let size = state.bind(|s| px(s.style().typography.meta));
                        let line = state.bind(|s| s.style().typography.meta_line());
                        move || {
                            text(sub.clone())
                                .text_size(size.clone())
                                .line_height(line.clone())
                                .text_color(tokens::MUTED)
                                .number_of_lines(4)
                        }
                    })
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
    let items = labels
        .into_iter()
        .enumerate()
        .map(|(index, label)| {
            SegmentedItem::new(label).with_test_id(format!("{id}-option-{index}"))
        })
        .collect();
    SegmentedControl::new().view(
        ctx,
        items,
        move || selected.get(),
        |_| false,
        enabled,
        choose,
    )
}

pub fn selection(selected: bool) -> AccessibilityState {
    AccessibilityState {
        selected,
        ..Default::default()
    }
}

#[allow(clippy::too_many_arguments)]
pub fn speed_chip_grid(
    ctx: Memo<impl ControlContext>,
    id_prefix: &'static str,
    labels: Vec<String>,
    selected: impl Fn(usize) -> bool + Copy + 'static,
    focused: impl Fn(usize) -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    choose: impl Fn(usize) + Copy + 'static,
) -> View {
    const COLS: usize = 4;
    let rows: Vec<Vec<(usize, String)>> = labels
        .into_iter()
        .enumerate()
        .collect::<Vec<_>>()
        .chunks(COLS)
        .map(|chunk| chunk.to_vec())
        .collect();
    view()
        .test_id(&format!("{id_prefix}-grid"))
        .w_full()
        .flex_col()
        .gap(px(tokens::space::SM))
        .children(rows.into_iter().map(move |row| {
            let pad = COLS.saturating_sub(row.len());
            view()
                .w_full()
                .flex_row()
                .items_center()
                .gap(px(tokens::space::SM))
                .children(row.into_iter().map(move |(index, caption)| {
                    let is_selected = move || selected(index);
                    let is_focused = move || enabled() && shows_focus(ctx.get(), focused(index));
                    view()
                        .test_id(&format!("{id_prefix}-{index}"))
                        .element_ref(&crate::focus::reveal_focused(ctx, move || focused(index)))
                        .flex_1()
                        .min_w_0()
                        .h(move || {
                            px(if ctx.get().controls().layout == ControlLayout::Tv {
                                42.
                            } else {
                                34.
                            })
                        })
                        .hit_slop(move || touch_insets(ctx.get(), 34., Some(2.)))
                        .rounded(px(tokens::radius::SM))
                        .items_center()
                        .justify_center()
                        .border(move || {
                            px(if is_focused() {
                                focus_border_width(ctx.get())
                            } else {
                                1.
                            })
                        })
                        .border_color(move || {
                            if is_focused() {
                                tokens::FOCUS_RING.rgba()
                            } else if is_selected() {
                                tokens::ACCENT.rgba().opacity(0.4)
                            } else {
                                tokens::BORDER.rgba()
                            }
                        })
                        .bg(move || {
                            if is_selected() {
                                tokens::active_fill_rgba()
                            } else if is_focused() {
                                tokens::FOCUS_SURFACE.rgba()
                            } else {
                                tokens::SURFACE.rgba()
                            }
                        })
                        .hover(move |s| {
                            s.bg(move || {
                                if is_selected() {
                                    tokens::active_fill_rgba()
                                } else {
                                    tokens::HOVER.rgba()
                                }
                            })
                        })
                        .active(|s| s.bg(tokens::PRESSED))
                        .map(crate::focus::feedback)
                        .role(AccessibilityRole::Button)
                        .label(caption.clone())
                        .disabled(move || !enabled())
                        .opacity(move || if enabled() { 1. } else { 0.45_f32 })
                        .accessibility_state(move || AccessibilityState {
                            disabled: !enabled(),
                            ..selection(is_selected() || is_focused())
                        })
                        .on_press(move || {
                            if enabled() {
                                choose(index);
                            }
                        })
                        .child(dynamic(move || {
                            let active = is_selected();
                            text(caption.clone())
                                .font_family("monospace")
                                .text_size(px(13.5))
                                .font_weight(if active {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(move || {
                                    (if active || is_focused() {
                                        tokens::ACCENT
                                    } else {
                                        tokens::INK
                                    })
                                    .rgba()
                                })
                                .number_of_lines(1)
                        }))
                }))
                .children((0..pad).map(|_| view().flex_1().min_w_0()))
        }))
}
