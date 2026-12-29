use std::time::Duration;

use gpui_kit::{
    Context, Div, Window,
    assets::IconName,
    base::slider::{SliderEvent, SliderState},
    component::{
        Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        slider::Slider,
        tooltip::{ManagedTooltipExt as _, Tooltip},
    },
    div,
    prelude::*,
    rgb,
};

use ui_core::navigation::SettingsSection as Section;

use crate::DetailView;
use ui_core::preferences::danmaku::{AREA_PRESETS, BLOCK_TYPES, Numeric, NumericSetting, Prefs};
use ui_kit::ui::{
    self,
    browse::ghost_colors,
    page::soft_accent_colors,
    player,
    settings::{CONTROL_HEIGHT, more_settings_button},
};

use super::{DanmakuPreferences, DefaultChanges, DefaultsFeedback, panel::panel_button};

const DEFAULTS_FEEDBACK_DURATION: Duration = Duration::from_millis(1500);

impl DetailView {
    pub(crate) fn render_danmaku_settings(
        &self,
        fullscreen: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let state = &self.danmaku;
        let palette = self.palette.player();
        let size = if fullscreen {
            Numeric::FullscreenSize
        } else {
            Numeric::WindowSize
        };
        let appearance = [
            (Numeric::Opacity, "不透明度"),
            (size, "弹幕字号"),
            (Numeric::ScrollDuration, "滚动速度"),
        ]
        .map(|(kind, label)| self.danmaku_slider(kind, label, window, cx));
        let divider = || div().border_t_1().border_color(rgb(palette.border)).pt_2();

        div()
            .flex()
            .flex_col()
            .gap_2()
            .font_features(ui::tabular_numbers())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(appearance)
                    .child(self.danmaku_area(cx)),
            )
            .child(divider().child(player::danmaku_setting("显示类型").child(
                player::danmaku_presets(palette).children(BLOCK_TYPES.map(|(kind, label)| {
                    let shown = !state.blocks_type(kind);
                    let glyph = match kind {
                        danmaku_core::preferences::BlockType::Scroll => Some("danmaku-scroll"),
                        danmaku_core::preferences::BlockType::Top => Some("danmaku-top"),
                        danmaku_core::preferences::BlockType::Bottom => Some("danmaku-bottom"),
                        _ => None,
                    };
                    player::danmaku_preset(("block-danmaku", kind as usize), "", shown, palette)
                        .accessibility_label(format!("显示{label}弹幕"))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .children(glyph.map(|name| {
                                    Icon::empty().path(format!("iconoir/{name}.svg")).size(ui::rem(14.))
                                }))
                                .child(div().child(label).when(!shown, |label| {
                                    label.text_color(rgb(palette.muted)).line_through()
                                })),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Some(quick) = view.danmaku_quick_mut(cx) {
                                quick.defaults.blocked.insert(kind, shown);
                                view.danmaku.rebuild_cues_and_clear_overlay(cx);
                                view.danmaku_defaults_changed(cx);
                            }
                        }))
                })),
            )))
            .child(
                divider()
                    .flex()
                    .flex_col()
                    .child(self.danmaku_cloud(cx))
                    .child(self.danmaku_filter_toggle(
                        "避开人物",
                        state.avoid_subjects(),
                        |quick| &mut quick.avoid_subjects,
                        cx,
                    ))
                    .child(self.danmaku_filter_toggle(
                        "合并重复弹幕",
                        state.merge(),
                        |quick| &mut quick.merge,
                        cx,
                    )),
            )
            .child(self.danmaku_settings_footer(cx))
    }

    fn danmaku_settings_footer(&self, cx: &Context<Self>) -> Div {
        let palette = self.palette.player();
        let state = &self.danmaku;
        let pending = state.quick().is_some_and(|quick| !quick.defaults.is_empty());
        let status = if pending {
            Button::new("save-danmaku-defaults")
                .small()
                .custom(soft_accent_colors(palette, cx))
                .h(CONTROL_HEIGHT)
                .px_2()
                .label("设为默认")
                .on_click(cx.listener(|view, _, _, cx| {
                    if let Some(quick) = view.danmaku_quick_mut(cx)
                        && !quick.defaults.is_empty()
                    {
                        let changes = quick.defaults.clone();
                        cx.emit(DanmakuPreferences::SaveDefaults(changes));
                    }
                }))
                .into_any_element()
        } else {
            let saved = matches!(state.defaults_feedback, Some(DefaultsFeedback::Saved { .. }));
            let accent = rgb(palette.accent);
            div()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .text_xs()
                .text_color(rgb(palette.muted))
                .when_else(
                    saved,
                    |status| {
                        status
                            .text_color(accent)
                            .child(Icon::new(IconName::Check).size(ui::rem(12.)).text_color(accent))
                            .child("已设为默认")
                    },
                    |status| status.child("默认"),
                )
                .into_any_element()
        };
        div()
            .border_t_1()
            .border_color(rgb(palette.border))
            .pt_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .h(CONTROL_HEIGHT)
                    .child(status)
                    .child(
                        more_settings_button(Section::Danmaku, "更多设置", palette)
                            .custom(ghost_colors(palette.muted, palette, cx))
                            .h(CONTROL_HEIGHT)
                            .accessibility_label("更多弹幕设置")
                            .child(Icon::new(IconName::ChevronRight).size(ui::rem(12.))),
                    ),
            )
            .when(pending, |footer| match &state.defaults_feedback {
                Some(DefaultsFeedback::Failed(error)) => footer.child(
                    div()
                        .px_2()
                        .pt_1()
                        .text_xs()
                        .text_color(rgb(palette.danger.ink))
                        .child(error.clone()),
                ),
                _ => footer,
            })
    }

    pub fn finish_saving_danmaku_defaults(
        &mut self,
        result: Result<Prefs, String>,
        cx: &mut Context<Self>,
    ) {
        self.danmaku.defaults_feedback = Some(match result {
            Ok(prefs) => {
                self.set_danmaku_preferences(prefs, None, cx);
                DefaultsFeedback::Saved {
                    _expiry: cx.spawn(async move |view, cx| {
                        cx.background_executor().timer(DEFAULTS_FEEDBACK_DURATION).await;
                        let _ = view.update(cx, |view, cx| {
                            view.danmaku.defaults_feedback = None;
                            cx.notify();
                        });
                    }),
                }
            }
            Err(error) => DefaultsFeedback::Failed(error),
        });
        cx.notify();
    }

    fn danmaku_slider(
        &self,
        kind: Numeric,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let setting = kind.setting();
        let danmaku = &self.danmaku;
        let value = danmaku.numeric(kind, setting.value(&danmaku.prefs));
        let NumericSetting { minimum, maximum, step, format, .. } = setting;
        let speed = kind == Numeric::ScrollDuration;
        let position = move |value| {
            if speed {
                Prefs::scroll_speed_slider_position(value)
            } else {
                value
            }
        };
        let selected = f32::from(position(value));
        let view = cx.weak_entity();
        let slider = window
            .use_keyed_state(("danmaku-quick-slider", kind as usize), cx, |_, cx| {
                let slider = cx.new(|_| {
                    SliderState::new()
                        .min(f32::from(minimum))
                        .max(f32::from(maximum))
                        .step(f32::from(step))
                        .default_value(selected)
                });
                let events = cx.subscribe(&slider, move |_, _, event, cx| {
                    if let SliderEvent::Change(value) = event {
                        let _ = view.update(cx, |view, cx| {
                            view.set_danmaku_quick_number(
                                kind,
                                position(value.end().round() as u16),
                                cx,
                            );
                        });
                    }
                });
                (slider, events)
            })
            .read(cx)
            .0
            .clone();
        if slider.read(cx).value().end() != selected {
            slider.update(cx, |slider, cx| slider.set_value(selected, window, cx));
        }
        let display = if speed {
            Prefs::format_scroll_speed(value)
        } else {
            format(value)
        };
        let tooltip = speed.then(|| Prefs::scroll_speed_tooltip(value));
        let palette = self.palette.player();
        let label_el = div()
            .id(("danmaku-quick-label", kind as usize))
            .when_some(tooltip.clone(), |el, tip| {
                el.managed_tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .child(label);
        let slider_el = div()
            .id(("danmaku-quick-slider-wrap", kind as usize))
            .flex_1()
            .min_w_0()
            .px_1()
            .when_some(tooltip.clone(), |el, tip| {
                el.managed_tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .child(Slider::new(&slider).accessibility_label(label).bg(rgb(palette.accent)));
        let readout_el = div()
            .id(("danmaku-quick-readout", kind as usize))
            .w(ui::rem(44.))
            .flex_none()
            .text_right()
            .when_some(tooltip, |el, tip| {
                el.managed_tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .child(display);
        player::danmaku_setting(label_el)
            .h(ui::rem(28.))
            .child(slider_el)
            .child(readout_el)
    }

    fn danmaku_area(&self, cx: &Context<Self>) -> Div {
        let kind = Numeric::Area;
        let setting = kind.setting();
        let danmaku = &self.danmaku;
        let value = danmaku.numeric(kind, setting.value(&danmaku.prefs));
        let NumericSetting { label, format, .. } = setting;
        let palette = self.palette.player();
        player::danmaku_setting(
            div().flex().flex_col().child(label).children(
                (!AREA_PRESETS.contains(&value))
                    .then(|| div().text_xs().text_color(rgb(palette.muted)).child(format(value))),
            ),
        )
        .h_8()
        .child(player::danmaku_presets(palette).children(AREA_PRESETS.map(|area| {
            let display = format(area);
            let accessibility_label = format!("{label} {display}");
            player::danmaku_preset(
                ("danmaku-area-preset", usize::from(area)),
                display,
                value == area,
                palette,
            )
            .accessibility_label(accessibility_label)
            .on_click(cx.listener(move |view, _, _, cx| {
                view.set_danmaku_quick_number(kind, area, cx);
            }))
        })))
    }

    fn danmaku_cloud(&self, cx: &Context<Self>) -> Div {
        let kind = Numeric::Cloud;
        let setting = kind.setting();
        let danmaku = &self.danmaku;
        let value = danmaku.numeric(kind, setting.value(&danmaku.prefs));
        let NumericSetting { label, minimum, maximum, step, format, .. } = setting;
        let stepper = |id, symbol, action, next| {
            panel_button(id, symbol)
                .disabled(value == next)
                .accessibility_label(format!("{action}{label}等级"))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.set_danmaku_quick_number(kind, next, cx);
                }))
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(ui::rem(28.))
            .child(label)
            .child(
                div()
                    .flex()
                    .items_center()
                    .rounded_md()
                    .bg(rgb(self.palette.player().surface))
                    .child(stepper(
                        "danmaku-cloud-down",
                        "−",
                        "降低",
                        value.saturating_sub(step).max(minimum),
                    ))
                    .child(div().w(ui::rem(36.)).text_center().child(format(value)))
                    .child(stepper(
                        "danmaku-cloud-up",
                        "+",
                        "提高",
                        value.saturating_add(step).min(maximum),
                    )),
            )
    }

    fn danmaku_filter_toggle(
        &self,
        label: &'static str,
        enabled: bool,
        field: fn(&mut DefaultChanges) -> &mut Option<bool>,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(ui::rem(28.))
            .child(label)
            .child(
                ui::switch(label, label, enabled)
                    .color(rgb(self.palette.player().accent))
                    .on_change(cx.listener(move |view, next: &bool, _, cx| {
                        let previous_merge = view.danmaku.merge();
                        let previous_avoidance = view.danmaku.avoid_subjects();
                        if let Some(quick) = view.danmaku_quick_mut(cx) {
                            *field(&mut quick.defaults) = Some(*next);
                            if previous_merge != view.danmaku.merge() {
                                view.danmaku.rebuild_cues_and_clear_overlay(cx);
                            }
                            match (previous_avoidance, view.danmaku.avoid_subjects()) {
                                (false, true) => view.update_danmaku(cx),
                                (true, false) => view.danmaku.clear_mask(),
                                (false, false) | (true, true) => {}
                            }
                            view.danmaku_defaults_changed(cx);
                        }
                    })),
            )
    }

    fn set_danmaku_quick_number(&mut self, kind: Numeric, value: u16, cx: &mut Context<Self>) {
        if let Some(quick) = self.danmaku_quick_mut(cx) {
            quick.defaults.numeric.insert(kind, value);
            if kind == Numeric::Cloud {
                self.danmaku.rebuild_cues_and_clear_overlay(cx);
            }
            self.danmaku_defaults_changed(cx);
        }
    }

    fn danmaku_defaults_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(quick) = &mut self.danmaku.quick {
            quick.defaults.retain_differences(&self.danmaku.prefs);
        }
        self.danmaku.defaults_feedback = None;
        cx.notify();
    }
}
