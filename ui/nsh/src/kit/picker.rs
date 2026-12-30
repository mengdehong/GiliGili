//! Adaptive modal lists and input dialogs for directory, filter and media choices.
use crate::{
    Task, list_item,
    style::{BACK, CHEVRON_RIGHT, DONE, SEARCH},
};
use crate::{
    kit::{
        InputContext,
        controls::{icon_button, switch_row},
        sheet::{ListSheetMetrics, option_row, sheet_key},
    },
    policy::{UiContext, UiFamily},
    tokens::{self, ControlScale, TypeScale},
};
use nsh_core::prelude::*;
use std::rc::Rc;
use ui_nsh_widgets::sheet::{
    dialog_surface, modal_backdrop, modal_scrim, sheet_backdrop, sheet_surface,
};

mod filter;

#[derive(Clone)]
pub(crate) struct Choice {
    pub label: String,
    pub detail: String,
    pub selected: bool,
    pub submenu: bool,
    pub enabled: bool,
    icon: Option<&'static str>,
    checked: Option<bool>,
}

impl Choice {
    pub fn new(label: impl Into<String>, detail: impl Into<String>, selected: bool) -> Self {
        Self {
            label: label.into(),
            detail: detail.into(),
            selected,
            submenu: false,
            enabled: true,
            icon: None,
            checked: None,
        }
    }

    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn submenu(mut self, submenu: bool) -> Self {
        self.submenu = submenu;
        self
    }

    pub fn disabled(label: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            enabled: false,
            ..Self::new(label, detail, false)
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
    input: InputContext,
    title: Signal<String>,
    entries: Signal<Vec<Choice>>,
    search: Option<Stored<filter::Filter>>,
    pub focus: Signal<usize>,
    list: ElementRef,
    reveal_task: Task,
}

impl Picker {
    pub fn for_shell(input: impl Into<InputContext>) -> Self {
        Self {
            input: input.into(),
            title: signal(String::new()),
            entries: signal_with(vec![], SignalEquals::Never),
            search: None,
            focus: signal(0),
            list: element_ref(),
            reveal_task: Task::new(),
        }
    }

    pub fn set(self, title: impl Into<String>, entries: Vec<Choice>, initial: Option<usize>) {
        if let Some(filter) = self.search {
            filter.get().reset();
        }
        let index = initial
            .or_else(|| entries.iter().position(|e| e.selected))
            .unwrap_or(0)
            .min(entries.len().saturating_sub(1));
        let empty = entries.is_empty();
        self.title.set(title.into());
        self.entries.set(entries);
        self.focus.set(index);
        if empty {
            self.reveal_task.cancel();
            return;
        }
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
        self.input.note_key_event(key);
        let current = self.focus.get_untracked();
        if let Some(filter) = self.filter()
            && filter.handle(self, key)
        {
            return;
        }
        sheet_key(key, self.focus, self.count(), back, |slot| {
            self.pick(slot, choose)
        });
        if self.focus.get_untracked() != current {
            self.reveal();
        }
    }

    pub fn view(
        self,
        back: impl Fn() + Copy + 'static,
        choose: impl Fn(usize) + Copy + 'static,
    ) -> View {
        self.view_inner(Rc::new(back), Rc::new(choose))
    }

    fn view_inner(self, back: Rc<dyn Fn()>, choose: Rc<dyn Fn(usize)>) -> View {
        let ctx = self.input.ui_ctx;
        let close = back.clone();
        let count = move || self.count();

        let header = choice_header(
            ctx,
            move || self.title.get(),
            move || {
                self.input.note_touch();
                close();
            },
        );
        let header = if self.search.is_some() {
            view().child(header).child(dynamic(move || {
                self.filter().map(|filter| filter.field(self))
            }))
        } else {
            header
        };
        let rows = list(count, move |at| {
            let focused = move || {
                self.focus.get() == at.index() && self.filter().is_none_or(|f| !f.editing.get())
            };
            let row = move || {
                if self.search.is_none() {
                    return list_item(self.entries, at);
                }
                self.choice(self.source(at.index())?)
            };
            let selected = move || row().is_some_and(|item| item.selected);
            let choose = choose.clone();
            let press = move || {
                self.input.note_touch();
                self.pick(at.index(), |index| choose(index));
            };
            let toggle = press.clone();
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
                        toggle.clone(),
                    )
                },
            )
            .otherwise(move || {
                let layout = computed(move || {
                    row()
                        .map(|item| (item.icon, item.submenu))
                        .unwrap_or_default()
                });
                let enabled = move || row().is_none_or(|item| item.enabled);
                let press = press.clone();
                dynamic(move || {
                    let (icon, has_submenu) = layout.get();
                    option_row(
                        ctx,
                        icon,
                        move || row().map_or_else(String::new, |item| item.label),
                        move || row().map_or_else(String::new, |item| item.detail),
                        focused,
                        selected,
                        has_submenu,
                        enabled,
                        press.clone(),
                    )
                    .h(move || px(ctx.get().sheet_row_height()))
                })
            })
        })
        .element_ref(&self.list)
        .flex_1()
        .content_padding_x(px(tokens::space::SM))
        .content_padding_y(px(tokens::space::SM))
        .estimated_item_size(move || px(ctx.get().sheet_row_height()))
        .on_scroll_drag_start(move |_: &Point<Points>| self.input.note_touch());

        let height = move || self.entries.with(Vec::len) + usize::from(self.filter().is_some());
        choice_panel(ctx, "choices", height, header, rows, move || {
            self.input.note_touch();
            if let Some(filter) = self.filter() {
                filter.blur();
            }
            back();
        })
    }
}

pub(crate) fn choice_header(
    ctx: Memo<UiContext>,
    title: impl IntoReactive<SharedString>,
    back: impl Fn() + 'static,
) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(tokens::space::SM))
        .min_h(move || px(if ctx.get().is_tv() { 60. } else { 48. }))
        .px(px(tokens::space::MD))
        .border_b(tokens::hairline_width)
        .border_b_color(tokens::hairline)
        .child(icon_button(ctx, BACK, "返回", || false, || false, back))
        .child(
            text(title)
                .flex_1()
                .min_w_0()
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).section))
                .text_color(tokens::INK)
                .font_weight(FontWeight::SEMIBOLD)
                .number_of_lines(1),
        )
}

pub(crate) fn choice_panel(
    ctx: Memo<UiContext>,
    id: &'static str,
    count: impl Fn() -> usize + Copy + 'static,
    header: View,
    rows: impl IntoElement + 'static,
    dismiss: impl Fn() + 'static,
) -> View {
    if ctx.get_untracked().family() == UiFamily::LargeScreen {
        let panel = view()
            .map(crate::kit::transition::dialog(ctx))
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
            .map(dialog_surface)
            .overflow_hidden()
            .child(header)
            .child(view().flex_1().min_h_0().child(rows));
        return modal_backdrop(modal_scrim, dismiss)
            .test_id(id)
            .pt(move || px(ctx.get().overscan_padding().top))
            .pb(move || px(ctx.get().overscan_padding().bottom))
            .pl(move || px(ctx.get().overscan_padding().left))
            .pr(move || px(ctx.get().overscan_padding().right))
            .items_center()
            .justify_center()
            .child(panel);
    }
    let layout = ListSheetMetrics {
        max_rows: 8,
        header: 48. + 2. * tokens::space::SM,
        min_height: 200.,
        extra_width: 0.,
        min_width: 260.,
    }
    .layout(ctx, count);
    super::back::sheet(ctx, layout, |surface| {
        let panel = sheet_surface(surface, layout, tokens::radius::XL)
            .child(header)
            .child(view().flex_1().min_h_0().child(rows));

        sheet_backdrop(id, layout, dismiss, panel)
    })
}

#[derive(Clone, Copy)]
pub(crate) enum Prompt {
    Search(&'static str),
    Save(&'static str, u32, ElementRef),
    Credential(&'static str, u32, ElementRef, bool),
    Episode(ElementRef),
    Seek(ElementRef),
    Danmaku(ElementRef),
    Duration(ElementRef),
}

pub(crate) fn filter_dialog(
    input: impl Into<InputContext>,
    query: Signal<String>,
    id: &'static str,
    prompt: Prompt,
    hint: impl IntoReactive<SharedString>,
    cancel: impl Fn() + Copy + 'static,
    submit: impl Fn(&str) + Copy + 'static,
) -> View {
    filter_dialog_inner(
        input.into(),
        query,
        id,
        prompt,
        hint.into_reactive(),
        Rc::new(cancel),
        Rc::new(submit),
    )
}

fn filter_dialog_inner(
    shell: InputContext,
    query: Signal<String>,
    id: &'static str,
    prompt: Prompt,
    hint: Reactive<SharedString>,
    cancel: Rc<dyn Fn()>,
    submit: Rc<dyn Fn(&str)>,
) -> View {
    let dismiss = cancel.clone();
    let on_submit = submit.clone();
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
        Prompt::Danmaku(field) => (
            "发一条弹幕",
            100,
            "预览",
            CHEVRON_RIGHT,
            ReturnKeyType::Done,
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
        Prompt::Save(title, max, field) | Prompt::Credential(title, max, field, _) => {
            (title, max, "保存", DONE, ReturnKeyType::Done, field)
        }
    };
    let ctx = shell.ui_ctx;
    let exact = matches!(
        prompt,
        Prompt::Duration(_) | Prompt::Seek(_) | Prompt::Credential(..)
    );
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
    let auto_focus = ctx
        .get_untracked()
        .search_auto_focus(shell.fullscreen_input);
    modal_backdrop(modal_scrim, move || dismiss())
        .pt(move || px(ctx.get().overscan_padding().top + tokens::space::MD))
        .pl(move || px(ctx.get().overscan_padding().left + tokens::space::SM))
        .pr(move || px(ctx.get().overscan_padding().right + tokens::space::SM))
        .items_center()
        .child(
            view()
                .map(crate::kit::transition::dialog(ctx))
                .w_full()
                .max_w(px(620.))
                .map(dialog_surface)
                .p(px(tokens::space::SM))
                .gap(px(tokens::space::SM))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(tokens::space::SM))
                        .child(icon_button(
                            ctx,
                            BACK,
                            "取消",
                            || false,
                            || false,
                            move || cancel(),
                        ))
                        .child(
                            ui_nsh_widgets::controls::field_surface(
                                nsh_core::element::input(),
                                ctx,
                                || false,
                            )
                            .element_ref(&field)
                            .test_id(id)
                            .auto_focus(auto_focus)
                            .select_text_on_focus(true)
                            // Android's decimal keyboard excludes the colon.
                            .masked(matches!(prompt, Prompt::Credential(_, _, _, true)))
                            .auto_correct(!exact)
                            .auto_capitalize(if exact {
                                nsh_core::AutoCapitalize::None
                            } else {
                                nsh_core::AutoCapitalize::Sentences
                            })
                            .max_length(limit)
                            .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body))
                            .text_color(tokens::INK)
                            .placeholder(placeholder)
                            .placeholder_color(Hsla::from(tokens::MUTED.rgba()))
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
                            .on_submit(move |text: &str| on_submit(text))
                            .h(move || px(ControlScale::for_distance(ctx.get().distance).button))
                            .flex_1(),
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
                        .text_color(tokens::MUTED)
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
        let keys = signal(true);
        let picker = Picker::for_shell(InputContext {
            ui_ctx: crate::policy::reactive_context(
                crate::policy::DeviceKind::AndroidTv,
                keys,
                None,
            ),
            keys,
            fullscreen_input: true,
        });
        let chosen = signal(0);
        let root = move || {
            picker.set(
                "目录",
                vec![
                    Choice::new("排序", format!("排序 {}", chosen.get_untracked()), false)
                        .submenu(true),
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
        crate::host::on_event(crate::host::KEY, move |v| {
            picker.key(v.as_str().unwrap(), back, choose)
        });
        catch_error(
            move || picker.view(back, choose),
            |_, _| text("菜单未能更新"),
        )
    }

    #[test]
    fn replaces_options_while_scrolled_and_restores_the_chosen_row() -> Result<(), String> {
        let root = windowed_root::<Directory>().capabilities_json(r#"{"host":["giligili.key"]}"#);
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
            ui.send_host_event("giligili.key", json!(key))?;
        }
        ui.set_viewport(Size {
            width: px(380.),
            height: px(672.),
        })?;
        ui.wait_for("text:候选 10")?;
        ui.send_host_event("giligili.key", json!("ok"))?;
        assert!(ui.shows("排序 10"));
        assert!(!ui.shows("候选 10"));
        ui.send_host_event("giligili.key", json!("ok"))?;
        ui.wait_for("text:候选 10")?;
        ui.send_host_event("giligili.key", json!("up"))?;
        ui.send_host_event("giligili.key", json!("ok"))?;
        assert!(ui.shows("排序 9"));
        Ok(())
    }
}
