use ui_model::design::{self, ActionLeading, VideoActionLayout};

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

    pub(crate) fn tablet_upload(mut self, ctx: UiContext) -> Self {
        if !self.two_pane {
            self.summary_h = 0.;
            self.player_h = Self::inline_height(self.w, self.h, media_core::playback::ASPECT_RATIO);
        } else if ctx.sidebars.detail.is_none() {
            let (_, max_sidebar) = ctx.detail_limits(self.w);
            let min_width = self.w - ctx.detail_gap() - max_sidebar;
            let preferred = (self.h - 204.).max(self.h * 0.5) * media_core::playback::ASPECT_RATIO;
            self.player_w = self.player_w.min(preferred.max(min_width));
            self.player_h = self
                .player_h
                .min(self.player_w / media_core::playback::ASPECT_RATIO);
            self.summary_h = self.h - self.player_h;
        }
        self
    }

    pub(crate) fn stacked_actions(self) -> bool {
        !self.two_pane && self.w >= 304. && self.h >= 396.
    }

    fn workspace(&mut self, ctx: UiContext) {
        self.two_pane = ctx.detail_two_pane();
        let (w, h) = (self.w, self.h);
        if self.two_pane {
            let header = ctx.top_bar_height() + 1.;
            let inset = ctx.detail_inset();
            self.x += inset + ctx.rail_width();
            self.y += header + ctx.detail_vertical_inset();
            self.w = ctx.detail_content_width();
            self.h = ctx.detail_content_height();
            self.player_w = self.w - ctx.detail_right_pane_width(self.w) - ctx.detail_gap();
            self.player_h = (self.player_w / media_core::playback::ASPECT_RATIO)
                .min(ctx.inline_stage_height_limit());
            self.summary_h = self.h - self.player_h;
        } else {
            self.summary_h = if ctx.is_tablet()
                && self.stacked_actions()
                && !VideoActionLayout::new(w - 2. * design::ITEM_GAP, Some(ActionLeading::Owner))
                    .inline
            {
                156.
            } else if h >= 560. || ctx.is_tablet() && self.stacked_actions() {
                112.
            } else if h >= 400. {
                84.
            } else {
                48_f32.min(h * 0.24)
            };
            let remaining = h - self.summary_h;
            let limit = if ctx.is_tablet() && h < 680. {
                (remaining * 0.59).min((remaining - 190.).max(remaining * 0.40))
            } else {
                remaining * 0.59
            };
            self.player_h = (w * 9. / 16.).min(limit);
        }
    }
}
