use crate::{
    UserCard,
    dynamics::{Tool, tools},
    rich_text::{self, Run},
    tabs::TabItem,
    tokens::*,
};
use nsh_core::{element::ImageSrc, prelude::*};

pub fn badge(count: u64) -> String {
    if count > 99 {
        "99+".into()
    } else {
        count.to_string()
    }
}
pub fn tabs(
    inbox: Option<u64>,
    notices: impl IntoIterator<Item = (&'static str, u64)>,
) -> Vec<TabItem> {
    let tab = |item: TabItem, count| {
        if count == 0 {
            item
        } else {
            item.with_badge(badge(count))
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
pub(crate) const PRIVATE: &str = include_str!("../../../../assets/icons/iconoir/chat-bubble.svg");
pub(crate) const MENTION: &str = include_str!("../../../../assets/icons/iconoir/at-sign.svg");
pub(crate) const HEART: &str = include_str!("../../../../assets/icons/iconoir/heart.svg");
pub(crate) const GROUP: &str = include_str!("../../../../assets/icons/iconoir/group.svg");

pub fn desktop_tabs(
    style: ControlStyle,
    active: Option<usize>,
    counts: [u64; 5],
    select: impl Fn(usize) + Copy + 'static,
) -> View {
    let tabs = [
        ("私信", PRIVATE),
        ("回复我的", icons::CHAT),
        ("我的", MENTION),
        ("收到的赞", HEART),
        ("系统通知", icons::BELL),
    ];
    let scale = style.scale.icon / 16.;
    view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(3. * scale))
        .children(tabs.into_iter().enumerate().map(|(i, (name, glyph))| {
            let id = if i == 0 {
                "notifications-inbox".to_owned()
            } else {
                format!("notifications-tab-{}", i - 1)
            };
            let label = if counts[i] == 0 {
                name.to_owned()
            } else {
                format!("{name}  {}", badge(counts[i]))
            };
            let accessible = if glyph == MENTION {
                format!("@ {label}")
            } else {
                label.clone()
            };
            header_button(style, label, glyph, active == Some(i), move || select(i))
                .test_id(&id)
                .role(AccessibilityRole::Tab)
                .label(accessible)
        }))
}

pub fn desktop_toolbar<A: Clone + 'static>(
    style: ControlStyle,
    contacts: bool,
    actions: [A; 3],
    send: impl Fn(A) + Copy + 'static,
) -> View {
    view()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(3. * style.scale.icon / 16.))
        .children(
            [
                ("通讯录", GROUP),
                ("刷新", icons::REFRESH),
                ("消息设置", icons::SETTINGS),
            ]
            .into_iter()
            .zip(actions)
            .map(|((label, glyph), action)| {
                header_button(
                    style,
                    label.into(),
                    glyph,
                    glyph == GROUP && contacts,
                    move || send(action.clone()),
                )
            }),
        )
}

fn header_button(
    style: ControlStyle,
    label: String,
    glyph: &'static str,
    selected: bool,
    press: impl Fn() + 'static,
) -> View {
    let scale = style.scale.icon / 16.;
    view()
        .flex_row()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(6. * scale))
        .h(px(style.scale.tab_height))
        .px(px(9. * scale))
        .rounded(px(style.radii.small))
        .role(AccessibilityRole::Button)
        .label(label.clone())
        .accessibility_state(move || crate::controls::selection(selected))
        .on_press(press)
        .when(selected, |v| v.bg(PRESSED))
        .hover(|s| s.bg(HOVER))
        .focus(|s| s.bg(SELECTION))
        .child(icons::icon(glyph, 14. * scale, || INK.rgba()))
        .child(
            text(label)
                .number_of_lines(1)
                .text_size(px(style.typography.meta))
                .text_color(INK),
        )
}

pub fn rows(count: impl Fn() -> usize + 'static, row: impl Fn(Position) -> View + 'static) -> List {
    list(count, row)
        .flex_1()
        .estimated_item_size(px(100.))
        .scrollbar(false)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SessionAction {
    Read,
    Pin(bool),
    Mute(bool),
    Delete,
}
pub fn session_actions(
    pinned: bool,
    muted: bool,
    direct: bool,
) -> Vec<(&'static str, SessionAction)> {
    use SessionAction::*;
    let mut actions = vec![
        ("标记已读", Read),
        (if pinned { "取消置顶" } else { "置顶" }, Pin(!pinned)),
    ];
    if direct {
        actions.push((
            if muted {
                "取消免打扰"
            } else {
                "设为免打扰"
            },
            Mute(!muted),
        ));
    }
    actions.push(("删除会话", Delete));
    actions
}
#[derive(Clone, Default, PartialEq)]
pub struct Conversation {
    pub name: String,
    pub avatar: Option<String>,
    pub preview: String,
    pub timestamp: String,
    pub unread: u64,
    pub selected: bool,
    pub muted: bool,
    pub pinned: bool,
}
impl Conversation {
    pub fn render(&self, scale: f32) -> View {
        let size = 36. * scale;
        let meta = |s: String| {
            text(s)
                .text_color(MUTED)
                .text_size(px(11. * scale))
                .number_of_lines(1)
        };
        view()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(8. * scale))
            .p(px(10. * scale))
            .rounded(px(6.))
            .when(self.selected, |v| v.bg(SELECTION))
            .when(!self.selected, |v| v.hover(|s| s.bg(HOVER)))
            .child(
                UserCard::new(size, 14. * scale, 13. * scale)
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
                    .child(meta(self.timestamp.clone()))
                    .child(
                        (self.pinned || self.muted || (self.unread > 0 && !self.selected)).then(
                            || {
                                view()
                                    .flex_row()
                                    .gap(px(3.))
                                    .items_center()
                                    .child(self.pinned.then(|| meta("置顶".into())))
                                    .child(self.muted.then(|| {
                                        view().label("免打扰").child(icons::icon(
                                            icons::MUTE,
                                            12. * scale,
                                            || MUTED.rgba(),
                                        ))
                                    }))
                                    .child((self.unread > 0 && !self.selected).then(|| {
                                        view()
                                            .rounded_full()
                                            .px(px(5.))
                                            .py(px(1.))
                                            .bg(if self.muted { MUTED } else { ACCENT })
                                            .child(
                                                text(badge(self.unread))
                                                    .text_size(px(11. * scale))
                                                    .text_color(ON_ACCENT),
                                            )
                                    }))
                            },
                        ),
                    ),
            )
    }

    pub fn desktop_row<A: Clone + 'static>(
        &self,
        scale: f32,
        target: Option<A>,
        menu: &[Tool<A>],
        send: impl Fn(A) + Copy + 'static,
    ) -> View {
        let row = self.render(scale).when_some(target, |v, action| {
            v.role(AccessibilityRole::Button)
                .on_press(move || send(action.clone()))
        });
        crate::dynamics::row_menu(row, menu, scale, send)
    }
}
#[derive(Clone, Default, PartialEq)]
pub struct Bubble<A> {
    pub outgoing: bool,
    pub name: Option<String>,
    pub timestamp: Option<String>,
    pub avatar: Option<String>,
    pub body: Vec<Run<A>>,
    pub cover: Option<String>,
    pub image: Option<String>,
    pub heading: String,
    pub details: Vec<(String, String)>,
    pub actions: Vec<Tool<A>>,
    pub target: Option<A>,
    pub hint: String,
}
impl<A: Clone + 'static> Bubble<A> {
    pub fn render(
        &self,
        width: impl Fn() -> f32 + 'static,
        font: f32,
        send: impl Fn(A) + Copy + 'static,
    ) -> View {
        let outgoing = self.outgoing;
        let meta = |s: String| text(s).text_size(px(font * 0.84)).text_color(MUTED);
        let mut bubble = view()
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
            .when_some(self.target.clone(), |v, a| {
                v.role(AccessibilityRole::Button)
                    .on_press(move || send(a.clone()))
            })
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
            .child((!self.heading.is_empty()).then(|| {
                text(self.heading.clone())
                    .text_color(INK)
                    .text_size(px(font))
                    .font_weight(FontWeight::SEMIBOLD)
            }))
            .child((!self.body.is_empty()).then(|| {
                rich_text::paragraph(self.body.clone(), font, self.target.is_none(), send)
            }))
            .children(self.details.iter().map(|(k, v)| {
                view()
                    .flex_row()
                    .gap(px(6.))
                    .child(meta(k.clone()))
                    .child(text(v.clone()).text_color(INK).text_size(px(font)).flex_1())
            }))
            .child((!self.hint.is_empty()).then(|| meta(self.hint.clone())));
        if !self.actions.is_empty() {
            bubble = bubble.child(tools(&self.actions, send));
        }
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
                    )
                    .child(
                        (outgoing && self.avatar.is_some())
                            .then(|| UserCard::avatar(self.avatar.clone(), 32.)),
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
    pub actions: Vec<Tool<A>>,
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
                    }))
                    .child((!self.actions.is_empty()).then(|| tools(&self.actions, send))),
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
pub fn chat_composer(
    editor: impl IntoElement,
    actions: impl IntoElement,
    frame: Option<(f32, f32)>,
) -> View {
    let stacked = frame.is_some();
    view()
        .w_full()
        .gap(px(8.))
        .when(!stacked, |v| v.flex_row().items_center())
        .child(
            view()
                .min_w_0()
                .when(!stacked, |v| v.flex_1())
                .when_some(frame, |v, (scale, alpha)| {
                    v.test_id("message-editor-frame")
                        .w_full()
                        .rounded(px(7. * scale))
                        .bg(move || HOVER.rgba().opacity(0.32 * alpha))
                        .border_1()
                        .border_color(BORDER)
                })
                .child(editor),
        )
        .child(actions)
}
pub fn composer(
    draft: Signal<String>,
    busy: Signal<bool>,
    submit: impl Fn() + Copy + 'static,
) -> View {
    let ready = move || !busy.get() && draft.with(|s| !s.trim().is_empty());
    chat_composer(
        nsh_core::element::input()
            .test_id("message-input")
            .w_full()
            .min_w_0()
            .px(px(10.))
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
        view()
            .test_id("message-send")
            .role(AccessibilityRole::Button)
            .label("发送")
            .h(px(34.))
            .min_w(px(58.))
            .items_center()
            .justify_center()
            .rounded(px(7.))
            .disabled(move || !ready())
            .bg(move || if ready() { ACCENT } else { HOVER }.rgba())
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
        None,
    )
}
