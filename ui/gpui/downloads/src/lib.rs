pub mod cache;
mod download_panel;
mod downloads;

use std::path::PathBuf;

use gpui_kit::{Div, ObjectFit};

pub use download_panel::{DownloadPanel, Origin};
pub use downloads::{Downloads, ProgressChanged, RefreshRequest, Refreshed, cache_path, global, init, start};

pub fn episode_display_title(episode: &app_core::download::Episode) -> &str {
    if episode.title.is_empty() {
        &episode.video_title
    } else {
        &episode.title
    }
}

pub fn cache_cover(path: Option<PathBuf>, fit: ObjectFit) -> Div {
    ui_kit::ui::local_cover(path, fit, ui_kit::ui::COVER_RADIUS)
}
