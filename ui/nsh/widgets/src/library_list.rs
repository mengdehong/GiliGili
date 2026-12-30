use crate::{
    controls::{ButtonVariant, SegmentedControl, SegmentedItem, button},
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
) -> View {
    let items = labels
        .iter()
        .enumerate()
        .map(|(i, &label)| {
            SegmentedItem::new(move || {
                SharedString::from(if short() {
                    compact.get(i).copied().unwrap_or(label)
                } else {
                    label
                })
            })
            .with_accessible_label(label)
            .with_test_id(format!("library-section-{i}"))
        })
        .collect();
    let max_width = if ctx.get_untracked().controls().layout == tokens::ControlLayout::Tv {
        140.
    } else {
        120.
    };
    SegmentedControl::new()
        .equal_width(true)
        .max_item_width(max_width)
        .role(AccessibilityRole::Tab)
        .view(ctx, items, selected, focused, || true, press)
        .flex_1()
        .min_w_0()
        .max_w(px(max_width * labels.len().max(1) as f32 + 12.))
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
        .bg(crate::sheet::modal_scrim)
        .items_center()
        .justify_center()
        .child(
            view()
                .test_id("history-confirm")
                .w_full()
                .max_w(px(470.))
                .map(crate::sheet::dialog_surface)
                .p(px(16.))
                .gap(px(12.))
                .child(
                    text(title)
                        .text_size(move || px(ctx.get().controls().typography.section))
                        .line_height(move || ctx.get().controls().typography.heading_line())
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

pub fn batch_caption(count: usize, action: &str) -> String {
    if count == 0 {
        action.to_owned()
    } else {
        format!("已选 {count} · {action}")
    }
}

pub fn selection_overlay(
    id: impl Fn() -> String + 'static,
    label: impl Fn() -> String + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    checked: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    view()
        .absolute()
        .inset_0()
        .bind_test_id(id)
        .role(AccessibilityRole::Button)
        .label(label)
        .disabled(move || !enabled())
        .accessibility_state(move || AccessibilityState {
            disabled: !enabled(),
            ..crate::controls::selection(checked())
        })
        .on_press(press)
        .rounded(px(tokens::radius::SM))
        .bg(move || {
            if checked() {
                tokens::ACCENT.rgba().opacity(0.11)
            } else {
                tokens::transparent()
            }
        })
        .border_2()
        .border_color(move || {
            if checked() {
                tokens::ACCENT.rgba()
            } else {
                tokens::transparent()
            }
        })
        .child(when(enabled, move || {
            view()
                .absolute()
                .right(px(8.))
                .top(px(8.))
                .size(px(23.))
                .border_1()
                .border_color(tokens::ON_ACCENT)
                .rounded_full()
                .bg(move || {
                    if checked() {
                        tokens::ACCENT.rgba()
                    } else {
                        rgb(tokens::player::SCRIM).opacity(0.56)
                    }
                })
                .items_center()
                .justify_center()
                .child(when(checked, move || {
                    crate::icons::icon_bold(crate::icons::DONE, 17., || tokens::ON_ACCENT.rgba())
                }))
        }))
}
