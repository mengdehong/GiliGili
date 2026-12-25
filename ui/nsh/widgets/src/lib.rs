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
pub use related_status::{RelatedStatus, notice_panel};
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
