//! Private, device-only comment filters. Text never enters the global
//! search route, telemetry, a network request or a native video component.
use super::*;
use crate::{
    kit::{
        controls::{SegmentedControl, SegmentedItem, icon_button},
        focus::focus_chrome,
        search::search_field,
        sheet::{confirmation_dialog, confirmation_key},
    },
    tokens::{self, ControlScale, TypeScale},
};
use mobile_client::comments::{Comments, Rule, RuleKind, matching_rules};

const FILTERS: [Option<RuleKind>; 4] = [
    None,
    Some(RuleKind::Keyword),
    Some(RuleKind::Regex),
    Some(RuleKind::User),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Back,
    Mode,
    Input,
    Save,
    Search,
    Filter(usize),
    Row(usize),
    Delete(usize),
}

#[derive(Clone, Copy)]
pub(super) struct Rules {
    overlay: Signal<Option<Overlay>>,
    shell: Shell,
    input: ElementRef,
    list: ElementRef,
    search: ElementRef,
    query: Signal<String>,
    filter: Signal<Option<RuleKind>>,
    matched: Memo<Vec<usize>>,
    draft: Signal<String>,
    kind: Signal<RuleKind>,
    editing: Signal<Option<usize>>,
    focus: Signal<Focus>,
    remove: Signal<Option<usize>>,
    yes: Signal<bool>,
    busy: Signal<bool>,
    message: Signal<&'static str>,
    task: Task,
    scroll: Task,
}

impl Rules {
    pub(super) fn new(shell: Shell, overlay: Signal<Option<Overlay>>) -> Self {
        let query = signal(String::new());
        let filter = signal(None);
        let matched = computed(move || {
            if overlay.get() != Some(Overlay::Rules) {
                return Vec::new();
            }
            shell.preferences.with(|p| {
                query.with(|q| {
                    matching_rules(p.danmaku.rules().iter().map(Rule::parts), filter.get(), q)
                })
            })
        });
        Self {
            overlay,
            shell,
            query,
            filter,
            matched,
            search: element_ref(),
            input: element_ref(),
            list: element_ref(),
            draft: signal(String::new()),
            kind: signal(RuleKind::Keyword),
            editing: signal(None),
            focus: signal(Focus::Input),
            remove: signal(None),
            yes: signal(false),
            busy: signal(false),
            message: signal(""),
            task: Task::new(),
            scroll: Task::new(),
        }
    }

    fn is_open_untracked(self) -> bool {
        self.overlay.get_untracked() == Some(Overlay::Rules)
    }

    pub(super) fn show(self) {
        self.reset();
        self.clear_filter();
        self.focus.set(Focus::Input);
        self.overlay.set(Some(Overlay::Rules));
    }

    fn reset(self) {
        self.editing.set(None);
        self.remove.set(None);
        self.message.set("");
        self.draft.set(String::new());
        self.kind.set(RuleKind::Keyword);
    }

    fn clear_filter(self) {
        self.query.set(String::new());
        self.filter.set(None);
    }

    fn filtered(self) -> bool {
        self.filter.get().is_some() || self.query.with(|q| !q.is_empty())
    }

    fn filtering_available(self) -> bool {
        self.shell.policy().is_tablet() && self.total() > 0
    }

    fn source_index(self, slot: usize) -> Option<usize> {
        self.matched.with(|rows| rows.get(slot).copied())
    }

    fn restore_row(self, source: usize) {
        let slot = self.matched.with_untracked(|rows| {
            if rows.is_empty() {
                return None;
            }
            Some(rows.partition_point(|&i| i < source).min(rows.len() - 1))
        });
        self.select(slot.map_or_else(
            || {
                if untracked(|| self.filtering_available()) {
                    Focus::Search
                } else {
                    Focus::Input
                }
            },
            Focus::Row,
        ));
    }

    fn select(self, f: Focus) {
        self.focus.set(f);
        self.search.blur();
        self.input.blur();
        dismiss_keyboard();
        if let Focus::Row(i) | Focus::Delete(i) = f {
            self.scroll.start(async move {
                next_frame().await;
                if self.is_open_untracked() {
                    self.list
                        .scroll_to_index(i as u32, Percentage(0.5), px(0.), false);
                }
            });
        }
    }

    fn count(self) -> usize {
        self.matched.with(Vec::len)
    }

    fn total(self) -> usize {
        self.shell.preferences.with(|p| p.danmaku.rules().len())
    }
    fn focused(self, f: Focus) -> bool {
        self.shell.keys.get() && self.focus.get() == f && self.remove.get().is_none()
    }

    pub(super) fn back(self) {
        if self.busy.get_untracked() {
            return;
        }
        if self.remove.get_untracked().is_some() {
            self.remove.set(None);
            return;
        }
        if let Some(i) = self.editing.get_untracked() {
            self.reset();
            self.restore_row(i);
        } else if untracked(|| self.filtered()) {
            self.clear_filter();
            self.select(Focus::Search);
        } else {
            self.select(Focus::Input);
            self.reset();
            self.overlay.set(None);
        }
    }

    fn persist(self, index: Option<usize>, next: Option<Rule>) {
        if self.busy.get_untracked() || !self.is_open_untracked() {
            return;
        }
        let source = self.shell.preferences.get_untracked().danmaku;
        let select = index.unwrap_or(source.rules().len());
        let deleted = next.is_none();
        self.busy.set(true);
        self.message.set("正在保存…");
        self.select(Focus::Input);
        self.remove.set(None);
        let client = self.shell.client.get();
        self.task.start(async move {
            let result = client.edit_comment_rule(source, index, next).await;
            self.busy.set(false);
            match result {
                Ok(updated) => {
                    let n = updated.danmaku.rules().len();
                    self.shell.preferences.set(updated);
                    self.reset();
                    self.message.set(if deleted { "已删除" } else { "已保存" });
                    if n == 0
                        || (index.is_none()
                            && !self.matched.with_untracked(|rows| rows.contains(&select)))
                    {
                        self.clear_filter();
                    }
                    self.restore_row(select);
                }
                Err(error) => self.message.set(error),
            }
        });
    }

    fn save(self, value: &str) {
        match self.kind.get_untracked().draft(value) {
            Ok(rule) => self.persist(self.editing.get_untracked(), Some(rule)),
            Err(error) => self.message.set(error),
        }
    }

    fn activate(self, target: Focus) {
        if self.busy.get_untracked() || self.remove.get_untracked().is_some() {
            return;
        }
        match target {
            Focus::Back => self.back(),
            Focus::Mode => {
                self.select(target);
                self.kind.update(|kind| {
                    *kind = match kind {
                        RuleKind::Keyword => RuleKind::Regex,
                        RuleKind::Regex => RuleKind::User,
                        RuleKind::User => RuleKind::Keyword,
                    }
                });
                self.message.set("");
            }
            Focus::Input => {
                self.focus.set(target);
                self.input.focus();
            }
            Focus::Save => self.save(&self.draft.get_untracked()),
            Focus::Search => {
                self.focus.set(target);
                self.search.focus();
            }
            Focus::Filter(i) => {
                self.select(target);
                self.filter.set(FILTERS[i]);
                self.list.scroll_to_offset(px(0.), false);
            }
            Focus::Row(slot) => {
                let Some(i) = self.source_index(slot) else {
                    return;
                };
                let Some(rule) = self
                    .shell
                    .preferences
                    .with_untracked(|p| p.danmaku.rules().get(i).cloned())
                else {
                    return;
                };
                let (kind, text) = rule.parts();
                self.kind.set(kind);
                self.draft.set(text.into_owned());
                self.editing.set(Some(i));
                self.message.set("");
                self.activate(Focus::Input);
            }
            Focus::Delete(slot) => {
                let Some(i) = self.source_index(slot) else {
                    return;
                };
                self.select(target);
                self.yes.set(false);
                self.remove.set(Some(i));
            }
        }
    }

    pub(super) fn key(self, key: &str) {
        self.shell.note_key_event(key);
        if self.busy.get_untracked() {
            return;
        }
        if key == "back" {
            self.back();
            return;
        }
        if self.remove.get_untracked().is_some() {
            confirmation_key(key, self.yes, move |yes| self.finish_removal(yes));
            return;
        }
        let at = self.focus.get_untracked();
        let n = untracked(|| self.count());
        let last = n.saturating_sub(1);
        let filters = untracked(|| self.filtering_available());
        let next = match (at, key) {
            (_, "ok") => return self.activate(at),
            (_, "search") if filters => return self.activate(Focus::Search),
            (_, "search") => return self.activate(Focus::Input),
            (Focus::Search | Focus::Filter(_), "up") => Focus::Input,
            (Focus::Search, "right") => Focus::Filter(0),
            (Focus::Filter(0), "left") => Focus::Search,
            (Focus::Filter(i), "left") => Focus::Filter(i.saturating_sub(1)),
            (Focus::Filter(i), "right") => Focus::Filter((i + 1).min(FILTERS.len() - 1)),
            (Focus::Mode | Focus::Input | Focus::Save, "down") if filters => Focus::Search,
            (Focus::Row(0) | Focus::Delete(0), "up") if filters => Focus::Search,
            (Focus::Back, "right" | "down") | (Focus::Mode, "right") | (Focus::Save, "left") => {
                Focus::Input
            }
            (Focus::Input, "left") => Focus::Mode,
            (Focus::Input, "right") => Focus::Save,
            (Focus::Row(0) | Focus::Delete(0), "up") => Focus::Input,
            (Focus::Row(i) | Focus::Delete(i), "up") => Focus::Row(i - 1),
            (Focus::Row(i) | Focus::Delete(i), "down") => Focus::Row((i + 1).min(last)),
            (Focus::Row(i) | Focus::Delete(i), "pageDown") => Focus::Row((i + 6).min(last)),
            (Focus::Row(i) | Focus::Delete(i), "pageUp") => Focus::Row(i.saturating_sub(6)),
            (Focus::Row(i), "right") => Focus::Delete(i),
            (Focus::Delete(i), "left") => Focus::Row(i),
            (_, "down" | "pageDown") if n > 0 => Focus::Row(0),
            (_, "up" | "left") => Focus::Back,
            _ => return,
        };
        self.select(next);
    }

    fn touch(self, f: Focus) {
        self.shell.note_touch_input();
        self.activate(f);
    }

    fn filters(self) -> View {
        let ctx = self.shell.ui_ctx;
        let input = search_field(
            ctx,
            "搜索本机规则",
            Comments::MAX_LENGTH as u32,
            move || self.focused(Focus::Search),
        )
        .test_id("rule-search")
        .element_ref(&self.search)
        .min_w(px(150.))
        .value(self.query)
        .on_focus(move || self.focus.set(Focus::Search))
        .on_change(move |value: &str| {
            self.query.set(value.to_owned());
            self.list.scroll_to_offset(px(0.), false);
        })
        .on_submit(move |_: &str| {
            self.select(if untracked(|| self.count()) > 0 {
                Focus::Row(0)
            } else {
                Focus::Search
            });
        });
        let filter_items = FILTERS
            .into_iter()
            .enumerate()
            .map(|(index, kind)| {
                SegmentedItem::new(kind.map_or("全部", RuleKind::label))
                    .with_test_id(format!("rule-filter-{index}"))
            })
            .collect();
        view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(tokens::space::XS))
            .child(input)
            .child(SegmentedControl::new().view(
                ctx,
                filter_items,
                move || FILTERS.iter().position(|kind| *kind == self.filter.get()),
                move |index| self.focused(Focus::Filter(index)),
                || true,
                move |index| self.touch(Focus::Filter(index)),
            ))
    }

    pub(super) fn view(self) -> View {
        let ctx = self.shell.ui_ctx;
        let mode = move || self.kind.get().label();
        let limit = Comments::MAX_LENGTH as u32;
        crate::kit::transition::page(ctx)
            .absolute()
            .inset_0()
            .bg(tokens::BG)
            .test_id("comment-rules")
            .child(
                view()
                    .flex_1()
                    .flex_col()
                    .accessibility_elements_hidden(move || self.remove.get().is_some())
                    .child(
                        view()
                            .bg(tokens::CHROME)
                            .border_b_1()
                            .border_color(move || tokens::INK.rgba().opacity(0.05))
                            .pt(move || px(ctx.get().overscan_padding().top + tokens::space::SM))
                            .pl(move || px(ctx.get().overscan_padding().left + tokens::space::MD))
                            .pr(move || px(ctx.get().overscan_padding().right + tokens::space::MD))
                            .pb(px(tokens::space::SM))
                            .flex_none()
                            .gap(px(tokens::space::SM))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(tokens::space::SM))
                                    .child(
                                        icon_button(
                                            ctx,
                                            BACK,
                                            "取消编辑或返回",
                                            move || self.focused(Focus::Back),
                                            || false,
                                            move || self.touch(Focus::Back),
                                        )
                                        .test_id("rules-back"),
                                    )
                                    .child(
                                        text(move || {
                                            if self.editing.get().is_some() {
                                                "编辑屏蔽规则"
                                            } else {
                                                "弹幕屏蔽规则"
                                            }
                                        })
                                        .text_size(move || {
                                            px(TypeScale::for_distance(ctx.get().distance).section)
                                        })
                                        .text_color(tokens::INK)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .number_of_lines(1),
                                    )
                                    .child(view().flex_1())
                                    .child(
                                        text(move || {
                                            if self.filtered() {
                                                format!("匹配 {} / {}", self.count(), self.total())
                                            } else {
                                                format!(
                                                    "{} / {}",
                                                    self.total(),
                                                    Comments::MAX_RULES
                                                )
                                            }
                                        })
                                        .text_size(move || {
                                            px(TypeScale::for_distance(ctx.get().distance).meta)
                                        })
                                        .text_color(tokens::MUTED)
                                        .number_of_lines(1)
                                        .mr(px(tokens::space::SM)),
                                    ),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(tokens::space::SM))
                                    .child(focus_chrome(
                                        view()
                                            .h(move || {
                                                px(ControlScale::for_distance(ctx.get().distance)
                                                    .button)
                                            })
                                            .px(px(tokens::space::MD))
                                            .justify_center()
                                            .items_center()
                                            .role(AccessibilityRole::Button)
                                            .label(move || format!("{}，切换类型", mode()))
                                            .test_id("rule-mode")
                                            .on_press(move || self.touch(Focus::Mode))
                                            .child(
                                                text(mode)
                                                    .text_size(move || {
                                                        px(TypeScale::for_distance(
                                                            ctx.get().distance,
                                                        )
                                                        .label)
                                                    })
                                                    .text_color(tokens::ACCENT)
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .number_of_lines(1),
                                            ),
                                        ctx,
                                        move || self.focused(Focus::Mode),
                                        || true,
                                        tokens::radius::MD,
                                    ))
                                    .child(
                                        settings::field(
                                            ctx,
                                            "rule-input",
                                            "输入要屏蔽的内容",
                                            limit,
                                            self.input,
                                            self.draft,
                                            move || self.focused(Focus::Input),
                                            move || !self.busy.get() && self.remove.get().is_none(),
                                        )
                                        .on_focus(move || self.focus.set(Focus::Input))
                                        .on_change(move |s: &str| {
                                            self.draft.set(s.to_owned());
                                            self.message.set("");
                                        })
                                        .on_submit(move |s: &str| self.save(s)),
                                    )
                                    .child(
                                        icon_button(
                                            ctx,
                                            DONE,
                                            "保存屏蔽词",
                                            move || self.focused(Focus::Save),
                                            || true,
                                            move || self.touch(Focus::Save),
                                        )
                                        .test_id("rule-save"),
                                    ),
                            )
                            .child(
                                text(move || {
                                    if !self.message.get().is_empty() {
                                        self.message.get()
                                    } else {
                                        match self.kind.get() {
                                            RuleKind::Keyword => {
                                                "区分大小写。点「关键词」切换正则或 UID。"
                                            }
                                            RuleKind::Regex => {
                                                "Rust 正则，不带斜杠。用 (?i) 忽略大小写。"
                                            }
                                            RuleKind::User => "UID 仅限数字。",
                                        }
                                    }
                                })
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).meta)
                                })
                                .text_color(tokens::MUTED)
                                .mx(px(tokens::space::XS))
                                .number_of_lines(2),
                            )
                            .child(when(
                                move || self.filtering_available(),
                                move || self.filters(),
                            )),
                    )
                    .child(
                        crate::kit::tabs::swipe_tabs(self.shell, move |swipe| {
                            if !self.is_open_untracked()
                                || !untracked(|| self.filtering_available())
                                || self.remove.get_untracked().is_some()
                                || self.editing.get_untracked().is_some()
                                || self.busy.get_untracked()
                            {
                                return;
                            }
                            if let Some(index) = swipe.index(&FILTERS, self.filter.get_untracked())
                            {
                                self.activate(Focus::Filter(index));
                            }
                        })
                        .map(crate::kit::transition::changes(
                            ctx,
                            move || {
                                FILTERS
                                    .iter()
                                    .position(|kind| *kind == self.filter.get())
                                    .unwrap_or_default()
                            },
                            crate::kit::transition::ordered,
                        ))
                        .test_id("rules-content")
                        .flex_1()
                        .min_h_0()
                        .child(when(
                            move || self.count() == 0,
                            move || {
                                view()
                                    .items_center()
                                    .mt(px(32.))
                                    .child(
                                        text(move || {
                                            if self.filtered() {
                                                "没有匹配的规则"
                                            } else {
                                                "暂无屏蔽规则"
                                            }
                                        })
                                        .text_size(move || {
                                            px(TypeScale::for_distance(ctx.get().distance).body)
                                        })
                                        .text_color(tokens::INK),
                                    )
                                    .child(
                                        text(move || {
                                            if self.filtered() {
                                                "试试其他关键词或类别"
                                            } else {
                                                "规则只在本机生效"
                                            }
                                        })
                                        .text_size(move || {
                                            px(TypeScale::for_distance(ctx.get().distance).meta)
                                        })
                                        .text_color(tokens::MUTED)
                                        .mt(px(tokens::space::SM)),
                                    )
                            },
                        ))
                        .child(
                            view()
                                .flex_1()
                                .min_h_0()
                                .pl(move || px(ctx.get().overscan_padding().left))
                                .pr(move || px(ctx.get().overscan_padding().right))
                                .pb(move || px(ctx.get().overscan_padding().bottom))
                                .child(
                                    list(
                                        move || self.count(),
                                        move |at| {
                                            let row = move || {
                                                let i = self.source_index(at.index())?;
                                                self.shell
                                                    .preferences
                                                    .with(|p| p.danmaku.rules().get(i).cloned())
                                            };
                                            let value = move || {
                                                row().map_or_else(String::new, |r| {
                                                    r.parts().1.into_owned()
                                                })
                                            };
                                            let kind =
                                                move || row().map_or("", |r| r.parts().0.label());
                                            let row_focused =
                                                move || self.focused(Focus::Row(at.index()));
                                            let row_editing = move || {
                                                self.editing.get().is_some_and(|i| {
                                                    self.source_index(at.index()) == Some(i)
                                                })
                                            };
                                            view()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(tokens::space::SM))
                                                .p(px(tokens::space::SM))
                                                .border_b_1()
                                                .border_color(move || {
                                                    tokens::INK.rgba().opacity(0.05)
                                                })
                                                .child(focus_chrome(
                                                    view()
                                                        .flex_1()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap(px(tokens::space::MD))
                                                        .p(px(tokens::space::MD))
                                                        .role(AccessibilityRole::Button)
                                                        .label(move || {
                                                            format!("编辑{} {}", kind(), value())
                                                        })
                                                        .bind_test_id(move || {
                                                            format!("rule-{}", at.index())
                                                        })
                                                        .on_press(move || {
                                                            self.touch(Focus::Row(at.index()))
                                                        })
                                                        .child(
                                                            text(kind)
                                                                .text_size(move || {
                                                                    px(TypeScale::for_distance(
                                                                        ctx.get().distance,
                                                                    )
                                                                    .meta)
                                                                })
                                                                .text_color(tokens::ACCENT),
                                                        )
                                                        .child(
                                                            text(value)
                                                                .text_color(tokens::INK)
                                                                .text_size(move || {
                                                                    px(TypeScale::for_distance(
                                                                        ctx.get().distance,
                                                                    )
                                                                    .body)
                                                                })
                                                                .number_of_lines(3)
                                                                .flex_1(),
                                                        ),
                                                    ctx,
                                                    row_focused,
                                                    row_editing,
                                                    tokens::radius::MD,
                                                ))
                                                .child(
                                                    icon_button(
                                                        ctx,
                                                        ERASE,
                                                        "删除屏蔽词",
                                                        move || {
                                                            self.focused(Focus::Delete(at.index()))
                                                        },
                                                        || false,
                                                        move || {
                                                            self.touch(Focus::Delete(at.index()))
                                                        },
                                                    )
                                                    .bind_test_id(move || {
                                                        format!("rule-erase-{}", at.index())
                                                    }),
                                                )
                                        },
                                    )
                                    .key_at(move |i| self.source_index(i))
                                    .element_ref(&self.list)
                                    .estimated_item_size(move || {
                                        px(ControlScale::for_distance(ctx.get().distance).button
                                            + 24.)
                                    })
                                    .flex_1()
                                    .keyboard_taps(KeyboardTaps::Handled)
                                    .on_scroll_drag_start(move |_: &Point<Points>| {
                                        self.shell.note_touch_input()
                                    }),
                                ),
                        ),
                    ),
            )
            .child(when(
                move || self.remove.get().is_some(),
                move || self.confirm(),
            ))
    }

    fn finish_removal(self, yes: bool) {
        if let Some(i) = self.remove.get_untracked() {
            if yes {
                self.persist(Some(i), None);
            } else {
                self.back();
            }
        }
    }

    fn confirm(self) -> View {
        let message = self.remove.get_untracked().and_then(|i| {
            self.shell.preferences.with_untracked(|p| {
                let (kind, text) = p.danmaku.rules().get(i)?.parts();
                Some(format!("{} · {text}", kind.label()).into())
            })
        });
        confirmation_dialog(
            self.shell,
            "删除这条本机屏蔽规则？",
            message,
            "删除",
            true,
            self.yes,
            move || !self.busy.get(),
            move |yes| self.finish_removal(yes),
        )
        .test_id("rule-confirm")
    }
}
