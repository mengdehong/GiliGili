use crate::{
    UserCard,
    controls::{divider, selection},
    dynamics::{COMMENT, REPOST},
    icons::*,
    rich_text::{self, Run},
    tokens::*,
};
use nsh_core::{element::ImageSrc, prelude::*};

#[derive(Default, Clone, PartialEq)]
pub struct Header {
    pub title: String,
    pub cover: Option<String>,
    pub author: Option<(String, Option<String>)>,
    pub meta: String,
}
impl Header {
    pub fn render(
        &self,
        tv: bool,
        scale: f32,
        open: impl Fn() + 'static,
        follow: Option<impl IntoElement>,
    ) -> View {
        let title = if tv { 31. } else { 22. } * scale;
        view()
            .w_full()
            .pt(px(10.))
            .gap(px(8.))
            .pb(px(14.))
            .border_b_1()
            .border_color(BORDER)
            .child(self.cover.clone().map(|url| {
                image(ImageSrc::from(url))
                    .w_full()
                    .aspect_ratio(2.5)
                    .max_h(px(270.))
                    .rounded(px(8.))
                    .object_fit(ResizeMode::Cover)
            }))
            .child((!self.title.trim().is_empty()).then(|| {
                text(self.title.clone())
                    .text_size(px(title))
                    .line_height(px(title * 1.36))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(INK)
            }))
            .child(self.author.clone().map(|(name, avatar)| {
                let size = if tv { 46. } else { 38. } * scale;
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .min_h(px(size + 6.))
                    .child(
                        UserCard::new(size, if tv { 20. } else { 14. } * scale, 12.)
                            .identity(
                                UserCard::avatar(avatar, size),
                                name.clone(),
                                None,
                                None,
                                None::<View>,
                            )
                            .flex_1()
                            .test_id("article-author")
                            .label(format!("作者  {name}"))
                            .on_press(open),
                    )
                    .child(follow)
            }))
            .child((!self.meta.is_empty()).then(|| {
                text(self.meta.clone())
                    .text_color(MUTED)
                    .text_size(px(if tv { 17. } else { 12. } * scale))
            }))
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Paragraph,
    Heading,
    Quote,
    Code,
}
#[derive(Clone, PartialEq)]
pub struct Span<A> {
    pub run: Run<A>,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
}
impl<A> Span<A> {
    pub fn new(run: Run<A>) -> Self {
        Self {
            run,
            bold: false,
            italic: false,
            strike: false,
        }
    }
}
pub fn paragraph<A: Clone + 'static>(
    kind: Kind,
    spans: Vec<Span<A>>,
    font: impl Fn() -> f32 + Copy + 'static,
    send: impl Fn(A) + Copy + 'static,
) -> View {
    let code = kind == Kind::Code;
    let heading = kind == Kind::Heading;
    let quote = kind == Kind::Quote;
    let size = move || {
        font()
            * if heading {
                1.25
            } else if code {
                0.92
            } else {
                1.
            }
    };
    let body = text("")
        .text_size(move || px(size()))
        .line_height(move || px(size() * 1.65))
        .text_color(if quote { MUTED } else { INK })
        .selectable(true)
        .when(heading, |t| t.font_weight(FontWeight::BOLD))
        .when(code, |t| t.font_family("monospace"))
        .children(spans.into_iter().map(move |span| {
            if let Run::Emote { source, label, .. } = span.run {
                return dynamic(move || {
                    rich_text::emote(source.clone(), label.clone(), size() * 1.35)
                })
                .into_element();
            }
            let action = span.run.action().cloned().filter(|_| !code);
            text(span.run.label().to_owned())
                .when(!code && span.bold, |t| t.font_weight(FontWeight::BOLD))
                .when(!code && span.italic, |t| t.italic())
                .when(!code && span.strike, |t| t.line_through())
                .when_some(action, |t, a| {
                    t.underline()
                        .text_color(ACCENT)
                        .on_press(move || send(a.clone()))
                })
                .into_element()
        }));
    view()
        .w_full()
        .when(heading, |v| v.pt(px(8.)))
        .when(code, |v| v.bg(CHROME).p(px(12.)).rounded(px(6.)))
        .when(quote, |v| {
            v.bg(SURFACE)
                .border_l(px(2.))
                .border_color(BORDER)
                .p(px(12.))
        })
        .child(body)
}
pub fn rule() -> View {
    divider()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Like,
    Coin,
    Favorite,
    Repost,
    Share,
    Comments,
}
impl Action {
    pub fn tool<A>(
        self,
        count: Option<String>,
        active: bool,
        command: A,
    ) -> crate::dynamics::Tool<A> {
        let (glyph, name) = match self {
            Self::Like => (THUMB, if active { "已点赞" } else { "点赞" }),
            Self::Coin => (COINS, "投币"),
            Self::Favorite => (STAR, if active { "已收藏" } else { "收藏" }),
            Self::Repost => (REPOST, "转发"),
            Self::Share => (SHARE, "复制链接"),
            Self::Comments => (COMMENT, "评论"),
        };
        let label = count.map_or_else(|| name.to_owned(), |n| format!("{name} {n}"));
        crate::dynamics::Tool::new(label, command).icon(glyph, active)
    }
}
pub fn actions<A: Clone + 'static>(
    items: &[crate::dynamics::Tool<A>],
    send: impl Fn(A) + Copy + 'static,
) -> View {
    crate::dynamics::tool_row(items, send, |glyph| match glyph {
        Some(g) if g == THUMB => "article-like",
        Some(g) if g == STAR => "article-favorite",
        Some(g) if g == COMMENT => "article-comments",
        Some(g) if g == COINS => "article-coin",
        Some(g) if g == REPOST => "article-repost",
        Some(g) if g == SHARE => "article-share",
        _ => "",
    })
    .test_id("article-interactions")
    .border_t_1()
    .border_color(BORDER)
    .pt(px(8.))
}
pub fn discussion<E: IntoElement>(
    tv: bool,
    body_fraction: f32,
    wide: impl Fn() -> bool + Copy + 'static,
    shown: Signal<bool>,
    body: impl Fn() -> E + 'static,
    comments: impl Fn() -> View + 'static,
) -> View {
    view()
        .flex_1()
        .min_h_0()
        .flex_row()
        .child(when(
            move || tv || !shown.get() || wide(),
            move || {
                view()
                    .w(move || {
                        relative(if shown.get() && wide() {
                            body_fraction
                        } else {
                            1.
                        })
                    })
                    .h_full()
                    .flex_none()
                    .items_center()
                    .accessibility_elements_hidden(move || shown.get() && !wide())
                    .child(body())
            },
        ))
        .child(when(shown, move || {
            if tv {
                return comments();
            }
            view()
                .flex_1()
                .min_w_0()
                .h_full()
                .bg(BG)
                .border_l(move || px(if wide() { 1. } else { 0. }))
                .border_color(BORDER)
                .child(comments())
        }))
}
pub fn media(
    idx: usize,
    label: String,
    cover: Option<String>,
    tv: bool,
    selected: impl Fn() -> bool + Copy + 'static,
    open: impl Fn() + 'static,
) -> View {
    view()
        .test_id(&format!("post-media-{idx}"))
        .border_2()
        .border_color(move || {
            if selected() {
                ACCENT.rgba()
            } else {
                transparent()
            }
        })
        .accessibility_state(move || selection(selected()))
        .w_full()
        .flex_row()
        .p(px(9.))
        .items_center()
        .rounded(px(8.))
        .bg(RAISED)
        .gap(px(10.))
        .role(AccessibilityRole::Button)
        .label(format!("打开{label}"))
        .on_press(open)
        .child(cover.map(|source| {
            image(ImageSrc::from(source))
                .w(move || px((window().width.0 * 0.32).min(if tv { 240. } else { 195. })))
                .aspect_ratio(16_f32 / 9.)
                .object_fit(ResizeMode::Cover)
                .rounded(px(5.))
        }))
        .child(
            text(label.clone())
                .flex_1()
                .min_w_0()
                .text_color(INK)
                .text_size(px(if tv { 20. } else { 16. }))
                .number_of_lines(3),
        )
        .child(icon(CHEVRON_RIGHT, if tv { 22. } else { 18. }, || {
            MUTED.rgba()
        }))
}
pub fn picture(
    i: usize,
    url: String,
    dimensions: Option<(u32, u32)>,
    selected: impl Fn() -> bool + Copy + 'static,
    open: impl Fn() + 'static,
) -> View {
    let pixels = signal(dimensions);
    let ratio = move || {
        pixels
            .get()
            .map_or(1.78, |(w, h)| w.max(1) as f32 / h.max(1) as f32)
    };
    let failed = signal(false);
    let retry = signal_with((), SignalEquals::Never);

    view()
        .w_full()
        .self_center()
        .max_w(move || {
            px((400. * ratio()).min(
                pixels
                    .get()
                    .map_or(400., |(w, _)| w as f32 / pixel_ratio().max(0.5)),
            ))
        })
        .child(
            view()
                .w_full()
                .aspect_ratio(ratio)
                .rounded(px(8.))
                .overflow_hidden()
                .test_id(&format!("article-image-{i}"))
                .accessibility_state(move || selection(selected()))
                .bg(CHROME)
                .items_center()
                .justify_center()
                .role(AccessibilityRole::Button)
                .label(move || {
                    if failed.get() {
                        "重新加载图片".into()
                    } else {
                        format!("查看第 {} 张图片", i + 1)
                    }
                })
                .on_press(move || {
                    if failed.get_untracked() {
                        failed.set(false);
                        retry.set(());
                    } else {
                        open();
                    }
                })
                .child(dynamic(move || {
                    retry.get();
                    image(ImageSrc::from(url.clone()))
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ResizeMode::Contain)
                        .on_load(move |size: &Size<DevicePixels>| {
                            pixels.set(Some((
                                size.width.0.max(1) as u32,
                                size.height.0.max(1) as u32,
                            )))
                        })
                        .on_error(move |_: &str| failed.set(true))
                }))
                .child(when(
                    move || selected() && !failed.get(),
                    move || {
                        view()
                            .absolute()
                            .inset_0()
                            .rounded(px(6.))
                            .border_2()
                            .border_color(ACCENT)
                            .pointer_events(PointerEvents::None)
                    },
                ))
                .child(when(failed, || {
                    text("图片加载失败，轻点重试")
                        .text_size(px(16.))
                        .text_color(ACCENT)
                })),
        )
}
