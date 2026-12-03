use gpui_kit::{
    Context, FocusHandle, FontWeight, Subscription, Window,
    component::{
        Disableable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    rgb,
};

use crate::{
    CurrentSettings, MainView,
    shortcuts::{PLAYER, RESERVED, Shortcut, application_shortcuts, canonical_key, display_key},
    ui::Palette,
};

#[derive(Default)]
pub(crate) struct ShortcutEditor {
    expanded: bool,
    capture: Option<Capture>,
}

struct Capture {
    action: Shortcut,
    focus: FocusHandle,
    return_focus: FocusHandle,
    error: Option<String>,
    _keyboard: Subscription,
    _blur: Subscription,
}

impl MainView {
    pub(super) fn shortcut_settings(
        &self,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let editor = &self.shortcut_editor;
        let bindings = &self.settings.shortcuts;
        let os = cx.platform_info().os;
        let binding = |(action, label, defaults)| {
            let keys = bindings
                .keys(action, defaults)
                .map(|key| display_key(key, os));
            self.shortcut_row(
                action,
                label,
                keys.collect::<Vec<_>>().join(" / "),
                palette,
                cx,
            )
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("toggle-shortcuts")
                            .secondary()
                            .outline()
                            .label(if editor.expanded {
                                "收起快捷键"
                            } else {
                                "查看和修改快捷键"
                            })
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.shortcut_editor.expanded = !view.shortcut_editor.expanded;
                                view.shortcut_editor.capture = None;
                                cx.notify();
                            })),
                    )
                    .when(editor.expanded, |row| {
                        row.child(
                            Button::new("reset-shortcuts")
                                .secondary()
                                .outline()
                                .label("恢复默认设置")
                                .disabled(bindings.is_default())
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.shortcut_editor.capture = None;
                                    view.edit_settings(window, cx, |settings| {
                                        settings.shortcuts = Default::default();
                                    });
                                })),
                        )
                    }),
            )
            .when(editor.expanded, |panel| {
                panel
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("播放器"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(palette.muted))
                            .child("播放器获得焦点时可用。可用 Tab 或 Shift+Tab 切换焦点。"),
                    )
                    .children(PLAYER.iter().copied().map(binding))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("应用"))
                    .children(application_shortcuts().map(binding))
                    .children(
                        RESERVED.iter().map(|&(label, key)| {
                            shortcut_row(label, display_key(key, os), palette)
                        }),
                    )
            })
    }

    fn shortcut_row(
        &self,
        action: Shortcut,
        label: &'static str,
        keys: String,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let capture = self
            .shortcut_editor
            .capture
            .as_ref()
            .filter(|capture| capture.action == action);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                shortcut_row(label, keys, palette).child(
                    Button::new(("rebind-shortcut", action as usize))
                        .ghost()
                        .label("重新绑定")
                        .accessibility_label(format!("重新绑定{label}"))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.start_shortcut_capture(action, window, cx);
                        })),
                ),
            )
            .when_some(capture, |row, capture| {
                row.child(
                    div()
                        .id(("shortcut-capture", action as usize))
                        .track_focus(&capture.focus)
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(palette.accent))
                        .p_2()
                        .child("按下新组合键，按 Esc 取消。"),
                )
                .children(capture.error.as_ref().map(|error| {
                    div()
                        .text_sm()
                        .text_color(rgb(palette.muted))
                        .child(error.clone())
                }))
            })
    }

    fn start_shortcut_capture(
        &mut self,
        action: Shortcut,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let return_focus = self
            .shortcut_editor
            .capture
            .as_ref()
            .map(|capture| capture.return_focus.clone())
            .or_else(|| window.focused(cx))
            .unwrap_or_else(|| self.focus.clone());
        let focus = cx.focus_handle();
        let handle = window.window_handle();
        let weak = cx.weak_entity();
        let focused = focus.clone();
        let keyboard = cx.intercept_keystrokes(move |event, window, cx| {
            if handle != window.window_handle() || !focused.is_focused(window) {
                return;
            }
            let Some(key) = canonical_key(&event.keystroke) else {
                return;
            };
            if matches!(key.as_str(), "tab" | "shift-tab") {
                return;
            }
            let _ = weak.update(cx, |view, cx| {
                view.capture_shortcut(key, window, cx);
            });
            cx.stop_propagation();
        });
        let blurred = focus.clone();
        let blur = cx.on_blur(&focus, window, move |view, _, cx| {
            if view
                .shortcut_editor
                .capture
                .as_ref()
                .is_some_and(|capture| capture.focus == blurred)
            {
                view.shortcut_editor.capture = None;
                cx.notify();
            }
        });
        window.focus(&focus, cx);
        self.shortcut_editor.capture = Some(Capture {
            action,
            focus,
            return_focus,
            error: None,
            _keyboard: keyboard,
            _blur: blur,
        });
        cx.notify();
    }

    fn capture_shortcut(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(capture) = self.shortcut_editor.capture.as_mut() else {
            return;
        };
        if key != crate::shortcuts::DISMISS {
            let action = capture.action;
            if let Some(owner) = cx
                .global::<CurrentSettings>()
                .0
                .shortcuts
                .conflict(action, &key)
            {
                let key = display_key(&key, cx.platform_info().os);
                capture.error = Some(format!("{key} 已用于「{owner}」。"));
                cx.notify();
                return;
            }
            self.edit_settings(window, cx, |settings| {
                settings.shortcuts.assign(action, key)
            });
            if let Some(error) = &self.settings_error {
                if let Some(capture) = self.shortcut_editor.capture.as_mut() {
                    capture.error = Some(error.clone());
                }
                cx.notify();
                return;
            }
        }
        if let Some(capture) = self.shortcut_editor.capture.take() {
            window.focus(&capture.return_focus, cx);
        }
        cx.notify();
    }
}

fn shortcut_row(label: &'static str, keys: String, palette: Palette) -> gpui_kit::Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .child(div().flex_1().child(label))
        .child(div().text_sm().text_color(rgb(palette.muted)).child(keys))
}
