mod rules;

use gpui_kit::{
    App, Context, Entity, Subscription, Window,
    assets::IconName,
    base::input::{Escape, InputEvent, InputState},
    component::{ActiveTheme, button::Button},
    div,
    prelude::*,
    rems,
};
use regex::Regex;
use ui_core::danmaku::RuleSync;

use crate::{
    CurrentSettings, Dismiss, SettingsView,
    preferences::{
        danmaku::{AREA_PRESETS, BLOCK_TYPES, Numeric, NumericSetting, Rule, RuleKind, Style},
    },
    ui::{
        Palette,
        page::icon_button,
        settings::{CONTROL_HEIGHT, inset_input, row_inset},
    },
};

use super::{
    Card,
    controls::choice,
    watching::{Detail, WatchRows},
};

const RULE_KINDS: [RuleKind; 3] = RuleKind::ALL;
const RULE_CHANGED: &str = "这条规则已更改，请重新选择。";
pub(super) const RULES_TITLE: &str = "屏蔽规则";
pub(super) const STYLE: &str = "弹幕样式";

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
    pub(super) fn danmaku_rows(&self, rows: &mut WatchRows, _palette: Palette, cx: &Context<Self>) {
        use crate::{Form, Control, Row, SettingsDetail};
        let prefs = &self.settings.danmaku;
        let defaults = Card::DanmakuDefaults;
        let filters = Card::DanmakuFilters;
        let mut form = Form::default();
        let show = |title| rows.matches(defaults, title);
        if show("默认开启弹幕") {
            form.toggle("默认开启弹幕", prefs.enabled, |s| &mut s.danmaku.enabled, cx);
        }
        if show(Numeric::Opacity.setting().label) {
            self.danmaku_number(&mut form, Numeric::Opacity, cx);
        }
        let area = Numeric::Area.setting();
        if show(area.label) {
            self.danmaku_choice(&mut form, area, AREA_PRESETS, "", cx);
        }
        if show("按类型显示") {
            let checks = BLOCK_TYPES
                .into_iter()
                .map(|(kind, label)| (label, !prefs.blocked.contains(&kind)))
                .collect();
            form.bind(
                Row::new("按类型显示", Control::Checks(checks)),
                cx,
                |view, index, window, cx| {
                    if let Some(&(kind, _)) = BLOCK_TYPES.get(index) {
                        view.edit_settings(window, cx, |s| {
                            let blocked = &mut s.danmaku.blocked;
                            if !blocked.remove(&kind) {
                                blocked.insert(kind);
                            }
                        });
                    }
                },
            );
        }
        let direct =
            !rows.query.is_empty() && ("弹幕渲染".contains(rows.query) || "自定义".contains(rows.query));
        if show(STYLE) {
            form.choice(STYLE, "", Style::PRESETS, prefs.style(), cx, |view, style, window, cx| {
                view.edit_settings(window, cx, |s| s.danmaku.set_style(style))
            });
            if !direct {
                rows.disclosure(&mut form, Detail::Danmaku, cx);
            }
        }
        let expanded = direct || rows.expanded(Detail::Danmaku, cx) && show(STYLE);
        for kind in [
            Numeric::WindowSize,
            Numeric::FullscreenSize,
            Numeric::Weight,
            Numeric::Outline,
            Numeric::LineHeight,
        ] {
            if expanded || !rows.query.is_empty() && kind.setting().label.contains(rows.query) {
                self.danmaku_number(&mut form, kind, cx);
            }
        }
        let motion = SettingsDetail::DanmakuMotion;
        if show(motion.title())
            || [
                Numeric::ScrollDuration.setting().label,
                Numeric::FixedDuration.setting().label,
                "固定滚动速度",
                "固定改滚动",
                "弹幕悬停操作",
            ]
            .into_iter()
            .any(show)
        {
            form.entry(motion, "时长、速度与悬停", cx);
        }
        rows.form(defaults, "danmaku-defaults", form);
        let mut form = Form::default();
        let cloud = Numeric::Cloud.setting();
        if rows.matches(filters, cloud.label) {
            let levels = cloud.minimum..=cloud.maximum;
            self.danmaku_choice(&mut form, cloud, levels, "等级越高，屏蔽的弹幕越多", cx);
        }
        if rows.matches(filters, "合并重复弹幕") {
            form.toggle("合并重复弹幕", prefs.merge, |s| &mut s.danmaku.merge, cx);
        }
        if rows.matches(filters, "避开人物") {
            form.toggle("避开人物", prefs.avoid_subjects, |s| &mut s.danmaku.avoid_subjects, cx);
        }
        if rows.matches(filters, RULES_TITLE) {
            let local = prefs.rules.len();
            let summary = match cx.global::<RuleSync>().rules.as_ref() {
                Some(rules) => format!("B 站 {} 条 · 本地 {local} 条", rules.data.rules.len()),
                None => format!("本地 {local} 条"),
            };
            form.entry(SettingsDetail::DanmakuRules, summary, cx);
        }
        rows.form(filters, "danmaku-filters", form);
    }

    fn danmaku_number(&self, form: &mut crate::Form, kind: Numeric, cx: &Context<Self>) {
        let setting = kind.setting();
        let value = setting.value(&self.settings.danmaku);
        form.step(
            setting.label,
            value,
            (setting.minimum, setting.maximum, setting.step),
            (setting.format)(value),
            cx,
            move |view, next, window, cx| {
                view.edit_settings(window, cx, |s| setting.set(&mut s.danmaku, next))
            },
        );
    }

    pub(super) fn motion_rows(&self, cx: &Context<Self>) -> crate::Form {
        let mut form = crate::Form::default();
        self.danmaku_number(&mut form, Numeric::ScrollDuration, cx);
        self.danmaku_number(&mut form, Numeric::FixedDuration, cx);
        let prefs = &self.settings.danmaku;
        form.toggle("固定滚动速度", prefs.fixed_speed, |s| &mut s.danmaku.fixed_speed, cx);
        form.toggle("固定改滚动", prefs.fixed_to_scroll, |s| &mut s.danmaku.fixed_to_scroll, cx);
        form.toggle("弹幕悬停操作", prefs.hover_actions, |s| &mut s.danmaku.hover_actions, cx);
        form
    }

    fn danmaku_choice(
        &self,
        form: &mut crate::Form,
        setting: NumericSetting,
        values: impl IntoIterator<Item = u16>,
        help: &'static str,
        cx: &Context<Self>,
    ) {
        let value = setting.value(&self.settings.danmaku);
        let format = setting.format;
        form.picker(
            setting.label,
            help,
            values.into_iter().map(|v| (v, format(v))),
            (value, format(value)),
            cx,
            move |view, next, window, cx| {
                view.edit_settings(window, cx, |s| setting.set(&mut s.danmaku, next))
            },
        );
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
