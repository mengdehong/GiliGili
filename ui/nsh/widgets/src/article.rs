use crate::{
    UserCard, VideoCard,
    controls::selection,
    icons::*,
    rich_text::{self, Run},
    tokens::*,
};
use nsh_core::{element::ImageSrc, prelude::*};

#[derive(Default, Clone, PartialEq)]
pub struct Header {
    pub title: String,
    pub author: Option<(String, Option<String>)>,
    pub meta: String,
    pub badges: Vec<(String, bool)>,
    pub dynamic: bool,
}
impl Header {
    pub fn render(
        &self,
        tv: bool,
        open: impl Fn() + 'static,
        follow: Option<impl IntoElement>,
    ) -> View {
        let title_size = if self.dynamic {
            if tv { 26. } else { 16.5 }
        } else if tv {
            31.
        } else {
            22.
        };
        let make_title = || {
            (!self.title.trim().is_empty()).then(|| {
                text(self.title.clone())
                    .text_size(px(title_size))
                    .line_height(px(title_size * if self.dynamic { 1.4 } else { 1.36 }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(INK)
            })
        };
        let has_author = self.author.is_some();
        let meta = self.meta.clone();
        let badges = self.badges.clone();
        let author_view = self.author.clone().map(move |(name, avatar)| {
            let size = if tv { 44. } else { 36. };
            let name_size = if tv { 20. } else { 15. };
            let meta_size = if tv { 16. } else { 12. };
            let badge_row = (!badges.is_empty()).then(|| {
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(5.))
                    .children(badges.into_iter().map(|(label, accent)| {
                        view()
                            .flex_none()
                            .px(px(6.))
                            .py(px(1.))
                            .rounded(px(radius::XS))
                            .when(accent, |v| v.bg(SELECTION))
                            .child(
                                text(label)
                                    .text_size(px(if tv { 13. } else { 11. }))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if accent { ACCENT } else { MUTED })
                                    .number_of_lines(1),
                            )
                    }))
            });
            let mut card = UserCard::new(size, name_size, meta_size);
            card.line_gap = 2.;
            card.gap = if tv { 12. } else { 10. };
            view()
                .flex_row()
                .items_center()
                .gap(px(10.))
                .min_h(px(size + 4.))
                .child(
                    card.identity(
                        UserCard::avatar(avatar, size),
                        name.clone(),
                        (!meta.is_empty()).then(|| text(meta.clone())),
                        None,
                        badge_row,
                    )
                    .flex_1()
                    .test_id("article-author")
                    .label(format!("作者  {name}"))
                    .on_press(open),
                )
                .child(follow)
        });
        let fallback_meta = (!has_author && !self.meta.is_empty()).then(|| {
            text(self.meta.clone())
                .text_color(MUTED)
                .text_size(px(if tv { 17. } else { 12. }))
        });
        view()
            .w_full()
            .pt(px(if self.dynamic { 6. } else { 10. }))
            .gap(px(8.))
            .when(!self.dynamic, |v| {
                v.pb(px(12.)).border_b_1().border_color(hairline)
            })
            .when(self.dynamic, |v| v.pb(px(2.)))
            .child((!self.dynamic).then(make_title).flatten())
            .child(author_view)
            .child(fallback_meta)
            .child(self.dynamic.then(make_title).flatten())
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
    paragraph_view(kind, spans, font, None, send)
}

fn paragraph_view<A: Clone + 'static>(
    kind: Kind,
    spans: Vec<Span<A>>,
    font: impl Fn() -> f32 + Copy + 'static,
    fold: Option<(Signal<bool>, Signal<bool>)>,
    send: impl Fn(A) + Copy + 'static,
) -> View {
    let code = kind == Kind::Code;
    let heading = kind == Kind::Heading;
    let quote = kind == Kind::Quote;
    let size = move || {
        font()
            * if heading {
                1.18
            } else if code {
                0.92
            } else {
                1.
            }
    };
    let large = spans
        .iter()
        .any(|span| matches!(span.run, Run::Emote { large: true, .. }));
    let line_height = move || rich_text::paragraph_line_height(size(), large);
    let body = text("")
        .text_size(move || px(size()))
        .line_height(move || px(line_height()))
        .text_color(if quote { MUTED } else { INK })
        .selectable(move || fold.is_none_or(|(expanded, more)| expanded.get() || !more.get()))
        .when(heading, |t| t.font_weight(FontWeight::SEMIBOLD))
        .when(code, |t| t.font_family("monospace"))
        .when_some(fold, |t, (expanded, more)| {
            rich_text::limit_lines(t, 5, line_height, expanded, more)
        })
        .children(spans.into_iter().map(move |span| {
            if let Run::Emote {
                source,
                label,
                large,
            } = span.run
            {
                return dynamic(move || {
                    rich_text::emote(
                        source.clone(),
                        label.clone(),
                        rich_text::emote_side(size(), large),
                    )
                })
                .into_element();
            }
            let action = span.run.action().cloned().filter(|_| !code);
            let label = if action.is_some() {
                rich_text::join_mention_prefix(span.run.label())
            } else {
                span.run.label().to_owned()
            };
            text(label)
                .when(!code && span.bold, |t| t.font_weight(FontWeight::BOLD))
                .when(!code && span.italic, |t| t.italic())
                .when(!code && span.strike, |t| t.line_through())
                .when_some(action, |t, a| {
                    t.text_color(ACCENT).on_press(move || send(a.clone()))
                })
                .into_element()
        }));
    view()
        .w_full()
        .when(heading, |v| v.pt(px(4.)))
        .when(code, |v| v.bg(CHROME).p(px(12.)).rounded(px(6.)))
        .when(quote, |v| {
            v.bg(move || SURFACE.rgba().opacity(0.45))
                .border_l(px(2.))
                .border_color(hairline_strong)
                .rounded(px(radius::XS))
                .px(px(10.))
                .py(px(8.))
        })
        .child(body)
}

pub fn topic(
    name: &str,
    phone: bool,
    repost_id: Option<&str>,
    open: impl Fn() + 'static,
) -> Option<View> {
    let name = name.trim().trim_matches('#').trim();
    if name.is_empty() {
        return None;
    }
    let label = format!("#{name}#");
    let id = match repost_id {
        Some(id) => format!("article-repost-topic-{id}"),
        None if phone => "article-topic-link".into(),
        None => "article-topic-chip".into(),
    };
    let target = view().test_id(&id).on_press(open);
    let content = if phone {
        target
            .role(AccessibilityRole::Link)
            .label(label.clone())
            .flex_shrink(1.)
            .min_w_0()
            .hit_slop(EdgeInsets::all(px(6.)))
            .active(|v| v.opacity(0.65))
            .child(text(label).text_size(px(14.)).text_color(ACCENT))
    } else if repost_id.is_some() {
        target
            .flex_none()
            .flex_row()
            .items_center()
            .gap(px(3.))
            .px(px(7.))
            .py(px(2.))
            .rounded(px(radius::PILL))
            .bg(SELECTION)
            .role(AccessibilityRole::Button)
            .label(format!("话题 {name}"))
            .child(icon(SOCIAL, 11., || ACCENT.rgba()))
            .child(
                text(name.to_owned())
                    .text_size(px(11.5))
                    .text_color(ACCENT)
                    .number_of_lines(1),
            )
    } else {
        target
            .flex_row()
            .items_center()
            .px(px(8.))
            .py(px(3.))
            .rounded_full()
            .bg(SELECTION)
            .role(AccessibilityRole::Button)
            .label(label.clone())
            .child(text(label).text_size(px(12.)).text_color(ACCENT))
    };
    Some(view().flex_row().child(content))
}

#[derive(Default, Clone, PartialEq)]
pub struct RepostHeader {
    pub author: Option<(String, Option<String>)>,
    pub published: Option<String>,
    pub title: String,
}

#[allow(clippy::too_many_arguments)]
pub fn repost_card(
    id: &str,
    header: RepostHeader,
    tv: bool,
    font: impl Fn() -> f32 + Copy + 'static,
    open_post: impl Fn() + 'static,
    open_author: Option<impl Fn() + 'static>,
    topic: Option<View>,
    children: impl IntoIterator<Item = View>,
) -> View {
    let avatar_size = if tv { 22. } else { 18. };
    let name_size = if tv { 17. } else { 13. };
    let meta_size = if tv { 15. } else { 12. };
    let published = header.published;
    let author_part = if let Some((name, avatar)) = header.author {
        let label = format!("查看{name}的空间");
        view()
            .flex_1()
            .min_w_0()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .child(UserCard::avatar(avatar, avatar_size))
            .child(
                view()
                    .test_id(&format!("article-repost-author-{id}"))
                    .min_w_0()
                    .flex_shrink(1.)
                    .when_some(open_author, |v, press| {
                        v.role(AccessibilityRole::Button)
                            .label(label)
                            .on_press(press)
                    })
                    .child(
                        text(name)
                            .text_size(px(name_size))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(INK)
                            .number_of_lines(1),
                    ),
            )
            .child(published.map(|when| {
                text(format!("· {when}"))
                    .text_size(px(meta_size))
                    .text_color(MUTED)
                    .number_of_lines(1)
                    .flex_shrink(1.)
                    .min_w_0()
            }))
    } else {
        view().flex_1().min_w_0().child(
            text(published.unwrap_or_else(|| "原动态".into()))
                .text_size(px(meta_size))
                .text_color(MUTED)
                .number_of_lines(1),
        )
    };
    let header_row = view()
        .w_full()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(author_part)
        .child(
            view()
                .flex_none()
                .flex_row()
                .items_center()
                .gap(px(2.))
                .child(
                    text("原动态")
                        .text_size(px(meta_size))
                        .text_color(MUTED)
                        .number_of_lines(1),
                )
                .child(icon(CHEVRON_RIGHT, meta_size, || MUTED.rgba())),
        );
    let title_view = (!header.title.trim().is_empty()).then(|| {
        text(header.title)
            .text_size(move || px(font() * 1.03))
            .line_height(move || px(font() * 1.44))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(INK)
    });
    view()
        .test_id(&format!("article-repost-{id}"))
        .w_full()
        .rounded(px(radius::SM))
        .border_1()
        .border_color(hairline_strong)
        .bg(move || SURFACE.rgba().opacity(0.42))
        .hover(|v| v.border_color(move || MUTED.rgba().opacity(0.45)))
        .p(px(12.))
        .gap(px(8.))
        .role(AccessibilityRole::Button)
        .label("查看原动态")
        .on_press(open_post)
        .child(header_row)
        .child(topic)
        .child(title_view)
        .children(children)
}

pub fn repost_body<A: Clone + 'static>(
    id: String,
    paragraphs: Vec<Vec<Span<A>>>,
    font: impl Fn() -> f32 + Copy + 'static,
    send: impl Fn(A) + Copy + 'static,
) -> View {
    let expanded = signal(false);
    let more = signal(false);
    let mut paragraphs = paragraphs.into_iter();
    let first = paragraphs.next().unwrap_or_default();
    let multiple = paragraphs.len() > 0;
    view()
        .w_full()
        .gap(px(6.))
        .child(paragraph_view(
            Kind::Paragraph,
            first,
            font,
            Some((expanded, more)),
            send,
        ))
        .child(when(expanded, move || {
            paragraphs
                .clone()
                .map(|spans| paragraph(Kind::Paragraph, spans, font, send))
                .collect::<Vec<_>>()
        }))
        .child(when(
            move || multiple || expanded.get() || more.get(),
            move || expand_toggle(&id, expanded, move || expanded.update(|v| *v = !*v)),
        ))
}

fn expand_toggle(id: &str, expanded: Signal<bool>, toggle: impl Fn() + 'static) -> View {
    view().flex_row().child(
        view()
            .test_id(&format!("article-expand-{id}"))
            .role(AccessibilityRole::Button)
            .label(move || {
                if expanded.get() {
                    "收起全文"
                } else {
                    "展开全文"
                }
            })
            .accessibility_state(move || AccessibilityState {
                expanded: Some(expanded.get()),
                ..Default::default()
            })
            .hit_slop(EdgeInsets {
                top: px(6.),
                bottom: px(8.),
                left: px(4.),
                right: px(12.),
            })
            .on_press(toggle)
            .child(
                text(move || {
                    if expanded.get() {
                        "收起全文"
                    } else {
                        "展开全文"
                    }
                })
                .text_size(px(13.))
                .line_height(px(18.))
                .text_color(move || {
                    if expanded.get() {
                        MUTED.rgba()
                    } else {
                        ACCENT.rgba()
                    }
                }),
            ),
    )
}

#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Like,
    Favorite,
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
            Self::Favorite => (STAR, if active { "已收藏" } else { "收藏" }),
            Self::Share => (SHARE, "复制链接"),
            Self::Comments => (COMMENT, "评论"),
        };
        let label = count.unwrap_or_else(|| name.to_owned());
        crate::dynamics::Tool::new(label, command).icon(glyph, active)
    }
}
pub fn actions<A: Clone + 'static>(
    items: &[crate::dynamics::Tool<A>],
    send: impl Fn(A) + Copy + 'static,
    more: Option<impl Fn() + 'static>,
) -> View {
    let row = crate::dynamics::tool_row(items, send, |glyph| match glyph {
        Some(g) if g == THUMB => "article-like",
        Some(g) if g == REPOST => "article-repost",
        Some(g) if g == STAR => "article-favorite",
        Some(g) if g == COMMENT => "article-comments",
        Some(g) if g == SHARE => "article-share",
        _ => "",
    });
    view()
        .test_id("article-interactions")
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .border_t_1()
        .border_color(hairline)
        .pt(px(8.))
        .child(row)
        .child(view().flex_1().min_w_0())
        .child(more.map(|open| {
            view()
                .test_id("article-interactions-more")
                .flex_none()
                .size(px(32.))
                .rounded(px(radius::SM))
                .items_center()
                .justify_center()
                .hover(|v| v.bg(HOVER))
                .active(|v| v.bg(PRESSED))
                .role(AccessibilityRole::Button)
                .label("更多操作")
                .tooltip(crate::controls::icon_hint("更多操作"))
                .on_press(open)
                .child(icon(MORE_HORIZ, 16., || MUTED.rgba()))
        }))
}
pub fn discussion<E: IntoElement>(
    tv: bool,
    body_fraction: f32,
    comments_width: impl Fn() -> f32 + Copy + 'static,
    wide: impl Fn() -> bool + Copy + 'static,
    shown: Signal<bool>,
    body: impl Fn() -> E + 'static,
    comments: impl Fn() -> View + 'static,
    divider: impl Fn() -> Option<View> + 'static,
) -> View {
    let comments = std::rc::Rc::new(comments);
    let divider = std::rc::Rc::new(divider);
    view()
        .flex_1()
        .min_h_0()
        .flex_row()
        .child(when(
            move || tv || !shown.get() || wide(),
            move || {
                view()
                    .test_id("article-reading-pane")
                    .when(tv, |v| {
                        v.w(move || {
                            relative(if shown.get() && wide() {
                                body_fraction
                            } else {
                                1.
                            })
                        })
                        .flex_none()
                    })
                    .when(!tv, |v| v.flex_1().min_w_0())
                    .h_full()
                    .items_center()
                    .accessibility_elements_hidden(move || shown.get() && !wide())
                    .child(body())
            },
        ))
        .child(when(shown, move || {
            if tv {
                return comments().into_element();
            }
            let comments = comments.clone();
            let divider = divider.clone();
            dynamic(move || {
                let is_wide = wide();
                let comments = comments.clone();
                let divider = divider.clone();
                untracked(move || {
                    view()
                        .test_id("article-comments-pane")
                        .relative()
                        .when(is_wide, |v| v.w(move || px(comments_width())).flex_none())
                        .when(!is_wide, |v| v.flex_1().min_w_0())
                        .h_full()
                        .bg(BG)
                        .border_l(px(if is_wide { 1. } else { 0. }))
                        .border_color(hairline)
                        .child(comments())
                        .child(is_wide.then(move || divider()).flatten())
                })
            })
            .into_element()
        }))
}
#[allow(clippy::too_many_arguments)]
pub fn media(
    idx: usize,
    label: String,
    cover: Option<String>,
    badge: Option<String>,
    meta: Option<String>,
    tv: bool,
    selected: impl Fn() -> bool + Copy + 'static,
    open: impl Fn() + 'static,
) -> View {
    view()
        .test_id(&format!("post-media-{idx}"))
        .border_1()
        .border_color(move || {
            if selected() {
                ACCENT.rgba()
            } else {
                hairline_strong()
            }
        })
        .accessibility_state(move || selection(selected()))
        .w_full()
        .flex_row()
        .p(px(if tv { 9. } else { 8. }))
        .items_center()
        .rounded(px(radius::SM))
        .bg(move || {
            if tv {
                RAISED.rgba()
            } else {
                SURFACE.rgba().opacity(0.48)
            }
        })
        .gap(px(12.))
        .role(AccessibilityRole::Button)
        .label(format!("打开{label}"))
        .on_press(open)
        .child(cover.map(|source| {
            VideoCard::cover(
                image(ImageSrc::from(source))
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ResizeMode::Cover),
                5.,
            )
            .w(move || {
                px(if tv {
                    (window().width.0 * 0.32).min(240.)
                } else {
                    120.
                })
            })
            .flex_none()
            .child(badge.map(|s| VideoCard::duration(s, || 1., rgb(0).opacity(0.7), rgb(0xffffff))))
        }))
        .child(
            view()
                .flex_1()
                .min_w_0()
                .gap(px(4.))
                .child(
                    text(label.clone())
                        .text_color(INK)
                        .text_size(px(if tv { 20. } else { 14. }))
                        .line_height(px(if tv { 26. } else { 20. }))
                        .font_weight(if tv {
                            FontWeight::NORMAL
                        } else {
                            FontWeight::SEMIBOLD
                        })
                        .number_of_lines(2),
                )
                .child(meta.map(|details| {
                    text(details)
                        .text_color(MUTED)
                        .text_size(px(if tv { 15. } else { 12. }))
                        .number_of_lines(1)
                })),
        )
        .child(icon(CHEVRON_RIGHT, if tv { 22. } else { 15. }, || {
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
    let raw_ratio = move || {
        pixels
            .get()
            .map_or(1.78, |(w, h)| w.max(1) as f32 / h.max(1) as f32)
    };
    let tall = move || raw_ratio() < 0.5;
    let ratio = move || if tall() { 0.75 } else { raw_ratio() };
    let failed = signal(false);
    let retry = signal_with((), SignalEquals::Never);

    view()
        .w_full()
        .self_center()
        .max_w(move || {
            let r = ratio();
            let max_h = if r > 1. {
                (window().height.0 * 0.44).clamp(240., 360.)
            } else {
                400.
            };
            px((max_h * r).min(
                pixels
                    .get()
                    .map_or(400., |(w, _)| w as f32 / pixel_ratio().max(0.5)),
            ))
        })
        .child(
            view()
                .w_full()
                .aspect_ratio(ratio)
                .rounded(px(radius::SM))
                .border_1()
                .border_color(hairline_strong)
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
                        .object_fit(if tall() {
                            ResizeMode::Cover
                        } else {
                            ResizeMode::Contain
                        })
                        .on_load(move |size: &Size<DevicePixels>| {
                            pixels.set(Some((
                                size.width.0.max(1) as u32,
                                size.height.0.max(1) as u32,
                            )))
                        })
                        .on_error(move |_: &str| failed.set(true))
                }))
                .child(when(
                    move || tall() && !failed.get(),
                    || {
                        view()
                            .absolute()
                            .right(px(6.))
                            .bottom(px(6.))
                            .px(px(6.))
                            .py(px(2.))
                            .rounded(px(3.))
                            .bg(rgb(0).opacity(0.72))
                            .child(text("长图").text_size(px(11.)).text_color(rgb(0xffffff)))
                    },
                ))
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
