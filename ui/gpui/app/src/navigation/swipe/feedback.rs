use std::time::Duration;

use ui_core::time::FrameInstant as Instant;

use gpui_kit::{
    AnyElement, Bounds, ContentMask, Context, Div, Hsla, LineCap, LineJoin, PathBuilder, PathStyle,
    Pixels, Point, StrokeOptions, Window, canvas, div, point,
    prelude::*,
    px, rgb,
    assets::IconName,
    component::{Icon, Sizable, spinner::Spinner},
};

use super::{Direction, Preview};
use crate::MainView;
use crate::ui::{
    Palette,
    motion::{self, ease as ease_out},
};

const HEIGHT: f32 = 96.;
const REFRESH_WIDTH: f32 = 144.;
const HORIZONTAL_TRAVEL: f32 = 32.;
const POP_DURATION: Duration = motion::PAGE;
const REBOUND: Duration = Duration::from_millis(240);
const CONFIRM_DURATION: Duration = motion::MENU;

#[derive(Default)]
pub(super) struct SwipeCue {
    phase: Phase,
}

#[derive(Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Following {
        snapshot: Snapshot,
        snap: Option<Instant>,
    },
    Exiting {
        snapshot: Snapshot,
        exit: Exit,
        started_at: Instant,
    },
}

#[derive(Clone, Copy, PartialEq)]
struct Snapshot {
    direction: Direction,
    reveal: f32,
    opacity: f32,
    armed: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Exit {
    Cancelled,
    Confirmed,
}

struct Frame {
    snapshot: Snapshot,
    opacity: f32,
    scale_x: f32,
    scale_y: f32,
    translation: f32,
    arrow_scale: f32,
}

impl Snapshot {
    fn new(preview: Preview) -> Self {
        let distance = f32::from(preview.distance);
        Self {
            direction: preview.direction,
            reveal: travel(distance, HORIZONTAL_TRAVEL),
            opacity: (distance / 26.).min(1.),
            armed: preview.armed,
        }
    }
}

impl SwipeCue {
    pub(super) fn follow(&mut self, preview: Option<Preview>, cx: &mut Context<MainView>) {
        if let Some(preview) = preview {
            let snap = match self.phase {
                Phase::Following { snapshot, snap }
                    if preview.armed && preview.direction == snapshot.direction =>
                {
                    snap
                }
                _ => None,
            };
            self.set(Phase::Following { snapshot: Snapshot::new(preview), snap }, cx);
        } else if matches!(self.phase, Phase::Following { .. }) {
            self.set(Phase::Idle, cx);
        }
    }

    pub(super) fn arm(&mut self, preview: Preview, cx: &mut Context<MainView>) {
        self.set(
            Phase::Following {
                snapshot: Snapshot::new(preview),
                snap: (!cx.reduce_motion()).then(|| cx.background_executor().now()),
            },
            cx,
        );
    }

    pub(super) fn cancel(&mut self, cx: &mut Context<MainView>) {
        if let Phase::Following { snapshot, .. } = self.phase {
            self.exit(snapshot, Exit::Cancelled, cx);
        }
    }

    pub(super) fn clear_unconfirmed(&mut self, cx: &mut Context<MainView>) {
        if !matches!(self.phase, Phase::Exiting { exit: Exit::Confirmed, .. }) {
            self.set(Phase::Idle, cx);
        }
    }

    pub(super) fn confirm(&mut self, preview: Preview, cx: &mut Context<MainView>) {
        self.exit(Snapshot::new(preview), Exit::Confirmed, cx);
    }

    fn exit(&mut self, snapshot: Snapshot, exit: Exit, cx: &mut Context<MainView>) {
        let phase = if cx.reduce_motion() {
            Phase::Idle
        } else {
            Phase::Exiting {
                snapshot,
                exit,
                started_at: cx.background_executor().now(),
            }
        };
        self.set(phase, cx);
    }

    fn set(&mut self, phase: Phase, cx: &mut Context<MainView>) {
        if self.phase != phase {
            self.phase = phase;
            cx.notify();
        }
    }

    fn sample(&mut self, now: Instant, reduce_motion: bool) -> Option<(Frame, bool)> {
        match &mut self.phase {
            Phase::Idle => None,
            Phase::Following { snapshot, snap } => {
                let arrow_scale = pop(*snap, now, reduce_motion);
                if arrow_scale.is_none() {
                    *snap = None;
                }
                let mut frame = Frame::new(*snapshot);
                frame.arrow_scale = arrow_scale.unwrap_or(1.);
                Some((frame, arrow_scale.is_some()))
            }
            Phase::Exiting { snapshot, exit, started_at } => {
                let eased = match exit {
                    Exit::Cancelled => rebound(now, *started_at),
                    Exit::Confirmed => ease_out(progress(now, *started_at, CONFIRM_DURATION)),
                };
                if reduce_motion || eased >= 1. {
                    self.phase = Phase::Idle;
                    return None;
                }
                let mut frame = Frame::new(*snapshot);
                frame.opacity = 1. - eased;
                match exit {
                    Exit::Cancelled => frame.scale_x = frame.opacity,
                    Exit::Confirmed => {
                        let scale = lerp(1.04, 0.82, eased);
                        frame.scale_x = scale;
                        frame.scale_y = scale;
                        frame.translation = 8. * eased + snapshot.reveal * (1. - scale);
                    }
                }
                Some((frame, true))
            }
        }
    }

    pub(super) fn frame(
        &mut self,
        now: Instant,
        reduced: bool,
        palette: Palette,
        window: &mut Window,
    ) -> (f32, Option<AnyElement>) {
        let Some((frame, moving)) = self.sample(now, reduced) else {
            return (0., None);
        };
        if moving {
            window.request_animation_frame();
        }
        let shift = if reduced || matches!(self.phase, Phase::Exiting { exit: Exit::Confirmed, .. }) {
            0.
        } else {
            frame.snapshot.direction.sign() * frame.snapshot.reveal * frame.scale_x
        };
        let color = cue_color(palette, frame.snapshot.armed);
        let layer = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    frame.paint(bounds, color, window);
                });
            },
        )
        .absolute()
        .inset_0();
        (shift, Some(layer.into_any_element()))
    }
}

pub(super) fn surface(content: AnyElement, x: f32, y: f32) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .child(
            div()
                .relative()
                .left(px(x))
                .top(px(y))
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(content),
        )
}

pub(super) fn travel(distance: f32, limit: f32) -> f32 {
    limit * distance / (limit + distance.abs())
}

pub(super) fn rebound(now: Instant, started: Instant) -> f32 {
    ease_out(progress(now, started, REBOUND))
}

pub(super) fn pop(snap: Option<Instant>, now: Instant, reduced: bool) -> Option<f32> {
    const PEAK: f32 = 0.35;
    let t = progress(now, snap?, POP_DURATION);
    if reduced || t >= 1. {
        None
    } else if t < PEAK {
        Some(lerp(0.92, 1.26, ease_out(t / PEAK)))
    } else {
        Some(lerp(1.26, 1., ease_out((t - PEAK) / (1. - PEAK))))
    }
}

fn cue_color(palette: Palette, armed: bool) -> Hsla {
    rgb(if armed { palette.accent } else { palette.muted }).into()
}

pub(super) fn refresh_cue(
    height: f32,
    progress: f32,
    scale: f32,
    refreshing: bool,
    reduced: bool,
    palette: Palette,
) -> impl IntoElement {
    let color = cue_color(palette, refreshing || progress >= 1.);
    let size = px(17. * scale);
    let icon = if refreshing {
        Spinner::new()
            .icon(IconName::RefreshCw)
            .with_size(size)
            .into_any_element()
    } else {
        let angle = if reduced {
            0.
        } else {
            progress * std::f32::consts::TAU
        };
        Icon::new(IconName::RefreshCw)
            .size(size)
            .rotate(gpui_kit::Radians(angle))
            .into_any_element()
    };
    let curve = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let center = bounds.left() + bounds.size.width / 2.;
            let stretch = REFRESH_WIDTH.min(f32::from(bounds.size.width)) / HEIGHT;
            paint_outline(
                (height - 1.).max(0.),
                |depth, across| {
                    point(center + px((across - HEIGHT / 2.) * stretch), bounds.top() + px(depth))
                },
                color,
                window,
            );
        },
    )
    .absolute()
    .inset_0();
    div()
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(px(height))
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .text_color(color)
        .opacity(if refreshing { 1. } else { progress.sqrt() })
        .child(curve)
        .child(icon)
}

fn paint_outline(width: f32, at: impl Fn(f32, f32) -> Point<Pixels>, color: Hsla, window: &mut Window) {
    let mut outline = PathBuilder::stroke(px(1.));
    outline.move_to(at(0., 2.));
    outline.cubic_bezier_to(at(width, 32.), at(0., 14.), at(width, 16.));
    outline.line_to(at(width, 64.));
    outline.cubic_bezier_to(at(0., 94.), at(width, 80.), at(0., 82.));
    if let Ok(path) = outline.build() {
        window.paint_path(path, color.opacity(0.68));
    }
}

impl Frame {
    fn new(snapshot: Snapshot) -> Self {
        Self {
            snapshot,
            opacity: 1.,
            scale_x: 1.,
            scale_y: 1.,
            translation: 0.,
            arrow_scale: 1.,
        }
    }

    fn paint(self, bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
        let sign = self.snapshot.direction.sign();
        let edge = match self.snapshot.direction {
            Direction::Back => bounds.left(),
            Direction::Forward => bounds.right(),
        };
        let middle = bounds.top() + bounds.size.height / 2.;
        let width = self.snapshot.reveal;
        let at = |x: f32, y: f32| {
            point(
                edge + px(sign * (x * self.scale_x + self.translation)),
                middle + px((y - HEIGHT / 2.) * self.scale_y),
            )
        };
        let opacity = self.snapshot.opacity * self.opacity;
        paint_outline(width, at, color.opacity(opacity), window);

        let mut arrow = PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
            line_width: 1.5,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..StrokeOptions::default()
        }));
        let arrow_at = |x, y| at(width / 2. + x * self.arrow_scale, HEIGHT / 2. + y * self.arrow_scale);
        arrow.move_to(arrow_at(2.5, -5.));
        arrow.line_to(arrow_at(-2.5, 0.));
        arrow.line_to(arrow_at(2.5, 5.));
        if let Ok(path) = arrow.build() {
            let arrow_opacity = (width / 12.).min(1.);
            window.paint_path(path, color.opacity(arrow_opacity * opacity));
        }
    }
}

fn progress(now: Instant, started_at: Instant, duration: Duration) -> f32 {
    (now.saturating_duration_since(started_at).as_secs_f32() / duration.as_secs_f32()).min(1.)
}

fn lerp(start: f32, end: f32, amount: f32) -> f32 {
    start + (end - start) * amount
}

#[test]
fn navigation_moves_only_the_body_and_releases_without_shifting_the_destination() {
    use gpui_kit::{TestAppContext, TestDispatcher, VisualTestContext};

    struct Page(SwipeCue);

    impl Render for Page {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let palette = Palette::for_theme(&Default::default(), window);
            let (x, cue) =
                self.0
                    .frame(cx.background_executor().now(), cx.reduce_motion(), palette, window);
            let body = div().size_full().debug_selector(|| "body".into()).into_any_element();
            div()
                .flex()
                .flex_col()
                .size(px(300.))
                .child(div().h(px(40.)).debug_selector(|| "toolbar".into()))
                .child(surface(body, x, 0.).children(cue))
        }
    }

    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let (view, cx) = app.add_window_view(|_, _| Page(SwipeCue::default()));
    let draw = |cx: &mut VisualTestContext, phase| {
        view.update(cx, |page, cx| {
            page.0.phase = phase;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let toolbar = cx.debug_bounds("toolbar").unwrap();
        let body = cx.debug_bounds("body").unwrap();
        assert_eq!(toolbar.left(), px(0.));
        assert_eq!(toolbar.bottom(), body.top());
        assert_eq!(toolbar.size.width, body.size.width);
        body.left()
    };
    let snapshot = Snapshot::new(Preview {
        direction: Direction::Back,
        distance: px(96.),
        armed: true,
    });
    let follow = |snapshot| Phase::Following { snapshot, snap: None };
    let back = draw(cx, follow(snapshot));
    assert!(back > px(0.) && back < px(HORIZONTAL_TRAVEL));
    assert_eq!(
        draw(cx, follow(Snapshot { direction: Direction::Forward, ..snapshot })),
        -back
    );
    let now = cx.update(|_, cx| cx.background_executor().now());
    let exit = |exit, elapsed| Phase::Exiting { snapshot, exit, started_at: now - elapsed };
    let midway = draw(cx, exit(Exit::Cancelled, REBOUND / 2));
    assert!(midway > px(0.) && midway < back);
    assert_eq!(draw(cx, exit(Exit::Cancelled, REBOUND)), px(0.));
    assert_eq!(draw(cx, exit(Exit::Confirmed, Duration::ZERO)), px(0.));
    cx.update(|_, cx| cx.set_reduce_motion(true));
    assert_eq!(draw(cx, follow(snapshot)), px(0.));
}
