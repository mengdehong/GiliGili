use std::num::NonZeroU64;

use gpui_kit::{
    AnyElement, App, Context, Div, Entity, Subscription, Window,
    base::input::{InputEvent, InputState},
    component::{
        Sizable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    rgb,
};
use regex::Regex;

use crate::{
    CurrentSettings, MainView,
    preferences::{
        Settings,
        danmaku::{Numeric, Rule, RuleKind, numeric_settings},
    },
    ui::Palette,
};

use crate::ui::settings::inset_input;

use super::{Card, controls::step_control, segmented};

const RULE_KINDS: [RuleKind; 3] = [RuleKind::Keyword, RuleKind::Regex, RuleKind::User];

const RULE_CHANGED: &str = "这条规则已更改，请重新选择。";

pub(crate) struct RuleEditor {
    target: Option<(usize, Rule)>,
    kind: RuleKind,
    input: Entity<InputState>,
    error: Option<String>,
    _input_events: Subscription,
}

impl RuleEditor {
    fn change(&self, rules: &[Rule], cx: &App) -> Result<(Option<usize>, Rule), String> {
        let index = match &self.target {
            None => None,
            Some((index, original)) if rules.get(*index) == Some(original) => Some(*index),
            Some(_) => return Err(RULE_CHANGED.into()),
        };
        let text = self.input.read(cx).value();
        let rule = parse_rule(self.kind, text.trim())?;
        if rules
            .iter()
            .enumerate()
            .any(|(current, existing)| Some(current) != index && existing == &rule)
        {
            return Err("这条规则已存在。".into());
        }
        Ok((index, rule))
    }
}

impl MainView {
    pub(super) fn danmaku_rows(
        &self,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Vec<(Card, &'static str, &'static str, AnyElement)> {
        let prefs = &self.settings.danmaku;
        let toggle = |id, label, enabled, field: fn(&mut Settings) -> &mut bool| {
            (
                Card::DanmakuDisplay,
                label,
                "",
                self.settings_toggle(id, label, enabled, field, cx)
                    .into_any_element(),
            )
        };
        let mut rows = vec![
            toggle(
                "danmaku-stable-glyphs",
                "稳定滚动弹幕字形",
                prefs.stable_glyphs,
                |settings| &mut settings.danmaku.stable_glyphs,
            ),
            toggle(
                "danmaku-fixed-speed",
                "固定滚动速度",
                prefs.fixed_speed,
                |settings| &mut settings.danmaku.fixed_speed,
            ),
            toggle(
                "danmaku-fixed-to-scroll",
                "固定改滚动",
                prefs.fixed_to_scroll,
                |settings| &mut settings.danmaku.fixed_to_scroll,
            ),
            toggle(
                "danmaku-hover-actions",
                "弹幕悬停操作",
                prefs.hover_actions,
                |settings| &mut settings.danmaku.hover_actions,
            ),
        ];
        rows.extend(numeric_settings(prefs).into_iter().filter_map(|setting| {
            let id = match setting.kind {
                Numeric::WindowSize => "danmaku-font-size",
                Numeric::FullscreenSize => "danmaku-fullscreen-font-size",
                Numeric::Weight => "danmaku-font-weight",
                Numeric::Outline => "danmaku-outline",
                Numeric::LineHeight => "danmaku-line-height",
                Numeric::ScrollDuration => "danmaku-scroll-duration",
                Numeric::FixedDuration => "danmaku-fixed-duration",
                Numeric::Opacity | Numeric::Area | Numeric::Cloud => return None,
            };
            let field = setting.field;
            Some((
                Card::DanmakuDisplay,
                setting.label,
                "",
                step_control(
                    id,
                    setting.label,
                    setting.value,
                    (setting.minimum, setting.maximum, setting.step),
                    (setting.format)(setting.value),
                    move |view, next, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            *field(&mut settings.danmaku) = next
                        });
                    },
                    cx,
                )
                .into_any_element(),
            ))
        }));
        rows.push((
            Card::DanmakuRules,
            "自定义规则",
            "",
            self.danmaku_rule_controls(palette, cx).into_any_element(),
        ));
        rows
    }

    fn danmaku_rule_controls(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let rules = &self.settings.danmaku.rules;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div().flex().child(
                    Button::new("add-danmaku-rule")
                        .small()
                        .secondary()
                        .outline()
                        .label("添加规则")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.open_danmaku_rule(None, window, cx)
                        })),
                ),
            )
            .children(
                self.danmaku_rule_editor
                    .as_ref()
                    .map(|editor| self.render_danmaku_rule_editor(editor, palette, cx)),
            )
            .when(
                rules.is_empty() && self.danmaku_rule_editor.is_none(),
                |list| {
                    list.child(
                        div()
                            .text_sm()
                            .text_color(rgb(palette.muted))
                            .child("尚未添加屏蔽规则。"),
                    )
                },
            )
            .children(
                rules
                    .iter()
                    .enumerate()
                    .map(|(index, rule)| self.danmaku_rule_row(index, rule, palette, cx)),
            )
    }

    fn danmaku_rule_row(
        &self,
        index: usize,
        rule: &Rule,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let (kind, text) = rule_parts(rule);
        let original = rule.clone();
        let removed = rule.clone();
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_sm()
            .child(
                div()
                    .flex_none()
                    .text_color(rgb(palette.muted))
                    .child(rule_kind_label(kind)),
            )
            .child(div().flex_1().min_w_0().truncate().child(text))
            .child(
                Button::new(("edit-danmaku-rule", index))
                    .small()
                    .secondary()
                    .outline()
                    .label("编辑")
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.open_danmaku_rule(Some((index, original.clone())), window, cx);
                    })),
            )
            .child(
                Button::new(("remove-danmaku-rule", index))
                    .small()
                    .danger()
                    .outline()
                    .label("删除")
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.remove_danmaku_rule(index, &removed, window, cx);
                    })),
            )
    }

    fn render_danmaku_rule_editor(
        &self,
        editor: &RuleEditor,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().flex().child(segmented(
                "danmaku-rule-kind",
                RULE_KINDS.map(|kind| (kind, rule_kind_label(kind))),
                editor.kind,
                |view, kind, _, cx| {
                    if let Some(editor) = &mut view.danmaku_rule_editor {
                        editor.kind = kind;
                        editor.error = None;
                        cx.notify();
                    }
                },
                cx,
            )))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        inset_input(&editor.input, cx)
                            .flex_1()
                            .min_w_0()
                            .accessibility_id("danmaku-rule-content"),
                    )
                    .child(
                        Button::new("save-danmaku-rule")
                            .small()
                            .secondary()
                            .outline()
                            .label("保存规则")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.save_danmaku_rule(window, cx)
                            })),
                    )
                    .child(
                        Button::new("cancel-danmaku-rule")
                            .small()
                            .secondary()
                            .outline()
                            .label("取消")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.danmaku_rule_editor = None;
                                cx.notify();
                            })),
                    ),
            )
            .children(editor.error.as_ref().map(|error| {
                div()
                    .text_sm()
                    .text_color(rgb(palette.danger.ink))
                    .child(error.clone())
            }))
    }

    fn open_danmaku_rule(
        &mut self,
        target: Option<(usize, Rule)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (kind, text) = target
            .as_ref()
            .map_or((RuleKind::Keyword, String::new()), |(_, rule)| {
                rule_parts(rule)
            });
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("输入规则内容");
            input.set_value(text, window, cx);
            input.focus(window, cx);
            input
        });
        let input_events = cx.subscribe_in(&input, window, |view, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.save_danmaku_rule(window, cx);
            }
        });
        self.danmaku_rule_editor = Some(RuleEditor {
            target,
            kind,
            input,
            error: None,
            _input_events: input_events,
        });
        cx.notify();
    }

    fn save_danmaku_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.danmaku_rule_editor else {
            return;
        };
        let rules = &cx.global::<CurrentSettings>().0.danmaku.rules;
        let (index, rule) = match editor.change(rules, cx) {
            Ok(change) => change,
            Err(error) => {
                editor.error = Some(error);
                cx.notify();
                return;
            }
        };
        editor.error = None;
        self.edit_settings(window, cx, |settings| match index {
            Some(index) => settings.danmaku.rules[index] = rule,
            None => settings.danmaku.rules.push(rule),
        });
        if self.settings_error.is_none() {
            self.danmaku_rule_editor = None;
            cx.notify();
        }
    }

    fn remove_danmaku_rule(
        &mut self,
        index: usize,
        rule: &Rule,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rules = &cx.global::<CurrentSettings>().0.danmaku.rules;
        if rules.get(index) != Some(rule) {
            self.settings_error = Some(RULE_CHANGED.into());
            cx.notify();
            return;
        }
        let edit_index = self
            .danmaku_rule_editor
            .as_ref()
            .and_then(|editor| editor.target.as_ref())
            .filter(|(index, rule)| rules.get(*index) == Some(rule))
            .map(|(index, _)| *index);
        self.edit_settings(window, cx, |settings| {
            settings.danmaku.rules.remove(index);
        });
        if self.settings_error.is_none() {
            if edit_index == Some(index) {
                self.danmaku_rule_editor = None;
            } else if let Some(editor) = &mut self.danmaku_rule_editor
                && let Some((target, _)) = &mut editor.target
                && edit_index.is_some_and(|edited| edited > index)
            {
                *target -= 1;
            }
            cx.notify();
        }
    }
}

fn rule_kind_label(kind: RuleKind) -> &'static str {
    match kind {
        RuleKind::Keyword => "关键词",
        RuleKind::Regex => "正则表达式",
        RuleKind::User => "用户 UID",
    }
}

fn rule_parts(rule: &Rule) -> (RuleKind, String) {
    match rule {
        Rule::Keyword(text) => (RuleKind::Keyword, text.clone()),
        Rule::Regex(pattern) => (RuleKind::Regex, pattern.clone()),
        Rule::User(uid) => (RuleKind::User, uid.to_string()),
    }
}

fn parse_rule(kind: RuleKind, text: &str) -> Result<Rule, String> {
    if text.is_empty() {
        return Err("请输入规则内容。".into());
    }
    match kind {
        RuleKind::Keyword => Ok(Rule::Keyword(text.into())),
        RuleKind::Regex => Regex::new(text)
            .map(|_| Rule::Regex(text.into()))
            .map_err(|error| format!("正则表达式无效。{error}")),
        RuleKind::User => text
            .parse::<NonZeroU64>()
            .map(Rule::User)
            .map_err(|_| "请输入有效的用户 UID。".into()),
    }
}
