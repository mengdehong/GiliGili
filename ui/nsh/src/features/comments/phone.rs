use crate::kit::status::Notice;
mod composer;
#[cfg(test)]
mod tests;
pub(super) use composer::Controls;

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
        login: impl Fn() + Copy + 'static,
    ) -> impl IntoElement {
        self.layer(move |panel| panel.phone_view(self, login))
    }

    pub(in crate::features) fn phone_view(
        self,
        panel: ElementRef,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        press: impl Fn(usize) + Copy + 'static,
        login: impl Fn() + Copy + 'static,
    ) -> View {
        self.phone.panel.replace(panel);
        view()
            .flex_1()
            .min_h_0()
            .child(self.status())
            .child(
                list(
                    move || self.rows.with(Vec::len),
                    move |at| {
                        view().w_full().child(dynamic(move || {
                            let index = at.index();
                            let row = self.rows.with(|rows| rows.get(index).cloned())?;
                            let pinned = index == 0 && self.located.get() == Some(true);
                            Some(untracked(|| {
                                self.flat_row(
                                    &row,
                                    None,
                                    pinned,
                                    move || {
                                        kit::focus::shows_focus(self.shell.policy(), focused(index))
                                    },
                                    move || press(index),
                                    login,
                                )
                                .test_id(&format!("comment-{index}"))
                            }))
                        }))
                    },
                )
                .element_ref(&panel)
                .flex_1()
                .estimated_item_size(px(154.))
                .on_load_more(move || self.more()),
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
            .child(self.composer(None, login))
    }

    pub(super) fn flat_row(
        self,
        row: &Comment,
        root: Option<std::num::NonZeroU64>,
        pinned: bool,
        focused: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + Copy + 'static,
        login: impl Fn() + Copy + 'static,
    ) -> View {
        let id = row.id;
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
        let photos = if row.folded {
            vec![]
        } else {
            prose::pictures(row)
        };
        let meta = [
            pinned.then_some("指定评论"),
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
            .pt(px(12.))
            .flex_row()
            .gap(px(10.))
            .bg(move || {
                if focused() {
                    tokens::FOCUS_FILL.rgba()
                } else {
                    transparent()
                }
            })
            .child(
                view()
                    .on_press(press)
                    .child(rich::avatar(row.author.avatar.as_deref(), 32.)),
            )
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .child(
                        view()
                            .gap(px(5.))
                            .role(AccessibilityRole::Button)
                            .label(format!("{}，{}", author, comment_label(row)))
                            .on_press(press)
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        label(author.clone(), 13., 0xc1c6ce)
                                            .min_w_0()
                                            .flex_shrink(1.),
                                    )
                                    .child(up.then(|| {
                                        view()
                                            .rounded(px(3.))
                                            .px(px(3.))
                                            .bg(move || ACCENT.rgba().opacity(0.14))
                                            .child(label("UP", 11., ACCENT))
                                    }))
                                    .child(view().flex_1())
                                    .child(label(posted, 11., 0x9299a4).flex_none()),
                            )
                            .child((!meta.is_empty()).then(|| label(meta, 12., ACCENT)))
                            .child(
                                self.links
                                    .comment_text(row, 15.)
                                    .text_color(rgb(0xffffff))
                                    .line_height(px(21.75))
                                    .number_of_lines(self.lines()),
                            ),
                    )
                    .child((!photos.is_empty()).then(|| self.links.gallery_grid(&photos, 72.)))
                    .child(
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
                                        view()
                                            .test_id(&format!("comment-{kind}-{id}"))
                                            .h(px(40.))
                                            .min_w(px(48.))
                                            .pr(px(14.))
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
                                            .child(icon(glyph, 17., move || tint.rgba()))
                                            .child(
                                                (button == Vote::Like && likes > 0)
                                                    .then(|| label(number(likes), 12., tint)),
                                            )
                                    },
                                ),
                            )
                            .child(
                                view()
                                    .test_id(&format!("comment-reply-{id}"))
                                    .h(px(40.))
                                    .min_w(px(48.))
                                    .justify_center()
                                    .role(AccessibilityRole::Button)
                                    .label("回复")
                                    .on_press(move || self.reply(root, id, author.clone(), login))
                                    .child(label("回复", 13., MUTED)),
                            ),
                    )
                    .child(preview.then(|| {
                        view()
                            .test_id(&format!("comment-thread-{id}"))
                            .mb(px(10.))
                            .p(px(9.))
                            .gap(px(5.))
                            .rounded(px(5.))
                            .bg(rgb(0xffffff).opacity(0.04))
                            .role(AccessibilityRole::Button)
                            .label("查看回复")
                            .on_press(press)
                            .children(row.previews.iter().take(2).map(|r| {
                                let preview = if r.emotes.is_empty() {
                                    text(format!("{}：{}", r.author, r.message))
                                } else {
                                    let mut body = prose::Prose::preview(&r.message, &r.emotes);
                                    body.runs
                                        .insert(0, prose::Run::Text(format!("{}：", r.author)));
                                    self.links.prose(&body, 13.)
                                };
                                preview
                                    .text_color(rgb(0xc9cdd4))
                                    .text_size(px(13.))
                                    .line_height(px(19.))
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
                                        } else {
                                            format!("共 {} 条回复", number(row.reply_count))
                                        },
                                        13.,
                                        ACCENT,
                                    ))
                                    .child(icon(CHEVRON_RIGHT, 14., || ACCENT.rgba())),
                            )
                    }))
                    .child(view().h(px(0.5)).bg(rgb(0xffffff).opacity(0.06))),
            )
    }
}
