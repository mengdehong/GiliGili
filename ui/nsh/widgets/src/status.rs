use crate::{
    controls::pill_button,
    icons::{CLOCK, LIST, PROFILE, REFRESH, icon},
    tokens::{self, ControlContext},
};
use nsh_core::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    Loading,
    Empty,
    Error,
    SignIn,
}

impl Notice {
    pub fn inline(
        self,
        ctx: Memo<impl ControlContext>,
        title: impl IntoReactive<SharedString>,
    ) -> View {
        let color = if self == Self::Error {
            tokens::status::DANGER
        } else {
            tokens::MUTED
        };
        view().p(px(12.)).child(
            text(title)
                .text_color(color)
                .text_size(move || px(ctx.get().controls().typography.label)),
        )
    }

    pub fn panel(
        self,
        ctx: Memo<impl ControlContext>,
        title: impl IntoReactive<SharedString>,
        detail: Option<String>,
    ) -> View {
        let (glyph, color) = match self {
            Self::Loading => (CLOCK, tokens::MUTED),
            Self::Empty => (LIST, tokens::MUTED),
            Self::Error => (REFRESH, tokens::status::DANGER),
            Self::SignIn => (PROFILE, tokens::ACCENT),
        };
        notice_panel(
            move || icon(glyph, 24., move || color.rgba()),
            title,
            detail,
            move || {
                let scale = ctx.get().controls().typography;
                [scale.body, scale.label]
            },
        )
    }

    pub fn action(
        self,
        ctx: Memo<impl ControlContext>,
        title: impl IntoReactive<SharedString>,
        caption: &'static str,
        focused: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        self.panel(ctx, title, None).child(pill_button(
            ctx,
            None,
            caption,
            focused,
            || false,
            press,
        ))
    }
}

pub(crate) fn notice_panel<I: IntoElement>(
    icon: impl Fn() -> I + 'static,
    title: impl IntoReactive<SharedString>,
    detail: Option<String>,
    sizes: impl Fn() -> [f32; 2] + Copy + 'static,
) -> View {
    let roomy = signal(false);
    view()
        .min_w_0()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .child(when(move || roomy.get(), icon))
        .child(
            text(title)
                .text_size(move || px(sizes()[0]))
                .number_of_lines(3)
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens::INK),
        )
        .child(detail.map(|message| {
            text(message)
                .text_size(move || px(sizes()[1]))
                .max_w(px(400.))
                .text_color(tokens::MUTED)
        }))
        .flex_1()
        .on_layout(move |bounds: &Bounds<Points>| roomy.set(bounds.size.height.0 >= 128.))
        .px(px(16.))
}
