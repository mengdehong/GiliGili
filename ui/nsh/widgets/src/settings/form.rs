use super::*;
use crate::controls::{icon_button, switch_indicator, switch_state};
use crate::focus::shows_focus;
use crate::icons::{MOVE_DOWN, MOVE_UP};

const SEGMENT_FONT: f32 = 13.;
const SEGMENT_PADDING: f32 = 7.;
const SWATCH_GAP: f32 = 5.;
pub const SEGMENT_HEIGHT: f32 = 32.;
pub const SEGMENT_INSET: f32 = 3.;

pub fn stepper(
    ctx: Memo<impl ControlContext>,
    id: &'static str,
    title: &'static str,
    readout: View,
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
                        .border_l(tokens::hairline_width)
                        .border_r(tokens::hairline_width)
                        .border_color(tokens::hairline)
                        .items_center()
                        .child(readout),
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
    let gaps = labels.len().saturating_sub(1) as f32 * SEGMENT_INSET;
    width * labels.len() as f32 + gaps + 2. * SEGMENT_INSET + 2.
}

pub fn segment_trough<T>(
    items: &[T],
    columns: usize,
    stretch_rows: bool,
    cell: impl Fn(usize, &T) -> View,
) -> View {
    let columns = columns.max(1);
    let mut group = view()
        .flex_col()
        .gap(px(SEGMENT_INSET))
        .p(px(SEGMENT_INSET))
        .rounded(px(tokens::radius::MD))
        .bg(tokens::BG)
        .border(tokens::hairline_width)
        .border_color(tokens::BORDER);
    for (row_index, row) in items.chunks(columns).enumerate() {
        let base = row_index * columns;
        group = group.child(
            view()
                .flex_row()
                .items_center()
                .gap(px(SEGMENT_INSET))
                .when(stretch_rows, |v| v.w_full())
                .children(
                    row.iter()
                        .enumerate()
                        .map(|(col, item)| cell(base + col, item)),
                ),
        );
    }
    group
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
    let columns = if two_columns {
        labels.len().div_ceil(2)
    } else {
        labels.len()
    };
    let height = if stacked && swatch {
        tokens::MIN_TOUCH_TARGET
    } else {
        SEGMENT_HEIGHT
    };
    let width = (!stacked).then(|| segments_width(&labels, swatch));
    segment_trough(&labels, columns, true, |i, label| {
        let active = move || selected() == i;
        let label = label.clone();
        view()
            .relative()
            .flex_row()
            .items_center()
            .justify_center()
            .flex_1()
            .min_w_0()
            .when(vertical_swatch, |v| v.flex_col())
            .px(px(if stacked { 2. } else { SEGMENT_PADDING }))
            .min_h(px(height))
            .gap(px(if vertical_swatch { 2. } else { SWATCH_GAP }))
            .rounded(px(tokens::radius::SEGMENT))
            .when(!two_columns, |v| {
                v.hit_slop(controls::touch_insets_for_height(height, Some(0.)))
            })
            .role(AccessibilityRole::Button)
            .label(label.clone())
            .accessibility_state(move || AccessibilityState {
                disabled: !enabled(),
                ..controls::selection(active())
            })
            .disabled(move || !enabled())
            .opacity(move || if enabled() { 1. } else { 0.45_f32 })
            .bg(move || tokens::segment_fill(active(), false))
            .hover(move |v| v.bg(move || tokens::segment_fill(active(), true)))
            .active(|v| v.opacity(0.76))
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
                            tokens::INK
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
    })
    .when(stacked, |v| v.w_full())
    .when_some(width, |v, w| v.w(px(w)))
    .when(!two_columns, |v| {
        v.hit_slop(controls::touch_insets_for_height(
            height + 2. * SEGMENT_INSET,
            Some(0.),
        ))
    })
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

const TRACK_HEIGHT: f32 = 4.;
pub const THUMB_SIZE: f32 = 15.;

pub fn slider_track<S: Styled>(style: S) -> S {
    style
        .h(px(TRACK_HEIGHT))
        .rounded_full()
        .bg(|| tokens::INK.rgba().opacity(0.2))
}

pub fn slider_thumb<S: Styled>(style: S) -> S {
    style
        .size(px(THUMB_SIZE))
        .rounded_full()
        .bg(tokens::ACCENT)
        .transition_transform()
        .duration(tokens::motion::FEEDBACK_MS)
        .ease_out()
}

pub(super) fn slider_index(fraction: f32, count: usize) -> usize {
    (fraction.clamp(0., 1.) * count.saturating_sub(1) as f32).round() as usize
}

pub fn slider_readout_min_width(compact: bool) -> f32 {
    if compact { 58. } else { 64. }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SliderStyle {
    Compact,
    Standard,
    Levels,
}

impl SliderStyle {
    pub fn width(self) -> f32 {
        match self {
            Self::Compact => 226.,
            Self::Standard | Self::Levels => 322.,
        }
    }
}

const LEVEL_INSET: f32 = 12.;

fn level_track(count: usize, index: Memo<usize>, draft: Signal<Option<usize>>) -> View {
    const AXIS: f32 = 15.;
    let last = count.saturating_sub(1).max(1);
    let position = move |i: usize| relative(i as f32 / last as f32);
    let show_minor_label = signal(false);
    let ticks = (0..count).map(move |i| {
        let major = i.is_multiple_of(3) || i == last;
        let active = move || index.get() == i;
        let half = move || match (active(), major) {
            (true, _) => 7.,
            (_, true) => 5.,
            _ => 3.,
        };
        view()
            .absolute()
            .top_0()
            .left(position(i))
            .ml(px(-LEVEL_INSET))
            .w(px(2. * LEVEL_INSET))
            .h_full()
            .items_center()
            .child(
                view()
                    .test_id(&format!("settings-level-{i}"))
                    .mt(move || px(AXIS - half()))
                    .h(move || px(2. * half() + 1.))
                    .w(move || px(if active() { 5. } else { 1. }))
                    .rounded(px(2.))
                    .bg(move || {
                        let level = index.get();
                        if i <= level && level != 0 {
                            tokens::ACCENT.rgba()
                        } else if major {
                            tokens::MUTED.rgba()
                        } else {
                            tokens::MUTED.rgba().opacity(0.7)
                        }
                    })
                    .scale(move || {
                        if active() && draft.get().is_some() {
                            1.12_f32
                        } else {
                            1.
                        }
                    }),
            )
            .child(
                text(if i == 0 {
                    "关".to_owned()
                } else {
                    i.to_string()
                })
                .absolute()
                .top(px(AXIS + 10.))
                .w_full()
                .text_center()
                .tabular_nums()
                .text_size(px(11.))
                .max_font_size_multiplier(1.15_f32)
                .line_height(px(14.))
                .number_of_lines(1)
                .opacity(move || {
                    if major || active() && show_minor_label.get() {
                        1_f32
                    } else {
                        0.
                    }
                })
                .text_color(move || {
                    if active() && i != 0 {
                        tokens::ACCENT
                    } else {
                        tokens::MUTED
                    }
                    .rgba()
                }),
            )
    });
    view()
        .w_full()
        .h_full()
        .pointer_events(PointerEvents::None)
        .accessibility_elements_hidden(true)
        .on_layout(move |bounds: &Bounds<Points>| {
            show_minor_label.set(bounds.size.width.0 >= 16. * last as f32);
        })
        .child(
            view()
                .test_id("settings-level-axis")
                .absolute()
                .top(px(AXIS))
                .h(px(1.))
                .w_full()
                .bg(|| tokens::MUTED.rgba().opacity(0.5))
                .child(
                    view()
                        .h_full()
                        .w(move || position(index.get()))
                        .bg(tokens::ACCENT),
                ),
        )
        .children(ticks)
}

#[allow(clippy::too_many_arguments)]
pub fn slider(
    title: &'static str,
    labels: Vec<String>,
    stacked: bool,
    style: SliderStyle,
    selected: impl Fn() -> usize + Copy + 'static,
    draft: Signal<Option<usize>>,
    saved: impl Fn() -> String + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    commit: impl Fn(usize) + Copy + 'static,
    trailing: impl FnOnce(Memo<String>) -> View,
) -> View {
    let count = labels.len();
    let width = stored(0.);
    let (inset, gap) = match style {
        SliderStyle::Levels => (LEVEL_INSET, 12.),
        SliderStyle::Compact => (THUMB_SIZE * 0.5, 3.),
        SliderStyle::Standard => (THUMB_SIZE * 0.5, 7.),
    };
    let available = move || count > 1 && enabled();
    let index = computed(move || {
        draft
            .get()
            .unwrap_or_else(selected)
            .min(count.saturating_sub(1))
    });
    let fraction = move || index.get() as f32 / count.saturating_sub(1).max(1) as f32;
    let readout = computed(move || {
        draft
            .get()
            .and_then(|i| labels.get(i).cloned())
            .unwrap_or_else(saved)
    });
    let update = move |event: &ResponderEvent| {
        let travel = width.get() - 2. * inset;
        if travel > 0. && available() {
            let index = slider_index((event.location.x.0 - inset) / travel, count);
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
        .gap(px(gap))
        .when(stacked, |v| v.w_full())
        .when(!stacked, |v| v.w(px(style.width())))
        .max_w_full()
        .opacity(move || if available() { 1_f32 } else { 0.45 })
        .child(
            view()
                .flex_1()
                .h(px(tokens::MIN_TOUCH_TARGET))
                .px(px(inset))
                .group()
                .justify_center()
                .accessible(true)
                .role(AccessibilityRole::Adjustable)
                .focusable(true)
                .accessibility_orientation(Some(nsh_core::geometry::Axis::Horizontal))
                .accessibility_actions(
                    ["increment", "decrement"]
                        .map(|name| nsh_core::AccessibilityActionDef {
                            name: name.into(),
                            label: None,
                        })
                        .to_vec(),
                )
                .accessibility_value(move || {
                    Some(nsh_core::AccessibilityValue {
                        min: Some(0.),
                        max: Some(count.saturating_sub(1) as f32),
                        now: Some(index.get() as f32),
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
                .when(style == SliderStyle::Levels, |v| {
                    v.test_id("settings-level-slider").child(
                        view()
                            .absolute()
                            .inset_0()
                            .rounded(px(tokens::radius::SM))
                            .pointer_events(PointerEvents::None)
                            .group_focus_visible(|v| v.border_color(tokens::FOCUS_RING).border_2()),
                    )
                })
                .child(match style {
                    SliderStyle::Levels => level_track(count, index, draft),
                    _ => slider_track(view())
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
                }),
        )
        .child(trailing(readout))
}
