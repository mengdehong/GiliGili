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

#[derive(Clone)]
enum Action {
    Read,
    Open(Target),
    Pictures(std::rc::Rc<Vec<Picture>>, usize),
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
                    Action::Pictures(pictures, start) => {
                        self.gallery.show(pictures.as_ref().clone(), start)
                    }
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
    let c = ctx.get_untracked();
    let width = c.content_width().min(748.) - if embedded { 64. } else { 36. };
    model(post).render(
        id,
        d::Layout {
            width,
            horizontal: c.is_tablet() && width >= 524.,
            ..Default::default()
        },
        activate,
    )
}

use ui_nsh_widgets::{dynamics as d, rich_text::Run};

fn model(post: &PostPreview) -> d::Card<Action> {
    let byline = [
        Some(post.published.as_str()),
        post.action.as_deref(),
        post.commercial.then_some("推广"),
    ]
    .into_iter()
    .flatten()
    .filter(|v| !v.trim().is_empty())
    .collect::<Vec<_>>()
    .join("  ·  ");
    let author = post.author.as_ref().map(|p| {
        (
            if p.name.trim().is_empty() {
                format!("UID {}", p.id)
            } else {
                p.name.clone()
            },
            p.avatar.clone(),
            Action::Open(Target::Creator(p.id.into())),
        )
    });
    let mut card = d::Card {
        byline,
        topic: None,
        author,
        title: String::new(),
        runs: vec![],
        media: vec![],
        pictures: vec![],
        expand: None,
        open: None,
        original: None,
        actions: vec![],
        menu: vec![],
    };
    if let Some(reason) = &post.folded {
        card.runs.push(Run::Plain(reason.clone()));
        return card;
    }
    let title = post.title.trim();
    let text = post.text.trim();
    let mut caption = "";
    let mut summary = false;
    if let Some(m) = post.media.as_ref().filter(|m| {
        m.target.is_some() || m.cover.is_some() || !matches!(m.label.trim(), "" | "查看内容")
    }) {
        let kind = match &m.target {
            Some(Target::Live(_)) => d::Kind::Live,
            Some(Target::Online(_) | Target::Series(_)) => d::Kind::Video,
            Some(Target::Reading(_)) => d::Kind::Article,
            _ => d::Kind::Other,
        };
        let article = post.pictures.is_empty()
            && matches!(&m.target,Some(Target::Reading(s)) if matches!(s.kind,mobile_client::article::Kind::Article(_)));
        caption = match m.label.trim() {
            "" | "查看内容" if article => title,
            s => s,
        };
        summary = article && !text.is_empty() && text != caption && text != title;
        card.media.push(d::Media {
            kind,
            title: if caption.is_empty() {
                "查看详情".into()
            } else {
                caption.into()
            },
            cover: catalog::thumbnail(
                m.cover.as_deref(),
                if matches!(kind, d::Kind::Live | d::Kind::Video) {
                    720
                } else {
                    320
                },
            ),
            badge: if kind == d::Kind::Live {
                Some("直播".into())
            } else {
                m.duration.map(|d| clock(d.as_secs()))
            },
            meta: media_meta(m),
            summary: if summary { text.into() } else { String::new() },
            action: m.target.clone().map(Action::Open),
        });
    }
    if title != caption && title != text {
        card.title = title.into();
    }
    if !summary && !text.is_empty() && text != caption {
        card.runs = if post.spans.is_empty() {
            vec![Run::Plain(text.into())]
        } else {
            post.spans
                .iter()
                .map(|span| {
                    if let Some(source) = &span.emoji {
                        Run::Emote {
                            source: source.clone(),
                            label: span.text.clone(),
                            large: false,
                        }
                    } else if let Some(target) = span
                        .link
                        .as_ref()
                        .and_then(|u| app_core::links::LinkTarget::parse(u.as_str()))
                        .and_then(Target::from_link)
                    {
                        Run::link(span.text.clone(), Action::Open(target))
                    } else {
                        Run::Plain(span.text.clone())
                    }
                })
                .collect()
        };
    }
    let photos = std::rc::Rc::new(post.pictures.clone());
    card.pictures = post
        .pictures
        .iter()
        .enumerate()
        .map(|(i, p)| d::Photo {
            url: mobile_client::rich::thumbnail(
                &p.url,
                if post.pictures.len() == 1 { 960 } else { 320 },
            )
            .unwrap_or_else(|| p.url.clone()),
            size: p.size,
            action: Action::Pictures(photos.clone(), i),
        })
        .collect();
    card.original = post.original.as_ref().map(|p| {
        let mut original = model(p);
        original.open = Some(Action::Open(Target::Reading(p.source)));
        original.actions.clear();
        Box::new(original)
    });
    let stats = post.stats;
    card.actions = [
        (SHARE, stats.forwards, false),
        (CHAT, stats.comments, false),
        (THUMB, stats.likes, stats.liked),
    ]
    .into_iter()
    .map(|(glyph, count, active)| d::Tool::new(number(count), Action::Read).icon(glyph, active))
    .collect();
    card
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
