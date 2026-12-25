use app_core::dynamics::AttachmentKind;
use gpui_kit::Context;
use crate::{Form, Row, Control, SettingsView};

pub(super) const COMMERCIAL: &str = "屏蔽带货动态";
pub(super) const COMMERCIAL_HINT: &str = "同时隐藏转发这些动态的内容";
pub(super) const ATTACHMENTS: &str = "隐藏附加卡片";
pub(super) const ATTACHMENTS_HINT: &str = "保留正文和配图。「其他通用」可能包含普通网页链接";
const CARDS: [(AttachmentKind, &str); 4] = [
    (AttachmentKind::Game, "游戏推广"),
    (AttachmentKind::Product, "商品"),
    (AttachmentKind::SupporterLottery, "充电抽奖"),
    (AttachmentKind::Common, "其他通用"),
];

pub(super) fn matches(title: &str, query: &str) -> bool {
    match title {
        COMMERCIAL => COMMERCIAL_HINT.contains(query),
        ATTACHMENTS => {
            ATTACHMENTS_HINT.contains(query) || CARDS.iter().any(|(_, label)| label.contains(query))
        }
        _ => false,
    }
}

impl SettingsView {
    pub(super) fn dynamics_filters(&self, cx: &Context<Self>) -> Form {
        let prefs = &self.settings.dynamics.filters;
        let mut form = Form::default();
        let mut row = Row::new(COMMERCIAL, Control::Toggle(prefs.hide_commercial));
        row.help = COMMERCIAL_HINT;
        form.bind(row, cx, |view, i, window, cx| {
            view.edit_settings(window, cx, |s| s.dynamics.filters.hide_commercial = i != 0)
        });
        let checks = CARDS
            .into_iter()
            .map(|(kind, label)| (label, prefs.hidden_cards.contains(&kind)))
            .collect();
        let mut row = Row::new(ATTACHMENTS, Control::Checks(checks));
        row.help = ATTACHMENTS_HINT;
        form.bind(row, cx, |view, index, window, cx| {
            if let Some(&(kind, _)) = CARDS.get(index) {
                view.edit_settings(window, cx, |s| {
                    let hidden = &mut s.dynamics.filters.hidden_cards;
                    if !hidden.remove(&kind) {
                        hidden.insert(kind);
                    }
                });
            }
        });
        form
    }
}
