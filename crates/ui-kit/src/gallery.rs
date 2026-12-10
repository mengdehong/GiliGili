mod cover;
mod export;
mod lightbox;
pub mod pictures;
mod video_card;
mod video_tile;

use gpui_kit::{Context, FocusHandle, Window, prelude::*};

pub use cover::{CoverActivation, CoverPress, VideoCover};
use export::{Save, SaveStatus};
pub use lightbox::{Lightbox, OpenLightbox, PicturePresentation, bind_keys as bind_lightbox_keys};
pub use video_card::{VideoCardAction, VideoCardMenu, VideoCardWrite, VideoCreator, WriteResult};
pub use video_tile::VideoTile;

gpui_kit::actions!(gallery, [CloseGallery]);

pub struct Gallery {
    panel: cover::Panel,
    saving: SaveStatus,
    focus: FocusHandle,
    previous_focus: Option<FocusHandle>,
}

impl Gallery {
    pub fn new(cover: VideoCover, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let previous_focus = window.focused(cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            panel: cover::Panel::new(cover),
            saving: SaveStatus::Ready,
            focus,
            previous_focus,
        }
    }

    pub fn close(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if let (Some(window), Some(focus)) = (window, self.previous_focus.take()) {
            focus.focus(window, cx);
        }
    }

    fn save(&mut self, save: Save, window: &Window, cx: &mut Context<Self>) {
        if self.saving.pending() {
            return;
        }
        self.saving = SaveStatus::Pending;
        save.start(window, cx, |view, status| view.saving = status);
        cx.notify();
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.cover_panel(&self.panel, window, cx)
    }
}
