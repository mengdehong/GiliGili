pub mod comments;
#[cfg(test)]
mod comments_tests;
pub mod composer;
pub mod controls;
pub mod emote_picker;
pub mod focus;
pub mod icons;
mod palette;
pub mod rich_text;
pub mod sheet;
pub mod status;
pub mod tabs;
pub mod tokens;

mod finished;
mod related;
mod related_meta;
mod related_panel;
mod related_status;
mod tile;

#[cfg(any(feature = "inline", test))]
pub mod inline;

pub use finished::{FinishedMetrics, FinishedPanel};
pub use related::RelatedStyle;
pub use related_meta::RelatedMeta;
pub use related_panel::{RelatedCard, RelatedPanel};
pub use related_status::RelatedStatus;
pub use status::notice_panel;
pub use tile::{
    GridStyle, RailStyle, TitleMetrics, tile_caption, tile_metadata, tile_owner, tile_title,
    video_tile,
};

#[cfg(test)]
mod related_meta_tests;
#[cfg(test)]
mod related_status_tests;
#[cfg(test)]
mod related_tests;

#[cfg(test)]
mod kit_tests;
