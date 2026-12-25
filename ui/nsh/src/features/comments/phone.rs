use crate::kit::status::Notice;
mod composer;
#[cfg(test)]
pub(super) mod tests;
pub(super) use composer::Controls;

use super::replies::{Action, Panel};
use super::*;
use app_core::comments::Vote;
use mobile_client::replies::Edit;
use std::time::{SystemTime, UNIX_EPOCH};

const DOWN: &str = include_str!("../../../../../assets/icons/iconoir/thumbs-down.svg");
const LIKED: &str = include_str!("../../../../../assets/icons/iconoir/thumbs-up-solid.svg");

fn relative(posted: u64, now: u64) -> String {
    if posted == 0 {
        return String::new();
    }
    match now.saturating_sub(posted) {
        0..60 => "刚刚".into(),
        n @ 60..3600 => format!("{}分钟前", n / 60),
        n @ 3600..86400 => format!("{}小时前", n / 3600),
        n @ 86400..604800 => format!("{}天前", n / 86400),
        _ => prose::posted(posted),
    }
}

impl Discussion {
    pub(in crate::features) fn phone_replies(
        self,
        list: ElementRef,
        login: impl Fn() + Copy + 'static,
    ) -> impl IntoElement {
        self.layer(list, true, login)
    }

    pub(in crate::features) fn phone_view(
        self,
        panel: ElementRef,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        press: impl Fn(usize) + Copy + 'static,
        login: impl Fn() + Copy + 'static,
    ) -> View {
        self.with_content(panel, focused, press, login, (0, |_| view()), |list| list)
    }

    pub(in crate::features) fn with_content(
        self,
        panel: ElementRef,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        press: impl Fn(usize) + Copy + 'static,
        login: impl Fn() + Copy + 'static,
        (count, prefix): (usize, impl Fn(usize) -> View + Copy + 'static),
        attach: impl FnOnce(List) -> List,
    ) -> View {
        self.phone.panel.replace(panel);
        view()
            .flex_1()
            .min_h_0()
            .child(self.status())
            .child(
                attach(
                    self.prefixed_list(panel, count, prefix, move |row, index, pinned| {
                        self.flat_row(
                            &row,
                            None,
                            pinned,
                            move || {
                                !self.in_replies()
                                    && kit::focus::shows_focus(self.shell.policy(), focused(index))
                            },
                            move || press(index),
                            login,
                        )
                        .test_id(&format!("comment-{index}"))
                    }),
                )
                .element_ref(&panel)
                .min_h_0()
                .overflow_hidden()
                .flex_1()
                .estimated_item_size(px(154.)),
            )
            .child(self.continuation(focused))
            .child(when(self.loading, move || {
                Notice::Loading.inline(self.shell.ui_ctx, "正在加载评论…")
            }))
            .child(when(self.failed, move || {
                Notice::Error.action(
                    self.shell.ui_ctx,
                    self.error.get(),
                    "重试",
                    move || focused(0),
                    move || self.retry(),
                )
            }))
            .child(when(
                move || {
                    !self.loading.get()
                        && !self.failed.get()
                        && !self.paused.get()
                        && self.rows.with(Vec::is_empty)
                },
                move || Notice::Empty.inline(self.shell.ui_ctx, "暂无评论"),
            ))
            .child(when(
                move || self.inline(panel).is_none(),
                move || self.composer(None, login),
            ))
            .child(self.reply_editor(panel))
    }

    pub(super) fn flat_row(
        self,
        row: &Comment,
        panel: Option<Panel>,
        pinned: bool,
        focused: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + Copy + 'static,
        login: impl Fn() + Copy + 'static,
    ) -> View {
        let id = row.id;
        let root = panel.map(|p| p.root_id);
        let child = root.is_some_and(|root| root != id);
        let writable = panel.is_none_or(Panel::writable);
        let ctx = self.shell.ui_ctx;
        let scale = tokens::TypeScale::for_distance(ctx.get_untracked().distance);
        let body = scale.body.max(15.);
        let meta_size = if self.shell.tv {
            scale.meta
        } else {
            scale.meta.min(12.)
        };
        let action = move |node, target| {
            if let Some(panel) = panel {
                kit::focus::focus_ring_only(
                    node,
                    ctx,
                    move || panel.action_focused(id, target),
                    tokens::radius::SM,
                )
            } else {
                node
            }
        };
        let vote = row.vote;
        let likes = row.likes;
        let author = row.author.name.clone();
        let up = row.author.id.is_some() && row.author.id == self.topic.and_then(Topic::owner);
        let posted = relative(
            row.posted_at,
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        );
        let posted = match row
            .ip_location
            .as_deref()
            .map(str::trim)
            .filter(|ip| !ip.is_empty())
        {
            Some(ip) if posted.is_empty() => ip.to_owned(),
            Some(ip) => format!("{posted} · {ip}"),
            None => posted,
        };
        let lines = if root == Some(id) { 0 } else { self.lines() };
        let folded = row.folded;
        let line_height = body * 1.45;
        let expandable = signal(lines > 0 && self.folded(row));
        let expanded = signal(false);
        let photos = if row.folded {
            vec![]
        } else {
            prose::pictures(row)
        };
        let meta = [
            pinned.then_some(if child {
                "指定回复"
            } else {
                "指定评论"
            }),
            row.pin.is_some().then_some("置顶"),
            row.author_liked.then_some("UP 主觉得很赞"),
            row.commercial.then_some("推广"),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let my_reply = root.is_none() && self.my_reply(id).is_some();
        let preview = root.is_none()
            && (my_reply
                || row.reply_count > 0
                || (pinned && self.anchor.get().is_some_and(|a| a.id != id)));
        view()
            .w_full()
            .px(px(14.))
            .pt(px(13.))
            .flex_row()
            .gap(px(10.))
            .bg(move || {
                if focused() {
                    tokens::FOCUS_FILL.rgba()
                } else {
                    transparent()
                }
            })
            .child(view().on_press(press).child(rich::avatar(
                row.author.avatar.as_deref(),
                if child { body * 1.8 } else { body * 2.15 },
            )))
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .child(
                        view()
                            .gap(px(3.))
                            .active(|s| s.opacity(0.7))
                            .role(AccessibilityRole::Button)
                            .label(format!("{}，{}", author, comment_label(row)))
                            .on_press(press)
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        label(author.clone(), scale.label, tokens::INK)
                                            .font_weight(FontWeight::MEDIUM)
                                            .min_w_0()
                                            .flex_shrink(1.),
                                    )
                                    .child(up.then(|| {
                                        view()
                                            .rounded(px(3.))
                                            .px(px(3.))
                                            .bg(ACCENT.rgba().opacity(0.14))
                                            .child(label("UP", scale.badge, ACCENT))
                                    })),
                            )
                            .child((!posted.is_empty()).then(|| label(posted, meta_size, MUTED)))
                            .child((!meta.is_empty()).then(|| label(meta, meta_size, ACCENT))),
                    )
                    .child(panel.and_then(|p| p.quote(row)))
                    .child(
                        view().pt(px(8.)).on_press(press).child(
                            self.links
                                .comment_text(row, body)
                                .text_color(tokens::INK)
                                .line_height(px(line_height))
                                .when(!folded && lines > 0, |text| {
                                    text.on_layout(move |bounds: &Bounds<Points>| {
                                        if !expanded.get_untracked() {
                                            expandable.set(
                                                bounds.size.height.0 + 1.
                                                    >= line_height * lines as f32,
                                            );
                                        }
                                    })
                                })
                                .number_of_lines(move || if expanded.get() { 0 } else { lines }),
                        ),
                    )
                    .child(when(expandable, move || {
                        view()
                            .test_id(&format!("comment-expand-{id}"))
                            .role(AccessibilityRole::Button)
                            .h(px(32.))
                            .justify_center()
                            .on_press(move || {
                                if folded {
                                    press()
                                } else {
                                    expanded.update(|v| *v = !*v)
                                }
                            })
                            .child(label(
                                move || {
                                    if expanded.get() {
                                        "收起"
                                    } else {
                                        "展开全文"
                                    }
                                },
                                scale.label,
                                ACCENT,
                            ))
                    }))
                    .child(
                        (!photos.is_empty())
                            .then(|| self.links.gallery_grid(&photos, 76.).my(px(9.))),
                    )
                    .child((!writable).then(|| {
                        label(format!("{} 赞", number(likes)), meta_size, MUTED).my(px(7.))
                    }))
                    .child(writable.then(|| {
                        view()
                            .flex_row()
                            .items_center()
                            .children(
                                [
                                    (
                                        Vote::Like,
                                        if vote == Vote::Like { LIKED } else { THUMB },
                                        "赞",
                                        "like",
                                    ),
                                    (Vote::Dislike, DOWN, "踩", "dislike"),
                                ]
                                .map(
                                    move |(button, glyph, title, kind)| {
                                        let selected = vote == button;
                                        let tint = if selected { ACCENT } else { MUTED };
                                        action(
                                            view()
                                                .test_id(&format!("comment-{kind}-{id}"))
                                                .h(px(40.))
                                                .min_w(px(40.))
                                                .pr(px(20.))
                                                .flex_row()
                                                .items_center()
                                                .gap(px(4.))
                                                .role(AccessibilityRole::Button)
                                                .label(if selected {
                                                    format!("取消{title}")
                                                } else {
                                                    title.to_owned()
                                                })
                                                .accessibility_state(move || selection(selected))
                                                .on_press(move || {
                                                    self.write(
                                                        Edit::Vote {
                                                            id,
                                                            previous: vote,
                                                            button,
                                                        },
                                                        None,
                                                        login,
                                                    )
                                                })
                                                .child(icon(glyph, 16., move || tint.rgba()))
                                                .child((button == Vote::Like && likes > 0).then(
                                                    || label(number(likes), meta_size, tint),
                                                )),
                                            if button == Vote::Like {
                                                Action::Like
                                            } else {
                                                Action::Dislike
                                            },
                                        )
                                    },
                                ),
                            )
                            .child(action(
                                view()
                                    .test_id(&format!("comment-reply-{id}"))
                                    .h(px(40.))
                                    .min_w(px(48.))
                                    .justify_center()
                                    .role(AccessibilityRole::Button)
                                    .label("回复")
                                    .on_press(move || self.reply(root, id, author.clone(), login))
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(icon(CHAT, 16., || MUTED.rgba())),
                                Action::Reply,
                            ))
                            .child(view().flex_1())
                            .child({
                                let uid = row.author.id;
                                let name = row.author.name.clone();
                                let title = if preview {
                                    "查看回复"
                                } else {
                                    "查看全文"
                                };
                                view()
                                    .test_id(&format!("comment-more-{id}"))
                                    .size(px(40.))
                                    .items_center()
                                    .justify_center()
                                    .role(AccessibilityRole::Button)
                                    .label("更多操作")
                                    .on_press(move || {
                                        self.links.content_menu(
                                            &[],
                                            uid.map(|uid| (uid, name.as_str())),
                                            &photos,
                                            Some((title, std::rc::Rc::new(press))),
                                        );
                                    })
                                    .child(icon(MORE_HORIZ, 19., || MUTED.rgba()))
                            })
                    }))
                    .child(preview.then(|| {
                        view()
                            .test_id(&format!("comment-thread-{id}"))
                            .mt(px(6.))
                            .px(px(10.))
                            .py(px(8.))
                            .rounded(px(8.))
                            .bg(tokens::hairline)
                            .gap(px(6.))
                            .active(|s| s.opacity(0.7))
                            .role(AccessibilityRole::Button)
                            .label("查看回复")
                            .on_press(press)
                            .children(row.previews.iter().take(2).map(|r| {
                                self.links
                                    .reply_preview(&r.author, &r.message, &r.emotes, 13.)
                                    .text_color(tokens::INK)
                                    .line_height(px(18.5))
                                    .number_of_lines(2)
                            }))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .child(label(
                                        if my_reply {
                                            "定位我的回复".into()
                                        } else if row.reply_count == 0 {
                                            "定位指定回复".into()
                                        } else if row.previews.is_empty() {
                                            format!("查看 {} 条回复", number(row.reply_count))
                                        } else {
                                            format!("共 {} 条回复", number(row.reply_count))
                                        },
                                        13.,
                                        ACCENT,
                                    ))
                                    .child(icon(CHEVRON_RIGHT, 14., || ACCENT.rgba())),
                            )
                    }))
                    .child(
                        view()
                            .h(move || px(1. / pixel_ratio().max(1.)))
                            .mt(px(12.))
                            .bg(tokens::BORDER),
                    ),
            )
    }
}
