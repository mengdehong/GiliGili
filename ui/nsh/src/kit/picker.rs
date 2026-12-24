//! Adaptive modal lists and input dialogs for directory, filter and media choices.
use crate::*;
use crate::{
    kit::{
        controls::{icon_button, switch_row},
        focus::{focus_chrome, shows_focus},
        sheet::SheetPresentation,
    },
    policy::{DeviceKind, UiContext, UiFamily, reactive_context},
    tokens::{self, ControlScale, TypeScale},
};

#[derive(Clone)]
pub(crate) struct Choice {
    pub label: String,
    pub detail: String,
    pub selected: bool,
    checked: Option<bool>,
}

impl Choice {
    pub fn new(label: impl Into<String>, detail: impl Into<String>, selected: bool) -> Self {
        Self {
            label: label.into(),
            detail: detail.into(),
            selected,
            checked: None,
        }
    }

    pub fn toggle(label: impl Into<String>, checked: bool) -> Self {
        Self {
            checked: Some(checked),
            ..Self::new(label, "", false)
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Picker {
    ctx: Memo<UiContext>,
    keys: Signal<bool>,
    title: Signal<String>,
    entries: Signal<Vec<Choice>>,
    pub focus: Signal<usize>,
    list: ElementRef,
    reveal_task: Task,
}

impl Picker {
    /// Legacy constructor preserved for callers outside the Stage 3 Home slice.
    /// Creates an isolated reactive [`UiContext`] so touch focus rings never stick.
    pub fn new(tv: bool) -> Self {
        let keys = signal(tv);
        let device = if tv {
            DeviceKind::AndroidTv
        } else {
            DeviceKind::Handheld
        };
        Self::with_context(reactive_context(device, keys, None), keys)
    }

    /// Preferred constructor sharing the shell's reactive [`UiContext`] and input mode.
    pub fn for_shell(shell: Shell) -> Self {
        Self::with_context(shell.ui_ctx, shell.keys)
    }

    fn with_context(ctx: Memo<UiContext>, keys: Signal<bool>) -> Self {
        Self {
            ctx,
            keys,
            title: signal(String::new()),
            entries: signal_with(vec![], SignalEquals::Never),
            focus: signal(0),
            list: element_ref(),
            reveal_task: Task::new(),
        }
    }

    fn note_key(self) {
        self.keys.set(true);
    }

    fn note_touch(self) {
        if !self.ctx.get_untracked().is_tv() {
            self.keys.set(false);
        }
    }

    pub fn set(self, title: impl Into<String>, entries: Vec<Choice>, initial: Option<usize>) {
        let index = initial
            .or_else(|| entries.iter().position(|e| e.selected))
            .unwrap_or(0)
            .min(entries.len().saturating_sub(1));
        self.title.set(title.into());
        self.entries.set(entries);
        self.focus.set(index);
        // A touch can dispose the row that changed the choices. Schedule the
        // scroll in the picker scope, and skip superseded layout requests.
        self.reveal_task.start(async move {
            next_frame().await;
            self.reveal();
        });
    }

    fn reveal(self) {
        self.list.scroll_to_index(
            self.focus.get_untracked() as u32,
            Percentage(0.5),
            px(0.),
            false,
        );
    }

    pub fn key(self, key: &str, back: impl Fn(), choose: impl Fn(usize)) {
        self.note_key();
        let key = step_key(key, false);
        let current = self.focus.get_untracked();
        let n = self.entries.with(|items| items.len());
        match key {
            "back" | "left" => back(),
            "ok" | "right" if current < n => choose(current),
            "up" | "down" | "pageUp" | "pageDown" if n > 0 => {
                let next = match key {
                    "up" => current.saturating_sub(1),
                    "pageUp" => current.saturating_sub(5),
                    "pageDown" => (current + 5).min(n - 1),
                    _ => (current + 1).min(n - 1),
                };
                self.focus.set(next);
                self.reveal()
            }
            _ => {}
        }
    }

    pub fn view(
        self,
        back: impl Fn() + Copy + 'static,
        choose: impl Fn(usize) + Copy + 'static,
    ) -> View {
        let ctx = self.ctx;
        let count = move || self.entries.with(Vec::len);

        let header = view()
            .flex_row()
            .items_center()
            .gap(px(tokens::space::SM))
            .min_h(move || px(if ctx.get().is_tv() { 60. } else { 48. }))
            .px(px(tokens::space::MD))
            .border_b_1()
            .border_color(tokens::hairline())
            .child(icon_button(
                ctx,
                BACK,
                "返回",
                || false,
                || false,
                move || {
                    self.note_touch();
                    back();
                },
            ))
            .child(
                text(move || self.title.get())
                    .flex_1()
                    .min_w_0()
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).section))
                    .text_color(rgb(tokens::INK))
                    .font_weight(FontWeight::SEMIBOLD)
                    .number_of_lines(1),
            );

        let rows = list(count, move |at| {
            let focused = move || self.focus.get() == at.index();
            let row = move || list_item(self.entries, at);
            let selected = move || row().is_some_and(|item| item.selected);
            let press = move || {
                self.note_touch();
                choose(at.index());
            };
            let checked = move || row().and_then(|item| item.checked);
            when(
                move || checked().is_some(),
                move || {
                    switch_row(
                        ctx,
                        None,
                        move || row().map_or_else(String::new, |item| item.label),
                        None,
                        focused,
                        move || checked().unwrap_or_default(),
                        || true,
                        press,
                    )
                },
            )
            .otherwise(move || {
                let base = view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::MD))
                    .h(move || px(ctx.get().sheet_row_height()))
                    .px(px(tokens::space::MD))
                    .role(AccessibilityRole::Button)
                    .accessibility_state(move || selection(selected()))
                    .label(move || {
                        row().map_or_else(String::new, |item| {
                            format!("{} {}", item.label, item.detail)
                        })
                    })
                    .on_press(press)
                    .child(
                        text(move || row().map_or_else(String::new, |item| item.label))
                            .flex_1()
                            .min_w_0()
                            .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body))
                            .text_color(move || {
                                let is_focused = shows_focus(ctx.get(), focused());
                                rgb(if is_focused {
                                    tokens::INK
                                } else if selected() {
                                    tokens::ACCENT
                                } else {
                                    tokens::INK
                                })
                            })
                            .number_of_lines(1),
                    )
                    .child(
                        text(move || row().map_or_else(String::new, |item| item.detail))
                            .flex_shrink(1.)
                            .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                            .text_color(rgb(tokens::MUTED))
                            .number_of_lines(1),
                    )
                    .child(when(selected, move || {
                        dynamic(move || {
                            let size = ControlScale::for_distance(ctx.get().distance).icon * 0.85;
                            icon(DONE, size, || rgb(tokens::ACCENT))
                        })
                    }));
                focus_chrome(base, ctx, focused, selected, tokens::radius::MD)
            })
        })
        .element_ref(&self.list)
        .flex_1()
        .content_padding_x(px(tokens::space::SM))
        .content_padding_y(px(tokens::space::SM))
        .estimated_item_size(move || px(ctx.get().sheet_row_height()))
        .on_scroll_drag_start(move |_: &Point<Points>| self.note_touch());

        choice_panel(ctx, "choices", count, header, rows, move || {
            self.note_touch();
            back();
        })
    }
}

pub(crate) fn choice_panel(
    ctx: Memo<UiContext>,
    id: &'static str,
    count: impl Fn() -> usize + Copy + 'static,
    header: View,
    rows: impl IntoElement + 'static,
    dismiss: impl Fn() + Copy + 'static,
) -> View {
    if ctx.get_untracked().family() == UiFamily::LargeScreen {
        let panel = view()
            .test_id("choice-panel")
            .w(move || {
                px((ctx.get().safe_width() - 24.)
                    .clamp(160., if ctx.get().is_tv() { 504. } else { 420. }))
            })
            .h(move || {
                let policy = ctx.get();
                let h = policy.sheet_row_height() * count().clamp(1, 9) as f32
                    + if policy.is_tv() { 82. } else { 72. };
                let pad = policy.overscan_padding();
                px(h.min((policy.viewport.height.0 - pad.top - pad.bottom - 24.).max(96.)))
            })
            .bg(rgb(tokens::POPOVER))
            .rounded(px(tokens::radius::SM))
            .border_1()
            .border_color(tokens::hairline_strong())
            .overflow_hidden()
            .child(header)
            .child(view().flex_1().min_h_0().child(rows));
        return view()
            .test_id(id)
            .absolute()
            .inset_0()
            .bg(rgb(tokens::player::SCRIM).opacity(0.52))
            .pt(move || px(ctx.get().overscan_padding().top))
            .pb(move || px(ctx.get().overscan_padding().bottom))
            .pl(move || px(ctx.get().overscan_padding().left))
            .pr(move || px(ctx.get().overscan_padding().right))
            .items_center()
            .justify_center()
            .child(view().absolute().inset_0().on_press(dismiss))
            .child(panel);
    }
    let panel = view()
        .flex_col()
        .bg(move || match SheetPresentation::from_context(ctx.get()) {
            SheetPresentation::BottomSheet => {
                rgb(tokens::POPOVER).opacity(tokens::player::SHEET_OPAQUE_ALPHA)
            }
            SheetPresentation::RightDrawer => rgb(tokens::CHROME),
        })
        .overflow_hidden()
        .border_l(move || {
            px(match SheetPresentation::from_context(ctx.get()) {
                SheetPresentation::RightDrawer => 1.,
                SheetPresentation::BottomSheet => 0.,
            })
        })
        .border_l_color(tokens::hairline())
        .border_t(move || {
            px(match SheetPresentation::from_context(ctx.get()) {
                SheetPresentation::BottomSheet => 1.,
                SheetPresentation::RightDrawer => 0.,
            })
        })
        .border_t_color(tokens::hairline())
        .w(move || {
            let policy = ctx.get();
            match SheetPresentation::from_context(policy) {
                SheetPresentation::BottomSheet => px(policy.viewport.width.0),
                SheetPresentation::RightDrawer => {
                    let pad = policy.overscan_padding();
                    let max_w = (policy.viewport.width.0 - pad.left).max(260.);
                    px((policy.sheet_drawer_width() + pad.right).min(max_w))
                }
            }
        })
        .h(move || {
            let policy = ctx.get();
            match SheetPresentation::from_context(policy) {
                SheetPresentation::BottomSheet => {
                    let row_h = policy.sheet_row_height();
                    let max_h =
                        (policy.viewport.height.0 * policy.sheet_max_height_ratio()).max(200.);
                    let wanted =
                        row_h * count().clamp(1, 8) as f32 + 84. + policy.overscan_padding().bottom;
                    px(wanted.min(max_h))
                }
                SheetPresentation::RightDrawer => px(policy.viewport.height.0),
            }
        })
        .rounded_t(move || {
            px(match SheetPresentation::from_context(ctx.get()) {
                SheetPresentation::BottomSheet => tokens::radius::SHEET,
                SheetPresentation::RightDrawer => 0.,
            })
        })
        .rounded_l(move || {
            px(match SheetPresentation::from_context(ctx.get()) {
                SheetPresentation::BottomSheet => 0.,
                SheetPresentation::RightDrawer => tokens::radius::XL,
            })
        })
        .pt(move || {
            let policy = ctx.get();
            match SheetPresentation::from_context(policy) {
                SheetPresentation::BottomSheet => px(tokens::space::SM),
                SheetPresentation::RightDrawer => px(policy.overscan_padding().top),
            }
        })
        .pb(move || px(ctx.get().overscan_padding().bottom))
        .pr(move || {
            let policy = ctx.get();
            match SheetPresentation::from_context(policy) {
                SheetPresentation::BottomSheet => px(policy.safe_area.right),
                SheetPresentation::RightDrawer => px(policy.overscan_padding().right),
            }
        })
        .pl(move || {
            let policy = ctx.get();
            match SheetPresentation::from_context(policy) {
                SheetPresentation::BottomSheet => px(policy.safe_area.left),
                SheetPresentation::RightDrawer => px(0.),
            }
        })
        .child(when(
            move || SheetPresentation::from_context(ctx.get()) == SheetPresentation::BottomSheet,
            || {
                view()
                    .w_full()
                    .items_center()
                    .pb(px(tokens::space::SM))
                    .child(
                        view()
                            .w(px(36.))
                            .h(px(4.))
                            .rounded_full()
                            .bg(rgb(0xffffff).opacity(0.20)),
                    )
            },
        ))
        .child(header)
        .child(view().flex_1().min_h_0().child(rows));

    view()
        .test_id(id)
        .absolute()
        .inset_0()
        .bg(rgb(tokens::player::SCRIM).opacity(tokens::player::BACKDROP_ALPHA))
        .justify_end()
        .items_end()
        .child(view().absolute().inset_0().on_press(dismiss))
        .child(panel)
}

#[derive(Clone, Copy)]
pub(crate) enum Prompt {
    Search(&'static str),
    Save(&'static str, u32, ElementRef),
    Episode(ElementRef),
    Seek(ElementRef),
    Duration(ElementRef),
}

pub(crate) fn filter_dialog(
    shell: Shell,
    query: Signal<String>,
    id: &'static str,
    prompt: Prompt,
    hint: impl IntoReactive<SharedString>,
    cancel: impl Fn() + Copy + 'static,
    submit: impl Fn(&str) + Copy + 'static,
) -> View {
    let (placeholder, limit, confirm, glyph, key, field) = match prompt {
        Prompt::Search(title) => (
            title,
            80,
            "筛选",
            SEARCH,
            ReturnKeyType::Search,
            element_ref(),
        ),
        Prompt::Episode(field) => (
            "编号或标题",
            80,
            "查找",
            SEARCH,
            ReturnKeyType::Search,
            field,
        ),
        Prompt::Seek(field) => ("如 01:23.5", 24, "跳转", DONE, ReturnKeyType::Done, field),
        Prompt::Duration(field) => (
            "分钟或 00:20:00",
            12,
            "保存",
            DONE,
            ReturnKeyType::Done,
            field,
        ),
        Prompt::Save(title, max, field) => (title, max, "保存", DONE, ReturnKeyType::Done, field),
    };
    let ctx = shell.ui_ctx;
    let time = matches!(prompt, Prompt::Duration(_) | Prompt::Seek(_));
    let hint = hint.into_reactive();
    // A full-screen keyboard hides the dialog and its validation message.
    // Its title comes from the native text field placeholder.
    let field_hint = hint.clone();
    let placeholder = move || {
        if shell.fullscreen_input && !matches!(prompt, Prompt::Search(_)) {
            field_hint.get().to_string()
        } else {
            placeholder.to_owned()
        }
    };
    let hint = hint.map(move |text| {
        if shell.fullscreen_input && !matches!(prompt, Prompt::Search(_)) {
            format!("{text}  ·  按确认键编辑").into()
        } else {
            text
        }
    });
    let auto_focus = shell
        .policy_untracked()
        .search_auto_focus(shell.fullscreen_input);
    view()
        .absolute()
        .inset_0()
        .pt(move || px(ctx.get().overscan_padding().top + tokens::space::MD))
        .pl(move || px(ctx.get().overscan_padding().left + tokens::space::SM))
        .pr(move || px(ctx.get().overscan_padding().right + tokens::space::SM))
        .items_center()
        .bg(rgb(tokens::player::SCRIM).opacity(0.70))
        .child(view().absolute().inset_0().on_press(cancel))
        .child(
            view()
                .w_full()
                .max_w(px(620.))
                .bg(rgb(tokens::POPOVER).opacity(tokens::player::SHEET_OPAQUE_ALPHA))
                .border_1()
                .border_color(tokens::hairline())
                .p(px(tokens::space::SM))
                .gap(px(tokens::space::SM))
                .rounded(px(tokens::radius::XL))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(tokens::space::SM))
                        .child(icon_button(ctx, BACK, "取消", || false, || false, cancel))
                        .child(
                            nsh_core::element::input()
                                .element_ref(&field)
                                .test_id(id)
                                .auto_focus(auto_focus)
                                .select_text_on_focus(true)
                                // Android's decimal keyboard excludes the colon.
                                .auto_correct(!time)
                                .auto_capitalize(if time {
                                    nsh_core::AutoCapitalize::None
                                } else {
                                    nsh_core::AutoCapitalize::Sentences
                                })
                                .max_length(limit)
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).body)
                                })
                                .text_color(rgb(tokens::INK))
                                .placeholder(placeholder)
                                .placeholder_color(Hsla::from(rgb(tokens::MUTED)))
                                .value(move || query.get())
                                .return_key_type(key)
                                // Return to the dialog for validation when a
                                // full-screen keyboard would hide the message.
                                .submit_behavior(
                                    if shell.fullscreen_input
                                        || matches!(prompt, Prompt::Search(_) | Prompt::Episode(_))
                                    {
                                        nsh_core::SubmitBehavior::BlurAndSubmit
                                    } else {
                                        nsh_core::SubmitBehavior::Submit
                                    },
                                )
                                .on_change(move |s: &str| query.set(s.to_owned()))
                                .on_submit(submit)
                                .h(
                                    move || {
                                        px(ControlScale::for_distance(ctx.get().distance).button)
                                    },
                                )
                                .px(px(tokens::space::MD))
                                .rounded(px(tokens::radius::MD))
                                .flex_1()
                                .bg(rgb(tokens::CHROME)),
                        )
                        .child(icon_button(
                            ctx,
                            glyph,
                            confirm,
                            || false,
                            || true,
                            move || submit(&query.get_untracked()),
                        )),
                )
                .child(
                    text(hint)
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                        .text_color(rgb(tokens::MUTED))
                        .number_of_lines(2)
                        .px(px(tokens::space::XS)),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use serde_json::json;

    #[component]
    fn Directory() -> impl IntoElement {
        let picker = Picker::new(true);
        let chosen = signal(0);
        let root = move || {
            picker.set(
                "目录",
                vec![
                    Choice::new("排序", format!("排序 {}", chosen.get_untracked()), false),
                    Choice::new("完成", "", true),
                ],
                Some(0),
            )
        };
        root();
        let in_child = signal(false);
        let back = move || {
            in_child.set(false);
            root();
        };
        let choose = move |i| {
            if in_child.get_untracked() {
                chosen.set(i);
                back();
            } else {
                let rows = (0..32)
                    .map(|n| Choice::new(format!("候选 {n}"), "", n == chosen.get_untracked()))
                    .collect();
                in_child.set(true);
                picker.set("更换顺序", rows, None);
            }
        };
        on_host_event("lab.key", move |v| {
            picker.key(v.as_str().unwrap(), back, choose)
        });
        catch_error(
            move || picker.view(back, choose),
            |_, _| text("菜单未能更新"),
        )
    }

    #[test]
    fn replaces_options_while_scrolled_and_restores_the_chosen_row() -> Result<(), String> {
        let root = windowed_root::<Directory>().capabilities_json(r#"{"host":["lab.key"]}"#);
        let mut config = EngineConfig::new(root);
        config.environment.os = Os::Android;
        config.viewport = Size {
            width: px(960.),
            height: px(540.),
        };
        let mut ui = Headless::start(config).unwrap();
        ui.first_render()?;
        assert!(ui.shows("排序 0"));
        for key in ["ok", "back", "ok", "pageDown", "pageDown"] {
            ui.send_host_event("lab.key", json!(key))?;
        }
        ui.set_viewport(Size {
            width: px(380.),
            height: px(672.),
        })?;
        ui.wait_for("text:候选 10")?;
        ui.send_host_event("lab.key", json!("ok"))?;
        assert!(ui.shows("排序 10"));
        assert!(!ui.shows("候选 10"));
        ui.send_host_event("lab.key", json!("ok"))?;
        ui.wait_for("text:候选 10")?;
        ui.send_host_event("lab.key", json!("up"))?;
        ui.send_host_event("lab.key", json!("ok"))?;
        assert!(ui.shows("排序 9"));
        Ok(())
    }
}
