pub use ui_nsh_widgets::icons;
pub(crate) mod local;
mod paint;
#[cfg(test)]
pub(crate) use paint::widget_palette;
pub(crate) use paint::{TV_FONT_TIERS, dark_for, install, tv_font_tier};
pub mod tokens;
