use super::*;
use crate::{
    kit::{controls::icon_button, focus::focus_chrome},
    style::{BACK, CLOSE},
    tokens::TypeScale,
};
use nsh_base::{SliderValue, slider};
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

pub fn percent_slider(
    ctx: Memo<UiContext>,
    label: &'static str,
    value: impl Fn() -> u16 + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    change: impl Fn(u16) + 'static,
) -> View {
    step_slider(
        ctx,
        label,
        100,
        value,
        move || format!("{}%", value()),
        focused,
        change,
    )
}

pub(crate) fn step_slider(
    ctx: Memo<UiContext>,
    label: &'static str,
    maximum: u16,
    value: impl Fn() -> u16 + Copy + 'static,
    caption: impl Fn() -> String + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    change: impl Fn(u16) + 'static,
) -> View {
    let row = view()
        .flex_row()
        .items_center()
        .gap(px(12.))
        .h(move || px(ctx.get().sheet_row_height()))
        .px(px(12.))
        .child(
            view().flex_1().justify_center().child(
                slider()
                    .step(1.)
                    .min(0.)
                    .max(f64::from(maximum))
                    .value(move || SliderValue::Single(f64::from(value())))
                    .accessibility_label(label)
                    .track_style(|s| {
                        s.w_full()
                            .h(px(40.))
                            .px(px(settings::THUMB_SIZE * 0.5))
                            .justify_center()
                    })
                    .indicator_style(settings::slider_track)
                    .range_style(|s| s.h_full().bg(tokens::ACCENT).rounded_full())
                    .thumb_style(settings::slider_thumb)
                    .thumb_class("data-dragging:scale-110 focus-visible:border-2")
                    .on_change(move |v: &SliderValue| {
                        if let SliderValue::Single(v) = v {
                            change(v.round().clamp(0., f64::from(maximum)) as u16);
                        }
                    }),
            ),
        )
        .child(
            text(caption)
                .tabular_nums()
                .font_weight(FontWeight::MEDIUM)
                .w(move || px(if ctx.get().is_tv() { 56. } else { 46. }))
                .text_size(move || {
                    px(if ctx.get().is_tv() {
                        TypeScale::for_distance(ctx.get().distance).label
                    } else {
                        13.
                    })
                })
                .text_color(tokens::INK),
        );
    focus_chrome(row, ctx, focused, || false, tokens::radius::SM)
}
