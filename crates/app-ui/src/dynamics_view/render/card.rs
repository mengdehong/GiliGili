use std::{borrow::Cow, rc::Rc};

use app_core::{
    dynamics::{Access, DetailTarget, DynamicAction, Post, Segment},
    links::LinkTarget,
};
use gpui_kit::{
    Context, Div, FontWeight, HighlightStyle, InteractiveText, ObjectFit, Stateful, StyledText,
    assets::IconName,
    component::{
        Disableable, Selectable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    px, rgb,
};
use url::Url;

use crate::{
    gallery::{OpenGallery, Photo, VideoCardMenu, VideoCreator},
    ui,
};

use super::{flow, heading};
use crate::dynamics_view::{
    DynamicsEvent, DynamicsView, Screen,
    actions::{ReactionKind, segment_text},
    compose::ComposeMode,
};

enum TextAction {
    User(std::num::NonZeroU64),
    Topic(app_core::dynamics::Topic),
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
            .pl(px(44.))
            .child(self.post_content(post, detail, cx));
        if let Some(original) = &post.original {
            let target = original.id;
            body = body.child(
                div()
                    .id("dynamic-original")
                    .pl(px(12.))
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
                    .child(self.post_content(original, detail, cx)),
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
        if self.menu == Some(id) {
            body = body.child(self.post_menu(post, cx));
        }
        self.section()
            .id(format!("dynamic-{}", id.0))
            .child(self.author_row(post, cx))
            .child(body)
    }

    fn author_row(&self, post: &Post, cx: &Context<Self>) -> Div {
        let author = post.author.as_ref();
        flow()
            .child(
                div()
                    .id("dynamic-author")
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .when_some(author.map(|author| author.id), |row, uid| {
                        row.cursor_pointer()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(DynamicsEvent::User(uid));
                            }))
                    })
                    .child(self.avatar(author))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(heading(
                                author.map_or_else(|| "动态".into(), |author| author.name.clone()),
                            ))
                            .children(
                                (!post.published.is_empty())
                                    .then(|| self.muted(post.published.clone())),
                            ),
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
    }

    pub(super) fn post_content(&self, post: &Post, detail: bool, cx: &Context<Self>) -> Div {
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
                    .label(format!("#{}#", topic.name))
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
            let available = (self.width.min(768.) - 92.).clamp(80., 520.);
            let columns = match count {
                1 => 1,
                2 | 4 => 2,
                _ => 3,
            };
            let cell = (available - 4. * (columns - 1) as f32) / columns as f32;
            let photos = Rc::new(post.pictures.iter().map(Photo::from).collect::<Vec<_>>());
            let pictures = div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .max_w_full()
                .w(px(available))
                .children(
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
                                    let (width, height, fit) = if count == 1 {
                                        let aspect = if picture.width > 0 && picture.height > 0 {
                                            picture.width as f32 / picture.height as f32
                                        } else {
                                            4. / 3.
                                        };
                                        let width = available.min(360.).min(280. * aspect);
                                        (width, width / aspect, ObjectFit::Contain)
                                    } else {
                                        (cell, cell, ObjectFit::Cover)
                                    };
                                    Button::new(format!("dynamic-image-{}-{index}", id.0))
                                        .ghost()
                                        .p_0()
                                        .w(px(width))
                                        .h(px(height))
                                        .flex_none()
                                        .accessibility_label(format!("查看图片 {}", index + 1))
                                        .child(ui::cover(Some(&picture.url), fit))
                                        .on_click(move |_, window, cx| {
                                            OpenGallery {
                                                photos: photos.as_ref().clone(),
                                                index,
                                            }
                                            .open(window, cx);
                                        })
                                }))
                        }),
                );
            content = content.child(pictures);
        }
        if let Some(media) = &post.media {
            let link = media.url.clone();
            let creator = media.owner.as_ref().map(|author| VideoCreator {
                id: author.id,
                name: author.name.clone(),
            });
            let video = link
                .as_ref()
                .and_then(|link| LinkTarget::parse(link.as_str()))
                .and_then(|target| {
                    VideoCardMenu::from_link(&target, &media.label, media.cover.as_deref(), creator)
                });
            let card = div()
                .id(format!("dynamic-media-{}", id.0))
                .flex()
                .items_center()
                .gap_3()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(rgb(self.palette.border))
                .when_some(link, |card, link| {
                    card.cursor_pointer()
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(DynamicsEvent::Link(link.clone()));
                        }))
                })
                .children(media.cover.as_ref().map(|cover| {
                    div()
                        .w(px(120.))
                        .h(px(72.))
                        .flex_none()
                        .overflow_hidden()
                        .rounded_md()
                        .child(ui::cover(Some(cover), ObjectFit::Cover))
                }))
                .child(div().min_w_0().line_clamp(2).child(media.label.clone()));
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
        if post.reservation.is_some() {
            content = content.child(self.muted("直播预约"));
        }
        content
    }

    fn rich_text(&self, post: &Post, cx: &Context<Self>) -> InteractiveText {
        let mut text = String::new();
        let mut ranges = Vec::new();
        let mut actions = Vec::new();
        for segment in &post.body {
            let start = text.len();
            let label: Cow<'_, str> = segment_text(segment);
            text.push_str(&label);
            if text.len() == start {
                continue;
            }
            let action = match segment {
                Segment::Mention(person) => Some(TextAction::User(person.id)),
                Segment::Topic(topic) => Some(TextAction::Topic(topic.clone())),
                Segment::Link { url, .. } => Some(TextAction::Link(url.clone())),
                Segment::Emoji { token, .. } if self.emote_hints => {
                    Some(TextAction::Emoji(token.clone()))
                }
                _ => None,
            };
            if let Some(action) = action {
                ranges.push(start..text.len());
                actions.push(action);
            }
        }
        let highlights = ranges.iter().cloned().map(|range| {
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
        flow()
            .child(
                Button::new("dynamic-like")
                    .ghost()
                    .selected(liked)
                    .disabled(busy)
                    .label(format!(
                        "{} {}",
                        if liked { "已点赞" } else { "点赞" },
                        post.stats.likes
                    ))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.post_action(id, DynamicAction::Like(!liked), cx);
                    })),
            )
            .child(
                Button::new("dynamic-repost")
                    .ghost()
                    .disabled(busy)
                    .label(format!("转发 {}", post.stats.forwards))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.open_editor(ComposeMode::Repost((&repost).into()), window, cx);
                    })),
            )
            .child(
                Button::new("dynamic-comments")
                    .ghost()
                    .disabled(post.comment_subject.is_none())
                    .label(format!(
                        "{} {}",
                        if post.comments_closed {
                            "评论已关闭"
                        } else {
                            "评论"
                        },
                        post.stats.comments
                    ))
                    .on_click(cx.listener(move |view, _, _, cx| view.comments(&comments, cx))),
            )
            .when(!detail, |row| {
                row.child(
                    Button::new("dynamic-open-detail")
                        .ghost()
                        .label("详情")
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(DynamicsEvent::Open(Screen::Post(DetailTarget::Dynamic(id))))
                        })),
                )
            })
            .when(detail, |row| {
                row.children([ReactionKind::Likes, ReactionKind::Reposts].map(|kind| {
                    Button::new(kind.label())
                        .ghost()
                        .label(kind.label())
                        .on_click(
                            cx.listener(move |view, _, _, cx| view.open_reactions(id, kind, cx)),
                        )
                }))
            })
            .child(
                Button::new("dynamic-more")
                    .ghost()
                    .icon(IconName::Ellipsis)
                    .label("更多")
                    .selected(self.menu == Some(id))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.menu = (view.menu != Some(id)).then_some(id);
                        cx.notify();
                    })),
            )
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
                    .label("复制动态链接")
                    .on_click(cx.listener(move |view, _, _, cx| view.copy_link(&id.url(), cx))),
            )
            .child(
                Button::new("dynamic-share")
                    .ghost()
                    .label("分享至私信")
                    .disabled(busy)
                    .on_click(cx.listener(move |view, _, _, cx| view.share_post(&share, cx))),
            )
            .child(
                Button::new("dynamic-export")
                    .ghost()
                    .label("保存为 PNG")
                    .disabled(busy)
                    .on_click(
                        cx.listener(move |view, _, _, cx| view.export_post(export.clone(), cx)),
                    ),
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
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.post_action(id, DynamicAction::Pin(!pinned), cx)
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
                        .on_click(cx.listener(move |view, _, _, cx| {
                            let access = if show_public {
                                Access::Public
                            } else {
                                Access::Private
                            };
                            view.post_action(id, DynamicAction::Access(access), cx);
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
