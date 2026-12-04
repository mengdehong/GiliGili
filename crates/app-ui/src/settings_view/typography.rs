use gpui_kit::{
    Context, Div,
    assets::IconName,
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    rgb,
};

use crate::{InterfaceFonts, MainView, preferences::Settings, ui::Palette};

impl MainView {
    pub(super) fn scale_controls(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(Self::stepper(
                "interface-scale",
                "界面缩放",
                |settings| &mut settings.scale,
                self.settings.scale,
                (
                    *Settings::SCALE_RANGE.start(),
                    *Settings::SCALE_RANGE.end(),
                    10,
                ),
                "%",
                cx,
            ))
            .child(
                Button::new("reset-interface-scale")
                    .ghost()
                    .small()
                    .icon(IconName::RotateCcw)
                    .tooltip("恢复 100%")
                    .accessibility_label("恢复默认缩放")
                    .disabled(self.settings.scale == Settings::DEFAULT_SCALE)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.scale = Settings::DEFAULT_SCALE
                        });
                    })),
            )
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

    pub(super) fn font_file_controls(&self, cx: &Context<Self>) -> Div {
        let imported = cx.global::<InterfaceFonts>().stored.is_some();
        let install = self
            .data_button(
                "import-font-file",
                if imported { "替换" } else { "导入…" },
                cx,
                Self::open_font,
            )
            .secondary()
            .outline();
        let remove = imported.then(|| {
            self.data_button("reset-font-file", "移除", cx, Self::remove_font)
                .danger()
                .outline()
        });
        super::choices(std::iter::once(install).chain(remove))
    }
}
