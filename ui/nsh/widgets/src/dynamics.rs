use crate::{
    UserCard, VideoCard,
    controls::selection,
    icons::*,
    rich_text::{self, Run},
    tokens::*,
};
use nsh_core::{element::ImageSrc, prelude::*};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Default)]
pub struct MenuHost(Arc<AtomicBool>);

impl MenuHost {
    pub const DISMISS: &'static str = "giligili.dismiss-menu";

    pub fn is_open(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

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

pub const REPOST: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" xmlns="http://www.w3.org/2000/svg"><path d="m2 9 4-4 4 4M6 5v11a2 2 0 0 0 2 2h6m8-3-4 4-4-4m4 4V8a2 2 0 0 0-2-2h-6"/></svg>"#;
pub const COMMENT: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" xmlns="http://www.w3.org/2000/svg"><path d="M4 16a9 9 0 1 1 4 4l-5 1z"/></svg>"#;

pub fn reactions<A>(
    like: Tool<A>,
    liked: bool,
    repost: Tool<A>,
    comment: Tool<A>,
    active: bool,
) -> [Tool<A>; 3] {
    [
        like.icon(THUMB, liked),
        repost.icon(REPOST, false),
        comment.icon(COMMENT, active),
    ]
}

pub fn tools<A: Clone + 'static>(items: &[Tool<A>], send: impl Fn(A) + Copy + 'static) -> View {
    tool_row(items, send, |_| "")
}
pub(crate) fn tool_row<A: Clone + 'static>(
    items: &[Tool<A>],
    send: impl Fn(A) + Copy + 'static,
    id: impl Fn(Option<&'static str>) -> &'static str,
) -> View {
    scaled_tools(items, send, id, 1., false)
}

fn scaled_tools<A: Clone + 'static>(
    items: &[Tool<A>],
    send: impl Fn(A) + Copy + 'static,
    id: impl Fn(Option<&'static str>) -> &'static str,
    scale: f32,
    compact: bool,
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
                Some(g) if g == CHAT || g == COMMENT => "评论",
                Some(g) if g == REPEAT || g == REPOST => "转发",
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
                .gap(px(if compact { 3. } else { 5. } * scale))
                .px(px(7. * scale))
                .min_h(px(if compact { 22. } else { 32. } * scale))
                .rounded(px(if compact { 4. } else { 6. } * scale))
                .when(tool.active, |v| v.bg(SELECTION))
                .role(AccessibilityRole::Button)
                .label(label)
                .accessibility_state(move || selection(tool.active))
                .when(tool.action.is_none(), |v| v.opacity(0.52).disabled(true))
                .when_some(tool.action, |v, a| {
                    v.on_press(move || send(a.clone()))
                        .hover(|v| v.bg(HOVER))
                        .active(|v| v.bg(PRESSED))
                })
                .child(tool.glyph.map(|g| {
                    icon(g, if compact { 13. } else { 16. } * scale, move || {
                        color.rgba()
                    })
                }))
                .child(
                    text(tool.label)
                        .text_size(px(if compact { 12. } else { 13. } * scale))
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
    menu_with_state(content, items, signal(false), None, 1., send)
}

pub(crate) fn row_menu<A: Clone + 'static>(
    content: View,
    items: &[Tool<A>],
    scale: f32,
    send: impl Fn(A) + Copy + 'static,
) -> View {
    if items.is_empty() {
        return content;
    }
    let hover = signal(false);
    menu_with_state(content, items, signal(false), Some(hover), scale, send)
        .test_id("conversation-menu-row")
        .on_mouse_enter(move |_: &MouseEvent| hover.set(true))
        .on_mouse_leave(move |_: &MouseEvent| hover.set(false))
}

fn menu_with_state<A: Clone + 'static>(
    content: View,
    items: &[Tool<A>],
    open: Signal<bool>,
    hover: Option<Signal<bool>>,
    scale: f32,
    send: impl Fn(A) + Copy + 'static,
) -> View {
    if items.is_empty() {
        return content;
    }
    let anchor = element_ref();
    let focused = signal(false);
    let choices = items.to_vec();
    let cancel = move || {
        open.set(false);
        anchor.focus();
    };
    let more = view()
        .element_ref(&anchor)
        .size(px(22. * scale))
        .flex_none()
        .items_center()
        .justify_center()
        .role(AccessibilityRole::Button)
        .label("更多")
        .focusable(true)
        .on_focus(move || focused.set(true))
        .on_blur(move || focused.set(false))
        .on_press(move || open.update(|o| *o = !*o))
        .rounded(px(5. * scale))
        .when_some(hover, |v, hover| {
            v.absolute()
                .right(px(6. * scale))
                .size(px(40. * scale))
                .bg(SURFACE)
                .opacity(move || {
                    if hover.get() || focused.get() || open.get() {
                        1_f32
                    } else {
                        0.
                    }
                })
        })
        .hover(|s| s.bg(HOVER))
        .child(icon(MORE_HORIZ, 15. * scale, || MUTED.rgba()));
    view()
        .w_full()
        .flex_row()
        .items_center()
        .on_context_menu(move |_: &ContextMenuEvent| open.set(true))
        .on_long_press(move || open.set(true))
        .child(content.flex_1().min_w_0())
        .child(more)
        .child(when(open, move || {
            if let Some(host) = engine_context::<MenuHost>() {
                host.0.store(true, Ordering::Relaxed);
                cleanup(move || host.0.store(false, Ordering::Relaxed));
                on_host_event(MenuHost::DISMISS, move |_| cancel());
                anchor.focus();
            }
            let panel = view()
                .w(px(176. * scale))
                .p(px(5. * scale))
                .children(choices.iter().map(|choice| {
                    let enabled = choice.action.is_some();
                    view()
                        .w_full()
                        .justify_center()
                        .min_h(px(30. * scale))
                        .px(px(9. * scale))
                        .rounded(px(4. * scale))
                        .role(AccessibilityRole::Button)
                        .label(choice.label.clone())
                        .when(!enabled, |v| v.opacity(0.52).disabled(true))
                        .when_some(choice.action.clone(), |v, action| {
                            v.hover(|s| s.bg(HOVER))
                                .focus(|s| s.bg(SELECTION))
                                .on_press(move || {
                                    open.set(false);
                                    send(action.clone())
                                })
                        })
                        .child(
                            text(choice.label.clone())
                                .text_color(INK)
                                .text_size(px(13. * scale)),
                        )
                }));
            view().absolute().child(
                overlay()
                    .anchor(&anchor)
                    .placement(Placement::Bottom)
                    .align(Align::End)
                    .offset(px(3.))
                    .on_press_outside(move |_: &Point<Points>| open.set(false))
                    .on_cancel(cancel)
                    .child(crate::sheet::popover_surface(panel)),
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
            .rounded_full()
            .bg(move || HOVER.rgba().opacity(0.55))
            .px(px(9. * scale))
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
            .child(self.updated.then(|| {
                view()
                    .absolute()
                    .left(px(26. * scale))
                    .top(px(4. * scale))
                    .size(px(6. * scale))
                    .rounded_full()
                    .bg(ACCENT)
            }))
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
    album(id, items, Layout::default(), false, send)
}

fn album<A: Clone + 'static>(
    id: &str,
    items: &[Photo<A>],
    layout: Layout,
    has_text: bool,
    send: impl Fn(A) + Copy + 'static,
) -> View {
    let scale = layout.scale();
    let width = layout.width.max(1.);
    let quote = layout.mode == Mode::Quote;
    let compact = layout.mode == Mode::Grid;
    let mobile = layout.mode == Mode::Standard;
    let beside = layout.beside(has_text);
    let gap = if mobile { 7. } else { 4. * scale };
    let count = items.len();
    let visible = if quote {
        count.min(1)
    } else if compact || mobile {
        count.min(9)
    } else {
        count
    };
    let columns = match visible {
        1 => 1,
        2 | 4 => 2,
        _ => 3,
    };
    let aspect = items
        .first()
        .and_then(|p| p.size)
        .filter(|&(w, h)| w > 0 && h > 0)
        .map_or(4. / 3., |(w, h)| w as f32 / h as f32);
    let tall = !layout.detail && !mobile && count == 1 && aspect < 0.5;
    let ratio = if quote || count > 1 {
        1.
    } else if tall {
        0.75
    } else {
        aspect
    };
    let limit = if quote {
        96. * scale
    } else if mobile {
        if count == 1 {
            (420. * ratio).clamp(80., 480.)
        } else {
            520.
        }
    } else if count > 1 && compact {
        let rows = visible.div_ceil(columns) as f32;
        let height = if beside { 224. } else { 300. } * scale;
        let cap = if beside {
            (width * 0.44).min(280. * scale)
        } else {
            480. * scale
        };
        cap.min((height + gap) / rows * columns as f32 - gap)
    } else if count > 1 {
        width
    } else if layout.detail {
        let height = if aspect <= 1. {
            (width * 0.46).clamp(300. * scale, 660. * scale)
        } else {
            (width * 0.75).min(880. * scale)
        };
        height * ratio
    } else if beside {
        (width * 0.44).min(320. * scale).min(180. * scale * ratio)
    } else {
        (if compact { 252. } else { 360. }) * scale * ratio
    };
    let album_width = width.min(limit);
    let cell = ((album_width + gap) / columns as f32 - gap).max(1.);
    let mut grid = view()
        .gap(px(gap))
        .flex_none()
        .when(mobile, |v| v.w_full().max_w(px(limit)))
        .when(!mobile, |v| v.w(px(album_width)).max_w_full())
        .when(layout.detail, |v| v.self_center());
    for (row, chunk) in items[..visible].chunks(columns).enumerate() {
        let mut line = view().w_full().flex_row().gap(px(gap));
        for (col, pic) in chunk.iter().enumerate() {
            let index = row * columns + col;
            let action = pic.action.clone();
            let badge = if index + 1 == visible && count > visible {
                Some(format!("+{}", count - visible))
            } else {
                tall.then(|| "长图".to_owned())
            };
            let tile = view()
                .test_id(&format!("social-picture-{id}-{index}"))
                .when(mobile, |v| v.w_full().aspect_ratio(ratio))
                .when(!mobile, |v| {
                    v.flex_none()
                        .w(px(cell))
                        .h(px(cell / ratio))
                        .border_1()
                        .border_color(BORDER)
                })
                .overflow_hidden()
                .rounded(px(5. * scale))
                .bg(HOVER)
                .role(AccessibilityRole::Button)
                .label(format!("查看第 {} 张图片", index + 1))
                .on_press(move || send(action.clone()))
                .child(
                    image(ImageSrc::from(pic.url.clone()))
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(if columns == 1 && !quote && !tall {
                            ResizeMode::Contain
                        } else {
                            ResizeMode::Cover
                        }),
                )
                .child(badge.map(|label| {
                    view()
                        .absolute()
                        .right(px(4.))
                        .bottom(px(4.))
                        .px(px(4.))
                        .rounded(px(3.))
                        .bg(rgb(0).opacity(0.72))
                        .child(
                            text(label)
                                .text_size(px(11. * scale))
                                .text_color(rgb(0xffffff)),
                        )
                }));
            line = line.child(if mobile {
                view().flex_1().min_w_0().child(tile)
            } else {
                tile
            });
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
        let scale = layout.scale();
        let desktop = layout.mode != Mode::Standard;
        let cover_width = if desktop && self.kind == Kind::Video {
            (layout.width * 0.38).clamp(120. * scale, 256. * scale)
        } else {
            (layout.width * 0.34).clamp(80., 210.)
        };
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
            .when(horizontal, |v| v.w(px(cover_width)).flex_none())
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
            .gap(px(9. * scale))
            .rounded(px(6. * scale))
            .p(px(7. * scale))
            .when(desktop, |v| v.border_1().border_color(BORDER))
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
pub enum Mode {
    Standard,
    Feed,
    Grid,
    Quote,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Layout {
    pub mode: Mode,
    pub width: f32,
    pub font: f32,
    pub horizontal: bool,
    pub detail: bool,
    pub selectable: bool,
}
impl Layout {
    fn scale(self) -> f32 {
        if self.mode == Mode::Standard {
            1.
        } else {
            self.font / 15.
        }
    }

    fn beside(self, has_text: bool) -> bool {
        has_text
            && (self.mode == Mode::Quote
                || (self.mode == Mode::Grid && self.width >= 480. * self.scale()))
    }
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            mode: Mode::Standard,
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
    pub topic: Option<(String, A)>,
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
        self.content(id, layout, false, send)
    }

    fn content(
        &self,
        id: &str,
        mut layout: Layout,
        original: bool,
        send: impl Fn(A) + Copy + 'static,
    ) -> View {
        let font = layout.font;
        let scale = layout.scale();
        let desktop = layout.mode != Mode::Standard;
        let quote = layout.mode == Mode::Quote;
        let mut header = view().w_full().gap(px(9. * scale));
        let mut body = view()
            .w_full()
            .gap(px(8.))
            .when_some(self.open.clone(), |v, a| {
                v.on_press(move || send(a.clone()))
            });
        if desktop {
            let mut identity = view()
                .flex_row()
                .items_center()
                .gap(px(6. * scale))
                .w_full();
            if let Some((name, avatar, action)) = &self.author {
                let a = action.clone();
                identity = identity.child(
                    view()
                        .flex_row()
                        .items_center()
                        .min_w_0()
                        .flex_shrink(1.)
                        .gap(px(if original { 4. } else { 12. } * scale))
                        .test_id(&format!("social-author-{id}"))
                        .label(format!("查看{name}的空间"))
                        .on_press(move || send(a.clone()))
                        .child(UserCard::avatar(
                            avatar.clone(),
                            if original { 18. } else { 36. } * scale,
                        ))
                        .child(
                            text(name.clone())
                                .number_of_lines(1)
                                .flex_shrink(1.)
                                .text_color(INK)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(if original { 13. } else { 15. } * scale)),
                        ),
                );
            }
            if !self.byline.is_empty() {
                identity = identity.child(
                    text(format!("· {}", self.byline))
                        .number_of_lines(1)
                        .flex_shrink(1.)
                        .text_color(MUTED)
                        .text_size(px(11. * scale)),
                );
            }
            if original && let Some(action) = self.open.clone() {
                identity = identity.child(view().flex_1()).child(detail_link(
                    "原动态",
                    action,
                    scale,
                    send,
                ));
            }
            if original || self.author.is_some() || !self.byline.is_empty() {
                header = header.child(identity);
            }
            if layout.mode == Mode::Feed && !layout.detail && !original {
                let indent = 48. * scale;
                layout.width = (layout.width - indent).max(1.);
                body = body.pl(px(indent));
            }
        } else if let Some((name, avatar, a)) = &self.author {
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
        let has_text = !self.title.is_empty() || !self.runs.is_empty() || self.topic.is_some();
        let mut prose_area = view().min_w_0().gap(px(8. * scale));
        if let Some((name, action)) = &self.topic {
            let action = action.clone();
            prose_area = prose_area.child(
                view()
                    .self_start()
                    .max_w_full()
                    .rounded_full()
                    .bg(move || ACCENT.rgba().opacity(0.1))
                    .px(px(8. * scale))
                    .py(px(2. * scale))
                    .role(AccessibilityRole::Button)
                    .label(format!("话题 {name}"))
                    .on_press(move || send(action.clone()))
                    .child(
                        text(format!("# {name}"))
                            .number_of_lines(1)
                            .text_color(ACCENT)
                            .text_size(px(12. * scale)),
                    ),
            );
        }
        if !self.title.is_empty() {
            prose_area = prose_area.child(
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
            let lines = match layout.mode {
                Mode::Quote => 3,
                Mode::Grid => 5,
                _ => 6,
            };
            prose_area = if quote {
                prose_area.child(prose.number_of_lines(lines))
            } else if layout.detail {
                prose_area.child(prose)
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
                    > lines as usize;
                prose_area.child(rich_text::expandable(
                    prose,
                    format!("dynamic-{id}"),
                    lines,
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
            let mut preview = layout;
            if layout.mode == Mode::Grid && self.expand.as_ref().is_some_and(|e| e.0) {
                preview.mode = Mode::Feed;
            }
            let pictures = album(id, &self.pictures, preview, has_text, send);
            if preview.beside(has_text) {
                let row = view()
                    .flex_row()
                    .w_full()
                    .items_start()
                    .gap(px(14. * scale));
                let prose = prose_area.flex_1();
                body = body.child(if quote {
                    row.child(pictures).child(prose)
                } else {
                    row.child(prose).child(pictures)
                });
            } else {
                body = body.child(has_text.then_some(prose_area)).child(pictures);
            }
        } else if has_text {
            body = body.child(prose_area);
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
                    .when(desktop, |v| v.border_1())
                    .when(!desktop, |v| v.border_l(px(2.)))
                    .border_color(BORDER)
                    .bg(SURFACE)
                    .p(px(12. * scale))
                    .when_some(original.open.clone(), |v, a| {
                        v.role(AccessibilityRole::Button)
                            .label("查看原动态")
                            .on_press(move || send(a.clone()))
                    })
                    .child(original.content(
                        &format!("{id}-original"),
                        Layout {
                            mode: if layout.mode == Mode::Grid {
                                Mode::Quote
                            } else {
                                layout.mode
                            },
                            width: (layout.width - 24. * scale - 2.).max(1.),
                            ..layout
                        },
                        true,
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
                    scaled_tools(&self.actions, send, |_| "", scale, desktop).when(
                        desktop && !original,
                        |v| {
                            v.child(view().flex_1()).child(
                                self.open
                                    .clone()
                                    .map(|a| detail_link("详情", a, scale, send)),
                            )
                        },
                    ),
                    &self.menu,
                    open,
                    None,
                    scale,
                    send,
                ));
        }
        if desktop { header.child(body) } else { body }
    }
}

fn detail_link<A: Clone + 'static>(
    label: &'static str,
    action: A,
    scale: f32,
    send: impl Fn(A) + Copy + 'static,
) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(3. * scale))
        .px(px(5. * scale))
        .min_h(px(22. * scale))
        .rounded(px(4.))
        .hover(|s| s.bg(HOVER))
        .role(AccessibilityRole::Button)
        .label(label)
        .on_press(move || send(action.clone()))
        .child(text(label).text_size(px(12. * scale)).text_color(MUTED))
        .child(icon(CHEVRON_RIGHT, 12. * scale, || MUTED.rgba()))
}

pub fn composer<A: Clone + 'static>(
    editor: impl IntoElement,
    attachments: impl IntoElement,
    options: &[Tool<A>],
    publish: Tool<A>,
    send: impl Fn(A) + Copy + 'static,
) -> View {
    composer_layout(
        editor,
        attachments,
        publish_bar(computed(ControlStyle::default), options, publish, send),
    )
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
    style: Memo<ControlStyle>,
    options: &[Tool<A>],
    publish: Tool<A>,
    send: impl Fn(A) + Copy + 'static,
) -> View {
    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .child(
            scaled_tools(
                options,
                send,
                |_| "",
                style.get_untracked().scale.icon / 16.,
                false,
            )
            .flex_1()
            .min_w_0(),
        )
        .child(
            crate::controls::button(
                style,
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
