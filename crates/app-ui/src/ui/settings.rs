use gpui_kit::{
    AnyElement, App, Div, ElementId, Entity, FontWeight, Hsla, IntoElement, Rems, SharedString,
    base::input::InputState,
    component::{ActiveTheme, Sizable, ThemeMode, input::Input, switch::Switch},
    div,
    prelude::*,
    rems, white,
};

pub(crate) const SECTION_GAP: Rems = rems(24. / 14.);
pub(crate) const SECTION_PADDING: f32 = 16.;
pub(crate) const LABEL_SIZE: Rems = rems(13. / 14.);
const HELP_SIZE: Rems = rems(12. / 14.);
const HELP_LINE_HEIGHT: Rems = rems(17. / 14.);

pub(crate) const CONTROL_HEIGHT: Rems = rems(2.);
pub(crate) const CONTROL_RADIUS: Rems = rems(6. / 14.);

pub(crate) fn control_border(cx: &App) -> Hsla {
    cx.theme().foreground.alpha(0.08)
}

pub(crate) fn inset_input(state: &Entity<InputState>, cx: &App) -> Input {
    Input::new(state)
        .h(CONTROL_HEIGHT)
        .bg(cx.theme().background)
        .border_color(control_border(cx))
        .rounded(CONTROL_RADIUS)
}

pub(crate) fn settings_switch(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    cx: &App,
) -> Switch {
    let theme = cx.theme();
    Switch::new(id)
        .accessibility_label(label)
        .small()
        .color(theme.background.blend(theme.ring.alpha(0.62)))
        .checked(checked)
}

pub(crate) fn section(
    title: &'static str,
    aside: Option<AnyElement>,
    rows: impl IntoIterator<Item = impl IntoElement>,
    cx: &App,
) -> Div {
    section_with_heading(
        hint(title, cx).font_weight(FontWeight::MEDIUM),
        aside,
        Some(rows),
        cx,
    )
}

pub(crate) fn section_with_heading(
    heading: impl IntoElement,
    aside: Option<AnyElement>,
    rows: Option<impl IntoIterator<Item = impl IntoElement>>,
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
                .child(heading)
                .children(aside),
        )
        .children(rows.map(|rows| {
            div()
                .flex()
                .flex_col()
                .rounded(CONTROL_RADIUS)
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
                }))
        }))
}

pub(crate) fn row_inset() -> Div {
    div()
        .min_w_0()
        .min_h(rems(44. / 14.))
        .px(rems(SECTION_PADDING / 14.))
        .py(rems(8. / 14.))
}

#[derive(Clone, Copy)]
pub(crate) enum RowLayout {
    Inline,
    Stacked,
}

pub(crate) struct SettingRow {
    title: SharedString,
    description: Option<AnyElement>,
    inline_note: Option<&'static str>,
    control: AnyElement,
    layout: RowLayout,
}

impl SettingRow {
    pub(crate) fn new(title: impl Into<SharedString>, control: impl IntoElement) -> Self {
        Self {
            title: title.into(),
            description: None,
            inline_note: None,
            control: control.into_any_element(),
            layout: RowLayout::Inline,
        }
    }

    pub(crate) fn description(mut self, description: Option<AnyElement>) -> Self {
        self.description = description;
        self
    }

    pub(crate) fn inline_note(mut self, note: Option<&'static str>) -> Self {
        self.inline_note = note;
        self
    }

    pub(crate) fn layout(mut self, layout: RowLayout) -> Self {
        self.layout = layout;
        self
    }

    pub(crate) fn render(self, cx: &App) -> Div {
        let stacked = matches!(self.layout, RowLayout::Stacked);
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
                            .text_size(LABEL_SIZE)
                            .line_height(rems(18. / 14.))
                            .child(self.title)
                            .when_some(self.inline_note, |label, note| {
                                label
                                    .flex()
                                    .flex_wrap()
                                    .items_baseline()
                                    .gap_x_1()
                                    .child(hint(format!("· {note}"), cx))
                            }),
                    )
                    .children(
                        self.description
                            .map(|description| hint_style(cx).child(description)),
                    ),
            )
            .child(
                div()
                    .min_w_0()
                    .max_w_full()
                    .when(!stacked, |control| control.ml_auto().flex())
                    .child(self.control),
            )
    }
}

fn hint_style(cx: &App) -> Div {
    div()
        .text_size(HELP_SIZE)
        .line_height(HELP_LINE_HEIGHT)
        .text_color(cx.theme().muted_foreground)
}

pub(crate) fn hint(text: impl Into<SharedString>, cx: &App) -> Div {
    hint_style(cx).child(text.into())
}

pub(crate) fn form_grid(width: f32) -> Div {
    div()
        .grid()
        .grid_cols(if width >= 400. { 2 } else { 1 })
        .gap_x(rems(SECTION_PADDING / 14.))
        .gap_y_3()
}

pub(crate) fn form_status(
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

pub(crate) fn action_footer(status: Option<Div>, actions: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .children(status)
        .child(div().ml_auto().min_w_0().max_w_full().child(actions))
}
