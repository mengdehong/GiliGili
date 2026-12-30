use super::*;
use crate::kit::search::search_field;

#[derive(Clone, Copy)]
pub(super) struct Filter {
    placeholder: &'static str,
    query: Signal<String>,
    input: ElementRef,
    pub(super) editing: Signal<bool>,
    matches: Memo<Option<Vec<usize>>>,
}

impl Picker {
    pub(crate) fn searchable(mut self, placeholder: &'static str) -> Self {
        if !self.input.ui_ctx.get_untracked().is_tablet() {
            return self;
        }
        let entries = self.entries;
        let query = signal(String::new());
        let matches = computed(move || {
            let needle = query.with(|q| q.trim().to_lowercase());
            if needle.is_empty() {
                return None;
            }
            Some(entries.with(|rows| {
                rows.iter()
                    .enumerate()
                    .filter(|(_, row)| row.label.to_lowercase().contains(&needle))
                    .map(|(i, _)| i)
                    .collect()
            }))
        });
        self.search = Some(stored(Filter {
            placeholder,
            query,
            input: element_ref(),
            editing: signal(false),
            matches,
        }));
        self
    }

    pub(super) fn filter(self) -> Option<Filter> {
        let filter = self.search?;
        (self.entries.with(Vec::len) > 1).then(|| filter.get())
    }

    pub(super) fn count(self) -> usize {
        self.filter()
            .and_then(|f| f.matches.with(|items| items.as_ref().map(Vec::len)))
            .unwrap_or_else(|| self.entries.with(Vec::len))
    }

    pub(super) fn source(self, slot: usize) -> Option<usize> {
        self.filter().map_or(Some(slot), |f| {
            f.matches.with(|items| match items {
                Some(rows) => rows.get(slot).copied(),
                None => Some(slot),
            })
        })
    }

    pub(crate) fn choice(self, index: usize) -> Option<Choice> {
        self.entries.with(|items| items.get(index).cloned())
    }

    pub(super) fn pick(self, slot: usize, choose: impl FnOnce(usize)) {
        if let Some(source) = self.source(slot) {
            if let Some(filter) = self.filter() {
                filter.blur();
                self.focus.set(slot);
            }
            choose(source);
        }
    }
}

impl Filter {
    pub(super) fn blur(self) {
        if self.editing.get_untracked() {
            self.editing.set(false);
            self.input.blur();
            dismiss_keyboard();
        }
    }

    pub(super) fn reset(self) {
        self.blur();
        self.query.set(String::new());
    }

    pub(super) fn handle(self, picker: Picker, key: &str) -> bool {
        let editing = self.editing.get_untracked();
        match key {
            "back" if editing => self.blur(),
            "back" if !self.query.with_untracked(String::is_empty) => {
                let source = picker
                    .source(picker.focus.get_untracked())
                    .unwrap_or_default();
                self.reset();
                picker.focus.set(source);
                picker.reveal();
            }
            "ok" | "down" | "tab" if editing => self.blur(),
            "search" => self.input.focus(),
            "up" | "shiftTab" if picker.focus.get_untracked() == 0 => self.input.focus(),
            _ => return editing,
        }
        true
    }

    pub(super) fn field(self, picker: Picker) -> View {
        let ctx = picker.input.ui_ctx;
        let input = search_field(ctx, self.placeholder, 128, move || self.editing.get())
            .element_ref(&self.input)
            .test_id("choices-search")
            .value(self.query)
            .on_focus(move || self.editing.set(true))
            .on_blur(move || self.editing.set(false))
            .on_change(move |value: &str| {
                self.query.set(value.to_owned());
                picker.focus.set(0);
                picker.list.scroll_to_offset(px(0.), false);
            })
            .on_submit(move |_: &str| self.blur());
        view()
            .px(px(tokens::space::MD))
            .py(px(tokens::space::SM))
            .gap(px(tokens::space::XS))
            .child(view().flex_row().child(input))
            .child(when(
                move || picker.count() == 0,
                move || {
                    text("没有匹配的选项")
                        .text_color(tokens::MUTED)
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                },
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::{DeviceKind, reactive_context};
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use serde_json::json;

    #[component]
    fn Rules() -> impl IntoElement {
        let keys = signal(true);
        let picker = Picker::for_shell(InputContext {
            ui_ctx: reactive_context(DeviceKind::Handheld, keys, Some(800.)),
            keys,
            fullscreen_input: false,
        })
        .searchable("搜索规则");
        let rows = (0..45)
            .map(|i| {
                let name = if i == 13 || i == 37 { "Test" } else { "其他" };
                Choice::new(format!("{name} {i}"), "", false)
            })
            .collect();
        picker.set("规则", rows, Some(43));
        let status = signal(String::new());
        let back = move || status.set("关闭".into());
        let choose = move |index| status.set(format!("选择 {index}"));
        crate::host::on_event(crate::host::KEY, move |v| {
            picker.key(v.as_str().unwrap(), back, choose)
        });
        view()
            .flex_1()
            .child(text(move || status.get()))
            .child(picker.view(back, choose))
    }

    #[test]
    fn filtered_choices_preserve_source_identity_on_touch_keyboard_and_clear() -> Result<(), String>
    {
        let root = windowed_root::<Rules>().capabilities_json(r#"{"host":["giligili.key"]}"#);
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(960.),
            height: px(540.),
        };
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        let input = "id:choices-search";
        ui.wait_for("text:其他 43")?;
        ui.type_text(input, "test")?;
        ui.wait_for("text:Test 13")?;
        ui.press("text:Test 37")?;
        ui.wait_for("text:选择 37")?;
        ui.clear(input)?;
        ui.type_text(input, "无匹配")?;
        ui.wait_for("text:没有匹配的选项")?;
        ui.submit(input)?;
        ui.send_host_event("giligili.key", json!("ok"))?;
        assert!(ui.shows("选择 37"));
        ui.clear(input)?;
        ui.type_text(input, "TEST")?;
        ui.submit(input)?;
        ui.send_host_event("giligili.key", json!("ok"))?;
        ui.wait_for("text:选择 13")?;
        ui.send_host_event("giligili.key", json!("back"))?;
        ui.wait_for("text:其他 14")?;
        ui.send_host_event("giligili.key", json!("down"))?;
        ui.send_host_event("giligili.key", json!("ok"))?;
        ui.wait_for("text:选择 14")?;
        ui.send_host_event("giligili.key", json!("back"))?;
        ui.wait_for("text:关闭")?;
        Ok(())
    }
}
