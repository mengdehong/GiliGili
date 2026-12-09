use std::time::Duration;

use gpui_kit::{
    Axis, Context, CursorStyle, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, ScrollHandle, Task, Window,
    base::{
        ResizeHandleState,
        motion::{Presence, Transition},
    },
    canvas, div,
    prelude::*,
    px, rgb,
};

use crate::{
    MainView,
    navigation::chrome::INSET,
    preferences::{BrowseWidth, FeedWidth, Settings},
    ui::{
        Palette,
        split::{resize_rail, resize_rail_available},
        theme::SCROLLBAR_TRACK_WIDTH,
    },
};

use super::CardGrid;

const HIT_WIDTH: f32 = 12.;
const READING_MIN_WIDTH: f32 = 440.;
const RAIL_GAP: f32 = 20.;
const SNAP_DISTANCE: f32 = 16.;
const DRAG_THRESHOLD: f32 = 3.;
const RAIL_HOVER_DELAY: Duration = Duration::from_millis(120);
const RAIL_FADE: Duration = Duration::from_millis(100);
const HUD_FADE: Duration = Duration::from_millis(180);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReadingPage {
    DynamicsFeed,
    DynamicDetail,
}

impl ReadingPage {
    pub(crate) fn default_width(self, scale: f32) -> f32 {
        let width = match self {
            Self::DynamicsFeed => 644.,
            Self::DynamicDetail => 720.,
        };
        width * scale
    }
    fn preference(self, settings: &Settings) -> Option<BrowseWidth> {
        match self {
            Self::DynamicsFeed => settings.dynamics.feed_width,
            Self::DynamicDetail => settings.dynamics.detail_width,
        }
    }

    fn save(self, settings: &mut Settings, preference: Option<BrowseWidth>) {
        match self {
            Self::DynamicsFeed => settings.dynamics.feed_width = preference,
            Self::DynamicDetail => settings.dynamics.detail_width = preference,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResizeTarget {
    Grid,
    Reading(ReadingPage),
}

#[derive(Clone, Copy)]
struct BrowsePane {
    target: ResizeTarget,
    viewport: f32,
    minimum: f32,
    maximum: f32,
}

impl BrowsePane {
    fn grid(pane: f32, settings: &Settings) -> Self {
        let scale = settings.scale();
        let inset = (INSET * scale).max(SCROLLBAR_TRACK_WIDTH + HIT_WIDTH);
        let maximum = (pane - 2. * inset).max(1.);
        Self {
            target: ResizeTarget::Grid,
            viewport: pane,
            minimum: (f32::from(settings.home_card_width) * scale).min(maximum),
            maximum,
        }
    }

    fn reading(page: ReadingPage, pane: f32, scale: f32) -> Self {
        let maximum = (pane - 2. * INSET * scale).max(1.);
        Self {
            target: ResizeTarget::Reading(page),
            viewport: pane,
            minimum: (READING_MIN_WIDTH * scale).min(maximum),
            maximum,
        }
    }

    fn width(self, settings: &Settings) -> f32 {
        let width = match self.target {
            ResizeTarget::Grid if settings.feed_max_width.is_auto() => self.maximum,
            ResizeTarget::Grid => settings.feed_max_width.custom_width(),
            ResizeTarget::Reading(page) => page.preference(settings).map_or_else(
                || page.default_width(settings.scale()),
                |width| self.viewport * width.fraction(),
            ),
        };
        width.clamp(self.minimum, self.maximum)
    }

    fn can_resize(self) -> bool {
        self.minimum < self.maximum
    }

    fn gutter(self, width: f32) -> f32 {
        (self.viewport - width) / 2.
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
            (ResizeTarget::Grid, Self::Left) => "browse-width-left",
            (ResizeTarget::Grid, Self::Right) => "browse-width-right",
            (ResizeTarget::Reading(_), Self::Left) => "reading-width-left",
            (ResizeTarget::Reading(_), Self::Right) => "reading-width-right",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct GridPane {
    geometry: BrowsePane,
    width: f32,
    interactive: bool,
}

impl GridPane {
    pub(crate) fn width(self) -> f32 {
        self.width
    }

    pub(super) fn column(self) -> Div {
        div().w_full().max_w(px(self.width)).mx_auto()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Rail {
    target: ResizeTarget,
    side: Side,
}

struct Hover {
    rail: Rail,
    reveal: Option<Task<()>>,
}

struct Press {
    target: ResizeTarget,
    side: Side,
    position: Point<Pixels>,
    width: f32,
    pointer: Option<Pixels>,
    scroll_position: Option<(ScrollHandle, Point<Pixels>)>,
}

#[derive(Default)]
pub(crate) struct BrowseResize {
    hover: Option<Hover>,
    press: Option<Press>,
    released: bool,
}

impl BrowseResize {
    pub(crate) fn pressed(&self) -> bool {
        self.press.is_some()
    }

    fn width(&self, pane: BrowsePane, settings: &Settings) -> f32 {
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
        if self
            .hover
            .as_ref()
            .is_some_and(|hover| hover.rail == Rail { target, side } && hover.reveal.is_none())
        {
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
            && let Some((scroll, offset)) = press.scroll_position
        {
            scroll.set_offset(offset);
        }
        self.browse_resize = BrowseResize::default();
        active
    }

    fn browse_resize_available(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.gallery.is_none() && resize_rail_available(window, cx)
    }

    pub(crate) fn grid_pane(
        &mut self,
        viewport: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> GridPane {
        let geometry = BrowsePane::grid(viewport, &self.settings);
        let interactive = self.prepare_resize(geometry, window, cx);
        GridPane {
            geometry,
            width: self.browse_resize.width(geometry, &self.settings),
            interactive,
        }
    }

    pub(crate) fn grid_surface(
        &mut self,
        pane: GridPane,
        grid: CardGrid,
        scroll: &ScrollHandle,
        body: impl IntoElement,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut surface = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(body);
        if pane.interactive {
            surface =
                surface.child(self.grid_resize_overlay(pane, grid, scroll, palette, window, cx));
        }
        surface
    }

    fn prepare_resize(
        &mut self,
        pane: BrowsePane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let available = pane.can_resize() && self.browse_resize_available(window, cx);
        if !available
            || self
                .browse_resize
                .press
                .as_ref()
                .is_some_and(|press| press.target != pane.target)
            || self
                .browse_resize
                .hover
                .as_ref()
                .is_some_and(|hover| hover.rail.target != pane.target)
        {
            self.cancel_browse_resize();
        }
        available
    }

    fn grid_resize_overlay(
        &mut self,
        GridPane {
            geometry: pane,
            width,
            ..
        }: GridPane,
        grid: CardGrid,
        scroll: &ScrollHandle,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let gutter = pane.gutter(width);
        let rail_offset = (gutter - HIT_WIDTH - RAIL_GAP).max(SCROLLBAR_TRACK_WIDTH);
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
            let fill = preview.map_or(self.settings.feed_max_width.is_auto(), |(_, fill)| fill);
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
            .child(Self::resize_events(pane, dragging, cx))
            .children(hud);
        for side in [Side::Left, Side::Right] {
            let rail = side.position(
                div().absolute().top_0().bottom_0().w(px(HIT_WIDTH)),
                rail_offset,
            );
            overlay = overlay.child(self.width_rail(
                rail,
                Rail {
                    target: pane.target,
                    side,
                },
                width,
                Some(scroll),
                palette,
                window,
                cx,
            ));
        }
        overlay
    }

    pub(crate) fn reading_width_and_rails(
        &mut self,
        page: ReadingPage,
        available: f32,
        scroll: Option<&ScrollHandle>,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<MainView>,
    ) -> (f32, Div) {
        let pane = BrowsePane::reading(page, available, self.settings.scale());
        let available = self.prepare_resize(pane, window, cx);
        let width = self.browse_resize.width(pane, &self.settings);
        let mut overlay = div().absolute().inset_0();
        if !available {
            return (width, overlay);
        }
        let dragging = self.browse_resize.preview(pane).is_some();
        let gutter = pane.gutter(width);
        overlay = overlay.child(Self::resize_events(pane, dragging, cx));
        for side in [Side::Left, Side::Right] {
            let rail = side.position(
                div().absolute().top_0().bottom_0().w(px(HIT_WIDTH)),
                gutter - HIT_WIDTH / 2.,
            );
            overlay = overlay.child(self.width_rail(
                rail,
                Rail {
                    target: pane.target,
                    side,
                },
                width,
                scroll,
                palette,
                window,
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
        key: Rail,
        width: f32,
        scroll: Option<&ScrollHandle>,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<Div> {
        let Rail { target, side } = key;
        let state = self.browse_resize.rail_state(target, side);
        let id = side.id(target);
        let mut rail = rail.id(id);
        let opacity = if target == ResizeTarget::Grid {
            let duration = if state == ResizeHandleState::Hovered {
                RAIL_FADE
            } else {
                Duration::ZERO
            };
            Presence::new(id, state != ResizeHandleState::Idle)
                .transition(Transition::new(duration))
                .sample(window, cx)
                .progress
        } else {
            1.
        };
        rail = rail.children(
            resize_rail(Axis::Horizontal, None, palette, state).map(|line| line.opacity(opacity)),
        );
        let scroll = scroll.cloned();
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
                        scroll_position: scroll
                            .as_ref()
                            .map(|scroll| (scroll.clone(), scroll.offset())),
                    });
                    cx.notify();
                }),
            )
            .on_hover(cx.listener(move |view, &hovered, window, cx| {
                view.hover_width_rail(key, hovered, window, cx);
            }))
    }

    fn hover_width_rail(
        &mut self,
        rail: Rail,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.browse_resize.hover.as_ref().map(|hover| hover.rail);
        if hovered && self.browse_resize_available(window, cx) {
            if current == Some(rail) {
                return;
            }
            let reveal = (rail.target == ResizeTarget::Grid).then(|| {
                cx.spawn(async move |view, cx| {
                    cx.background_executor().timer(RAIL_HOVER_DELAY).await;
                    let _ = view.update(cx, |view, cx| {
                        if let Some(hover) = view.browse_resize.hover.as_mut()
                            && hover.rail == rail
                        {
                            hover.reveal = None;
                            cx.notify();
                        }
                    });
                })
            });
            self.browse_resize.hover = Some(Hover { rail, reveal });
        } else if current == Some(rail) {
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
            if target == ResizeTarget::Grid {
                self.stop_card_previews(Some(window), cx);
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
            if press.pointer.is_some()
                && let Some((scroll, offset)) = press.scroll_position
            {
                scroll.set_offset(offset);
            }
            self.browse_resize.hover = None;
            cx.notify();
            return;
        }
        cx.stop_propagation();
        if press.pointer.is_none() {
            if event.click_count == 2
                && (event.position - press.position).magnitude() < f64::from(DRAG_THRESHOLD)
            {
                self.browse_resize.released = false;
                self.edit_settings(window, cx, |settings| match pane.target {
                    ResizeTarget::Grid => {
                        let width = settings.feed_max_width;
                        settings.feed_max_width = width.with_auto(!width.is_auto());
                    }
                    ResizeTarget::Reading(page) => page.save(settings, None),
                });
            } else {
                cx.notify();
            }
            return;
        }
        let (width, fill) = pane.preview(&press, event.position.x);
        self.browse_resize.released = pane.target == ResizeTarget::Grid;
        match pane.target {
            ResizeTarget::Grid => {
                let current = self.settings.feed_max_width;
                let next = if fill {
                    current.with_auto(true)
                } else {
                    FeedWidth::fixed(width)
                };
                if current != next {
                    self.edit_settings(window, cx, |settings| settings.feed_max_width = next);
                } else {
                    cx.notify();
                }
            }
            ResizeTarget::Reading(page) => {
                let next = if fill {
                    BrowseWidth::FILL
                } else {
                    BrowseWidth::from_fraction(width / pane.viewport)
                };
                if page.preference(&self.settings) != Some(next) {
                    self.edit_settings(window, cx, |settings| page.save(settings, Some(next)));
                } else {
                    cx.notify();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_width_clamps_to_the_viewport_without_losing_the_saved_width() {
        let mut settings = Settings {
            feed_max_width: FeedWidth::fixed(900.),
            ..Settings::default()
        };
        let wide = BrowsePane::grid(1400., &settings);
        let narrow = BrowsePane::grid(700., &settings);
        assert_eq!(wide.width(&settings), 900.);
        assert_eq!(narrow.width(&settings), 652.);

        settings.feed_max_width = settings.feed_max_width.with_auto(true);
        assert_eq!(wide.width(&settings), 1352.);
        assert_eq!(narrow.width(&settings), 652.);

        settings.feed_max_width = settings.feed_max_width.with_auto(false);
        assert_eq!(wide.width(&settings), 900.);
    }

    #[test]
    fn reading_width_scales_defaults_and_respects_available_space() {
        let mut settings = Settings::default();
        let page = ReadingPage::DynamicsFeed;
        let baseline = BrowsePane::reading(page, 1200., settings.scale()).width(&settings);
        settings.scale = 130;
        let scale = settings.scale();
        let wide = BrowsePane::reading(page, 1200., scale);
        let narrow = BrowsePane::reading(page, 620., scale);

        assert_eq!(wide.width(&settings), baseline * scale);
        assert_eq!(narrow.width(&settings), 620. - 2. * INSET * scale);

        page.save(&mut settings, Some(BrowseWidth::from_fraction(0.75)));
        assert_eq!(wide.width(&settings), 900.);
        page.save(&mut settings, Some(BrowseWidth::FILL));
        assert_eq!(narrow.width(&settings), 620. - 2. * INSET * scale);
    }

    #[test]
    fn grid_types_compute_their_columns_from_the_same_width() {
        let settings = Settings::default();
        let width = BrowsePane::grid(1400., &settings).width(&settings);
        assert_eq!(CardGrid::browse(width, &settings).columns, 4);
        assert_eq!(CardGrid::list(width, &settings).columns, 4);
        assert_eq!(CardGrid::pgc(width, &settings).columns, 6);
    }
}
