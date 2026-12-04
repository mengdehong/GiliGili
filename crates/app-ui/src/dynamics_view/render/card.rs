use std::{
    borrow::Cow,
    sync::{Arc, LazyLock},
};

use app_core::{
    dynamics::{
        Access, DetailTarget, DynamicAction, DynamicId, MediaKind, MediaTarget, Post, Reservation,
        ReservationControl, Segment,
    },
    links::LinkTarget,
};
use gpui_kit::{
    Context, Div, FontWeight, HighlightStyle, InteractiveText, ObjectFit, Stateful, StyledText,
    assets::IconName,
    component::{
        Disableable, Icon, Selectable, Sizable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    px, rgb,
};
use url::Url;

use crate::{
    gallery::{OpenLightbox, PicturePresentation, VideoCardMenu, VideoCreator},
    ui,
};

use super::{AUTHOR_GAP, AVATAR_SIZE, flow, heading};
use crate::dynamics_view::{
    DynamicsEvent, DynamicsView, Screen, actions::segment_text, compose::ComposeMode,
};

const QUOTED_POST_INDENT: f32 = 12.;
const LANDSCAPE_PHOTO_MAX_HEIGHT: f32 = 480.;

static TOPICS: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"#[\p{L}\p{N}_·]+(?:\.[\p{L}\p{N}_·]+)*#?").expect("dynamic topic")
});

enum TextAction {
    User(std::num::NonZeroU64),
    Topic(app_core::dynamics::Topic),
    Search(String),
    Link(Url),
    Emoji(String),
}

impl DynamicsView {
    pub(super) fn post_card(&self, post: &Post, detail: bool, cx: &Context<Self>) -> Stateful<Div> {
        let id = post.id;
        let mut body = div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap_2()
            .when(!detail, |body| body.pl(px(AVATAR_SIZE + AUTHOR_GAP)))
            .child(self.post_content(post, detail, 0., cx));
        if let Some(original) = &post.original {
            let target = original.id;
            body = body.child(
                div()
                    .id("dynamic-original")
                    .pl(px(QUOTED_POST_INDENT))
                    .py_2()
                    .border_l_1()
                    .border_color(rgb(self.palette.border))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        Button::new("dynamic-original-detail")
                            .ghost()
                            .label(original.author.as_ref().map_or_else(
                                || "原动态".into(),
                                |author| format!("@{} 的动态", author.name),
                            ))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(DynamicsEvent::Open(Screen::Post(DetailTarget::Dynamic(
                                    target,
                                ))));
                            })),
                    )
                    .child(self.post_content(original, detail, QUOTED_POST_INDENT + 1., cx)),
            );
        }
        if !post.folded_ids.is_empty() {
            let ids = post.folded_ids.clone();
            let label = post
                .folded
                .clone()
                .unwrap_or_else(|| format!("展开 {} 条折叠动态", ids.len()));
            body = body.child(
                Button::new("dynamic-expand-folded")
                    .self_start()
                    .ghost()
                    .label(label)
                    .on_click(cx.listener(move |view, _, _, cx| view.open_folded(ids.clone(), cx))),
            );
        } else if let Some(reason) = &post.folded {
            body = body.child(self.muted(reason.clone()));
        }
        body = body.child(self.post_actions(post, detail, cx));
        if !detail
            && let Some(comments) = self
                .comments
                .as_ref()
                .filter(|comments| comments.post == id)
        {
            body = body.child(
                div()
                    .w_full()
                    .min_w_0()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(self.palette.border))
                    .bg(rgb(self.palette.surface))
                    .p_3()
                    .child(comments.view.clone()),
            );
        }
        if self.menu == Some(id) {
            body = body.child(self.post_menu(post, cx));
        }
        self.section()
            .id(format!("dynamic-{}", id.0))
            .group("dynamic-post")
            .child(self.author_row(post, detail, cx))
            .child(body)
    }

    fn author_row(&self, post: &Post, detail: bool, cx: &Context<Self>) -> Div {
        let id = post.id;
        let author = post.author.as_ref();
        let muted = rgb(self.palette.muted);
        flow()
            .child(
                div()
                    .id("dynamic-author")
                    .flex()
                    .items_center()
                    .gap(px(AUTHOR_GAP))
                    .when_some(author.map(|author| author.id), |row, uid| {
                        row.cursor_pointer()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(DynamicsEvent::User(uid));
                            }))
                    })
                    .child(self.avatar(author))
                    .child(
                        flow()
                            .gap_x_1()
                            .child(heading(
                                author.map_or_else(|| "动态".into(), |author| author.name.clone()),
                            ))
                            .children((!post.published.is_empty()).then(|| {
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(format!("· {}", post.published))
                            }))
                            .children(post.published_action.as_ref().map(|action| {
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(format!("· {action}"))
                            })),
                    ),
            )
            .when(post.pinned, |row| {
                row.child(ui::badge(
                    self.palette,
                    "置顶",
                    Some(self.palette.info),
                    false,
                ))
            })
            .when(post.private, |row| row.child(self.muted("仅自己可见")))
            .child(
                div()
                    .id("dynamic-header-space")
                    .flex_1()
                    .h(px(AVATAR_SIZE))
                    .when(!detail, |spacer| {
                        spacer
                            .cursor_pointer()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(DynamicsEvent::Open(Screen::Post(DetailTarget::Dynamic(
                                    id,
                                ))))
                            }))
                    }),
            )
            .child(
                div()
                    .id("dynamic-secondary-actions")
                    .opacity(if self.menu == Some(id) { 1. } else { 0.38 })
                    .group_hover("dynamic-post", |bar| bar.opacity(1.))
                    .child(
                        ui::page::icon_button("dynamic-more", IconName::Ellipsis, "更多")
                            .selected(self.menu == Some(id))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.menu = (view.menu != Some(id)).then_some(id);
                                cx.notify();
                            })),
                    ),
            )
    }

    pub(super) fn post_content(
        &self,
        post: &Post,
        detail: bool,
        indent: f32,
        cx: &Context<Self>,
    ) -> Div {
        let topic = post.topic.clone();
        let long = post
            .body
            .iter()
            .map(|segment| segment.text().chars().count())
            .sum::<usize>()
            > 230
            || post
                .body
                .iter()
                .map(|segment| segment.text().matches('\n').count())
                .sum::<usize>()
                > 4;
        let id = post.id;
        let expanded = detail || self.expanded.contains(&id);
        let open_full = post.full_text_in_opus;
        let mut content = div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap_2()
            .when(!post.title.is_empty(), |body| {
                body.child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(post.title.clone()),
                )
            })
            .children(topic.map(|topic| {
                Button::new(format!("dynamic-post-topic-{}-{}", id.0, topic.id))
                    .self_start()
                    .ghost()
                    .small()
                    .rounded_full()
                    .text_color(rgb(self.palette.accent))
                    .bg(rgb(self.palette.accent).opacity(0.08))
                    .icon(IconName::Hash)
                    .label(topic.name.clone())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(DynamicsEvent::Open(Screen::Topic(topic.clone())));
                    }))
            }))
            .when(!post.body.is_empty(), |body| {
                body.child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .when(long && !expanded, |text| {
                            text.line_clamp(5).text_ellipsis().overflow_hidden()
                        })
                        .child(self.rich_text(post, cx)),
                )
            });
        if open_full || (long && !detail) {
            content = content.child(
                Button::new(format!("dynamic-full-text-{}", id.0))
                    .self_start()
                    .ghost()
                    .small()
                    .px_0()
                    .text_color(rgb(self.palette.accent))
                    .label(if expanded && !open_full {
                        "收起全文"
                    } else {
                        "展开全文"
                    })
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if open_full {
                            cx.emit(DynamicsEvent::Open(Screen::Post(DetailTarget::Dynamic(id))));
                        } else {
                            if !view.expanded.remove(&id) {
                                view.expanded.insert(id);
                            }
                            cx.notify();
                        }
                    })),
            );
        }
        if !post.pictures.is_empty() {
            let count = post.pictures.len();
            let columns = match count {
                1 => 1,
                2 | 4 => 2,
                _ => 3,
            };
            let content_width = if detail {
                self.detail_content_width()
            } else {
                self.indented_content_width().max(80.)
            };
            let content_width = (content_width - indent).max(1.);
            let cell = ((content_width - 4. * (columns - 1) as f32) / columns as f32).max(1.);
            let border = rgb(self.palette.border);
            let photos: Arc<[_]> = post.pictures.clone().into();
            let pictures = div().flex().flex_col().gap(px(4.)).w_full().children(
                post.pictures
                    .chunks(columns)
                    .enumerate()
                    .map(|(row, pictures)| {
                        div()
                            .flex()
                            .gap(px(4.))
                            .children(pictures.iter().enumerate().map(|(column, picture)| {
                                let index = row * columns + column;
                                let photos = photos.clone();
                                let single = count == 1;
                                let aspect = if picture.width > 0 && picture.height > 0 {
                                    picture.width as f32 / picture.height as f32
                                } else {
                                    4. / 3.
                                };
                                let landscape = detail && single && aspect > 1.;
                                let natural_height = content_width / aspect;
                                Button::new(format!("dynamic-image-{}-{index}", id.0))
                                    .ghost()
                                    .p_0()
                                    .min_w_0()
                                    .rounded_md()
                                    .overflow_hidden()
                                    .border_1()
                                    .border_color(border)
                                    .when_else(
                                        single,
                                        |image| {
                                            if landscape {
                                                image
                                                    .w_full()
                                                    .h(px(natural_height
                                                        .min(LANDSCAPE_PHOTO_MAX_HEIGHT)))
                                            } else {
                                                let width =
                                                    content_width.min(360.).min(280. * aspect);
                                                image
                                                    .max_w_full()
                                                    .w(px(width))
                                                    .h(px(width / aspect))
                                            }
                                        },
                                        |image| image.flex_1().h(px(cell)),
                                    )
                                    .accessibility_label(format!("查看图片 {}", index + 1))
                                    .child(ui::cover(
                                        Some(&picture.url),
                                        if !single
                                            || (landscape
                                                && natural_height > LANDSCAPE_PHOTO_MAX_HEIGHT)
                                        {
                                            ObjectFit::Cover
                                        } else {
                                            ObjectFit::Contain
                                        },
                                    ))
                                    .on_click(move |_, window, cx| {
                                        OpenLightbox {
                                            pictures: photos.clone(),
                                            index,
                                            presentation: PicturePresentation::Window,
                                        }
                                        .open(window, cx);
                                    })
                            }))
                            .children((pictures.len()..columns).map(|_| div().flex_1().min_w_0()))
                    }),
            );
            content = content.child(pictures);
        }
        if let Some(media) = &post.media
            && !matches!(&media.target, Some(MediaTarget::Dynamic(id))
                if self.is_screen(&Screen::Post(DetailTarget::Dynamic(*id))))
        {
            let target = media.target.clone();
            let creator = media.owner.as_ref().map(|author| VideoCreator {
                id: author.id,
                name: author.name.clone(),
            });
            let video = match &target {
                Some(MediaTarget::Content(url)) => LinkTarget::parse(url.as_str()),
                _ => None,
            }
            .and_then(|target| {
                VideoCardMenu::from_link(&target, &media.label, media.cover.as_deref(), creator)
            });
            let (duration, details) = match &media.kind {
                MediaKind::Video {
                    duration,
                    views,
                    danmaku,
                } => {
                    let details = [
                        views
                            .as_deref()
                            .map(|count| format!("播放 {}", media_count(count))),
                        danmaku
                            .as_deref()
                            .map(|count| format!("弹幕 {}", media_count(count))),
                    ]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" · ");
                    (*duration, (!details.is_empty()).then_some(details))
                }
                MediaKind::Game => (None, Some("游戏".into())),
                MediaKind::Product => (None, Some("商品".into())),
                MediaKind::Other => (None, None),
            };
            let linked = target.is_some();
            let palette = self.palette;
            let card = div()
                .id(format!("dynamic-media-{}", id.0))
                .flex()
                .items_center()
                .gap_3()
                .min_h(px(70.))
                .px_2()
                .py_2()
                .rounded_md()
                .border_1()
                .border_color(rgb(palette.border))
                .bg(rgb(palette.hover).opacity(0.4))
                .when_some(target, |card, target| {
                    card.cursor_pointer()
                        .hover(move |card| card.border_color(rgb(palette.muted).opacity(0.55)))
                        .on_click(cx.listener(move |_, _, _, cx| match &target {
                            MediaTarget::Content(url) => cx.emit(DynamicsEvent::Link(url.clone())),
                            MediaTarget::Dynamic(id) => {
                                cx.emit(DynamicsEvent::Open(Screen::Post(DetailTarget::Dynamic(
                                    *id,
                                ))));
                            }
                        }))
                })
                .children(media.cover.as_ref().map(|cover| {
                    ui::page::attachment_cover(
                        cover,
                        duration.map(ui::page::AttachmentBadge::Duration),
                    )
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .line_clamp(2)
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(media.label.clone()),
                        )
                        .children(details.map(|details| {
                            div()
                                .text_xs()
                                .text_color(rgb(palette.muted))
                                .child(details)
                        })),
                )
                .when(
                    linked && !matches!(media.kind, MediaKind::Video { .. }),
                    |card| {
                        card.child(
                            Icon::new(IconName::ChevronRight)
                                .size(px(14.))
                                .text_color(rgb(palette.muted)),
                        )
                    },
                );
            content = content.child(VideoCardMenu::bind(card, video));
        }
        if let Some(vote) = post.vote {
            content = content.child(
                Button::new(format!("dynamic-open-vote-{}", id.0))
                    .self_start()
                    .outline()
                    .label("查看投票")
                    .on_click(cx.listener(move |view, _, _, cx| view.open_vote(id, vote, cx))),
            );
        }
        content.children(
            post.reservation
                .as_ref()
                .map(|reservation| self.reservation_card(id, reservation, cx)),
        )
    }

    fn reservation_card(
        &self,
        post: DynamicId,
        reservation: &Reservation,
        cx: &Context<Self>,
    ) -> Button {
        let (label, active) = match &reservation.control {
            ReservationControl::Link { label, .. } => (label, true),
            ReservationControl::Toggle(toggle) if toggle.reserved() => (&toggle.check_label, false),
            ReservationControl::Toggle(toggle) => (&toggle.uncheck_label, true),
            ReservationControl::Unavailable(label) => (label, false),
        };
        let palette = self.palette;
        let button = Button::new(format!("dynamic-reservation-{}", reservation.id))
            .ghost()
            .w_full()
            .h_auto()
            .min_h(px(56.))
            .px_3()
            .py_2()
            .border_1()
            .border_color(rgb(palette.border))
            .accessibility_label(format!("{} · {label}", reservation.title))
            .child(Icon::new(IconName::Bell).size(px(16.)))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().truncate().child(reservation.title.clone()))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .text_xs()
                            .text_color(rgb(palette.muted))
                            .children(reservation.time.clone())
                            .children(reservation.participation.clone()),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .rounded_full()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(rgb(if active {
                        palette.accent
                    } else {
                        palette.muted
                    }))
                    .when(active, |label| label.bg(rgb(palette.selection)))
                    .child(label.clone()),
            );
        match &reservation.control {
            ReservationControl::Link { url, .. } => {
                let url = url.clone();
                button.on_click(
                    cx.listener(move |_, _, _, cx| cx.emit(DynamicsEvent::Link(url.clone()))),
                )
            }
            ReservationControl::Toggle(..) => {
                let reservation = reservation.clone();
                button.disabled(self.work.is_some()).on_click(cx.listener(
                    move |view, _, window, cx| {
                        view.click_reservation(post, reservation.clone(), window, cx);
                    },
                ))
            }
            ReservationControl::Unavailable(_) => button.disabled(true),
        }
    }

    fn rich_text(&self, post: &Post, cx: &Context<Self>) -> InteractiveText {
        let mut text = String::new();
        let mut ranges = Vec::new();
        let mut actions = Vec::new();
        let mut unlinked_lotteries = Vec::new();

        for segment in &post.body {
            let start = text.len();
            let label: Cow<'_, str> = segment_text(segment);
            if matches!(segment, Segment::Lottery { .. }) {
                text.push_str("🎁 ");
            }
            text.push_str(&label);
            if text.len() == start {
                continue;
            }
            let action = match segment {
                Segment::Mention(person) => Some(TextAction::User(person.id)),
                Segment::Topic(topic) => Some(TextAction::Topic(topic.clone())),
                Segment::Link { url, .. } => Some(TextAction::Link(url.clone())),
                Segment::Lottery { url, .. } => {
                    if url.is_none() {
                        unlinked_lotteries.push(start..text.len());
                    }
                    url.clone().map(TextAction::Link)
                }
                Segment::Emoji { token, .. } if self.comment_prefs.emote_hints => {
                    Some(TextAction::Emoji(token.clone()))
                }
                _ => None,
            };
            if let Some(action) = action {
                ranges.push(start..text.len());
                actions.push(action);
            } else if let Segment::Text(plain) = segment {
                for tag in TOPICS.find_iter(plain) {
                    if plain[..tag.start()]
                        .ends_with(|ch: char| ch.is_ascii_alphanumeric() || ch == '/')
                    {
                        continue;
                    }
                    let name = tag.as_str().trim_matches('#');
                    let action = post
                        .topic
                        .as_ref()
                        .filter(|topic| topic.name == name)
                        .map_or_else(
                            || TextAction::Search(name.into()),
                            |topic| TextAction::Topic(topic.clone()),
                        );
                    ranges.push(start + tag.start()..start + tag.end());
                    actions.push(action);
                }
            }
        }
        let highlights = ranges
            .iter()
            .cloned()
            .chain(unlinked_lotteries)
            .map(|range| {
                (
                    range,
                    HighlightStyle {
                        color: Some(rgb(self.palette.accent).into()),
                        ..Default::default()
                    },
                )
            });
        let styled = StyledText::new(text).with_highlights(highlights);
        let view = cx.entity().downgrade();
        InteractiveText::new(format!("dynamic-body-{}", post.id.0), styled).on_click(
            ranges,
            move |index, _, cx| {
                let _ = view.update(cx, |view, cx| match &actions[index] {
                    TextAction::User(id) => cx.emit(DynamicsEvent::User(*id)),
                    TextAction::Topic(topic) => {
                        cx.emit(DynamicsEvent::Open(Screen::Topic(topic.clone())))
                    }
                    TextAction::Search(query) => cx.emit(DynamicsEvent::Search(query.clone())),
                    TextAction::Link(url) => cx.emit(DynamicsEvent::Link(url.clone())),
                    TextAction::Emoji(token) => {
                        view.notice = Some(token.clone());
                        cx.notify();
                    }
                });
            },
        )
    }

    fn post_actions(&self, post: &Post, detail: bool, cx: &Context<Self>) -> Div {
        let id = post.id;
        let busy = self.work.is_some();
        let liked = post.stats.liked;
        let comments = post.clone();
        let repost = post.clone();
        let muted = rgb(self.palette.muted);
        let likes = ui::reaction_count(post.stats.likes);
        let forwards = ui::reaction_count(post.stats.forwards);
        let replies = ui::reaction_count(post.stats.comments);
        let comments_open = self
            .comments
            .as_ref()
            .is_some_and(|comments| comments.post == id);
        let like_label = if liked { "已点赞" } else { "点赞" };
        let comment_label = if !detail && comments_open {
            "收起评论"
        } else if !detail && post.comments_closed {
            "评论已关闭"
        } else if detail {
            "定位评论"
        } else {
            "评论"
        };
        flow()
            .gap_x_1()
            .font_features(ui::tabular_numbers())
            .child(
                ui::chip("dynamic-like", likes.clone(), liked, self.palette)
                    .icon(Icon::new(IconName::ThumbsUp).size(px(15.)))
                    .when(!liked, |button| button.text_color(muted))
                    .toggled(liked)
                    .disabled(busy)
                    .tooltip(like_label)
                    .accessibility_label(format!("{like_label} {likes}"))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.post_action(id, DynamicAction::Like(!liked), window, cx);
                    })),
            )
            .child(
                Button::new("dynamic-repost")
                    .ghost()
                    .small()
                    .text_color(muted)
                    .icon(Icon::new(IconName::Repeat2).size(px(15.)))
                    .disabled(busy)
                    .label(forwards.clone())
                    .tooltip("转发")
                    .accessibility_label(format!("转发 {forwards}"))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.open_editor(ComposeMode::Repost((&repost).into()), window, cx);
                    })),
            )
            .child(
                Button::new("dynamic-comments")
                    .ghost()
                    .small()
                    .text_color(muted)
                    .icon(Icon::new(IconName::MessageCircle).size(px(15.)))
                    .disabled(!detail && post.comment_subject.is_none())
                    .when(!detail, |button| button.aria_expanded(comments_open))
                    .label(replies.clone())
                    .tooltip(comment_label)
                    .accessibility_label(format!("{comment_label} {replies}"))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if detail {
                            view.show_discussion_comments(window, cx);
                        } else {
                            view.toggle_comments(&comments, window, cx);
                        }
                    })),
            )
            .when(!detail, |row| {
                row.child(
                    div()
                        .id("dynamic-footer-space")
                        .flex_1()
                        .h(px(24.))
                        .cursor_pointer()
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(DynamicsEvent::Open(Screen::Post(DetailTarget::Dynamic(id))))
                        })),
                )
                .child(
                    Button::new("dynamic-open-detail")
                        .ghost()
                        .small()
                        .text_xs()
                        .text_color(muted)
                        .label("详情")
                        .child(Icon::new(IconName::ChevronRight).size(px(13.)))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(DynamicsEvent::Open(Screen::Post(DetailTarget::Dynamic(id))))
                        })),
                )
            })
    }

    fn post_menu(&self, post: &Post, cx: &Context<Self>) -> Div {
        let id = post.id;
        let own = post.author.as_ref().is_some_and(|author| {
            self.signed_in()
                .is_some_and(|writer| writer.uid() == author.id)
        });
        let busy = self.work.is_some();
        let export = post.clone();
        let share = post.clone();
        let mut menu = flow()
            .pt_2()
            .border_t_1()
            .border_color(rgb(self.palette.border))
            .child(
                Button::new("dynamic-copy-link")
                    .ghost()
                    .icon(IconName::Link2)
                    .label("复制动态链接")
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.copy_link(&id.url(), window, cx)
                    })),
            )
            .child(
                Button::new("dynamic-share")
                    .ghost()
                    .icon(IconName::Send)
                    .label("分享至私信")
                    .disabled(busy)
                    .on_click(cx.listener(move |view, _, _, cx| view.share_post(&share, cx))),
            )
            .child(
                Button::new("dynamic-export")
                    .ghost()
                    .icon(IconName::ImageDown)
                    .label("保存为 PNG")
                    .disabled(busy)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.export_post(export.clone(), window, cx)
                    })),
            );
        if own {
            let pinned = post.pinned;
            let show_public = post.private;
            let edit = post.clone();
            menu = menu
                .child(
                    Button::new("dynamic-edit")
                        .ghost()
                        .label("编辑")
                        .disabled(busy)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.open_edit(edit.clone(), window, cx)
                        })),
                )
                .child(
                    Button::new("dynamic-pin")
                        .ghost()
                        .label(if pinned { "取消置顶" } else { "置顶" })
                        .disabled(busy || post.private && !pinned)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.post_action(id, DynamicAction::Pin(!pinned), window, cx)
                        })),
                )
                .child(
                    Button::new("dynamic-access")
                        .ghost()
                        .label(if show_public {
                            "设为所有人可见"
                        } else {
                            "设为仅自己可见"
                        })
                        .disabled(busy)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            let access = if show_public {
                                Access::Public
                            } else {
                                Access::Private
                            };
                            view.post_action(id, DynamicAction::Access(access), window, cx);
                        })),
                )
                .child(
                    Button::new("dynamic-check")
                        .ghost()
                        .label("检查可见性")
                        .disabled(self.visibility_check.is_some())
                        .on_click(cx.listener(move |view, _, _, cx| view.manual_check(id, cx))),
                )
                .child(
                    Button::new("dynamic-delete")
                        .ghost()
                        .label("删除")
                        .disabled(busy)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.confirm_delete(id, window, cx)
                        })),
                );
        } else if let Some(author) = &post.author {
            let uid = author.id;
            let name = author.name.clone();
            let reporter_target = author.clone();
            menu = menu
                .child(
                    Button::new("dynamic-report")
                        .ghost()
                        .icon(IconName::Flag)
                        .label("举报动态")
                        .disabled(busy)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.open_report(id, reporter_target.clone(), window, cx)
                        })),
                )
                .child(
                    Button::new("dynamic-block")
                        .ghost()
                        .label("屏蔽作者")
                        .disabled(busy)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.confirm_block(uid, &name, window, cx)
                        })),
                );
        }
        menu
    }
}

fn media_count(count: &str) -> String {
    count
        .parse()
        .map_or_else(|_| count.to_owned(), ui::abbreviated_count)
}

#[cfg(test)]
mod tests {
    use super::TOPICS;

    #[test]
    fn topic_tags_allow_internal_periods() {
        let tags: Vec<_> = TOPICS
            .find_iter("更新 #鸣潮4.0版本#、#鸣潮4.0版本. 和 #句末。")
            .map(|matched| matched.as_str())
            .collect();
        assert_eq!(tags, ["#鸣潮4.0版本#", "#鸣潮4.0版本", "#句末"]);
    }
}
