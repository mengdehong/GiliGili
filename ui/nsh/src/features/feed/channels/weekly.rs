use crate::kit::back::on_back_press;
use app_core::feed::WeeklyIssue;
use nsh_core::prelude::*;
use ui_model::weekly::{issue_label, issue_matches, year_options};

use crate::{
    kit::{
        InputContext, ScrollableTabs, TabItem, pill_button,
        search::search_field,
        sheet::{Popover, option_row, sheet_key},
    },
    tokens::{self, TypeScale},
};

pub(super) const WIDTH: f32 = 390.;

pub(super) fn title(issue: &WeeklyIssue) -> String {
    let topic = if issue.subject.is_empty() {
        &issue.name
    } else {
        &issue.subject
    };
    format!("{}  {topic}", issue_label(issue.number))
}

#[derive(Clone, Copy)]
struct Filter {
    input: ElementRef,
    editing: Signal<bool>,
    query: Signal<String>,
    years: Stored<Vec<Option<i32>>>,
    year: Signal<usize>,
    year_focus: Signal<Option<usize>>,
    rows: Memo<Vec<usize>>,
    focus: Signal<usize>,
    selected: usize,
}

impl Filter {
    fn new(issues: Stored<Vec<WeeklyIssue>>, selected: usize) -> Self {
        let years = stored(issues.with(|v| year_options(v).collect::<Vec<_>>()));
        let query = signal(String::new());
        let year = signal(0);
        let rows = computed(move || {
            let active = years.with(|years| years[year.get()]);
            query.with(|q| {
                issues.with(|v| {
                    v.iter()
                        .enumerate()
                        .filter(|(_, issue)| issue_matches(issue, active, q.trim()))
                        .map(|(i, _)| i)
                        .collect::<Vec<_>>()
                })
            })
        });
        Self {
            input: element_ref(),
            editing: signal(false),
            query,
            years,
            year,
            year_focus: signal(None),
            rows,
            focus: signal(selected),
            selected,
        }
    }

    fn blur(self) {
        if self.editing.get_untracked() {
            self.editing.set(false);
            self.input.blur();
            dismiss_keyboard();
        }
    }

    fn filtered(self) -> bool {
        self.year.get() != 0 || !self.query.with(String::is_empty)
    }

    fn reset(self) {
        self.blur();
        self.year.set(0);
        self.query.set(String::new());
        self.year_focus.set(None);
        self.focus.set(self.selected);
    }

    fn choose_year(self, index: usize) {
        self.blur();
        self.year.set(if index == self.year.get_untracked() {
            0
        } else {
            index
        });
        self.focus.set(0);
    }

    fn back(self, close: impl Fn()) {
        if self.editing.get_untracked() {
            self.blur();
        } else if self.filtered() {
            self.reset();
        } else {
            close();
        }
    }

    fn key(self, key: &str, close: impl Fn(), choose: impl Fn(usize)) {
        if key == "back" {
            self.back(close);
        } else if self.editing.get_untracked() {
            if matches!(key, "ok" | "down" | "tab") {
                self.blur();
            }
        } else if key == "search" {
            self.input.focus();
        } else if let Some(i) = self.year_focus.get_untracked() {
            let last = self.years.with(|v| v.len()) - 1;
            match key {
                "left" => self.year_focus.set(Some(i.saturating_sub(1))),
                "right" => self.year_focus.set(Some((i + 1).min(last))),
                "ok" => self.choose_year(i),
                "up" | "shiftTab" => self.input.focus(),
                "down" | "tab" => self.year_focus.set(None),
                _ => {}
            }
        } else if matches!(key, "up" | "shiftTab") && self.focus.get_untracked() == 0 {
            self.year_focus.set(Some(self.year.get_untracked()));
        } else {
            sheet_key(key, self.focus, self.rows.with(Vec::len), close, choose);
        }
    }

    fn controls(self, input: InputContext) -> View {
        let ctx = input.ui_ctx;
        let field = search_field(ctx, "搜索主题、期数或年份", 128, move || {
            self.editing.get()
        })
        .element_ref(&self.input)
        .test_id("weekly-search")
        .value(self.query)
        .on_focus(move || {
            self.year_focus.set(None);
            self.editing.set(true);
        })
        .on_blur(move || self.editing.set(false))
        .on_change(move |value: &str| {
            self.query.set(value.to_owned());
            self.focus.set(0);
        })
        .on_submit(move |_: &str| self.blur());
        let tabs = ScrollableTabs::new()
            .leading(true)
            .keyboard_taps(KeyboardTaps::Handled);
        let tabs = tabs.view(
            ctx,
            move || {
                self.years.with(|years| {
                    years
                        .iter()
                        .map(|year| {
                            let label = year.map_or_else(|| "全部".to_string(), |y| y.to_string());
                            TabItem::new(label)
                                .with_test_id(format!("weekly-year-{}", year.unwrap_or_default()))
                        })
                        .collect()
                })
            },
            move || self.year.get(),
            move || self.year_focus.get(),
            move |i| {
                input.note_touch();
                self.year_focus.set(None);
                self.choose_year(i);
            },
        );
        view()
            .flex_none()
            .px(px(tokens::space::SM))
            .pt(px(tokens::space::SM))
            .child(view().flex_row().items_center().child(field).child(when(
                move || self.filtered(),
                move || {
                    pill_button(
                        ctx,
                        None,
                        "重置",
                        || false,
                        || false,
                        move || {
                            input.note_touch();
                            self.reset();
                        },
                    )
                    .test_id("weekly-reset")
                },
            )))
            .child(
                view()
                    .flex_row()
                    .h(move || px(ctx.get().top_bar_height()))
                    .child(tabs),
            )
    }
}

pub(super) fn options(
    input: InputContext,
    anchor: ElementRef,
    issues: Vec<WeeklyIssue>,
    selected: usize,
    close: impl Fn() + Copy + 'static,
    select: impl Fn(u32) + Copy + 'static,
) -> View {
    let ctx = input.ui_ctx;
    let count = issues.len();
    let issues = stored(issues);
    let filter = Filter::new(issues, selected);
    let dismiss = move || {
        filter.blur();
        close();
    };
    let source = move |slot: usize| filter.rows.with(|rows| rows.get(slot).copied());
    let number = move |slot| source(slot).map(|i| issues.with(|v| v[i].number));
    let choose = move |slot| {
        if let Some(n) = number(slot) {
            dismiss();
            select(n);
        }
    };
    on_back_press(move || {
        filter.back(close);
        true
    });
    input.on_key(move |key| {
        input.note_key_event(key);
        filter.key(key, close, choose);
    });
    let list_ref = element_ref();
    effect(move || {
        let focus = filter.focus.get();
        if source(focus).is_some() {
            list_ref.scroll_to_index(focus as u32, Percentage(0.4), px(0.), false);
        }
    });
    let rows = list(
        move || filter.rows.with(Vec::len),
        move |at| {
            option_row(
                ctx,
                None,
                move || {
                    source(at.index())
                        .map(|i| issues.with(|v| title(&v[i])))
                        .unwrap_or_default()
                },
                "",
                move || {
                    !filter.editing.get()
                        && filter.year_focus.get().is_none()
                        && filter.focus.get() == at.index()
                },
                move || source(at.index()) == Some(selected),
                false,
                || true,
                move || {
                    input.note_touch();
                    choose(at.index());
                },
            )
            .bind_test_id(move || {
                format!("weekly-option-{}", number(at.index()).unwrap_or_default())
            })
        },
    )
    .key_at(number)
    .initial_scroll_index(selected)
    .keyboard_taps(KeyboardTaps::Handled)
    .empty(
        view().items_center().p(px(tokens::space::MD)).child(
            text("未找到匹配的期数")
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body))
                .text_color(tokens::MUTED),
        ),
    )
    .estimated_item_size(move || px(ctx.get().sheet_row_height()))
    .element_ref(&list_ref)
    .flex_1();
    Popover {
        id: "section-options",
        anchor,
        title: "每周必看".into(),
        back: false,
        width: WIDTH,
        rows: count + 3,
    }
    .view(
        ctx,
        view().flex_1().child(filter.controls(input)).child(
            crate::kit::tabs::phone_swipe_tabs(input, move |swipe| {
                let count = filter.years.with(|years| years.len());
                if let Some(index) = swipe.adjacent(filter.year.get_untracked(), count) {
                    filter.year_focus.set(None);
                    filter.choose_year(index);
                }
            })
            .flex_1()
            .min_h_0()
            .child(rows),
        ),
        |_| {},
        dismiss,
    )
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
    fn Weeks() -> impl IntoElement {
        let keys = signal(false);
        let input = InputContext {
            ui_ctx: reactive_context(DeviceKind::Handheld, keys, None),
            keys,
            fullscreen_input: false,
        };
        let anchor = element_ref();
        let open = signal(true);
        let number = signal(0u32);
        view()
            .size_full()
            .child(
                view()
                    .size(px(42.))
                    .element_ref(&anchor)
                    .test_id("open-week")
                    .on_press(move || open.set(true)),
            )
            .child(text(move || format!("期号 {}", number.get())))
            .child(when(
                move || open.get(),
                move || {
                    let issues = (1..=80)
                        .rev()
                        .map(|number| WeeklyIssue {
                            number,
                            name: format!("{}第{number}期", if number > 40 { 2026 } else { 2025 }),
                            subject: if number % 40 == 13 {
                                format!("Test {number} {}", "长标题".repeat(16))
                            } else {
                                format!("其他 {number}")
                            },
                            dates: None,
                        })
                        .collect();
                    options(
                        input,
                        anchor,
                        issues,
                        34,
                        move || open.set(false),
                        move |n| number.set(n),
                    )
                },
            ))
    }

    fn open() -> Result<Headless, String> {
        open_at(1280., 800.)
    }

    fn open_at(width: f32, height: f32) -> Result<Headless, String> {
        let root = windowed_root::<Weeks>().capabilities_json(r#"{"host":["giligili.key"]}"#);
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size::new(px(width), px(height));
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        ui.wait_for("id:weekly-option-46")?;
        Ok(ui)
    }

    fn key(ui: &mut Headless, key: &str) -> Result<(), String> {
        ui.send_host_event("giligili.key", json!(key))
    }

    #[test]
    fn phone_swipes_weekly_years_without_losing_search() -> Result<(), String> {
        let mut ui = open_at(390., 800.)?;
        ui.type_text("id:weekly-search", "test")?;
        for (issue, dx, year) in [(53, -120., 2026), (53, -120., 2025), (13, 120., 2026)] {
            ui.drag(
                &format!("id:weekly-option-{issue}"),
                point(px(dx), px(2.)),
                nsh_testing::DragOptions::default(),
            )?;
            assert!(ui.screen().selected(&format!("id:weekly-year-{year}"))?);
            assert_eq!(ui.screen().input_text("id:weekly-search")?, Some("test"));
        }
        ui.press("id:weekly-option-53")?;
        ui.wait_for("text:期号 53")?;
        Ok(())
    }

    #[test]
    fn weekly_search_keeps_issue_identity_across_same_length_filters_and_rotation()
    -> Result<(), String> {
        let mut ui = open()?;
        assert!(
            ui.screen()
                .accessibility_state("id:weekly-option-46")?
                .selected
        );
        ui.type_text("id:weekly-search", "test")?;
        ui.wait_for("id:weekly-option-53")?;
        ui.press("id:weekly-year-2026")?;
        assert!(ui.screen().id("id:weekly-option-13").is_err());
        ui.press("id:weekly-year-2025")?;
        ui.wait_for("id:weekly-option-13")?;
        assert!(ui.screen().id("id:weekly-option-53").is_err());
        for (width, height) in [(390., 800.), (840., 340.), (1280., 800.)] {
            ui.set_viewport(Size {
                width: px(width),
                height: px(height),
            })?;
            assert!(!ui.screen().layout("id:weekly-option-13")?.unwrap().clipped);
            assert!(
                ui.screen()
                    .accessibility_state("id:weekly-year-2025")?
                    .selected
            );
        }
        ui.press("id:weekly-option-13")?;
        ui.wait_for("text:期号 13")?;
        Ok(())
    }

    #[test]
    fn weekly_no_match_cannot_select_and_reset_restores_the_current_issue() -> Result<(), String> {
        let mut ui = open()?;
        ui.type_text("id:weekly-search", "无匹配")?;
        ui.wait_for("text:未找到匹配的期数")?;
        key(&mut ui, "left")?;
        key(&mut ui, "right")?;
        ui.submit("id:weekly-search")?;
        key(&mut ui, "ok")?;
        ui.wait_for("text:未找到匹配的期数")?;
        ui.press("id:weekly-reset")?;
        ui.wait_for("id:weekly-option-46")?;
        key(&mut ui, "down")?;
        key(&mut ui, "ok")?;
        ui.wait_for("text:期号 45")?;
        Ok(())
    }

    #[test]
    fn weekly_keyboard_filters_and_back_dismisses_in_order() -> Result<(), String> {
        let mut ui = open()?;
        ui.type_text("id:weekly-search", "TEST")?;
        ui.submit("id:weekly-search")?;
        for k in ["up", "right", "right", "ok", "down"] {
            key(&mut ui, k)?;
        }
        ui.wait_for("id:weekly-option-13")?;
        assert!(ui.screen().id("id:weekly-option-53").is_err());
        key(&mut ui, "back")?;
        ui.wait_for("id:weekly-option-46")?;
        key(&mut ui, "back")?;
        assert!(ui.screen().id("id:section-options").is_err());
        Ok(())
    }
}
