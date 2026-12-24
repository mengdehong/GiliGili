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
                    .py(px(tokens::space::MD))
                    .gap(px(tokens::space::SM))
                    .test_id(&format!("social-card-{index}"))
                    .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
                    .role(AccessibilityRole::Button)
                    .label(card.title.clone())
                    .on_press(move || activate(Action::Read));
                if let Some(post) = &card.post {
                    match self.shell.family {
                        crate::policy::UiFamily::Phone => {
                            base.child(post_view(&index.to_string(), post, false, activate))
                        }
                        crate::policy::UiFamily::LargeScreen => {
                            let grid = geometry.columns > 1;
                            let scale = TypeScale::for_distance(ctx.get_untracked().distance);
                            base.when(grid, |v| {
                                v.border_1()
                                    .border_color(rgb(tokens::BORDER))
                                    .bg(rgb(tokens::SURFACE))
                                    .rounded(px(tokens::radius::SM))
                            })
                            .child(large_screen::post(
                                &index.to_string(),
                                post,
                                scale,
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
        .text_color(rgb(tokens::INK))
        .number_of_lines(lines)
}

fn post_view(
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
                        .child(
                            label(name, if embedded { 14. } else { 15. }, tokens::INK)
                                .font_weight(FontWeight::MEDIUM),
                        )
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
        column = column
            .child(body(text, if embedded { 4 } else { 6 }).test_id(&format!("social-body-{id}")));
    }
    if !post.pictures.is_empty() {
        column = column.child(pictures(id, &post.pictures, activate));
    }
    if let Some(media) = media {
        column = column.child(attachment(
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
                .rounded(px(tokens::radius::SM))
                .bg(rgb(tokens::SURFACE))
                .p(px(tokens::space::MD))
                .role(AccessibilityRole::Button)
                .label("查看原动态")
                .on_press(move || activate(Action::Open(Target::Reading(source))))
                .child(post_view(
                    &format!("{id}-original"),
                    original,
                    true,
                    activate,
                )),
        );
    }
    if !embedded {
        let stats = post.stats;
        let summary = [
            (stats.forwards, "转发"),
            (stats.comments, "评论"),
            (stats.likes, "赞"),
        ]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, unit)| format!("{} {unit}", number(count)))
        .collect::<Vec<_>>()
        .join("      ");
        if !summary.is_empty() {
            column = column.child(label(summary, 12., tokens::MUTED));
        }
    }
    column
}

fn preview_image(url: String) -> impl IntoElement {
    let failed = signal(false);
    view()
        .absolute()
        .inset_0()
        .bg(rgb(tokens::RAISED))
        .items_center()
        .justify_center()
        .child(
            image(ImageSrc::from(url))
                .size_full()
                .object_fit(ResizeMode::Cover)
                .on_error(move |_: &str| failed.set(true)),
        )
        .child(when(failed, || {
            view()
                .absolute()
                .child(icon(MEDIA_IMAGE, 24., || rgb(tokens::MUTED)))
        }))
}

fn pictures(id: &str, sources: &[Picture], activate: impl Fn(Action) + Copy + 'static) -> View {
    let photos = Rc::new(sources.to_vec());
    let columns = match photos.len() {
        1 => 1,
        2 | 4 => 2,
        _ => 3,
    };
    let gap = px(4.);
    let mut grid = view().w_full().max_w(px(520.)).flex_col().gap(gap);
    for (row_index, chunk) in sources[..sources.len().min(9)].chunks(columns).enumerate() {
        let mut row = view().w_full().flex_row().gap(gap);
        for (col, picture) in chunk.iter().enumerate() {
            let index = row_index * columns + col;
            let photos = photos.clone();
            let ratio = if columns == 1 {
                picture
                    .size
                    .filter(|&(w, h)| w > 0 && h > 0)
                    .map_or(1., |(w, h)| (w as f32 / h as f32).clamp(0.85, 1.78))
            } else {
                1.
            };
            let source = if columns > 1 {
                mobile_client::rich::thumbnail(&picture.url, 320)
            } else if (0.9..1.35).contains(&ratio) {
                mobile_client::rich::thumbnail(&picture.url, 640)
            } else {
                catalog::cover_url(Some(&picture.url), 640, ratio < 1.)
            };
            row = row.child(
                view()
                    .test_id(&format!("social-picture-{id}-{index}"))
                    .flex_1()
                    .min_w_0()
                    .aspect_ratio(ratio)
                    .overflow_hidden()
                    .rounded(px(tokens::radius::SM))
                    .role(AccessibilityRole::Button)
                    .label(format!("查看第 {} 张图片", index + 1))
                    .on_press(move || activate(Action::Pictures((*photos).clone(), index)))
                    .child(preview_image(source.unwrap_or_else(|| picture.url.clone())))
                    .children((index == 8 && sources.len() > 9).then(|| {
                        view()
                            .absolute()
                            .inset_0()
                            .items_center()
                            .justify_center()
                            .bg(rgb(tokens::BG).opacity(0.56))
                            .child(label(format!("+{}", sources.len() - 9), 18., tokens::INK))
                    })),
            );
        }
        grid = grid.child(row.children((chunk.len()..columns).map(|_| view().flex_1())));
    }
    grid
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

fn attachment(
    id: &str,
    media: &PostMedia,
    caption: &str,
    summary: Option<&str>,
    activate: impl Fn(Action) + Copy + 'static,
) -> View {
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
        .rounded(px(tokens::radius::MD))
        .bg(rgb(tokens::RAISED))
        .role(AccessibilityRole::Button)
        .label(title.to_owned())
        .on_press(move || activate(target.clone().map_or(Action::Read, Action::Open)))
        .active(|s| s.opacity(0.78));
    if video {
        let badge = if live {
            Some("直播".to_owned())
        } else {
            media.duration.map(|d| clock(d.as_secs()))
        };
        let meta = media_meta(media);
        base.flex_col()
            .children(cover.map(|url| {
                view()
                    .test_id(&format!("social-cover-{id}"))
                    .w_full()
                    .aspect_ratio(16_f32 / 9.)
                    .child(preview_image(url))
                    .children(badge.map(|caption| {
                        view()
                            .absolute()
                            .bottom(px(8.))
                            .right(px(8.))
                            .bg(rgb(tokens::player::COVER_BADGE)
                                .opacity(tokens::player::COVER_BADGE_ALPHA))
                            .rounded(px(tokens::radius::XS))
                            .px(px(6.))
                            .py(px(2.))
                            .child(label(caption, 12., tokens::player::INK))
                    }))
            }))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::SM))
                    .p(px(10.))
                    .child(icon(if live { LIVE } else { PLAY }, 18., || {
                        rgb(tokens::MUTED)
                    }))
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .child(body(title, 2).font_weight(FontWeight::MEDIUM))
                            .children((!meta.is_empty()).then(|| label(meta, 12., tokens::MUTED))),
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
                    .child(preview_image(url))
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
                            .text_color(rgb(tokens::MUTED))
                            .number_of_lines(2)
                    })),
            )
    }
}
