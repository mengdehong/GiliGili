use gpui_kit::{Context, Div, component::Disableable, div, prelude::*, px, rgb};

use crate::{
    detail::DetailView,
    preferences::danmaku::{BlockType, Numeric, NumericSetting, Prefs, numeric_settings},
    settings_view::{Section, more_settings},
};

use super::{QuickSettings, panel::panel_button};

const BLOCK_TYPES: [(BlockType, &str); 5] = [
    (BlockType::Scroll, "滚动"),
    (BlockType::Top, "顶部"),
    (BlockType::Bottom, "底部"),
    (BlockType::Colored, "彩色"),
    (BlockType::Advanced, "高级"),
];

impl DetailView {
    pub(super) fn render_danmaku_settings(&self, fullscreen: bool, cx: &Context<Self>) -> Div {
        let state = &self.danmaku;
        let size = if fullscreen {
            Numeric::FullscreenSize
        } else {
            Numeric::WindowSize
        };
        let settings = numeric_settings(&state.prefs);
        let appearance = [
            Numeric::Opacity,
            Numeric::Area,
            size,
            Numeric::ScrollDuration,
        ]
        .into_iter()
        .filter_map(|kind| settings.iter().find(|setting| setting.kind == kind))
        .map(|setting| self.danmaku_setting(setting, cx));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().flex().flex_wrap().gap_1().children(appearance))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(self.palette.player().muted))
                            .child("当前分 P 弹幕过滤"),
                    )
                    .child(div().flex().flex_wrap().items_center().gap_1().children(
                        BLOCK_TYPES.map(|(kind, label)| {
                            let blocked = state.blocks_type(kind);
                            crate::ui::chip(
                                ("block-danmaku", kind as usize),
                                label,
                                blocked,
                                self.palette.player(),
                            )
                            .accessibility_label(format!("屏蔽{label}弹幕"))
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    if let Some(quick) = view.danmaku_quick_mut(cx) {
                                        quick.blocked.insert(kind, !blocked);
                                        view.danmaku.rebuild_cues();
                                        cx.notify();
                                    }
                                },
                            ))
                        }),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1()
                            .children(
                                settings
                                    .iter()
                                    .find(|setting| setting.kind == Numeric::Cloud)
                                    .map(|setting| self.danmaku_setting(setting, cx)),
                            )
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
                    .children(state.avoid_subjects().then(|| {
                        let status = if self.cached.is_some() {
                            "缓存视频没有人物蒙版"
                        } else if !state.prefs.enabled {
                            "开启弹幕后应用人物蒙版"
                        } else {
                            state.mask.status(self.danmaku_position())
                        };
                        div()
                            .text_sm()
                            .text_color(rgb(self.palette.player().muted))
                            .child(status)
                    })),
            )
            .child(more_settings(Section::Danmaku, self.palette.player()))
    }

    fn danmaku_filter_toggle(
        &self,
        label: &'static str,
        enabled: bool,
        field: fn(&mut QuickSettings) -> &mut Option<bool>,
        cx: &Context<Self>,
    ) -> gpui_kit::component::button::Button {
        crate::ui::chip(label, label, enabled, self.palette.player()).on_click(cx.listener(
            move |view, _, _, cx| {
                let previous_merge = view.danmaku.merge();
                let previous_avoidance = view.danmaku.avoid_subjects();
                if let Some(quick) = view.danmaku_quick_mut(cx) {
                    *field(quick) = Some(!enabled);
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
            },
        ))
    }

    fn danmaku_setting(&self, setting: &NumericSetting, cx: &Context<Self>) -> Div {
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
        let label = match kind {
            Numeric::WindowSize | Numeric::FullscreenSize => "字号",
            Numeric::ScrollDuration => "滚动速度",
            _ => label,
        };
        let lower = value.saturating_sub(step).max(minimum);
        let upper = value.saturating_add(step).min(maximum);
        let (decrease, increase, display) = if kind == Numeric::ScrollDuration {
            let rate = f32::from(Prefs::default().scroll_duration) / f32::from(value);
            (upper, lower, format!("{rate:.2}×"))
        } else {
            (lower, upper, format(value))
        };
        let adjust = |index, symbol, action, next| {
            panel_button((label, index), symbol)
                .disabled(value == next)
                .accessibility_label(format!("{action}{label}"))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.set_danmaku_quick_number(kind, next, cx);
                }))
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .w(px(252.))
            .max_w_full()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(rgb(self.palette.player().surface))
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .text_color(rgb(self.palette.player().muted))
                    .child(label),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(adjust(0_usize, "−", "减小", decrease))
                    .child(
                        div()
                            .min_w(px(38.))
                            .text_center()
                            .text_sm()
                            .font_features(crate::ui::tabular_numbers())
                            .child(display),
                    )
                    .child(adjust(1_usize, "+", "增大", increase))
                    .children((kind == Numeric::Area).then(|| {
                        div().flex().gap_1().children([50_u16, 100].map(|preset| {
                            crate::ui::chip(
                                ("danmaku-area-preset", usize::from(preset)),
                                format!("{preset}%"),
                                value == preset,
                                self.palette.player(),
                            )
                            .accessibility_label(format!("显示区域设为{preset}%"))
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    view.set_danmaku_quick_number(Numeric::Area, preset, cx);
                                },
                            ))
                        }))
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
