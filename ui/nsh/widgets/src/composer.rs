use crate::{icons::*, tokens::*};
use nsh_core::element::input;
use nsh_core::{
    PasteBehavior, PasteEvent, ResizeMode, SubmitBehavior, element::ImageSrc, prelude::*,
};
use std::rc::Rc;

const EMOJI: &str = include_str!("../../../../assets/icons/iconoir/emoji-satisfied.svg");
const AT: &str = include_str!("../../../../assets/icons/iconoir/at-sign.svg");
const MATH: &str = include_str!("../../../../assets/icons/iconoir/asterisk.svg");
pub const LIMIT: usize = 1000;

pub fn can_send(text: &str, pictures: bool, busy: bool) -> bool {
    !busy && (pictures || !text.trim().is_empty()) && text.chars().count() <= LIMIT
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
    Pick(usize, crate::emote_picker::Selection),
    CloseEmotes,
    RetryEmotes,
    Search(String),
    User(u64, String),
    Report(u64, Option<u32>, String),
    CancelReport,
    Block,

    Change(String),
    Composing(bool),
    Focus(bool),
    Submit(String),
    CancelReply,
    Emotes,
    Mention,
    Math,
    Attach,
    Remove(usize),
    Forward(bool),
    Paste(PasteEvent),
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Tools {
    pub emotes: Option<bool>,
    pub mention: Option<bool>,
    pub math: Option<bool>,
    pub forward: Option<bool>,
    pub attach: Option<bool>,
    pub images: Vec<(String, String)>,
    pub hint: String,
    pub hold: bool,
    pub expanded: bool,
}

pub struct Composer {
    pub draft: Draft,
    pub trigger: ElementRef,
    pub reply: bool,
    pub multiline: bool,
    pub tools: Signal<Tools>,
    pub font: f32,
    pub desktop: bool,
    pub style: Option<Memo<ControlStyle>>,
    placeholder: Reactive<String>,
}

impl Composer {
    pub fn new(draft: Draft, placeholder: impl IntoReactive<String>) -> Self {
        Self {
            draft,
            trigger: element_ref(),
            placeholder: placeholder.into_reactive(),
            reply: false,
            multiline: true,
            font: 14.,
            desktop: false,
            style: None,
            tools: signal(Tools::default()),
        }
    }
    pub fn render(
        self,
        target: impl Fn() -> Option<String> + Copy + 'static,
        busy: impl Fn() -> bool + Copy + 'static,
        dispatch: impl Fn(Event) + 'static,
    ) -> View {
        let draft = self.draft;
        let trigger = self.trigger;
        let tools = self.tools;
        let dispatch = Rc::new(dispatch);
        let update = dispatch.clone();
        let composing = dispatch.clone();
        let focus = dispatch.clone();
        let blur = dispatch.clone();
        let cancel = dispatch.clone();
        let paste = dispatch.clone();
        let submit = dispatch.clone();
        let remove = dispatch.clone();
        let ready = move || {
            tools.with(|t| {
                draft
                    .text
                    .with(|s| can_send(s, !t.images.is_empty(), busy() || t.hold))
            })
        };
        let font = move || self.style.map_or(self.font, |s| s.get().typography.body);
        let scale = move || if self.desktop { font() / 14. } else { 1. };
        let field = input()
            .element_ref(&draft.input)
            .test_id(if self.reply {
                "reply-input"
            } else {
                "comment-input"
            })
            .w_full()
            .multiline(self.multiline)
            .min_h(move || px(if self.desktop { 36. * scale() } else { 38. }))
            .max_h(move || px(120. * scale()))
            .py(move || px(if self.desktop { 6. * scale() } else { 8. }))
            .px(move || px(11. * scale()))
            .rounded(move || px(if self.desktop { 4. * scale() } else { 7. }))
            .border(move || px(1. / pixel_ratio().max(1.)))
            .border_color(move || {
                if draft.focused.get() {
                    ACCENT.rgba()
                } else {
                    hairline_strong()
                }
            })
            .bg(if self.desktop { SURFACE } else { CHROME })
            .text_color(INK)
            .text_size(move || px(font()))
            .max_length(LIMIT as u32)
            .placeholder(move || self.placeholder.get())
            .placeholder_color(Hsla::from(MUTED.rgba()))
            .return_key_type(ReturnKeyType::Send)
            .submit_behavior(SubmitBehavior::Submit)
            .disabled(busy)
            .value(move || draft.text.get())
            .on_focus(move || {
                draft.focused.set(true);
                focus(Event::Focus(true));
            })
            .on_blur(move || {
                draft.focused.set(false);
                blur(Event::Focus(false));
            })
            .on_composition_change(move |e: &Composition| composing(Event::Composing(e.composing)))
            .on_change(move |s: &str| {
                draft.text.set(s.to_owned());
                update(Event::Change(s.to_owned()));
            })
            .on_submit(move |s: &str| {
                if tools.with_untracked(|t| can_send(s, !t.images.is_empty(), t.hold || busy())) {
                    submit(Event::Submit(s.to_owned()))
                }
            })
            .when(self.desktop, |v| {
                v.paste_behavior(PasteBehavior::Report)
                    .on_paste(move |e: &PasteEvent| paste(Event::Paste(e.clone())))
            });
        view()
            .w_full()
            .flex_none()
            .gap(px(4.))
            .child(when(
                move || target().is_some(),
                move || {
                    let cancel = cancel.clone();
                    view()
                        .flex_row()
                        .items_center()
                        .role(AccessibilityRole::Button)
                        .label("取消回复")
                        .disabled(busy)
                        .on_press(move || cancel(Event::CancelReply))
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
            .child(dynamic(move || {
                let t = tools.get();
                (!t.images.is_empty()).then(|| {
                    view().flex_row().flex_wrap().gap(px(6.)).children(
                        t.images
                            .into_iter()
                            .enumerate()
                            .map(|(index, (src, name))| {
                                let remove = remove.clone();
                                view()
                                    .size(px(48.))
                                    .rounded(px(5.))
                                    .overflow_hidden()
                                    .role(AccessibilityRole::Button)
                                    .label(format!("移除{name}"))
                                    .disabled(move || busy() || t.hold)
                                    .on_press(move || remove(Event::Remove(index)))
                                    .child(
                                        image(ImageSrc::from(src))
                                            .size_full()
                                            .object_fit(ResizeMode::Cover),
                                    )
                                    .child(
                                        view()
                                            .absolute()
                                            .top_0()
                                            .right_0()
                                            .bg(POPOVER)
                                            .child(icon(CLOSE, 16., || INK.rgba())),
                                    )
                            }),
                    )
                })
            }))
            .child(when(
                move || {
                    draft.focused.get()
                        || draft.text.with(|s| !s.is_empty())
                        || target().is_some()
                        || tools.with(|t| t.expanded || !t.images.is_empty())
                },
                move || {
                    let dispatch = dispatch.clone();
                    dynamic(move || {
                        let t = tools.get();
                        let send = dispatch.clone();
                        let forward = dispatch.clone();
                        view()
                            .flex_row()
                            .items_center()
                            .flex_wrap()
                            .gap(px(4.))
                            .children(
                                [
                                    (
                                        t.attach.map(|_| false),
                                        MEDIA_IMAGE,
                                        "添加图片",
                                        Event::Attach,
                                        t.attach == Some(false),
                                    ),
                                    (t.emotes, EMOJI, "表情", Event::Emotes, false),
                                    (t.mention, AT, "@ 用户", Event::Mention, false),
                                    (
                                        t.math,
                                        MATH,
                                        if t.math == Some(true) {
                                            "恢复 LaTeX 原文"
                                        } else {
                                            "LaTeX 转 Unicode"
                                        },
                                        Event::Math,
                                        false,
                                    ),
                                ]
                                .into_iter()
                                .filter_map(
                                    |(active, glyph, name, event, locked)| {
                                        let active = active?;
                                        let act = dispatch.clone();
                                        Some(
                                            view()
                                                .size(px(30.))
                                                .rounded(px(5.))
                                                .items_center()
                                                .justify_center()
                                                .role(AccessibilityRole::Button)
                                                .label(name)
                                                .tooltip(text(name).text_color(INK))
                                                .disabled(move || locked || busy())
                                                .hover(|s| s.bg(HOVER))
                                                .when(matches!(event, Event::Emotes), |v| {
                                                    v.element_ref(&trigger)
                                                })
                                                .on_press(move || act(event.clone()))
                                                .child(icon(glyph, 16., move || {
                                                    if active { ACCENT } else { MUTED }.rgba()
                                                })),
                                        )
                                    },
                                ),
                            )
                            .child(t.forward.map(|checked| {
                                view()
                                    .role(AccessibilityRole::Button)
                                    .label("转发到动态")
                                    .disabled(busy)
                                    .accessibility_state(move || {
                                        crate::controls::selection(checked)
                                    })
                                    .on_press(move || forward(Event::Forward(!checked)))
                                    .child(
                                        text(if checked {
                                            "✓ 转发到动态"
                                        } else {
                                            "转发到动态"
                                        })
                                        .text_color(if checked { ACCENT } else { MUTED })
                                        .text_size(px(12.)),
                                    )
                            }))
                            .child(view().flex_1().min_w_0())
                            .child(
                                if self.desktop {
                                    text(t.hint)
                                } else {
                                    text(move || {
                                        draft
                                            .text
                                            .with(|s| format!("{}/{LIMIT}", s.chars().count()))
                                    })
                                }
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
                                            send(Event::Submit(draft.text.get_untracked()))
                                        }
                                    })
                                    .child(
                                        text(move || {
                                            if busy() {
                                                "发送中…"
                                            } else if self.desktop && self.reply {
                                                "发送回复"
                                            } else if self.desktop {
                                                "发表评论"
                                            } else {
                                                "发送"
                                            }
                                        })
                                        .text_size(px(14.))
                                        .text_color(
                                            move || if ready() { ON_ACCENT } else { MUTED }.rgba(),
                                        ),
                                    ),
                            )
                    })
                },
            ))
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Users {
    pub matches: Vec<(u64, String)>,
    pub status: Option<String>,
}

fn chip(
    name: impl Into<String>,
    active: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let name = name.into();
    view()
        .role(AccessibilityRole::Button)
        .label(name.clone())
        .min_h(px(30.))
        .px(px(8.))
        .rounded(px(5.))
        .justify_center()
        .bg(move || if active() { SELECTION } else { CHROME }.rgba())
        .hover(|v| v.bg(HOVER))
        .accessibility_state(move || crate::controls::selection(active()))
        .on_press(press)
        .child(
            text(name)
                .text_size(px(13.))
                .text_color(move || if active() { ACCENT } else { INK }.rgba()),
        )
}

pub fn mentions(users: Signal<Users>, act: impl Fn(Event) + Copy + 'static) -> View {
    let query = signal(String::new());
    view()
        .gap(px(6.))
        .p(px(6.))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(5.))
                .child(
                    input()
                        .flex_1()
                        .min_w_0()
                        .h(px(34.))
                        .px(px(7.))
                        .text_color(INK)
                        .bg(CHROME)
                        .rounded(px(5.))
                        .auto_focus(true)
                        .placeholder("搜索用户名".to_owned())
                        .value(query)
                        .on_change(move |s: &str| query.set(s.to_owned()))
                        .on_submit(move |s: &str| act(Event::Search(s.to_owned()))),
                )
                .child(chip(
                    "查找",
                    || false,
                    move || act(Event::Search(query.get_untracked())),
                )),
        )
        .child(dynamic(move || {
            let results = users.get();
            view()
                .gap(px(4.))
                .flex_row()
                .flex_wrap()
                .child(results.status.map(|s| text(s).text_color(MUTED)))
                .children(results.matches.into_iter().map(|(id, name)| {
                    chip(
                        format!("@{name}"),
                        || false,
                        move || act(Event::User(id, name.clone())),
                    )
                }))
        }))
}

pub fn report(
    id: u64,
    reasons: &[(u32, &'static str)],
    can_block: bool,
    busy: Signal<bool>,
    act: impl Fn(Event) + Copy + 'static,
) -> View {
    let selected = signal(None);
    let detail = signal(String::new());
    view()
        .gap(px(6.))
        .p(px(10.))
        .rounded(px(6.))
        .bg(SURFACE)
        .disabled(busy)
        .child(
            text("举报评论")
                .text_color(INK)
                .font_weight(FontWeight::MEDIUM),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(4.))
                .children(reasons.iter().map(|&(key, name)| {
                    chip(
                        name,
                        move || selected.get() == Some(key),
                        move || selected.set(Some(key)),
                    )
                })),
        )
        .child(
            input()
                .h(px(36.))
                .px(px(7.))
                .bg(CHROME)
                .text_color(INK)
                .placeholder("补充说明".to_owned())
                .value(detail)
                .on_change(move |s: &str| detail.set(s.to_owned())),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(5.))
                .child(can_block.then(|| chip("本地屏蔽", || false, move || act(Event::Block))))
                .child(chip(
                    "提交举报",
                    || true,
                    move || {
                        act(Event::Report(
                            id,
                            selected.get_untracked(),
                            detail.get_untracked(),
                        ))
                    },
                ))
                .child(chip("取消", || false, move || act(Event::CancelReport))),
        )
}
