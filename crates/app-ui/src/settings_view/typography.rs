use gpui_kit::{
    Anchor, Context, Div, IntoElement,
    assets::IconName,
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    rems, rgb,
};

use crate::{InterfaceFonts, MainView, preferences::Settings, ui::Palette};

use super::{DataSettings, controls::choice};

type FontAction = fn(&mut MainView, &mut gpui_kit::Window, &mut Context<MainView>);
use crate::ui::settings::CONTROL_HEIGHT;

impl MainView {
    pub(super) fn scale_controls(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_2()
            .children((self.settings.scale != Settings::DEFAULT_SCALE).then(|| {
                Button::new("reset-interface-scale")
                    .ghost()
                    .small()
                    .icon(IconName::RotateCcw)
                    .tooltip("恢复 100%")
                    .accessibility_label("恢复默认缩放")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.scale = Settings::DEFAULT_SCALE
                        });
                    }))
            }))
            .child(Self::stepper(
                "interface-scale",
                "界面缩放",
                |settings| &mut settings.scale,
                self.settings.scale,
                (
                    *Settings::SCALE_RANGE.start(),
                    *Settings::SCALE_RANGE.end(),
                    Settings::SCALE_STEP,
                ),
                "%",
                cx,
            ))
    }

    pub(super) fn interface_font_preview(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let fonts = cx.global::<InterfaceFonts>();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_1p5()
            .gap_y_1()
            .child(
                div()
                    .font_family(fonts.resolve(&self.settings).to_owned())
                    .child("哔哩哔哩 · Aa 123"),
            )
            .child("· 支持导入 .ttf / .otf")
            .children(fonts.stored.as_ref().map(|file| {
                div()
                    .max_w_full()
                    .truncate()
                    .child(format!("· {}", file.name))
            }))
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

    pub(super) fn interface_font_controls(&self, cx: &Context<Self>) -> Div {
        let fonts = cx.global::<InterfaceFonts>();
        let system_font = format!("默认 · {}", fonts.default);
        let selected_font = fonts.selected(&self.settings).map(str::to_owned);
        let shown_font = selected_font.clone().unwrap_or_else(|| system_font.clone());
        let select = choice(
            "interface-font",
            "界面字体",
            std::iter::once((None, system_font)).chain(
                fonts
                    .installed
                    .iter()
                    .map(|family| (Some(family.clone()), family.clone())),
            ),
            (selected_font, shown_font),
            |view: &mut MainView, font, window, cx| {
                view.edit_settings(window, cx, |settings| settings.font_family = font);
            },
            cx,
        )
        .searchable(rems(200. / 14.));
        let action = if fonts.stored.is_some() {
            let view = cx.weak_entity();
            Button::new("manage-font-file")
                .small()
                .label("本地字体")
                .secondary()
                .outline()
                .h(CONTROL_HEIGHT)
                .disabled(DataSettings::busy(cx))
                .dropdown_caret(true)
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                    let actions: [(_, FontAction, _); 2] = [
                        ("替换字体…", Self::open_font, false),
                        ("移除字体", Self::remove_font, true),
                    ];
                    actions
                        .into_iter()
                        .fold(menu, |menu, (label, action, danger)| {
                            let view = view.clone();
                            let item = PopupMenuItem::new(label).on_click(move |_, window, cx| {
                                if !DataSettings::busy(cx) {
                                    let _ = view.update(cx, |view, cx| action(view, window, cx));
                                }
                            });
                            menu.item(if danger { item.danger() } else { item })
                        })
                })
                .into_any_element()
        } else {
            self.data_button("import-font-file", "导入…", cx, Self::open_font)
                .secondary()
                .outline()
                .h(CONTROL_HEIGHT)
                .into_any_element()
        };
        div()
            .max_w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap_2()
            .child(select)
            .child(action)
    }
}
