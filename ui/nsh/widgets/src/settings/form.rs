use super::*;
use crate::controls::{icon_button, switch_indicator, switch_state};
use crate::focus::shows_focus;
use crate::icons::{MOVE_DOWN, MOVE_UP};

const SEGMENT_FONT: f32 = 13.;
const SEGMENT_GAP: f32 = 2.;
const SEGMENT_INSET: f32 = 3.;
const SEGMENT_PADDING: f32 = 5.;
const SWATCH_GAP: f32 = 5.;

pub fn stepper(
    ctx: Memo<impl ControlContext>,
    id: &'static str,
    title: &'static str,
    value: impl Fn() -> String + 'static,
    reset: Option<&'static str>,
    enabled: impl Fn(isize) -> bool + Copy + 'static,
    change: impl Fn(isize) + Copy + 'static,
) -> View {
    let step = move |label: &'static str, name: &'static str, delta| {
        let action = if delta < 0 { "decrease" } else { "increase" };
        button(
            ctx,
            None,
            label,
            ButtonVariant::Ghost,
            || false,
            || false,
            move || enabled(delta),
            move || change(delta),
        )
        .label(format!("{name}{title}"))
        .test_id(&format!("{id}-{action}"))
        .size(px(36.))
    };
    view()
        .flex_row()
        .items_center()
        .gap(px(tokens::space::XS))
        .children(reset.map(|label| {
            controls::render_icon_button(
                ctx,
                crate::icons::UNDO,
                label,
                Some(34.),
                || false,
                || false,
                move || enabled(0),
                move || change(0),
            )
            .test_id(&format!("{id}-reset"))
        }))
        .child(
            view()
                .flex_row()
                .items_center()
                .rounded(move || px(ctx.get().controls().radii.small))
                .border(tokens::hairline_width)
                .border_color(tokens::BORDER)
                .bg(tokens::BG)
                .child(step("−", "减少", -1))
                .child(
                    view()
                        .self_stretch()
                        .justify_center()
                        .min_w(move || px(76. * font_scale()))
                        .border_l(tokens::hairline_width)
                        .border_r(tokens::hairline_width)
                        .border_color(tokens::hairline)
                        .items_center()
                        .child(
                            text(value)
                                .tabular_nums()
                                .font_weight(FontWeight::MEDIUM)
                                .text_size(move || px(ctx.get().controls().typography.label))
                                .text_color(tokens::INK)
                                .number_of_lines(1),
                        ),
                )
                .child(step("+", "增加", 1)),
        )
}

pub fn segments_width(labels: &[String], swatch: bool) -> f32 {
    let font = format!("500 {}px sans-serif", SEGMENT_FONT * font_scale());
    let longest = labels
        .iter()
        .map(|label| measure_text(&font, label).0)
        .fold(0., f32::max);
    let extra = if swatch {
        SWATCH_WIDTH + SWATCH_GAP
    } else {
        0.
    };
    let width = (longest.ceil() + 2. * SEGMENT_PADDING + extra).max(tokens::MIN_TOUCH_TARGET);
    width * labels.len() as f32
        + SEGMENT_GAP * labels.len().saturating_sub(1) as f32
        + 2. * SEGMENT_INSET
}

#[allow(clippy::too_many_arguments)]
pub fn segments(
    id: &'static str,
    labels: Vec<String>,
    selected: impl Fn() -> usize + Copy + 'static,
    stacked: bool,
    swatch: bool,
    sample: impl Fn(usize) -> View,
    enabled: impl Fn() -> bool + Copy + 'static,
    choose: impl Fn(usize, bool) + Copy + 'static,
) -> View {
    let two_columns = stacked && swatch && labels.len() > 3;
    let vertical_swatch = stacked && swatch && !two_columns;
    let height = if stacked && swatch {
        tokens::MIN_TOUCH_TARGET
    } else {
        28.
    };
    view()
        .flex_row()
        .items_center()
        .when(two_columns, |v| v.flex_wrap())
        .when(stacked, |v| v.w_full())
        .when(!stacked, |v| v.w(px(segments_width(&labels, swatch))))
        .rounded(px(tokens::radius::MD))
        .p(px(SEGMENT_INSET))
        .when(!two_columns, |v| v.gap(px(SEGMENT_GAP)))
        .hit_slop(controls::touch_insets_for_height(
            height + 2. * SEGMENT_INSET,
            Some(0.),
        ))
        .bg(tokens::SEGMENT_TROUGH)
        .children(labels.into_iter().enumerate().map(move |(i, label)| {
            let active = move || selected() == i;
            view()
                .relative()
                .flex_row()
                .items_center()
                .justify_center()
                .when(two_columns, |v| v.w(relative(0.5)))
                .when(!two_columns, |v| v.flex_1().min_w_0())
                .when(vertical_swatch, |v| v.flex_col())
                .px(px(if stacked { 2. } else { SEGMENT_PADDING }))
                .min_h(px(height))
                .gap(px(if vertical_swatch {
                    SEGMENT_GAP
                } else {
                    SWATCH_GAP
                }))
                .rounded(px(tokens::radius::SM))
                .when(!two_columns, |v| {
                    v.hit_slop(controls::touch_insets_for_height(
                        height,
                        Some(SEGMENT_GAP * 0.5),
                    ))
                })
                .role(AccessibilityRole::Button)
                .label(label.clone())
                .accessibility_state(move || AccessibilityState {
                    disabled: !enabled(),
                    ..controls::selection(active())
                })
                .disabled(move || !enabled())
                .opacity(move || if enabled() { 1. } else { 0.45_f32 })
                .hover(move |v| {
                    v.bg(move || {
                        if active() {
                            tokens::transparent()
                        } else {
                            tokens::INK.rgba().opacity(0.04)
                        }
                    })
                })
                .active(|v| v.opacity(0.76))
                .child(when(active, || {
                    controls::segment_thumb_layer(tokens::radius::SM)
                }))
                .children(swatch.then(|| sample(i)))
                .child(dynamic(move || {
                    let is_active = active();
                    text(label.clone())
                        .min_w_0()
                        .flex_shrink(1.)
                        .number_of_lines(1)
                        .text_size(px(SEGMENT_FONT))
                        .font_weight(if is_active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(move || {
                            (if is_active {
                                tokens::ACCENT
                            } else {
                                tokens::MUTED
                            })
                            .rgba()
                        })
                }))
                .test_id(&format!("{}-option-{i}", id))
                .on_press(move || {
                    if enabled() {
                        choose(i, active());
                    }
                })
        }))
}

pub struct OrderEntry {
    pub name: &'static str,
    pub id: String,
    pub detail: &'static str,
    pub visible: bool,
    pub startup: bool,
    pub index: usize,
    pub len: usize,
    pub remote: bool,
}

pub fn order_entry(
    ctx: Memo<impl ControlContext>,
    button: View,
    entry: OrderEntry,
    enabled: impl Fn() -> bool + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    reorder: impl Fn(isize) + Copy + 'static,
) -> View {
    let OrderEntry {
        name,
        id,
        detail,
        visible,
        index,
        len,
        remote: is_remote,
        ..
    } = entry;
    let title = button
        .flex_row()
        .items_center()
        .gap(px(tokens::space::SM))
        .role(AccessibilityRole::Switch)
        .label(if detail.is_empty() {
            name.to_owned()
        } else {
            format!("{name}，{detail}")
        })
        .test_id(&id)
        .disabled(move || !enabled())
        .accessibility_state(move || {
            switch_state(visible, shows_focus(ctx.get(), focused()), enabled())
        })
        .child(
            text(name)
                .flex_1()
                .min_w_0()
                .text_size(move || px(ctx.get().controls().typography.body))
                .text_color(if visible { tokens::INK } else { tokens::MUTED })
                .number_of_lines(1),
        )
        .children((!detail.is_empty()).then(|| {
            text(detail)
                .text_size(move || px(ctx.get().controls().typography.meta))
                .text_color(if entry.startup {
                    tokens::ACCENT
                } else {
                    tokens::MUTED
                })
                .number_of_lines(1)
        }))
        .child(
            switch_indicator(ctx, move || visible)
                .opacity(move || if enabled() { 1. } else { 0.45_f32 }),
        );

    view()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex_row()
        .items_center()
        .child(title)
        .when(!is_remote, |v| {
            let move_button = |up: bool, enabled: bool| {
                if !enabled {
                    return view().w(move || px(ctx.get().controls().scale.button));
                }
                let (delta, glyph, caption, suffix) = if up {
                    (-1, MOVE_UP, "上移", "up")
                } else {
                    (1, MOVE_DOWN, "下移", "down")
                };
                icon_button(
                    ctx,
                    glyph,
                    caption,
                    || false,
                    || false,
                    move || {
                        reorder(delta);
                    },
                )
                .label(format!("{caption}{name}"))
                .test_id(&format!("{id}-{suffix}"))
            };
            v.child(move_button(true, index > 0))
                .child(move_button(false, index + 1 < len))
        })
}

#[allow(clippy::too_many_arguments)]
pub fn field(
    ctx: Memo<impl ControlContext>,
    id: &'static str,
    placeholder: &'static str,
    limit: u32,
    target: ElementRef,
    draft: Signal<String>,
    focused: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
) -> nsh_core::element::Input {
    controls::field_surface(nsh_core::element::input(), ctx, focused)
        .element_ref(&target)
        .test_id(id)
        .flex_1()
        .h(move || px(ctx.get().controls().scale.button))
        .opacity(move || if enabled() { 1_f32 } else { 0.45 })
        .placeholder(placeholder)
        .placeholder_color(Hsla::from(tokens::MUTED.rgba()))
        .max_length(limit)
        .value(draft)
        .text_color(tokens::INK)
        .text_size(move || px(ctx.get().controls().typography.body))
        .disabled(move || !enabled())
        .return_key_type(ReturnKeyType::Done)
        .on_change(move |s: &str| draft.set(s.to_owned()))
}

const TRACK_HEIGHT: f32 = 5.;
pub const THUMB_SIZE: f32 = 14.;

pub fn slider_track<S: Styled>(style: S) -> S {
    style
        .h(px(TRACK_HEIGHT))
        .rounded_full()
        .bg(|| tokens::ACCENT.rgba().opacity(0.20))
}

pub fn slider_thumb<S: Styled>(style: S) -> S {
    style
        .size(px(THUMB_SIZE))
        .rounded_full()
        .bg(tokens::ACCENT)
        .border(tokens::hairline_width)
        .border_color(tokens::hairline_strong)
        .transition_transform()
        .duration(tokens::motion::FEEDBACK_MS)
        .ease_out()
}

pub(super) fn slider_index(fraction: f32, count: usize) -> usize {
    (fraction.clamp(0., 1.) * count.saturating_sub(1) as f32).round() as usize
}

pub(super) fn slider_readout_min_width(compact: bool) -> f32 {
    if compact { 58. } else { 64. }
}

#[allow(clippy::too_many_arguments)]
pub fn slider(
    title: &'static str,
    labels: Vec<String>,
    stacked: bool,
    compact: bool,
    selected: impl Fn() -> usize + Copy + 'static,
    draft: Signal<Option<usize>>,
    saved: impl Fn() -> String + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    commit: impl Fn(usize) + Copy + 'static,
) -> View {
    let count = labels.len();
    let width = stored(0.);
    let available = move || count > 1 && enabled();
    let index = move || {
        draft
            .get()
            .unwrap_or_else(selected)
            .min(count.saturating_sub(1))
    };
    let fraction = move || index() as f32 / count.saturating_sub(1).max(1) as f32;
    let readout = computed(move || {
        draft
            .get()
            .and_then(|i| labels.get(i).cloned())
            .unwrap_or_else(saved)
    });
    let update = move |event: &ResponderEvent| {
        let travel = width.get() - THUMB_SIZE;
        if travel > 0. && available() {
            let index = slider_index((event.location.x.0 - THUMB_SIZE * 0.5) / travel, count);
            if draft.get_untracked() != Some(index) {
                draft.set(Some(index));
            }
        }
    };
    let adjust = move |delta: isize| {
        if enabled()
            && let Some(index) = destination(selected(), delta, count)
        {
            commit(index);
        }
    };
    let finish = move |save: bool| {
        if let Some(index) = draft.get_untracked() {
            draft.set(None);
            if save && available() && index < count {
                commit(index);
            }
        }
    };
    view()
        .flex_row()
        .items_center()
        .gap(px(if compact && !stacked { 8. } else { 12. }))
        .when(stacked, |v| v.w_full())
        .when(!stacked, |v| v.w(px(if compact { 184. } else { 322. })))
        .max_w_full()
        .opacity(move || if available() { 1_f32 } else { 0.45 })
        .child(
            view()
                .flex_1()
                .h(px(34.))
                .px(px(THUMB_SIZE * 0.5))
                .group()
                .hit_slop(controls::touch_insets_for_height(34., Some(0.)))
                .justify_center()
                .role(AccessibilityRole::Adjustable)
                .focusable(true)
                .accessibility_value(move || {
                    Some(nsh_core::AccessibilityValue {
                        min: Some(0.),
                        max: Some(count.saturating_sub(1) as f32),
                        now: Some(index() as f32),
                        text: Some(readout.get().into()),
                        ..Default::default()
                    })
                })
                .on_accessibility_action(move |name: &str| match name {
                    "increment" => adjust(1),
                    "decrement" => adjust(-1),
                    _ => {}
                })
                .on_key_down(move |event: &KeyEvent| match event.key.as_str() {
                    "ArrowLeft" | "ArrowDown" => adjust(-1),
                    "ArrowRight" | "ArrowUp" => adjust(1),
                    "Home" if available() => commit(0),
                    "End" if available() => commit(count - 1),
                    _ => {}
                })
                .label(title)
                .disabled(move || !available())
                .on_layout(move |b: &Bounds<Points>| {
                    width.replace(b.size.width.0);
                })
                .claim_touches(TouchClaim::on_start().ask(move |request: &ClaimRequest| {
                    if available() {
                        request.claim();
                    }
                }))
                .keep_touches(true)
                .on_responder_grant(update)
                .on_responder_move(update)
                .on_responder_release(move |_: &ResponderEvent| finish(true))
                .on_responder_terminate(move |_: &ResponderEvent| finish(false))
                .child(
                    slider_track(view())
                        .pointer_events(PointerEvents::None)
                        .w_full()
                        .child(
                            view()
                                .h_full()
                                .w(move || relative(fraction()))
                                .rounded_full()
                                .bg(tokens::ACCENT),
                        )
                        .child(
                            slider_thumb(view())
                                .absolute()
                                .left(move || relative(fraction()))
                                .ml(px(-THUMB_SIZE * 0.5))
                                .top(px((TRACK_HEIGHT - THUMB_SIZE) * 0.5))
                                .scale(move || if draft.get().is_some() { 1.18_f32 } else { 1. })
                                .group_focus_visible(|v| {
                                    v.border_color(tokens::FOCUS_RING).border_2()
                                })
                                .group_hover(|v| v.bg(tokens::ACCENT_HOVER)),
                        ),
                ),
        )
        .child(
            view()
                .test_id("settings-slider-readout")
                .flex_none()
                .min_w(px(slider_readout_min_width(compact)))
                .items_end()
                .child(
                    text(move || readout.get())
                        .tabular_nums()
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(13.))
                        .text_color(move || {
                            if draft.get().is_some() {
                                tokens::ACCENT
                            } else {
                                tokens::INK
                            }
                            .rgba()
                        })
                        .number_of_lines(1),
                ),
        )
}
