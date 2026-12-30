pub mod account;
#[cfg(test)]
mod account_tests;
pub mod article;
pub mod browse;
#[cfg(test)]
mod browse_tests;
pub mod comments;
#[cfg(test)]
mod comments_tests;
pub mod composer;
pub mod controls;
pub mod detail;
#[cfg(test)]
mod detail_tests;
pub mod downloads;
pub mod dynamics;
#[cfg(test)]
mod dynamics_tests;
pub mod favorites;
pub mod focus;
#[rustfmt::skip]
#[path = "../../../../shared/ui-model/src/space/follow.rs"]
mod follow;
pub mod gallery;
pub mod icons;
pub mod library_list;
pub mod live;
#[cfg(test)]
mod live_tests;
pub mod login;
pub mod messages;
pub mod mine;
#[cfg(test)]
mod mine_tests;
pub mod nav_shell;
mod palette;
pub mod player;
#[cfg(test)]
mod player_tests;
pub mod relations;
pub mod rich_text;
pub mod search;
pub mod settings;
pub mod sheet;
pub mod shortcuts;
pub mod space;
pub mod status;
pub mod tabs;
pub mod tokens;

mod card;
mod finished;
mod media_rail;
mod poster;
mod related;
mod tile;
mod user_card;
mod video_row;

pub use card::VideoCard;
pub use finished::FinishedPanel;
pub use media_rail::MediaRail;
pub use poster::PosterCard;
pub use related::RelatedStyle;
pub use tile::{
    RailStyle, TitleMetrics, tile_caption, tile_metadata, tile_owner, tile_title, video_tile,
};
pub use user_card::UserCard;
pub use video_row::VideoRow;

#[cfg(test)]
mod related_tests;
#[cfg(test)]
mod status_tests;

#[cfg(test)]
mod kit_tests;

#[cfg(test)]
mod card_tests;
#[cfg(test)]
mod test_support;
