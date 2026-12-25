use std::{fs, path::PathBuf};

use gpui_kit::{
    Anchor, Context, Div, Entity, Focusable, PathPromptOptions, Subscription, Window,
    assets::IconName,
    base::{
        input::{InputEvent, InputState},
        slider::{SliderEvent, SliderState},
    },
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
        slider::Slider,
        tooltip::ManagedTooltipExt as _,
    },
    div,
    prelude::*,
    px, rems, rgb,
};
use ui_core::export::{ScreenshotFormat, ScreenshotPrefs, screenshot_preview};
use ui_kit::ui::{
    self, Palette,
    export::{prepare_directory, screenshot_directory},
    settings::{LABEL_SIZE, RowLayout, SettingRow, action_flow, hint, inset_input, row_inset},
};

use crate::{Card, SettingsView, controls::segmented, watching::WatchRows};

pub(crate) struct ScreenshotSettings {
    path_input: Entity<InputState>,
    editing_path: bool,
    path_notice: Option<String>,
    quality: Entity<SliderState>,
    template_input: Entity<InputState>,
    _subscriptions: [Subscription; 2],
}

impl ScreenshotSettings {
    pub(crate) fn new(
        prefs: &ScreenshotPrefs,
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Self {
        let range = ScreenshotPrefs::QUALITY_RANGE;
        let quality = cx.new(|_| {
            SliderState::new()
                .min(f32::from(*range.start()))
                .max(f32::from(*range.end()))
                .step(1.)
                .default_value(f32::from(prefs.quality))
        });
        let template_value = prefs.effective_template().to_owned();
        let template_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(ScreenshotPrefs::DEFAULT_TEMPLATE)
                .default_value(template_value)
        });
        let path_input = cx.new(|cx| InputState::new(window, cx).placeholder("截图保存目录的完整路径"));
        let quality_sub = cx.subscribe_in(&quality, window, |view, _, event, window, cx| match event {
            SliderEvent::Change(_) => cx.notify(),
            SliderEvent::Release(value) => {
                view.set_screenshot_quality(value.end().round() as u8, window, cx);
            }
        });
        let template_sub =
            cx.subscribe_in(&template_input, window, |view, _, event, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    view.commit_screenshot_template(window, cx);
                }
                InputEvent::Focus => {}
            });
        Self {
            path_input,
            editing_path: false,
            path_notice: None,
            quality,
            template_input,
            _subscriptions: [quality_sub, template_sub],
        }
    }

    pub(crate) fn sync(
        &mut self,
        prefs: &ScreenshotPrefs,
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) {
        let quality = f32::from(prefs.quality);
        if self.quality.read(cx).value().end() != quality {
            self.quality
                .update(cx, |slider, cx| slider.set_value(quality, window, cx));
        }
        let template = prefs.effective_template();
        if self.template_input.read(cx).value().as_ref() != template {
            self.template_input
                .update(cx, |input, cx| input.set_value(template, window, cx));
        }
    }
}

pub(super) fn matches_setting(title: &str, query: &str) -> bool {
    let any = |labels: &[&str]| labels.iter().any(|label| label.contains(query));
    match title {
        "保存目录" => any(&["截图目录", "截图路径", "图片目录"]),
        "图片格式" => any(&["png", "jpg", "jpeg", "webp", "截图格式"]),
        "图片质量" => any(&["截图质量", "画质", "压缩"]),
        "文件命名" => any(&[
            "命名模板",
            "文件名",
            "截图命名",
            "按月",
            "类型",
            "{title}",
            "{author}",
            "{pos}",
            "{type}",
            "{id}",
            "{time}",
        ]),
        _ => false,
    }
}

impl SettingsView {
    pub(super) fn screenshot_rows(
        &self,
        rows: &mut WatchRows,
        palette: Palette,
        cx: &Context<Self>,
    ) {
        let card = Card::Screenshot;
        let prefs = &self.settings.media.screenshot;

        if rows.matches(card, "保存目录") {
            let (actions, details) = self.screenshot_path_controls(cx);
            rows.push(
                card,
                div()
                    .id("screenshot-directory-row")
                    .child(SettingRow::new("保存目录", actions).render(cx))
                    .child(details),
            );
        }

        let format_options = [
            (ScreenshotFormat::Png, ScreenshotFormat::Png.label()),
            (ScreenshotFormat::Jpeg, ScreenshotFormat::Jpeg.label()),
            (ScreenshotFormat::Webp, ScreenshotFormat::Webp.label()),
        ];
        rows.add(
            (
                card,
                "图片格式",
                "",
                segmented(
                    "screenshot-format",
                    format_options,
                    prefs.format,
                    |view, format, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.media.screenshot.format = format;
                        });
                    },
                    cx,
                )
                .into_any_element(),
            ),
            cx,
        );

        if prefs.format.has_quality() {
            rows.add(
                (
                    card,
                    "图片质量",
                    "",
                    self.screenshot_quality_control(palette, cx).into_any_element(),
                ),
                cx,
            );
        }

        if rows.matches(card, "文件命名") {
            rows.push(card, self.screenshot_template_row(palette, cx));
        }
    }

    fn screenshot_path_controls(&self, cx: &Context<Self>) -> (Div, Div) {
        let editor = &self.screenshot_settings;
        let resolved = screenshot_directory(self.settings.media.screenshot.directory.as_deref());
        let location = resolved
            .as_ref()
            .map_or_else(|error| error.clone(), |path| path.display().to_string());
        let folder = resolved.ok();
        let weak = cx.weak_entity();
        let customized = self.settings.media.screenshot.directory.is_some();
        let more = ui::page::icon_button("screenshot-path-options", IconName::Ellipsis, "目录操作")
            .dropdown_menu_with_anchor(Anchor::TopCenter, move |menu, _, _| {
                let edit = weak.clone();
                let reset = weak.clone();
                menu.item(PopupMenuItem::new("手动输入路径").on_click(move |_, window, cx| {
                    let _ = edit.update(cx, |view, cx| view.edit_screenshot_path(window, cx));
                }))
                .when_some(folder.as_ref(), |menu, path| {
                    let open = path.clone();
                    let copy = path.clone();
                    let view = weak.clone();
                    menu.item(PopupMenuItem::new("打开路径").on_click(move |_, _, cx| {
                        match fs::create_dir_all(&open) {
                            Ok(()) => cx.open_with_system(&open),
                            Err(error) => {
                                let _ = view.update(cx, |view, cx| {
                                    view.screenshot_settings.path_notice = Some(error.to_string());
                                    cx.notify();
                                });
                            }
                        }
                    }))
                    .item(ui::feedback::copy_text_item("复制路径", copy.display().to_string()))
                })
                .item(
                    PopupMenuItem::new("恢复默认目录")
                        .danger()
                        .disabled(!customized)
                        .on_click(move |_, window, cx| {
                            let _ = reset
                                .update(cx, |view, cx| view.set_screenshot_path(None, window, cx));
                        }),
                )
            });
        let actions = action_flow()
            .justify_end()
            .child(
                hint(location.clone(), cx)
                    .id("screenshot-location")
                    .font_family(cx.theme().mono_font_family.clone())
                    .max_w(rems(20.))
                    .whitespace_nowrap()
                    .text_ellipsis_middle()
                    .managed_tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(location.clone())
                            .build(window, cx)
                    }),
            )
            .child(
                Button::new("pick-screenshot-path")
                    .secondary()
                    .outline()
                    .small()
                    .label("更改…")
                    .on_click(cx.listener(|view, _, window, cx| view.pick_screenshot_path(window, cx))),
            )
            .child(more);
        let details = div()
            .when(editor.editing_path, |column| {
                let controls = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div().flex_1().min_w_0().child(
                            inset_input(&editor.path_input, cx)
                                .w_full()
                                .accessibility_id("screenshot-path-input"),
                        ),
                    )
                    .child(
                        Button::new("cancel-screenshot-path")
                            .secondary()
                            .outline()
                            .small()
                            .label("取消")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.screenshot_settings.editing_path = false;
                                view.screenshot_settings.path_notice = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("apply-screenshot-path")
                            .secondary()
                            .outline()
                            .small()
                            .label("应用路径")
                            .on_click(cx.listener(|view, _, window, cx| {
                                let path = PathBuf::from(
                                    view.screenshot_settings.path_input.read(cx).value().trim(),
                                );
                                view.set_screenshot_path(Some(path), window, cx);
                            })),
                    );
                column.child(
                    SettingRow::new("新截图目录", controls)
                        .layout(RowLayout::Editor)
                        .render(cx),
                )
            })
            .children(editor.path_notice.as_ref().map(|notice| {
                hint(notice.clone(), cx)
                    .px_4()
                    .pb_2()
                    .text_color(cx.theme().danger)
            }));
        (actions, details)
    }

    fn screenshot_quality_control(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let quality = self.screenshot_settings.quality.read(cx).value().end().round() as u8;
        div()
            .flex()
            .items_center()
            .gap_2()
            .w(rems(21.))
            .max_w_full()
            .child(
                div().flex_1().min_w_0().px_1().child(
                    Slider::new(&self.screenshot_settings.quality)
                        .accessibility_label("截图图片质量")
                        .bg(rgb(palette.primary_fill())),
                ),
            )
            .child(
                div()
                    .w(rems(3.))
                    .text_sm()
                    .text_right()
                    .child(format!("{quality}%")),
            )
            .child(
                Button::new("reset-screenshot-quality")
                    .small()
                    .ghost()
                    .icon(IconName::RefreshCw)
                    .tooltip("恢复默认质量")
                    .accessibility_label("恢复默认质量")
                    .disabled(quality == ScreenshotPrefs::DEFAULT_QUALITY)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.set_screenshot_quality(ScreenshotPrefs::DEFAULT_QUALITY, window, cx);
                    })),
            )
    }

    fn screenshot_template_row(&self, _palette: Palette, cx: &Context<Self>) -> gpui_kit::Stateful<Div> {
        let draft = self.screenshot_settings.template_input.read(cx).value();
        let preview_prefs = ScreenshotPrefs {
            template: draft.to_string(),
            ..self.settings.media.screenshot.clone()
        };
        let preview = screenshot_preview(&preview_prefs);
        let is_default = draft.trim() == ScreenshotPrefs::DEFAULT_TEMPLATE || draft.trim().is_empty();
        let controls = div()
            .flex()
            .items_center()
            .gap_1()
            .w(rems(20.))
            .max_w_full()
            .child(
                div().flex_1().min_w_0().child(
                    inset_input(&self.screenshot_settings.template_input, cx)
                        .w_full()
                        .accessibility_id("screenshot-template-input"),
                ),
            )
            .child(
                Button::new("reset-screenshot-template")
                    .small()
                    .ghost()
                    .icon(IconName::RefreshCw)
                    .tooltip("恢复默认命名")
                    .accessibility_label("恢复默认命名")
                    .disabled(is_default)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.set_screenshot_template(
                            ScreenshotPrefs::DEFAULT_TEMPLATE.to_owned(),
                            window,
                            cx,
                        );
                    })),
            );
        let chip_fill = cx.theme().foreground.alpha(0.06);
        let tokens = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap_1()
            .children(
                ScreenshotPrefs::PLACEHOLDERS
                    .into_iter()
                    .enumerate()
                    .map(|(index, (token, label))| {
                        Button::new(("screenshot-token", index))
                            .ghost()
                            .h(rems(20. / 14.))
                            .px_1p5()
                            .rounded(px(4.))
                            .bg(chip_fill)
                            .text_xs()
                            .label(format!("+{label}"))
                            .tooltip(format!("插入 {token}"))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.append_screenshot_token(token, window, cx);
                            }))
                    }),
            );
        let preview_tooltip = preview.clone();
        row_inset()
            .id("screenshot-template-row")
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_size(LABEL_SIZE).child("文件命名"))
                    .child(controls),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_x_3()
                    .gap_y_1()
                    .child(
                        hint(preview, cx)
                            .id("screenshot-template-preview")
                            .font_family(cx.theme().mono_font_family.clone())
                            .max_w(rems(20.))
                            .whitespace_nowrap()
                            .text_ellipsis_middle()
                            .managed_tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(preview_tooltip.clone())
                                    .build(window, cx)
                            }),
                    )
                    .child(tokens),
            )
    }

    fn edit_screenshot_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let location = screenshot_directory(self.settings.media.screenshot.directory.as_deref())
            .map_or_else(|_| String::new(), |path| path.display().to_string());
        let editor = &mut self.screenshot_settings;
        if !editor.editing_path {
            editor.editing_path = true;
            editor
                .path_input
                .update(cx, |input, cx| input.set_value(location, window, cx));
        }
        let focus = editor.path_input.read(cx).focus_handle(cx);
        window.defer(cx, move |window, cx| window.focus(&focus, cx));
        cx.notify();
    }

    fn pick_screenshot_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let result = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择截图保存目录".into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = result.await;
            match result {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        let _ = view.update_in(cx, |view, window, cx| {
                            view.set_screenshot_path(Some(path), window, cx)
                        });
                    }
                }
                Ok(Err(error)) => {
                    let _ = view.update_in(cx, |view, _, cx| {
                        view.screenshot_settings.path_notice = Some(error.to_string());
                        cx.notify();
                    });
                }
                _ => {}
            }
        })
        .detach();
    }

    fn set_screenshot_path(
        &mut self,
        path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let directory = match path.as_ref() {
            Some(path) if path.is_absolute() => Ok(path.clone()),
            Some(_) => Err("请输入完整的截图保存目录路径。".into()),
            None => screenshot_directory(None),
        };
        let result = directory.and_then(|directory| {
            prepare_directory(&directory).map_err(|error| format!("无法使用该目录。{error}"))
        });
        match result {
            Ok(directory) => {
                self.edit_settings(window, cx, move |settings| {
                    settings.media.screenshot.directory = path.map(|_| directory);
                });
                if self.settings_error.is_none() {
                    self.screenshot_settings.editing_path = false;
                    self.screenshot_settings.path_notice = None;
                }
            }
            Err(error) => self.screenshot_settings.path_notice = Some(error),
        }
        cx.notify();
    }

    pub(crate) fn set_screenshot_quality(
        &mut self,
        quality: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = ScreenshotPrefs::QUALITY_RANGE;
        let quality = quality.clamp(*range.start(), *range.end());
        if self.settings.media.screenshot.quality != quality {
            self.edit_settings(window, cx, |settings| {
                settings.media.screenshot.quality = quality;
            });
        }
        self.screenshot_settings
            .sync(&self.settings.media.screenshot, window, cx);
    }

    fn commit_screenshot_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self
            .screenshot_settings
            .template_input
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let next = if value.is_empty() {
            ScreenshotPrefs::DEFAULT_TEMPLATE.to_owned()
        } else {
            value
        };
        self.set_screenshot_template(next, window, cx);
    }

    fn set_screenshot_template(
        &mut self,
        template: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.media.screenshot.template != template {
            self.edit_settings(window, cx, |settings| {
                settings.media.screenshot.template = template;
            });
        }
        self.screenshot_settings
            .sync(&self.settings.media.screenshot, window, cx);
    }

    fn append_screenshot_token(
        &mut self,
        token: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .screenshot_settings
            .template_input
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let next = if current.is_empty() {
            token.to_owned()
        } else if current.ends_with(['_', '-', ' ']) {
            format!("{current}{token}")
        } else {
            format!("{current}_{token}")
        };
        self.set_screenshot_template(next, window, cx);
    }
}
