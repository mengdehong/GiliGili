use crate::{
    kit::focus::shows_focus,
    style::selection,
    tokens::{self, TypeScale},
};
use nsh_core::{TouchEvent, TouchPhase, prelude::*};
pub use ui_nsh_widgets::tabs::{ScrollableTabs, TabItem};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Swipe {
    Previous,
    Next,
}

impl Swipe {
    fn from_pan(event: &PanEvent) -> Option<Self> {
        let x = event.translation.x.0;
        let y = event.translation.y.0;
        if event.cancelled || x.abs() < 48. || x.abs() < 2. * y.abs() {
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
        .pan_activation(PanActivation::horizontal(px(14.), px(10.)))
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
    title: &'static str,
    selected: impl Fn() -> bool + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let input = input.into();
    let ctx = input.ui_ctx;
    let base = view()
        .map(crate::kit::transition::changes(ctx, selected, |_, _| 0.))
        .flex_1()
        .min_w_0()
        .h_full()
        .items_center()
        .justify_center()
        .role(AccessibilityRole::Tab)
        .label(title)
        .accessibility_state(move || selection(selected() || shows_focus(ctx.get(), focused())))
        .on_press(move || {
            input.note_touch();
            press();
        })
        .child(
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
        )
        .child(when(selected, || {
            view()
                .absolute()
                .bottom(px(2.))
                .w(px(22.))
                .h(px(3.))
                .rounded(px(2.))
                .bg(tokens::ACCENT)
                .pointer_events(PointerEvents::None)
        }));
    super::focus::focus_chrome(base, ctx, focused, || false, tokens::radius::SM)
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
    super::controls::pill_button(ctx, None, title, focused, selected, move || {
        input.note_touch();
        press();
    })
    .role(AccessibilityRole::Tab)
    .flex_1()
    .min_w_0()
    .px(px(0.))
    .max_w(move || px(if ctx.get().is_tv() { 140. } else { 120. }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swipe_requires_a_completed_horizontal_pan() {
        let drag = |x, y, cancelled| {
            Swipe::from_pan(&PanEvent {
                translation: point(px(x), px(y)),
                cancelled,
                ..Default::default()
            })
        };
        assert_eq!(drag(-80., 12., false), Some(Swipe::Next));
        assert_eq!(drag(80., -12., false), Some(Swipe::Previous));
        assert_eq!(drag(40., 0., false), None);
        assert_eq!(drag(80., 56., false), None);
        assert_eq!(drag(-80., -5., true), None);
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
