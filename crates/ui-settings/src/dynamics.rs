use app_core::dynamics::AttachmentKind;
use gpui_kit::{Context, Div, prelude::*, rems};

use crate::{
    SettingsView,
    controls::{toggle_chip, toggle_group},
    ui::Palette,
};

pub(super) const COMMERCIAL: &str = "屏蔽带货动态";
pub(super) const COMMERCIAL_HINT: &str = "同时隐藏转发这些动态的内容";
pub(super) const MASONRY: &str = "动态页瀑布流布局";
pub(super) const MASONRY_HINT: &str = "按窗口宽度自动排列多列卡片；关闭后保持单列居中显示";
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
        MASONRY => {
            MASONRY_HINT.contains(query)
                || ["动态", "瀑布流", "多列", "单列"]
                    .iter()
                    .any(|word| word.contains(query))
        }
        ATTACHMENTS => {
            ATTACHMENTS_HINT.contains(query) || CARDS.iter().any(|(_, label)| label.contains(query))
        }
        _ => false,
    }
}

impl SettingsView {
    pub(super) fn hidden_card_types(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let hidden = &self.settings.dynamics.filters.hidden_cards;
        toggle_group().children(CARDS.map(|(kind, label)| {
            toggle_chip(
                ("hide-dynamic-card", kind as usize),
                label,
                format!("隐藏{label}卡片"),
                hidden.contains(&kind),
                palette,
            )
            .w(rems(if kind == AttachmentKind::Product { 5. } else { 7. }))
            .on_click(cx.listener(move |view, _, window, cx| {
                view.edit_settings(window, cx, |settings| {
                    let hidden = &mut settings.dynamics.filters.hidden_cards;
                    if !hidden.remove(&kind) {
                        hidden.insert(kind);
                    }
                });
            }))
        }))
    }
}
