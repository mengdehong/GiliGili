use crate::{icons::*, tokens::*};
use nsh_core::element::input;
use nsh_core::{SubmitBehavior, prelude::*};

pub const LIMIT: usize = 1000;

pub fn can_send(text: &str, busy: bool) -> bool {
    !busy && !text.trim().is_empty() && text.chars().count() <= LIMIT
}

pub fn reply_address<T: Copy>(target: Option<(T, T)>, root: Option<T>) -> Option<(T, T)> {
    target.or_else(|| root.map(|id| (id, id)))
}

#[derive(Clone, Copy)]
pub struct Draft {
    pub input: ElementRef,
    pub text: Signal<String>,
    pub focused: Signal<bool>,
}

impl Default for Draft {
    fn default() -> Self {
        Self::new()
    }
}

impl Draft {
    pub fn new() -> Self {
        Self {
            input: element_ref(),
            text: signal(String::new()),
            focused: signal(false),
        }
    }
    pub fn clear(self) {
        if self.focused.get_untracked() {
            self.input.blur();
        }
        self.focused.set(false);
        self.text.set(String::new());
    }
}

#[derive(Clone)]
pub enum Event {
    Change,
    Submit(String),
    CancelReply,
}

pub struct Composer {
    pub draft: Draft,
    pub reply: bool,
    pub multiline: bool,
    pub font: f32,
    placeholder: Reactive<String>,
}

impl Composer {
    pub fn new(draft: Draft, placeholder: impl IntoReactive<String>) -> Self {
        Self {
            draft,
            placeholder: placeholder.into_reactive(),
            reply: false,
            multiline: true,
            font: 14.,
        }
    }
    pub fn render(
        self,
        target: impl Fn() -> Option<String> + Copy + 'static,
        busy: impl Fn() -> bool + Copy + 'static,
        dispatch: impl Fn(Event) + Copy + 'static,
    ) -> View {
        let draft = self.draft;
        let ready = move || draft.text.with(|s| can_send(s, busy()));
        let field = input()
            .element_ref(&draft.input)
            .test_id(if self.reply {
                "reply-input"
            } else {
                "comment-input"
            })
            .w_full()
            .multiline(self.multiline)
            .min_h(px(38.))
            .max_h(px(120.))
            .py(px(8.))
            .px(px(11.))
            .rounded(px(7.))
            .border(move || px(1. / pixel_ratio().max(1.)))
            .border_color(move || {
                if draft.focused.get() {
                    ACCENT.rgba()
                } else {
                    hairline_strong()
                }
            })
            .bg(CHROME)
            .text_color(INK)
            .text_size(px(self.font))
            .max_length(LIMIT as u32)
            .placeholder(move || self.placeholder.get())
            .placeholder_color(Hsla::from(MUTED.rgba()))
            .return_key_type(ReturnKeyType::Send)
            .submit_behavior(SubmitBehavior::Submit)
            .disabled(busy)
            .value(move || draft.text.get())
            .on_focus(move || draft.focused.set(true))
            .on_blur(move || draft.focused.set(false))
            .on_change(move |s: &str| {
                draft.text.set(s.to_owned());
                dispatch(Event::Change);
            })
            .on_submit(move |s: &str| {
                if can_send(s, busy()) {
                    dispatch(Event::Submit(s.to_owned()));
                }
            });
        view()
            .w_full()
            .flex_none()
            .gap(px(4.))
            .child(when(
                move || target().is_some(),
                move || {
                    view()
                        .flex_row()
                        .items_center()
                        .role(AccessibilityRole::Button)
                        .label("取消回复")
                        .disabled(busy)
                        .on_press(move || dispatch(Event::CancelReply))
                        .child(
                            text(move || format!("回复 @{}", target().unwrap_or_default()))
                                .text_size(px(13.))
                                .text_color(ACCENT)
                                .number_of_lines(1)
                                .flex_1(),
                        )
                        .child(icon(CLOSE, 16., || MUTED.rgba()))
                },
            ))
            .child(field)
            .child(when(
                move || {
                    draft.focused.get() || draft.text.with(|s| !s.is_empty()) || target().is_some()
                },
                move || {
                    view()
                        .flex_row()
                        .items_center()
                        .flex_wrap()
                        .gap(px(4.))
                        .child(view().flex_1().min_w_0())
                        .child(
                            text(move || {
                                draft
                                    .text
                                    .with(|s| format!("{}/{LIMIT}", s.chars().count()))
                            })
                            .text_size(px(12.))
                            .text_color(MUTED)
                            .number_of_lines(1)
                            .flex_shrink(1.),
                        )
                        .child(
                            view()
                                .test_id(if self.reply {
                                    "reply-send"
                                } else {
                                    "comment-send"
                                })
                                .role(AccessibilityRole::Button)
                                .label("发送")
                                .h(px(34.))
                                .min_w(px(58.))
                                .px(px(6.))
                                .items_center()
                                .justify_center()
                                .rounded(px(7.))
                                .disabled(move || !ready())
                                .bg(move || if ready() { ACCENT } else { HOVER }.rgba())
                                .on_press(move || {
                                    if ready() {
                                        dispatch(Event::Submit(draft.text.get_untracked()))
                                    }
                                })
                                .child(
                                    text(move || if busy() { "发送中…" } else { "发送" })
                                        .text_size(px(14.))
                                        .text_color(move || {
                                            if ready() { ON_ACCENT } else { MUTED }.rgba()
                                        }),
                                ),
                        )
                },
            ))
    }
}
