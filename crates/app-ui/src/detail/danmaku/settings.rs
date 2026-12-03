use std::num::NonZeroU64;

use gpui_kit::{
    Context, Div, Entity, Window,
    base::input::InputState,
    component::{Disableable, input::Input},
    div,
    prelude::*,
    px, rgb,
};
use regex::Regex;

use crate::{
    detail::DetailView,
    preferences::danmaku::{BlockType, Prefs, Rule, RuleKind},
};

use super::panel::panel_button;

const BLOCK_TYPES: [(BlockType, &str); 5] = [
    (BlockType::Scroll, "滚动"),
    (BlockType::Top, "顶部"),
    (BlockType::Bottom, "底部"),
    (BlockType::Colored, "彩色"),
    (BlockType::Advanced, "高级"),
];

const RULE_KINDS: [(RuleKind, &str); 3] = [
    (RuleKind::Keyword, "关键词"),
    (RuleKind::Regex, "正则表达式"),
    (RuleKind::User, "用户 UID"),
];

pub(super) struct RuleEditor {
    index: Option<usize>,
    kind: RuleKind,
    input: Entity<InputState>,
    error: Option<String>,
}

struct NumericSetting {
    label: &'static str,
    value: u16,
    minimum: u16,
    maximum: u16,
    step: u16,
    format: fn(u16) -> String,
    field: fn(&mut Prefs) -> &mut u16,
}

impl DetailView {
    pub(in crate::detail) fn clear_danmaku_rule_editor(&mut self) {
        self.danmaku.rule_editor = None;
    }

    pub(super) fn render_danmaku_settings(
        &self,
        editor: Option<&RuleEditor>,
        cx: &Context<Self>,
    ) -> Div {
        let prefs = &self.danmaku.prefs;
        let toggles: [(&str, bool, fn(&mut Prefs) -> &mut bool); 6] = [
            ("合并重复弹幕", prefs.merge, |prefs| &mut prefs.merge),
            ("海量弹幕", prefs.massive, |prefs| &mut prefs.massive),
            ("固定改滚动", prefs.fixed_to_scroll, |prefs| {
                &mut prefs.fixed_to_scroll
            }),
            ("固定滚动速度", prefs.fixed_speed, |prefs| {
                &mut prefs.fixed_speed
            }),
            ("稳定滚动弹幕字形", prefs.stable_glyphs, |prefs| {
                &mut prefs.stable_glyphs
            }),
            ("弹幕悬停操作", prefs.hover_actions, |prefs| {
                &mut prefs.hover_actions
            }),
        ];
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().flex().flex_wrap().gap_2().children(toggles.map(
                |(label, enabled, field)| {
                    crate::ui::chip(label, label, enabled, self.palette).on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.edit_danmaku_preferences(cx, |prefs| *field(prefs) = !enabled);
                        },
                    ))
                },
            )))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        crate::ui::chip(
                            "danmaku-avoid-subjects",
                            "弹幕避开人物",
                            prefs.avoid_subjects,
                            self.palette,
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.edit_danmaku_preferences(cx, |prefs| {
                                prefs.avoid_subjects = !prefs.avoid_subjects;
                            });
                        })),
                    )
                    .children(prefs.avoid_subjects.then(|| {
                        let status = if self.cached.is_some() {
                            "缓存视频没有人物蒙版"
                        } else if !prefs.enabled {
                            "开启弹幕后应用人物蒙版"
                        } else {
                            self.danmaku.mask.status(self.danmaku_position())
                        };
                        div()
                            .text_sm()
                            .text_color(rgb(self.palette.muted))
                            .child(status)
                    })),
            )
            .child(
                div().flex().flex_wrap().gap_2().children(
                    numeric_settings(prefs).map(|setting| self.danmaku_setting(setting, cx)),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(div().text_sm().child("按类型屏蔽"))
                    .children(BLOCK_TYPES.map(|(kind, label)| {
                        let blocked = prefs.blocked.contains(&kind);
                        crate::ui::chip(
                            ("block-danmaku", kind as usize),
                            label,
                            blocked,
                            self.palette,
                        )
                        .accessibility_label(format!("屏蔽{label}弹幕"))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit_danmaku_preferences(cx, |prefs| {
                                if blocked {
                                    prefs.blocked.remove(&kind);
                                } else {
                                    prefs.blocked.insert(kind);
                                }
                            });
                        }))
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(div().text_sm().child("弹幕屏蔽规则"))
                    .child(
                        panel_button("add-danmaku-rule", "添加规则").on_click(cx.listener(
                            |view, _, window, cx| {
                                view.edit_danmaku_rule(None, window, cx);
                            },
                        )),
                    ),
            )
            .children(
                prefs
                    .rules
                    .iter()
                    .enumerate()
                    .map(|(index, rule)| self.rule_row(index, rule, cx)),
            )
            .children(editor.map(|editor| self.rule_editor(editor, cx)))
    }

    fn danmaku_setting(&self, setting: NumericSetting, cx: &Context<Self>) -> Div {
        let NumericSetting {
            label,
            value,
            minimum,
            maximum,
            step,
            format,
            field,
        } = setting;
        let adjust = |index, symbol, action, next| {
            panel_button((label, index), symbol)
                .disabled(value == next)
                .accessibility_label(format!("{action}{label}"))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit_danmaku_preferences(cx, |prefs| *field(prefs) = next)
                }))
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .w(px(255.))
            .max_w_full()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(rgb(self.palette.surface))
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .text_color(rgb(self.palette.muted))
                    .child(label),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(adjust(
                        0_usize,
                        "−",
                        "减小",
                        value.saturating_sub(step).max(minimum),
                    ))
                    .child(
                        div()
                            .min_w(px(45.))
                            .text_center()
                            .text_sm()
                            .font_features(crate::ui::tabular_numbers())
                            .child(format(value)),
                    )
                    .child(adjust(
                        1_usize,
                        "+",
                        "增大",
                        value.saturating_add(step).min(maximum),
                    )),
            )
    }

    fn rule_row(&self, index: usize, rule: &Rule, cx: &Context<Self>) -> Div {
        let (kind, text) = rule_parts(rule);
        let kind = RULE_KINDS
            .iter()
            .find_map(|(value, label)| (*value == kind).then_some(*label))
            .unwrap_or_default();
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_sm()
            .child(
                div()
                    .flex_none()
                    .text_color(rgb(self.palette.muted))
                    .child(kind),
            )
            .child(div().flex_1().min_w_0().truncate().child(text))
            .child(
                panel_button(("edit-danmaku-rule", index), "编辑").on_click(cx.listener(
                    move |view, _, window, cx| {
                        view.edit_danmaku_rule(Some(index), window, cx);
                    },
                )),
            )
            .child(
                panel_button(("remove-danmaku-rule", index), "删除").on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.danmaku.rule_editor = None;
                        view.edit_danmaku_preferences(cx, |prefs| {
                            if index < prefs.rules.len() {
                                prefs.rules.remove(index);
                            }
                        });
                        cx.notify();
                    },
                )),
            )
    }

    fn rule_editor(&self, editor: &RuleEditor, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .children(RULE_KINDS.map(|(kind, label)| {
                        crate::ui::chip(
                            ("danmaku-rule-kind", kind as usize),
                            label,
                            editor.kind == kind,
                            self.palette,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Some(editor) = &mut view.danmaku.rule_editor {
                                editor.kind = kind;
                                editor.error = None;
                            }
                            cx.notify();
                        }))
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Input::new(&editor.input)
                            .flex_1()
                            .min_w_0()
                            .accessibility_id("danmaku-rule-content"),
                    )
                    .child(
                        panel_button("save-danmaku-rule", "保存规则")
                            .on_click(cx.listener(|view, _, _, cx| view.save_danmaku_rule(cx))),
                    )
                    .child(
                        panel_button("cancel-danmaku-rule", "取消").on_click(cx.listener(
                            |view, _, _, cx| {
                                view.danmaku.rule_editor = None;
                                cx.notify();
                            },
                        )),
                    ),
            )
            .children(editor.error.as_ref().map(|error| {
                div()
                    .text_sm()
                    .text_color(rgb(self.palette.accent))
                    .child(error.clone())
            }))
    }

    fn edit_danmaku_rule(
        &mut self,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (kind, text) = index
            .and_then(|index| self.danmaku.prefs.rules.get(index))
            .map_or((RuleKind::Keyword, String::new()), rule_parts);
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("输入规则内容");
            input.set_value(text, window, cx);
            input
        });
        self.danmaku.rule_editor = Some(RuleEditor {
            index,
            kind,
            input,
            error: None,
        });
        cx.notify();
    }

    fn save_danmaku_rule(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.danmaku.rule_editor else {
            return;
        };
        let value = editor.input.read(cx).value();
        let rule = match parse_rule(editor.kind, value.trim()) {
            Ok(rule) => rule,
            Err(error) => {
                editor.error = Some(error);
                cx.notify();
                return;
            }
        };
        let index = editor.index;
        if self
            .danmaku
            .prefs
            .rules
            .iter()
            .enumerate()
            .any(|(current, existing)| Some(current) != index && existing == &rule)
        {
            editor.error = Some("这条规则已存在。".into());
            cx.notify();
            return;
        }
        self.danmaku.rule_editor = None;
        self.edit_danmaku_preferences(cx, |prefs| {
            match index.and_then(|index| prefs.rules.get_mut(index)) {
                Some(existing) => *existing = rule,
                None => prefs.rules.push(rule),
            }
        });
        cx.notify();
    }
}

fn numeric_settings(prefs: &Prefs) -> [NumericSetting; 10] {
    [
        NumericSetting {
            label: "普通字号",
            value: prefs.font_size,
            minimum: 8,
            maximum: 60,
            step: 1,
            format: |v| format!("{v} px"),
            field: |prefs| &mut prefs.font_size,
        },
        NumericSetting {
            label: "全屏字号",
            value: prefs.fullscreen_font_size,
            minimum: 8,
            maximum: 60,
            step: 1,
            format: |v| format!("{v} px"),
            field: |prefs| &mut prefs.fullscreen_font_size,
        },
        NumericSetting {
            label: "字重",
            value: prefs.font_weight,
            minimum: 100,
            maximum: 900,
            step: 100,
            format: |v| v.to_string(),
            field: |prefs| &mut prefs.font_weight,
        },
        NumericSetting {
            label: "描边",
            value: prefs.outline,
            minimum: 0,
            maximum: 50,
            step: 5,
            format: |v| format!("{:.1} px", f32::from(v) / 10.),
            field: |prefs| &mut prefs.outline,
        },
        NumericSetting {
            label: "行高",
            value: prefs.line_height,
            minimum: 10,
            maximum: 30,
            step: 1,
            format: |v| format!("{:.1}×", f32::from(v) / 10.),
            field: |prefs| &mut prefs.line_height,
        },
        NumericSetting {
            label: "不透明度",
            value: prefs.opacity,
            minimum: 0,
            maximum: 100,
            step: 5,
            format: |v| format!("{v}%"),
            field: |prefs| &mut prefs.opacity,
        },
        NumericSetting {
            label: "显示区域",
            value: prefs.area,
            minimum: 10,
            maximum: 100,
            step: 10,
            format: |v| format!("{v}%"),
            field: |prefs| &mut prefs.area,
        },
        NumericSetting {
            label: "滚动弹幕时长",
            value: prefs.scroll_duration,
            minimum: 10,
            maximum: 200,
            step: 5,
            format: |v| format!("{:.1} 秒", f32::from(v) / 10.),
            field: |prefs| &mut prefs.scroll_duration,
        },
        NumericSetting {
            label: "静态弹幕时长",
            value: prefs.fixed_duration,
            minimum: 10,
            maximum: 200,
            step: 5,
            format: |v| format!("{:.1} 秒", f32::from(v) / 10.),
            field: |prefs| &mut prefs.fixed_duration,
        },
        NumericSetting {
            label: "智能云屏蔽",
            value: prefs.cloud_level,
            minimum: 0,
            maximum: 11,
            step: 1,
            format: |v| format!("{v} 级"),
            field: |prefs| &mut prefs.cloud_level,
        },
    ]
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
