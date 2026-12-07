use std::time::{Duration, Instant};

use gpui_kit::{
    Context, Div, ElementId, HoverListenerMode, Pixels, Size, Task, Window,
    base::motion::{Easing, Presence, Transition, transition},
    black, deferred, div, linear_color_stop, linear_gradient,
    prelude::*,
    px, rgb, rgba, white,
};
use media_core::playback::{Phase, PictureFit, ProgressStyle};

use crate::{preferences::media::FullscreenSidebarWidth, ui::player};

use super::{DetailView, Playback, PlaybackSurface, Progress, video::ActionSite};

const FADE: Duration = Duration::from_millis(180);
const SIDEBAR_SLIDE: Duration = Duration::from_millis(180);
const SCRIM_HEIGHT: f32 = 96.;
const DOCK_MAX_WIDTH: f32 = 960.;
const DOCK_RADIUS: Pixels = px(6.);
pub(super) const FULLSCREEN_SURFACE: u32 = 0x16181deb;
pub(super) const DOCK_SIDE_INSET: f32 = 24.;
pub(super) const DOCK_BOTTOM: f32 = 8.;
pub(super) const DOCK_HEIGHT: f32 = player::VOD_STRIP;
pub(super) const DOCK_FOOTPRINT: f32 = DOCK_BOTTOM + DOCK_HEIGHT;

#[derive(Clone, Copy)]
pub(super) enum PlayerLayout {
    Inline([f32; 2]),
    Fullscreen(FullscreenLayout),
}

impl PlayerLayout {
    pub(super) fn stage(self) -> [f32; 2] {
        match self {
            Self::Inline(stage) => stage,
            Self::Fullscreen(layout) => layout.stage,
        }
    }

    pub(super) fn fullscreen(self) -> Option<FullscreenLayout> {
        match self {
            Self::Inline(_) => None,
            Self::Fullscreen(layout) => Some(layout),
        }
    }

    pub(super) fn picture_fit(self, fit: PictureFit) -> PictureFit {
        match (self, fit) {
            (Self::Fullscreen(_), PictureFit::Auto) => PictureFit::Crop,
            (_, fit) => fit,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct FullscreenLayout {
    pub(super) stage: [f32; 2],
    pub(super) sidebar: Option<SidebarOverlay>,
}

#[derive(Clone, Copy)]
pub(super) struct SidebarOverlay {
    pub(super) width: f32,
    visible_width: f32,
}

impl SidebarOverlay {
    pub(super) fn right(self) -> Pixels {
        px(self.visible_width - self.width)
    }
}

impl FullscreenLayout {
    fn new(viewport: Size<Pixels>, sidebar: Option<(FullscreenSidebarWidth, f32)>) -> Self {
        let width = f32::from(viewport.width).max(1.);
        let sidebar = sidebar.map(|(preferred, reveal)| {
            let width = preferred.fits(width);
            SidebarOverlay {
                width,
                visible_width: width * reveal,
            }
        });
        Self {
            stage: [width, f32::from(viewport.height).max(1.)],
            sidebar,
        }
    }

    pub(super) fn sidebar_inset(self) -> f32 {
        self.sidebar.map_or(0., |sidebar| sidebar.visible_width)
    }

    pub(super) fn dock_width(self) -> f32 {
        let width = self.stage[0];
        (width * 0.72)
            .min(width - 2. * DOCK_SIDE_INSET)
            .clamp(1., DOCK_MAX_WIDTH)
    }
}

#[derive(Default)]
pub(super) struct VodOverlay {
    visibility: Visibility,
    wake: Option<Task<()>>,
    pub(super) stage_hovered: bool,
    strip_hovered: bool,
}

#[derive(Clone, Copy, Default)]
enum Visibility {
    #[default]
    Held,
    Grace(Instant),
    Hidden,
}

impl Visibility {
    fn update(self, held: bool, reveal: bool, now: Instant, delay: Duration) -> Self {
        if held {
            Self::Held
        } else if reveal || matches!(self, Self::Held) {
            Self::Grace(now + delay)
        } else if matches!(self, Self::Grace(deadline) if deadline <= now) {
            Self::Hidden
        } else {
            self
        }
    }

    fn shown(self) -> bool {
        !matches!(self, Self::Hidden)
    }
}

impl VodOverlay {
    pub(super) fn suspend(&mut self) {
        self.wake.take();
        self.visibility = Visibility::Held;
    }
}

impl DetailView {
    pub(super) fn fullscreen_layout(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FullscreenLayout {
        let suspended = window.is_fullscreen_transitioning() || self.controls_locked(window);
        let open = !suspended && self.fullscreen_sidebar_open();
        let reveal = transition(
            (ElementId::View(cx.entity_id()), "fullscreen-sidebar-slide"),
            if open { 1. } else { 0. },
            Transition::new(if suspended {
                Duration::ZERO
            } else {
                SIDEBAR_SLIDE
            }),
            window,
            cx,
        );
        FullscreenLayout::new(
            window.viewport_size(),
            (open || reveal > 0.).then(|| (self.fullscreen_sidebar_width(cx), reveal)),
        )
    }

    pub(super) fn controls_shown(&self, window: &Window) -> bool {
        self.overlay.visibility.shown()
            && !self.controls_locked(window)
            && !window.is_fullscreen_transitioning()
    }

    pub(super) fn refresh_controls(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.sync_control_visibility(false, window, cx) {
            cx.notify();
        }
    }

    pub(super) fn show_controls(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.sync_control_visibility(true, window, cx) {
            cx.notify();
        }
    }

    pub(super) fn sync_control_visibility(
        &mut self,
        reveal: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.surface != PlaybackSurface::Page
            || self.player_window.shows_placeholder()
            || !window.visibility().is_visible()
            || window.is_fullscreen_transitioning()
            || self.controls_locked(window)
        {
            self.overlay.suspend();
            return false;
        }
        let playing = matches!(
            &self.playback,
            Playback::Active { status, progress: Progress::Following | Progress::Seeking { .. }, .. }
                if status.phase == Phase::Playing
        );
        let fullscreen = self.is_player_fullscreen(window);
        let hovered = window.is_window_active()
            && (self.overlay.strip_hovered || !fullscreen && self.overlay.stage_hovered);
        let held = !playing
            || self.media.audio_only
            || hovered
            || self.controls_focus.contains_focused(window, cx)
            || fullscreen
                && (self.fullscreen_sidebar_open()
                    || !self.focus.is_focused(window) && self.focus.contains_focused(window, cx))
            || self.control_menu.active().is_some()
            || self.tools.panel_open()
            || self.subtitles.dragging();
        let now = cx.background_executor().now();
        let shown = self.overlay.visibility.shown();
        self.overlay.visibility = self.overlay.visibility.update(
            held,
            reveal,
            now,
            player::control_delay(self.options.long_controls),
        );
        if let Visibility::Grace(deadline) = self.overlay.visibility {
            if self.overlay.wake.is_none() {
                let remaining = deadline.saturating_duration_since(now);
                self.overlay.wake = Some(cx.spawn_in(window, async move |view, cx| {
                    cx.background_executor().timer(remaining).await;
                    let _ = view.update_in(cx, |view, window, cx| {
                        view.overlay.wake.take();
                        view.refresh_controls(window, cx);
                    });
                }));
            }
        } else {
            self.overlay.wake.take();
        }
        self.overlay.visibility.shown() != shown
    }

    pub(super) fn vod_overlay(
        &self,
        layout: Option<FullscreenLayout>,
        foreground_clear: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let transitioning = window.is_fullscreen_transitioning();
        let locked = self.controls_locked(window);
        let active = match &self.playback {
            Playback::Active { status, .. } => Some(status),
            _ => None,
        };
        let duration = if locked || transitioning {
            Duration::ZERO
        } else {
            FADE
        };
        let presence = Presence::new(ElementId::View(cx.entity_id()), self.controls_shown(window))
            .transition(Transition::new(duration).easing(Easing::Linear))
            .sample(window, cx);
        let footer = div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .children(active.and_then(|status| self.subtitle_overlay(status, window, cx)));
        if transitioning {
            return footer;
        }
        if presence.should_render() {
            let controls = div()
                .id(("vod-controls", usize::from(layout.is_some())))
                .track_focus(&self.controls_focus)
                .block_mouse_except_scroll()
                .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
                .on_hover(cx.listener(|view, hovered, window, cx| {
                    view.overlay.strip_hovered = *hovered;
                    view.refresh_controls(window, cx);
                }))
                .child(self.controls.clone());
            if let Some(layout) = layout {
                let width = self.controls.read(cx).width;
                let dock = controls
                    .relative()
                    .w(px(width))
                    .h(px(DOCK_HEIGHT))
                    .rounded(DOCK_RADIUS)
                    .bg(rgba(FULLSCREEN_SURFACE))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(DOCK_RADIUS)
                            .border_1()
                            .border_color(white().opacity(0.16)),
                    )
                    .children(self.fullscreen_action_panel(window, cx));
                let dock = div()
                    .absolute()
                    .bottom(px(DOCK_BOTTOM))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .opacity(presence.progress)
                    .child(dock);
                let dock = if foreground_clear && layout.sidebar.is_some() {
                    deferred(dock).into_any_element()
                } else {
                    dock.into_any_element()
                };
                let footer = footer.pb(px(DOCK_FOOTPRINT)).child(dock);
                return div()
                    .absolute()
                    .inset_0()
                    .child(footer)
                    .child(self.fullscreen_header(layout, presence.progress, window, cx));
            }
            let scrim = div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .h(px(SCRIM_HEIGHT))
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(black().opacity(0.), 0.),
                    linear_color_stop(black().opacity(0.78), 1.),
                ));
            return footer.child(
                div()
                    .relative()
                    .opacity(presence.progress)
                    .child(scrim)
                    .child(controls),
            );
        }
        footer
            .when(locked, |footer| {
                footer.child(div().flex().justify_end().p_2().child(
                    player::text_button("unlock-controls", "解锁控件", cx).on_click(
                        cx.listener(|view, _, window, cx| view.toggle_control_lock(window, cx)),
                    ),
                ))
            })
            .children(
                (self.options.progress_style != ProgressStyle::Hidden
                    && active.is_some_and(|status| status.duration > 0.))
                .then(|| self.progress_meter.clone()),
            )
    }

    fn fullscreen_action_panel(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let feedback = self.video_feedback();
        let relation = self
            .options
            .show_interactions
            .then(|| self.reaction_load_feedback(cx))
            .flatten();
        let panel = self.video_panel(ActionSite::Fullscreen, cx);
        (feedback.is_some() || relation.is_some() || panel.is_some()).then(|| {
            div()
                .id("fullscreen-options")
                .absolute()
                .bottom_full()
                .left_0()
                .mb_2()
                .w_full()
                .max_w(px(520.))
                .max_h(window.viewport_size().height * 0.55)
                .overflow_y_scroll()
                .block_mouse_except_scroll()
                .children((feedback.is_some() || relation.is_some()).then(|| {
                    div()
                        .rounded_md()
                        .bg(rgb(self.palette.player().surface))
                        .p_2()
                        .children(feedback)
                        .children(relation)
                }))
                .children(panel)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fullscreen_sidebar_does_not_change_the_video_stage() {
        let viewport = gpui_kit::size(px(1280.), px(800.));
        let closed = FullscreenLayout::new(viewport, None);
        assert_eq!(closed.stage, [1280., 800.]);
        for reveal in [0., 0.5, 1.] {
            let open = FullscreenLayout::new(viewport, Some((520.into(), reveal)));
            assert_eq!(open.stage, closed.stage);
            assert_eq!(open.dock_width(), closed.dock_width());
        }
    }

    #[test]
    fn fullscreen_clock_tracks_the_sidebar_without_resizing_the_dock() {
        let viewport = gpui_kit::size(px(1280.), px(800.));
        let closed = FullscreenLayout::new(viewport, None);
        let sliding = FullscreenLayout::new(viewport, Some((420.into(), 0.5)));
        assert_eq!(sliding.sidebar.unwrap().right(), px(-210.));
        assert_eq!(sliding.sidebar_inset(), 210.);
        assert_eq!(sliding.dock_width(), closed.dock_width());
        let open = FullscreenLayout::new(viewport, Some((420.into(), 1.)));
        assert_eq!(open.sidebar.unwrap().right(), px(0.));
        assert_eq!(open.sidebar_inset(), 420.);
        assert_eq!(open.dock_width(), closed.dock_width());

        let wide = gpui_kit::size(px(2560.), px(1440.));
        let closed = FullscreenLayout::new(wide, None);
        let open = FullscreenLayout::new(wide, Some((520.into(), 1.)));
        assert_eq!(closed.dock_width(), 960.);
        assert_eq!(open.dock_width(), closed.dock_width());
    }

    #[test]
    fn narrow_fullscreen_keeps_room_for_the_stage_and_dock_margins() {
        let open =
            FullscreenLayout::new(gpui_kit::size(px(640.), px(500.)), Some((520.into(), 1.)));
        assert_eq!(open.sidebar_inset(), 320.);
        assert!(open.stage[0] - open.dock_width() >= 2. * DOCK_SIDE_INSET);
    }

    #[test]
    fn fullscreen_auto_fills_the_viewport_without_overriding_explicit_fit() {
        let viewport = gpui_kit::size(px(1280.), px(800.));
        let inline = PlayerLayout::Inline([720., 405.]);
        let fullscreen = PlayerLayout::Fullscreen(FullscreenLayout::new(viewport, None));
        assert_eq!(inline.picture_fit(PictureFit::Auto), PictureFit::Auto);
        assert_eq!(fullscreen.picture_fit(PictureFit::Auto), PictureFit::Crop);
        assert_eq!(
            fullscreen.picture_fit(PictureFit::Original),
            PictureFit::Original
        );
    }

    #[test]
    fn controls_hide_only_after_the_latest_grace_period() {
        let now = Instant::now();
        let delay = player::control_delay(false);
        let grace = Visibility::Held.update(false, false, now, delay);
        let moved = grace.update(false, true, now + Duration::from_secs(1), delay);
        assert!(moved.update(false, false, now + delay, delay).shown());
        assert!(
            !moved
                .update(false, false, now + delay + Duration::from_secs(1), delay)
                .shown()
        );
    }

    #[test]
    fn releasing_a_hold_starts_a_fresh_grace_period() {
        let now = Instant::now();
        let delay = player::control_delay(true);
        let held = Visibility::Hidden.update(true, false, now, delay);
        let release = now + delay;
        let grace = held.update(false, false, release, delay);
        assert!(
            grace
                .update(false, false, release + Duration::from_secs(29), delay)
                .shown()
        );
        assert!(
            !grace
                .update(false, false, release + Duration::from_secs(30), delay)
                .shown()
        );
    }
}
