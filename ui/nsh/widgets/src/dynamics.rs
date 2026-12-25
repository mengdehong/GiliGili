use crate::{
    UserCard, VideoCard,
    controls::selection,
    icons::*,
    rich_text::{self, Run},
    tokens::*,
};
use nsh_core::{element::ImageSrc, prelude::*};

#[derive(Clone, PartialEq, Debug)]
pub struct Tool<A> {
    pub label: String,
    pub glyph: Option<&'static str>,
    pub active: bool,
    pub action: Option<A>,
}
impl<A> Tool<A> {
    pub fn new(label: impl Into<String>, action: A) -> Self {
        Self {
            label: label.into(),
            glyph: None,
            active: false,
            action: Some(action),
        }
    }
    pub fn icon(mut self, glyph: &'static str, active: bool) -> Self {
        self.glyph = Some(glyph);
        self.active = active;
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        if !enabled {
            self.action = None;
        }
        self
    }
}

pub fn tools<A: Clone + 'static>(items: &[Tool<A>], send: impl Fn(A) + Copy + 'static) -> View {
    tool_row(items, send, |_| "")
}
pub(crate) fn tool_row<A: Clone + 'static>(
    items: &[Tool<A>],
    send: impl Fn(A) + Copy + 'static,
    id: impl Fn(Option<&'static str>) -> &'static str,
) -> View {
    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(4.))
        .children(items.iter().cloned().map(move |tool| {
            let color = if tool.active { ACCENT } else { MUTED };
            let prefix = match tool.glyph {
                Some(g) if g == THUMB => "点赞",
                Some(g) if g == CHAT => "评论",
                Some(g) if g == REPEAT => "转发",
                _ => "",
            };
            let id = id(tool.glyph);
            let label = if prefix.is_empty() || tool.label.contains(prefix) {
                tool.label.clone()
            } else {
                format!("{prefix} {}", tool.label)
            };
            view()
                .when(!id.is_empty(), |v| v.test_id(id))
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(5.))
                .px(px(7.))
                .min_h(px(32.))
                .rounded(px(6.))
                .role(AccessibilityRole::Button)
                .label(label)
                .accessibility_state(move || selection(tool.active))
                .when(tool.action.is_none(), |v| v.opacity(0.52).disabled(true))
                .when_some(tool.action, |v, a| {
                    v.on_press(move || send(a.clone()))
                        .hover(|v| v.bg(HOVER))
                        .active(|v| v.bg(PRESSED))
                })
                .child(tool.glyph.map(|g| icon(g, 16., move || color.rgba())))
                .child(
                    text(tool.label)
                        .text_size(px(13.))
                        .text_color(color)
                        .number_of_lines(1),
                )
        }))
}

pub fn menu<A: Clone + 'static>(
    content: View,
    items: &[Tool<A>],
    send: impl Fn(A) + Copy + 'static,
) -> View {
    menu_with_state(content, items, signal(false), send)
}
fn menu_with_state<A: Clone + 'static>(
    content: View,
    items: &[Tool<A>],
    open: Signal<bool>,
    send: impl Fn(A) + Copy + 'static,
) -> View {
    if items.is_empty() {
        return content;
    }
    let toggle = move || open.update(|o| *o = !*o);
    let choices = items.to_vec();
    view()
        .w_full()
        .on_context_menu(move |_: &ContextMenuEvent| open.set(true))
        .on_long_press(move || open.set(true))
        .child(
            view()
                .flex_row()
                .items_center()
                .child(content.flex_1().min_w_0())
                .child(
                    view()
                        .size(px(32.))
                        .items_center()
                        .justify_center()
                        .role(AccessibilityRole::Button)
                        .label("更多")
                        .on_press(toggle)
                        .rounded(px(6.))
                        .hover(|s| s.bg(HOVER))
                        .child(icon(MORE_HORIZ, 17., || MUTED.rgba())),
                ),
        )
        .child(when(open, move || {
            crate::sheet::popover_surface(
                tools(&choices, move |a| {
                    open.set(false);
                    send(a)
                })
                .p(px(6.)),
            )
        }))
}

#[derive(Clone, Default, PartialEq)]
pub struct Author {
    pub name: String,
    pub avatar: Option<String>,
    pub updated: bool,
    pub selected: bool,
}
impl Author {
    pub fn chip(&self, scale: f32, press: impl Fn() + 'static) -> View {
        let selected = self.selected;
        view()
            .flex_row()
            .gap(px(5. * scale))
            .items_center()
            .h(px(30. * scale))
            .rounded(px(6. * scale))
            .px(px(5. * scale))
            .when(selected, |v| v.bg(SELECTION))
            .hover(|s| s.bg(HOVER))
            .role(AccessibilityRole::Button)
            .label(if self.updated {
                format!("{}，有新动态", self.name)
            } else {
                self.name.clone()
            })
            .accessibility_state(move || selection(selected))
            .on_press(press)
            .child(UserCard::avatar(self.avatar.clone(), 22. * scale))
            .child(
                text(self.name.clone())
                    .flex_shrink(1.)
                    .number_of_lines(1)
                    .text_size(px(13. * scale))
                    .text_color(if selected { ACCENT } else { INK }),
            )
            .child(
                self.updated
                    .then(|| view().size(px(6.)).rounded_full().bg(ACCENT)),
            )
    }
}
pub fn category_tab(
    ctx: Memo<impl ControlContext>,
    index: usize,
    title: String,
    selected: bool,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    crate::controls::pill_button(ctx, None, title, focused, move || selected, press)
        .role(AccessibilityRole::Tab)
        .test_id(&format!("social-tab-{index}"))
        .flex_1()
        .min_w_0()
        .px(px(0.))
        .max_w(move || {
            px(if ctx.get().controls().layout == ControlLayout::Tv {
                140.
            } else {
                120.
            })
        })
}
pub fn category(index: usize, label: impl Into<SharedString>) -> crate::tabs::TabItem {
    crate::tabs::TabItem::new(label).with_test_id(format!("social-tab-{index}"))
}

#[derive(Clone, PartialEq)]
pub struct Photo<A> {
    pub url: String,
    pub size: Option<(u32, u32)>,
    pub action: A,
}

pub fn photos<A: Clone + 'static>(
    id: &str,
    items: &[Photo<A>],
    send: impl Fn(A) + Copy + 'static,
) -> View {
    let columns = match items.len() {
        1 => 1,
        2 | 4 => 2,
        _ => 3,
    };
    let mut grid = view().w_full().max_w(px(520.)).gap(px(7.));
    for (row, chunk) in items[..items.len().min(9)].chunks(columns).enumerate() {
        let mut line = view().w_full().flex_row().gap(px(7.));
        for (col, pic) in chunk.iter().enumerate() {
            let index = row * columns + col;
            let ratio = pic
                .size
                .filter(|&(w, h)| columns == 1 && w > 0 && h > 0)
                .map_or(1., |(w, h)| w as f32 / h as f32);
            if columns == 1 {
                grid = grid.max_w(px((420. * ratio).clamp(80., 480.)));
            }
            let action = pic.action.clone();
            line = line.child(
                view()
                    .test_id(&format!("social-picture-{id}-{index}"))
                    .flex_1()
                    .min_w_0()
                    .aspect_ratio(ratio)
                    .overflow_hidden()
                    .rounded(px(8.))
                    .bg(HOVER)
                    .role(AccessibilityRole::Button)
                    .label(format!("查看第 {} 张图片", index + 1))
                    .on_press(move || send(action.clone()))
                    .child(
                        image(ImageSrc::from(pic.url.clone()))
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(if columns == 1 {
                                ResizeMode::Contain
                            } else {
                                ResizeMode::Cover
                            }),
                    )
                    .child((index == 8 && items.len() > 9).then(|| {
                        view()
                            .absolute()
                            .inset_0()
                            .items_center()
                            .justify_center()
                            .bg(move || BG.rgba().opacity(0.56))
                            .child(text(format!("+{}", items.len() - 9)).text_color(INK))
                    })),
            );
        }
        grid = grid.child(line.children((chunk.len()..columns).map(|_| view().flex_1())));
    }
    grid
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Video,
    Live,
    Article,
    Reserve,
    Other,
}

#[derive(Clone, PartialEq)]
pub struct Media<A> {
    pub kind: Kind,
    pub title: String,
    pub cover: Option<String>,
    pub summary: String,
    pub meta: String,
    pub badge: Option<String>,
    pub action: Option<A>,
}
impl<A: Clone + 'static> Media<A> {
    pub fn render(&self, id: &str, layout: Layout, send: impl Fn(A) + Copy + 'static) -> View {
        let horizontal = layout.horizontal || !matches!(self.kind, Kind::Video | Kind::Live);
        let cover = self.cover.clone().map(|url| {
            VideoCard::cover(
                image(ImageSrc::from(url))
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ResizeMode::Cover),
                6.,
            )
            .test_id(&format!("social-cover-{id}"))
            .when(horizontal, |v| {
                v.w(px((layout.width * 0.34).clamp(80., 210.))).flex_none()
            })
            .when(!horizontal, |v| v.w_full())
            .child(
                self.badge
                    .clone()
                    .map(|s| VideoCard::duration(s, || 1., rgb(0).opacity(0.7), rgb(0xffffff))),
            )
        });
        view()
            .test_id(&format!("social-media-{id}"))
            .w_full()
            .gap(px(9.))
            .rounded(px(8.))
            .p(px(7.))
            .bg(SURFACE)
            .when(horizontal, |v| v.flex_row().items_center())
            .when_some(self.action.clone(), |v, a| {
                v.role(AccessibilityRole::Button)
                    .label(self.title.clone())
                    .on_press(move || send(a.clone()))
                    .hover(|v| v.bg(HOVER))
                    .active(|v| v.opacity(0.75))
            })
            .child(cover)
            .child((self.kind == Kind::Reserve).then(|| icon(BELL, 18., || ACCENT.rgba())))
            .child(
                view()
                    .min_w_0()
                    .gap(px(4.))
                    .when(horizontal, |v| v.flex_1())
                    .child(
                        text(self.title.clone())
                            .text_color(INK)
                            .text_size(px(layout.font))
                            .font_weight(FontWeight::MEDIUM)
                            .number_of_lines(2),
                    )
                    .child((!self.summary.is_empty()).then(|| {
                        text(self.summary.clone())
                            .test_id(&format!("social-summary-{id}"))
                            .text_size(px(layout.font * 0.87))
                            .text_color(MUTED)
                            .number_of_lines(2)
                    }))
                    .child((!self.meta.is_empty()).then(|| {
                        text(self.meta.clone())
                            .text_color(MUTED)
                            .text_size(px(layout.font * 0.8))
                            .number_of_lines(2)
                    })),
            )
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Layout {
    pub width: f32,
    pub font: f32,
    pub horizontal: bool,
    pub detail: bool,
    pub selectable: bool,
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            width: 360.,
            font: 15.,
            horizontal: false,
            detail: false,
            selectable: false,
        }
    }
}

#[derive(Default, Clone, PartialEq)]
pub struct Card<A> {
    pub author: Option<(String, Option<String>, A)>,
    pub byline: String,
    pub title: String,
    pub runs: Vec<Run<A>>,
    pub pictures: Vec<Photo<A>>,
    pub media: Vec<Media<A>>,
    pub original: Option<Box<Card<A>>>,
    pub expand: Option<(bool, bool, A)>,
    pub open: Option<A>,
    pub actions: Vec<Tool<A>>,
    pub menu: Vec<Tool<A>>,
}
impl<A: Clone + 'static> Card<A> {
    pub fn render(&self, id: &str, layout: Layout, send: impl Fn(A) + Copy + 'static) -> View {
        let font = layout.font;
        let mut body = view()
            .w_full()
            .gap(px(8.))
            .when_some(self.open.clone(), |v, a| {
                v.on_press(move || send(a.clone()))
            });
        if let Some((name, avatar, a)) = &self.author {
            let a = a.clone();
            let size = font * 2.6;
            body = body.child(
                UserCard::new(size, font, font * 0.8)
                    .identity(
                        UserCard::avatar(avatar.clone(), size),
                        name.clone(),
                        (!self.byline.is_empty()).then(|| text(self.byline.clone())),
                        None,
                        None::<View>,
                    )
                    .test_id(&format!("social-author-{id}"))
                    .label(format!("查看{name}的空间"))
                    .on_press(move || send(a.clone())),
            );
        } else if !self.byline.is_empty() {
            body = body.child(
                text(self.byline.clone())
                    .text_color(MUTED)
                    .text_size(px(font * 0.8)),
            );
        }
        if !self.title.is_empty() {
            body = body.child(
                text(self.title.clone())
                    .text_color(INK)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(font))
                    .number_of_lines(2),
            );
        }
        if !self.runs.is_empty() {
            let prose = rich_text::paragraph(self.runs.clone(), font, layout.selectable, send)
                .test_id(&format!("social-body-{id}"));
            body = if layout.detail {
                body.child(prose)
            } else {
                let expanded = signal(self.expand.as_ref().is_some_and(|e| e.0));
                let external = self.expand.clone();
                let capacity = (layout.width / font).max(1.) as usize;
                let long = self
                    .runs
                    .iter()
                    .map(Run::label)
                    .collect::<String>()
                    .lines()
                    .map(|s| s.chars().count().max(1).div_ceil(capacity))
                    .sum::<usize>()
                    > 6;
                body.child(rich_text::expandable(
                    prose,
                    format!("dynamic-{id}"),
                    6,
                    font * 1.5,
                    expanded,
                    long || external.as_ref().is_some_and(|e| e.1),
                    move || {
                        if let Some((_, _, a)) = &external {
                            send(a.clone())
                        } else {
                            expanded.update(|v| *v = !*v)
                        }
                    },
                ))
            };
        }
        if !self.pictures.is_empty() {
            body = body.child(photos(id, &self.pictures, send));
        }
        body = body.children(self.media.iter().enumerate().map(|(i, m)| {
            m.render(
                &if i == 0 {
                    id.to_owned()
                } else {
                    format!("{id}-{i}")
                },
                layout,
                send,
            )
        }));
        if let Some(original) = &self.original {
            body = body.child(
                view()
                    .test_id(&format!("social-original-{id}"))
                    .w_full()
                    .rounded(px(8.))
                    .border_l(px(2.))
                    .border_color(BORDER)
                    .bg(SURFACE)
                    .p(px(12.))
                    .when_some(original.open.clone(), |v, a| {
                        v.role(AccessibilityRole::Button)
                            .label("查看原动态")
                            .on_press(move || send(a.clone()))
                    })
                    .child(original.render(
                        &format!("{id}-original"),
                        Layout {
                            width: layout.width - 24.,
                            ..layout
                        },
                        send,
                    )),
            );
        }
        if !self.actions.is_empty() || !self.menu.is_empty() {
            let open = signal(false);
            body = body
                .when(!self.menu.is_empty(), |v| {
                    v.on_context_menu(move |_: &ContextMenuEvent| open.set(true))
                        .on_long_press(move || open.set(true))
                })
                .child(menu_with_state(
                    tools(&self.actions, send),
                    &self.menu,
                    open,
                    send,
                ));
        }
        body
    }
}

pub fn composer<A: Clone + 'static>(
    editor: impl IntoElement,
    attachments: impl IntoElement,
    options: &[Tool<A>],
    publish: Tool<A>,
    send: impl Fn(A) + Copy + 'static,
) -> View {
    composer_layout(editor, attachments, publish_bar(options, publish, send))
}
pub fn composer_layout(
    editor: impl IntoElement,
    attachments: impl IntoElement,
    actions: impl IntoElement,
) -> View {
    view()
        .w_full()
        .gap(px(8.))
        .child(editor)
        .child(attachments)
        .child(actions)
}

pub fn publish_bar<A: Clone + 'static>(
    options: &[Tool<A>],
    publish: Tool<A>,
    send: impl Fn(A) + Copy + 'static,
) -> View {
    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .child(tools(options, send).flex_1().min_w_0())
        .child(
            crate::controls::button(
                computed(ControlStyle::default),
                None,
                publish.label,
                crate::controls::ButtonVariant::Primary,
                || false,
                || false,
                {
                    let enabled = publish.action.is_some();
                    move || enabled
                },
                move || {
                    if let Some(a) = publish.action.clone() {
                        send(a)
                    }
                },
            )
            .test_id("dynamic-publish"),
        )
}

pub fn editor(
    draft: crate::composer::Draft,
    busy: impl Fn() -> bool + Copy + 'static,
) -> impl IntoElement {
    nsh_core::element::input()
        .test_id("dynamic-editor-body")
        .element_ref(&draft.input)
        .multiline(true)
        .min_h(px(104.))
        .max_h(px(280.))
        .w_full()
        .p(px(10.))
        .text_size(px(15.))
        .text_color(INK)
        .placeholder("分享你的动态…")
        .placeholder_color(Hsla::from(MUTED.rgba()))
        .disabled(busy)
        .value(move || draft.text.get())
        .on_change(move |s: &str| draft.text.set(s.to_owned()))
        .on_focus(move || draft.focused.set(true))
        .on_blur(move || draft.focused.set(false))
}
