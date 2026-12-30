mod cloud;
mod rules;

use gpui_kit::{
    App, Context, Entity, Subscription, Window,
    assets::IconName,
    base::input::{Escape, InputEvent, InputState},
    component::{ActiveTheme, button::Button},
    div,
    prelude::*,
    rems, rgb,
};
use regex::Regex;
use ui_core::danmaku::RuleSync;

use crate::{
    CurrentSettings, Dismiss, SettingsView,
    preferences::{
        Settings,
        danmaku::{AREA_PRESETS, BLOCK_TYPES, Numeric, NumericSetting, Prefs, Rule, RuleKind, Style},
    },
    ui::{
        Palette, rem,
        page::icon_button,
        settings::{CONTROL_HEIGHT, hint, inset_input, row_inset},
    },
};

use super::{
    Card,
    controls::{
        CONTROL_WIDTH, Adjustment, Unit, choice, disclosure_row, editable_presets, multi_select,
        segmented, segmented_control, toggle_segment,
    },
    watching::{Detail, WatchRows},
};

const RULE_KINDS: [RuleKind; 3] = RuleKind::ALL;
const RULE_CHANGED: &str = "这条规则已更改，请重新选择。";
pub(super) const RULES_TITLE: &str = "屏蔽规则";
pub(super) const STYLE: &str = "弹幕样式";
pub(super) const SCROLL_SPEED: &str = "滚动速度";

struct RuleDraft {
    kind: RuleKind,
    input: Entity<InputState>,
    _input_events: Subscription,
}

impl RuleDraft {
    fn new(kind: RuleKind, text: String, window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder(rule_placeholder(kind));
            input.set_value(text, window, cx);
            input
        });
        let input_events =
            cx.subscribe_in(&input, window, |view, input, event, window, cx| match event {
                InputEvent::PressEnter { secondary: false, shift: false }
                    if !input.read(cx).is_composing() =>
                {
                    view.save_danmaku_rule(window, cx)
                }
                InputEvent::Change if view.danmaku_rule_editor.error.take().is_some() => cx.notify(),
                _ => {}
            });
        Self { kind, input, _input_events: input_events }
    }

    fn set_kind(&mut self, kind: RuleKind, window: &mut Window, cx: &mut App) {
        self.kind = kind;
        self.input.update(cx, |input, cx| {
            input.set_placeholder(rule_placeholder(kind), window, cx);
        });
    }

    fn parse(&self, rules: &[Rule], editing: usize, cx: &App) -> Result<Rule, String> {
        let rule = parse_rule(self.kind, self.input.read(cx).value().trim())?;
        if rules
            .iter()
            .enumerate()
            .any(|(index, existing)| index != editing && existing == &rule)
        {
            return Err("这条规则已存在。".into());
        }
        Ok(rule)
    }
}

struct RuleEdit {
    index: usize,
    original: Rule,
    draft: RuleDraft,
}

impl RuleEdit {
    fn is_current(&self, rules: &[Rule]) -> bool {
        rules.get(self.index) == Some(&self.original)
    }
}

#[derive(Default)]
pub(crate) struct RuleEditor {
    cloud: Option<rules::RuleList>,
    local: Option<rules::RuleList>,
    use_local: bool,
    edit: Option<RuleEdit>,
    error: Option<String>,
}

impl RuleEditor {
    fn list(&self) -> Option<&rules::RuleList> {
        if self.use_local {
            self.local.as_ref()
        } else {
            self.cloud.as_ref()
        }
    }

    fn list_mut(&mut self) -> Option<&mut rules::RuleList> {
        if self.use_local {
            self.local.as_mut()
        } else {
            self.cloud.as_mut()
        }
    }

    pub(crate) fn discard_stale(&mut self, rules: &[Rule]) {
        if self.edit.as_ref().is_some_and(|edit| !edit.is_current(rules)) {
            self.edit = None;
        }
    }
}

impl SettingsView {
    pub(super) fn danmaku_rows(&self, rows: &mut WatchRows, palette: Palette, cx: &Context<Self>) {
        let prefs = &self.settings.danmaku;
        let toggle =
            |card, id, label, enabled, field| self.danmaku_toggle(card, id, label, enabled, field, cx);
        let number = |card, kind, id| self.danmaku_number(card, kind, id, cx);
        let defaults = Card::DanmakuDefaults;
        let filters = Card::DanmakuFilters;
        if let Some(reset) = self.danmaku_group_reset(false, cx) {
            rows.resets.push((defaults, reset));
        }
        let area = Numeric::Area.setting();
        rows.extend(
            [
                toggle(
                    defaults,
                    "danmaku-default-enabled",
                    "默认开启弹幕",
                    prefs.enabled,
                    |settings| &mut settings.danmaku.enabled,
                ),
                number(defaults, Numeric::Opacity, "danmaku-default-opacity"),
                (defaults, area.label, "", self.danmaku_area(area, cx).into_any_element()),
                (
                    defaults,
                    "按类型显示",
                    "",
                    self.danmaku_default_types(palette, cx).into_any_element(),
                ),
            ],
            cx,
        );
        let direct =
            !rows.query.is_empty() && ("弹幕渲染".contains(rows.query) || "自定义".contains(rows.query));
        let current = prefs.style();
        let presets = segmented(
            "danmaku-style",
            Style::PRESETS,
            current,
            |view, style, window, cx| {
                view.edit_settings(window, cx, |settings| settings.danmaku.set_style(style));
            },
            cx,
        );
        let custom = rows
            .toggle(Detail::Danmaku, cx)
            .when(!Style::PRESETS.iter().any(|&(style, _)| style == current), |button| {
                button.text_color(rgb(palette.accent))
            });
        let show_style = rows.matches(defaults, STYLE);
        let controls = show_style.then(|| editable_presets(presets, (!direct).then_some(custom)));
        let numbers = [
            (Numeric::WindowSize, "reset-danmaku-font-size"),
            (Numeric::FullscreenSize, "reset-danmaku-fullscreen-font-size"),
            (Numeric::Weight, "danmaku-font-weight"),
            (Numeric::Outline, "danmaku-outline"),
            (Numeric::LineHeight, "danmaku-line-height"),
        ];
        let expanded = direct || show_style && rows.expanded(Detail::Danmaku, cx);
        let visible = |kind: Numeric| {
            expanded || !rows.query.is_empty() && kind.setting().label.contains(rows.query)
        };
        let mut fields = Vec::new();
        for (kind, id) in numbers {
            if visible(kind) {
                let (_, label, _, control) = number(defaults, kind, id);
                fields.push((label, control));
            }
        }
        let details = (!fields.is_empty()).then(|| crate::ui::settings::grouped_controls(fields));
        if let Some(row) = disclosure_row(STYLE, controls, details, palette, cx) {
            rows.push(defaults, row.id(STYLE));
        }
        let motion = crate::SettingsDetail::DanmakuMotion;
        if rows.matches(defaults, motion.title())
            || self
                .motion_rows(cx)
                .iter()
                .any(|(_, label, _, _)| rows.matches(defaults, label))
        {
            rows.push(
                defaults,
                div()
                    .id(motion.title())
                    .child(motion.entry(hint("时长、速度与悬停", cx), cx)),
            );
        }
        let cloud = Numeric::Cloud.setting();
        let cloud_label = cloud.label;
        let cloud_scale = cloud::CloudScale {
            selected: cloud.value(prefs),
            palette,
            commit: Box::new(cx.listener(move |view, &level, window, cx| {
                if cloud.value(&view.settings.danmaku) != level {
                    view.edit_settings(window, cx, |settings| {
                        cloud.set(&mut settings.danmaku, level);
                    });
                }
            })),
        };
        rows.extend(
            [
                (
                    filters,
                    cloud_label,
                    "等级越高，屏蔽的弹幕越多",
                    cloud_scale.into_any_element(),
                ),
                toggle(
                    filters,
                    "danmaku-default-merge",
                    "合并重复弹幕",
                    prefs.merge,
                    |settings| &mut settings.danmaku.merge,
                ),
                toggle(
                    filters,
                    "danmaku-default-avoid-subjects",
                    "避开人物",
                    prefs.avoid_subjects,
                    |settings| &mut settings.danmaku.avoid_subjects,
                ),
            ],
            cx,
        );
        if rows.matches(filters, RULES_TITLE) {
            let local = prefs.rules.len();
            let summary = hint(
                match cx.global::<RuleSync>().rules.as_ref() {
                    Some(rules) => format!("B 站 {} 条 · 本地 {local} 条", rules.data.rules.len()),
                    None => format!("本地 {local} 条"),
                },
                cx,
            );
            let entry = crate::SettingsDetail::DanmakuRules.entry(summary, cx);
            rows.push(filters, div().id("manage-danmaku-rules").child(entry));
        }
    }

    pub(super) fn danmaku_group_reset(&self, motion: bool, cx: &Context<Self>) -> Option<Button> {
        let saved = &self.settings.danmaku;
        let defaults = Prefs::default();
        let (label, changed) = if motion {
            (
                "恢复默认弹幕速度与时长",
                saved.scroll_duration != defaults.scroll_duration
                    || saved.fixed_duration != defaults.fixed_duration,
            )
        } else {
            (
                "恢复默认弹幕样式和不透明度",
                saved.style() != defaults.style() || saved.opacity != defaults.opacity,
            )
        };
        changed.then(|| {
            crate::controls::group_reset(label).on_click(cx.listener(move |view, _, window, cx| {
                view.edit_settings(window, cx, |s| {
                    if motion {
                        s.danmaku.scroll_duration = defaults.scroll_duration;
                        s.danmaku.fixed_duration = defaults.fixed_duration;
                    } else {
                        s.danmaku.set_style(defaults.style());
                        s.danmaku.opacity = defaults.opacity;
                    }
                });
            }))
        })
    }

    fn danmaku_toggle(
        &self,
        card: Card,
        id: &'static str,
        label: &'static str,
        enabled: bool,
        field: fn(&mut Settings) -> &mut bool,
        cx: &Context<Self>,
    ) -> crate::watching::Row {
        (
            card,
            label,
            "",
            self.settings_toggle(id, label, enabled, field, cx).into_any_element(),
        )
    }
    fn danmaku_number(
        &self,
        card: Card,
        kind: Numeric,
        id: &'static str,
        cx: &Context<Self>,
    ) -> crate::watching::Row {
        let setting = kind.setting();
        let value = setting.value(&self.settings.danmaku);
        let speed = kind == Numeric::ScrollDuration;
        let label = if speed { SCROLL_SPEED } else { setting.label };
        let control = Adjustment {
            id,
            label,
            value,
            range: (setting.minimum, setting.maximum, setting.step),
            unit: Unit::Danmaku(kind),
        }
        .control(
            move |view, next, window, cx| {
                if setting.value(&view.settings.danmaku) != next {
                    view.edit_settings(window, cx, |settings| setting.set(&mut settings.danmaku, next));
                }
            },
            cx,
        );
        (
            card,
            label,
            if speed {
                "默认 1× 为 7 秒滚过屏幕"
            } else {
                ""
            },
            control.into_any_element(),
        )
    }
    pub(super) fn motion_rows(&self, cx: &Context<Self>) -> Vec<crate::watching::Row> {
        let prefs = &self.settings.danmaku;
        let defaults = Card::DanmakuDefaults;
        let toggle =
            |card, id, label, enabled, field| self.danmaku_toggle(card, id, label, enabled, field, cx);
        let toggles = [
            toggle(
                defaults,
                "danmaku-fixed-speed",
                "固定滚动速度",
                prefs.fixed_speed,
                |settings| &mut settings.danmaku.fixed_speed,
            ),
            toggle(
                defaults,
                "danmaku-fixed-to-scroll",
                "固定改滚动",
                prefs.fixed_to_scroll,
                |settings| &mut settings.danmaku.fixed_to_scroll,
            ),
            toggle(
                defaults,
                "danmaku-hover-actions",
                "弹幕悬停操作",
                prefs.hover_actions,
                |settings| &mut settings.danmaku.hover_actions,
            ),
        ];
        let mut rows = vec![
            self.danmaku_number(defaults, Numeric::ScrollDuration, "reset-danmaku-scroll-speed", cx),
            self.danmaku_number(defaults, Numeric::FixedDuration, "danmaku-fixed-duration", cx),
        ];
        rows.extend(toggles);
        rows
    }

    fn danmaku_area(&self, setting: NumericSetting, cx: &Context<Self>) -> gpui_kit::Div {
        let value = setting.value(&self.settings.danmaku);
        let selected = AREA_PRESETS.iter().position(|&area| area == value);
        let custom = selected.is_none().then(|| hint((setting.format)(value), cx));
        let presets = segmented_control(
            "danmaku-default-area",
            AREA_PRESETS.map(|area| {
                if area == setting.maximum {
                    "全部".to_owned()
                } else {
                    (setting.format)(area)
                }
            }),
            selected,
            false,
            cx.listener(move |view, &index: &usize, window, cx| {
                if Some(index) != selected {
                    view.edit_settings(window, cx, |settings| {
                        setting.set(&mut settings.danmaku, AREA_PRESETS[index]);
                    });
                }
            }),
            cx,
        );
        div()
            .flex()
            .items_center()
            .gap_2()
            .max_w_full()
            .children(custom)
            .child(presets.w(CONTROL_WIDTH))
    }

    fn danmaku_default_types(&self, palette: Palette, cx: &Context<Self>) -> impl IntoElement {
        let blocked = &self.settings.danmaku.blocked;
        multi_select(
            BLOCK_TYPES.map(|(kind, label)| {
                let shown = !blocked.contains(&kind);
                toggle_segment(
                    ("danmaku-default-type", kind as usize),
                    label,
                    format!("显示{label}弹幕"),
                    shown,
                    palette,
                    cx,
                )
                .configure(|button| {
                    button.on_click(cx.listener(move |view, _, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            let blocked = &mut settings.danmaku.blocked;
                            if !blocked.remove(&kind) {
                                blocked.insert(kind);
                            }
                        });
                    }))
                })
            }),
            cx,
        )
        .w(rem(296.))
        .id("danmaku-default-types")
    }

    fn local_rule_edit(&self, edit: &RuleEdit, cx: &Context<Self>) -> impl IntoElement + use<> {
        let index = edit.index;
        let row = row_inset().flex().items_center().gap_2();
        let actions = div().flex().flex_none().gap_1();
        let draft = &edit.draft;
        row.id(("danmaku-rule-edit", index))
            .on_action(cx.listener(|view, _: &Escape, _, cx| {
                view.cancel_danmaku_rule(cx);
            }))
            .on_action(cx.listener(|view, _: &Dismiss, _, cx| {
                view.cancel_danmaku_rule(cx);
            }))
            .bg(cx.theme().ring.alpha(0.05))
            .child(
                div().w(RULE_KIND_WIDTH).flex_none().child(
                    choice(
                        "edit-danmaku-rule-kind",
                        "编辑规则类型",
                        RULE_KINDS.map(|kind| (kind, kind.label())),
                        (draft.kind, draft.kind.label()),
                        |view, kind, window, cx| {
                            if let Some(edit) = &mut view.danmaku_rule_editor.edit {
                                edit.draft.set_kind(kind, window, cx);
                                cx.notify();
                            }
                        },
                        cx,
                    )
                    .dropdown(RULE_KIND_WIDTH),
                ),
            )
            .child(
                inset_input(&draft.input, cx)
                    .flex_1()
                    .min_w_0()
                    .aria_label("编辑规则内容")
                    .accessibility_id("danmaku-rule-edit-content")
                    .when(draft.kind != RuleKind::Keyword, |input| {
                        input.font_family(cx.theme().mono_font_family.clone())
                    }),
            )
            .child(
                actions
                    .child(rule_icon("save-danmaku-rule", IconName::Check, "保存规则").on_click(
                        cx.listener(|view, _, window, cx| {
                            view.save_danmaku_rule(window, cx);
                        }),
                    ))
                    .child(rule_icon("cancel-danmaku-rule", IconName::X, "取消编辑").on_click(
                        cx.listener(|view, _, _, cx| {
                            view.cancel_danmaku_rule(cx);
                        }),
                    )),
            )
    }

    fn open_danmaku_rule(
        &mut self,
        index: usize,
        rule: &Rule,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cx.global::<CurrentSettings>().0.danmaku.rules.get(index) != Some(rule) {
            self.rule_error(RULE_CHANGED, cx);
            return;
        }
        let (kind, text) = rule.parts();
        let draft = RuleDraft::new(kind, text.into_owned(), window, cx);
        draft.input.update(cx, |input, cx| input.focus(window, cx));
        self.danmaku_rule_editor.error = None;
        self.danmaku_rule_editor.edit = Some(RuleEdit { index, original: rule.clone(), draft });
        cx.notify();
    }

    fn rule_error(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.danmaku_rule_editor.error = Some(message.into());
        cx.notify();
    }

    pub(super) fn cancel_danmaku_rule(&mut self, cx: &mut Context<Self>) {
        self.danmaku_rule_editor.error = None;
        self.danmaku_rule_editor.edit = None;
        cx.notify();
    }

    fn add_local_rule(
        &mut self,
        rule: Rule,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if cx.global::<CurrentSettings>().0.danmaku.rules.contains(&rule) {
            return Err("这条规则已存在。".into());
        }
        self.try_edit_settings(window, cx, |settings| settings.danmaku.rules.push(rule))?;
        self.danmaku_rule_editor.error = None;
        cx.notify();
        Ok(())
    }

    fn save_danmaku_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &self.danmaku_rule_editor.edit else {
            return;
        };
        let rules = &cx.global::<CurrentSettings>().0.danmaku.rules;
        if !edit.is_current(rules) {
            self.cancel_danmaku_rule(cx);
            self.rule_error(RULE_CHANGED, cx);
            return;
        }
        let index = edit.index;
        let result = edit.draft.parse(rules, index, cx).and_then(|rule| {
            self.try_edit_settings(window, cx, |settings| settings.danmaku.rules[index] = rule)
        });
        match result {
            Ok(()) => self.cancel_danmaku_rule(cx),
            Err(error) => self.rule_error(error, cx),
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
            self.rule_error(RULE_CHANGED, cx);
            return;
        }
        self.danmaku_rule_editor.error = None;
        self.danmaku_rule_editor.discard_stale(rules);
        if let Err(error) = self.try_edit_settings(window, cx, |settings| {
            settings.danmaku.rules.remove(index);
        }) {
            self.rule_error(error, cx);
            return;
        }
        if let Some(edit) = &mut self.danmaku_rule_editor.edit {
            match edit.index.cmp(&index) {
                std::cmp::Ordering::Equal => self.danmaku_rule_editor.edit = None,
                std::cmp::Ordering::Greater => edit.index -= 1,
                std::cmp::Ordering::Less => {}
            }
        }
        cx.notify();
    }
}

const RULE_KIND_WIDTH: gpui_kit::Rems = rems(6.5);

fn rule_icon(id: &'static str, icon: IconName, label: &'static str) -> Button {
    icon_button(id, icon, label).w(CONTROL_HEIGHT).h(CONTROL_HEIGHT)
}

fn rule_placeholder(kind: RuleKind) -> &'static str {
    match kind {
        RuleKind::Keyword => "输入关键词，按 Enter 提交…",
        RuleKind::Regex => "输入正则，如 ^剧透.*",
        RuleKind::User => "输入纯数字 UID",
    }
}

fn parse_rule(kind: RuleKind, text: &str) -> Result<Rule, String> {
    let rule = kind.draft(text)?;
    if let Rule::Regex(pattern) = &rule {
        Regex::new(pattern).map_err(|error| format!("正则表达式无效。{error}"))?;
    }
    Ok(rule)
}
