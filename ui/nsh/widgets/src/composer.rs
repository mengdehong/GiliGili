use crate::{icons::*, tokens::*};
use nsh_core::element::{ImageSrc, input};
use nsh_core::{ResizeMode, SubmitBehavior, prelude::*};
use std::rc::Rc;

const SEND_ICON: &str = include_str!("../../../../assets/icons/iconoir/send-diagonal.svg");
const EMOJI: &str = include_str!("../../../../assets/icons/iconoir/emoji-satisfied.svg");
const AT_SIGN: &str = include_str!("../../../../assets/icons/iconoir/at-sign.svg");

pub const LIMIT: usize = 1000;

pub fn can_send(text: &str, busy: bool) -> bool {
    can_send_with_media(text, 0, busy)
}

pub fn can_send_with_media(text: &str, attachments: usize, busy: bool) -> bool {
    !busy && (!text.trim().is_empty() || attachments > 0) && text.chars().count() <= LIMIT
}

pub fn reply_address<T: Copy>(target: Option<(T, T)>, root: Option<T>) -> Option<(T, T)> {
    target.or_else(|| root.map(|id| (id, id)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub thumb: String,
}

pub struct Tools {
    pub attachments: Signal<Vec<Attachment>>,
    pub max_attachments: usize,
    pub uploading: Signal<bool>,
    pub emotes_open: Signal<bool>,
    pub mentions_open: Signal<bool>,
    pub on_emotes: Rc<dyn Fn()>,
    pub on_pick_images: Rc<dyn Fn()>,
    pub on_remove_image: Rc<dyn Fn(usize)>,
    pub on_mentions: Rc<dyn Fn()>,
    pub panel: Option<AnyElement>,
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
    pub tools: Option<Tools>,
    pub excerpt: Option<Memo<String>>,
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
            tools: None,
            excerpt: None,
        }
    }
    pub fn render(
        self,
        target: impl Fn() -> Option<String> + Copy + 'static,
        busy: impl Fn() -> bool + Copy + 'static,
        dispatch: impl Fn(Event) + Copy + 'static,
    ) -> View {
        let draft = self.draft;
        let excerpt = self.excerpt;
        let prefix = if self.reply { "reply" } else { "comment" };
        let tools = self.tools;
        let inline = tools.is_some();
        let attachments_sig = tools.as_ref().map(|t| t.attachments);
        let uploading_sig = tools.as_ref().map(|t| t.uploading);
        let emotes_open_sig = tools.as_ref().map(|t| t.emotes_open);
        let mentions_open_sig = tools.as_ref().map(|t| t.mentions_open);
        let max_attachments = tools.as_ref().map_or(0, |t| t.max_attachments);
        let on_emotes = tools.as_ref().map(|t| t.on_emotes.clone());
        let on_pick_images = tools.as_ref().map(|t| t.on_pick_images.clone());
        let on_remove_image = tools.as_ref().map(|t| t.on_remove_image.clone());
        let on_mentions = tools.as_ref().map(|t| t.on_mentions.clone());
        let panel = tools.and_then(|t| t.panel);

        let is_busy = move || busy() || uploading_sig.is_some_and(|u| u.get());
        let attachment_count = move || attachments_sig.map_or(0, |a| a.with(Vec::len));
        let ready = move || {
            draft
                .text
                .with(|s| can_send_with_media(s, attachment_count(), is_busy()))
        };
        let send_button = move || {
            let button = view()
                .test_id(if self.reply {
                    "reply-send"
                } else {
                    "comment-send"
                })
                .role(AccessibilityRole::Button)
                .label("发送")
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(px(radius::SM))
                .disabled(move || !ready())
                .on_press(move || {
                    if ready() {
                        dispatch(Event::Submit(draft.text.get_untracked()))
                    }
                });
            if inline {
                button
                    .group()
                    .size(px(40.))
                    .tooltip(crate::controls::icon_hint("发送"))
                    .child(
                        view()
                            .pointer_events(PointerEvents::None)
                            .size(px(32.))
                            .rounded(px(radius::SM))
                            .items_center()
                            .justify_center()
                            .group_hover(move |s| {
                                s.bg(move || if ready() { HOVER.rgba() } else { transparent() })
                            })
                            .group_active(move |s| {
                                s.bg(move || {
                                    if ready() {
                                        PRESSED.rgba()
                                    } else {
                                        transparent()
                                    }
                                })
                            })
                            .child(icon(SEND_ICON, 20., move || {
                                if ready() {
                                    ACCENT.rgba()
                                } else {
                                    MUTED.rgba().opacity(0.55)
                                }
                            })),
                    )
            } else {
                button
                    .h(px(34.))
                    .min_w(px(58.))
                    .px(px(6.))
                    .bg(move || if ready() { ACCENT_FILL } else { HOVER }.rgba())
                    .child(
                        text(move || if busy() { "发送中…" } else { "发送" })
                            .text_size(px(14.))
                            .text_color(move || if ready() { ON_ACCENT } else { MUTED }.rgba()),
                    )
            }
        };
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
            .rounded(px(radius::SM))
            .border(move || px(1. / pixel_ratio().max(1.)))
            .border_color(move || {
                if draft.focused.get() {
                    ACCENT.rgba()
                } else {
                    BORDER.rgba()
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
                let count = attachments_sig.map_or(0, |a| a.with_untracked(Vec::len));
                let uploading = uploading_sig.is_some_and(|u| u.get_untracked());
                if can_send_with_media(s, count, busy() || uploading) {
                    dispatch(Event::Submit(s.to_owned()));
                }
            });

        let preview_strip = attachments_sig
            .zip(on_remove_image)
            .map(move |(sig, remove)| {
                dynamic(move || {
                    let list = sig.get();
                    let uploading = uploading_sig.is_some_and(|u| u.get());
                    if list.is_empty() && !uploading {
                        return None;
                    }
                    let remove = remove.clone();
                    Some(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.))
                            .children(list.into_iter().enumerate().map(move |(i, item)| {
                                let remove = remove.clone();
                                view()
                                    .test_id(&format!("{prefix}-attachment-{i}"))
                                    .size(px(54.))
                                    .rounded(px(6.))
                                    .overflow_hidden()
                                    .bg(RAISED)
                                    .child(
                                        image(ImageSrc::from(item.thumb))
                                            .absolute()
                                            .inset_0()
                                            .size_full()
                                            .object_fit(ResizeMode::Cover),
                                    )
                                    .child(
                                        view()
                                            .test_id(&format!("{prefix}-attachment-remove-{i}"))
                                            .absolute()
                                            .top(px(2.))
                                            .right(px(2.))
                                            .size(px(18.))
                                            .rounded_full()
                                            .bg(rgb(0).opacity(0.72))
                                            .items_center()
                                            .justify_center()
                                            .role(AccessibilityRole::Button)
                                            .label("移除图片")
                                            .on_press(move || remove(i))
                                            .child(
                                                text("×")
                                                    .text_size(px(11.))
                                                    .text_color(rgb(0xffffff)),
                                            ),
                                    )
                            }))
                            .child(uploading.then(|| {
                                text("正在上传图片…").text_size(px(12.)).text_color(MUTED)
                            })),
                    )
                })
            });

        let tool_btn = move |id: String,
                             glyph: &'static str,
                             title: &'static str,
                             active: Option<Signal<bool>>,
                             disabled: Box<dyn Fn() -> bool>,
                             press: Rc<dyn Fn()>| {
            let active_now = move || active.is_some_and(|s| s.get());
            view()
                .test_id(&id)
                .role(AccessibilityRole::Button)
                .label(title)
                .h(px(32.))
                .min_w(px(34.))
                .px(px(6.))
                .rounded(px(6.))
                .items_center()
                .justify_center()
                .bg(move || {
                    if active_now() {
                        active_fill_rgba()
                    } else {
                        transparent()
                    }
                })
                .hover(|s| s.bg(HOVER))
                .disabled(disabled)
                .on_press(move || press())
                .child(icon(glyph, 17., move || {
                    if active_now() {
                        ACCENT.rgba()
                    } else {
                        MUTED.rgba()
                    }
                }))
        };

        let show_controls = move || {
            draft.focused.get()
                || draft.text.with(|s| !s.is_empty())
                || target().is_some()
                || attachment_count() > 0
                || emotes_open_sig.is_some_and(|s| s.get())
                || mentions_open_sig.is_some_and(|s| s.get())
                || uploading_sig.is_some_and(|s| s.get())
        };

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
                        .gap(px(6.))
                        .child(
                            text(move || format!("回复 @{}", target().unwrap_or_default()))
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ACCENT)
                                .number_of_lines(1)
                                .when(excerpt.is_some(), |v| v.max_w(relative(0.42)))
                                .when(excerpt.is_none(), |v| v.flex_1()),
                        )
                        .child(excerpt.map(|message| {
                            text(move || message.get())
                                .test_id(&format!("{prefix}-reply-excerpt"))
                                .min_w_0()
                                .flex_1()
                                .number_of_lines(1)
                                .text_color(MUTED)
                                .text_size(px(13.))
                        }))
                        .child(
                            view()
                                .role(AccessibilityRole::Button)
                                .label("取消回复")
                                .disabled(busy)
                                .size(px(28.))
                                .hit_slop(EdgeInsets::all(px(6.)))
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .hover(|v| v.bg(HOVER))
                                .active(|v| v.bg(SELECTION))
                                .on_press(move || dispatch(Event::CancelReply))
                                .child(icon(CLOSE, 16., || MUTED.rgba())),
                        )
                },
            ))
            .child(preview_strip)
            .child(if inline {
                view()
                    .flex_row()
                    .gap(px(6.))
                    .items_center()
                    .child(view().flex_1().min_w_0().child(field))
                    .child(send_button())
            } else {
                view().child(field)
            })
            .child(when(show_controls, move || {
                let on_emotes = on_emotes.clone();
                let on_pick_images = on_pick_images.clone();
                let on_mentions = on_mentions.clone();
                view()
                    .flex_row()
                    .items_center()
                    .flex_wrap()
                    .gap(px(4.))
                    .child(on_emotes.map(move |cb| {
                        tool_btn(
                            format!("{prefix}-emote-btn"),
                            EMOJI,
                            "表情",
                            emotes_open_sig,
                            Box::new(busy),
                            cb,
                        )
                    }))
                    .child(on_pick_images.map(move |cb| {
                        tool_btn(
                            format!("{prefix}-image-btn"),
                            MEDIA_IMAGE,
                            "图片",
                            None,
                            Box::new(move || {
                                is_busy()
                                    || (max_attachments > 0
                                        && attachment_count() >= max_attachments)
                            }),
                            cb,
                        )
                    }))
                    .child(on_mentions.map(move |cb| {
                        tool_btn(
                            format!("{prefix}-mention-btn"),
                            AT_SIGN,
                            "@用户",
                            mentions_open_sig,
                            Box::new(busy),
                            cb,
                        )
                    }))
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
                    .child((!inline).then(send_button))
            }))
            .child(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn can_send_with_media_accepts_picture_only_and_enforces_limit() {
        assert!(!can_send(" ", false));
        assert!(can_send("hello", false));
        assert!(!can_send("hello", true));
        assert!(!can_send(&"字".repeat(LIMIT + 1), false));
        assert_eq!(reply_address(Some((7, 9)), Some(7)), Some((7, 9)));
        assert_eq!(reply_address(None, Some(7)), Some((7, 7)));
        assert_eq!(reply_address(None, None::<u32>), None);

        assert!(!can_send_with_media("  ", 0, false));
        assert!(can_send_with_media("  ", 1, false));
        assert!(!can_send_with_media("  ", 1, true));
        assert!(can_send_with_media("你好", 0, false));
        assert!(!can_send_with_media(&"字".repeat(LIMIT + 1), 1, false));
    }
}
