use gpui_kit::{
    AnyElement, App, Div, FontWeight, IntoElement, Rems, SharedString,
    component::{ActiveTheme, ThemeMode},
    div,
    prelude::*,
    rems, white,
};

use super::controls::control_border;

pub(crate) const SECTION_GAP: Rems = rems(24. / 14.);
pub(super) const SECTION_PADDING: f32 = 16.;

pub(crate) fn section(
    title: &'static str,
    aside: Option<AnyElement>,
    rows: impl IntoIterator<Item = impl IntoElement>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let surface = match theme.mode {
        ThemeMode::Light => white(),
        ThemeMode::Dark => theme.background.blend(white().alpha(0.028)),
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_x_3()
                .px_1()
                .child(hint(title, cx).font_weight(FontWeight::MEDIUM))
                .children(aside),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .rounded(rems(6. / 14.))
                .border_1()
                .border_color(control_border(cx))
                .bg(surface)
                .children(rows.into_iter().enumerate().map(|(index, row)| {
                    div()
                        .min_w_0()
                        .when(index > 0, |row| {
                            row.border_t_1().border_color(control_border(cx))
                        })
                        .child(row)
                })),
        )
}

pub(crate) fn row_inset() -> Div {
    div()
        .min_w_0()
        .min_h(rems(44. / 14.))
        .px(rems(SECTION_PADDING / 14.))
        .py(rems(8. / 14.))
}

pub(crate) fn setting_row(
    title: impl Into<SharedString>,
    description: Option<AnyElement>,
    control: impl IntoElement,
    stacked: bool,
    cx: &App,
) -> Div {
    row_inset()
        .flex()
        .gap_2()
        .when(stacked, |row| row.flex_col())
        .when(!stacked, |row| row.flex_wrap().items_center())
        .child(
            div()
                .when(!stacked, |label| {
                    label.flex_1().min_w(rems(9.)).max_w_full()
                })
                .child(
                    div()
                        .text_size(rems(13. / 14.))
                        .line_height(rems(18. / 14.))
                        .child(title.into()),
                )
                .children(description.map(|description| {
                    div()
                        .text_size(rems(12. / 14.))
                        .line_height(rems(17. / 14.))
                        .text_color(cx.theme().muted_foreground)
                        .child(description)
                })),
        )
        .child(
            div()
                .min_w_0()
                .max_w_full()
                .when(!stacked, |control| control.ml_auto().flex())
                .child(control),
        )
}

pub(crate) fn hint(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(rems(12. / 14.))
        .line_height(rems(17. / 14.))
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

pub(super) fn form_grid(width: f32) -> Div {
    div()
        .grid()
        .grid_cols(if width >= 400. { 2 } else { 1 })
        .gap_x(rems(SECTION_PADDING / 14.))
        .gap_y_3()
}

pub(super) fn form_status(
    changed: bool,
    error: Option<&str>,
    saved: &'static str,
    cx: &App,
) -> Div {
    if let Some(error) = error {
        hint(error.to_owned(), cx).text_color(cx.theme().danger)
    } else if changed {
        hint("有未保存的更改", cx).text_color(cx.theme().warning)
    } else {
        hint(saved, cx)
    }
}

pub(super) fn action_footer(status: Option<Div>, actions: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .children(status)
        .child(div().ml_auto().min_w_0().max_w_full().child(actions))
}
