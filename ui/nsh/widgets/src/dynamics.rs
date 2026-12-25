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

pub(crate) const COMMENT: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" xmlns="http://www.w3.org/2000/svg"><path d="M4 16a9 9 0 1 1 4 4l-5 1z"/></svg>"#;

pub(crate) fn tools<A: Clone + 'static>(
    items: &[Tool<A>],
    send: impl Fn(A) + Copy + 'static,
) -> View {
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
                Some(g) if g == CHAT || g == COMMENT => "评论",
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
                .child(tool.glyph.map(|g| icon(g, 16., move || color.rgba())))
                .child(
                    text(tool.label)
                        .text_size(px(13.))
                        .text_color(color)
                        .number_of_lines(1),
                )
        }))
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

fn photos<A: Clone + 'static>(
    id: &str,
    items: &[Photo<A>],
    send: impl Fn(A) + Copy + 'static,
) -> View {
    let gap = 7.;
    let count = items.len();
    let visible = count.min(9);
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
    let ratio = if count > 1 { 1. } else { aspect };
    let limit = if count == 1 {
        (420. * ratio).clamp(80., 480.)
    } else {
        520.
    };
    let mut grid = view().gap(px(gap)).flex_none().w_full().max_w(px(limit));
    for (row, chunk) in items[..visible].chunks(columns).enumerate() {
        let mut line = view().w_full().flex_row().gap(px(gap));
        for (col, pic) in chunk.iter().enumerate() {
            let index = row * columns + col;
            let action = pic.action.clone();
            let badge =
                (index + 1 == visible && count > visible).then(|| format!("+{}", count - visible));
            let tile = view()
                .test_id(&format!("social-picture-{id}-{index}"))
                .w_full()
                .aspect_ratio(ratio)
                .overflow_hidden()
                .rounded(px(5.))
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
                .child(badge.map(|label| {
                    view()
                        .absolute()
                        .right(px(4.))
                        .bottom(px(4.))
                        .px(px(4.))
                        .rounded(px(3.))
                        .bg(rgb(0).opacity(0.72))
                        .child(text(label).text_size(px(11.)).text_color(rgb(0xffffff)))
                }));
            line = line.child(view().flex_1().min_w_0().child(tile));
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
    fn render(&self, id: &str, layout: Layout, send: impl Fn(A) + Copy + 'static) -> View {
        let horizontal = layout.horizontal || !matches!(self.kind, Kind::Video | Kind::Live);
        let cover_width = (layout.width * 0.34).clamp(80., 210.);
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
            .gap(px(9.))
            .rounded(px(6.))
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
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            width: 360.,
            font: 15.,
            horizontal: false,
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
    pub open: Option<A>,
    pub actions: Vec<Tool<A>>,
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
        let has_text = !self.title.is_empty() || !self.runs.is_empty();
        let mut prose_area = view().min_w_0().gap(px(8.));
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
            let prose = rich_text::paragraph(self.runs.clone(), font, false, send)
                .test_id(&format!("social-body-{id}"));
            let lines = 6;
            let expanded = signal(false);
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
            prose_area = prose_area.child(rich_text::expandable(
                prose,
                format!("dynamic-{id}"),
                lines,
                font * 1.5,
                expanded,
                long,
                move || expanded.update(|v| *v = !*v),
            ));
        }
        body = body.child(has_text.then_some(prose_area));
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
                            width: (layout.width - 26.).max(1.),
                            ..layout
                        },
                        send,
                    )),
            );
        }
        if !self.actions.is_empty() {
            body = body.child(tools(&self.actions, send));
        }
        body
    }
}
