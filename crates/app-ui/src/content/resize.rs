use std::time::Duration;

use gpui_kit::{
    Context, CursorStyle, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PathBuilder, Pixels, Point, ScrollHandle, Task, Window,
    base::motion::{Presence, Transition},
    canvas,
    component::{WindowExt, scroll::Scrollbar},
    div, linear_color_stop, linear_gradient, point,
    prelude::*,
    px, relative, rgb,
};

use crate::{
    MainView,
    navigation::chrome::INSET,
    preferences::{BrowseWidth, Settings},
    ui::Palette,
};

use super::CardGrid;

const HIT_WIDTH: f32 = 12.;
const RAIL_GAP: f32 = 20.;
const MIN_RAIL_GAP: f32 = 2.;
const GUIDE_HEIGHT: f32 = 0.8;
const GRIP_WIDTH: f32 = 3.;
const TIP_TAPER: f32 = 0.3;
const SNAP_DISTANCE: f32 = 16.;
const DRAG_THRESHOLD: f32 = 3.;
const HOVER_DELAY: Duration = Duration::from_millis(135);
const HUD_FADE: Duration = Duration::from_millis(180);

#[derive(Clone, Copy)]
pub(super) struct BrowsePane {
    pane: f32,
    minimum: f32,
    maximum: f32,
}

impl BrowsePane {
    pub(super) fn new(pane: f32, settings: &Settings) -> Self {
        let scale = settings.scale();
        let maximum = (pane - 2. * INSET * scale.max(1.)).max(1.);
        Self {
            pane,
            minimum: (f32::from(settings.home_card_width) * scale).min(maximum),
            maximum,
        }
    }

    pub(super) fn width(self, preference: BrowseWidth) -> f32 {
        (self.pane * preference.fraction()).clamp(self.minimum, self.maximum)
    }

    pub(super) fn can_resize(self) -> bool {
        self.minimum < self.maximum
    }

    fn gutter(self, width: f32) -> f32 {
        (self.pane - width) / 2.
    }

    fn preview(self, press: &Press, x: Pixels) -> (f32, bool) {
        let delta = f32::from(x - press.position.x) * 2.;
        let width = press.width
            + match press.side {
                Side::Left => -delta,
                Side::Right => delta,
            };
        let fill = width >= self.maximum - SNAP_DISTANCE.min((self.maximum - self.minimum) / 2.);
        (
            if fill {
                self.maximum
            } else {
                width.max(self.minimum)
            },
            fill,
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

impl Side {
    fn position(self, element: Div, offset: f32) -> Div {
        match self {
            Self::Left => element.left(px(offset)),
            Self::Right => element.right(px(offset)),
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Left => "browse-width-left",
            Self::Right => "browse-width-right",
        }
    }
}

#[derive(Default)]
enum Hover {
    #[default]
    Idle,
    Pending {
        side: Side,
        _task: Task<()>,
    },
    Visible(Side),
}

impl Hover {
    fn side(&self) -> Option<Side> {
        match *self {
            Self::Idle => None,
            Self::Pending { side, .. } | Self::Visible(side) => Some(side),
        }
    }
}

struct Press {
    side: Side,
    position: Point<Pixels>,
    width: f32,
    pointer: Option<Pixels>,
    scroll: ScrollHandle,
    scroll_offset: Point<Pixels>,
}

#[derive(Default)]
pub(crate) struct BrowseResize {
    hover: Hover,
    press: Option<Press>,
    released: bool,
}

impl BrowseResize {
    pub(crate) fn pressed(&self) -> bool {
        self.press.is_some()
    }

    pub(super) fn width(&self, pane: BrowsePane, preference: BrowseWidth) -> f32 {
        self.preview(pane)
            .map_or_else(|| pane.width(preference), |(width, _)| width)
    }

    fn preview(&self, pane: BrowsePane) -> Option<(f32, bool)> {
        let press = self.press.as_ref()?;
        Some(pane.preview(press, press.pointer?))
    }
}

impl MainView {
    pub(crate) fn cancel_browse_resize(&mut self) -> bool {
        let active = self.browse_resize.hover.side().is_some()
            || self.browse_resize.press.is_some()
            || self.browse_resize.released;
        if let Some(press) = self.browse_resize.press.take()
            && press.pointer.is_some()
        {
            press.scroll.set_offset(press.scroll_offset);
        }
        self.browse_resize = BrowseResize::default();
        active
    }

    pub(super) fn browse_resize_available(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        window.is_window_active()
            && self.gallery.is_none()
            && !window.has_active_prompt()
            && !window.has_active_dialog(cx)
            && !window.has_active_sheet(cx)
    }

    pub(super) fn browse_resize_overlay(
        &mut self,
        pane: BrowsePane,
        width: f32,
        grid: CardGrid,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let gutter = pane.gutter(width);
        let scrollbar_width = f32::from(Scrollbar::width());
        let hit_width = HIT_WIDTH.min(gutter - scrollbar_width - MIN_RAIL_GAP);
        let rail_offset = (gutter - hit_width - RAIL_GAP).max(scrollbar_width);
        let preview = self.browse_resize.preview(pane);
        let dragging = preview.is_some();
        let resize_events = canvas(|_, _, _| {}, {
            let view = cx.weak_entity();
            move |_, (), window, _| {
                if dragging {
                    window.set_window_cursor_style(CursorStyle::ResizeLeftRight);
                }
                let move_view = view.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = move_view.update(cx, |view, cx| {
                            view.move_browse_resize(event, window, cx);
                        });
                    }
                });
                let view = view.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                        let _ = view.update(cx, |view, cx| {
                            view.finish_browse_resize(pane, event, window, cx);
                        });
                    }
                });
            }
        })
        .absolute()
        .inset_0();

        let fade = if self.browse_resize.released {
            HUD_FADE
        } else {
            Duration::ZERO
        };
        let presence = Presence::new("browse-width-hud", dragging)
            .transition(Transition::new(fade))
            .sample(window, cx);
        if !presence.should_render() {
            self.browse_resize.released = false;
        }
        let hud = presence.should_render().then(|| {
            let fill = preview.map_or(
                self.settings.browse_width == BrowseWidth::FILL,
                |(_, fill)| fill,
            );
            let label = if fill {
                "自适应填满".to_owned()
            } else {
                format!("{} 列 · {:.0} px", grid.columns, width)
            };
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(12.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .rounded_full()
                        .px_3()
                        .py_1()
                        .text_sm()
                        .bg(rgb(0x171717).opacity(0.82))
                        .text_color(rgb(0xffffff))
                        .opacity(presence.progress)
                        .child(label),
                )
        });
        let mut overlay = div()
            .absolute()
            .inset_0()
            .child(resize_events)
            .children(hud);
        for side in [Side::Left, Side::Right] {
            let visible =
                matches!(self.browse_resize.hover, Hover::Visible(current) if current == side);
            let rail = side
                .position(
                    div().absolute().top_0().bottom_0().w(px(hit_width)),
                    rail_offset,
                )
                .id(side.id())
                .flex()
                .items_center()
                .justify_center()
                .cursor(CursorStyle::ResizeLeftRight)
                .on_hover(cx.listener(move |view, &hovered, window, cx| {
                    view.hover_browse_rail(side, hovered, window, cx);
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |view, event, window, cx| {
                        view.press_browse_rail(side, width, event, window, cx);
                    }),
                )
                .children((dragging || visible).then(|| browse_guide(dragging, palette)));
            overlay = overlay.child(rail);
        }
        overlay
    }

    fn hover_browse_rail(
        &mut self,
        side: Side,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !hovered {
            if self.browse_resize.hover.side() == Some(side) {
                self.browse_resize.hover = Hover::Idle;
                cx.notify();
            }
            return;
        }
        if self.browse_resize.press.is_some() || !self.browse_resize_available(window, cx) {
            return;
        }
        self.browse_resize.hover = Hover::Pending {
            side,
            _task: cx.spawn_in(window, async move |view, cx| {
                cx.background_executor().timer(HOVER_DELAY).await;
                let _ = view.update_in(cx, |view, window, cx| {
                    if view.browse_resize_available(window, cx)
                        && matches!(view.browse_resize.hover, Hover::Pending { side: current, .. } if current == side)
                    {
                        view.browse_resize.hover = Hover::Visible(side);
                        cx.notify();
                    }
                });
            }),
        };
        cx.notify();
    }

    fn press_browse_rail(
        &mut self,
        side: Side,
        width: f32,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cx.has_active_drag() || !self.browse_resize_available(window, cx) {
            return;
        }
        let Some(page) = self.current_page() else {
            return;
        };
        let scroll = page.scroll.clone();
        cx.stop_propagation();
        self.browse_resize.press = Some(Press {
            side,
            position: event.position,
            width,
            pointer: None,
            scroll_offset: scroll.offset(),
            scroll,
        });
    }

    fn move_browse_resize(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(press) = self.browse_resize.press.as_mut() else {
            return;
        };
        if !event.dragging() {
            self.cancel_browse_resize();
            cx.notify();
            return;
        }
        let starting = press.pointer.is_none();
        if starting && (event.position.x - press.position.x).abs() < px(DRAG_THRESHOLD) {
            return;
        }
        press.pointer = Some(event.position.x);
        if !self.browse_resize_available(window, cx) {
            self.cancel_browse_resize();
            cx.notify();
            return;
        }
        if starting {
            self.stop_feed_preview(window, cx);
            self.browse_resize.hover = Hover::Idle;
            self.browse_resize.released = false;
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn finish_browse_resize(
        &mut self,
        pane: BrowsePane,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(press) = self.browse_resize.press.take() else {
            return;
        };
        if !self.browse_resize_available(window, cx) {
            if press.pointer.is_some() {
                press.scroll.set_offset(press.scroll_offset);
                cx.notify();
            }
            return;
        }
        cx.stop_propagation();
        if press.pointer.is_none() {
            if event.click_count == 2
                && (event.position - press.position).magnitude() < f64::from(DRAG_THRESHOLD)
                && self.settings.browse_width != BrowseWidth::default()
            {
                self.browse_resize.released = false;
                self.edit_settings(window, cx, |settings| {
                    settings.browse_width = BrowseWidth::default()
                });
            }
            return;
        }
        let (width, fill) = pane.preview(&press, event.position.x);
        let preference = if fill {
            BrowseWidth::FILL
        } else {
            BrowseWidth::from_fraction(width / pane.pane)
        };
        self.browse_resize.released = true;
        if preference != self.settings.browse_width {
            self.edit_settings(window, cx, |settings| settings.browse_width = preference);
        } else {
            cx.notify();
        }
    }
}

fn browse_guide(dragging: bool, palette: Palette) -> Div {
    let color = rgb(if dragging {
        palette.accent
    } else {
        palette.ink
    });
    let line = color.opacity(if dragging { 0.9 } else { 0.10 });
    let grip = color.opacity(if dragging { 0.9 } else { 0.35 });
    let half_width = px(if dragging { 1. } else { 0.5 });
    let taper = if dragging { TIP_TAPER } else { 0. };
    let rail = canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let center = bounds.center();
            let left = center.x - half_width;
            let right = center.x + half_width;
            for (tip, angle) in [(bounds.top(), 180.), (bounds.bottom(), 0.)] {
                let shoulder = tip + (center.y - tip) * taper;
                let mut path = PathBuilder::fill();
                path.move_to(point(center.x, tip));
                path.line_to(point(right, shoulder));
                path.line_to(point(right, center.y));
                path.line_to(point(left, center.y));
                path.line_to(point(left, shoulder));
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(
                        path,
                        linear_gradient(
                            angle,
                            linear_color_stop(line.opacity(0.), 0.),
                            linear_color_stop(line, 0.65),
                        ),
                    );
                }
            }
        },
    )
    .absolute()
    .inset_0();
    div()
        .relative()
        .h(relative(GUIDE_HEIGHT))
        .w(px(GRIP_WIDTH))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .child(rail)
        .child(div().w(px(GRIP_WIDTH)).h(px(36.)).rounded_full().bg(grip))
}
