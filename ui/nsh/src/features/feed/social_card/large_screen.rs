use super::*;

pub(super) fn post(
    id: &str,
    post: &PostPreview,
    scale: TypeScale,
    width: f32,
    grid: bool,
    activate: impl Fn(Action) + Copy + 'static,
) -> View {
    let mut body = content(id, post, scale, width, grid, activate);
    if let Some(original) = &post.original {
        let source = original.source;
        let child_id = format!("{id}-original");
        body = body.child(
            view()
                .test_id(&format!("social-original-{id}"))
                .p(px(12.))
                .gap(px(6.))
                .border_1()
                .border_color(rgb(tokens::BORDER))
                .rounded(px(tokens::radius::SM))
                .role(AccessibilityRole::Button)
                .label("查看原动态")
                .on_press(move || activate(Action::Open(Target::Reading(source))))
                .child(author(&child_id, original, scale, activate))
                .child(content(
                    &child_id,
                    original,
                    scale,
                    width - 24.,
                    false,
                    activate,
                )),
        );
    }
    let stats = post.stats;
    let metrics = [
        (SHARE, stats.forwards, "转发"),
        (CHAT, stats.comments, "评论"),
        (THUMB, stats.likes, "点赞"),
    ];
    view()
        .w_full()
        .gap(px(6.))
        .child(author(id, post, scale, activate))
        .child(
            view()
                .pl(px(if !grid && width > 380. {
                    scale.body * 2. + 10.
                } else {
                    0.
                }))
                .gap(px(8.))
                .child(body)
                .child(
                    view().flex_row().items_center().gap(px(20.)).children(
                        metrics.into_iter().filter(|(_, n, _)| *n > 0).map(
                            move |(glyph, n, title)| {
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.))
                                    .label(format!("{n} {title}"))
                                    .child(icon(glyph, scale.label, || rgb(tokens::MUTED)))
                                    .child(label(number(n), scale.meta, tokens::MUTED))
                            },
                        ),
                    ),
                ),
        )
}

fn author(
    id: &str,
    post: &PostPreview,
    scale: TypeScale,
    activate: impl Fn(Action) + Copy + 'static,
) -> View {
    let person = post.author.as_ref();
    let name = person.map_or_else(
        || "动态".to_owned(),
        |p| {
            if p.name.trim().is_empty() {
                format!("UID {}", p.id)
            } else {
                p.name.clone()
            }
        },
    );
    let time = [
        Some(post.published.as_str()),
        post.action.as_deref(),
        post.commercial.then_some("推广"),
    ]
    .into_iter()
    .flatten()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    view()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .min_h(px(scale.body * 2.3))
        .test_id(&format!("social-author-{id}"))
        .when_some(person.map(|p| p.id), |row, uid| {
            row.role(AccessibilityRole::Button)
                .label(format!("查看{name}的空间"))
                .on_press(move || activate(Action::Open(Target::Creator(uid.into()))))
        })
        .child(rich::avatar(
            person.and_then(|p| p.avatar.as_deref()),
            scale.body * 2.,
        ))
        .child(
            text(name)
                .text_color(rgb(tokens::INK))
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(scale.body))
                .number_of_lines(1)
                .flex_shrink(1.)
                .min_w_0(),
        )
        .child((!time.is_empty()).then(|| {
            text(format!("· {time}"))
                .text_color(rgb(tokens::MUTED))
                .text_size(px(scale.meta))
                .number_of_lines(1)
                .flex_shrink(1.)
        }))
}

fn content(
    id: &str,
    post: &PostPreview,
    scale: TypeScale,
    width: f32,
    grid: bool,
    activate: impl Fn(Action) + Copy + 'static,
) -> View {
    if let Some(reason) = &post.folded {
        return view().child(label(reason.clone(), scale.label, tokens::MUTED));
    }
    let caption = post.media.as_ref().map_or("", |m| m.label.trim());
    let title = post.title.trim();
    let text_body = post.text.trim();
    let show_title = !title.is_empty() && title != caption && title != text_body;
    let show_text = !text_body.is_empty() && text_body != caption;
    let words = view()
        .min_w_0()
        .gap(px(5.))
        .child(show_title.then(|| {
            text(title.to_owned())
                .text_color(rgb(tokens::INK))
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(2)
                .text_size(px(scale.body))
        }))
        .child(show_text.then(|| {
            text(text_body.to_owned())
                .test_id(&format!("social-body-{id}"))
                .text_color(rgb(tokens::INK))
                .text_size(px(scale.body))
                .line_height(px(scale.body * 1.48))
                .number_of_lines(7)
        }));
    let paired = grid && width >= 512. && (show_title || show_text) && !post.pictures.is_empty();
    let base = view()
        .gap(px(10.))
        .when(paired, |v| v.flex_row())
        .child(words.when(paired, |v| v.flex_1()));
    base.child((!post.pictures.is_empty()).then(|| {
        view()
            .when(paired, |v| v.w(relative(0.45)))
            .child(pictures(id, &post.pictures, activate))
    }))
    .child(
        post.media
            .as_ref()
            .map(|m| preview(id, m, scale, width, activate)),
    )
}

fn preview(
    id: &str,
    media: &PostMedia,
    scale: TypeScale,
    width: f32,
    activate: impl Fn(Action) + Copy + 'static,
) -> View {
    let target = media.target.clone();
    let live = matches!(target, Some(Target::Live(_)));
    let title = if media.label.is_empty() {
        if live { "直播" } else { "查看详情" }
    } else {
        &media.label
    };
    let caption = media_meta(media);
    let duration = if live {
        Some("直播".into())
    } else {
        media.duration.map(|t| clock(t.as_secs()))
    };
    view()
        .test_id(&format!("social-media-{id}"))
        .w_full()
        .flex_row()
        .items_center()
        .p(px(7.))
        .gap(px(12.))
        .border_1()
        .border_color(rgb(tokens::BORDER))
        .rounded(px(tokens::radius::SM))
        .bg(rgb(tokens::SURFACE))
        .role(AccessibilityRole::Button)
        .label(title.to_owned())
        .on_press(move || activate(target.clone().map_or(Action::Read, Action::Open)))
        .child(catalog::thumbnail(media.cover.as_deref(), 480).map(|url| {
            view()
                .test_id(&format!("social-cover-{id}"))
                .w(px((width * 0.34).clamp(84., 210.)))
                .aspect_ratio(16_f32 / 9.)
                .rounded(px(tokens::radius::SM))
                .overflow_hidden()
                .child(preview_image(url))
                .child(duration.map(|d| {
                    view()
                        .absolute()
                        .bottom(px(4.))
                        .right(px(4.))
                        .rounded(px(3.))
                        .bg(rgb(0).opacity(0.7))
                        .px(px(4.))
                        .py(px(1.))
                        .child(label(d, scale.badge, 0xffffff))
                }))
        }))
        .child(
            view()
                .flex_1()
                .min_w_0()
                .gap(px(6.))
                .child(
                    text(title.to_owned())
                        .text_color(rgb(tokens::INK))
                        .text_size(px(scale.card_title))
                        .number_of_lines(2)
                        .font_weight(FontWeight::MEDIUM),
                )
                .child((!caption.is_empty()).then(|| label(caption, scale.meta, tokens::MUTED))),
        )
}
