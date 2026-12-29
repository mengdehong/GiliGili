use std::path::PathBuf;

use gpui_kit::{
    App, Context, Div, Entity, Focusable, IntoElement, PathPromptOptions, SharedString, Subscription,
    Window,
    assets::IconName,
    base::{
        input::{InputEvent, InputState},
        slider::SliderState,
    },
    component::{
        ActiveTheme, Disableable, Icon, Selectable, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        input::Input,
        slider::Slider,
        switch::Switch,
        tooltip::{ManagedTooltipExt as _, Tooltip},
    },
    div,
    prelude::*,
    px, rems, rgb,
};

use crate::{
    SettingsView,
    preferences::Settings,
    ui::{
        self, Palette,
        settings::{
            CONTROL_HEIGHT, CONTROL_RADIUS, SettingRow, RowLayout, action_flow, hint, inset_input,
            settings_switch,
        },
    },
};

pub(super) use ui_kit::ui::settings::{choice, preference_segments as segmented_control};

pub(super) const CONTROL_WIDTH: gpui_kit::Rems = ui::rem(192.);
pub(super) const LAYOUT_CONTROL_WIDTH: gpui_kit::Rems = rems(20.);

pub(super) struct SliderReset<'a> {
    pub(super) slider: &'a Entity<SliderState>,
    pub(super) label: &'static str,
    pub(super) readout: String,
    pub(super) tooltip: Option<String>,
    pub(super) reset_id: &'static str,
    pub(super) reset_label: &'static str,
    pub(super) is_default: bool,
}

impl SettingsView {
    pub(super) fn slider_with_reset(
        &self,
        config: SliderReset<'_>,
        palette: Palette,
        reset: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Div {
        let slider = div()
            .id((config.reset_id, 0usize))
            .flex_1()
            .min_w_0()
            .pr_1()
            .when_some(config.tooltip.clone(), |el, tip| {
                el.managed_tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .child(
                Slider::new(config.slider)
                    .accessibility_label(config.label)
                    .bg(rgb(palette.primary_fill())),
            );
        let readout = div()
            .id((config.reset_id, 1usize))
            .w(rems(3.25))
            .flex_none()
            .whitespace_nowrap()
            .font_features(ui::tabular_numbers())
            .text_sm()
            .text_right()
            .when_some(config.tooltip, |el, tip| {
                el.managed_tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .child(config.readout);
        div()
            .flex()
            .items_center()
            .gap_2()
            .w(LAYOUT_CONTROL_WIDTH)
            .max_w_full()
            .child(slider)
            .child(readout)
            .child(
                Button::new(config.reset_id)
                    .small()
                    .ghost()
                    .icon(IconName::RefreshCw)
                    .tooltip(config.reset_label)
                    .accessibility_label(config.reset_label)
                    .disabled(config.is_default)
                    .on_click(cx.listener(move |view, _, window, cx| reset(view, window, cx))),
            )
    }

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
        self.slider_with_reset(
            SliderReset {
                slider: &self.toolbar_height,
                label: "顶部栏高度",
                readout: format!("{height} px"),
                tooltip: None,
                reset_id: "reset-toolbar-height",
                reset_label: "恢复默认高度",
                is_default: height == WindowPrefs::DEFAULT_TOOLBAR_HEIGHT,
            },
            palette,
            |view, window, cx| view.set_toolbar_height(WindowPrefs::DEFAULT_TOOLBAR_HEIGHT, window, cx),
            cx,
        )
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
) -> Button {
    let check_size = 11.;
    let gap = 3.;
    let ink = rgb(palette.panel_ink());
    let accent = rgb(palette.panel_selection());
    let fill = palette.selection_fill();
    let hover = if selected {
        fill.blend(accent.opacity(0.08))
    } else {
        palette.hover_fill()
    };
    let style = ButtonCustomVariant::new(cx)
        .foreground(if selected { accent } else { ink.opacity(0.8) }.into())
        .hover_foreground(if selected { accent } else { ink }.into())
        .hover(hover.into())
        .active(fill.blend(accent.opacity(0.15)).into());
    Button::new(id)
        .small()
        .custom(style)
        .toggled(selected)
        .accessibility_label(accessible_label)
        .rounded(px(0.))
        .flex_auto()
        .min_w_0()
        .h_full()
        .px(ui::rem(5.))
        .when(selected, |button| button.bg(fill))
        .child(
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap(ui::rem(gap))
                .text_size(ui::rem(12.))
                .child(div().min_w_0().truncate().child(label))
                .when(selected, |row| {
                    row.child(Icon::new(IconName::Check).size(ui::rem(check_size)))
                })
                .when(!selected, |row| row.px(ui::rem((check_size + gap) / 2.))),
        )
}

pub(super) fn multi_select(buttons: impl IntoIterator<Item = Button>, cx: &App) -> Div {
    let mut buttons = buttons.into_iter().enumerate().peekable();
    let mut group = div()
        .flex()
        .items_center()
        .min_w_0()
        .max_w_full()
        .h(CONTROL_HEIGHT)
        .border_1()
        .border_color(cx.theme().input)
        .rounded(ui::rem(4.))
        .bg(ui::settings::input_surface(cx));
    while let Some((index, button)) = buttons.next() {
        if index > 0 {
            group = group.child(
                div()
                    .w(px(1.))
                    .ml(-px(1.))
                    .h(ui::rem(16.))
                    .flex_none()
                    .bg(cx.theme().foreground.alpha(0.16)),
            );
        }
        group = group.child(
            button
                .when(index == 0, |button| button.rounded_l(ui::rem(3.)))
                .when(buttons.peek().is_none(), |button| button.rounded_r(ui::rem(3.))),
        );
    }
    group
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
    let change = std::rc::Rc::new(change);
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
    stepper_frame(
        id,
        adjust(false, "减小", IconName::Minus),
        div()
            .text_sm()
            .text_center()
            .whitespace_nowrap()
            .line_height(ui::rem(18.))
            .font_family(cx.theme().mono_font_family.clone())
            .child(display),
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
