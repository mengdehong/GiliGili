use std::time::{Duration, Instant};

use gpui_kit::{
    App, Context, Div, ElementId, HoverListenerMode, Pixels, Size, Stateful, Task, Window,
    base::motion::{Transition, transition},
    component::{
        Icon, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
    },
    deferred, div,
    prelude::*,
    px, rgb, rgba, white,
};
use media_core::playback::Phase;

use ui_core::preferences::media::PlayerSidebarWidth;
use ui_kit::ui::{self, theme::player as color};
use ui_kit::ui::player::{
    self,
    overlay::{ControlPolicy, ExpandedSidebar, ControlsOverlay, PlayerControls, bottom_scrim},
    shell::FULLSCREEN_SURFACE,
};

use super::{DetailView, PlaybackSurface, Progress, video::ActionSite};

const SCRIM_HEIGHT: f32 = 96.;
const DOCK_MAX_WIDTH: f32 = 960.;
const DOCK_RADIUS: Pixels = px(6.);
pub(super) const DOCK_SIDE_INSET: f32 = 24.;
pub(super) const DOCK_BOTTOM: f32 = 8.;

pub(super) struct ResumeNotice {
    position: Duration,
    remaining: Duration,
    timer: Option<(Instant, Task<()>)>,
}

impl ResumeNotice {
    pub(super) fn new(position: Duration, cx: &mut Context<DetailView>) -> Self {
        let mut notice = Self {
            position,
            remaining: Duration::from_secs(5),
            timer: None,
        };
        notice.set_hovered(false, cx);
        notice
    }

    fn set_hovered(&mut self, hovered: bool, cx: &mut Context<DetailView>) {
        if hovered {
            if let Some((start, _)) = self.timer.take() {
                self.remaining = self
                    .remaining
                    .saturating_sub(cx.background_executor().now().saturating_duration_since(start));
            }
        } else if self.timer.is_none() && !self.remaining.is_zero() {
            let delay = cx.background_executor().timer(self.remaining);
            self.timer = Some((
                cx.background_executor().now(),
                cx.spawn(async move |view, cx| {
                    delay.await;
                    let _ = view.update(cx, |view, cx| {
                        if let Some(notice) = &mut view.resume_notice {
                            notice.remaining = Duration::ZERO;
                            cx.notify();
                        }
                    });
                }),
            ));
        }
    }
}

fn resume_chip(
    position: Duration,
    layout: PlayerLayout,
    strip: Size<f32>,
    accent: u32,
    restart: Button,
    window: &Window,
    cx: &App,
) -> Stateful<Div> {
    let restart = restart
        .small()
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(rgb(accent).into())
                .hover_foreground(rgb(accent).blend(rgb(0xffffff).opacity(0.2)).into()),
        )
        .h(ui::rem(30.))
        .px(ui::rem(6.))
        .text_size(ui::rem(13.))
        .icon(Icon::empty().data(include_bytes!("../../../../assets/icons/custom/restart.svg")))
        .label("从头播放");
    let fullscreen = layout.fullscreen().is_some();
    let left = if fullscreen {
        (layout.stage()[0] - strip.width) / 2.
    } else {
        12. * ui::scale(window)
    };
    let bottom = strip.height + 8. + if fullscreen { DOCK_BOTTOM } else { 0. };
    div()
        .id("resume-prompt")
        .absolute()
        .left(px(left))
        .bottom(px(bottom))
        .flex()
        .items_center()
        .gap_1()
        .pl(ui::rem(10.))
        .pr(ui::rem(4.))
        .rounded(ui::rem(4.))
        .bg(rgba(color::OVERLAY))
        .text_size(ui::rem(13.))
        .text_color(rgb(color::INK).opacity(0.8))
        .child(format!("续播至 {}", super::timestamp(position.as_secs_f64())))
        .child(restart)
}

#[derive(Clone, Copy)]
pub(super) enum PlayerLayout {
    Inline([f32; 2]),
    Expanded(ExpandedLayout),
}

impl PlayerLayout {
    pub(super) fn stage(self) -> [f32; 2] {
        match self {
            Self::Inline(stage) => stage,
            Self::Expanded(layout) => layout.stage,
        }
    }

    pub(super) fn fullscreen(self) -> Option<ExpandedLayout> {
        match self {
            Self::Expanded(layout) if layout.mode == ExpandedPlayerMode::Fullscreen => Some(layout),
            _ => None,
        }
    }

    pub(super) fn overlay_inset(self) -> f32 {
        match self {
            Self::Expanded(layout) => layout.overlay_inset(),
            Self::Inline(_) => 0.,
        }
    }

    fn overlay_right_inset(self) -> f32 {
        match self {
            Self::Expanded(layout) if !layout.sidebar.is_some_and(|sidebar| sidebar.pushes_stage()) => {
                layout.overlay_inset()
            }
            _ => 0.,
        }
    }

    fn sidebar_overlays_stage(self) -> bool {
        match self {
            Self::Expanded(layout) => layout.sidebar.is_some_and(|sidebar| !sidebar.pushes_stage()),
            Self::Inline(_) => false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ExpandedPlayerMode {
    Fullscreen,
    Theater,
}

#[derive(Clone, Copy)]
pub(super) struct ExpandedLayout {
    mode: ExpandedPlayerMode,
    scale: f32,
    pub(super) stage: [f32; 2],
    pub(super) sidebar: Option<SidebarLayout>,
}

#[derive(Clone, Copy)]
pub(super) struct SidebarLayout {
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) geometry: ExpandedSidebar,
    bottom_inset: f32,
}

impl SidebarLayout {
    pub(super) fn pushes_stage(self) -> bool {
        self.geometry.pushes_stage()
    }

    pub(super) fn right(self) -> Pixels {
        self.geometry.right()
    }

    pub(super) fn bottom_inset(self) -> f32 {
        self.bottom_inset
    }
}

impl ExpandedLayout {
    fn new(
        mode: ExpandedPlayerMode,
        viewport: Size<Pixels>,
        sidebar: Option<(PlayerSidebarWidth, f32)>,
        scale: f32,
    ) -> Self {
        let width = f32::from(viewport.width).max(1.);
        let theater = mode == ExpandedPlayerMode::Theater;
        let sidebar = sidebar.map(|(preferred, reveal)| {
            let geometry =
                ExpandedSidebar::new(width, preferred.fits(width / scale), reveal, theater, scale);
            SidebarLayout {
                width: geometry.width,
                height: f32::from(viewport.height),
                geometry,
                bottom_inset: if theater && !geometry.pushes_stage() {
                    player::vod_strip_height(scale)
                } else {
                    0.
                },
            }
        });
        let reserved = sidebar
            .filter(|sidebar| sidebar.pushes_stage())
            .map_or(0., |sidebar| sidebar.geometry.visible_width);
        Self {
            mode,
            scale,
            stage: [width - reserved, f32::from(viewport.height).max(1.)],
            sidebar,
        }
    }

    pub(super) fn overlay_inset(self) -> f32 {
        self.sidebar
            .filter(|sidebar| !sidebar.pushes_stage())
            .map_or(0., |sidebar| sidebar.geometry.visible_width)
    }

    pub(super) fn dock_width(self) -> f32 {
        let width = self.stage[0];
        (width * 0.72)
            .min(width - 2. * DOCK_SIDE_INSET)
            .clamp(1., DOCK_MAX_WIDTH * self.scale.max(1.))
    }
}

impl PlayerControls for DetailView {
    fn controls_overlay(&mut self) -> &mut ControlsOverlay {
        &mut self.overlay
    }

    fn hint(&mut self) -> &mut player::Hint {
        &mut self.hint
    }

    fn toggle_playback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle(window, cx);
    }

    fn step_volume(
        &mut self,
        delta: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> player::VolumeHint {
        self.on_volume_action(player::volume::VolumeAction::Step(delta), window, cx);
        self.volume_hint()
    }

    fn control_policy(&self, window: &Window, cx: &gpui_kit::App) -> Option<ControlPolicy> {
        if self.surface != PlaybackSurface::Page
            || self.player_window.shows_placeholder()
            || self.controls_locked(window)
        {
            return None;
        }
        let playing = self.playback.active().is_some_and(|active| {
            matches!(active.progress, Progress::Following | Progress::Seeking { .. })
                && active.status.phase == Phase::Playing
        });
        let fullscreen = self.is_player_fullscreen(window);
        let held = !playing
            || self.media.audio_only
            || self.controls_focus.contains_focused(window, cx)
            || fullscreen && player::input::editing_input(window)
            || fullscreen
                && !self.focus.is_focused(window)
                && self.focus.contains_focused(window, cx)
                && !self.player_sidebar_focus.contains_focused(window, cx)
            || self.control_menu.active().is_some()
            || self.tools.panel_open()
            || self.subtitle_dragging(cx);
        let hide_cursor = (fullscreen || self.is_theater(window))
            && !self.player_sidebar_open()
            && self.shortcut_hints.is_empty();
        Some(ControlPolicy { held, hide_cursor })
    }
}

impl DetailView {
    pub(super) fn expanded_player_mode(&self, window: &Window) -> Option<ExpandedPlayerMode> {
        if self.is_player_fullscreen(window) {
            Some(ExpandedPlayerMode::Fullscreen)
        } else {
            self.is_theater(window).then_some(ExpandedPlayerMode::Theater)
        }
    }

    pub(super) fn player_sidebar_viewport_width(&self, window: &Window) -> f32 {
        if self.is_player_fullscreen(window) {
            f32::from(gpui_kit::component::window_content_size(window).width)
        } else {
            self.content_width
        }
    }

    pub(super) fn expanded_layout(
        &self,
        mode: ExpandedPlayerMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ExpandedLayout {
        let suspended = window.is_fullscreen_transitioning() || self.controls_locked(window);
        let open = !suspended && self.player_sidebar_open();
        let reveal = transition(
            (ElementId::View(cx.entity_id()), "player-sidebar-slide"),
            if open { 1. } else { 0. },
            Transition::new(if suspended {
                Duration::ZERO
            } else {
                ui_kit::ui::motion::SIDEBAR
            }),
            window,
            cx,
        );
        let viewport = match mode {
            ExpandedPlayerMode::Fullscreen => gpui_kit::component::window_content_size(window),
            ExpandedPlayerMode::Theater => {
                gpui_kit::size(px(self.player_sidebar_viewport_width(window)), px(self.content_height))
            }
        };
        ExpandedLayout::new(
            mode,
            viewport,
            (open || reveal > 0.).then(|| (self.player_sidebar_width(cx), reveal)),
            ui_kit::ui::scale(window),
        )
    }

    pub(super) fn controls_shown(&self, window: &Window) -> bool {
        (self.overlay.shown() || !self.shortcut_hints.is_empty())
            && !self.controls_locked(window)
            && !window.is_fullscreen_transitioning()
    }

    pub(super) fn refresh_controls(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.update_controls(false, window, cx);
    }

    pub(super) fn show_controls(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.update_controls(true, window, cx);
    }

    fn resume_prompt(
        &mut self,
        layout: PlayerLayout,
        visible: bool,
        strip: Size<f32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let notice = self.resume_notice.as_mut()?;
        if !visible || self.timeline_preview.read(cx).is_active() {
            notice.set_hovered(false, cx);
            return None;
        }
        let presence = player::presence(
            (ElementId::View(cx.entity_id()), "resume-prompt"),
            !notice.remaining.is_zero(),
            false,
            window,
            cx,
        );
        if !presence.should_render() {
            self.resume_notice = None;
            return None;
        }
        let restart = Button::new("restart-resume").on_click(cx.listener(|view, _, window, cx| {
            view.resume_notice = None;
            view.seek_to_time(Duration::ZERO, window, cx);
            cx.notify();
        }));
        Some(
            resume_chip(
                notice.position,
                layout,
                strip,
                self.palette.player().accent,
                restart,
                window,
                cx,
            )
            .opacity(presence.progress)
            .on_hover(cx.listener(|view, &hovered, _, cx| {
                if let Some(notice) = &mut view.resume_notice {
                    notice.set_hovered(hovered, cx);
                }
            })),
        )
    }

    pub(super) fn vod_overlay(
        &mut self,
        layout: PlayerLayout,
        foreground_clear: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let transitioning = window.is_fullscreen_transitioning();
        let locked = self.controls_locked(window);
        let immediate = locked
            || transitioning
            || (window.last_input_was_keyboard() && self.controls_focus.contains_focused(window, cx));
        let presence = player::presence(
            ElementId::View(cx.entity_id()),
            self.controls_shown(window),
            immediate,
            window,
            cx,
        );
        self.sync_subtitle_overlay_for_render(window, cx);
        let footer = div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .child(self.subtitle_overlay.clone());
        let width = self.controls.read(cx).width;
        let scale = player::control_scale(ui::scale(window), width, 336.);
        let height = player::vod_strip_height(scale);
        let prompt = self.resume_prompt(
            layout,
            foreground_clear && !locked && !transitioning && self.playback.is_active(),
            Size { width, height },
            window,
            cx,
        );
        if transitioning {
            return footer;
        }
        let active = self.playback.active().map(|active| &active.status);
        if presence.should_render() {
            let markers =
                self.timeline_overlay(active.map(AsRef::as_ref), layout.fullscreen().is_some(), cx);
            let controls = div()
                .id(("vod-controls", usize::from(layout.fullscreen().is_some())))
                .relative()
                .track_focus(&self.controls_focus)
                .block_mouse_except_scroll()
                .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
                .on_hover(cx.listener(|view, hovered, window, cx| {
                    view.overlay.strip_hovered = *hovered;
                    view.refresh_controls(window, cx);
                }))
                .child(ui_kit::ui::page::scaled_content(scale, self.control_strip(height)))
                .children(markers)
                .child(ui_kit::ui::page::scaled_content(scale, self.timeline_preview.clone()));
            if let Some(layout) = layout.fullscreen() {
                let dock = controls
                    .w(px(width))
                    .h(px(height))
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
                let footer = footer.pb(px(DOCK_BOTTOM + height)).child(dock).children(prompt);
                return div().absolute().inset_0().child(footer).child(self.fullscreen_header(
                    layout,
                    presence.progress,
                    window,
                    cx,
                ));
            }
            let strip = div()
                .relative()
                .opacity(presence.progress)
                .child(bottom_scrim(SCRIM_HEIGHT))
                .child(controls);
            return if foreground_clear && layout.sidebar_overlays_stage() {
                footer.child(deferred(strip)).children(prompt.map(deferred))
            } else {
                footer.child(strip).children(prompt)
            };
        }
        footer
            .children(prompt)
            .when(locked, |footer| {
                footer.child(div().flex().justify_end().p_2().child(
                    player::text_button("unlock-controls", "解锁控件", cx).on_click(
                        cx.listener(|view, _, window, cx| view.toggle_control_lock(window, cx)),
                    ),
                ))
            })
            .when_some(
                ui_core::playlist::progress_height(self.options.progress_style),
                |footer, height| {
                    let Some(status) = active.filter(|status| status.duration > 0.) else {
                        return footer;
                    };
                    footer
                        .child(self.progress_meter.clone())
                        .when(layout.fullscreen().is_some(), |footer| {
                            footer.children(self.meter_markers(status.duration, height))
                        })
                },
            )
    }

    pub(super) fn online_viewers_badge(&self, layout: PlayerLayout, window: &Window) -> Option<Div> {
        use ui_core::preferences::media::OnlineViewersPosition;

        let position = self.media_prefs.online_viewers;
        if position == OnlineViewersPosition::Off
            || self.media.audio_only
            || !self.playback_kind().is_online()
            || !self.playback.is_active()
        {
            return None;
        }
        let total = self.tools.online_viewers.as_ref()?.total.as_ref()?;
        let fullscreen = layout.fullscreen().is_some();
        let sidebar_inset = layout.overlay_right_inset();
        let scale = player::control_scale(ui_kit::ui::scale(window), layout.stage()[0], 336.);
        let dock_offset = if fullscreen {
            player::vod_strip_height(scale) + 20.
        } else {
            player::vod_strip_height(scale) * 0.5 + 20.
        };
        let top_inset = if fullscreen {
            player::FULLSCREEN_HEADER_HEIGHT + 10.
        } else {
            12.
        };
        let badge = div()
            .absolute()
            .rounded_full()
            .bg(gpui_kit::black().opacity(0.45))
            .px_2p5()
            .py_1()
            .flex()
            .items_center()
            .gap_1p5()
            .text_size(ui::rem(12.))
            .text_color(white().opacity(0.92))
            .font_features(ui::tabular_numbers())
            .child(div().size(px(6.)).flex_none().rounded_full().bg(rgb(0x7ee787)))
            .child(format!("{total} 人在看"));
        Some(match position {
            OnlineViewersPosition::TopLeft => badge.top(px(top_inset)).left_3(),
            OnlineViewersPosition::TopRight => {
                badge.top(px(top_inset.max(48.))).right(px(12. + sidebar_inset))
            }
            OnlineViewersPosition::BottomLeft => badge.bottom(px(dock_offset)).left_3(),
            OnlineViewersPosition::BottomRight => {
                badge.bottom(px(dock_offset)).right(px(12. + sidebar_inset))
            }
            OnlineViewersPosition::Off => return None,
        })
    }

    fn fullscreen_action_panel(&self, window: &Window, cx: &Context<Self>) -> Option<impl IntoElement> {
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
                .max_h(gpui_kit::component::window_content_size(window).height * 0.55)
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

    fn fullscreen(viewport: Size<Pixels>, sidebar: Option<(PlayerSidebarWidth, f32)>) -> ExpandedLayout {
        ExpandedLayout::new(ExpandedPlayerMode::Fullscreen, viewport, sidebar, 1.)
    }

    #[test]
    fn resume_chip_stays_above_the_strip_and_aligns_with_the_fullscreen_dock() {
        use gpui_kit::{TestAppContext, TestDispatcher, size};

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        struct Stage(PlayerLayout, Size<f32>, bool);

        impl Render for Stage {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                window.set_rem_size(ui::BASE_REM_SIZE);
                let [width, height] = self.0.stage();
                div().relative().w(px(width)).h(px(height)).child(
                    resume_chip(
                        Duration::from_secs(36001),
                        self.0,
                        self.1,
                        ui::Palette::DARK.accent,
                        Button::new("restart").on_click(cx.listener(|stage, _, _, _| stage.2 = true)),
                        window,
                        cx,
                    )
                    .debug_selector(|| "resume".into()),
                )
            }
        }

        for width in [360., 640., 2560.] {
            let viewport = size(px(width), px(480.));
            let full = fullscreen(viewport, Some((420.into(), 1.)));
            for layout in [PlayerLayout::Inline([width, 480.]), PlayerLayout::Expanded(full)] {
                let dock = layout.fullscreen();
                let strip =
                    size(dock.map_or(width, ExpandedLayout::dock_width), player::vod_strip_height(1.));
                let (stage, cx) = app.add_window_view(|_, _| Stage(layout, strip, false));
                cx.run_until_parked();
                let bounds = cx.debug_bounds("resume").unwrap();
                let expected = if dock.is_some() {
                    (width - strip.width) / 2.
                } else {
                    12.
                };
                assert!((bounds.left() - px(expected)).abs() <= px(1.));
                assert!(bounds.right() <= viewport.width);
                assert_eq!(bounds.size.height, px(30.));
                let inset = if dock.is_some() { DOCK_BOTTOM } else { 0. };
                assert_eq!(bounds.bottom(), viewport.height - px(strip.height + inset + 8.));
                if width == 360. {
                    let action = gpui_kit::point(bounds.right() - px(24.), bounds.center().y);
                    cx.simulate_click(action, Default::default());
                    assert!(cx.update(|_, cx| stage.read(cx).2));
                }
            }
        }
    }

    #[test]
    fn theater_reserves_side_space_only_in_wide_viewports() {
        let wide = gpui_kit::size(px(1440.), px(800.));
        let narrow = gpui_kit::size(px(1000.), px(800.));
        let closed = ExpandedLayout::new(ExpandedPlayerMode::Theater, wide, None, 1.);
        assert_eq!(closed.stage, [1440., 800.]);
        let opening =
            ExpandedLayout::new(ExpandedPlayerMode::Theater, wide, Some((420.into(), 0.5)), 1.);
        assert_eq!(opening.stage, [1230., 800.]);
        assert_eq!(opening.sidebar.unwrap().right(), px(-210.));
        let wide_open =
            ExpandedLayout::new(ExpandedPlayerMode::Theater, wide, Some((420.into(), 1.)), 1.);
        assert_eq!(wide_open.stage, [1020., 800.]);
        assert_eq!(wide_open.overlay_inset(), 0.);
        let narrow_open =
            ExpandedLayout::new(ExpandedPlayerMode::Theater, narrow, Some((420.into(), 1.)), 1.);
        assert_eq!(narrow_open.stage, [1000., 800.]);
        assert_eq!(narrow_open.overlay_inset(), 420.);
        assert_eq!(narrow_open.sidebar.unwrap().bottom_inset(), player::vod_strip_height(1.));
    }

    #[test]
    fn theater_drawer_tracks_zoom_without_changing_the_saved_width() {
        let saved = PlayerSidebarWidth::from(400);
        for scale in [0.5, 1., 1.25, 1.5, 2.] {
            let layout = ExpandedLayout::new(
                ExpandedPlayerMode::Theater,
                gpui_kit::size(px(1440.), px(800.)),
                Some((saved, 1.)),
                scale,
            );
            let drawer = layout.sidebar.unwrap();
            assert_eq!(drawer.width, (400_f32 * scale).min(720.));
            assert_eq!(drawer.pushes_stage(), 1440. / scale >= 1240.);
            assert_eq!(
                layout.stage[0],
                if drawer.pushes_stage() {
                    1440. - drawer.width
                } else {
                    1440.
                }
            );
        }
    }

    #[test]
    fn theater_placement_does_not_switch_while_dragging_the_sidebar() {
        for width in [320, 520] {
            let wide = ExpandedLayout::new(
                ExpandedPlayerMode::Theater,
                gpui_kit::size(px(1240.), px(800.)),
                Some((width.into(), 1.)),
                1.,
            );
            let narrow = ExpandedLayout::new(
                ExpandedPlayerMode::Theater,
                gpui_kit::size(px(1239.), px(800.)),
                Some((width.into(), 1.)),
                1.,
            );
            assert_eq!(wide.stage[0], 1240. - f32::from(width));
            assert_eq!(narrow.stage[0], 1239.);
        }
    }

    #[test]
    fn fullscreen_sidebar_does_not_change_the_video_stage() {
        let viewport = gpui_kit::size(px(1280.), px(800.));
        let closed = fullscreen(viewport, None);
        assert_eq!(closed.stage, [1280., 800.]);
        for reveal in [0., 0.5, 1.] {
            let open = fullscreen(viewport, Some((520.into(), reveal)));
            assert_eq!(open.stage, closed.stage);
            assert_eq!(open.dock_width(), closed.dock_width());
        }
    }

    #[test]
    fn fullscreen_clock_tracks_the_sidebar_without_resizing_the_dock() {
        let viewport = gpui_kit::size(px(1280.), px(800.));
        let closed = fullscreen(viewport, None);
        let sliding = fullscreen(viewport, Some((420.into(), 0.5)));
        assert_eq!(sliding.sidebar.unwrap().right(), px(-210.));
        assert_eq!(sliding.overlay_inset(), 210.);
        assert_eq!(sliding.dock_width(), closed.dock_width());
        let open = fullscreen(viewport, Some((420.into(), 1.)));
        assert_eq!(open.sidebar.unwrap().right(), px(0.));
        assert_eq!(open.overlay_inset(), 420.);
        assert_eq!(open.dock_width(), closed.dock_width());

        let wide = gpui_kit::size(px(2560.), px(1440.));
        let closed = fullscreen(wide, None);
        let open = fullscreen(wide, Some((520.into(), 1.)));
        assert_eq!(closed.dock_width(), 960.);
        assert_eq!(open.dock_width(), closed.dock_width());
    }

    #[test]
    fn narrow_fullscreen_keeps_room_for_the_stage_and_dock_margins() {
        let open = fullscreen(gpui_kit::size(px(640.), px(500.)), Some((520.into(), 1.)));
        assert_eq!(open.overlay_inset(), 320.);
        assert!(open.stage[0] - open.dock_width() >= 2. * DOCK_SIDE_INSET);
    }
}
