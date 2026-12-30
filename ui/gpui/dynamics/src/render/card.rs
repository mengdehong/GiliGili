use app_core::{
    dynamics::{
        Access, AttachmentKind, DetailTarget, DynamicAction, DynamicId, MediaKind, Post, Reservation,
        ReservationControl,
    },
    links::{LinkTarget, SpaceLink},
};
use gpui_kit::{
    App, ClickEvent, Context, Window, Div, FontWeight, Stateful,
    accesskit::Role,
    assets::IconName,
    base::TextSelection,
    component::{
        Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        menu::{PopupMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};

use ui_core::actions::OpenSpace;
use ui_kit::{
    gallery::{CardMenu, CardOverlay, VideoCardMenu, VideoCreator},
    ui,
};

use super::{AUTHOR_GAP, INLINE_COMMENTS_PADDING, flow, heading, photos::Photos};
use crate::{DynamicsEvent, DynamicsView, PostSnapshot, Screen, compose::ComposeMode, snapshot::CardContent};

const QUOTED_CARD_PADDING: f32 = 12.;
const QUOTED_CARD_BORDER: f32 = 1.;
const QUOTED_CARD_GROUP: &str = "dynamic-quoted-card";
const PREVIEW_GAP: f32 = 14.;
const POST_DRAG_THRESHOLD: f64 = 2.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Layout {
    Detail,
    Feed,
    Grid,
    Quote,
}

impl Layout {
    pub(super) fn pairs_media(self, has_text: bool, available: f32, content_scale: f32) -> bool {
        self == Self::Grid && has_text && available >= 480. * content_scale
    }
}

pub(super) fn preview_text_width(available: f32, width: f32, scale: f32) -> f32 {
    (available - width - PREVIEW_GAP * scale).max(1.)
}

pub(super) fn preview_row(text: Div, media: impl IntoElement, media_first: bool, scale: f32) -> Div {
    let row = div()
        .flex()
        .flex_auto()
        .items_stretch()
        .min_w_0()
        .gap(px(PREVIEW_GAP * scale));
    let text = text.flex_1();
    let row = if media_first {
        row.child(media).child(text)
    } else {
        row.child(text).child(media)
    };
    div().flex().flex_col().min_w_0().gap_2().child(row)
}

pub(super) fn preview_slot(minimum: f32, build: impl FnOnce(f32, f32) -> Div + 'static) -> Div {
    div().relative().flex_auto().min_w_0().min_h(px(minimum)).child(
        ui::deferred_content(move |bounds, _, _| {
            build(bounds.size.width.into(), bounds.size.height.into()).w_full()
        })
        .absolute()
        .inset_0(),
    )
}

fn video_slot(
    base: f32,
    scale: f32,
    attachment: impl FnOnce(f32) -> gpui_kit::AnyElement + 'static,
) -> Div {
    let minimum = base / ui::page::ATTACHMENT_ASPECT + video_inset(scale);
    preview_slot(minimum, move |width, height| {
        div().child(attachment(fitted_cover_width(base, height, width, scale)))
    })
}

fn video_inset(scale: f32) -> f32 {
    14. * scale + 2.
}

fn video_cover_width(
    layout: Layout,
    quoted: bool,
    content_width: f32,
    scale: f32,
    content_scale: f32,
) -> f32 {
    let base_width = ui::page::ATTACHMENT_WIDTH * scale;
    match layout {
        Layout::Quote => base_width,
        Layout::Grid => (content_width * 0.38).clamp(base_width, 256. * content_scale),
        Layout::Feed | Layout::Detail if quoted => {
            (content_width * 0.36).clamp(base_width, 220. * scale)
        }
        Layout::Feed | Layout::Detail => content_width.min(600. * scale),
    }
}

fn fitted_cover_width(base: f32, height: f32, width: f32, scale: f32) -> f32 {
    let available = (height - video_inset(scale) - 1.).max(0.);
    (available * ui::page::ATTACHMENT_ASPECT).min(width * 0.54).max(base)
}

impl DynamicsView {
    pub(super) fn post_card(
        &self,
        post: &PostSnapshot,
        detail: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = post.id;
        let width = self.post_body_width(detail);
        let snapshot = post.handle();
        let view = cx.weak_entity();
        let menu = CardMenu::new(None, move |menu, _, cx| {
            let Some(view) = view.upgrade() else { return menu };
            view.update(cx, |view, cx| view.post_menu(menu, &snapshot, cx))
        });
        let grid = self.feed_grid().is_some();
        let mut body = div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap_2()
            .when(grid, |body| body.flex_auto())
            .child(menu.clone().bind(self.post_content(post.content(), detail, width, cx)));
        if let Some(original) = post.quoted_content() {
            body = body.child(self.quoted_card(original, detail, width, cx));
        }
        if post.folded_ids.is_empty()
            && let Some(reason) = &post.folded
        {
            body = body.child(self.muted(reason.clone()));
        }
        body = body.child(self.post_actions(post, detail, cx).when(grid, |row| row.mt_auto()));
        if !detail && let Some(comments) = self.comments.as_ref().filter(|comments| comments.post == id)
        {
            body = body.child(
                div()
                    .w_full()
                    .min_w_0()
                    .rounded_md()
                    .border_1()
                    .border_color(self.palette.panel_border())
                    .bg(self.palette.surface_fill())
                    .p(ui::rem(INLINE_COMMENTS_PADDING))
                    .child(comments.view.clone()),
            );
        }
        self.section()
            .id(format!("dynamic-{}", id.0))
            .child(self.author_row(post, detail, menu.more(), cx))
            .child(body)
    }

    fn topic_chip(&self, id: DynamicId, topic: app_core::dynamics::Topic, cx: &Context<Self>) -> Button {
        Button::new(format!("dynamic-post-topic-{}-{}", id.0, topic.id))
            .self_start()
            .ghost()
            .small()
            .h(ui::rem(20.))
            .px_1p5()
            .rounded_full()
            .text_xs()
            .text_color(rgb(self.palette.accent))
            .bg(self.palette.accent_fill(0.08))
            .icon(IconName::Hash)
            .label(topic.name.clone())
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(DynamicsEvent::Open(Screen::Topic(topic.clone())));
            }))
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
        let border = palette.panel_border();
        let hover_border = border.blend(rgb(palette.ink).opacity(0.18));
        let inset = QUOTED_CARD_PADDING * self.scale + QUOTED_CARD_BORDER;
        let layout = if self.feed_grid().is_some() {
            Layout::Quote
        } else {
            self.content_layout(detail)
        };
        let show_topic = detail;
        div()
            .id("dynamic-original")
            .when(layout == Layout::Quote, |card| card.flex_auto())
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
            .bg(palette.subtle_fill().opacity(0.32))
            .cursor_pointer()
            .hover(move |card| card.border_color(hover_border))
            .focus_visible(move |card| card.border_color(rgb(palette.accent)))
            .on_click(open_post(target, cx))
            .child(self.quoted_header(original.post, show_topic, cx))
            .child(
                self.card_content(original, layout, true, (width - 2. * inset).max(1.), cx)
                    .when(layout == Layout::Quote, |content| content.flex_auto()),
            )
    }

    fn quoted_header(&self, post: &Post, show_topic: bool, cx: &Context<Self>) -> Div {
        let palette = self.palette;
        let muted = rgb(palette.muted);
        let ink = rgb(palette.ink);
        let author = post.author.as_ref();
        let topic = show_topic.then(|| post.topic.clone()).flatten();
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_x_1p5()
                    .gap_y_1()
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
                            .child(author.map_or_else(|| "原动态".into(), |author| author.name.clone()))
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
                            ui::caption(palette)
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .child(format!("· {}", post.published)),
                        )
                    })
                    .children(topic.map(|topic| self.topic_chip(post.id, topic, cx))),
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

    fn author_row(
        &self,
        post: &PostSnapshot,
        detail: bool,
        more: Stateful<Div>,
        cx: &Context<Self>,
    ) -> Div {
        let id = post.id;
        let palette = self.palette;
        let author = post.author.as_ref();
        let meta = [
            (!post.published.is_empty()).then_some(post.published.as_str()),
            post.published_action.as_deref(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        div()
            .flex()
            .when_else(meta.is_empty(), |row| row.items_center(), |row| row.items_start())
            .gap(ui::rem(AUTHOR_GAP))
            .child(
                div()
                    .id("dynamic-author-avatar")
                    .flex_none()
                    .when_some(author.map(|author| author.id), |row, uid| {
                        row.cursor_pointer().on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(DynamicsEvent::User(uid));
                        }))
                    })
                    .child(self.avatar(author)),
            )
            .child(
                div()
                    .id("dynamic-header-space")
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2. * self.scale))
                    .when(!detail, |spacer| {
                        spacer.cursor_pointer().on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(DynamicsEvent::Open(Screen::Post(DetailTarget::Dynamic(id))))
                        }))
                    })
                    .child(
                        flow()
                            .gap_x_1p5()
                            .gap_y_1()
                            .child(
                                div()
                                    .id("dynamic-author")
                                    .min_w_0()
                                    .truncate()
                                    .when_some(author.map(|author| author.id), |row, uid| {
                                        row.cursor_pointer()
                                            .hover(move |row| row.text_color(rgb(palette.accent)))
                                            .on_click(cx.listener(move |_, _, _, cx| {
                                                cx.stop_propagation();
                                                cx.emit(DynamicsEvent::User(uid));
                                            }))
                                    })
                                    .child(heading(
                                        author
                                            .map_or_else(|| "动态".into(), |author| author.name.clone()),
                                    )),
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
                            .when(detail, |row| {
                                row.children(
                                    post.topic.clone().map(|topic| self.topic_chip(id, topic, cx)),
                                )
                            }),
                    )
                    .when(!meta.is_empty(), |col| {
                        col.child(ui::caption(self.palette).text_xs().truncate().child(meta))
                    }),
            )
            .child(more)
    }

    fn content_layout(&self, detail: bool) -> Layout {
        if detail {
            Layout::Detail
        } else if self.feed_grid().is_some() {
            Layout::Grid
        } else {
            Layout::Feed
        }
    }

    pub(super) fn post_content(
        &self,
        card: CardContent<'_>,
        detail: bool,
        content_width: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = card.post.id;
        let grow = self.feed_grid().is_some() && card.post.original.is_none();
        self.card_content(card, self.content_layout(detail), false, content_width, cx)
            .when(grow, |body| body.flex_auto())
            .id(("dynamic-content", id.0.get()))
            .when(!detail, |body| body.cursor_pointer().on_click(open_post(id, cx)))
    }

    fn card_content(
        &self,
        card: CardContent<'_>,
        layout: Layout,
        quoted: bool,
        content_width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let post = card.post;
        let detail = layout == Layout::Detail;
        let quote = layout == Layout::Quote;
        let feed = matches!(layout, Layout::Feed | Layout::Grid);
        let scale = self.scale;
        let content_scale = if feed {
            scale * (content_width / (560. * scale)).sqrt().clamp(1., 1.25)
        } else if detail {
            scale * (content_width / (688. * scale)).sqrt().clamp(1., 1.4)
        } else {
            scale
        };
        let body_plan = (!post.body.is_empty()).then(|| card.body());
        let long = body_plan.is_some_and(|plan| plan.long);
        let id = post.id;
        let expanded = detail || (!quote && self.expanded.contains(&id));
        let open_full = post.full_text_in_opus;
        let palette = self.palette;
        let has_text = body_plan.is_some() || !post.title.is_empty();
        let preview = if expanded && layout == Layout::Grid {
            Layout::Feed
        } else {
            layout
        };
        let photos =
            Photos::layout(&post.pictures, preview, has_text, content_width, scale, content_scale);
        let media = self.prefs.filters.visible_media(post);
        let video_cover = photos.is_none()
            && media.is_some_and(|m| m.cover.is_some() && matches!(m.kind, MediaKind::Video { .. }));
        let side_video = video_cover && preview.pairs_media(has_text, content_width, content_scale);
        let fit_video = matches!(preview, Layout::Grid | Layout::Quote) && !has_text && video_cover;
        let video_width = video_cover_width(preview, quoted, content_width, scale, content_scale);
        let text_width = if side_video {
            preview_text_width(content_width, video_width, scale)
        } else {
            photos.map_or(content_width, |photos| photos.text_width(content_width, scale))
        };
        let fit_text = layout == Layout::Grid && !expanded && !open_full;
        let expand_button = || {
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
                }))
        };
        let mut content = div()
            .text_color(rgb(palette.ink))
            .flex()
            .flex_col()
            .min_w_0()
            .gap_2()
            .when(!post.title.is_empty(), |body| {
                body.child(
                    div()
                        .text_lg()
                        .when(quote, |title| title.text_sm().truncate())
                        .when(detail, |title| title.text_size(px(16. * content_scale)))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(post.title.clone()),
                )
            })
            .children(body_plan.map(|plan| {
                div()
                    .when(fit_text, |text| text.flex().flex_col().flex_auto().min_w_0())
                    .text_base()
                    .when(feed || detail, |text| {
                        text.text_size(px(super::body::FONT_SIZE * content_scale))
                    })
                    .line_height(px(if !fit_text && plan.has_large_emote() {
                        44.
                    } else {
                        super::body::LINE_HEIGHT
                    } * content_scale))
                    .when(quote, |text| text.line_clamp(3).text_ellipsis().overflow_hidden())
                    .when(!quote && !fit_text && (long || open_full) && !expanded, |text| {
                        text.line_clamp(5).text_ellipsis().overflow_hidden()
                    })
                    .child({
                        let body = self.rich_text(id, plan.clone(), cx);
                        if fit_text {
                            body.preview(px(text_width), content_scale, expand_button())
                        } else {
                            body
                        }
                    })
            }));
        if !quote && (open_full || (!detail && !fit_text && (long || expanded))) {
            content = content.child(expand_button());
        }
        let pair_attachments = photos.is_some_and(Photos::beside)
            && !quote
            && !media.is_some_and(|media| matches!(media.kind, MediaKind::Video { .. }));
        if let Some(photos) = photos.filter(|_| !pair_attachments) {
            content = photos.compose(content, &card, scale, palette);
        }
        if let Some(media) = media {
            let target = media.target.clone();
            let creator = media
                .owner
                .as_ref()
                .map(|author| VideoCreator { id: author.id, name: author.name.clone() });
            let link = target.as_ref().and_then(|url| LinkTarget::parse(url.as_str()));
            let video = link.as_ref().and_then(|target| {
                VideoCardMenu::from_link(target, &media.label, media.cover.as_deref(), creator)
            });
            let queued = match &link {
                Some(LinkTarget::Video(link))
                    if matches!(media.kind, MediaKind::Video { .. })
                        && self.video_listing().is_some() =>
                {
                    Some(link.clone())
                }
                _ => None,
            };
            let (video, later) = match video {
                Some(video) if matches!(media.kind, MediaKind::Video { .. }) => {
                    let video = if let Some(link) = queued.clone() {
                        video.on_play(cx.listener(move |view, _, _, cx| {
                            if !view.play_video(&link, cx) {
                                cx.emit(DynamicsEvent::Link(link.to_url()));
                            }
                        }))
                    } else {
                        video
                    };
                    let later = video.later(cx);
                    (Some(video), Some(later))
                }
                video => (video, None),
            };
            let (duration, video_stats, details) = match &media.kind {
                MediaKind::Video { duration, views, danmaku } => {
                    let views = views.as_deref().map(media_count);
                    let danmaku = danmaku.as_deref().map(media_count);
                    let details = [
                        views.as_ref().map(|count| format!("播放 {count}")),
                        danmaku.as_ref().map(|count| format!("弹幕 {count}")),
                    ]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" · ");
                    (*duration, Some((views, danmaku)), (!details.is_empty()).then_some(details))
                }
                MediaKind::GameShare | MediaKind::Attachment(AttachmentKind::Game) => {
                    (None, None, Some("游戏".into()))
                }
                MediaKind::Attachment(AttachmentKind::Product) => (None, None, Some("商品".into())),
                MediaKind::Attachment(_) | MediaKind::Other => (None, None, None),
            };
            let linked = target.is_some();
            let feed_video = (feed || detail) && matches!(media.kind, MediaKind::Video { .. });
            let stacked_video = !quoted
                && media.cover.is_some()
                && matches!(media.kind, MediaKind::Video { .. })
                && matches!(preview, Layout::Feed | Layout::Detail);
            let vertical_video = side_video || stacked_video;
            let palette = self.palette;
            let menu = CardMenu::managed(video, link.as_ref(), None);
            let opener = menu.as_ref().and_then(CardMenu::window_opener);
            let media_card = div()
                .id(format!("dynamic-media-{}", id.0))
                .when(later.is_some() || menu.is_some(), |card| card.group(CardOverlay::GROUP))
                .flex()
                .when_else(
                    vertical_video,
                    |card| {
                        card.flex_col().self_start().w(px(video_width)).max_w_full().when_else(
                            stacked_video,
                            |card| card.gap(ui::rem(8.)).p(ui::rem(8.)),
                            |card| card.flex_none().gap_1().p_1(),
                        )
                    },
                    |card| {
                        card.flex_wrap().items_center().min_h(ui::rem(70.)).p_2().when_else(
                            fit_video || feed_video,
                            |card| card.gap_x(ui::rem(14.)).gap_y(ui::rem(8.)),
                            |card| card.gap_3(),
                        )
                    },
                )
                .rounded_md()
                .border_1()
                .border_color(palette.panel_border())
                .bg(palette.subtle_fill().opacity(0.4))
                .when_some(target, |card, target| {
                    card.cursor_pointer()
                        .hover(move |card| card.border_color(rgb(palette.muted).opacity(0.55)))
                        .on_click(cx.listener(move |view, event, window, cx| {
                            cx.stop_propagation();
                            if opener
                                .as_ref()
                                .is_some_and(|opener| opener.handle_click(event, window, cx))
                            {
                                return;
                            }
                            if !queued.as_ref().is_some_and(|link| view.play_video(link, cx)) {
                                cx.emit(DynamicsEvent::Link(target.clone()));
                            }
                        }))
                });
            let cover = media.cover.as_ref().map(|url| {
                ui::page::attachment_cover(url, duration.map(ui::page::AttachmentBadge::Duration))
            });
            let has_cover = cover.is_some();
            let inline_menu = !vertical_video && matches!(media.kind, MediaKind::Video { .. });
            let (cover_action, inline_action) = match later {
                Some(later) if has_cover => (Some(later.overlay(scale)), None),
                Some(later) => (None, Some(later.inline_button())),
                None => (None, None),
            };
            let info = if stacked_video {
                let metrics = video_stats.and_then(|(views, danmaku)| {
                    if views.is_none() && danmaku.is_none() {
                        return None;
                    }
                    let row = div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(rgb(palette.muted))
                        .font_features(ui::tabular_numbers())
                        .children(views.as_ref().map(|count| {
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(Icon::new(IconName::Eye).size(ui::rem(13.)))
                                .child(count.clone())
                        }))
                        .when(views.is_some() && danmaku.is_some(), |row| row.child("·"))
                        .children(danmaku.map(|count| format!("弹幕 {count}")));
                    Some(row)
                });
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap_3()
                    .px_1()
                    .pr(ui::rem(24.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(14. * content_scale))
                            .line_height(px(20. * content_scale))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(media.label.clone()),
                    )
                    .children(metrics)
            } else {
                let caption = |text: String| div().text_xs().text_color(rgb(palette.muted)).child(text);
                let footer = match menu.as_ref().filter(|_| inline_menu) {
                    Some(menu) => {
                        let label = caption(details.unwrap_or_default());
                        let label = match inline_action {
                            Some(action) => div()
                                .flex()
                                .items_center()
                                .child(label.flex_1().min_w_0().truncate())
                                .child(action),
                            None => label,
                        };
                        Some(menu.metadata_row(label))
                    }
                    None => details.map(|text| caption(text).when(side_video, |text| text.truncate())),
                };
                div()
                    .flex()
                    .when_else(
                        vertical_video,
                        |row| row.px_1().pr(ui::rem(26.)),
                        |row| row.flex_1().flex_basis(ui::rem(120.)),
                    )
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
                                    .when(feed_video, |text| {
                                        text.text_size(px(14. * content_scale))
                                            .line_height(px(20. * content_scale))
                                    })
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(media.label.clone()),
                            )
                            .children(footer),
                    )
                    .when(linked && !matches!(media.kind, MediaKind::Video { .. }), |row| {
                        row.child(
                            Icon::new(IconName::ChevronRight)
                                .size(ui::rem(14.))
                                .text_color(rgb(palette.muted)),
                        )
                    })
            };
            let attachment = move |width: f32| {
                let media_card = media_card
                    .children(cover.map(|cover| {
                        cover
                            .when(vertical_video, |cover| cover.w_full())
                            .when((feed_video || fit_video) && !vertical_video, |cover| {
                                cover.w(px(width))
                            })
                            .children(cover_action)
                    }))
                    .child(info);
                match menu {
                    Some(menu) if inline_menu => menu.bind(media_card),
                    Some(menu) => menu.attach_on_hover(
                        media_card.when(!vertical_video, |card| {
                            card.pr(ui::rem(if has_cover { 26. } else { 48. }))
                        }),
                        CardOverlay::GROUP,
                    ),
                    None => media_card.into_any_element(),
                }
            };
            content = if side_video {
                preview_row(content, attachment(video_width), false, scale)
            } else if fit_video {
                content.child(video_slot(video_width, scale, attachment))
            } else {
                content.child(attachment(video_width))
            };
        }
        if let Some(photos) = photos.filter(|_| pair_attachments) {
            content = photos.compose(content, &card, scale, palette);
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
            .border_color(palette.panel_border())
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
                        palette.selection_ink()
                    } else {
                        palette.muted
                    }))
                    .when(active, |label| label.bg(palette.selection_fill()))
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
                button
                    .disabled(self.work.is_some())
                    .on_click(cx.listener(move |view, _, window, cx| {
                        cx.stop_propagation();
                        view.click_reservation(post, reservation.clone(), window, cx);
                    }))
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
        let likes = ui::abbreviated_count(post.stats.likes);
        let forwards = ui::abbreviated_count(post.stats.forwards);
        let replies = ui::abbreviated_count(post.stats.comments);
        let comments_open = self.comments.as_ref().is_some_and(|comments| comments.post == id);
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
                    .map(|button| ui::icons::motion::button(button, IconName::ThumbsUp))
                    .when(!liked, |button| button.pl_0().pr_1p5().text_color(muted))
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
                    .map(|button| ui::icons::motion::button(button, IconName::Repeat2))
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
                    .map(|button| ui::icons::motion::button(button, IconName::MessageCircle))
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
            .when(!post.folded_ids.is_empty(), |row| {
                let snapshot = post.handle();
                let label = post
                    .folded
                    .clone()
                    .unwrap_or_else(|| format!("展开 {} 条折叠动态", post.folded_ids.len()));
                row.child(
                    Button::new("dynamic-expand-folded")
                        .ghost()
                        .small()
                        .px_1()
                        .text_xs()
                        .text_color(muted)
                        .label(label)
                        .child(Icon::new(IconName::ChevronRight).size(ui::rem(12.)))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.open_folded(snapshot.folded_ids.clone(), cx)
                        })),
                )
            })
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
                        .pr_0()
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

    fn post_menu(&self, menu: PopupMenu, post: &std::rc::Rc<Post>, cx: &Context<Self>) -> PopupMenu {
        let id = post.id;
        let own = post
            .author
            .as_ref()
            .is_some_and(|author| self.signed_in().is_some_and(|writer| writer.uid() == author.id));
        let busy = self.work.is_some();
        let export = post.clone();
        let share = post.clone();
        let mut menu = menu
            .item(ui::feedback::copy_text_item("复制动态链接", id.url().to_string()))
            .item(
                PopupMenuItem::new("分享至私信")
                    .icon(IconName::Send)
                    .disabled(busy)
                    .on_click(cx.listener(move |view, _, _, cx| view.share_post(&share, cx))),
            )
            .item(
                PopupMenuItem::new("保存为 PNG")
                    .icon(IconName::ImageDown)
                    .disabled(busy)
                    .on_click(cx.listener(move |view, event: &gpui_kit::ClickEvent, window, cx| {
                        view.export_post(export.as_ref().clone(), event.modifiers().shift, window, cx)
                    })),
            );
        if own {
            let pinned = post.pinned;
            let show_public = post.private;
            let edit = post.clone();
            menu =
                menu.separator()
                    .item(PopupMenuItem::new("编辑").disabled(busy).on_click(
                        cx.listener(move |view, _, window, cx| view.open_edit(&edit, window, cx)),
                    ))
                    .item(
                        PopupMenuItem::new(if pinned { "取消置顶" } else { "置顶" })
                            .disabled(busy || post.private && !pinned)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.post_action(id, DynamicAction::Pin(!pinned), window, cx)
                            })),
                    )
                    .item(
                        PopupMenuItem::new(if show_public {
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
                    .item(
                        PopupMenuItem::new("检查可见性")
                            .disabled(self.visibility_check.is_some())
                            .on_click(cx.listener(move |view, _, _, cx| view.manual_check(id, cx))),
                    )
                    .item(PopupMenuItem::new("删除").disabled(busy).on_click(
                        cx.listener(move |view, _, window, cx| view.confirm_delete(id, window, cx)),
                    ));
        } else if let Some(author) = &post.author {
            let uid = author.id;
            let name = author.name.clone();
            let reporter_target = author.clone();
            menu = menu
                .separator()
                .item(
                    PopupMenuItem::new("举报动态")
                        .icon(IconName::Flag)
                        .disabled(busy)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.open_report(id, reporter_target.clone(), window, cx)
                        })),
                )
                .item(PopupMenuItem::new("屏蔽作者").disabled(busy).on_click(
                    cx.listener(move |view, _, window, cx| view.confirm_block(uid, &name, window, cx)),
                ));
        }
        menu
    }
}

fn open_post(
    target: DynamicId,
    cx: &Context<DynamicsView>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |_, event, window, cx| {
        if let ClickEvent::Mouse(mouse) = event
            && ((mouse.up.position - mouse.down.position).magnitude() > POST_DRAG_THRESHOLD
                || TextSelection::has_selection(window, cx))
        {
            return;
        }
        cx.emit(DynamicsEvent::Open(Screen::Post(DetailTarget::Dynamic(target))));
    })
}

fn media_count(count: &str) -> String {
    count.parse().map_or_else(|_| count.to_owned(), ui::abbreviated_count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_cover_scales_larger_in_single_column_feeds_and_stays_compact_in_quotes() {
        assert_eq!(
            video_cover_width(Layout::Quote, true, 682., 1., 1.),
            ui::page::ATTACHMENT_WIDTH
        );
        assert_eq!(video_cover_width(Layout::Feed, true, 682., 1., 1.), 220.);
        assert_eq!(video_cover_width(Layout::Feed, false, 420., 1., 1.), 420.);
        assert_eq!(video_cover_width(Layout::Feed, false, 610., 1., 1.), 600.);
        assert_eq!(video_cover_width(Layout::Feed, false, 960., 1., 1.25), 600.);
        assert_eq!(video_cover_width(Layout::Detail, false, 688., 1., 1.), 600.);
        assert_eq!(video_cover_width(Layout::Grid, false, 800., 1., 1.), 256.);
    }

    #[test]
    fn video_cover_uses_only_the_extra_space_and_leaves_room_for_the_title() {
        let base = 228.;
        assert_eq!(fitted_cover_width(base, 130., 600., 1.), base);
        let grown = fitted_cover_width(base, 190., 600., 1.);
        assert!(grown > base && grown / ui::page::ATTACHMENT_ASPECT + 16. <= 190.);
        assert_eq!(fitted_cover_width(base, 560., 600., 1.), 324.);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn resizing_stretched_previews_uses_the_current_row_on_every_frame() -> Result<(), &'static str> {
        use gpui_kit::{TestAppContext, TestDispatcher};
        struct Row {
            width: f32,
            height: f32,
        }
        impl Render for Row {
            fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                window.set_rem_size(ui::BASE_REM_SIZE);
                let base = self.width * 0.38;
                let cover = |width: f32| {
                    div()
                        .flex()
                        .items_center()
                        .p_2()
                        .border_1()
                        .debug_selector(|| "attachment".into())
                        .child(
                            div()
                                .w(px(width))
                                .aspect_ratio(ui::page::ATTACHMENT_ASPECT)
                                .debug_selector(|| "cover".into()),
                        )
                        .into_any_element()
                };
                let video = video_slot(base, 1., cover);
                div().child(
                    div()
                        .grid()
                        .debug_selector(|| "row".into())
                        .grid_cols(2)
                        .items_stretch()
                        .w(px(2. * self.width))
                        .child(div().flex().flex_col().min_w_0().child(video))
                        .child(div().h(px(self.height))),
                )
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (row, cx) = app.add_window_view(|_, _| Row { width: 620., height: 200. });
        cx.run_until_parked();
        for (width, height) in [
            (621., 200.),
            (620., 200.),
            (620., 164.),
            (622., 200.),
            (622., 80.),
            (621., 300.),
        ] {
            cx.update(|_, cx| {
                row.update(cx, |row, cx| {
                    row.width = width;
                    row.height = height;
                    cx.notify();
                })
            });
            cx.run_until_parked();
            let row = cx.debug_bounds("row").ok_or("row")?;
            let attachment = cx.debug_bounds("attachment").ok_or("attachment")?;
            assert!(attachment.bottom() <= row.bottom() + px(1.));
            let actual = cx.debug_bounds("cover").ok_or("cover")?.size.width;
            let expected = px(fitted_cover_width(width * 0.38, height, width, 1.));
            assert!(
                (actual - expected).abs() <= px(1.),
                "{width} x {height}: {actual:?} vs {expected:?}"
            );
        }
        Ok(())
    }
}
