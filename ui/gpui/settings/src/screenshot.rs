use std::path::PathBuf;

use gpui_kit::{
    Anchor, Context, Div, Entity, FocusHandle, Focusable, PathPromptOptions, Subscription, Task, Window,
    assets::IconName,
    base::{
        input::{Escape, InputEvent, InputState},
        slider::{SliderEvent, SliderState},
    },
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonVariants},
        menu::{ContextMenuExt, DropdownMenu, PopupMenuItem},
        slider::Slider,
        tooltip::ManagedTooltipExt as _,
    },
    div,
    prelude::*,
    rems, rgb,
};
use ui_core::export::{ScreenshotFormat, ScreenshotPrefs, screenshot_preview, screenshot_variables};
use ui_kit::ui::{
    self, Palette,
    export::{display_path, prepare_directory, screenshot_directory},
    settings::{CONTROL_HEIGHT, LABEL_SIZE, SettingRow, action_flow, hint, inset_input, row_inset},
};

use crate::{Card, Dismiss, SettingsView, controls::segmented, watching::WatchRows};

pub(crate) struct ScreenshotSettings {
    path_notice: Option<String>,
    path_task: Option<Task<()>>,
    quality: Entity<SliderState>,
    _quality_sub: Subscription,
    edit_button: FocusHandle,
    editor: Option<TemplateEditor>,
}

struct TemplateEditor {
    input: Entity<InputState>,
    _subscription: Subscription,
}

impl TemplateEditor {
    fn draft(&self, prefs: &ScreenshotPrefs, cx: &Context<SettingsView>) -> ScreenshotPrefs {
        ScreenshotPrefs {
            template: self.input.read(cx).value().to_string(),
            format: prefs.format,
            ..ScreenshotPrefs::default()
        }
    }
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
        let quality_sub = cx.subscribe_in(&quality, window, |view, _, event, window, cx| match event {
            SliderEvent::Change(_) => cx.notify(),
            SliderEvent::Release(value) => {
                view.set_screenshot_quality(value.end().round() as u8, window, cx);
            }
        });
        Self {
            path_notice: None,
            path_task: None,
            quality,
            _quality_sub: quality_sub,
            edit_button: cx.focus_handle(),
            editor: None,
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
    }
}

pub(super) fn matches_setting(title: &str, query: &str) -> bool {
    let any = |labels: &[&str]| labels.iter().any(|label| label.contains(query));
    match title {
        "保存目录" => any(&["截图目录", "截图路径", "图片目录", "按月归档"]),
        "图片格式" => any(&["png", "jpg", "jpeg", "webp", "截图格式"]),
        "图片质量" => any(&["截图质量", "画质", "压缩"]),
        "文件命名" => {
            any(&["命名模板", "文件名", "截图命名", "插入变量"])
                || ScreenshotPrefs::PLACEHOLDERS
                    .iter()
                    .any(|(token, label)| any(&[token, label]))
        }
        _ => false,
    }
}

impl SettingsView {
    pub(super) fn screenshot_rows(&self, rows: &mut WatchRows, palette: Palette, cx: &Context<Self>) {
        let card = Card::Screenshot;
        let prefs = &self.settings.media.screenshot;

        if rows.matches(card, "保存目录") {
            rows.push(card, self.screenshot_directory_row(cx));
        }

        let format_options = ScreenshotFormat::ALL.map(|format| (format, format.label()));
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
            rows.push(card, self.screenshot_template_row(cx));
        }
    }

    fn screenshot_directory_row(&self, cx: &Context<Self>) -> gpui_kit::Stateful<Div> {
        let custom = self.settings.media.screenshot.directory.as_deref();
        let busy = self.screenshot_settings.path_task.is_some();
        let mut actions = action_flow().justify_end();
        match screenshot_directory(custom) {
            Ok(path) => {
                let full = path.display().to_string();
                let location = Button::new("screenshot-location")
                    .small()
                    .ghost()
                    .icon(IconName::Folder)
                    .disabled(busy)
                    .accessibility_label(format!("打开文件夹 {full}"))
                    .tooltip(format!("打开 {full}（截图按月归档）"))
                    .child(
                        hint(display_path(&path), cx)
                            .font_family(cx.theme().mono_font_family.clone())
                            .max_w(rems(20.))
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_ellipsis_middle(),
                    )
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.prepare_screenshot_path(path.clone(), window, cx, |_, path, _, cx| {
                            cx.open_with_system(&path);
                        });
                    }));
                actions = actions.child(div().min_w_0().max_w_full().child(location).context_menu(
                    move |menu, _, _| menu.item(ui::feedback::copy_text_item("复制路径", full.clone())),
                ));
            }
            Err(error) => actions = actions.child(hint(error, cx).text_color(cx.theme().danger)),
        }
        let actions = actions
            .when(custom.is_some(), |actions| {
                actions.child(
                    Button::new("reset-screenshot-path")
                        .small()
                        .ghost()
                        .icon(IconName::RotateCcw)
                        .tooltip("恢复默认目录")
                        .accessibility_label("恢复默认目录")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.screenshot_settings.path_task = None;
                            view.screenshot_settings.path_notice = None;
                            view.edit_settings(window, cx, |settings| {
                                settings.media.screenshot.directory = None
                            });
                        })),
                )
            })
            .child(
                Button::new("pick-screenshot-path")
                    .secondary()
                    .outline()
                    .small()
                    .label("更改…")
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, window, cx| view.pick_screenshot_path(window, cx))),
            );
        div()
            .id("screenshot-directory-row")
            .child(SettingRow::new("保存目录", actions).render(cx))
            .children(
                self.screenshot_settings
                    .path_notice
                    .as_ref()
                    .map(|notice| hint(notice.clone(), cx).px_4().pb_2().text_color(cx.theme().danger)),
            )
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
            .child(div().w(rems(3.)).text_sm().text_right().child(format!("{quality}%")))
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

    fn screenshot_template_row(&self, cx: &Context<Self>) -> gpui_kit::Stateful<Div> {
        let prefs = &self.settings.media.screenshot;
        let preview = |prefs: &ScreenshotPrefs| {
            let name = screenshot_preview(prefs);
            hint(name.clone(), cx)
                .id("screenshot-template-preview")
                .font_family(cx.theme().mono_font_family.clone())
                .max_w(rems(24.))
                .min_w_0()
                .whitespace_nowrap()
                .text_ellipsis_middle()
                .managed_tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(format!("示例  {name}")).build(window, cx)
                })
        };
        let Some(editor) = &self.screenshot_settings.editor else {
            let actions = action_flow().justify_end().child(preview(prefs)).child(
                Button::new("edit-screenshot-template")
                    .secondary()
                    .outline()
                    .small()
                    .label("编辑…")
                    .track_focus(&self.screenshot_settings.edit_button)
                    .on_click(
                        cx.listener(|view, _, window, cx| view.edit_screenshot_template(window, cx)),
                    ),
            );
            return SettingRow::new("文件命名", actions)
                .render(cx)
                .id("screenshot-template-row");
        };
        let draft = editor.draft(prefs, cx);
        let reset = draft.effective_template() != ScreenshotPrefs::DEFAULT_TEMPLATE;
        row_inset()
            .id("screenshot-template-row")
            .on_action(
                cx.listener(|view, _: &Escape, window, cx| view.close_screenshot_template(window, cx)),
            )
            .on_action(
                cx.listener(|view, _: &Dismiss, window, cx| view.close_screenshot_template(window, cx)),
            )
            .flex()
            .flex_col()
            .gap_2()
            .child(
                action_flow()
                    .child(div().flex_1().text_size(LABEL_SIZE).child("文件命名"))
                    .child(
                        Button::new("cancel-screenshot-template")
                            .small()
                            .ghost()
                            .label("取消")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.close_screenshot_template(window, cx)
                            })),
                    )
                    .child(
                        Button::new("save-screenshot-template")
                            .small()
                            .primary()
                            .label("完成")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.commit_screenshot_template(window, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .font_family(cx.theme().mono_font_family.clone())
                            .child(
                                inset_input(&editor.input, cx)
                                    .w_full()
                                    .accessibility_id("screenshot-template-input"),
                            ),
                    )
                    .child(self.screenshot_variable_menu(cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_h(rems(1.5))
                    .child(hint("示例", cx).flex_none())
                    .child(preview(&draft))
                    .when(reset, |row| {
                        let input = editor.input.clone();
                        row.child(
                            Button::new("reset-screenshot-template")
                                .small()
                                .ghost()
                                .ml_auto()
                                .flex_none()
                                .label("恢复默认")
                                .on_click(cx.listener(move |_, _, window, cx| {
                                    input.update(cx, |input, cx| {
                                        input.replace_all(ScreenshotPrefs::DEFAULT_TEMPLATE, window, cx);
                                        input.focus(window, cx);
                                    });
                                    cx.notify();
                                })),
                        )
                    }),
            )
    }

    fn screenshot_variable_menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let weak = cx.weak_entity();
        Button::new("screenshot-variables")
            .secondary()
            .outline()
            .small()
            .h(CONTROL_HEIGHT)
            .label("插入变量")
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                for (token, label, sample) in screenshot_variables() {
                    let weak = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::element(move |_, cx| {
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_4()
                                .child(label)
                                .child(
                                    hint(sample.clone(), cx)
                                        .font_family(cx.theme().mono_font_family.clone()),
                                )
                        })
                        .accessibility_label(label)
                        .on_click(move |_, window, cx| {
                            let _ = weak.update(cx, |view, cx| {
                                if let Some(editor) = &view.screenshot_settings.editor {
                                    editor.input.update(cx, |input, cx| {
                                        insert_variable(input, token, window, cx)
                                    });
                                    cx.notify();
                                }
                            });
                        }),
                    );
                }
                menu
            })
    }

    fn edit_screenshot_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| template_input(&self.settings.media.screenshot, window, cx));
        let subscription = cx.subscribe_in(&input, window, |view, _, event, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => view.commit_screenshot_template(window, cx),
            InputEvent::Focus | InputEvent::Blur => {}
        });
        let focus = input.read(cx).focus_handle(cx);
        self.screenshot_settings.editor = Some(TemplateEditor { input, _subscription: subscription });
        window.defer(cx, move |window, cx| window.focus(&focus, cx));
        cx.notify();
    }

    fn close_screenshot_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.screenshot_settings.editor = None;
        window.focus(&self.screenshot_settings.edit_button, cx);
        cx.notify();
    }

    fn commit_screenshot_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.screenshot_settings.editor else {
            return;
        };
        let draft = editor.draft(&self.settings.media.screenshot, cx);
        let template = draft.effective_template().to_owned();
        if template != self.settings.media.screenshot.template {
            self.edit_settings(window, cx, |settings| settings.media.screenshot.template = template);
            if self.settings_error.is_some() {
                return;
            }
        }
        self.close_screenshot_template(window, cx);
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
                            view.prepare_screenshot_path(path, window, cx, |view, path, window, cx| {
                                view.edit_settings(window, cx, |settings| {
                                    settings.media.screenshot.directory = Some(path)
                                });
                            });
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

    fn prepare_screenshot_path(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_ready: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.screenshot_settings.path_task = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if !path.is_absolute() {
                        return Err("请选择完整的截图保存目录路径。".into());
                    }
                    prepare_directory(&path).map_err(|error| format!("无法使用该目录。{error}"))
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.screenshot_settings.path_task = None;
                match result {
                    Ok(path) => {
                        view.screenshot_settings.path_notice = None;
                        on_ready(view, path, window, cx);
                    }
                    Err(error) => view.screenshot_settings.path_notice = Some(error),
                }
                cx.notify();
            });
        }));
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
}

fn insert_variable(
    input: &mut InputState,
    token: &'static str,
    window: &mut Window,
    cx: &mut Context<InputState>,
) {
    let range = input.selected_range();
    let text = input.value();
    if range.is_empty()
        && range.start == text.len()
        && !text.is_empty()
        && !text.ends_with(['_', '-', ' '])
    {
        input.replace(format!("_{token}"), window, cx);
    } else {
        input.replace(token, window, cx);
    }
    let focus = input.focus_handle(cx);
    window.defer(cx, move |window, cx| window.focus(&focus, cx));
}

fn template_input(
    prefs: &ScreenshotPrefs,
    window: &mut Window,
    cx: &mut Context<InputState>,
) -> InputState {
    let mut input = InputState::new(window, cx).placeholder(ScreenshotPrefs::DEFAULT_TEMPLATE);
    input.set_value(prefs.effective_template().to_owned(), window, cx);
    input
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, TestDispatcher};

    #[test]
    fn variables_append_by_default_and_respect_the_caret_and_selection() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let cx = app.add_empty_window();
        cx.update(|window, cx| {
            let input = cx.new(|cx| template_input(&ScreenshotPrefs::default(), window, cx));
            input.update(cx, |input, cx| {
                insert_variable(input, "{time}", window, cx);
                assert_eq!(input.value().as_ref(), "{title}_{pos}_{time}");
                input.set_selected_range(0..7, cx);
                insert_variable(input, "{author}", window, cx);
                assert_eq!(input.value().as_ref(), "{author}_{pos}_{time}");
                input.set_value("截图--封面", window, cx);
                let cursor = "截图-".len();
                input.set_selected_range(cursor..cursor, cx);
                insert_variable(input, "{id}", window, cx);
                assert_eq!(input.value().as_ref(), "截图-{id}-封面");
            });
        });
    }
}
