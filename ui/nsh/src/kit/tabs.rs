use crate::{
    kit::focus::{compact_target, tab_indicator},
    style::selection,
    tokens::{self, TypeScale},
};
use nsh_core::{TouchEvent, TouchPhase, prelude::*};
pub use ui_nsh_widgets::tabs::{ScrollableTabs, TabItem, TopTabItem, TopTabs};

const SWIPE_ACTIVATION_X_DP: f32 = 10.;
const SWIPE_ACTIVATION_Y_DP: f32 = 12.;
const SWIPE_DISTANCE_DP: f32 = 32.;
const SWIPE_FLICK_DISTANCE_DP: f32 = 18.;
const SWIPE_FLICK_VELOCITY_DP_PER_SEC: f32 = 320.;
const SWIPE_DIRECTION_RATIO: f32 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Swipe {
    Previous,
    Next,
}

impl Swipe {
    pub(crate) fn from_pan(event: &PanEvent) -> Option<Self> {
        Self::from_drag(event, SWIPE_DISTANCE_DP)
    }

    pub(crate) fn from_drag(event: &PanEvent, distance: f32) -> Option<Self> {
        let x = event.translation.x.0;
        let y = event.translation.y.0;
        if event.cancelled || x.abs() < SWIPE_DIRECTION_RATIO * y.abs() {
            return None;
        }
        let flick = x.abs() >= SWIPE_FLICK_DISTANCE_DP
            && event.velocity_x * x > 0.
            && event.velocity_x.abs() >= SWIPE_FLICK_VELOCITY_DP_PER_SEC;
        if !flick && x.abs() < distance {
            return None;
        }
        Some(if x < 0. { Self::Next } else { Self::Previous })
    }

    pub(crate) fn adjacent(self, current: usize, count: usize) -> Option<usize> {
        if current >= count {
            return None;
        }
        match self {
            Self::Previous => current.checked_sub(1),
            Self::Next => (current + 1 < count).then_some(current + 1),
        }
    }

    pub(crate) fn index<T: PartialEq>(self, tabs: &[T], current: T) -> Option<usize> {
        self.adjacent(tabs.iter().position(|item| *item == current)?, tabs.len())
    }

    pub(crate) fn neighbor<T: PartialEq>(
        self,
        tabs: impl IntoIterator<Item = T>,
        current: T,
    ) -> Option<T> {
        let mut tabs = tabs.into_iter();
        let mut previous = None;
        while let Some(tab) = tabs.next() {
            if tab == current {
                return match self {
                    Self::Previous => previous,
                    Self::Next => tabs.next(),
                };
            }
            previous = Some(tab);
        }
        None
    }
}

pub(crate) fn phone_swipe_tabs(
    input: impl Into<super::InputContext>,
    on_swipe: impl Fn(Swipe) + 'static,
) -> View {
    let input = input.into();
    if input.ui_ctx.get_untracked().is_phone() {
        swipe_tabs(input, on_swipe)
    } else {
        view()
    }
}

pub(crate) fn swipe_tabs(
    input: impl Into<super::InputContext>,
    on_swipe: impl Fn(Swipe) + 'static,
) -> View {
    swipe_from(input, move |swipe, _| on_swipe(swipe))
}

pub(crate) fn swipe_from(
    input: impl Into<super::InputContext>,
    on_swipe: impl Fn(Swipe, f32) + 'static,
) -> View {
    let input = input.into();
    if input.ui_ctx.get_untracked().is_tv() {
        return view();
    }
    let start = stored(None);
    view()
        .pan_activation(PanActivation::horizontal(
            px(SWIPE_ACTIVATION_X_DP),
            px(SWIPE_ACTIVATION_Y_DP),
        ))
        .on_touch(move |event: &TouchEvent| {
            if event.phase == TouchPhase::Cancel || event.points.len() != 1 {
                start.replace(None);
            } else if event.phase == TouchPhase::Start {
                let point = &event.points[0];
                start.replace((point.pointer_type == PointerType::Touch).then_some(point.page.x.0));
            }
        })
        .on_pan_end(move |event: &PanEvent| {
            if let Some(x) = start.get()
                && let Some(swipe) = Swipe::from_pan(event)
            {
                input.note_touch();
                on_swipe(swipe, x);
            }
        })
}

pub fn fixed_tab(
    input: impl Into<super::InputContext>,
    title: impl IntoReactive<SharedString>,
    selected: impl Fn() -> bool + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let input = input.into();
    let ctx = input.ui_ctx;
    let title = title.into_reactive();
    let base = view()
        .map(crate::kit::transition::changes(ctx, selected, |_, _| 0.))
        .flex_1()
        .min_w_0()
        .h_full()
        .role(AccessibilityRole::Tab)
        .label(title.clone())
        .accessibility_state(move || selection(selected()))
        .on_press(move || {
            input.note_touch();
            press();
        });
    let content = view().py(px(5.)).px(px(4.)).child(
        text(title)
            .text_size(move || {
                px(if ctx.get().is_tv() {
                    TypeScale::for_distance(ctx.get().distance).label
                } else if ctx.get().safe_width() < 350. {
                    14.
                } else {
                    16.
                })
            })
            .font_weight(FontWeight::MEDIUM)
            .number_of_lines(1)
            .text_color(move || {
                (if selected() {
                    tokens::ACCENT
                } else {
                    tokens::INK
                })
                .rgba()
            }),
    );
    compact_target(base, content, ctx, focused).child(when(selected, tab_indicator))
}

pub fn section_tab(
    input: impl Into<super::InputContext>,
    title: impl IntoReactive<SharedString>,
    selected: impl Fn() -> bool + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let input = input.into();
    let ctx = input.ui_ctx;
    if !ctx.get_untracked().is_tv() {
        return fixed_tab(input, title, selected, focused, press).max_w(px(120.));
    }
    super::controls::pill_button(ctx, None, title, focused, selected, move || {
        input.note_touch();
        press();
    })
    .role(AccessibilityRole::Tab)
    .flex_1()
    .min_w_0()
    .px(px(0.))
    .max_w(px(140.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swipe_requires_a_completed_horizontal_pan() {
        let drag = |x, y, vx, cancelled| {
            Swipe::from_pan(&PanEvent {
                translation: point(px(x), px(y)),
                velocity_x: vx,
                cancelled,
                ..Default::default()
            })
        };
        assert_eq!(drag(-80., 12., 0., false), Some(Swipe::Next));
        assert_eq!(drag(80., -12., 0., false), Some(Swipe::Previous));
        assert_eq!(drag(-34., 18., 0., false), Some(Swipe::Next));
        assert_eq!(drag(24., 0., 0., false), None);
        assert_eq!(drag(-17., 0., -420., false), None);
        assert_eq!(drag(-18., 0., -319., false), None);
        assert_eq!(drag(-18., 0., -320., false), Some(Swipe::Next));
        assert_eq!(drag(-20., 6., -420., false), Some(Swipe::Next));
        assert_eq!(drag(20., -6., 420., false), Some(Swipe::Previous));
        assert_eq!(drag(20., 0., -420., false), None);
        assert_eq!(drag(-14., 0., -600., false), None);
        assert_eq!(drag(80., 56., 0., false), None);
        assert_eq!(drag(-80., -5., -500., true), None);
    }

    #[test]
    fn swipe_follows_visible_order_without_wrapping_or_entering_menus() {
        let tabs = [4, 1, 3];
        assert_eq!(Swipe::Next.index(&tabs, 4), Some(1));
        assert_eq!(Swipe::Previous.index(&tabs, 4), None);
        assert_eq!(Swipe::Next.index(&tabs, 3), None);
        assert_eq!(Swipe::Previous.index(&tabs, 2), None);
        assert_eq!(Swipe::Previous.adjacent(3, 3), None);
    }
}
