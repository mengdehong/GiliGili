use std::{path::PathBuf, rc::Rc};

use gpui_kit::{
    App, Context, Div, Entity, Focusable, FontWeight, IntoElement, PathPromptOptions, SharedString,
    RenderOnce, Subscription, Window,
    assets::IconName,
    base::{
        input::{InputEvent, InputState},
        slider::{SliderEvent, SliderState},
    },
    component::{
        ActiveTheme, Disableable, Selectable, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        input::Input,
        switch::Switch,
        tooltip::{ManagedTooltipExt as _, Tooltip},
    },
    div,
    prelude::*,
    rems, rgb,
};

use crate::{
    SettingsView,
    preferences::{
        Settings,
        danmaku::{Numeric, Prefs},
    },
    ui::{
        self, Palette, numeric,
        settings::{
            CONTROL_HEIGHT, CONTROL_RADIUS, SettingRow, RowLayout, action_flow, hint, inset_input,
            settings_switch,
        },
    },
};

pub(super) use ui_kit::ui::settings::{ToggleSegment, choice, preference_segments as segmented_control};

pub(super) const CONTROL_WIDTH: gpui_kit::Rems = ui::rem(192.);
pub(super) const LAYOUT_CONTROL_WIDTH: gpui_kit::Rems = rems(20.);

#[derive(Clone, Copy)]
pub(super) enum Unit {
    Suffix(&'static str),
    Danmaku(Numeric),
}

impl Unit {
    fn position(self, value: u16) -> u16 {
        if matches!(self, Self::Danmaku(Numeric::ScrollDuration)) {
            Prefs::scroll_speed_slider_position(value)
        } else {
            value
        }
    }

    fn display(self, value: u16) -> String {
        match self {
            Self::Suffix(unit) => format!("{value}{unit}"),
            Self::Danmaku(Numeric::ScrollDuration) => Prefs::format_scroll_speed(value),
            Self::Danmaku(kind) => (kind.setting().format)(value),
        }
    }

    fn typed(self, value: f64) -> f32 {
        match self {
            Self::Suffix(_) => value as f32,
            Self::Danmaku(kind) => f32::from(self.position(kind.from_display(value))),
        }
    }
}

pub(super) struct Adjustment {
    pub(super) id: &'static str,
    pub(super) label: &'static str,
    pub(super) value: u16,
    pub(super) range: (u16, u16, u16),
    pub(super) unit: Unit,
}

impl Adjustment {
    pub(super) fn resettable(
        self,
        default: u16,
        width: gpui_kit::Rems,
        change: impl Fn(&mut SettingsView, u16, &mut Window, &mut Context<SettingsView>) + Copy + 'static,
        cx: &Context<SettingsView>,
    ) -> Div {
        let reset = (self.value != default).then(|| {
            numeric::reset(self.id, format!("恢复默认{}", self.label))
                .on_click(cx.listener(move |view, _, window, cx| change(view, default, window, cx)))
        });
        with_reset(self.control(change, cx).w(width), reset)
    }

    pub(super) fn control(
        self,
        change: impl Fn(&mut SettingsView, u16, &mut Window, &mut Context<SettingsView>) + 'static,
        cx: &Context<SettingsView>,
    ) -> Div {
        div().w(CONTROL_WIDTH).max_w_full().child(PreferenceSlider {
            spec: self,
            commit: Box::new(
                cx.listener(move |view, &value: &u16, window, cx| change(view, value, window, cx)),
            ),
        })
    }
}

type Commit = dyn Fn(&u16, &mut Window, &mut App);

#[derive(IntoElement)]
struct PreferenceSlider {
    spec: Adjustment,
    commit: Box<Commit>,
}

struct Drag {
    slider: Entity<SliderState>,
    adjusting: bool,
}

impl RenderOnce for PreferenceSlider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Adjustment { id, label, range: (min, max, step), value, unit } = self.spec;
        let current = f32::from(unit.position(value));
        let drag = window.use_keyed_state(
            (gpui_kit::ElementId::from(id), "preference-slider"),
            cx,
            |window, cx: &mut Context<Drag>| {
                let commit = self.commit;
                let slider = cx.new(|_| {
                    SliderState::new()
                        .min(f32::from(min))
                        .max(f32::from(max))
                        .step(f32::from(step))
                        .default_value(current)
                });
                cx.subscribe_in(&slider, window, move |drag, _, event, window, cx| {
                    drag.adjusting = matches!(event, SliderEvent::Change(_));
                    if let SliderEvent::Release(value) = event {
                        commit(&unit.position(value.end().round() as u16), window, cx);
                    }
                    cx.notify();
                })
                .detach();
                Drag { slider, adjusting: false }
            },
        );
        let drag = drag.read(cx);
        let slider = drag.slider.clone();
        if !drag.adjusting && slider.read(cx).value().end() != current {
            slider.update(cx, |state, cx| state.set_value(current, window, cx));
        }
        let shown = unit.position(slider.read(cx).value().end().round() as u16);
        slider_row(id, label, &slider, unit.display(shown), unit, Palette::current(window, cx))
    }
}

pub(super) fn group_reset(label: &'static str) -> Button {
    Button::new(label)
        .ghost()
        .xsmall()
        .h(ui::settings::HELP_LINE_HEIGHT)
        .px_1()
        .label("恢复默认")
        .tooltip(label)
        .accessibility_label(label)
}

fn with_reset(control: Div, reset: Option<Button>) -> Div {
    div()
        .flex()
        .items_center()
        .justify_end()
        .gap(ui::rem(7.))
        .max_w_full()
        .children(reset)
        .child(control)
}

pub(super) fn slider_row(
    id: &'static str,
    label: &'static str,
    slider: &Entity<SliderState>,
    display: String,
    unit: Unit,
    palette: Palette,
) -> Div {
    let editor = slider.clone();
    div()
        .flex()
        .items_center()
        .gap(ui::rem(7.))
        .w_full()
        .max_w_full()
        .child(
            div()
                .id((id, 0usize))
                .flex_1()
                .min_w_0()
                .px(ui::rem(6.))
                .when(matches!(unit, Unit::Danmaku(Numeric::ScrollDuration)), |track| {
                    let slider = slider.clone();
                    track.managed_tooltip(move |window, cx| {
                        let value = unit.position(slider.read(cx).value().end().round() as u16);
                        Tooltip::new(Prefs::scroll_speed_tooltip(value)).build(window, cx)
                    })
                })
                .child(numeric::slider(slider, label, palette)),
        )
        .child(numeric::readout(
            (id, 1usize),
            label,
            display,
            palette,
            move |value, window, cx| numeric::adjust_slider(&editor, unit.typed(value), window, cx),
        ))
}

impl SettingsView {
    pub(super) fn pick_directory(
        &mut self,
        prompt: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_pick: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
        on_error: impl FnOnce(&mut Self, String) + 'static,
    ) {
        let result = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn_in(window, async move |view, cx| match result.await {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.into_iter().next() {
                    let _ = view.update_in(cx, |view, window, cx| on_pick(view, path, window, cx));
                }
            }
            Ok(Err(error)) => {
                let _ = view.update_in(cx, |view, _, cx| {
                    on_error(view, error.to_string());
                    cx.notify();
                });
            }
            _ => {}
        })
        .detach();
    }

    pub(super) fn toolbar_height_control(&self, palette: Palette, cx: &Context<Self>) -> Div {
        use platform::desktop::WindowPrefs;
        let height = self.toolbar_height.read(cx).value().end().round() as u8;
        let control = slider_row(
            "toolbar-height",
            "顶部栏高度",
            &self.toolbar_height,
            format!("{height} px"),
            Unit::Suffix(" px"),
            palette,
        )
        .w(super::appearance::FIELD_WIDTH);
        let reset = (height != WindowPrefs::DEFAULT_TOOLBAR_HEIGHT).then(|| {
            numeric::reset("reset-toolbar-height", "恢复默认高度").on_click(cx.listener(
                |view, _, window, cx| {
                    view.set_toolbar_height(WindowPrefs::DEFAULT_TOOLBAR_HEIGHT, window, cx)
                },
            ))
        });
        with_reset(control, reset)
    }
}

pub(super) fn divided_rows(rows: impl IntoIterator<Item = impl IntoElement>, cx: &App) -> Div {
    div()
        .min_w_0()
        .children(rows.into_iter().enumerate().map(|(index, row)| {
            div()
                .min_w_0()
                .when(index > 0, |item| item.border_t_1().border_color(cx.theme().border))
                .child(row)
        }))
}

pub(super) fn nested_rows(rows: impl IntoIterator<Item = SettingRow>, cx: &App) -> Div {
    divided_rows(rows.into_iter().map(|row| row.render(cx)), cx)
        .ml(rems(ui::settings::SECTION_PADDING / 14.))
        .border_l_1()
        .border_color(cx.theme().border)
}

pub(super) fn inset_panel(palette: Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .mx(ui::rem(ui::settings::SECTION_PADDING))
        .mb_3()
        .rounded(CONTROL_RADIUS)
        .bg(if palette.has_wallpaper() {
            palette.surface_fill()
        } else {
            rgb(palette.ink).opacity(0.035)
        })
}

pub(super) fn disclosure_row(
    title: &'static str,
    controls: Option<Div>,
    details: Option<Div>,
    palette: Palette,
    cx: &App,
) -> Option<Div> {
    let Some(controls) = controls else {
        return details;
    };
    Some(
        div()
            .child(SettingRow::new(title, controls).render(cx))
            .when_some(details, |row, panel| row.child(inset_panel(palette).child(panel))),
    )
}

pub(super) fn edit_button(id: &'static str, label: &'static str) -> Button {
    ui::page::RowActions::icon_button(id, IconName::Pencil, label)
}

pub(super) fn edit_toggle(id: &'static str, label: &'static str, expanded: bool) -> Button {
    edit_button(id, label)
        .aria_expanded(expanded)
        .selected(expanded)
        .when(expanded, |button| button.tooltip(format!("收起{label}")))
}

pub(super) fn editable_presets(presets: Div, edit: Option<Button>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(ui::rem(8.))
        .w(CONTROL_WIDTH)
        .max_w_full()
        .child(presets.flex_1().min_w_0())
        .children(edit)
}

pub(super) fn disclosure_button(
    id: &'static str,
    label: impl Into<SharedString>,
    expanded: bool,
) -> Button {
    Button::new(id)
        .small()
        .ghost()
        .h(CONTROL_HEIGHT)
        .label(label)
        .aria_expanded(expanded)
        .icon(ui::settings::disclosure_icon(expanded))
}

pub(crate) use ui_kit::ui::{action_button, secondary_button};

pub(super) fn toggle_group() -> Div {
    action_flow().min_w_0().max_w_full().justify_end().gap_1()
}

pub(super) use crate::ui::settings::{removable_chip, toggle_chip};

pub(super) fn toggle_segment(
    id: impl Into<gpui_kit::ElementId>,
    label: &'static str,
    accessible_label: impl Into<SharedString>,
    selected: bool,
    palette: Palette,
    cx: &App,
) -> ToggleSegment {
    let colors = ui::settings::SegmentColors::from_palette(palette);
    let style = ButtonCustomVariant::new(cx)
        .foreground(if selected { colors.ink } else { colors.muted })
        .hover_foreground(colors.ink)
        .hover(colors.hover(selected))
        .active(colors.pressed());
    let button = Styled::rounded(Button::new(id), ui::settings::SEGMENT_RADIUS)
        .small()
        .custom(style)
        .toggled(selected)
        .accessibility_label(accessible_label)
        .flex_auto()
        .min_w_0()
        .h_full()
        .px(ui::rem(12.))
        .when(selected, |button| button.bg(colors.selected()))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(ui::rem(12.))
                .when(selected, |label| label.font_weight(FontWeight::MEDIUM))
                .child(label),
        );
    ToggleSegment::new(button, selected)
}

pub(super) fn multi_select(buttons: impl IntoIterator<Item = ToggleSegment>, cx: &App) -> Div {
    let group = div()
        .flex()
        .items_center()
        .min_w_0()
        .max_w_full()
        .h(CONTROL_HEIGHT)
        .border_1()
        .border_color(cx.theme().input)
        .rounded(CONTROL_RADIUS)
        .bg(ui::settings::input_surface(cx));
    ui::settings::joined_segments(group, buttons, cx.theme().foreground.alpha(0.16))
}

pub(super) fn numeric_input(state: &Entity<InputState>, unit: &'static str, cx: &App) -> Input {
    inset_input(state, cx).suffix(hint(unit, cx).pr_2())
}

fn stepper_frame(
    id: &'static str,
    minus: Button,
    value: impl IntoElement,
    plus: Button,
    cx: &App,
) -> Div {
    div().flex().w(rems(9.5)).max_w_full().child(
        div()
            .id(id)
            .w_full()
            .h(CONTROL_HEIGHT)
            .flex()
            .items_center()
            .border_1()
            .border_color(cx.theme().input)
            .rounded(CONTROL_RADIUS)
            .bg(ui::settings::input_surface(cx))
            .child(minus)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_x_1()
                    .border_color(cx.theme().border)
                    .child(value),
            )
            .child(plus),
    )
}

fn step_button(label: &'static str, name: &'static str, icon: IconName) -> Button {
    Button::new(name)
        .ghost()
        .w(CONTROL_HEIGHT)
        .h_full()
        .flex_none()
        .icon(icon)
        .tooltip(format!("{name}{label}"))
        .accessibility_label(format!("{name}{label}"))
}

fn stepper_input(
    state: &Entity<InputState>,
    unit: &'static str,
    id: &'static str,
    busy: bool,
    cx: &App,
) -> Div {
    let value = state.read(cx).value();
    let focus = state.read(cx).focus_handle(cx);
    div()
        .flex()
        .items_center()
        .size_full()
        .justify_center()
        .gap_1()
        .cursor_text()
        .when(!busy, |row| {
            row.on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| focus.focus(window, cx))
        })
        .child(
            div()
                .relative()
                .min_w_0()
                .h_full()
                .child(
                    div()
                        .invisible()
                        .text_sm()
                        .whitespace_nowrap()
                        .px(gpui_kit::px(1.))
                        .child(if value.is_empty() { "0".into() } else { value }),
                )
                .child(
                    div().absolute().inset_0().child(
                        inset_input(state, cx)
                            .h_full()
                            .accessibility_id(id)
                            .px_0()
                            .text_sm()
                            .text_center()
                            .appearance(false)
                            .disabled(busy),
                    ),
                ),
        )
        .child(
            hint(unit, cx)
                .line_height(rems(1.25))
                .flex_none()
                .debug_selector(move || format!("{id}-unit")),
        )
}

pub(super) fn editable_stepper(
    label: &'static str,
    state: &Entity<InputState>,
    unit: &'static str,
    id: &'static str,
    bounds: (bool, bool),
    change: impl Fn(&mut SettingsView, bool, &mut Window, &mut Context<SettingsView>) + Copy + 'static,
    cx: &Context<SettingsView>,
) -> Div {
    let busy = ui_core::services::DataWork::busy(cx);
    let adjust = |increase, name, icon, at_limit| {
        step_button(label, name, icon)
            .disabled(busy || at_limit)
            .on_click(cx.listener(move |view, _, window, cx| change(view, increase, window, cx)))
    };
    stepper_frame(
        label,
        adjust(false, "减小", IconName::Minus, bounds.0),
        stepper_input(state, unit, id, busy, cx),
        adjust(true, "增大", IconName::Plus, bounds.1),
        cx,
    )
}

pub(super) fn editor_row(
    label: &'static str,
    help: &'static str,
    control: impl IntoElement,
    error: Option<&str>,
    cx: &App,
) -> Div {
    SettingRow::new(label, control)
        .help(help)
        .layout(RowLayout::Editor)
        .status(error.map(|error| {
            hint(error.to_owned(), cx)
                .text_color(cx.theme().danger)
                .into_any_element()
        }))
        .render(cx)
}

pub(super) fn commit_input(
    input: &Entity<InputState>,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
    change: impl Fn(&mut SettingsView) + 'static,
    commit: impl Fn(&mut SettingsView, &mut Window, &mut Context<SettingsView>) + 'static,
) -> Subscription {
    cx.subscribe_in(input, window, move |view, _, event, window, cx| match event {
        InputEvent::Change => {
            change(view);
            cx.notify();
        }
        InputEvent::PressEnter { .. } | InputEvent::Blur => commit(view, window, cx),
        _ => {}
    })
}

pub(super) fn segmented<T: Copy + Eq + 'static>(
    id: &'static str,
    options: impl AsRef<[(T, &'static str)]> + 'static,
    current: T,
    change: impl Fn(&mut SettingsView, T, &mut Window, &mut Context<SettingsView>) + 'static,
    cx: &Context<SettingsView>,
) -> Div {
    segmented_control(
        id,
        options.as_ref().iter().map(|(_, label)| *label).collect::<Vec<_>>(),
        options.as_ref().iter().position(|(value, _)| *value == current),
        false,
        cx.listener(move |view, index: &usize, window, cx| {
            let value = options.as_ref()[*index].0;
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
    let change = Rc::new(change);
    let (minimum, maximum, step) = range;
    let adjust = |increase, name, icon| {
        let next = if increase {
            value.saturating_add(step).min(maximum)
        } else {
            value.saturating_sub(step).max(minimum)
        };
        let change = change.clone();
        step_button(label, name, icon)
            .disabled(next == value)
            .on_click(cx.listener(move |view, _, window, cx| change(view, next, window, cx)))
    };
    let typed = change.clone();
    let owner = cx.weak_entity();
    let edit = numeric::centered_readout((id, 0usize), label, display, None, move |n, window, cx| {
        let next = ui_core::settings::snap_numeric(n, range);
        if next != value {
            let _ = owner.update(cx, |view, cx| typed(view, next, window, cx));
        }
    });
    stepper_frame(
        id,
        adjust(false, "减小", IconName::Minus),
        edit,
        adjust(true, "增大", IconName::Plus),
        cx,
    )
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use ui_kit::ui::settings::{Entry, child_rows, detail_entry};
    use gpui_kit::{Modifiers, TestAppContext, TestDispatcher, component::Root, px};

    const ENTRY_WIDTH: f32 = 600.;

    #[test]
    fn numeric_preference_snaps_edits_and_fills_the_row_without_reset_space() {
        use gpui_kit::test::TestQueryExt;
        use media_core::playback::SubtitleOptions;

        struct Margin(u16);
        impl Render for Margin {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                window.set_rem_size(ui::BASE_REM_SIZE);
                div().w(CONTROL_WIDTH).child(PreferenceSlider {
                    spec: Adjustment {
                        id: "margin",
                        label: "底部边距",
                        value: self.0,
                        range: (0, SubtitleOptions::MAX_MARGIN, 5),
                        unit: Unit::Suffix(" px"),
                    },
                    commit: Box::new(cx.listener(|view, &value, _, cx| {
                        view.0 = value;
                        cx.notify();
                    })),
                })
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let view = app.update(|cx| {
            cx.set_global(Palette::DARK);
            cx.new(|_| Margin(30))
        });
        let (_, cx) = app.add_window_view(|window, cx| Root::new(view.clone(), window, cx));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let value = cx.update(|w, _| w.find_by_label("微调底部边距 · 30 px").bounds().center());
        cx.simulate_click(value, Modifiers::default());
        cx.simulate_input("43");
        cx.simulate_keystrokes("enter");
        assert_eq!(cx.read(|cx| view.read(cx).0), 45);
        let readout = cx.update(|w, _| w.find_by_label("微调底部边距 · 45 px").bounds());
        assert_eq!(readout.center(), value);
        assert!((readout.right() - CONTROL_WIDTH.to_pixels(ui::BASE_REM_SIZE)).abs() <= px(1.));
    }

    const CASES: [(&str, &str, &str, &str); 3] = [
        ("retry", "retry-unit", "550", "ms"),
        ("zero", "zero-unit", "0", "秒"),
        ("decimal", "decimal-unit", "0.25", "秒"),
    ];

    #[test]
    fn equal_segments_fill_the_field_and_activate_only_on_confirmation() {
        use gpui_kit::{KeyUpEvent, Keystroke, base::test_support::find};

        struct Group(usize);
        impl Render for Group {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                window.set_rem_size(ui::BASE_REM_SIZE);
                segmented_control(
                    "area",
                    ["25%", "50%", "75%", "全部"],
                    Some(self.0),
                    false,
                    cx.listener(|view, &index, _, cx| {
                        view.0 = index;
                        cx.notify();
                    }),
                    cx,
                )
                .w(CONTROL_WIDTH)
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let group = app.update(|cx| cx.new(|_| Group(0)));
        let (_, cx) = app.add_window_view(|window, cx| Root::new(group.clone(), window, cx));
        cx.run_until_parked();
        let bounds = cx.update(|window, _| {
            [0usize, 1, 2, 3].map(|i| find(window, &[], &("choice", i).into()).unwrap().bounds())
        });
        let field = CONTROL_WIDTH.to_pixels(ui::BASE_REM_SIZE) - px(2.);
        for segment in bounds {
            assert!((segment.size.width - field / 4.).abs() <= px(1.));
        }
        cx.simulate_click(bounds[1].center(), Modifiers::default());
        cx.simulate_keystrokes("right");
        assert_eq!(cx.read(|cx| group.read(cx).0), 1);
        cx.simulate_keystrokes("enter");
        cx.simulate_event(KeyUpEvent { keystroke: Keystroke::parse("enter").unwrap() });
        assert_eq!(cx.read(|cx| group.read(cx).0), 2);
    }

    #[test]
    fn long_segments_keep_their_text_width_in_natural_and_fixed_groups() {
        use gpui_kit::base::test_support::find;

        struct Group(&'static [&'static str], Option<gpui_kit::Rems>);
        impl Render for Group {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                window.set_rem_size(ui::BASE_REM_SIZE);
                let segments = segmented_control(
                    "layout",
                    self.0.iter().copied(),
                    Some(0),
                    false,
                    |_, _, _| {},
                    cx,
                );
                div()
                    .child(
                        div()
                            .flex()
                            .child(segments.when_some(self.1, |row, width| row.w(width))),
                    )
                    .child(
                        div()
                            .flex()
                            .text_size(ui::rem(12.))
                            .children(self.0.iter().map(|&label| {
                                div().flex_none().debug_selector(move || label.into()).child(label)
                            })),
                    )
            }
        }

        for group in [
            Group(&["左侧栏", "底部导航"], None),
            Group(&["关闭", "自动", "SDR 转 HDR"], Some(CONTROL_WIDTH)),
        ] {
            let labels = group.0;
            let mut app = TestAppContext::build(TestDispatcher::new(0), None);
            app.update(gpui_kit::init);
            let (_, cx) = app.add_window_view(|_, _| group);
            cx.run_until_parked();
            let mut top = None;
            for (index, &label) in labels.iter().enumerate() {
                let item = cx.update(|window, _| find(window, &[], &("choice", index).into()).unwrap());
                let text = cx.debug_bounds(label).unwrap();
                let bounds = item.bounds();
                assert!(bounds.size.width >= text.size.width + px(10.), "{label}: {bounds:?} {text:?}");
                assert_eq!(bounds.top(), *top.get_or_insert(bounds.top()));
            }
        }
    }

    #[test]
    fn settings_actions_and_chips_keep_their_geometry_when_toggled() {
        struct Actions(bool);
        impl Render for Actions {
            fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                window.set_rem_size(ui::BASE_REM_SIZE);
                let palette = Palette::for_theme(&Default::default(), window);
                action_flow()
                    .child(
                        secondary_button("update")
                            .label("检查更新")
                            .debug_selector(|| "update".into()),
                    )
                    .child(
                        toggle_chip("ip", "IP 属地", "显示评论 IP 属地", self.0, palette)
                            .debug_selector(|| "ip".into()),
                    )
                    .child(
                        toggle_chip("up", "UP 主点赞", "显示 UP 主点赞", true, palette)
                            .debug_selector(|| "up".into()),
                    )
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let actions = app.update(|cx| cx.new(|_| Actions(true)));
        let (_, cx) = app.add_window_view(|window, cx| Root::new(actions.clone(), window, cx));
        cx.run_until_parked();
        let ids = ["update", "ip", "up"];
        let initial = ids.map(|id| cx.debug_bounds(id).unwrap());
        for item in initial {
            assert_eq!(item.size.height, initial[0].size.height);
            assert_eq!(item.center().y, initial[0].center().y);
        }
        actions.update(cx, |view, cx| {
            view.0 = false;
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(ids.map(|id| cx.debug_bounds(id).unwrap()), initial);
    }

    struct Durations([Entity<InputState>; CASES.len()]);

    impl Render for Durations {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().children(self.0.iter().zip(CASES).map(|(input, (id, _, _, unit))| {
                stepper_frame(
                    id,
                    step_button(id, "减小", IconName::Minus),
                    stepper_input(input, unit, id, false, cx).debug_selector(move || id.into()),
                    step_button(id, "增大", IconName::Plus),
                    cx,
                )
            }))
        }
    }

    #[test]
    fn stepper_centers_value_and_unit_together() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let mut fields = None;
        let (_, cx) = app.add_window_view(|window, cx| {
            let inputs = CASES.map(|(_, _, value, _)| {
                cx.new(|cx| {
                    let mut input = InputState::new(window, cx);
                    input.set_value(value, window, cx);
                    input
                })
            });
            fields = Some(inputs.clone());
            let view = cx.new(|_| Durations(inputs));
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        for (input, (id, unit_id, _, _)) in fields.unwrap().into_iter().zip(CASES) {
            let row = cx.debug_bounds(id).unwrap();
            let unit = cx.debug_bounds(unit_id).unwrap();
            let (number, text) = cx.update(|_, cx| {
                let state = input.read(cx);
                (state.input_bounds(), state.row_bounds(0).unwrap())
            });
            assert!(
                text.top() >= row.top() && text.bottom() <= row.bottom(),
                "{id}: {text:?} {row:?}"
            );
            assert!(
                (text.center().y - unit.center().y).abs() <= px(1.),
                "{id} {text:?} {unit:?} {row:?}"
            );
            let gap = unit.left() - number.right();
            assert!(gap >= px(0.) && gap <= px(5.), "{gap:?}");
            assert!(((number.left() + unit.right()) / 2. - row.center().x).abs() <= px(1.));
        }
    }

    #[test]
    fn expanded_controls_are_inset_only_when_shown_with_their_parent() {
        struct Form;
        impl Render for Form {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                window.set_rem_size(ui::BASE_REM_SIZE);
                let palette = Palette::for_theme(&Default::default(), window);
                let field = |name| SettingRow::new(name, div().size(CONTROL_HEIGHT)).render(cx);
                div()
                    .w(px(452.))
                    .children(disclosure_row(
                        "倍速",
                        Some(div()),
                        Some(field("自定义倍速")),
                        palette,
                        cx,
                    ))
                    .children(disclosure_row("卡片密度", None, Some(field("卡片最小宽度")), palette, cx))
                    .children(disclosure_row("弹幕样式", Some(div()), None, palette, cx))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (_, cx) = app.add_window_view(|_, _| Form);
        cx.run_until_parked();
        let speed = cx.debug_bounds("倍速").unwrap();
        let custom = cx.debug_bounds("自定义倍速").unwrap();
        let width = cx.debug_bounds("卡片最小宽度").unwrap();
        assert!(custom.top() > speed.bottom() && custom.bottom() < width.top());
        assert_eq!(custom.left(), speed.left() + px(ui::settings::SECTION_PADDING));
        assert_eq!(width.left(), speed.left());
        assert!(cx.debug_bounds("卡片密度").is_none());
        assert_eq!(cx.debug_bounds("弹幕样式").unwrap().left(), speed.left());
    }

    struct Entries(bool);

    impl Render for Entries {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(ENTRY_WIDTH))
                .child(detail_entry("编码、解码与缓冲", hint("AV1 优先 · 自动硬解", cx), Entry::Page))
                .child(
                    detail_entry("分场景指定账号", hint("展开", cx), Entry::Disclosure(self.0))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.0 = !view.0;
                            cx.notify();
                        })),
                )
                .when(self.0, |entries| {
                    entries.child(
                        child_rows(cx).child(SettingRow::new("观看记录", hint("主账号", cx)).render(cx)),
                    )
                })
        }
    }

    #[test]
    fn full_row_entries_and_revealed_controls_share_the_same_inset() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let entries = app.update(|cx| cx.new(|_| Entries(false)));
        let (_, cx) = app.add_window_view(|window, cx| Root::new(entries, window, cx));
        cx.run_until_parked();
        let engine = cx.debug_bounds("编码、解码与缓冲").unwrap();
        let details = cx.debug_bounds("分场景指定账号").unwrap();
        assert_eq!(engine.origin.x, details.origin.x);
        assert!(engine.origin.x < px(32.));
        assert!(details.size.width > px(400.));
        assert!(cx.debug_bounds("观看记录").is_none());
        cx.simulate_click(details.center(), Modifiers::default());
        cx.run_until_parked();
        let child = cx.debug_bounds("观看记录").unwrap();
        assert_eq!(child.origin.x, details.origin.x);
        let mut right_edge = details.center();
        right_edge.x = px(ENTRY_WIDTH - 1.);
        cx.simulate_click(right_edge, Modifiers::default());
        cx.run_until_parked();
        assert!(cx.debug_bounds("观看记录").is_none());
    }
}
