pub mod accounts;
pub mod actions;
pub mod browser;
pub mod card_follow;
pub use ui_model::messages as message_settings;
pub use ui_model::{
    content_links, design, export, format, gallery, notes, playlist, qr, space, statistics, weekly,
};
pub mod danmaku;
pub mod diagnostics;
pub mod feed;
pub mod incognito;
pub mod media_session;
pub mod navigation;
pub mod network;
pub mod playback;
pub mod preferences;
pub mod services;
pub mod shortcuts;
pub mod shutdown;
pub mod snapshot;
pub mod sponsor;
pub mod watch_sync;
pub mod window;
