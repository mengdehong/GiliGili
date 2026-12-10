use std::time::{Duration, Instant};

use gpui_kit::{Div, Pixels, black, div, linear_color_stop, linear_gradient, prelude::*, px};

pub(crate) use super::shell::ExpandedSidebar;

impl ExpandedSidebar {
    pub(crate) fn right(self) -> Pixels {
        px(self.right_offset())
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) enum Visibility {
    #[default]
    Held,
    Grace(Instant),
    Hidden,
}

impl Visibility {
    pub(crate) fn update(self, held: bool, reveal: bool, now: Instant, delay: Duration) -> Self {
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

    pub(crate) fn shown(self) -> bool {
        !matches!(self, Self::Hidden)
    }
}

pub(crate) fn bottom_scrim(height: f32) -> Div {
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .h(px(height))
        .bg(linear_gradient(
            180.,
            linear_color_stop(black().opacity(0.), 0.),
            linear_color_stop(black().opacity(0.78), 1.),
        ))
}
