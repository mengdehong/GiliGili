use crate::policy::{self, UiContext};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Layout {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
    pub(crate) player_h: f32,
    pub(crate) player_w: f32,
    pub(crate) left_info_h: f32,
    pub(crate) header: f32,
    pub(crate) two_pane: bool,
    pub(crate) shows_top_header: bool,
}

impl Layout {
    // Questions can be part of the last decoded frame. Reserve space for
    // that whole frame, including in fullscreen and narrow split windows.
    pub(crate) fn story(mut self, tv: bool) -> Self {
        let room = self.h - self.header;
        if self.two_pane || (self.w >= 500. && self.w > room) {
            if self.player_w >= self.w {
                let panel = if tv { self.w * 0.38 } else { self.w * 0.36 };
                self.player_w = self.w - panel.clamp(260., 490.).min(self.w * 0.55);
            }
            self.player_h = room;
            self.left_info_h = 0.;
        } else {
            self.player_h = (self.w * 9. / 16.).min(room * 0.48);
            self.left_info_h = 0.;
        }
        self
    }

    pub(crate) fn story_panel(self) -> (f32, f32, f32, f32) {
        if self.player_w < self.w {
            (
                self.x + self.player_w,
                self.y + self.header,
                self.w - self.player_w,
                self.h - self.header,
            )
        } else {
            (
                self.x,
                self.y + self.header + self.player_h,
                self.w,
                self.h - self.header - self.player_h,
            )
        }
    }

    pub(crate) fn inline_height(width: f32, room: f32, aspect: f32) -> f32 {
        let ceiling = (room.max(1.) * 0.61).min((room - 220.).max(width * 9. / 16.));
        let normal = (width * 9. / 16.).min(ceiling);
        if aspect.is_finite() && aspect > 0. {
            (width / aspect).clamp(normal, ceiling)
        } else {
            normal
        }
    }

    pub(crate) fn read(ctx: UiContext, full: bool, aspect: f32) -> Self {
        let pad = if full {
            policy::Inset::ZERO
        } else {
            ctx.overscan_padding()
        };
        let x = pad.left;
        let y = pad.top;
        let w = (ctx.viewport.width.0 - pad.horizontal()).max(1.);
        let h = (ctx.viewport.height.0 - pad.vertical()).max(1.);
        let two_pane = !full && ctx.detail_two_pane();
        let shows_top_header = !full && ctx.detail_shows_top_header();
        let header = if !shows_top_header {
            0.
        } else if ctx.is_tv() {
            60.
        } else {
            52.
        };
        let avail_h = (h - header).max(1.);
        let player_w = if two_pane {
            (w - ctx.detail_right_pane_width(w)).max(240.)
        } else {
            w
        };
        let (player_h, left_info_h) = if full {
            (h, 0.)
        } else if two_pane {
            let ideal_16_9 = player_w * 9. / 16.;
            // Place Video Title, Author, Stats, and Actions below the 16:9 canvas
            // whenever vertical room permits, eliminating the 20-22% black letterbox void.
            if avail_h >= ideal_16_9 + 96. {
                let stage_h = ideal_16_9.min(avail_h * 0.72);
                (stage_h, (avail_h - stage_h).max(0.))
            } else {
                (avail_h, 0.)
            }
        } else {
            (Self::inline_height(w, avail_h, aspect), 0.)
        };
        Self {
            x,
            y,
            w,
            h,
            player_h,
            player_w,
            left_info_h,
            header,
            two_pane,
            shows_top_header,
        }
    }
}
