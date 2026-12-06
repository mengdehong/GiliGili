use gpui_kit::{
    App, Context, Entity, FocusHandle, Window,
    base::slider::{Slider, SliderIndicator, SliderState, SliderThumb, SliderTrack},
    component::ActiveTheme,
    div,
    prelude::*,
    px, relative, rgb,
};
use media_core::playback::{ProgressStyle, Status};

use crate::ui::theme::player as player_color;

use super::{DetailView, Playback, Progress};

pub(super) const STRIP_INSET: f32 = 12.;

#[derive(Clone, Copy, Default)]
struct Sample {
    position: f64,
    duration: f64,
    seekable: bool,
    dragging: bool,
}

impl Sample {
    fn fraction(self) -> f32 {
        if self.duration > 0. {
            (self.position / self.duration).clamp(0., 1.) as f32
        } else {
            0.
        }
    }
}

impl From<(&Status, &Progress)> for Sample {
    fn from((status, progress): (&Status, &Progress)) -> Self {
        Self {
            position: progress.position(status.position),
            duration: status.duration,
            seekable: super::seek::can_seek(status),
            dragging: matches!(progress, Progress::Dragging(_)),
        }
    }
}

pub(super) struct ProgressViews {
    pub(super) track: Entity<ProgressTrack>,
    pub(super) time: Entity<ProgressTime>,
    latest: Sample,
    visible: bool,
    accent: u32,
}

impl ProgressViews {
    pub(super) fn new(slider: &Entity<SliderState>, focus: &FocusHandle, cx: &mut App) -> Self {
        Self {
            track: cx.new(|_| ProgressTrack {
                slider: slider.clone(),
                focus: focus.clone(),
                paint: Paint::default(),
                accent: player_color::INK,
                seekable: false,
            }),
            time: cx.new(|_| ProgressTime::default()),
            latest: Sample::default(),
            visible: false,
            accent: player_color::INK,
        }
    }

    fn sync(
        &mut self,
        sample: Sample,
        visible: bool,
        force: bool,
        accent: u32,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.latest = sample;
        let was_visible = std::mem::replace(&mut self.visible, visible);
        let accent_changed = std::mem::replace(&mut self.accent, accent) != accent;
        if !was_visible && !visible && !force && !accent_changed {
            return;
        }
        self.refresh(force, window, cx);
    }

    fn refresh(&self, force: bool, window: &mut Window, cx: &mut App) {
        let sample = self.latest;
        let visible = self.visible;
        let accent = self.accent;
        self.track.update(cx, |track, cx| {
            let width =
                f32::from(track.slider.read(cx).bounds().size.width) * window.scale_factor();
            let changed = track.paint.update(sample.fraction(), width, visible, force);
            if track.seekable != sample.seekable || track.accent != accent || changed {
                track.seekable = sample.seekable;
                track.accent = accent;
                cx.notify();
            }
            if (visible || force) && !sample.dragging {
                let fraction = track.paint.fraction;
                if track.slider.read(cx).percentage().end != fraction {
                    track
                        .slider
                        .update(cx, |slider, cx| slider.set_value(fraction, window, cx));
                }
            }
        });
        self.time.update(cx, |time, cx| {
            if (visible || force) && time.label.update(sample) {
                cx.notify();
            }
        });
    }
}

#[derive(Default)]
struct Paint {
    active: bool,
    fraction: f32,
}

impl Paint {
    fn update(&mut self, fraction: f32, width: f32, active: bool, force: bool) -> bool {
        let revealed = active && !self.active;
        self.active = active;
        let moved = (fraction - self.fraction).abs() * width >= 1.;
        if (force || revealed || active && moved) && self.fraction != fraction {
            self.fraction = fraction;
            true
        } else {
            false
        }
    }
}

pub(super) struct ProgressTrack {
    slider: Entity<SliderState>,
    focus: FocusHandle,
    paint: Paint,
    accent: u32,
    seekable: bool,
}

impl Render for ProgressTrack {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = rgb(self.accent);
        let disabled = !self.seekable;
        let percent = self.slider.read(cx).percentage().end.clamp(0., 1.);
        let focused = self.focus.is_focused(window);
        Slider::new(&self.slider)
            .accessibility_label("播放进度")
            .track_focus(&self.focus.clone().tab_stop(!disabled || focused))
            .disabled(disabled)
            .h(px(24.))
            .w_full()
            .child(
                SliderTrack::new(&self.slider)
                    .disabled(disabled)
                    .h_full()
                    .w_full()
                    .flex()
                    .items_center()
                    .child(
                        SliderIndicator::new(&self.slider)
                            .relative()
                            .w_full()
                            .h(px(4.))
                            .rounded(px(2.))
                            .bg(rgb(player_color::TRACK))
                            .child(
                                div()
                                    .w(relative(percent))
                                    .h_full()
                                    .rounded(px(2.))
                                    .bg(accent),
                            )
                            .when(!disabled, |track| {
                                track.child(
                                    SliderThumb::new(&self.slider)
                                        .absolute()
                                        .left(relative(percent))
                                        .top(px(-3.))
                                        .ml(px(-5.))
                                        .size(px(10.))
                                        .rounded_full()
                                        .bg(accent)
                                        .when(focused, |thumb| {
                                            thumb.child(
                                                div()
                                                    .absolute()
                                                    .inset(px(-3.))
                                                    .rounded_full()
                                                    .border_1()
                                                    .border_color(rgb(player_color::INK)),
                                            )
                                        }),
                                )
                            }),
                    ),
            )
    }
}

#[derive(Default, PartialEq, Eq)]
struct TimeLabel {
    position: u64,
    duration: u64,
}

impl TimeLabel {
    fn update(&mut self, sample: Sample) -> bool {
        let current = Self {
            position: sample.position as u64,
            duration: sample.duration as u64,
        };
        if *self == current {
            return false;
        }
        *self = current;
        true
    }
}

#[derive(Default)]
pub(super) struct ProgressTime {
    label: TimeLabel,
}

impl Render for ProgressTime {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hours = self.label.duration >= 3600;
        let position = display_time(self.label.position, hours);
        let duration = display_time(self.label.duration, hours);
        div()
            .text_size(px(11.))
            .font_family(cx.theme().mono_font_family.clone())
            .line_height(px(16.))
            .whitespace_nowrap()
            .child(format!("{position} / {duration}"))
    }
}

fn display_time(seconds: u64, hours: bool) -> String {
    if hours {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

pub(super) struct ProgressMeter {
    paint: Paint,
    style: ProgressStyle,
}

impl Default for ProgressMeter {
    fn default() -> Self {
        Self {
            paint: Paint::default(),
            style: ProgressStyle::Hidden,
        }
    }
}

impl Render for ProgressMeter {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let height = if self.style == ProgressStyle::Thin {
            2.
        } else {
            4.
        };
        div()
            .w_full()
            .h(px(height))
            .bg(rgb(player_color::TRACK))
            .child(
                div()
                    .h_full()
                    .w(relative(self.paint.fraction))
                    .bg(rgb(player_color::INK)),
            )
    }
}

impl DetailView {
    pub(super) fn sync_progress(&self, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.surface != super::PlaybackSurface::Page
            || self.player_window.shows_placeholder()
            || !window.visibility().is_visible()
        {
            return;
        }
        let sample = match &self.playback {
            Playback::Active {
                status, progress, ..
            } => Sample::from((status, progress)),
            _ => Sample::default(),
        };
        let force = force
            || !matches!(&self.playback, Playback::Active { status, progress: Progress::Following, .. } if status.phase == super::Phase::Playing);
        let scale = window.scale_factor();
        let accent = self.palette.player().accent;
        if self.is_player_fullscreen(window) {
            let width = f32::from(window.viewport_size().width);
            let bars = self.fullscreen_controls_shown(window, cx);
            let style = self.options.progress_style;
            let meter = !bars && style != ProgressStyle::Hidden && sample.duration > 0.;
            self.fullscreen_controls.update(cx, |controls, cx| {
                controls
                    .progress
                    .sync(sample, bars, bars && force, accent, window, cx)
            });
            self.progress_meter.update(cx, |meter_view, cx| {
                let moved = meter_view.paint.update(
                    sample.fraction(),
                    width * scale,
                    meter,
                    meter && force,
                );
                if moved || meter_view.style != style {
                    meter_view.style = style;
                    cx.notify();
                }
            });
        } else {
            let visible = !matches!(&self.playback, Playback::Active { status, .. } if status.phase == super::Phase::Playing)
                || sample.dragging
                || window.is_window_active() && self.inline_player_hovered
                || self.progress_focus.is_focused(window)
                || window.last_input_was_keyboard() && self.focus.contains_focused(window, cx)
                || self.control_menu.active().is_some()
                || self.tools.panel_open();
            self.inline_controls.update(cx, |controls, cx| {
                controls
                    .progress
                    .sync(sample, visible, force, accent, window, cx);
                if std::mem::replace(&mut controls.visible, visible) != visible {
                    cx.notify();
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Paint, Sample, TimeLabel};

    #[test]
    fn hidden_progress_keeps_its_visual_position_until_revealed() {
        let mut paint = Paint::default();
        assert!(paint.update(0.25, 128., true, false));
        assert!(!paint.update(0.5, 128., false, false));
        assert_eq!(paint.fraction, 0.25);
        assert!(paint.update(0.5, 128., true, false));
        assert_eq!(paint.fraction, 0.5);
    }

    #[test]
    fn routine_motion_repaints_after_one_physical_pixel() {
        let mut paint = Paint::default();
        assert!(paint.update(0.5, 128., true, false));
        assert!(!paint.update(0.5 + 1. / 256., 128., true, false));
        assert!(paint.update(0.5 + 1. / 128., 128., true, false));
    }

    #[test]
    fn routine_time_updates_only_when_the_displayed_second_changes() {
        let mut time = TimeLabel::default();
        let mut sample = Sample {
            position: 42.1,
            duration: 100.,
            ..Sample::default()
        };
        assert!(time.update(sample));
        sample.position = 42.9;
        assert!(!time.update(sample));
        sample.position = 43.;
        assert!(time.update(sample));
    }
}
