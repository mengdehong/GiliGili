use crate::policy::{self, UiContext, UiFamily};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Layout {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
    pub(crate) player_h: f32,
    pub(crate) player_w: f32,
    pub(crate) summary_h: f32,
    pub(crate) two_pane: bool,
}

impl Layout {
    // Questions can be part of the last decoded frame. Reserve space for
    // that whole frame, including in fullscreen and narrow split windows.
    pub(crate) fn story(mut self, tv: bool) -> Self {
        let room = self.h;
        if self.two_pane || (self.w >= 500. && self.w > room) {
            if self.player_w >= self.w {
                let panel = if tv { self.w * 0.38 } else { self.w * 0.36 };
                self.player_w = self.w - panel.clamp(260., 490.).min(self.w * 0.55);
            }
            self.player_h = room;
            self.summary_h = 0.;
        } else {
            self.player_h = (self.w * 9. / 16.).min(room * 0.48);
            self.summary_h = 0.;
        }
        self
    }

    pub(crate) fn panel(self) -> (f32, f32, f32, f32) {
        if self.player_w < self.w {
            (
                self.x + self.player_w,
                self.y,
                self.w - self.player_w,
                self.h,
            )
        } else {
            let top = self.player_h + self.summary_h;
            (self.x, self.y + top, self.w, (self.h - top).max(0.))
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
        let mut frame = Self {
            x,
            y,
            w,
            h,
            player_w: w,
            player_h: h,
            summary_h: 0.,
            two_pane: false,
        };
        if !full {
            match ctx.family() {
                UiFamily::Phone => frame.player_h = Self::inline_height(w, h, aspect),
                UiFamily::LargeScreen => frame.workspace(ctx),
            }
        }
        frame
    }

    fn workspace(&mut self, ctx: UiContext) {
        self.two_pane = ctx.detail_two_pane();
        let (w, h) = (self.w, self.h);
        if self.two_pane {
            let header = ctx.top_bar_height() + 1.;
            let inset = if ctx.is_tv() {
                0.
            } else {
                ui_model::design::PAGE_INSET
            };
            self.x += inset + ctx.rail_width();
            self.y += header + inset;
            self.w -= inset * 2. + ctx.rail_width();
            self.h -= header + inset;
            let sidebar = if ctx.is_tv() {
                (w * 0.35).clamp(312., 464.)
            } else {
                (w * 0.25).clamp(300., 400.)
            };
            self.player_w = self.w - sidebar - if ctx.is_tv() { 12. } else { 24. };
            let min_summary = if ctx.is_tv() { 138. } else { 164. };
            let ceiling = (self.h - min_summary).max(self.h * 0.45);
            self.player_h = (self.player_w * 9. / 16.).min(ceiling);
            self.summary_h = self.h - self.player_h;
        } else {
            self.summary_h = if h >= 560. {
                112.
            } else if h >= 400. {
                84.
            } else {
                48.
            };
            self.summary_h = self.summary_h.min(h * 0.24);
            let remaining = h - self.summary_h;
            self.player_h = (w * 9. / 16.).min(remaining * 0.59);
        }
    }
}
