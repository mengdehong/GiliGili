use gpui_kit::{
    Context, Div, Window,
    base::slider::{SliderEvent, SliderState},
    component::{Disableable, Sizable, slider::Slider, switch::Switch},
    div,
    prelude::*,
    px, rgb,
};

use crate::{
    detail::DetailView,
    preferences::danmaku::{BlockType, Numeric, NumericSetting, Prefs, numeric_settings},
    settings_view::{Section, more_settings},
    ui,
};

use super::{QuickSettings, panel::panel_button};

const BLOCK_TYPES: [(BlockType, &str); 5] = [
    (BlockType::Scroll, "滚动"),
    (BlockType::Top, "顶部"),
    (BlockType::Bottom, "底部"),
    (BlockType::Colored, "彩色"),
    (BlockType::Advanced, "高级"),
];
const AREAS: [u16; 4] = [25, 50, 75, 100];

impl DetailView {
    pub(super) fn render_danmaku_settings(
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
        let settings = numeric_settings(&state.prefs);
        let appearance = [
            (Numeric::Opacity, "不透明度"),
            (size, "弹幕字号"),
            (Numeric::ScrollDuration, "滚动速度"),
        ]
        .into_iter()
        .map(|(kind, label)| {
            let setting = settings
                .iter()
                .find(|setting| setting.kind == kind)
                .unwrap();
            self.danmaku_slider(setting, label, window, cx)
        })
        .collect::<Vec<_>>();
        let cloud = settings
            .iter()
            .find(|setting| setting.kind == Numeric::Cloud)
            .unwrap();
        let divider = || div().border_t_1().border_color(rgb(palette.border)).pt_2();

        div()
            .flex()
            .flex_col()
            .gap_2()
            .text_size(px(13.))
            .line_height(px(16.))
            .font_features(ui::tabular_numbers())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(appearance)
                    .child(self.danmaku_area(cx)),
            )
            .child(
                divider()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div().flex().justify_between().child("按类型显示").child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(palette.muted))
                                .child("当前分 P · 亮起为显示"),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .children(BLOCK_TYPES.map(|(kind, label)| {
                                let shown = !state.blocks_type(kind);
                                ui::chip(("block-danmaku", kind as usize), "", shown, palette)
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(26.))
                                    .px_0()
                                    .rounded_full()
                                    .toggled(shown)
                                    .accessibility_label(format!("显示{label}弹幕"))
                                    .child(div().child(label).when(!shown, |label| {
                                        label.text_color(rgb(palette.muted)).line_through()
                                    }))
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        if let Some(quick) = view.danmaku_quick_mut(cx) {
                                            quick.blocked.insert(kind, shown);
                                            view.danmaku.rebuild_cues();
                                            cx.notify();
                                        }
                                    }))
                            })),
                    ),
            )
            .child(
                divider()
                    .flex()
                    .flex_col()
                    .child(self.danmaku_cloud(cloud, cx))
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
            .child(more_settings(Section::Danmaku, palette))
    }

    fn danmaku_slider(
        &self,
        setting: &NumericSetting,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let NumericSetting {
            kind,
            value,
            minimum,
            maximum,
            step,
            format,
            ..
        } = *setting;
        let value = self.danmaku.numeric(kind, value);
        let speed = kind == Numeric::ScrollDuration;
        let position = move |value| {
            if speed {
                minimum + maximum - value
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
            format!(
                "{:.2}×",
                f32::from(Prefs::default().scroll_duration) / f32::from(value)
            )
        } else {
            format(value)
        };
        let palette = self.palette.player();
        div()
            .flex()
            .items_center()
            .gap_2()
            .h(px(28.))
            .child(div().w(px(74.)).flex_none().child(label))
            .child(
                div().flex_1().min_w_0().px_1().child(
                    Slider::new(&slider)
                        .accessibility_label(label)
                        .bg(rgb(palette.accent)),
                ),
            )
            .child(div().w(px(44.)).flex_none().text_right().child(display))
    }

    fn danmaku_area(&self, cx: &Context<Self>) -> Div {
        let value = self.danmaku.numeric(Numeric::Area, self.danmaku.prefs.area);
        let palette = self.palette.player();
        div()
            .flex()
            .items_center()
            .gap_2()
            .h_8()
            .child(
                div()
                    .w(px(74.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .child("显示区域")
                    .children((!AREAS.contains(&value)).then(|| {
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(palette.muted))
                            .child(format!("{value}%"))
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .p(px(2.))
                    .rounded_md()
                    .bg(rgb(palette.surface))
                    .children(AREAS.map(|area| {
                        ui::chip(
                            ("danmaku-area-preset", usize::from(area)),
                            format!("{area}%"),
                            value == area,
                            palette,
                        )
                        .flex_1()
                        .min_w_0()
                        .px_0()
                        .h(px(24.))
                        .toggled(value == area)
                        .accessibility_label(format!("显示区域 {area}%"))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.set_danmaku_quick_number(Numeric::Area, area, cx);
                        }))
                    })),
            )
    }

    fn danmaku_cloud(&self, setting: &NumericSetting, cx: &Context<Self>) -> Div {
        let NumericSetting {
            kind,
            label,
            value,
            minimum,
            maximum,
            step,
            format,
            ..
        } = *setting;
        let value = self.danmaku.numeric(kind, value);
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
            .h(px(28.))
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
                    .child(div().w(px(36.)).text_center().child(if value == 0 {
                        "关闭".to_owned()
                    } else {
                        format(value)
                    }))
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
        field: fn(&mut QuickSettings) -> &mut Option<bool>,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(28.))
            .child(label)
            .child(
                Switch::new(label)
                    .small()
                    .checked(enabled)
                    .color(rgb(self.palette.player().accent))
                    .accessibility_label(label)
                    .on_change(cx.listener(move |view, next: &bool, _, cx| {
                        let previous_merge = view.danmaku.merge();
                        let previous_avoidance = view.danmaku.avoid_subjects();
                        if let Some(quick) = view.danmaku_quick_mut(cx) {
                            *field(quick) = Some(*next);
                            if previous_merge != view.danmaku.merge() {
                                view.danmaku.rebuild_cues();
                            }
                            match (previous_avoidance, view.danmaku.avoid_subjects()) {
                                (false, true) => view.update_danmaku(cx),
                                (true, false) => view.danmaku.mask = Default::default(),
                                _ => {}
                            }
                            cx.notify();
                        }
                    })),
            )
    }

    fn set_danmaku_quick_number(&mut self, kind: Numeric, value: u16, cx: &mut Context<Self>) {
        if let Some(quick) = self.danmaku_quick_mut(cx) {
            quick.numeric.insert(kind, value);
            if kind == Numeric::Cloud {
                self.danmaku.rebuild_cues();
            }
            cx.notify();
        }
    }
}
