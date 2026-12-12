use gpui_kit::{
    App, Context, Div, ElementId, Entity, IntoElement, SharedString, Window,
    assets::IconName,
    base::input::InputState,
    component::{
        ActiveTheme, Disableable,
        button::{Button, ButtonVariants},
        input::Input,
        switch::Switch,
    },
    div,
    prelude::*,
    rems,
};

use crate::{
    SettingsView,
    preferences::Settings,
    ui::{
        self, Palette,
        settings::{
            CONTROL_HEIGHT, CONTROL_RADIUS, LABEL_SIZE, action_flow, control_border, hint, inset_input,
            settings_switch,
        },
    },
};

pub(super) use ui_kit::ui::settings::{
    Choice, SELECT_WIDTH, choice, segmented_control, segmented_control_with_clicks,
};

pub(super) fn toggle_group() -> Div {
    action_flow().min_w_0().max_w_full().justify_end().gap_1()
}

pub(super) fn toggle_chip(
    id: impl Into<ElementId>,
    label: &'static str,
    accessible_label: impl Into<SharedString>,
    selected: bool,
    palette: Palette,
) -> Button {
    ui::chip(id, label, selected, palette)
        .secondary()
        .outline()
        .h(CONTROL_HEIGHT)
        .flex_none()
        .accessibility_label(accessible_label)
        .toggled(selected)
        .when(selected, |button| button.icon(IconName::Check))
}

pub(super) fn numeric_input(state: &Entity<InputState>, unit: &'static str, cx: &App) -> Input {
    inset_input(state, cx).suffix(hint(unit, cx).pr_2())
}

pub(super) fn field(label: impl IntoElement, help: Option<&'static str>, input: Input, cx: &App) -> Div {
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(div().text_size(LABEL_SIZE).child(label))
        .children(help.map(|help| hint(help, cx)))
        .child(input.w_full())
}

pub(super) fn segmented<T: Copy + Eq + 'static, const N: usize>(
    id: &'static str,
    options: [(T, &'static str); N],
    current: T,
    change: impl Fn(&mut SettingsView, T, &mut Window, &mut Context<SettingsView>) + 'static,
    cx: &Context<SettingsView>,
) -> Div {
    segmented_control(
        id,
        options.map(|(_, label)| label),
        options.iter().position(|(value, _)| *value == current),
        false,
        cx.listener(move |view, index: &usize, window, cx| {
            let value = options[*index].0;
            if value != current {
                change(view, value, window, cx);
            }
        }),
        cx,
    )
}

impl SettingsView {
    pub(super) fn settings_toggle(
        &self,
        id: &'static str,
        label: &'static str,
        enabled: bool,
        value: fn(&mut Settings) -> &mut bool,
        cx: &Context<Self>,
    ) -> Switch {
        settings_switch(id, label, enabled, cx).on_change(cx.listener(
            move |view, &checked, window, cx| {
                view.edit_settings(window, cx, |settings| *value(settings) = checked);
            },
        ))
    }

    pub(super) fn stepper(
        id: &'static str,
        label: &'static str,
        value_mut: fn(&mut Settings) -> &mut u16,
        value: u16,
        range: (u16, u16, u16),
        unit: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        step_control(
            id,
            label,
            value,
            range,
            format!("{value}{unit}"),
            move |view, next, window, cx| {
                view.edit_settings(window, cx, |settings| *value_mut(settings) = next);
            },
            cx,
        )
    }
}

pub(super) fn step_control(
    id: &'static str,
    label: &'static str,
    value: u16,
    range: (u16, u16, u16),
    display: String,
    change: impl Fn(&mut SettingsView, u16, &mut Window, &mut Context<SettingsView>) + 'static,
    cx: &Context<SettingsView>,
) -> Div {
    let change = std::rc::Rc::new(change);
    let (minimum, maximum, step) = range;
    let adjust = |increase, name, icon| {
        let next = if increase {
            value.saturating_add(step).min(maximum)
        } else {
            value.saturating_sub(step).max(minimum)
        };
        let change = change.clone();
        Button::new(name)
            .ghost()
            .size(rems(2.))
            .flex_none()
            .icon(icon)
            .disabled(next == value)
            .accessibility_label(format!("{name}{label}"))
            .on_click(cx.listener(move |view, _, window, cx| change(view, next, window, cx)))
    };
    let control = div()
        .id(id)
        .w(rems(124. / 14.))
        .flex()
        .items_center()
        .border_1()
        .border_color(control_border(cx))
        .rounded(CONTROL_RADIUS)
        .bg(cx.theme().background)
        .child(adjust(false, "减小", IconName::Minus))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_center()
                .whitespace_nowrap()
                .border_x_1()
                .border_color(control_border(cx))
                .line_height(rems(2.))
                .font_family(cx.theme().mono_font_family.clone())
                .child(display),
        )
        .child(adjust(true, "增大", IconName::Plus));
    div().flex().child(control)
}
