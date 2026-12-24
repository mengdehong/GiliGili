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
    pub fn panel(
        self,
        ctx: Memo<UiContext>,
        title: impl IntoReactive<SharedString>,
        detail: Option<String>,
    ) -> View {
        let scale = move || TypeScale::for_distance(ctx.get().distance);
        let (glyph, color) = match self {
            Self::Loading => (CLOCK, tokens::MUTED),
            Self::Empty => (LIST, tokens::MUTED),
            Self::Error => (REFRESH, tokens::status::DANGER),
            Self::SignIn => (PROFILE, tokens::ACCENT),
        };
        view()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .px(px(16.))
            .child(when(
                move || ctx.get().viewport.height.0 > 400.,
                move || icon(glyph, 24., move || rgb(color)),
            ))
            .child(
                text(title)
                    .text_size(move || px(scale().body))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(tokens::INK))
                    .number_of_lines(3),
            )
            .child(detail.map(|message| {
                text(message)
                    .max_w(px(400.))
                    .text_size(move || px(scale().label))
                    .text_color(rgb(tokens::MUTED))
            }))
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
