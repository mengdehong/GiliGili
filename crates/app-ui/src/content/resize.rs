use std::time::Duration;

use gpui_kit::{
    Axis, Context, CursorStyle, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, ScrollHandle, Window,
    base::{
        ResizeHandleState,
        motion::{Presence, Transition},
    },
    canvas,
    component::scroll::Scrollbar,
    div,
    prelude::*,
    px, rgb,
};

use crate::{
    MainView,
    navigation::chrome::INSET,
    preferences::{BrowseWidth, Settings},
    ui::{
        Palette,
        split::{resize_rail, resize_rail_available},
    },
};

use super::CardGrid;

const HIT_WIDTH: f32 = 12.;
const READING_MIN_WIDTH: f32 = 440.;
const RAIL_GAP: f32 = 20.;
const MIN_RAIL_GAP: f32 = 2.;
const SNAP_DISTANCE: f32 = 16.;
const DRAG_THRESHOLD: f32 = 3.;
const HUD_FADE: Duration = Duration::from_millis(180);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReadingPage {
    DynamicsFeed,
    DynamicDetail,
}

impl ReadingPage {
    pub(crate) fn default_width(self) -> f32 {
        match self {
            Self::DynamicsFeed => 644.,
            Self::DynamicDetail => 720.,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResizeTarget {
    Browse,
    Reading(ReadingPage),
}

impl ResizeTarget {
    fn preference(self, settings: &Settings) -> Option<BrowseWidth> {
        match self {
            Self::Browse => Some(settings.browse_width),
            Self::Reading(ReadingPage::DynamicsFeed) => settings.dynamics.feed_width,
            Self::Reading(ReadingPage::DynamicDetail) => settings.dynamics.detail_width,
        }
    }

    fn save(self, settings: &mut Settings, preference: Option<BrowseWidth>) {
        match self {
            Self::Browse => settings.browse_width = preference.unwrap_or_default(),
            Self::Reading(ReadingPage::DynamicsFeed) => settings.dynamics.feed_width = preference,
            Self::Reading(ReadingPage::DynamicDetail) => {
                settings.dynamics.detail_width = preference
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct BrowsePane {
    target: ResizeTarget,
    pane: f32,
    minimum: f32,
    maximum: f32,
}

impl BrowsePane {
    pub(super) fn new(pane: f32, settings: &Settings) -> Self {
        let scale = settings.scale();
        let maximum = (pane - 2. * INSET * scale.max(1.)).max(1.);
        Self {
            target: ResizeTarget::Browse,
            pane,
            minimum: (f32::from(settings.home_card_width) * scale).min(maximum),
            maximum,
        }
    }

    fn reading(page: ReadingPage, pane: f32) -> Self {
        let maximum = (pane - 2. * INSET).max(1.);
        Self {
            target: ResizeTarget::Reading(page),
            pane,
            minimum: READING_MIN_WIDTH.min(maximum),
            maximum,
        }
    }

    fn width(self, settings: &Settings) -> f32 {
        self.target
            .preference(settings)
            .map_or_else(
                || match self.target {
                    ResizeTarget::Browse => self.pane * BrowseWidth::default().fraction(),
                    ResizeTarget::Reading(page) => page.default_width(),
                },
                |width| self.pane * width.fraction(),
            )
            .clamp(self.minimum, self.maximum)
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

    fn id(self, target: ResizeTarget) -> &'static str {
        match (target, self) {
            (ResizeTarget::Browse, Self::Left) => "browse-width-left",
            (ResizeTarget::Browse, Self::Right) => "browse-width-right",
            (ResizeTarget::Reading(_), Self::Left) => "reading-width-left",
            (ResizeTarget::Reading(_), Self::Right) => "reading-width-right",
        }
    }
}

struct Press {
    target: ResizeTarget,
    side: Side,
    position: Point<Pixels>,
    width: f32,
    pointer: Option<Pixels>,
    scroll: ScrollHandle,
    scroll_offset: Point<Pixels>,
}

#[derive(Default)]
pub(crate) struct BrowseResize {
    hover: Option<(ResizeTarget, Side)>,
    press: Option<Press>,
    released: bool,
}

impl BrowseResize {
    pub(crate) fn pressed(&self) -> bool {
        self.press.is_some()
    }

    pub(super) fn width(&self, pane: BrowsePane, settings: &Settings) -> f32 {
        self.preview(pane)
            .map_or_else(|| pane.width(settings), |(width, _)| width)
    }

    fn rail_state(&self, target: ResizeTarget, side: Side) -> ResizeHandleState {
        if let Some(press) = self.press.as_ref().filter(|press| press.target == target) {
            if press.pointer.is_some() {
                return ResizeHandleState::Dragging;
            }
            if press.side == side {
                return ResizeHandleState::Pressed;
            }
        }
        if self.hover == Some((target, side)) {
            ResizeHandleState::Hovered
        } else {
            ResizeHandleState::Idle
        }
    }

    fn preview(&self, pane: BrowsePane) -> Option<(f32, bool)> {
        let press = self
            .press
            .as_ref()
            .filter(|press| press.target == pane.target)?;
        Some(pane.preview(press, press.pointer?))
    }
}

impl MainView {
    pub(crate) fn cancel_browse_resize(&mut self) -> bool {
        let active = self.browse_resize.hover.is_some()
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
        self.gallery.is_none() && resize_rail_available(window, cx)
    }

    pub(super) fn browse_resize_overlay(
        &mut self,
        pane: BrowsePane,
        width: f32,
        grid: CardGrid,
        available: bool,
        scroll: &ScrollHandle,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let gutter = pane.gutter(width);
        let scrollbar_width = f32::from(Scrollbar::width());
        let hit_width = HIT_WIDTH.min((gutter - scrollbar_width - MIN_RAIL_GAP).max(0.));
        let rail_offset = (gutter - hit_width - RAIL_GAP).max(scrollbar_width);
        let preview = self.browse_resize.preview(pane);
        let dragging = preview.is_some();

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
            .children(available.then(|| Self::resize_events(pane, dragging, cx)))
            .children(hud);
        for side in [Side::Left, Side::Right] {
            let rail = side.position(
                div().absolute().top_0().bottom_0().w(px(hit_width)),
                rail_offset,
            );
            overlay = overlay.child(self.width_rail(
                rail,
                pane.target,
                side,
                width,
                scroll,
                palette,
                available,
                cx,
            ));
        }
        overlay
    }

    pub(crate) fn reading_width_and_rails(
        &mut self,
        page: ReadingPage,
        available: f32,
        scroll: &ScrollHandle,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<MainView>,
    ) -> (f32, Div) {
        let pane = BrowsePane::reading(page, available);
        let available = pane.can_resize() && self.browse_resize_available(window, cx);
        if !available
            || self
                .browse_resize
                .press
                .as_ref()
                .is_some_and(|press| press.target != pane.target)
        {
            self.cancel_browse_resize();
        }
        let width = self.browse_resize.width(pane, &self.settings);
        let dragging = self.browse_resize.preview(pane).is_some();
        let gutter = pane.gutter(width);
        let mut overlay = div()
            .absolute()
            .inset_0()
            .children(available.then(|| Self::resize_events(pane, dragging, cx)));
        for side in [Side::Left, Side::Right] {
            let rail = side.position(
                div().absolute().top_0().bottom_0().w(px(HIT_WIDTH)),
                gutter - HIT_WIDTH / 2.,
            );
            overlay = overlay.child(self.width_rail(
                rail,
                pane.target,
                side,
                width,
                scroll,
                palette,
                available,
                cx,
            ));
        }
        (width, overlay)
    }

    fn resize_events(
        pane: BrowsePane,
        dragging: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        canvas(|_, _, _| {}, {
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
        .inset_0()
    }

    fn width_rail(
        &self,
        rail: Div,
        target: ResizeTarget,
        side: Side,
        width: f32,
        scroll: &ScrollHandle,
        palette: Palette,
        available: bool,
        cx: &Context<Self>,
    ) -> gpui_kit::Stateful<Div> {
        let state = if available {
            self.browse_resize.rail_state(target, side)
        } else {
            ResizeHandleState::Idle
        };
        let rail =
            rail.id(side.id(target))
                .children(resize_rail(Axis::Horizontal, None, palette, state));
        if !available {
            return rail;
        }
        let scroll = scroll.clone();
        rail.cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                    if cx.has_active_drag() || !view.browse_resize_available(window, cx) {
                        return;
                    }
                    cx.stop_propagation();
                    view.browse_resize.press = Some(Press {
                        target,
                        side,
                        position: event.position,
                        width,
                        pointer: None,
                        scroll_offset: scroll.offset(),
                        scroll: scroll.clone(),
                    });
                    cx.notify();
                }),
            )
            .on_hover(cx.listener(move |view, &hovered, window, cx| {
                view.hover_width_rail(target, side, hovered, window, cx);
            }))
    }

    fn hover_width_rail(
        &mut self,
        target: ResizeTarget,
        side: Side,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rail = Some((target, side));
        if hovered && self.browse_resize_available(window, cx) {
            self.browse_resize.hover = rail;
        } else if self.browse_resize.hover == rail {
            self.browse_resize.hover = None;
        } else {
            return;
        }
        cx.notify();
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
        let target = press.target;
        if !self.browse_resize_available(window, cx) {
            self.cancel_browse_resize();
            cx.notify();
            return;
        }
        if starting {
            if target == ResizeTarget::Browse {
                self.stop_feed_preview(window, cx);
            }
            self.browse_resize.hover = None;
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
        if press.target != pane.target || !self.browse_resize_available(window, cx) {
            if press.pointer.is_some() {
                press.scroll.set_offset(press.scroll_offset);
            }
            self.browse_resize.hover = None;
            cx.notify();
            return;
        }
        cx.stop_propagation();
        let current = pane.target.preference(&self.settings);
        if press.pointer.is_none() {
            let reset = match pane.target {
                ResizeTarget::Browse => Some(BrowseWidth::default()),
                ResizeTarget::Reading(_) => None,
            };
            if event.click_count == 2
                && (event.position - press.position).magnitude() < f64::from(DRAG_THRESHOLD)
                && current != reset
            {
                self.browse_resize.released = false;
                self.edit_settings(window, cx, |settings| pane.target.save(settings, reset));
            } else {
                cx.notify();
            }
            return;
        }
        let (width, fill) = pane.preview(&press, event.position.x);
        let preference = if fill {
            BrowseWidth::FILL
        } else {
            BrowseWidth::from_fraction(width / pane.pane)
        };
        self.browse_resize.released = pane.target == ResizeTarget::Browse;
        if Some(preference) != current {
            self.edit_settings(window, cx, |settings| {
                pane.target.save(settings, Some(preference))
            });
        } else {
            cx.notify();
        }
    }
}
