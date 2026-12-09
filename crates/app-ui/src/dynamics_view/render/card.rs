use app_core::{
    dynamics::{
        Access, DetailTarget, DynamicAction, DynamicId, MediaKind, MediaTarget, Post, Reservation,
        ReservationControl,
    },
    links::{LinkTarget, SpaceLink},
};
use gpui_kit::{
    ClickEvent, Context, Div, FontWeight, ObjectFit, Stateful,
    accesskit::Role,
    assets::IconName,
    base::TextSelection,
    component::{
        Disableable, Icon, Selectable, Sizable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    px, rgb,
};

use crate::{
    OpenSpace,
    gallery::{OpenLightbox, PicturePresentation, VideoCardMenu, VideoCreator},
    ui,
};

use super::{AUTHOR_GAP, AVATAR_SIZE, INLINE_COMMENTS_PADDING, flow, heading};
use crate::dynamics_view::{
    DynamicsEvent, DynamicsView, PostSnapshot, Screen, compose::ComposeMode, snapshot::CardContent,
};

const QUOTED_CARD_PADDING: f32 = 12.;
const QUOTED_CARD_BORDER: f32 = 1.;
const QUOTED_CARD_GROUP: &str = "dynamic-quoted-card";
const QUOTED_CARD_DRAG_THRESHOLD: f64 = 2.;
const PHOTO_GAP: f32 = 4.;
const LANDSCAPE_PHOTO_MAX_HEIGHT: f32 = 480.;

impl DynamicsView {
    pub(super) fn post_card(
        &self,
        post: &PostSnapshot,
        detail: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = post.id;
        let width = self.post_body_width(detail);
        let mut body = div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap_2()
            .when(!detail, |body| body.pl(ui::rem(AVATAR_SIZE + AUTHOR_GAP)))
            .child(self.post_content(post.content(), detail, width, cx));
        if let Some(original) = post.quoted_content() {
            body = body.child(self.quoted_card(original, detail, width, cx));
        }
        if !post.folded_ids.is_empty() {
            let snapshot = post.handle();
            let label = post
                .folded
                .clone()
                .unwrap_or_else(|| format!("展开 {} 条折叠动态", post.folded_ids.len()));
            body = body.child(
                Button::new("dynamic-expand-folded")
                    .self_start()
                    .ghost()
                    .label(label)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.open_folded(snapshot.folded_ids.clone(), cx)
                    })),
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
                    .p(ui::rem(INLINE_COMMENTS_PADDING))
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

    fn quoted_card(
        &self,
        original: CardContent<'_>,
        detail: bool,
        width: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let target = original.post.id;
        let palette = self.palette;
        let border = rgb(palette.border);
        let hover_border = border.blend(rgb(palette.ink).opacity(0.18));
        let inset = QUOTED_CARD_PADDING * self.scale + QUOTED_CARD_BORDER;
        div()
            .id("dynamic-original")
            .group(QUOTED_CARD_GROUP)
            .role(Role::Group)
            .aria_label("原动态")
            .focusable()
            .tab_stop(true)
            .flex()
            .flex_col()
            .min_w_0()
            .gap_2()
            .p(ui::rem(QUOTED_CARD_PADDING))
            .rounded(px(6.))
            .border_1()
            .border_color(border)
            .bg(rgb(palette.hover).opacity(0.32))
            .cursor_pointer()
            .hover(move |card| card.border_color(hover_border))
            .focus_visible(move |card| card.border_color(rgb(palette.accent)))
            .on_click(cx.listener(move |_, event, window, cx| {
                if let ClickEvent::Mouse(mouse) = event
                    && ((mouse.up.position - mouse.down.position).magnitude()
                        > QUOTED_CARD_DRAG_THRESHOLD
                        || TextSelection::has_selection(window, cx))
                {
                    return;
                }
                cx.emit(DynamicsEvent::Open(Screen::Post(DetailTarget::Dynamic(
                    target,
                ))));
            }))
            .child(self.quoted_header(original.post))
            .child(self.post_content(original, detail, (width - 2. * inset).max(1.), cx))
    }

    fn quoted_header(&self, post: &Post) -> Div {
        let palette = self.palette;
        let muted = rgb(palette.muted);
        let ink = rgb(palette.ink);
        let author = post.author.as_ref();
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_1()
                    .text_sm()
                    .child(
                        div()
                            .size(ui::rem(18.))
                            .flex_none()
                            .rounded_full()
                            .overflow_hidden()
                            .child(ui::avatar(author.and_then(|author| author.avatar.as_ref()))),
                    )
                    .child(
                        div()
                            .id("dynamic-original-author")
                            .min_w_0()
                            .truncate()
                            .text_color(ink)
                            .font_weight(FontWeight::MEDIUM)
                            .child(
                                author
                                    .map_or_else(|| "原动态".into(), |author| author.name.clone()),
                            )
                            .when_some(author.map(|author| author.id), |name, uid| {
                                name.role(Role::Link)
                                    .focusable()
                                    .tab_stop(true)
                                    .cursor_pointer()
                                    .hover(move |name| name.text_color(rgb(palette.accent)))
                                    .focus_visible(move |name| {
                                        name.underline().text_color(rgb(palette.accent))
                                    })
                                    .on_click(move |_, window, cx| {
                                        cx.stop_propagation();
                                        window.dispatch_action(
                                            Box::new(OpenSpace(SpaceLink::home(uid))),
                                            cx,
                                        );
                                    })
                            }),
                    )
                    .when(!post.published.is_empty(), |identity| {
                        identity.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(muted)
                                .child(format!("· {}", post.published)),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(muted)
                    .group_hover(QUOTED_CARD_GROUP, move |hint| hint.text_color(ink))
                    .child("原动态")
                    .child(Icon::new(IconName::ChevronRight).size(ui::rem(12.))),
            )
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
                    .gap(ui::rem(AUTHOR_GAP))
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
                    .h(ui::rem(AVATAR_SIZE))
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
        card: CardContent<'_>,
        detail: bool,
        content_width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let post = card.post;
        let topic = post.topic.clone();
        let body_plan = (!post.body.is_empty()).then(|| card.body());
        let long = body_plan.is_some_and(|plan| plan.long);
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
                        cx.stop_propagation();
                        cx.emit(DynamicsEvent::Open(Screen::Topic(topic.clone())));
                    }))
            }))
            .children(body_plan.map(|plan| {
                div()
                    .text_base()
                    .line_height(ui::rem(22.))
                    .when(long && !expanded, |text| {
                        text.line_clamp(5).text_ellipsis().overflow_hidden()
                    })
                    .child(self.rich_text(id, plan.clone(), cx))
            }));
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
                        cx.stop_propagation();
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
            let gap = PHOTO_GAP * self.scale;
            let cell = ((content_width - gap * (columns - 1) as f32) / columns as f32).max(1.);
            let landscape_max_height = LANDSCAPE_PHOTO_MAX_HEIGHT * self.scale;
            let border = rgb(self.palette.border);
            let photos = card.pictures();
            let pictures = div().flex().flex_col().gap(px(gap)).w_full().children(
                photos.chunks(columns).enumerate().map(|(row, pictures)| {
                    div()
                        .flex()
                        .gap(px(gap))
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
                                                .h(px(natural_height.min(landscape_max_height)))
                                        } else {
                                            let width = content_width
                                                .min(360. * self.scale)
                                                .min(280. * self.scale * aspect);
                                            image.max_w_full().w(px(width)).h(px(width / aspect))
                                        }
                                    },
                                    |image| image.flex_1().h(px(cell)),
                                )
                                .accessibility_label(format!("查看图片 {}", index + 1))
                                .child(ui::cover(
                                    Some(&picture.url),
                                    if !single
                                        || (landscape && natural_height > landscape_max_height)
                                    {
                                        ObjectFit::Cover
                                    } else {
                                        ObjectFit::Contain
                                    },
                                ))
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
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
                .flex_wrap()
                .items_center()
                .gap_3()
                .min_h(ui::rem(70.))
                .px_2()
                .py_2()
                .rounded_md()
                .border_1()
                .border_color(rgb(palette.border))
                .bg(rgb(palette.hover).opacity(0.4))
                .when_some(target, |card, target| {
                    card.cursor_pointer()
                        .hover(move |card| card.border_color(rgb(palette.muted).opacity(0.55)))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            match &target {
                                MediaTarget::Content(url) => {
                                    cx.emit(DynamicsEvent::Link(url.clone()))
                                }
                                MediaTarget::Dynamic(id) => {
                                    cx.emit(DynamicsEvent::Open(Screen::Post(
                                        DetailTarget::Dynamic(*id),
                                    )));
                                }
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
                        .flex()
                        .flex_1()
                        .flex_basis(ui::rem(120.))
                        .min_w_0()
                        .items_center()
                        .gap_3()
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
                            |row| {
                                row.child(
                                    Icon::new(IconName::ChevronRight)
                                        .size(ui::rem(14.))
                                        .text_color(rgb(palette.muted)),
                                )
                            },
                        ),
                );
            content = content.child(VideoCardMenu::bind(card, video));
        }
        if let Some(vote) = post.vote {
            content = content.child(
                Button::new(format!("dynamic-open-vote-{}", id.0))
                    .self_start()
                    .outline()
                    .label("查看投票")
                    .on_click(cx.listener(move |view, _, _, cx| {
                        cx.stop_propagation();
                        view.open_vote(id, vote, cx);
                    })),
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
            .min_h(ui::rem(56.))
            .px_3()
            .py_2()
            .border_1()
            .border_color(rgb(palette.border))
            .accessibility_label(format!("{} · {label}", reservation.title))
            .child(Icon::new(IconName::Bell).size(ui::rem(16.)))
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
                button.on_click(cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(DynamicsEvent::Link(url.clone()));
                }))
            }
            ReservationControl::Toggle(..) => {
                let reservation = reservation.clone();
                button.disabled(self.work.is_some()).on_click(cx.listener(
                    move |view, _, window, cx| {
                        cx.stop_propagation();
                        view.click_reservation(post, reservation.clone(), window, cx);
                    },
                ))
            }
            ReservationControl::Unavailable(_) => button.disabled(true),
        }
    }

    fn post_actions(&self, post: &PostSnapshot, detail: bool, cx: &Context<Self>) -> Div {
        let id = post.id;
        let busy = self.work.is_some();
        let liked = post.stats.liked;
        let comments = post.handle();
        let repost = post.handle();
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
                    .icon(Icon::new(IconName::ThumbsUp).size(ui::rem(15.)))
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
                    .icon(Icon::new(IconName::Repeat2).size(ui::rem(15.)))
                    .disabled(busy)
                    .label(forwards.clone())
                    .tooltip("转发")
                    .accessibility_label(format!("转发 {forwards}"))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.open_editor(ComposeMode::Repost(repost.as_ref().into()), window, cx);
                    })),
            )
            .child(
                Button::new("dynamic-comments")
                    .ghost()
                    .small()
                    .text_color(muted)
                    .icon(Icon::new(IconName::MessageCircle).size(ui::rem(15.)))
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
                        .h(ui::rem(24.))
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
                        .child(Icon::new(IconName::ChevronRight).size(ui::rem(13.)))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(DynamicsEvent::Open(Screen::Post(DetailTarget::Dynamic(id))))
                        })),
                )
            })
    }

    fn post_menu(&self, post: &PostSnapshot, cx: &Context<Self>) -> Div {
        let id = post.id;
        let own = post.author.as_ref().is_some_and(|author| {
            self.signed_in()
                .is_some_and(|writer| writer.uid() == author.id)
        });
        let busy = self.work.is_some();
        let export = post.handle();
        let share = post.handle();
        let mut menu = flow()
            .pt_2()
            .border_t_1()
            .border_color(rgb(self.palette.border))
            .child(crate::ui::feedback::copy_button(
                format!("dynamic-copy-link-{}", id.0),
                "复制动态链接",
                id.url().to_string(),
                |button| button.ghost().icon(IconName::Link2),
            ))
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
                        view.export_post(export.as_ref().clone(), window, cx)
                    })),
            );
        if own {
            let pinned = post.pinned;
            let show_public = post.private;
            let edit = post.handle();
            menu = menu
                .child(
                    Button::new("dynamic-edit")
                        .ghost()
                        .label("编辑")
                        .disabled(busy)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.open_edit(&edit, window, cx)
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
