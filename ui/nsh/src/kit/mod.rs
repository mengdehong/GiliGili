//! Shared UI building blocks built on [`crate::policy`] and [`crate::tokens`].
//!
//! All primitives in `kit` are parameterized by [`crate::policy::UiContext`] /
//! `Memo<UiContext>` and never perform network, storage, or DTO logic.

use crate::policy::UiContext;
use nsh_core::prelude::{Haptic, Memo, Signal, haptic};

pub(crate) fn user_level(
    level: app_core::space::UserLevel,
) -> Option<ui_nsh_widgets::space::Level> {
    let badge = ui_model::space::level_badge(level)?;
    Some(ui_nsh_widgets::space::Level {
        label: badge.label,
        svg: badge.svg,
        width: badge.width,
    })
}

pub(crate) fn trigger_haptic(policy: UiContext, effect: Haptic) {
    if policy.is_touch() && policy.touch_gestures_enabled() {
        haptic(effect);
    }
}

#[derive(Clone, Copy)]
pub struct InputContext {
    pub ui_ctx: Memo<UiContext>,
    pub keys: Signal<bool>,
    pub fullscreen_input: bool,
}

impl InputContext {
    pub fn note_touch(self) {
        if !self.ui_ctx.get_untracked().is_tv() {
            self.keys.set(false);
        }
    }

    pub fn note_key_event(self, key: &str) {
        if self.ui_ctx.get_untracked().supports_keyboard_navigation()
            && crate::key_activates_focus_mode(key)
        {
            self.keys.set(true);
        }
    }

    pub fn on_key(self, handler: impl Fn(&str) + 'static) {
        if !self.ui_ctx.get_untracked().supports_keyboard_navigation() {
            return;
        }
        crate::host::on_event(crate::host::KEY, move |event| {
            if let Some(key) = event.as_str() {
                handler(key);
            }
        });
    }
}

pub(crate) mod back;
pub mod controls;
pub mod focus;
pub mod media;
pub mod navigation;
pub mod paging;
pub(crate) mod picker;
pub mod player_chrome;
pub(crate) mod reveal;
pub mod search;
pub mod sheet;
pub mod status;
pub(crate) mod style;
pub mod tabs;
pub(crate) mod transition;

pub use controls::{
    FilterItem, FilterStrip, SegmentedControl, SegmentedItem, action_pill, cover_scrim, divider,
    grouped_row, grouped_surface, icon_button, inset_divider, pill_button, section_header,
};
pub use focus::{
    focus_border_width, focus_card_chrome, focus_chrome, focus_ring_only, shows_focus,
};
pub use player_chrome::{
    QuickActionTile, ToolEntry, ToolEntryKind, bottom_scrim, floating_back_button,
    floating_pill_button, hud_bar_container, hud_chip, hud_icon_button, more_tools_key,
    more_tools_sheet_with_quick_actions, status_overlay, top_scrim,
};
pub use sheet::{SheetConfig, SheetPresentation, adaptive_sheet, sheet_key, sheet_row};
pub use tabs::{ScrollableTabs, TabItem};
