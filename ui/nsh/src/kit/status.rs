use super::{controls::pill_button, style::*};
use crate::{
    policy::UiContext,
    tokens::{self, TypeScale},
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
    pub fn inline(self, ctx: Memo<UiContext>, title: impl IntoReactive<SharedString>) -> View {
        let color = if self == Self::Error {
            tokens::status::DANGER
        } else {
            tokens::MUTED
        };
        view().p(px(12.)).child(
            text(title)
                .text_color(color)
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label)),
        )
    }

    pub fn panel(
        self,
        ctx: Memo<UiContext>,
        title: impl IntoReactive<SharedString>,
        detail: Option<String>,
    ) -> View {
        let (glyph, color) = match self {
            Self::Loading => (CLOCK, tokens::MUTED),
            Self::Empty => (LIST, tokens::MUTED),
            Self::Error => (REFRESH, tokens::status::DANGER),
            Self::SignIn => (PROFILE, tokens::ACCENT),
        };
        ui_nsh_widgets::notice_panel(
            move || icon(glyph, 24., move || color.rgba()),
            title,
            detail,
            [tokens::INK, tokens::MUTED],
            move || {
                let scale = TypeScale::for_distance(ctx.get().distance);
                [scale.body, scale.label]
            },
        )
    }

    pub fn action(
        self,
        ctx: Memo<UiContext>,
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

pub(crate) fn pending_choices(
    input: impl Into<super::InputContext>,
    title: &'static str,
    loading: &'static str,
    error: impl Fn() -> Option<String> + 'static,
    back: impl Fn() + Copy + 'static,
    action: (&'static str, impl Fn() + Copy + 'static),
) -> View {
    use super::picker::{choice_header, choice_panel};
    let input = input.into();
    let ctx = input.ui_ctx;
    let (caption, press) = action;
    let dismiss = move || {
        input.note_touch();
        back();
    };
    let body = dynamic(move || match error() {
        Some(message) => Notice::Error.action(
            ctx,
            message,
            caption,
            move || input.keys.get(),
            move || {
                input.note_touch();
                press();
            },
        ),
        None => Notice::Loading.panel(ctx, loading, None),
    });
    choice_panel(
        ctx,
        "pending-choices",
        || 4,
        choice_header(ctx, title, dismiss),
        body,
        dismiss,
    )
}
