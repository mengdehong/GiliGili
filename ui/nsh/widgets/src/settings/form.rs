use super::*;
use crate::controls::{icon_button, switch_indicator, switch_state};
use crate::focus::{focus_border_width, shows_focus};
use crate::icons::{MOVE_DOWN, MOVE_UP};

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
    let two_columns = stacked && swatch;
    view()
        .flex_row()
        .items_center()
        .flex_wrap()
        .when(stacked, |v| v.w_full())
        .when(!stacked, |v| v.max_w(px(430.)))
        .rounded(px(10.))
        .p(px(2.))
        .bg(move || tokens::INK.rgba().opacity(0.04))
        .children(labels.into_iter().enumerate().map(move |(i, label)| {
            let active = move || selected() == i;
            view()
                .flex_row()
                .items_center()
                .justify_center()
                .when(two_columns, |v| v.w(relative(0.5)))
                .px(px(if two_columns { 2. } else { 10. }))
                .min_h(px(30.))
                .gap(px(6.))
                .rounded(px(8.))
                .role(AccessibilityRole::Button)
                .label(label.clone())
                .accessibility_state(move || controls::selection(active()))
                .disabled(move || !enabled())
                .bg(move || {
                    if active() {
                        tokens::ACCENT.rgba().opacity(0.12)
                    } else {
                        tokens::transparent()
                    }
                })
                .hover(|v| v.bg(tokens::HOVER))
                .active(|v| v.opacity(0.7))
                .children(swatch.then(|| sample(i)))
                .child(
                    text(label)
                        .number_of_lines(1)
                        .text_size(px(13.))
                        .text_color(move || {
                            if active() {
                                tokens::ACCENT.rgba()
                            } else {
                                tokens::INK.rgba().opacity(0.78)
                            }
                        }),
                )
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
                    return view().w(px(42.));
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
    nsh_core::element::input()
        .element_ref(&target)
        .test_id(id)
        .flex_1()
        .h(move || px(ctx.get().controls().scale.button))
        .px(px(tokens::space::MD))
        .rounded(px(tokens::radius::MD))
        .bg(tokens::RAISED)
        .border(move || px(focus_border_width(ctx.get())))
        .border_color(move || {
            if shows_focus(ctx.get(), focused()) {
                tokens::FOCUS_RING.rgba()
            } else {
                tokens::hairline()
            }
        })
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

pub(super) fn slider_index(fraction: f32, count: usize) -> usize {
    (fraction.clamp(0., 1.) * count.saturating_sub(1) as f32).round() as usize
}

#[allow(clippy::too_many_arguments)]
pub fn slider(
    title: &'static str,
    labels: Vec<String>,
    stacked: bool,
    selected: impl Fn() -> usize + Copy + 'static,
    saved: impl Fn() -> String + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    preview: impl Fn(Option<usize>) + Copy + 'static,
    commit: impl Fn(usize) + Copy + 'static,
) -> View {
    let count = labels.len();
    let draft = signal(None::<usize>);
    let width = stored(0.);
    let fraction = move || {
        let index = draft.get().unwrap_or_else(selected);
        (index as f32 / count.saturating_sub(1).max(1) as f32).min(1.)
    };
    let update = move |event: &ResponderEvent| {
        if width.get() > 0. && enabled() && count > 1 {
            let index = slider_index(event.location.x.0 / width.get(), count);
            if draft.get_untracked() != Some(index) {
                draft.set(Some(index));
                preview(Some(index));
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
            if save && enabled() {
                commit(index);
            }
            preview(None);
        }
    };
    view()
        .flex_row()
        .items_center()
        .gap(px(12.))
        .when(stacked, |v| v.w_full())
        .when(!stacked, |v| v.w(px(322.)))
        .child(
            view()
                .flex_1()
                .h(px(34.))
                .justify_center()
                .role(AccessibilityRole::Adjustable)
                .focusable(true)
                .accessibility_value(move || {
                    Some(nsh_core::AccessibilityValue {
                        min: Some(0.),
                        max: Some(count.saturating_sub(1) as f32),
                        now: Some(draft.get().unwrap_or_else(selected) as f32),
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
                    _ => {}
                })
                .label(title)
                .disabled(move || !enabled() || count < 2)
                .on_layout(move |b: &Bounds<Points>| {
                    width.replace(b.size.width.0);
                })
                .claim_touches(TouchClaim::on_start().ask(move |request: &ClaimRequest| {
                    if enabled() && count > 1 {
                        request.claim();
                    }
                }))
                .keep_touches(true)
                .on_responder_grant(update)
                .on_responder_move(update)
                .on_responder_release(move |_: &ResponderEvent| finish(true))
                .on_responder_terminate(move |_: &ResponderEvent| finish(false))
                .child(
                    view()
                        .pointer_events(PointerEvents::None)
                        .h(px(3.))
                        .w_full()
                        .rounded(px(2.))
                        .bg(|| tokens::ACCENT.rgba().opacity(0.2))
                        .child(
                            view()
                                .h_full()
                                .w(move || relative(fraction()))
                                .rounded(px(2.))
                                .bg(tokens::ACCENT),
                        )
                        .child(
                            view()
                                .absolute()
                                .left(move || relative(fraction()))
                                .ml(px(-7.))
                                .top(px(-5.5))
                                .size(px(14.))
                                .rounded(px(7.))
                                .bg(tokens::ACCENT),
                        ),
                ),
        )
        .child(
            text(move || {
                draft
                    .get()
                    .and_then(|i| labels.get(i).cloned())
                    .unwrap_or_else(saved)
            })
            .w(px(64.))
            .text_size(px(13.))
            .text_color(tokens::INK),
        )
}

#[derive(Clone, PartialEq)]
pub struct Range {
    pub title: &'static str,
    pub values: Vec<String>,
    pub selected: usize,
    pub reset: Option<usize>,
    pub stacked: bool,
}

impl Range {
    pub fn view(
        self,
        ctx: Memo<impl ControlContext>,
        selected: impl Fn() -> usize + Copy + 'static,
        preview: impl Fn(Option<usize>) + Copy + 'static,
        commit: impl Fn(usize) + Copy + 'static,
    ) -> View {
        let Self {
            title,
            values,
            reset,
            stacked,
            ..
        } = self;
        let saved = stored(values.clone());
        let range = slider(
            title,
            values,
            stacked,
            selected,
            move || saved.with(|labels| labels.get(selected()).cloned().unwrap_or_default()),
            || true,
            preview,
            commit,
        );
        let controls = view()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .when(stacked, |v| v.flex_1())
            .child(
                view()
                    .when(stacked, |v| v.flex_1())
                    .child(range.when(!stacked && reset.is_some(), |v| v.w(px(266.)))),
            )
            .children(reset.map(|reset| {
                controls::render_icon_button(
                    ctx,
                    crate::icons::REFRESH,
                    "恢复默认",
                    Some(24.),
                    || false,
                    || false,
                    move || selected() != reset,
                    move || commit(reset),
                )
                .label(format!("恢复默认{title}"))
                .focusable(true)
            }));
        controls::control_row(ctx, None, title, None, controls, || false, stacked)
            .px(px(14.))
            .py(px(3.))
    }
}
