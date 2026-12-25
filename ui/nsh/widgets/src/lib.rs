mod finished;
mod related;
mod tile;

#[cfg(any(feature = "inline", test))]
pub mod inline;

pub use finished::{FinishedMetrics, FinishedPanel};
pub use related::RelatedStyle;
pub use tile::{
    GridStyle, RailStyle, TitleMetrics, tile_caption, tile_metadata, tile_owner, tile_title,
    video_tile,
};
