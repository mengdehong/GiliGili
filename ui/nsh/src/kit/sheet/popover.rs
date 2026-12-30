use super::*;
use crate::{
    kit::{
        controls::icon_button,
        focus::{focus_chrome, focus_ring_only},
    },
    style::{BACK, CLOSE},
    tokens::TypeScale,
};
use nsh_base::{SliderValue, slider};
use ui_model::settings::{numeric_value, snap_numeric};
use ui_nsh_widgets::{settings, sheet::anchored_popover};

pub struct Popover {
    pub id: &'static str,
    pub anchor: ElementRef,
    pub title: SharedString,
    pub back: bool,
    pub width: f32,
    pub rows: usize,
}

impl Popover {
    pub fn view(
        self,
        ctx: Memo<UiContext>,
        body: impl IntoElement + 'static,
        hover: impl Fn(bool) + Copy + 'static,
        dismiss: impl Fn() + Copy + 'static,
    ) -> View {
        self.view_with_row_height(ctx, None, body, hover, dismiss)
    }

    pub(crate) fn view_with_row_height(
        self,
        ctx: Memo<UiContext>,
        row_height: Option<f32>,
        body: impl IntoElement + 'static,
        hover: impl Fn(bool) + Copy + 'static,
        dismiss: impl Fn() + Copy + 'static,
    ) -> View {
        let room = signal(None::<f32>);
        let compact = row_height.is_some();
        let height = move || {
            let policy = ctx.get();
            let ideal = if let Some(h) = row_height {
                18. + h * (self.rows.saturating_sub(1) + usize::from(self.back)) as f32
            } else {
                policy.sheet_row_height() * self.rows.max(1) as f32 + 12.
            };
            let available = room.get().unwrap_or(policy.viewport.height.0);
            if compact {
                return px(ideal.min(
                    (available - policy.top_bar_height() - policy.safe_area.top - 8.).max(0.),
                ));
            }
            px(ideal
                .min(policy.viewport.height.0 * 0.68)
                .min(available)
                .max(76.))
        };
        let close = if self.back {
            (BACK, "返回")
        } else {
            (CLOSE, "关闭")
        };
        let panel = crate::kit::transition::panel(ctx)
            .test_id(self.id)
            .when(compact, |v| v.p(px(8.)))
            .w(move || px(self.width.min(ctx.get().safe_width() - 24.)))
            .h(height)
            .children((compact && self.back).then(|| back_row(self.title.clone(), dismiss)))
            .children((!compact).then(|| {
                view()
                    .flex_row()
                    .flex_none()
                    .items_center()
                    .pl(px(12.))
                    .border_b(tokens::hairline_width)
                    .border_color(tokens::hairline)
                    .child(
                        text(self.title)
                            .flex_1()
                            .min_w_0()
                            .text_size(
                                move || px(TypeScale::for_distance(ctx.get().distance).label),
                            )
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens::INK)
                            .number_of_lines(1),
                    )
                    .child(icon_button(
                        ctx,
                        close.0,
                        close.1,
                        || false,
                        || false,
                        dismiss,
                    ))
            }))
            .child(body);
        anchored_popover(
            self.anchor,
            panel,
            move || px(if ctx.get().is_tv() { 24. } else { 8. }),
            room,
            hover,
            dismiss,
        )
    }
}

pub(crate) fn slider_track(
    label: &'static str,
    maximum: u16,
    value: impl Fn() -> u16 + Copy + 'static,
    change: impl Fn(u16) + 'static,
    finish: impl Fn(u16) + 'static,
) -> View {
    let position = move |v: f64| v.round().clamp(0., f64::from(maximum)) as u16;
    view().flex_1().min_w_0().justify_center().child(
        slider()
            .step(1.)
            .min(0.)
            .max(f64::from(maximum))
            .value(move || SliderValue::Single(f64::from(value())))
            .accessibility_label(label)
            .track_style(|s| {
                s.w_full()
                    .h(px(tokens::MIN_TOUCH_TARGET))
                    .px(px(settings::THUMB_SIZE * 0.5))
                    .justify_center()
            })
            .indicator_style(settings::slider_track)
            .range_style(|s| s.h_full().bg(tokens::ACCENT).rounded_full())
            .thumb_style(settings::slider_thumb)
            .thumb_class("data-dragging:scale-110 focus-visible:border-2")
            .on_change(move |v: &SliderValue| {
                if let SliderValue::Single(v) = v {
                    change(position(*v));
                }
            })
            .on_change_end(move |v: &SliderValue| {
                if let SliderValue::Single(v) = v {
                    finish(position(*v));
                }
            }),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn step_slider(
    ctx: Memo<UiContext>,
    id: &'static str,
    label: &'static str,
    maximum: u16,
    value: impl Fn() -> u16 + Copy + 'static,
    caption: impl Fn() -> String + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    from_display: impl Fn(f64) -> u16 + Copy + 'static,
    change: impl Fn(u16) + Copy + 'static,
) -> View {
    let row = view()
        .test_id(id)
        .flex_row()
        .items_center()
        .gap(px(3.))
        .h(move || px(ctx.get().sheet_row_height()))
        .px(px(tokens::space::SM))
        .child(slider_track(label, maximum, value, change, |_| {}));
    let row = if ctx.get_untracked().is_tv() {
        row.gap(px(12.)).px(px(12.)).child(
            text(caption)
                .tabular_nums()
                .font_weight(FontWeight::MEDIUM)
                .w(px(68.))
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                .text_color(tokens::INK),
        )
    } else {
        row.child(
            settings::numeric_readout(
                id,
                label,
                caption,
                move || numeric_value(&caption()).map_or_else(String::new, |v| v.to_string()),
                || true,
                move |text| {
                    if let Some(v) = numeric_value(text) {
                        change(from_display(v).min(maximum));
                    }
                },
            )
            .w(px(66.))
            .h_full(),
        )
    };
    focus_chrome(row, ctx, focused, || false, tokens::radius::SM)
}

pub fn volume_slider(
    ctx: Memo<UiContext>,
    id: &'static str,
    value: impl Fn() -> u16 + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    change: impl Fn(u16) + Copy + 'static,
) -> View {
    step_slider(
        ctx,
        id,
        "播放器音量",
        100,
        value,
        move || format!("{}%", value()),
        focused,
        |v| snap_numeric(v, (0, 100, 1)),
        change,
    )
}

pub(crate) fn audio_delay_controls(
    ctx: Memo<UiContext>,
    id: &'static str,
    current: impl Fn() -> i32 + Copy + 'static,
    focus: Signal<usize>,
    change: impl Fn(i32) + Copy + 'static,
    reset: impl Fn() + Copy + 'static,
) -> View {
    use media_core::playback::{
        AUDIO_DELAY_MAX_MS, AUDIO_DELAY_MIN_MS, AUDIO_DELAY_STEP_MS, format_audio_delay_ms,
        normalize_audio_delay_ms,
    };
    let index =
        |ms| ((normalize_audio_delay_ms(ms) - AUDIO_DELAY_MIN_MS) / AUDIO_DELAY_STEP_MS) as u16;
    let tv = ctx.get_untracked().is_tv();
    view()
        .px(px(4.))
        .child(
            step_slider(
                ctx,
                id,
                "音画同步",
                index(AUDIO_DELAY_MAX_MS),
                move || index(current()),
                move || format_audio_delay_ms(current()),
                move || focus.get() == 0,
                move |ms| index(ms.round() as i32),
                move |step| {
                    focus.set(0);
                    change(AUDIO_DELAY_MIN_MS + i32::from(step) * AUDIO_DELAY_STEP_MS);
                },
            )
            .child(when(
                move || !tv && current() != 0,
                move || {
                    focus_ring_only(
                        settings::numeric_reset(
                            id,
                            "音画同步",
                            || true,
                            move || {
                                focus.set(0);
                                reset();
                            },
                        )
                        .h_full(),
                        ctx,
                        move || focus.get() == 1,
                        tokens::radius::XS,
                    )
                },
            )),
        )
        .child(
            view().px(px(12.)).pb(px(6.)).child(
                text("声音偏慢调负值 (−)，声音偏快调正值 (+)")
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                    .text_color(tokens::MUTED),
            ),
        )
        .children(tv.then(|| {
            sheet_row(
                ctx,
                None,
                "恢复同步",
                Some(SharedString::from("0 ms")),
                move || focus.get() == 1,
                || false,
                false,
                true,
                reset,
            )
            .test_id(&format!("{id}-reset"))
        }))
}

pub(crate) fn audio_delay_key(
    key: &str,
    tv: bool,
    focus: Signal<usize>,
    current: i32,
    change: impl Fn(i32),
    reset: impl Fn(),
    back: impl Fn(),
) {
    use media_core::playback::{AUDIO_DELAY_COARSE_STEP_MS, AUDIO_DELAY_STEP_MS};
    let can_reset = tv || current != 0;
    let on_reset = can_reset && focus.get_untracked() == 1;
    let step = |delta| {
        if !tv {
            focus.set(0);
        }
        change(current.saturating_add(delta));
    };
    match key {
        "up" | "shiftTab" => focus.set(0),
        "down" | "tab" => focus.set(usize::from(can_reset)),
        "left" if !on_reset => step(-AUDIO_DELAY_STEP_MS),
        "right" if !on_reset => step(AUDIO_DELAY_STEP_MS),
        "pageUp" => step(-AUDIO_DELAY_COARSE_STEP_MS),
        "pageDown" => step(AUDIO_DELAY_COARSE_STEP_MS),
        "ok" if on_reset => {
            if !tv {
                focus.set(0);
            }
            reset();
        }
        "ok" | "back" | "menu" | "escape" => back(),
        _ => {}
    }
}
