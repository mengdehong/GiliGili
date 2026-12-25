use nsh_core::prelude::*;

pub use crate::theme::icons::*;
pub use crate::tokens::{
    ACCENT, BG, BORDER as DIVIDER, CHROME as BAR, INK as PRIMARY, MUTED, RAISED,
    SELECTION as ACTIVE,
};

pub fn label(
    s: impl IntoReactive<SharedString>,
    size: f32,
    color: impl Into<crate::tokens::Tone>,
) -> Text {
    text(s)
        .text_size(px(size))
        .text_color(color.into())
        .number_of_lines(1)
}

pub use ui_nsh_widgets::controls::selection;

pub fn stage_side(left: bool) -> View {
    let column = view()
        .absolute()
        .top_0()
        .bottom_0()
        .justify_center()
        .pointer_events(PointerEvents::BoxNone);
    if left {
        column.left(move || safe_area().left + px(12.))
    } else {
        column.right(move || safe_area().right + px(12.))
    }
}

pub use crate::tokens::transparent;

pub use ui_model::format::{abbreviated_count as number, clock};
