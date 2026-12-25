use super::*;
use crate::kit::{
    controls::divider,
    focus::{focus_ring_only, shows_focus},
};
use mobile_client::{
    article::Image as Picture,
    social::{PostMedia, PostPreview},
};

mod large_screen;

#[cfg(test)]
mod tests;

enum Action {
    Read,
    Open(Target),
    Pictures(Vec<Picture>, usize),
}

impl Browser {
    pub(super) fn social_card(self, at: Position) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(Focus::Card(at.index()));
        let card = view().w_full().flex_col().child(dynamic(move || {
            self.revision.get();
            let index = at.index();
            let geometry = self.geometry.get();
            let card = self.rows.with(|rows| rows.items.get(index).cloned())?;
            let activate = move |action| {
                self.shell.note_touch_input();
                self.focus.set(Focus::Card(index));
                match action {
                    Action::Read => self.show(index),
                    Action::Open(target) => self.open(target),
                    Action::Pictures(pictures, start) => self.gallery.show(pictures, start),
                }
            };
            Some(untracked(|| {
                let base = view()
                    .w_full()
                    .flex_col()
                    .px(px(tokens::space::LG))
                    .py(px(15.))
                    .gap(px(tokens::space::SM))
                    .test_id(&format!("social-card-{index}"))
                    .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
                    .role(AccessibilityRole::Button)
                    .label(card.title.clone())
                    .on_press(move || activate(Action::Read));
                if let Some(post) = &card.post {
                    match ctx.get_untracked().is_tv() {
                        false => base
                            .on_long_press(move || {
                                self.shell.note_touch_input();
                                self.focus.set(Focus::Card(index));
                                self.sheet.set(Some(Sheet::Post(index)));
                            })
                            .child(post_view(ctx, &index.to_string(), post, false, activate)),
                        true => {
                            let grid = geometry.columns > 1;
                            base.when(grid, |v| {
                                v.border_1()
                                    .border_color(tokens::BORDER)
                                    .bg(tokens::SURFACE)
                                    .rounded(px(tokens::radius::SM))
                            })
                            .child(large_screen::post(
                                &index.to_string(),
                                post,
                                ctx,
                                geometry.width,
                                grid,
                                activate,
                            ))
                        }
                    }
                } else {
                    base.when(matches!(card.target, Target::Online(_)), |v| {
                        v.on_long_press(move || {
                            self.shell.note_touch_input();
                            self.options(index);
                        })
                    })
                    .child(label(card.owner.clone(), 13., tokens::MUTED))
                    .child(body(&card.title, 6))
                }
            }))
        }));
        view()
            .w_full()
            .flex_col()
            .child(focus_ring_only(card, ctx, focused, tokens::radius::SM))
            .child(when(move || self.geometry.get().columns == 1, divider))
    }
}

fn body(value: &str, lines: u32) -> Text {
    text(value.to_owned())
        .text_size(px(15.))
        .line_height(px(22.))
        .text_color(tokens::INK)
        .number_of_lines(lines)
}

fn post_view(
    ctx: Memo<UiContext>,
    id: &str,
    post: &PostPreview,
    embedded: bool,
    activate: impl Fn(Action) + Copy + 'static,
) -> View {
    let mut column = view().w_full().flex_col().gap(px(tokens::space::SM));
    let byline = [
        Some(post.published.as_str()),
        post.action.as_deref(),
        post.commercial.then_some("推广"),
    ]
    .into_iter()
    .flatten()
    .filter(|s| !s.trim().is_empty())
    .collect::<Vec<_>>()
    .join("  ·  ");
    if let Some(person) = &post.author {
        let uid = person.id;
        let name = if person.name.trim().is_empty() {
            format!("UID {uid}")
        } else {
            person.name.clone()
        };
        column = column.child(
            view()
                .test_id(&format!("social-author-{id}"))
                .flex_row()
                .items_center()
                .gap(px(10.))
                .min_h(px(if embedded { 32. } else { 44. }))
                .role(AccessibilityRole::Button)
                .label(format!("查看{name}的空间"))
                .on_press(move || activate(Action::Open(Target::Creator(uid.into()))))
                .active(|s| s.opacity(0.7))
                .child(rich::avatar(
                    person.avatar.as_deref(),
                    if embedded { 28. } else { 40. },
                ))
                .child(
                    view()
                        .flex_1()
                        .min_w_0()
                        .flex_col()
                        .gap(px(2.))
                        .child(label(name, 14., tokens::INK).font_weight(FontWeight::MEDIUM))
                        .children((!byline.is_empty()).then(|| label(byline, 12., tokens::MUTED))),
                ),
        );
    } else if !byline.is_empty() {
        column = column.child(label(byline, 12., tokens::MUTED));
    }
    if let Some(reason) = &post.folded {
        return column.child(body(reason, 3));
    }
    let title = post.title.trim();
    let text = post.text.trim();
    let media = post.media.as_ref().filter(|m| {
        m.target.is_some() || m.cover.is_some() || !matches!(m.label.trim(), "" | "查看内容")
    });
    let article = post.pictures.is_empty() && media.is_some_and(|m| {
        matches!(&m.target, Some(Target::Reading(s)) if matches!(s.kind, mobile_client::article::Kind::Article(_)))
    });
    let caption = match media.map(|m| m.label.trim()) {
        Some("" | "查看内容") if article => title,
        Some(label) => label,
        None => "",
    };
    let summary = article && !text.is_empty() && text != caption && text != title;
    if !title.is_empty() && title != caption && title != text {
        column = column.child(body(title, 2).font_weight(FontWeight::SEMIBOLD));
    }
    if !summary && !text.is_empty() && text != caption {
        let expanded = signal(false);
        let prose = if post.spans.is_empty() {
            body(text, 6)
        } else {
            body("", 6).children(post.spans.iter().map(|span| {
                if let Some(url) = &span.emoji {
                    return image(ImageSrc::from(url.clone()))
                        .size(px(20.))
                        .object_fit(ResizeMode::Contain)
                        .label(span.text.clone())
                        .into_element();
                }
                nsh_core::prelude::text(span.text.clone())
                    .when(span.link.is_some(), |t| t.text_color(tokens::ACCENT))
                    .when_some(
                        span.link
                            .as_ref()
                            .and_then(|url| app_core::links::LinkTarget::parse(url.as_str()))
                            .and_then(Target::from_link),
                        |t, target| t.on_press(move || activate(Action::Open(target.clone()))),
                    )
                    .into_element()
            }))
        };
        column = column.child(
            prose
                .number_of_lines(move || if expanded.get() { 768_u32 } else { 6 })
                .test_id(&format!("social-body-{id}")),
        );
        let capacity = ((ctx.get_untracked().content_width().min(748.)
            - if embedded { 64. } else { 36. })
            / 15.)
            .max(1.) as usize;
        if text
            .lines()
            .map(|l| l.chars().count().max(1).div_ceil(capacity))
            .sum::<usize>()
            > 6
        {
            column = column.child(
                view()
                    .role(AccessibilityRole::Button)
                    .on_press(move || expanded.update(|v| *v = !*v))
                    .child(label(
                        move || {
                            if expanded.get() {
                                "收起"
                            } else {
                                "展开全文"
                            }
                        },
                        14.,
                        tokens::ACCENT,
                    )),
            );
        }
    }
    if !post.pictures.is_empty() {
        column = column.child(pictures(id, &post.pictures, activate));
    }
    if let Some(media) = media {
        column = column.child(attachment(
            ctx,
            id,
            media,
            caption,
            summary.then_some(text),
            activate,
        ));
    }
    if !embedded && let Some(original) = &post.original {
        let source = original.source;
        column = column.child(
            view()
                .test_id(&format!("social-original-{id}"))
                .w_full()
                .rounded(px(10.))
                .border_l(px(2.))
                .border_color(tokens::BORDER)
                .bg(tokens::SURFACE)
                .p(px(tokens::space::MD))
                .role(AccessibilityRole::Button)
                .label("查看原动态")
                .on_press(move || activate(Action::Open(Target::Reading(source))))
                .child(post_view(
                    ctx,
                    &format!("{id}-original"),
                    original,
                    true,
                    activate,
                )),
        );
    }
    if !embedded {
        let stats = post.stats;
        column = column.child(
            view()
                .flex_row()
                .items_center()
                .gap(px(32.))
                .pt(px(4.))
                .children(
                    [
                        (SHARE, stats.forwards, "转发", false),
                        (CHAT, stats.comments, "评论", false),
                        (THUMB, stats.likes, "点赞", stats.liked),
                    ]
                    .into_iter()
                    .map(|(glyph, count, title, active)| {
                        let color = if active {
                            tokens::ACCENT
                        } else {
                            tokens::MUTED
                        };
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .label(format!("{title} {count}"))
                            .child(icon(glyph, 16., move || color.rgba()))
                            .child(label(number(count), 12., color).font_family("monospace"))
                    }),
                ),
        );
    }
    column
}

fn pictures(id: &str, sources: &[Picture], activate: impl Fn(Action) + Copy + 'static) -> View {
    let photos = stored(sources.to_vec());
    rich::post_grid(id, sources, 9, move |i| {
        activate(Action::Pictures(photos.get(), i))
    })
}

fn media_meta(media: &PostMedia) -> String {
    [
        (media.views.as_deref(), "播放"),
        (media.danmaku.as_deref(), "弹幕"),
    ]
    .into_iter()
    .filter_map(|(value, unit)| {
        let value = value?.trim();
        (!value.is_empty()).then(|| {
            if value.contains(unit) {
                value.to_owned()
            } else {
                format!("{value} {unit}")
            }
        })
    })
    .collect::<Vec<_>>()
    .join("  ·  ")
}

fn media_cover(ctx: Memo<UiContext>, id: &str, media: &PostMedia, url: String, live: bool) -> View {
    use crate::kit::media::{Video, VideoCover};
    let duration = media.duration.filter(|_| !live);
    VideoCover::new(ctx, move || Video {
        cover: Some(url.clone()),
        duration,
        badge: live.then(|| "直播".to_owned()),
        ..Default::default()
    })
    .thumbnail()
    .test_id(&format!("social-cover-{id}"))
}

fn attachment(
    ctx: Memo<UiContext>,
    id: &str,
    media: &PostMedia,
    caption: &str,
    summary: Option<&str>,
    activate: impl Fn(Action) + Copy + 'static,
) -> View {
    if media.target.is_none() && !caption.is_empty() && caption != "查看内容" {
        return view().flex_row().child(
            view()
                .flex_row()
                .items_center()
                .gap(px(5.))
                .bg(tokens::RAISED)
                .rounded_full()
                .px(px(9.))
                .py(px(3.))
                .child(media.cover.as_ref().map(|url| {
                    view()
                        .size(px(18.))
                        .rounded_full()
                        .overflow_hidden()
                        .child(rich::preview_image(url.clone(), false))
                }))
                .child(label(caption.to_owned(), 12., tokens::MUTED).flex_shrink(1.)),
        );
    }
    let target = media.target.clone();
    let live = matches!(target, Some(Target::Live(_)));
    let video = live || matches!(target, Some(Target::Online(_) | Target::Series(_)));
    let reference = matches!(target, Some(Target::Reading(_)));
    let cover = catalog::thumbnail(media.cover.as_deref(), if video { 720 } else { 320 });
    let title = if !caption.is_empty() {
        caption
    } else if live {
        "直播"
    } else if video {
        "视频"
    } else if reference {
        "专栏"
    } else {
        "动态详情"
    };
    let base = view()
        .test_id(&format!("social-media-{id}"))
        .w_full()
        .overflow_hidden()
        .rounded(px(10.))
        .bg(tokens::SURFACE)
        .role(AccessibilityRole::Button)
        .label(title.to_owned())
        .on_press(move || activate(target.clone().map_or(Action::Read, Action::Open)))
        .active(|s| s.opacity(0.78));
    if video {
        let meta = media_meta(media);
        let horizontal =
            ctx.get_untracked().is_tablet() && ctx.get_untracked().content_width() >= 560.;
        base.when(horizontal, |v| v.flex_row().items_center().p(px(8.)))
            .children(cover.map(|url| {
                media_cover(ctx, id, media, url, live)
                    .w_full()
                    .when(horizontal, |v| v.w(px(228.)).flex_none())
                    .rounded(px(8.))
                    .child((!meta.is_empty()).then(|| {
                        view()
                            .absolute()
                            .left(px(6.))
                            .bottom(px(5.))
                            .bg(rgb(0).opacity(0.65))
                            .px(px(5.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .child(label(meta, 11., 0xffffff).font_family("monospace"))
                    }))
            }))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::SM))
                    .p(px(10.))
                    .when(horizontal, |v| v.flex_1().min_w_0())
                    .child((!horizontal).then(|| {
                        icon(if live { LIVE } else { PLAY }, 18., || tokens::MUTED.rgba())
                    }))
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .child(body(title, 2).font_weight(FontWeight::MEDIUM)),
                    ),
            )
    } else {
        base.flex_row()
            .items_center()
            .gap(px(10.))
            .p(px(10.))
            .children(cover.map(|url| {
                view()
                    .w(px(96.))
                    .h(px(64.))
                    .rounded(px(tokens::radius::SM))
                    .overflow_hidden()
                    .child(rich::preview_image(url, false))
            }))
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .child(body(title, 2).font_weight(FontWeight::MEDIUM))
                    .children(summary.map(|value| {
                        text(value.to_owned())
                            .test_id(&format!("social-summary-{id}"))
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .text_color(tokens::MUTED)
                            .number_of_lines(2)
                    })),
            )
    }
}
