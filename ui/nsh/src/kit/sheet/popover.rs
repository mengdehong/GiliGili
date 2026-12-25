use super::*;
use crate::kit::controls::icon_button;
use nsh_base::{SliderValue, slider};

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
        let height = move || {
            let policy = ctx.get();
            let ideal = policy.sheet_row_height()
                + row_height.unwrap_or(policy.sheet_row_height())
                    * self.rows.saturating_sub(1) as f32
                + 12.;
            let available = room.get().unwrap_or(policy.viewport.height.0);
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
        let panel = view()
            .test_id(self.id)
            .w(move || px(self.width.min(ctx.get().safe_width() - 24.)))
            .h(height)
            .bg(move || tokens::POPOVER.rgba().opacity(0.98))
            .rounded(px(10.))
            .shadow([BoxShadow {
                offset_x: px(0.),
                offset_y: px(4.),
                blur: px(14.),
                spread: px(0.),
                color: rgb(0).opacity(0.22).to_packed(),
                inset: false,
            }])
            .border(move || px(1. / pixel_ratio().max(1.)))
            .border_color(tokens::hairline_strong)
            .overflow_hidden()
            .on_mouse_enter(move |_: &MouseEvent| hover(true))
            .on_mouse_leave(move |_: &MouseEvent| hover(false))
            .child(
                view()
                    .flex_row()
                    .flex_none()
                    .items_center()
                    .pl(px(12.))
                    .border_b(move || px(1. / pixel_ratio().max(1.)))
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
                    )),
            )
            .child(body);
        view().absolute().child(
            overlay()
                .anchor(&self.anchor)
                .placement(Placement::Top)
                .offset(px(6.))
                .margin(move || px(if ctx.get().is_tv() { 24. } else { 8. }))
                .on_position(move |p: &OverlayPosition| room.set(Some(p.available.height.0)))
                .on_press_outside(move |_: &Point<Points>| dismiss())
                .on_cancel(dismiss)
                .child(panel),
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
                    .track_style(|s| s.w_full().h(px(40.)).justify_center())
                    .indicator_style(|s| {
                        s.h(px(4.))
                            .rounded_full()
                            .bg(move || tokens::MUTED.rgba().opacity(0.3))
                    })
                    .range_style(|s| s.h_full().bg(tokens::ACCENT).rounded_full())
                    .thumb_style(|s| s.size(px(15.)).rounded_full().bg(tokens::INK))
                    .on_change(move |v: &SliderValue| {
                        if let SliderValue::Single(v) = v {
                            change(v.round().clamp(0., f64::from(maximum)) as u16);
                        }
                    }),
            ),
        )
        .child(
            text(caption)
                .w(move || px(if ctx.get().is_tv() { 56. } else { 44. }))
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                .text_color(tokens::INK),
        );
    focus_chrome(row, ctx, focused, || false, tokens::radius::SM)
}
