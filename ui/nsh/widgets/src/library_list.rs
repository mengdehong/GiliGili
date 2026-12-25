use crate::{
    controls::{ButtonVariant, button},
    tokens::{self, ControlContext},
};
use nsh_core::prelude::*;

pub fn sections(
    ctx: Memo<impl ControlContext>,
    labels: &'static [&'static str],
    compact: &'static [&'static str],
    short: impl Fn() -> bool + Copy + 'static,
    selected: impl Fn() -> usize + Copy + 'static,
    focused: impl Fn(usize) -> bool + Copy + 'static,
    press: impl Fn(usize) + Copy + 'static,
) -> impl Iterator<Item = View> {
    labels.iter().enumerate().map(move |(i, &label)| {
        crate::controls::pill_button(
            ctx,
            None,
            move || {
                if short() {
                    compact.get(i).copied().unwrap_or(label)
                } else {
                    label
                }
            },
            move || focused(i),
            move || selected() == i,
            move || press(i),
        )
        .role(AccessibilityRole::Tab)
        .flex_1()
        .min_w_0()
        .px(px(0.))
        .max_w(move || {
            px(
                if ctx.get().controls().layout == tokens::ControlLayout::Tv {
                    140.
                } else {
                    120.
                },
            )
        })
        .label(label)
        .test_id(&format!("library-section-{i}"))
    })
}

pub fn history_confirmation(
    ctx: Memo<impl ControlContext>,
    title: &'static str,
    name: Option<String>,
    description: String,
    status: (Signal<bool>, Signal<Option<String>>),
    focused: impl Fn(bool) -> bool + Copy + 'static,
    respond: impl Fn(bool) + Copy + 'static,
) -> View {
    let (saving, failure) = status;
    let all = name.is_none();
    let choice = move |approve: bool| {
        let caption = if !approve {
            "取消"
        } else if all {
            "清空"
        } else {
            "移除"
        };
        button(
            ctx,
            None,
            caption,
            if approve {
                ButtonVariant::Destructive
            } else {
                ButtonVariant::Outlined
            },
            move || focused(approve),
            || false,
            move || !saving.get(),
            move || respond(approve),
        )
        .min_w(px(84.))
        .test_id(if approve {
            "history-approve"
        } else {
            "history-cancel"
        })
    };
    view()
        .absolute()
        .inset_0()
        .p(px(16.))
        .bg(rgb(tokens::player::SCRIM).opacity(0.68))
        .items_center()
        .justify_center()
        .child(
            view()
                .test_id("history-confirm")
                .w_full()
                .max_w(px(470.))
                .bg(tokens::POPOVER)
                .border_1()
                .border_color(tokens::hairline)
                .rounded(px(tokens::radius::XL))
                .p(px(16.))
                .gap(px(12.))
                .child(
                    text(title)
                        .text_size(move || px(ctx.get().controls().typography.section))
                        .text_color(tokens::INK)
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(name.map(|value| {
                    text(value)
                        .text_size(move || px(ctx.get().controls().typography.body))
                        .text_color(tokens::INK)
                        .number_of_lines(2)
                }))
                .child(
                    text(move || {
                        if saving.get() {
                            "正在移除…".to_owned()
                        } else {
                            failure.get().unwrap_or_else(|| description.clone())
                        }
                    })
                    .text_size(move || px(ctx.get().controls().typography.meta))
                    .text_color(tokens::MUTED),
                )
                .child(
                    view()
                        .flex_row()
                        .justify_end()
                        .gap(px(12.))
                        .child(choice(false))
                        .child(choice(true)),
                ),
        )
}
