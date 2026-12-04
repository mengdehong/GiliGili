use gpui_kit::{
    Context, Div, Rems, Window,
    component::button::{Button, ButtonCustomVariant, ButtonVariants},
    div,
    prelude::*,
    rems, rgb,
};

use crate::{
    CurrentSettings, InterfaceFonts, MainView,
    preferences::Settings,
    ui::{
        Palette, tabular_numbers,
        tick_slider::{TickSlider, TickSliderEvent},
    },
};

pub(super) const CONTROL_HEIGHT: Rems = rems(2.);
pub(super) const CONTROL_RADIUS: Rems = rems(6. / 14.);

impl MainView {
    pub(super) fn scale_controls(
        &self,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let selected = self.settings.scale;
        let view = cx.weak_entity();
        let reset = Button::new("reset-interface-scale")
            .ghost()
            .h(CONTROL_HEIGHT)
            .rounded(CONTROL_RADIUS.to_pixels(window.rem_size()))
            .w(rems(3.75))
            .px_0()
            .text_sm()
            .label(format!("{selected}%"))
            .when(selected != Settings::DEFAULT_SCALE, |button| {
                button
                    .tooltip("恢复 100%")
                    .accessibility_label(format!("{selected}% · 恢复默认缩放"))
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.set_interface_scale(Settings::DEFAULT_SCALE, window, cx);
                    }))
            });
        div()
            .flex()
            .items_center()
            .gap_1()
            .w(rems(19.5))
            .max_w_full()
            .h(CONTROL_HEIGHT)
            .font_features(tabular_numbers())
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(rgb(palette.muted))
                    .child("A"),
            )
            .child(div().flex_1().min_w_0().child(TickSlider {
                id: "interface-scale-slider".into(),
                stops: Settings::SCALE_RANGE.step_by(10).collect(),
                selected,
                normal: Settings::DEFAULT_SCALE,
                palette,
                accessibility_label: format!("界面缩放 · {selected}%").into(),
                tick_caption: None,
                on_event: Box::new(move |event, window, cx| {
                    let _ = view.update(cx, |view, cx| match event {
                        TickSliderEvent::Change(value) => {
                            if !super::DataSettings::busy(cx) && view.settings.scale != value {
                                view.settings.scale = value;
                                cx.notify();
                            }
                        }
                        TickSliderEvent::Release(value) => {
                            view.set_interface_scale(value, window, cx);
                        }
                        TickSliderEvent::Cancel => {
                            let saved = cx.global::<CurrentSettings>().0.scale;
                            view.set_interface_scale(saved, window, cx);
                        }
                    });
                }),
            }))
            .child(
                div()
                    .flex_none()
                    .text_base()
                    .text_color(rgb(palette.muted))
                    .child("A"),
            )
            .child(reset)
    }

    fn set_interface_scale(&mut self, value: u16, window: &mut Window, cx: &mut Context<Self>) {
        let saved = cx.global::<CurrentSettings>().0.scale;
        let preview = std::mem::replace(&mut self.settings.scale, saved);
        if value != saved {
            self.edit_settings(window, cx, |settings| settings.scale = value);
        } else if preview != saved {
            cx.notify();
        }
    }

    pub(super) fn font_file_description(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let fonts = cx.global::<InterfaceFonts>();
        let name = fonts
            .stored
            .as_ref()
            .map_or("支持 .ttf / .otf", |file| &file.name);
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().min_w_0().truncate().child(name.to_owned()))
            .when(fonts.restart_needed(), |detail| {
                detail.child(
                    div()
                        .flex_none()
                        .rounded_full()
                        .px_2()
                        .bg(rgb(palette.warning.tint))
                        .text_color(rgb(palette.warning.ink))
                        .child("需重启生效"),
                )
            })
    }

    pub(super) fn font_file_controls(
        &self,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let imported = cx.global::<InterfaceFonts>().stored.is_some();
        let style = |button: Button| {
            button
                .h(CONTROL_HEIGHT)
                .rounded(CONTROL_RADIUS.to_pixels(window.rem_size()))
                .text_sm()
        };
        let install = self.data_button(
            "import-font-file",
            if imported { "替换" } else { "导入…" },
            cx,
            Self::open_font,
        );
        let mut buttons = vec![style(if imported {
            install.secondary().outline()
        } else {
            install.primary()
        })];
        if imported {
            let danger = rgb(palette.danger.ink).into();
            let tint = rgb(palette.danger.tint).into();
            buttons.push(style(
                self.data_button("reset-font-file", "移除", cx, Self::remove_font)
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .foreground(rgb(palette.muted).into())
                            .hover_foreground(danger)
                            .hover(tint)
                            .active(tint),
                    ),
            ));
        }
        super::choices(buttons)
    }
}
