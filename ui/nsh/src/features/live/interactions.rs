use std::{num::NonZeroU64, sync::Arc};

use app_core::live_interaction::{MedalDisplayOption, ReportReason, ShieldEdit, ShieldUser};
use nsh_client::{
    live::{self, MedalListState},
    live_chat::{self, Row, ShieldRules},
};
use nsh_core::{SubmitBehavior, element::input};

use super::*;
use crate::kit::{
    controls::{ButtonVariant, button, pill_button},
    sheet::{SheetConfig, adaptive_sheet, option_row, sheet_key, sheet_row},
};
use crate::tokens::TypeScale;

#[derive(Clone, Copy)]
pub(super) struct Interactions {
    pub shields: Signal<ShieldRules>,
    pub shields_version: Signal<u64>,
    pub shields_loading: Signal<bool>,
    pub shields_error: Signal<Option<String>>,
    pub shield_writing: Signal<bool>,
    pub shield_input: Signal<String>,
    pub shield_input_error: Signal<Option<String>>,
    pub shield_focus: Signal<usize>,
    shield_read: Task,
    pub selected_row: Signal<Option<Arc<Row>>>,
    pub message_focus: Signal<usize>,
    pub report_reason: Signal<Option<ReportReason>>,
    pub report_focus: Signal<usize>,
    pub reporting: Signal<bool>,
    pub report_error: Signal<Option<String>>,
    pub medals: Signal<MedalListState>,
    pub medals_loading: Signal<bool>,
    pub medals_loading_more: Signal<bool>,
    pub medals_error: Signal<Option<String>>,
    pub medals_writing: Signal<bool>,
    pub auto_wear: Signal<bool>,
    auto_wear_attempted: Stored<bool>,
    medal_read: Task,
    medal_display_read: Task,
    medal_auto: Task,
}

impl Interactions {
    pub fn new() -> Self {
        Self {
            shields: signal(ShieldRules::default()),
            shields_version: signal(0),
            shields_loading: signal(false),
            shields_error: signal(None),
            shield_writing: signal(false),
            shield_input: signal(String::new()),
            shield_input_error: signal(None),
            shield_focus: signal(0),
            shield_read: Task::new(),
            selected_row: signal(None),
            message_focus: signal(0),
            report_reason: signal(None),
            report_focus: signal(0),
            reporting: signal(false),
            report_error: signal(None),
            medals: signal(MedalListState::default()),
            medals_loading: signal(false),
            medals_loading_more: signal(false),
            medals_error: signal(None),
            medals_writing: signal(false),
            auto_wear: signal(live::auto_wear_enabled()),
            auto_wear_attempted: stored(false),
            medal_read: Task::new(),
            medal_display_read: Task::new(),
            medal_auto: Task::new(),
        }
    }

    pub fn reset(self) {
        for task in [
            self.shield_read,
            self.medal_read,
            self.medal_display_read,
            self.medal_auto,
        ] {
            task.cancel();
        }
        self.shields.set(ShieldRules::default());
        self.shields_version.update(|v| *v = v.wrapping_add(1));
        self.shields_loading.set(false);
        self.shields_error.set(None);
        self.shield_writing.set(false);
        self.shield_input.set(String::new());
        self.shield_input_error.set(None);
        self.shield_focus.set(0);
        self.selected_row.set(None);
        self.message_focus.set(0);
        self.report_reason.set(None);
        self.report_focus.set(0);
        self.reporting.set(false);
        self.report_error.set(None);
        self.medals.set(MedalListState::default());
        self.medals_loading.set(false);
        self.medals_loading_more.set(false);
        self.medals_error.set(None);
        self.medals_writing.set(false);
        self.auto_wear_attempted.replace(false);
    }

    pub fn sync_shields(self, shell: Shell, room: NonZeroU64, on_updated: impl Fn() + 'static) {
        self.shields_loading.set(true);
        self.shields_error.set(None);
        shell.load(
            self.shield_read,
            Priority::Background,
            move |app| live_chat::shields(app, room),
            move |result| {
                self.shields_loading.set(false);
                match result {
                    Ok(rules) => {
                        self.shields.set(rules);
                        self.shields_version.update(|v| *v = v.wrapping_add(1));
                        on_updated();
                    }
                    Err(e) => {
                        self.shields_error.set(Some(describe(&e)));
                    }
                }
            },
        );
    }

    pub fn edit_shield(self, r: Room, edit: ShieldEdit, clear_input_if: Option<String>) {
        if self.shield_writing.get_untracked() {
            return;
        }
        if self.shields.with_untracked(|s| s.is_duplicate(&edit)) {
            let msg = "已存在相同的屏蔽规则".to_owned();
            if clear_input_if.is_some() {
                self.shield_input_error.set(Some(msg));
            } else {
                r.notify(msg);
            }
            return;
        }
        self.shield_input_error.set(None);
        let room = r.chat.room.get_untracked();
        let actor = r.chat.actor.get_untracked();
        let feedback = match &edit {
            ShieldEdit::AddKeyword(_) => "已添加屏蔽词",
            ShieldEdit::RemoveKeyword(_) => "已移除屏蔽词",
            ShieldEdit::AddUser(_) => "已屏蔽该用户",
            ShieldEdit::RemoveUser(_) => "已取消屏蔽用户",
        };
        if let (Some(room), Some(actor)) = (room, actor) {
            self.shield_writing.set(true);
            let submitted = edit.clone();
            let generation = r.chat.generation_id();
            let client = r.shell.client.get();
            r.chat.spawn_write(async move {
                let result = client
                    .write(move |app| live_chat::edit_shield(app, room, actor, &submitted))
                    .await;
                if r.chat.generation_id() != generation {
                    return;
                }
                self.shield_writing.set(false);
                match result {
                    Ok(updated) => {
                        self.shields.update(|rules| {
                            rules.apply(&edit, updated);
                        });
                        self.shields_version.update(|v| *v = v.wrapping_add(1));
                        r.chat.filter_retained();
                        if clear_input_if
                            .is_some_and(|v| self.shield_input.get_untracked().trim() == v)
                        {
                            self.shield_input.set(String::new());
                        }
                        r.notify(feedback.into());
                    }
                    Err(e) => {
                        let msg = describe(&e);
                        self.shield_input_error.set(Some(msg.clone()));
                        r.notify(msg);
                    }
                }
            });
        } else {
            self.shields.update(|rules| {
                rules.apply(&edit, None);
            });
            self.shields_version.update(|v| *v = v.wrapping_add(1));
            r.chat.filter_retained();
            if clear_input_if.is_some_and(|v| self.shield_input.get_untracked().trim() == v) {
                self.shield_input.set(String::new());
            }
            let local_msg = match &edit {
                ShieldEdit::AddKeyword(_) | ShieldEdit::AddUser(_) => "已本地屏蔽（仅本场生效）",
                ShieldEdit::RemoveKeyword(_) | ShieldEdit::RemoveUser(_) => "已移除本地屏蔽",
            };
            r.notify(local_msg.into());
        }
    }

    pub fn submit_shield_input(self, r: Room, as_user: bool) {
        let value = self.shield_input.get_untracked().trim().to_owned();
        if value.is_empty() {
            self.shield_input_error
                .set(Some("请输入要屏蔽的内容".into()));
            return;
        }
        let edit = if as_user {
            let Ok(uid) = value.parse::<NonZeroU64>() else {
                self.shield_input_error
                    .set(Some("请输入有效的用户 UID".into()));
                return;
            };
            ShieldEdit::AddUser(ShieldUser {
                uid,
                name: String::new(),
            })
        } else {
            ShieldEdit::AddKeyword(value.clone())
        };
        self.edit_shield(r, edit, Some(value));
    }

    pub fn open_message_actions(self, r: Room, row: Arc<Row>) {
        self.selected_row.set(Some(row));
        self.message_focus.set(0);
        self.report_reason.set(None);
        self.report_error.set(None);
        r.set_overlay(LiveOverlay::MessageActions);
    }

    pub fn open_report(self, r: Room) {
        if r.shell.tv {
            return;
        }
        let Some(row) = self.selected_row.get_untracked() else {
            return;
        };
        if row.report.is_none() {
            r.notify("该弹幕缺少举报凭据".into());
            return;
        }
        if r.chat.actor.get_untracked().is_none() {
            r.notify("登录主账号后可举报弹幕".into());
            return;
        }
        self.report_reason.set(Some(ReportReason::ALL[0]));
        self.report_focus.set(0);
        self.report_error.set(None);
        r.set_overlay(LiveOverlay::ReportDanmaku);
    }

    pub fn submit_report(self, r: Room) {
        if self.reporting.get_untracked() {
            return;
        }
        let (Some(room), Some(actor), Some(reason), Some((key, raw))) = (
            r.chat.room.get_untracked(),
            r.chat.actor.get_untracked(),
            self.report_reason.get_untracked(),
            self.selected_row
                .get_untracked()
                .and_then(|row| Some((row.key, row.report.clone()?))),
        ) else {
            self.report_error
                .set(Some("无法提交举报，请检查登录状态和举报理由".into()));
            return;
        };
        self.reporting.set(true);
        self.report_error.set(None);
        let generation = r.chat.generation_id();
        let client = r.shell.client.get();
        r.chat.spawn_write(async move {
            let result = client
                .write(move |app| live_chat::report(app, room, actor, &raw, reason))
                .await;
            if r.chat.generation_id() != generation {
                return;
            }
            self.reporting.set(false);
            let current = r.overlay.get_untracked() == LiveOverlay::ReportDanmaku
                && self
                    .selected_row
                    .with_untracked(|row| row.as_ref().is_some_and(|row| row.key == key));
            match result {
                Ok(()) => {
                    if current {
                        self.selected_row.set(None);
                        self.report_reason.set(None);
                        r.set_overlay(LiveOverlay::None);
                    }
                    r.notify("举报已提交".into());
                }
                Err(e) if current => self.report_error.set(Some(describe(&e))),
                Err(e) => r.notify(describe(&e)),
            }
        });
    }

    pub fn open_medals(self, r: Room) {
        if r.shell.tv {
            return;
        }
        self.medals_error.set(None);
        r.set_overlay(LiveOverlay::Medals);
        self.load_medals(r, 1);
        self.load_medal_display(r);
    }

    pub fn load_medals(self, r: Room, page: u32) {
        let Some(room) = r.chat.room.get_untracked() else {
            self.medals_error.set(Some("直播间尚未就绪".into()));
            return;
        };
        if r.chat.actor.get_untracked().is_none() {
            self.medals_error
                .set(Some("登录主账号后可管理粉丝勋章".into()));
            return;
        }
        let anchor = r.chat.anchor_uid();
        if page <= 1 {
            self.medals_loading.set(true);
        } else {
            self.medals_loading_more.set(true);
        }
        self.medals_error.set(None);
        r.shell.load(
            self.medal_read,
            Priority::Background,
            move |app| live::medals(app, room, anchor, page),
            move |result| {
                self.medals_loading.set(false);
                self.medals_loading_more.set(false);
                match result {
                    Ok(data) => {
                        self.medals.update(|state| state.apply_page(page, data));
                    }
                    Err(e) => {
                        self.medals_error.set(Some(describe(&e)));
                    }
                }
            },
        );
    }

    pub fn load_medal_display(self, r: Room) {
        let Some(room) = r.chat.room.get_untracked() else {
            return;
        };
        if r.chat.actor.get_untracked().is_none() {
            return;
        }
        r.shell.load(
            self.medal_display_read,
            Priority::Background,
            move |app| live::medal_display(app, room),
            move |result| {
                if let Ok(display) = result {
                    self.medals.update(|state| state.display = Some(display));
                }
            },
        );
    }

    pub fn wear_medal(self, r: Room, medal: Option<NonZeroU64>) {
        if self.medals_writing.get_untracked() {
            return;
        }
        let (Some(room), Some(actor)) = (r.chat.room.get_untracked(), r.chat.actor.get_untracked())
        else {
            r.notify("登录主账号后可佩戴粉丝勋章".into());
            return;
        };
        self.auto_wear_attempted.replace(true);
        self.medals_writing.set(true);
        self.medals_error.set(None);
        let generation = r.chat.generation_id();
        let client = r.shell.client.get();
        r.chat.spawn_write(async move {
            let result = client
                .write(move |app| live::wear_medal(app, room, actor, medal))
                .await;
            if r.chat.generation_id() != generation {
                return;
            }
            self.medals_writing.set(false);
            match result {
                Ok(()) => {
                    self.medals.update(|state| state.set_wearing(medal, None));
                    r.notify(if medal.is_some() {
                        "已切换粉丝勋章".into()
                    } else {
                        "已卸下粉丝勋章".into()
                    });
                }
                Err(e) => {
                    let msg = describe(&e);
                    self.medals_error.set(Some(msg.clone()));
                    r.notify(msg);
                }
            }
        });
    }

    pub fn set_medal_display(self, r: Room, option: MedalDisplayOption, value: bool) {
        if self.medals_writing.get_untracked() {
            return;
        }
        let (Some(room), Some(actor)) = (r.chat.room.get_untracked(), r.chat.actor.get_untracked())
        else {
            r.notify("登录主账号后可调整勋章展示".into());
            return;
        };
        self.medals_writing.set(true);
        self.medals_error.set(None);
        let generation = r.chat.generation_id();
        let client = r.shell.client.get();
        r.chat.spawn_write(async move {
            let result = client
                .write(move |app| live::set_medal_display(app, room, actor, option, value))
                .await;
            if r.chat.generation_id() != generation {
                return;
            }
            self.medals_writing.set(false);
            match result {
                Ok(()) => {
                    self.medals
                        .update(|state| state.apply_display(option, value));
                }
                Err(e) => {
                    let msg = describe(&e);
                    self.medals_error.set(Some(msg.clone()));
                    r.notify(msg);
                }
            }
        });
    }

    pub fn toggle_auto_wear(self, r: Room) {
        let next = !self.auto_wear.get_untracked();
        live::set_auto_wear_enabled(next);
        self.auto_wear.set(next);
        if next {
            self.auto_wear_attempted.replace(false);
            self.maybe_auto_wear(r);
        }
    }

    pub fn maybe_auto_wear(self, r: Room) {
        if r.shell.tv
            || !self.auto_wear.get_untracked()
            || self.auto_wear_attempted.get()
            || self.medals_writing.get_untracked()
        {
            return;
        }
        let (Some(room), Some(anchor), Some(actor)) = (
            r.chat.room.get_untracked(),
            r.chat.anchor_uid(),
            r.chat.actor.get_untracked(),
        ) else {
            return;
        };
        self.auto_wear_attempted.replace(true);
        let generation = r.chat.generation_id();
        let client = r.shell.client.get();
        self.medal_auto.start(async move {
            let result = client
                .write(move |app| live::auto_wear_medal(app, room, anchor, actor))
                .await;
            if r.chat.generation_id() != generation || !self.auto_wear.get_untracked() {
                return;
            }
            if let Ok(Some(medal)) = result {
                let label = format!("已自动佩戴「{} Lv.{}」", medal.name, medal.level);
                self.medals
                    .update(|state| state.set_wearing(Some(medal.id), Some(medal)));
                r.notify(label);
            }
        });
    }

    pub fn message_action_entries(self, is_tv: bool) -> Vec<MessageActionKind> {
        let Some(row) = self.selected_row.get_untracked() else {
            return Vec::new();
        };
        actions_for_message(&row, is_tv)
    }

    pub fn run_message_action(self, r: Room, kind: MessageActionKind) {
        let Some(row) = self.selected_row.get_untracked() else {
            r.set_overlay(LiveOverlay::None);
            return;
        };
        match kind {
            MessageActionKind::ShieldUser => {
                if let Some(uid) = row.sender {
                    r.set_overlay(LiveOverlay::None);
                    self.edit_shield(
                        r,
                        ShieldEdit::AddUser(ShieldUser {
                            uid,
                            name: row.author.clone(),
                        }),
                        None,
                    );
                }
            }
            MessageActionKind::ShieldText => {
                let keyword = row.text.trim().to_owned();
                if !keyword.is_empty() {
                    r.set_overlay(LiveOverlay::None);
                    self.edit_shield(r, ShieldEdit::AddKeyword(keyword), None);
                }
            }
            MessageActionKind::ShieldKeywordDraft => {
                self.shield_input.set(row.text.trim().to_owned());
                self.shield_input_error.set(None);
                self.shield_focus.set(0);
                r.set_overlay(LiveOverlay::Shields);
            }
            MessageActionKind::Report => self.open_report(r),
            MessageActionKind::OpenShields => {
                self.shield_focus.set(0);
                r.set_overlay(LiveOverlay::Shields);
            }
        }
    }

    pub fn key_message_actions(self, r: Room, key: &str) {
        let actions = self.message_action_entries(r.shell.tv);
        sheet_key(
            key,
            self.message_focus,
            actions.len(),
            || r.back(),
            |i| {
                if let Some(&kind) = actions.get(i) {
                    self.run_message_action(r, kind);
                }
            },
        );
    }

    pub fn key_report(self, r: Room, key: &str) {
        let count = ReportReason::ALL.len();
        sheet_key(
            key,
            self.report_focus,
            count,
            || r.back(),
            |i| {
                if let Some(&reason) = ReportReason::ALL.get(i) {
                    self.report_reason.set(Some(reason));
                    self.submit_report(r);
                }
            },
        );
    }

    pub fn key_shields(self, r: Room, key: &str) {
        let total = self.shields.with_untracked(ShieldRules::count);
        if total == 0 {
            if matches!(key, "back" | "left") {
                r.back();
            }
            return;
        }
        sheet_key(
            key,
            self.shield_focus,
            total,
            || r.back(),
            |i| {
                let edit = self.shields.with_untracked(|rules| {
                    if let Some(keyword) = rules.keywords.get(i) {
                        Some(ShieldEdit::RemoveKeyword(keyword.clone()))
                    } else {
                        rules
                            .users
                            .get(i.saturating_sub(rules.keywords.len()))
                            .map(|u| {
                                ShieldEdit::RemoveUser(ShieldUser {
                                    uid: u.uid,
                                    name: u.name.clone(),
                                })
                            })
                    }
                });
                if let Some(edit) = edit {
                    self.edit_shield(r, edit, None);
                }
            },
        );
    }

    pub fn message_actions_sheet(self, r: Room) -> View {
        let ctx = r.shell.ui_ctx;
        let is_tv = r.shell.tv;
        let row = self.selected_row.get_untracked();
        let actions = self.message_action_entries(is_tv);
        let config = SheetConfig::new("live-message-actions", "弹幕操作")
            .with_back()
            .translucent();
        let body = view()
            .flex_1()
            .p(px(tokens::space::SM))
            .gap(px(tokens::space::XS))
            .child(row.as_ref().map(|item| {
                let author = item.author.clone();
                let medal = item.medal.clone();
                let body_text = item.text.clone();
                let has_sender = !author.is_empty() || medal.is_some();
                view()
                    .p(px(tokens::space::SM))
                    .gap(px(tokens::space::XS))
                    .rounded(px(tokens::radius::SM))
                    .bg(tokens::CHROME)
                    .child(has_sender.then(move || {
                        view()
                            .flex_row()
                            .items_center()
                            .flex_wrap()
                            .gap(px(6.))
                            .child((!author.is_empty()).then(|| {
                                text(author)
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).meta)
                                    })
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tokens::INK)
                            }))
                            .child(medal.map(|label| {
                                view()
                                    .test_id("live-msg-medal")
                                    .rounded(px(4.))
                                    .px(px(5.))
                                    .py(px(1.))
                                    .bg(move || tokens::ACCENT.rgba().opacity(0.12))
                                    .child(
                                        text(label)
                                            .text_size(px(11.))
                                            .text_color(tokens::ACCENT)
                                            .number_of_lines(1),
                                    )
                            }))
                    }))
                    .child(
                        text(body_text)
                            .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                            .text_color(tokens::MUTED)
                            .number_of_lines(3),
                    )
            }))
            .children(actions.into_iter().enumerate().map(move |(i, kind)| {
                use crate::theme::icons;
                let (icon, title, detail, id) = match kind {
                    MessageActionKind::ShieldUser => (
                        icons::BLOCK,
                        "屏蔽此用户",
                        "不再显示该用户的直播消息",
                        "live-msg-shield-user",
                    ),
                    MessageActionKind::ShieldText => (
                        icons::DANMAKU_OFF,
                        "屏蔽此弹幕文本",
                        "将整条弹幕内容加入屏蔽词",
                        "live-msg-shield-text",
                    ),
                    MessageActionKind::ShieldKeywordDraft => (
                        icons::KEYWORD,
                        "按关键词屏蔽…",
                        "编辑并添加屏蔽关键词",
                        "live-msg-shield-keyword",
                    ),
                    MessageActionKind::Report => (
                        icons::FLAG,
                        "举报弹幕",
                        "选择理由向平台举报",
                        "live-msg-report",
                    ),
                    MessageActionKind::OpenShields => (
                        icons::FUNNEL,
                        "管理屏蔽列表",
                        "查看或移除已屏蔽规则",
                        "live-msg-open-shields",
                    ),
                };
                sheet_row(
                    ctx,
                    Some(icon),
                    title,
                    Some(SharedString::from(detail)),
                    move || self.message_focus.get() == i,
                    || false,
                    false,
                    true,
                    move || {
                        r.shell.note_touch_input();
                        self.run_message_action(r, kind);
                    },
                )
                .test_id(id)
            }));
        adaptive_sheet(ctx, config, move || r.back(), body)
    }

    pub fn report_sheet(self, r: Room) -> View {
        let ctx = r.shell.ui_ctx;
        let row = self.selected_row.get_untracked();
        let preview = row.as_ref().map(|item| {
            if item.author.is_empty() {
                item.text.clone()
            } else {
                format!("{}：{}", item.author, item.text)
            }
        });
        let config = SheetConfig::new("live-report", "举报弹幕")
            .with_back()
            .translucent();
        let body = view()
            .flex_1()
            .p(px(tokens::space::SM))
            .gap(px(tokens::space::SM))
            .child(preview.map(|line| {
                view()
                    .p(px(tokens::space::SM))
                    .rounded(px(tokens::radius::SM))
                    .bg(tokens::CHROME)
                    .child(
                        text(line)
                            .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                            .text_color(tokens::MUTED)
                            .number_of_lines(2),
                    )
            }))
            .child(
                scroll().flex_1().gap(px(tokens::space::XS)).children(
                    ReportReason::ALL
                        .into_iter()
                        .enumerate()
                        .map(move |(i, reason)| {
                            sheet_row(
                                ctx,
                                None,
                                reason.label(),
                                None,
                                move || self.report_focus.get() == i,
                                move || self.report_reason.get() == Some(reason),
                                false,
                                true,
                                move || {
                                    r.shell.note_touch_input();
                                    self.report_focus.set(i);
                                    self.report_reason.set(Some(reason));
                                },
                            )
                            .bind_test_id(move || format!("live-report-reason-{i}"))
                        }),
                ),
            )
            .child(when(
                move || self.report_error.with(Option::is_some),
                move || {
                    text(move || self.report_error.get().unwrap_or_default())
                        .text_size(px(12.))
                        .text_color(tokens::status::DANGER)
                },
            ))
            .child(
                button(
                    ctx,
                    None,
                    move || {
                        if self.reporting.get() {
                            "提交中…"
                        } else {
                            "提交举报"
                        }
                    },
                    ButtonVariant::Primary,
                    || false,
                    || false,
                    move || !self.reporting.get() && self.report_reason.get().is_some(),
                    move || {
                        r.shell.note_touch_input();
                        self.submit_report(r);
                    },
                )
                .test_id("live-report-submit")
                .w_full()
                .h(px(38.)),
            );
        adaptive_sheet(ctx, config, move || r.back(), body)
    }

    pub fn shields_sheet(self, r: Room) -> View {
        let ctx = r.shell.ui_ctx;
        let is_tv = r.shell.tv;
        let config = SheetConfig::new("live-shields", "屏蔽直播消息")
            .with_subtitle(if is_tv {
                "按确认键可移除已选屏蔽规则"
            } else {
                "同步云端屏蔽词与用户"
            })
            .with_back()
            .translucent();

        let status_row = view()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(tokens::space::SM))
            .child(
                text(move || {
                    if self.shields_loading.get() {
                        "正在同步云端屏蔽列表…".to_owned()
                    } else if let Some(err) = self.shields_error.get() {
                        err
                    } else if r.chat.actor.get().is_some() {
                        let count = self.shields.with(ShieldRules::count);
                        format!("已同步账号屏蔽规则 · 共 {count} 条")
                    } else {
                        let count = self.shields.with(ShieldRules::count);
                        format!("未登录 · 仅本场本地生效 · 共 {count} 条")
                    }
                })
                .flex_1()
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                .text_color(tokens::MUTED)
                .number_of_lines(2),
            )
            .child(when(
                move || !is_tv && r.chat.actor.get().is_some(),
                move || {
                    pill_button(
                        ctx,
                        None,
                        "刷新",
                        || false,
                        || false,
                        move || {
                            r.shell.note_touch_input();
                            if let Some(room) = r.chat.room.get_untracked() {
                                self.sync_shields(r.shell, room, move || r.chat.filter_retained());
                            }
                        },
                    )
                    .test_id("live-shield-refresh")
                },
            ));

        let add_box = (!is_tv).then(|| {
            view()
                .gap(px(tokens::space::XS))
                .child(
                    input()
                        .test_id("live-shield-input")
                        .w_full()
                        .h(px(36.))
                        .px(px(10.))
                        .rounded(px(tokens::radius::SM))
                        .bg(tokens::INPUT)
                        .text_color(tokens::INK)
                        .text_size(px(14.))
                        .placeholder_color(Hsla::from(tokens::MUTED.rgba()))
                        .placeholder("输入屏蔽关键词或用户 UID")
                        .return_key_type(ReturnKeyType::Done)
                        .submit_behavior(SubmitBehavior::Submit)
                        .value(move || self.shield_input.get())
                        .on_change(move |value: &str| {
                            self.shield_input.set(value.to_owned());
                            self.shield_input_error.set(None);
                        })
                        .on_submit(move |_: &str| self.submit_shield_input(r, false)),
                )
                .child(
                    view()
                        .flex_row()
                        .gap(px(tokens::space::XS))
                        .child(
                            button(
                                ctx,
                                None,
                                "添加屏蔽词",
                                ButtonVariant::Primary,
                                || false,
                                || false,
                                move || {
                                    !self.shield_writing.get()
                                        && !self.shield_input.with(|s| s.trim().is_empty())
                                },
                                move || {
                                    r.shell.note_touch_input();
                                    self.submit_shield_input(r, false);
                                },
                            )
                            .test_id("live-shield-add-keyword")
                            .flex_1()
                            .h(px(34.)),
                        )
                        .child(
                            button(
                                ctx,
                                None,
                                "按 UID 屏蔽用户",
                                ButtonVariant::Outlined,
                                || false,
                                || false,
                                move || {
                                    !self.shield_writing.get()
                                        && !self.shield_input.with(|s| s.trim().is_empty())
                                },
                                move || {
                                    r.shell.note_touch_input();
                                    self.submit_shield_input(r, true);
                                },
                            )
                            .test_id("live-shield-add-user")
                            .flex_1()
                            .h(px(34.)),
                        ),
                )
                .child(when(
                    move || self.shield_input_error.with(Option::is_some),
                    move || {
                        text(move || self.shield_input_error.get().unwrap_or_default())
                            .text_size(px(12.))
                            .text_color(tokens::status::DANGER)
                    },
                ))
        });

        let rules_view = scroll().flex_1().child(dynamic(move || {
            let rules = self.shields.get();
            if rules.is_empty() {
                return crate::kit::status::Notice::Empty.panel(ctx, "暂无屏蔽规则", None);
            }
            let kw_len = rules.keywords.len();
            view()
                .gap(px(tokens::space::XS))
                .child((!rules.keywords.is_empty()).then(|| {
                    text("屏蔽关键词")
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                        .text_color(tokens::MUTED)
                        .pt(px(tokens::space::XS))
                }))
                .children(
                    rules
                        .keywords
                        .into_iter()
                        .enumerate()
                        .map(move |(i, word)| {
                            let word_for_remove = word.clone();
                            sheet_row(
                                ctx,
                                Some(SHIELD),
                                word,
                                Some(SharedString::from("移除")),
                                move || self.shield_focus.get() == i,
                                || false,
                                false,
                                true,
                                move || {
                                    r.shell.note_touch_input();
                                    self.edit_shield(
                                        r,
                                        ShieldEdit::RemoveKeyword(word_for_remove.clone()),
                                        None,
                                    );
                                },
                            )
                            .bind_test_id(move || format!("live-shield-kw-{i}"))
                        }),
                )
                .child((!rules.users.is_empty()).then(|| {
                    text("屏蔽用户")
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                        .text_color(tokens::MUTED)
                        .pt(px(tokens::space::SM))
                }))
                .children(rules.users.into_iter().enumerate().map(move |(i, user)| {
                    let focus_index = kw_len + i;
                    let label = if user.name.trim().is_empty() {
                        format!("UID {}", user.uid)
                    } else {
                        format!("{} (UID {})", user.name, user.uid)
                    };
                    let remove_user = ShieldUser {
                        uid: user.uid,
                        name: user.name.clone(),
                    };
                    sheet_row(
                        ctx,
                        Some(PROFILE),
                        label,
                        Some(SharedString::from("移除")),
                        move || self.shield_focus.get() == focus_index,
                        || false,
                        false,
                        true,
                        move || {
                            r.shell.note_touch_input();
                            self.edit_shield(r, ShieldEdit::RemoveUser(remove_user.clone()), None);
                        },
                    )
                    .bind_test_id(move || format!("live-shield-user-{i}"))
                }))
        }));

        let body = view()
            .flex_1()
            .p(px(tokens::space::SM))
            .gap(px(tokens::space::SM))
            .child(status_row)
            .child(add_box)
            .child(rules_view);

        adaptive_sheet(ctx, config, move || r.back(), body)
    }

    pub fn medals_sheet(self, r: Room) -> View {
        let ctx = r.shell.ui_ctx;
        let config = SheetConfig::new("live-medals", "粉丝勋章")
            .with_back()
            .translucent();

        let body = scroll()
            .flex_1()
            .p(px(tokens::space::SM))
            .gap(px(tokens::space::SM))
            .child(
                view()
                    .gap(px(tokens::space::XS))
                    .child(
                        option_row(
                            ctx,
                            None,
                            "进房自动切换当前主播勋章",
                            "进入直播间时自动佩戴对应勋章",
                            || false,
                            move || self.auto_wear.get(),
                            false,
                            || true,
                            move || {
                                r.shell.note_touch_input();
                                self.toggle_auto_wear(r);
                            },
                        )
                        .test_id("live-medal-auto-wear"),
                    )
                    .child(when(
                        move || {
                            self.medals
                                .with(|m| m.display.and_then(|d| d.only_wearing).is_some())
                        },
                        move || {
                            option_row(
                                ctx,
                                None,
                                "仅展示佩戴中的勋章",
                                "",
                                || false,
                                move || {
                                    self.medals.with(|m| {
                                        m.display.and_then(|d| d.only_wearing) == Some(true)
                                    })
                                },
                                false,
                                move || !self.medals_writing.get(),
                                move || {
                                    r.shell.note_touch_input();
                                    let current = self.medals.with_untracked(|m| {
                                        m.display.and_then(|d| d.only_wearing) == Some(true)
                                    });
                                    self.set_medal_display(
                                        r,
                                        MedalDisplayOption::OnlyWearing,
                                        !current,
                                    );
                                },
                            )
                            .test_id("live-medal-only-wearing")
                        },
                    ))
                    .child(when(
                        move || {
                            self.medals
                                .with(|m| m.display.and_then(|d| d.hide_profile).is_some())
                        },
                        move || {
                            option_row(
                                ctx,
                                None,
                                "个人空间隐藏粉丝勋章",
                                "",
                                || false,
                                move || {
                                    self.medals.with(|m| {
                                        m.display.and_then(|d| d.hide_profile) == Some(true)
                                    })
                                },
                                false,
                                move || !self.medals_writing.get(),
                                move || {
                                    r.shell.note_touch_input();
                                    let current = self.medals.with_untracked(|m| {
                                        m.display.and_then(|d| d.hide_profile) == Some(true)
                                    });
                                    self.set_medal_display(
                                        r,
                                        MedalDisplayOption::HideProfile,
                                        !current,
                                    );
                                },
                            )
                            .test_id("live-medal-hide-profile")
                        },
                    )),
            )
            .child(dynamic(move || {
                let state = self.medals.get();
                let worn = state.wearing().cloned()?;
                Some(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .p(px(tokens::space::SM))
                        .rounded(px(tokens::radius::SM))
                        .bg(tokens::CHROME)
                        .child(
                            text(format!("当前佩戴：{} Lv.{}", worn.name, worn.level))
                                .text_size(px(13.))
                                .text_color(tokens::INK)
                                .flex_1()
                                .number_of_lines(1),
                        )
                        .child(
                            pill_button(
                                ctx,
                                None,
                                "卸下",
                                || false,
                                || false,
                                move || {
                                    r.shell.note_touch_input();
                                    self.wear_medal(r, None);
                                },
                            )
                            .test_id("live-medal-take-off"),
                        ),
                )
            }))
            .child(when(
                move || self.medals_error.with(Option::is_some),
                move || {
                    view()
                        .gap(px(tokens::space::XS))
                        .child(
                            text(move || self.medals_error.get().unwrap_or_default())
                                .text_size(px(12.))
                                .text_color(tokens::status::DANGER),
                        )
                        .child(when(
                            move || r.chat.actor.get().is_some(),
                            move || {
                                pill_button(
                                    ctx,
                                    None,
                                    "重试",
                                    || false,
                                    || false,
                                    move || {
                                        r.shell.note_touch_input();
                                        self.load_medals(r, 1);
                                        self.load_medal_display(r);
                                    },
                                )
                            },
                        ))
                },
            ))
            .child(dynamic(move || {
                if self.medals_loading.get() {
                    return crate::kit::status::Notice::Loading.panel(
                        ctx,
                        "正在加载粉丝勋章…",
                        None,
                    );
                }
                let state = self.medals.get();
                if state.items.is_empty() {
                    return crate::kit::status::Notice::Empty.panel(ctx, "暂无可用粉丝勋章", None);
                }
                let next_page = state.next_page;
                view()
                    .gap(px(tokens::space::XS))
                    .children(state.items.into_iter().enumerate().map(move |(i, medal)| {
                        let id = medal.id;
                        let wearing = medal.wearing;
                        let title = format!("{}  Lv.{}", medal.name, medal.level);
                        let detail = if medal.anchor_name.trim().is_empty() {
                            None
                        } else {
                            Some(SharedString::from(medal.anchor_name))
                        };
                        sheet_row(
                            ctx,
                            Some(MEDAL),
                            title,
                            detail,
                            || false,
                            move || wearing,
                            false,
                            true,
                            move || {
                                r.shell.note_touch_input();
                                self.wear_medal(r, (!wearing).then_some(id));
                            },
                        )
                        .bind_test_id(move || format!("live-medal-item-{i}"))
                    }))
                    .child(next_page.map(|page| {
                        button(
                            ctx,
                            None,
                            move || {
                                if self.medals_loading_more.get() {
                                    "加载中…"
                                } else {
                                    "加载更多勋章"
                                }
                            },
                            ButtonVariant::Outlined,
                            || false,
                            || false,
                            move || !self.medals_loading_more.get(),
                            move || {
                                r.shell.note_touch_input();
                                self.load_medals(r, page);
                            },
                        )
                        .test_id("live-medal-more")
                        .w_full()
                        .h(px(36.))
                    }))
            }));

        adaptive_sheet(ctx, config, move || r.back(), body)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MessageActionKind {
    ShieldUser,
    ShieldText,
    ShieldKeywordDraft,
    Report,
    OpenShields,
}

pub(super) fn actions_for_message(row: &Row, is_tv: bool) -> Vec<MessageActionKind> {
    let mut actions = Vec::new();
    if row.sender.is_some() {
        actions.push(MessageActionKind::ShieldUser);
    }
    if !row.text.trim().is_empty() {
        actions.push(MessageActionKind::ShieldText);
        if !is_tv {
            actions.push(MessageActionKind::ShieldKeywordDraft);
        }
    }
    if !is_tv && row.report.is_some() {
        actions.push(MessageActionKind::Report);
    }
    actions.push(MessageActionKind::OpenShields);
    actions
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::live_events::{DanmakuReport, DanmakuSender, LiveDanmaku};

    fn sample_row(with_sender: bool, with_report: bool) -> Row {
        let sender = with_sender.then(|| NonZeroU64::new(42).unwrap());
        let report = (with_sender && with_report).then(|| LiveDanmaku {
            text: "测试弹幕".into(),
            sender: Some(DanmakuSender {
                uid: NonZeroU64::new(42).unwrap(),
                name: "观众".into(),
            }),
            medal: None,
            image: None,
            emotes: Vec::new(),
            id: Some("1".into()),
            reply_to: None,
            report: Some(DanmakuReport {
                id: "1".into(),
                signature: "sig".into(),
                timestamp: 100,
                kind: 0,
            }),
        });
        Row {
            key: 1,
            medal: None,
            parts: Vec::new(),
            author: "观众".into(),
            text: "测试弹幕".into(),
            sender,
            report,
            historical: false,
        }
    }

    #[test]
    fn message_actions_gate_report_and_keyword_draft_by_platform_and_credentials() {
        let reportable = sample_row(true, true);
        assert_eq!(
            actions_for_message(&reportable, false),
            vec![
                MessageActionKind::ShieldUser,
                MessageActionKind::ShieldText,
                MessageActionKind::ShieldKeywordDraft,
                MessageActionKind::Report,
                MessageActionKind::OpenShields,
            ]
        );
        assert_eq!(
            actions_for_message(&reportable, true),
            vec![
                MessageActionKind::ShieldUser,
                MessageActionKind::ShieldText,
                MessageActionKind::OpenShields,
            ]
        );

        let no_report = sample_row(true, false);
        assert!(!actions_for_message(&no_report, false).contains(&MessageActionKind::Report));

        let anon = sample_row(false, false);
        assert!(!actions_for_message(&anon, false).contains(&MessageActionKind::ShieldUser));
    }
}
