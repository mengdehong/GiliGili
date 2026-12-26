//! Shared UI building blocks built on [`crate::policy`] and [`crate::tokens`].
//!
//! All primitives in `kit` are parameterized by [`crate::policy::UiContext`] /
//! `Memo<UiContext>` and never perform network, storage, or DTO logic.

use crate::policy::UiContext;
use nsh_core::prelude::{Memo, Signal};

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
        if crate::key_activates_focus_mode(key) {
            self.keys.set(true);
        }
    }
}

pub mod controls;
pub mod focus;
pub mod media;
pub mod navigation;
pub mod paging;
pub(crate) mod picker;
pub mod player_chrome;
pub mod search;
pub mod sheet;
pub mod status;
pub(crate) mod style;
pub mod tabs;
pub(crate) mod transition;

pub use controls::{
    action_pill, cover_scrim, divider, grouped_row, grouped_surface, icon_button, inset_divider,
    pill_button, section_header,
};
pub use focus::{
    focus_border_width, focus_card_chrome, focus_chrome, focus_ring_only, nav_icon_pill,
    shows_focus,
};
pub use player_chrome::{
    QuickActionTile, ToolEntry, ToolEntryKind, bottom_scrim, floating_back_button,
    floating_pill_button, hud_bar_container, hud_chip, hud_icon_button, more_tools_key,
    more_tools_sheet, more_tools_sheet_with_quick_actions, progress_bar, status_overlay, top_scrim,
};
pub use sheet::{SheetConfig, SheetPresentation, adaptive_sheet, sheet_key, sheet_row};
pub use tabs::{ScrollableTabs, TabItem};
