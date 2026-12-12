use gpui_kit::{Context, Window, base::TextSelection, prelude::*};
use ui_kit::gallery::{CoverActivation, CoverPress, Gallery, VideoCover};

use crate::MainView;

impl MainView {
    pub(crate) fn activate_cover(
        &mut self,
        activation: &CoverActivation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match activation {
            CoverActivation::Open(cover) => {
                self.cover_press.take();
                self.open_video_cover(cover.clone(), window, cx);
            }
            CoverActivation::Hold(cover, position) => {
                self.cover_press = Some(CoverPress::start(
                    cover.clone(),
                    *position,
                    window,
                    cx,
                    |view, cover, window, cx| {
                        view.cover_press.take();
                        if let Some(cover) = cover {
                            view.open_video_cover(cover, window, cx);
                        }
                    },
                ));
            }
        }
    }

    pub(crate) fn move_cover_press(&mut self, event: &gpui_kit::MouseMoveEvent) {
        if self
            .cover_press
            .as_ref()
            .is_some_and(|press| press.should_cancel(event))
        {
            self.cover_press.take();
        }
    }

    fn open_video_cover(&mut self, cover: VideoCover, window: &mut Window, cx: &mut Context<Self>) {
        self.close_gallery(Some(window), cx);
        self.stop_card_previews(Some(window), cx);
        TextSelection::clear(window, cx);
        self.gallery = Some(cx.new(|cx| Gallery::new(cover, window, cx)));
        cx.notify();
    }
}
