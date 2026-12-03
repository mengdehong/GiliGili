use std::{cell::RefCell, num::NonZeroU64, ops::Range, rc::Rc};

use gpui_kit::{
    App, AvailableSpace, Bounds, DispatchPhase, Hitbox, HitboxBehavior, IntoElement,
    MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Styled,
    WeakEntity, Window, canvas, point, px, size,
};

use super::super::panel::{HOVER_COPY_WIDTH, HOVER_HEIGHT, HOVER_LIKE_WIDTH};
use super::{DetailView, State};

#[derive(Clone, Copy)]
pub(super) struct Hover {
    pub(super) id: NonZeroU64,
    pub(super) origin: Point<Pixels>,
    text: Bounds<Pixels>,
    anchor: Point<Pixels>,
}

impl Hover {
    fn moving_to_menu(self, position: Point<Pixels>, menu: Option<Bounds<Pixels>>) -> bool {
        let Some(menu) = menu else {
            return false;
        };
        let start = self.anchor.y;
        let end = if menu.center().y > start {
            menu.top()
        } else {
            menu.bottom()
        };
        let fraction = (position.y - start) / (end - start);
        let left = self.anchor.x - px(2.);
        let right = self.anchor.x + px(2.);
        (0.0..=1.0).contains(&fraction)
            && position.x >= left + (menu.left() - left) * fraction
            && position.x <= right + (menu.right() - right) * fraction
    }

    fn menu(self, clip: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        let width = px(HOVER_LIKE_WIDTH + HOVER_COPY_WIDTH);
        let height = px(HOVER_HEIGHT);
        if clip.size.width < width || clip.size.height < height {
            return None;
        }
        let x = (self.text.center().x - width / 2.).clamp(clip.left(), clip.right() - width);
        let y = if self.text.bottom() + height <= clip.bottom() {
            self.text.bottom()
        } else {
            (self.text.top() - height).max(clip.top())
        };
        Some(Bounds::new(point(x, y), size(width, height)))
    }
}

struct Drawn {
    id: Option<NonZeroU64>,
    origin: Point<Pixels>,
    bounds: Bounds<Pixels>,
    sprites: Range<usize>,
}

impl Drawn {
    fn contains(
        &self,
        position: Point<Pixels>,
        sprites: &[Bounds<Pixels>],
        margin: Pixels,
    ) -> bool {
        self.bounds.dilate(margin).contains(&position)
            && sprites[self.sprites.clone()]
                .iter()
                .any(|bounds| bounds.dilate(margin).contains(&position))
    }
}

#[derive(Default)]
pub(super) struct Interaction {
    pub(super) hover: Option<Hover>,
    hitbox: Option<Hitbox>,
    menu: Option<Hitbox>,
    drawn: Vec<Drawn>,
    sprites: Vec<Bounds<Pixels>>,
    pointer_down: bool,
}

impl Interaction {
    pub(super) fn clear(&mut self) {
        self.begin_frame();
        self.hitbox = None;
        self.menu = None;
        self.hover = None;
        self.pointer_down = false;
    }

    pub(super) fn prepaint(&mut self, bounds: Bounds<Pixels>, window: &mut Window) -> Hitbox {
        let clip = bounds.intersect(&window.content_mask().bounds);
        if self
            .hitbox
            .as_ref()
            .is_some_and(|hitbox| hitbox.bounds != clip)
        {
            self.clear();
        }
        window.insert_hitbox(clip, HitboxBehavior::Normal)
    }

    pub(super) fn begin_frame(&mut self) {
        self.sprites.clear();
        self.drawn.clear();
    }

    pub(super) fn record(
        &mut self,
        id: Option<NonZeroU64>,
        origin: Point<Pixels>,
        window: &mut Window,
        paint: impl FnOnce(&mut Window),
    ) {
        let first = self.sprites.len();
        window.with_sprite_bounds(&mut self.sprites, paint);
        let sprites = first..self.sprites.len();
        if let Some(bounds) = self.sprites[sprites.clone()]
            .iter()
            .copied()
            .reduce(|a, b| a.union(&b))
        {
            self.drawn.push(Drawn {
                id,
                origin,
                bounds,
                sprites,
            });
        }
    }

    fn hit(&self, position: Point<Pixels>) -> Option<Hover> {
        let item = self
            .drawn
            .iter()
            .rev()
            .find(|item| item.contains(position, &self.sprites, px(0.)))?;
        Some(Hover {
            id: item.id?,
            origin: item.origin,
            text: item.bounds,
            anchor: position,
        })
    }

    pub(super) fn finish_frame(
        &mut self,
        previous: Option<Hover>,
        held: bool,
        hitbox: Hitbox,
        window: &Window,
    ) -> bool {
        let position = window.mouse_position();
        if let Some(previous) = previous {
            let on_menu = self
                .menu
                .as_ref()
                .is_some_and(|menu| menu.is_hovered_ignoring_last_input(window));
            let menu = self.menu.as_ref().map(|menu| menu.bounds);
            self.hover = self
                .drawn
                .last()
                .filter(|item| {
                    let stays = on_menu
                        || (hitbox.is_hovered_ignoring_last_input(window)
                            && (item.contains(position, &self.sprites, px(2.))
                                || previous.moving_to_menu(position, menu)));
                    held && item.id == Some(previous.id) && stays && window.is_window_hovered()
                })
                .map(|item| Hover {
                    text: item.bounds,
                    ..previous
                });
        } else if !self.pointer_down
            && window.captured_hitbox().is_none()
            && window.is_window_hovered()
            && hitbox.bounds.contains(&position)
        {
            self.hover = self
                .hit(position)
                .filter(|_| hitbox.is_hovered_ignoring_last_input(window));
        }
        self.hitbox = Some(hitbox);
        previous.map(|hover| hover.id) != self.hover.map(|hover| hover.id)
    }

    fn move_to(&mut self, event: &MouseMoveEvent, window: &Window) -> bool {
        self.pointer_down = event.pressed_button.is_some();
        let position = event.position;
        let previous = self.hover;
        let on_menu = self
            .menu
            .as_ref()
            .is_some_and(|menu| menu.is_hovered(window));
        let on_overlay = self
            .hitbox
            .as_ref()
            .is_some_and(|hitbox| hitbox.is_hovered(window));
        let menu = self.menu.as_ref().map(|menu| menu.bounds);
        if on_menu {
            return false;
        }
        if on_overlay && let Some(hover) = self.hover.as_mut() {
            if self.drawn.iter().rev().any(|item| {
                item.id == Some(hover.id) && item.contains(position, &self.sprites, px(2.))
            }) {
                hover.anchor = position;
                return false;
            }
            if hover.moving_to_menu(position, menu) {
                return false;
            }
        }
        self.hover = if on_overlay && !self.pointer_down && window.captured_hitbox().is_none() {
            self.hit(position)
        } else {
            None
        };
        previous.map(|hover| hover.id) != self.hover.map(|hover| hover.id)
    }
}

pub(super) fn listen(state: Rc<RefCell<State>>, window: &mut Window) {
    let moving = state.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, _| {
        if phase == DispatchPhase::Capture && moving.borrow_mut().interaction.move_to(event, window)
        {
            window.refresh();
        }
    });
    let exiting = state.clone();
    window.on_mouse_event(move |_: &MouseExitEvent, phase, window, _| {
        if phase == DispatchPhase::Capture {
            let mut state = exiting.borrow_mut();
            if state.interaction.hover.take().is_some() {
                window.refresh();
            }
        }
    });
    let pressing = state.clone();
    window.on_mouse_event(move |_: &MouseDownEvent, phase, _, _| {
        if phase == DispatchPhase::Capture {
            pressing.borrow_mut().interaction.pointer_down = true;
        }
    });
    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, _| {
        if phase == DispatchPhase::Capture {
            state.borrow_mut().interaction.pointer_down = false;
        }
    });
}

pub(super) fn controls(
    state: Rc<RefCell<State>>,
    owner: WeakEntity<DetailView>,
) -> impl IntoElement {
    let painting = state.clone();
    canvas(
        move |bounds, window, cx| {
            let mut state = state.borrow_mut();
            state.interaction.menu = None;
            let hover = state.interaction.hover?;
            let clip = bounds.intersect(&window.content_mask().bounds);
            let menu = hover.menu(clip)?;
            let owner = owner.upgrade()?;
            let mut element = owner
                .read(cx)
                .danmaku_hover_actions(hover.id, owner.downgrade())
                .into_any_element();
            state.interaction.menu = Some(window.insert_hitbox(menu, HitboxBehavior::Normal));
            element.prepaint_as_root(
                menu.origin,
                menu.size.map(AvailableSpace::Definite),
                window,
                cx,
            );
            Some((hover.id, element))
        },
        move |_, controls, window, cx: &mut App| {
            let mut state = painting.borrow_mut();
            if let Some((id, mut element)) = controls
                && state.interaction.hover.is_some_and(|hover| hover.id == id)
            {
                drop(state);
                element.paint(window, cx);
            } else {
                state.interaction.menu = None;
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}
