use crate::{
    UserCard,
    rich_text::{self, Run},
    tabs::TabItem,
    tokens::*,
};
use nsh_core::{element::ImageSrc, prelude::*};

pub fn tabs(
    inbox: Option<u64>,
    notices: impl IntoIterator<Item = (&'static str, u64)>,
) -> Vec<TabItem> {
    let tab = |item: TabItem, count| {
        if count == 0 {
            item
        } else {
            item.with_badge(crate::nav_shell::badge_text(count, false))
        }
    };
    inbox
        .into_iter()
        .map(|n| tab(TabItem::new("私信").with_test_id("notifications-inbox"), n))
        .chain(notices.into_iter().enumerate().map(|(i, (label, n))| {
            tab(
                TabItem::new(label).with_test_id(format!("notifications-tab-{i}")),
                n,
            )
        }))
        .collect()
}

pub fn rows(count: impl Fn() -> usize + 'static, row: impl Fn(Position) -> View + 'static) -> List {
    list(count, row)
        .flex_1()
        .estimated_item_size(px(100.))
        .scrollbar(false)
}

#[derive(Clone, Default, PartialEq)]
pub struct Conversation {
    pub name: String,
    pub avatar: Option<String>,
    pub preview: String,
    pub timestamp: String,
    pub unread: u64,
    pub selected: bool,
}
impl Conversation {
    pub fn render(&self) -> View {
        let size = 36.;
        view()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .p(px(10.))
            .rounded(px(6.))
            .when(self.selected, |v| v.bg(SELECTION))
            .when(!self.selected, |v| v.hover(|s| s.bg(HOVER)))
            .child(
                UserCard::new(size, 14., 13.)
                    .identity(
                        UserCard::avatar(self.avatar.clone(), size),
                        self.name.clone(),
                        Some(text(self.preview.replace(['\r', '\n'], " "))),
                        None,
                        None::<View>,
                    )
                    .flex_1(),
            )
            .child(
                view()
                    .items_end()
                    .gap(px(3.))
                    .child(
                        text(self.timestamp.clone())
                            .text_color(MUTED)
                            .text_size(px(11.))
                            .number_of_lines(1),
                    )
                    .child((self.unread > 0 && !self.selected).then(|| {
                        view()
                            .rounded(px(radius::XS))
                            .px(px(5.))
                            .py(px(1.))
                            .bg(ACCENT)
                            .child(
                                text(crate::nav_shell::badge_text(self.unread, false))
                                    .text_size(px(11.))
                                    .text_color(ON_ACCENT),
                            )
                    })),
            )
    }
}
#[derive(Clone, Default, PartialEq)]
pub struct Bubble<A> {
    pub outgoing: bool,
    pub system: bool,
    pub name: Option<String>,
    pub timestamp: Option<String>,
    pub avatar: Option<String>,
    pub body: Vec<Run<A>>,
    pub cover: Option<String>,
    pub image: Option<String>,
    pub hint: String,
}
impl<A: Clone + 'static> Bubble<A> {
    pub fn render(
        &self,
        width: impl Fn() -> f32 + 'static,
        font: f32,
        send: impl Fn(A) + Copy + 'static,
    ) -> View {
        let meta = |s: String| text(s).text_size(px(font * 0.84)).text_color(MUTED);
        if self.system {
            return view()
                .test_id("chat-system-notice")
                .w_full()
                .px(px(16.))
                .py(px(8.))
                .items_center()
                .justify_center()
                .gap(px(4.))
                .child(self.timestamp.clone().map(meta))
                .child((!self.body.is_empty()).then(|| {
                    view()
                        .max_w(move || px((width() * 0.84).clamp(160., 520.)))
                        .items_center()
                        .child(
                            rich_text::paragraph(self.body.clone(), font * 0.86, false, send)
                                .text_color(MUTED)
                                .text_center(),
                        )
                }));
        }
        let outgoing = self.outgoing;
        let bubble = view()
            .test_id(if outgoing {
                "chat-bubble-outgoing"
            } else {
                "chat-bubble-incoming"
            })
            .min_w_0()
            .max_w(move || px((width() * 0.71).clamp(110., 540.)))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(12.))
            .when(outgoing, |v| v.rounded_tr(px(4.)))
            .when(!outgoing, |v| v.rounded_tl(px(4.)))
            .border_1()
            .border_color(BORDER)
            .bg(move || {
                if outgoing {
                    ACCENT.rgba().opacity(0.18)
                } else {
                    HOVER.rgba()
                }
            })
            .gap(px(6.))
            .child(self.cover.clone().map(|url| {
                image(ImageSrc::from(url))
                    .w(px(190.))
                    .max_w_full()
                    .aspect_ratio(16. / 9.)
                    .rounded(px(6.))
                    .object_fit(ResizeMode::Cover)
            }))
            .child(self.image.clone().map(|url| {
                image(ImageSrc::from(url))
                    .w(px(192.))
                    .max_w_full()
                    .h(px(148.))
                    .rounded(px(6.))
                    .object_fit(ResizeMode::Contain)
            }))
            .child(
                (!self.body.is_empty())
                    .then(|| rich_text::paragraph(self.body.clone(), font, true, send)),
            )
            .child((!self.hint.is_empty()).then(|| meta(self.hint.clone())));
        view()
            .w_full()
            .px(px(9.))
            .py(px(7.))
            .gap(px(6.))
            .child(
                self.timestamp
                    .clone()
                    .map(|s| view().items_center().child(meta(s))),
            )
            .child(
                view()
                    .flex_row()
                    .gap(px(8.))
                    .when(outgoing, |v| v.justify_end())
                    .child((!outgoing).then(|| UserCard::avatar(self.avatar.clone(), 32.)))
                    .child(
                        view()
                            .min_w_0()
                            .gap(px(3.))
                            .child(self.name.clone().map(meta))
                            .child(bubble),
                    ),
            )
    }
}
#[derive(Clone, Default, PartialEq)]
pub struct Notice<A> {
    pub heading: String,
    pub avatar: Option<String>,
    pub timestamp: String,
    pub system: bool,
    pub body: Vec<Run<A>>,
    pub quote: Vec<Run<A>>,
    pub cover: Option<String>,
}
impl<A: Clone + 'static> Notice<A> {
    pub fn render(&self, font: f32, cover_width: f32, send: impl Fn(A) + Copy + 'static) -> View {
        view()
            .w_full()
            .flex_row()
            .gap(px(10.))
            .p(px(12.))
            .hover(|s| s.bg(HOVER))
            .child((!self.system).then(|| UserCard::avatar(self.avatar.clone(), 36.)))
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                text(self.heading.clone())
                                    .min_w_0()
                                    .flex_1()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(font))
                                    .text_color(INK)
                                    .number_of_lines(3),
                            )
                            .child(
                                text(self.timestamp.clone())
                                    .text_color(META)
                                    .text_size(px(font * 0.8))
                                    .number_of_lines(1),
                            ),
                    )
                    .child(
                        (!self.body.is_empty())
                            .then(|| rich_text::paragraph(self.body.clone(), font, false, send)),
                    )
                    .child((!self.quote.is_empty()).then(|| {
                        view()
                            .border_l(px(2.))
                            .border_color(BORDER)
                            .pl(px(8.))
                            .child(
                                rich_text::paragraph(self.quote.clone(), font * 0.88, false, send)
                                    .text_color(MUTED),
                            )
                    })),
            )
            .child(self.cover.clone().map(|url| {
                image(ImageSrc::from(url))
                    .w(px(cover_width))
                    .h(px(44.))
                    .rounded(px(6.))
                    .object_fit(ResizeMode::Cover)
            }))
    }
}

pub fn composer(
    draft: Signal<String>,
    busy: Signal<bool>,
    submit: impl Fn() + Copy + 'static,
) -> View {
    let ready = move || !busy.get() && draft.with(|s| !s.trim().is_empty());
    view()
        .w_full()
        .gap(px(8.))
        .flex_row()
        .items_center()
        .child(
            view().min_w_0().flex_1().child(
                nsh_core::element::input()
                    .test_id("message-input")
                    .w_full()
                    .min_w_0()
                    .px(px(11.))
                    .py(px(8.))
                    .bg(BG)
                    .rounded(px(6.))
                    .border_1()
                    .border_color(BORDER)
                    .min_h(px(38.))
                    .max_h(px(120.))
                    .multiline(true)
                    .text_color(INK)
                    .caret_color(Hsla::from(ACCENT.rgba()))
                    .text_size(px(14.))
                    .placeholder("发送私信…")
                    .placeholder_color(Hsla::from(META.rgba()))
                    .value(move || draft.get())
                    .disabled(move || busy.get())
                    .on_change(move |s: &str| draft.set(s.into())),
            ),
        )
        .child(
            view()
                .test_id("message-send")
                .role(AccessibilityRole::Button)
                .label("发送")
                .h(px(34.))
                .min_w(px(58.))
                .items_center()
                .justify_center()
                .rounded(px(radius::SM))
                .disabled(move || !ready())
                .bg(move || if ready() { ACCENT_FILL } else { HOVER }.rgba())
                .on_press(move || {
                    if ready() {
                        submit()
                    }
                })
                .child(
                    text("发送")
                        .text_size(px(14.))
                        .text_color(move || if ready() { ON_ACCENT } else { MUTED }.rgba()),
                ),
        )
}
