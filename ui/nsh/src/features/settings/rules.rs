//! Private, device-only comment filters. Text never enters the global
//! search route, telemetry, a network request or a native video component.
use super::*;
use crate::{
    kit::{
        controls::icon_button,
        focus::{focus_border_width, focus_chrome, shows_focus},
    },
    tokens::{self, ControlScale, TypeScale},
};
use mobile_client::comments::{Comments, Rule};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Back,
    Mode,
    Input,
    Save,
    Row(usize),
    Delete(usize),
}

#[derive(Clone, Copy)]
pub(super) struct Rules {
    pub(super) open: Signal<bool>,
    shell: Shell,
    input: ElementRef,
    list: ElementRef,
    draft: Signal<String>,
    regex: Signal<bool>,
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
    pub(super) fn new(shell: Shell) -> Self {
        Self {
            open: signal(false),
            shell,
            input: element_ref(),
            list: element_ref(),
            draft: signal(String::new()),
            regex: signal(false),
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

    pub(super) fn show(self) {
        self.reset();
        self.focus.set(Focus::Input);
        self.open.set(true);
    }

    fn reset(self) {
        self.editing.set(None);
        self.remove.set(None);
        self.message.set("");
        self.draft.set(String::new());
        self.regex.set(false);
    }

    fn select(self, f: Focus) {
        self.focus.set(f);
        self.input.blur();
        dismiss_keyboard();
        if let Focus::Row(i) | Focus::Delete(i) = f {
            self.scroll.start(async move {
                next_frame().await;
                if self.open.get_untracked() {
                    self.list
                        .scroll_to_index(i as u32, Percentage(0.5), px(0.), false);
                }
            });
        }
    }

    fn count(self) -> usize {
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
        let editing = self.editing.get_untracked();
        self.input.blur();
        dismiss_keyboard();
        self.reset();
        if let Some(i) = editing {
            self.select(Focus::Row(i));
        } else {
            self.open.set(false);
        }
    }

    fn persist(self, index: Option<usize>, next: Option<Rule>) {
        if self.busy.get_untracked() || !self.open.get_untracked() {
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
                    if n > 0 {
                        self.select(Focus::Row(select.min(n - 1)));
                    }
                }
                Err(error) => self.message.set(error),
            }
        });
    }

    fn save(self, value: &str) {
        let rule = if self.regex.get_untracked() {
            Rule::Regex(value.to_owned())
        } else {
            Rule::Keyword(value.trim().to_owned())
        };
        self.persist(self.editing.get_untracked(), Some(rule));
    }

    fn activate(self, target: Focus) {
        if self.busy.get_untracked() || self.remove.get_untracked().is_some() {
            return;
        }
        match target {
            Focus::Back => self.back(),
            Focus::Mode => {
                self.select(target);
                self.regex.update(|on| *on = !*on);
                self.message.set("");
            }
            Focus::Input => {
                self.focus.set(target);
                self.input.focus();
            }
            Focus::Save => self.save(&self.draft.get_untracked()),
            Focus::Row(i) => {
                let Some(rule) = self
                    .shell
                    .preferences
                    .with_untracked(|p| p.danmaku.rules().get(i).cloned())
                else {
                    return;
                };
                self.regex.set(matches!(rule, Rule::Regex(_)));
                let (Rule::Keyword(s) | Rule::Regex(s)) = rule else {
                    return;
                };
                self.draft.set(s);
                self.editing.set(Some(i));
                self.message.set("");
                self.activate(Focus::Input);
            }
            Focus::Delete(i) => {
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
        if let Some(i) = self.remove.get_untracked() {
            match key {
                "left" => self.yes.set(false),
                "right" => self.yes.set(true),
                "ok" if self.yes.get_untracked() => self.persist(Some(i), None),
                "ok" => self.back(),
                _ => {}
            }
            return;
        }
        let at = self.focus.get_untracked();
        let n = untracked(|| self.count());
        let last = n.saturating_sub(1);
        let next = match (at, key) {
            (_, "ok") => return self.activate(at),
            (_, "search") => return self.activate(Focus::Input),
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

    pub(super) fn view(self) -> View {
        let ctx = self.shell.ui_ctx;
        let mode = move || {
            if self.regex.get() {
                "正则"
            } else {
                "关键词"
            }
        };
        let limit = Comments::MAX_LENGTH as u32;
        view()
            .absolute()
            .inset_0()
            .bg(rgb(tokens::BG))
            .test_id("comment-rules")
            .child(
                view()
                    .flex_1()
                    .flex_col()
                    .accessibility_elements_hidden(move || self.remove.get().is_some())
                    .child(
                        view()
                            .bg(rgb(tokens::CHROME))
                            .border_b_1()
                            .border_color(tokens::hairline())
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
                                                "编辑屏蔽词"
                                            } else {
                                                "弹幕屏蔽词"
                                            }
                                        })
                                        .text_size(move || {
                                            px(TypeScale::for_distance(ctx.get().distance).section)
                                        })
                                        .text_color(rgb(tokens::INK))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .number_of_lines(1),
                                    )
                                    .child(view().flex_1())
                                    .child(
                                        text(move || {
                                            format!("{} / {}", self.count(), Comments::MAX_RULES)
                                        })
                                        .text_size(move || {
                                            px(TypeScale::for_distance(ctx.get().distance).meta)
                                        })
                                        .text_color(rgb(tokens::MUTED))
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
                                                    .text_color(rgb(tokens::ACCENT))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .number_of_lines(1),
                                            ),
                                        ctx,
                                        move || self.focused(Focus::Mode),
                                        || true,
                                        tokens::radius::MD,
                                    ))
                                    .child(
                                        nsh_core::element::input()
                                            .element_ref(&self.input)
                                            .test_id("rule-input")
                                            .flex_1()
                                            .h(move || {
                                                px(ControlScale::for_distance(ctx.get().distance)
                                                    .button)
                                            })
                                            .px(px(tokens::space::MD))
                                            .rounded(px(tokens::radius::MD))
                                            .bg(rgb(tokens::RAISED))
                                            .border(move || px(focus_border_width(ctx.get())))
                                            .border_color(move || {
                                                if shows_focus(
                                                    ctx.get(),
                                                    self.focused(Focus::Input),
                                                ) {
                                                    rgb(tokens::FOCUS_RING)
                                                } else {
                                                    tokens::hairline()
                                                }
                                            })
                                            .placeholder("输入要屏蔽的内容")
                                            .placeholder_color(Hsla::from(rgb(tokens::MUTED)))
                                            .max_length(limit)
                                            .value(self.draft)
                                            .text_color(rgb(tokens::INK))
                                            .text_size(move || {
                                                px(TypeScale::for_distance(ctx.get().distance).body)
                                            })
                                            .disabled(move || {
                                                self.busy.get() || self.remove.get().is_some()
                                            })
                                            .return_key_type(ReturnKeyType::Done)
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
                                    } else if self.regex.get() {
                                        "Rust 正则，不带斜杠。用 (?i) 忽略大小写。"
                                    } else {
                                        "关键词区分大小写。选择已有内容可以编辑。"
                                    }
                                })
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).meta)
                                })
                                .text_color(rgb(tokens::MUTED))
                                .mx(px(tokens::space::XS))
                                .number_of_lines(2),
                            ),
                    )
                    .child(when(
                        move || self.count() == 0,
                        move || {
                            view()
                                .items_center()
                                .mt(px(32.))
                                .child(
                                    text("暂无屏蔽词")
                                        .text_size(move || {
                                            px(TypeScale::for_distance(ctx.get().distance).body)
                                        })
                                        .text_color(rgb(tokens::INK)),
                                )
                                .child(
                                    text("规则只在本机生效")
                                        .text_size(move || {
                                            px(TypeScale::for_distance(ctx.get().distance).meta)
                                        })
                                        .text_color(rgb(tokens::MUTED))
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
                                            let i = at.index();
                                            self.shell
                                                .preferences
                                                .with(|p| p.danmaku.rules().get(i).cloned())
                                        };
                                        let value = move || match row() {
                                            Some(Rule::Keyword(s) | Rule::Regex(s)) => s,
                                            _ => String::new(),
                                        };
                                        let kind = move || match row() {
                                            Some(Rule::Keyword(_)) => "关键词",
                                            Some(Rule::Regex(_)) => "正则",
                                            _ => "用户规则",
                                        };
                                        let row_focused =
                                            move || self.focused(Focus::Row(at.index()));
                                        let row_editing =
                                            move || self.editing.get() == Some(at.index());
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(tokens::space::SM))
                                            .p(px(tokens::space::SM))
                                            .border_b_1()
                                            .border_color(tokens::hairline())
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
                                                            .text_color(rgb(tokens::ACCENT)),
                                                    )
                                                    .child(
                                                        text(value)
                                                            .text_color(rgb(tokens::INK))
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
                                                    move || self.focused(Focus::Delete(at.index())),
                                                    || false,
                                                    move || self.touch(Focus::Delete(at.index())),
                                                )
                                                .bind_test_id(move || {
                                                    format!("rule-erase-{}", at.index())
                                                }),
                                            )
                                    },
                                )
                                .key_at(Some)
                                .element_ref(&self.list)
                                .estimated_item_size(move || {
                                    px(ControlScale::for_distance(ctx.get().distance).button + 24.)
                                })
                                .flex_1()
                                .keyboard_taps(KeyboardTaps::Handled)
                                .on_scroll_drag_start(
                                    move |_: &Point<Points>| self.shell.note_touch_input(),
                                ),
                            ),
                    ),
            )
            .child(when(
                move || self.remove.get().is_some(),
                move || self.confirm(),
            ))
    }

    fn confirm(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .absolute()
            .inset_0()
            .bg(rgb(tokens::player::SCRIM).opacity(0.76))
            .items_center()
            .justify_center()
            .p(px(tokens::space::LG))
            .test_id("rule-confirm")
            .child(
                view()
                    .rounded(px(tokens::radius::XL))
                    .bg(rgb(tokens::POPOVER))
                    .border_1()
                    .border_color(tokens::hairline())
                    .p(px(tokens::space::LG))
                    .gap(px(tokens::space::MD))
                    .w_full()
                    .max_w(px(450.))
                    .child(
                        text("删除这条本机屏蔽规则？")
                            .text_size(move || {
                                px(TypeScale::for_distance(ctx.get().distance).section)
                            })
                            .text_color(rgb(tokens::INK)),
                    )
                    .child(view().flex_row().gap(px(tokens::space::MD)).children(
                        [false, true].map(move |yes| {
                            let name = if yes { "删除" } else { "取消" };
                            let focused = move || self.shell.keys.get() && self.yes.get() == yes;
                            let base =
                                view()
                                    .flex_1()
                                    .h(move || {
                                        px(ControlScale::for_distance(ctx.get().distance).button)
                                    })
                                    .items_center()
                                    .justify_center()
                                    .role(AccessibilityRole::Button)
                                    .label(name)
                                    .on_press(move || {
                                        self.shell.note_touch_input();
                                        if let Some(i) = self.remove.get_untracked() {
                                            if yes {
                                                self.persist(Some(i), None);
                                            } else {
                                                self.back();
                                            }
                                        }
                                    })
                                    .child(
                                        text(name)
                                            .text_size(move || {
                                                px(TypeScale::for_distance(ctx.get().distance).body)
                                            })
                                            .text_color(rgb(if yes {
                                                tokens::status::DANGER
                                            } else {
                                                tokens::INK
                                            })),
                                    );
                            focus_chrome(base, ctx, focused, || false, tokens::radius::MD)
                        }),
                    )),
            )
    }
}
