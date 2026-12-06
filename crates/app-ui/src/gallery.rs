mod cover;
mod export;
mod lightbox;
mod video_card;
mod video_tile;

use gpui_kit::{Context, FocusHandle, Window, prelude::*};

use cover::VideoCover;
pub(crate) use cover::{CoverActivation, CoverPress};
use export::{Save, SaveStatus};
pub(crate) use lightbox::{
    Lightbox, OpenLightbox, PicturePresentation, bind_keys as bind_lightbox_keys,
};
pub(crate) use video_card::{VideoCardAction, VideoCardMenu, VideoCreator};
pub(crate) use video_tile::VideoTile;

gpui_kit::actions!(gallery, [CloseGallery]);

pub(crate) struct Gallery {
    panel: cover::Panel,
    saving: SaveStatus,
    focus: FocusHandle,
    previous_focus: Option<FocusHandle>,
}

impl Gallery {
    fn new(panel: cover::Panel, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let previous_focus = window.focused(cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            panel,
            saving: SaveStatus::Ready,
            focus,
            previous_focus,
        }
    }

    pub(crate) fn close(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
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
