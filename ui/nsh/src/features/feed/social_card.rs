use super::*;
use crate::kit::{
    controls::divider,
    focus::{focus_ring_only, shows_focus},
};
use crate::policy::Experience;
use mobile_client::{
    article::Image as Picture,
    social::{PostMedia, PostPreview},
};

#[cfg(test)]
mod tests;

#[derive(Clone)]
enum Action {
    Read,
    Open(Target),
    Topic(app_core::dynamics::Topic),
    Search(String),
    Pictures(std::rc::Rc<Vec<Picture>>, usize),
    Like,
    Repost,
    Menu,
    Vote(std::num::NonZeroU64, Option<String>),
    Reservation(Box<app_core::dynamics::Reservation>),
    OpenUrl(String),
}

impl Browser {
    pub(super) fn social_row(self, at: Position) -> View {
        view().w_full().flex_col().child(dynamic(move || {
            self.revision.get();
            let row = at.index();
            let geometry = self.geometry.get();
            let columns = geometry.columns.max(1);
            if columns == 1 {
                let card = self.social_card_item(row, geometry, false)?;
                return Some(view().w_full().flex_col().child(card).child(divider()));
            }
            let total = self.count.get();
            let start = row * columns;
            if start >= total {
                return None;
            }
            Some(
                view()
                    .w_full()
                    .flex_row()
                    .items_stretch()
                    .gap(px(geometry.spacing))
                    .children((0..columns).map(|col| {
                        self.social_card_item(start + col, geometry, true)
                            .unwrap_or_else(|| view().flex_1().min_w_0())
                    })),
            )
        }))
    }

    fn social_card_item(self, index: usize, geometry: Geometry, grid: bool) -> Option<View> {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(Focus::Card(index));
        let card = self.rows.with(|rows| rows.items.get(index).cloned())?;
        let card_post = stored(card.post.clone());
        let activate = move |action| {
            self.shell.note_touch_input();
            self.focus.set(Focus::Card(index));
            match action {
                Action::Read => self.show(index),
                Action::Open(target) => self.open(target),
                Action::Topic(topic) => {
                    self.open_grid(
                        Browse::Social(
                            mobile_client::social::Link::Topic(topic.id).query(topic.name),
                        ),
                        None,
                    );
                }
                Action::Search(term) => {
                    self.open_grid(
                        Browse::Search(mobile_client::search::Query {
                            term,
                            ..Default::default()
                        }),
                        None,
                    );
                }
                Action::Pictures(pictures, start) => {
                    self.gallery.show(pictures.as_ref().clone(), start)
                }
                Action::Like => {
                    card_post.with(|p| {
                        if let Some(p) = p
                            && let Some(id) = p.source.dynamic_id()
                        {
                            self.social.like_post(self, id, !p.stats.liked);
                        }
                    });
                }
                Action::Repost => {
                    if !self.shell.secure_storage {
                        self.notify("登录主账号后可转发动态");
                    } else {
                        card_post.with(|p| {
                            if let Some(p) = p
                                && let Some(id) = p.source.dynamic_id()
                            {
                                let author = p
                                    .author
                                    .as_ref()
                                    .map(|a| a.name.clone())
                                    .unwrap_or_default();
                                let snippet = if !p.title.is_empty() {
                                    p.title.clone()
                                } else {
                                    p.text.clone()
                                };
                                self.social.open_modal(
                                    self,
                                    social::modals::DynamicModal::Repost {
                                        id,
                                        author,
                                        snippet,
                                    },
                                );
                            }
                        });
                    }
                }
                Action::Menu => self.sheet.set(Some(Sheet::Post(index))),
                Action::Vote(vote_id, title) => {
                    card_post.with(|p| {
                        if let Some(p) = p
                            && let Some(id) = p.source.dynamic_id()
                        {
                            self.social.open_modal(
                                self,
                                social::modals::DynamicModal::Vote {
                                    post: id,
                                    vote: vote_id,
                                    title,
                                },
                            );
                        }
                    });
                }
                Action::Reservation(reservation) => {
                    card_post.with(|p| {
                        if let Some(p) = p
                            && let Some(id) = p.source.dynamic_id()
                        {
                            self.social.toggle_reservation(self, id, *reservation);
                        }
                    });
                }
                Action::OpenUrl(url) => {
                    if let Some(target) =
                        app_core::links::LinkTarget::parse(&url).and_then(Target::from_link)
                    {
                        self.open(target);
                    } else {
                        self.shell
                            .open_web(crate::features::web::WebRequest::link(url));
                    }
                }
            }
        };
        let inner = untracked(|| {
            let base = view()
                .w_full()
                .when(grid, |v| v.flex_1())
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
                    false => {
                        let post_id = post.source.dynamic_id();
                        let busy = move || post_id.is_some_and(|id| self.social.is_card_busy(id));
                        crate::kit::controls::with_card_menu(
                            base.when(grid, |v| {
                                v.border_1()
                                    .border_color(tokens::hairline_strong)
                                    .bg(tokens::SURFACE)
                                    .rounded(px(tokens::radius::MD))
                                    .px(px(14.))
                                    .py(px(12.))
                            }),
                            move || activate(Action::Menu),
                        )
                        .child(post_view(
                            ctx,
                            &index.to_string(),
                            post,
                            geometry.width,
                            grid,
                            busy,
                            activate,
                            move |id, video| {
                                self.later
                                    .button(self, index, video)
                                    .map(|button| button.test_id(&format!("social-later-{id}")))
                            },
                        ))
                    }
                    true => base
                        .when(grid, |v| {
                            v.border_1()
                                .border_color(tokens::BORDER)
                                .bg(tokens::SURFACE)
                                .rounded(px(tokens::radius::SM))
                        })
                        .child(large_post(
                            &index.to_string(),
                            post,
                            ctx,
                            geometry.width,
                            activate,
                        )),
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
        });
        let radius = if grid {
            tokens::radius::MD
        } else {
            tokens::radius::SM
        };
        let wrapped = view()
            .when(grid, |v| v.flex_1().min_w_0())
            .when(!grid, |v| v.w_full())
            .flex_col()
            .child(inner);
        Some(focus_ring_only(wrapped, ctx, focused, radius))
    }
}

fn body(value: &str, lines: u32) -> Text {
    text(value.to_owned())
        .text_size(px(15.))
        .line_height(px(22.))
        .text_color(tokens::INK)
        .number_of_lines(lines)
}

#[allow(clippy::too_many_arguments)]
fn post_view(
    ctx: Memo<UiContext>,
    id: &str,
    post: &PostPreview,
    column_width: f32,
    grid: bool,
    busy: impl Fn() -> bool + Copy + 'static,
    activate: impl Fn(Action) + Copy + 'static,
    later: impl Fn(&str, &app_core::links::VideoId) -> Option<View> + Copy,
) -> View {
    let c = ctx.get_untracked();
    let desktop = c.is_tablet();
    let width = (column_width - if grid { 34. } else { 32. }).max(1.);
    let show_more = desktop || c.card_shows_overflow_button();
    let extras = inline_attachments(id, post, busy, desktop, activate);
    model(post, c.experience, show_more, true).render_with_extras(
        id,
        d::Layout {
            width,
            horizontal: desktop && grid && width >= 440.,
            desktop,
            grid,
            ..Default::default()
        },
        activate,
        |id, action| match action {
            Action::Open(Target::Online(link)) => later(id, &link.id),
            _ => None,
        },
        (!show_more).then_some(move || activate(Action::Menu)),
        extras,
    )
}

fn large_post(
    id: &str,
    post: &PostPreview,
    ctx: Memo<UiContext>,
    width: f32,
    activate: impl Fn(Action) + Copy + 'static,
) -> View {
    let scale = TypeScale::for_distance(ctx.get_untracked().distance);
    model(post, Experience::Tv, true, false).render(
        id,
        d::Layout {
            width,
            horizontal: true,
            desktop: false,
            grid: false,
            font: scale.body,
        },
        activate,
    )
}

use ui_nsh_widgets::{dynamics as d, rich_text::Run};

fn span_action(label: &str, raw: &str, search: Option<String>, web: bool) -> Option<Action> {
    if let Some(target) = app_core::links::LinkTarget::parse(raw).and_then(Target::from_link) {
        return Some(match target {
            Target::Social(mobile_client::social::Link::Topic(id)) => {
                let name = label.trim().trim_matches('#');
                if name.is_empty() {
                    Action::Open(Target::Social(mobile_client::social::Link::Topic(id)))
                } else {
                    Action::Topic(app_core::dynamics::Topic {
                        id,
                        name: name.into(),
                    })
                }
            }
            other => Action::Open(other),
        });
    }
    if let Some(term) = search {
        return Some(Action::Search(term));
    }
    web.then(|| Action::OpenUrl(raw.to_owned()))
}

fn plain_runs(
    plain: &str,
    topic: Option<&app_core::dynamics::Topic>,
    allow_web: bool,
) -> Vec<Run<Action>> {
    let actions = ui_model::dynamics::plain_actions(plain, topic);
    if actions.is_empty() {
        return vec![Run::Plain(plain.to_owned())];
    }
    let mut runs = Vec::with_capacity(actions.len() * 2 + 1);
    let mut start = 0;
    for (range, action) in actions {
        if range.start > start {
            runs.push(Run::Plain(plain[start..range.start].to_owned()));
        }
        let slice = &plain[range.clone()];
        let run = match action {
            ui_model::dynamics::PlainAction::Topic(topic) => Run::link(slice, Action::Topic(topic)),
            ui_model::dynamics::PlainAction::Search(term) => Run::link(slice, Action::Search(term)),
            ui_model::dynamics::PlainAction::Link(url) => {
                let search = match app_core::links::PageLink::from_url(&url) {
                    Some(app_core::links::PageLink::Search(term)) => Some(term),
                    _ => None,
                };
                let web = allow_web
                    && matches!(url.scheme(), "http" | "https")
                    && url.host_str().is_some();
                if let Some(action) = span_action(slice, url.as_str(), search, web) {
                    Run::link(slice, action)
                } else {
                    Run::Plain(slice.to_owned())
                }
            }
        };
        runs.push(run);
        start = range.end;
    }
    if start < plain.len() {
        runs.push(Run::Plain(plain[start..].to_owned()));
    }
    runs
}

fn model(
    post: &PostPreview,
    experience: Experience,
    show_more: bool,
    show_detail: bool,
) -> d::Card<Action> {
    let desktop = experience == Experience::Tablet;
    let allow_web = experience != Experience::Tv;
    let byline = [
        Some(post.published.as_str()),
        post.action.as_deref(),
        post.commercial.then_some("推广"),
    ]
    .into_iter()
    .flatten()
    .filter(|v| !v.trim().is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    let mut badges = Vec::new();
    if post.pinned {
        badges.push(("置顶".into(), true));
    }
    if post.private {
        badges.push(("仅自己可见".into(), false));
    }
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
    let topic = post
        .topic
        .as_ref()
        .filter(|t| experience != Experience::Phone && !t.name.trim().is_empty())
        .map(|t| (t.name.clone(), Action::Topic(t.clone())));
    let mut card = d::Card {
        byline,
        badges,
        topic,
        more: show_more.then_some(Action::Menu),
        detail: show_detail.then_some(Action::Read),
        author,
        title: String::new(),
        runs: vec![],
        media: vec![],
        pictures: vec![],
        open: None,
        original: None,
        actions: vec![],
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
            Some(Target::Online(_) | Target::Series(_) | Target::TimedSeries(..)) => d::Kind::Video,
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
        let views = m
            .views
            .as_deref()
            .and_then(|s| strip_metric_unit(s, "播放"));
        let danmaku = m
            .danmaku
            .as_deref()
            .and_then(|s| strip_metric_unit(s, "弹幕"));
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
            meta: media_meta(m, desktop),
            views,
            danmaku,
            summary: if summary { text.into() } else { String::new() },
            action: m.target.clone().map(Action::Open),
        });
    }
    if title != caption && title != text {
        card.title = title.into();
    }
    if !summary && !text.is_empty() && text != caption {
        card.runs = if post.spans.is_empty() {
            plain_runs(text, post.topic.as_ref(), allow_web)
        } else {
            post.spans
                .iter()
                .map(|span| {
                    if let Some(source) = &span.emoji {
                        Run::Emote {
                            source: source.clone(),
                            label: span.text.clone(),
                            large: span.emoji_size == app_core::comments::EmoteSize::Large,
                        }
                    } else if let Some(action) = span.link.as_ref().and_then(|u| {
                        let search = match app_core::links::PageLink::from_url(u) {
                            Some(app_core::links::PageLink::Search(term)) => Some(term),
                            _ => None,
                        };
                        let web = allow_web
                            && matches!(u.scheme(), "http" | "https")
                            && u.host_str().is_some();
                        span_action(&span.text, u.as_str(), search, web)
                    }) {
                        Run::link(span.text.clone(), action)
                    } else {
                        Run::Plain(span.text.clone())
                    }
                })
                .collect()
        };
    }
    let photos = std::rc::Rc::new(post.pictures.clone());
    let single_photo = post.pictures.len() == 1;
    card.pictures = post
        .pictures
        .iter()
        .enumerate()
        .map(|(i, p)| d::Photo {
            url: photo_url(p, single_photo),
            size: p.size,
            action: Action::Pictures(photos.clone(), i),
        })
        .collect();
    card.original = post.original.as_ref().map(|p| {
        let mut original = model(p, experience, false, false);
        original.open = Some(Action::Open(Target::Reading(p.source)));
        original.more = None;
        original.detail = None;
        original.actions.clear();
        Box::new(original)
    });
    let stats = post.stats;
    card.actions = vec![
        d::Tool::new(number(stats.likes), Action::Like).icon(THUMB, stats.liked),
        d::Tool::new(number(stats.forwards), Action::Repost).icon(REPOST, false),
        d::Tool::new(number(stats.comments), Action::Read).icon(COMMENT, false),
    ];
    card
}

fn inline_attachments(
    id: &str,
    post: &PostPreview,
    busy: impl Fn() -> bool + Copy + 'static,
    desktop: bool,
    activate: impl Fn(Action) + Copy + 'static,
) -> Option<View> {
    let vote = post
        .vote
        .clone()
        .or_else(|| post.original.as_deref().and_then(|o| o.vote.clone()));
    let reservation = post
        .reservation
        .clone()
        .or_else(|| post.original.as_deref().and_then(|o| o.reservation.clone()));
    if vote.is_none() && reservation.is_none() {
        return None;
    }
    Some(
        view()
            .w_full()
            .gap(px(8.))
            .child(vote.map(|(vote_id, title)| {
                let open_title = title.clone();
                social::modals::vote_card(id, title.as_deref(), desktop, move || {
                    activate(Action::Vote(vote_id, open_title.clone()));
                })
            }))
            .child(reservation.map(|res| {
                let toggle_res = res.clone();
                social::modals::reservation_card(
                    id,
                    &res,
                    busy,
                    desktop,
                    move || activate(Action::Reservation(Box::new(toggle_res.clone()))),
                    move |url| activate(Action::OpenUrl(url)),
                )
            })),
    )
}

fn photo_url(picture: &Picture, single: bool) -> String {
    if !single {
        return mobile_client::rich::thumbnail(&picture.url, 320)
            .unwrap_or_else(|| picture.url.clone());
    }
    if let Some((w, h)) = picture.size
        && w > 0
        && h > 0
        && w.saturating_mul(2) >= h
    {
        let max_side = 960_u64;
        let (tw, th) = if w >= h {
            (max_side, (max_side * u64::from(h) / u64::from(w)).max(1))
        } else {
            ((max_side * u64::from(w) / u64::from(h)).max(1), max_side)
        };
        if let (Ok(tw), Ok(th)) = (u16::try_from(tw), u16::try_from(th))
            && let Some(url) = mobile_client::rich::thumbnail_size(&picture.url, tw, th)
        {
            return url;
        }
    }
    picture.url.clone()
}

fn strip_metric_unit(raw: &str, unit: &str) -> Option<String> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_suffix(unit)
        .or_else(|| trimmed.strip_prefix(unit))
        .unwrap_or(trimmed)
        .trim();
    (!stripped.is_empty()).then(|| stripped.to_owned())
}

fn media_meta(media: &PostMedia, desktop: bool) -> String {
    let stats = [
        (media.views.as_deref(), "播放"),
        (media.danmaku.as_deref(), "弹幕"),
    ]
    .into_iter()
    .filter_map(|(value, unit)| {
        let stripped = strip_metric_unit(value?, unit)?;
        Some(if desktop {
            format!("{unit} {stripped}")
        } else {
            format!("{stripped} {unit}")
        })
    })
    .collect::<Vec<_>>()
    .join(if desktop { " · " } else { "  ·  " });
    if stats.is_empty() {
        media.detail.unwrap_or_default().to_owned()
    } else {
        stats
    }
}
