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
    pub(in crate::features) fn phone_title(self, video: &app_core::VideoDetail) -> String {
        self.total
            .get()
            .or_else(|| video.stats.as_ref().and_then(|s| s.replies))
            .map_or_else(|| "评论".into(), |n| format!("评论 {}", number(n)))
    }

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
            .child(
                view()
                    .h(px(36.))
                    .flex_none()
                    .px(px(14.))
                    .flex_row()
                    .items_center()
                    .child(
                        label(
                            move || {
                                if self.sort.get() == Sort::Hot {
                                    "热门评论"
                                } else {
                                    "最新评论"
                                }
                            },
                            14.,
                            PRIMARY,
                        )
                        .flex_1(),
                    )
                    .children([(Sort::Hot, "按热度"), (Sort::New, "按时间")].map(
                        move |(sort, title)| {
                            let active = move || self.sort.get() == sort;
                            view()
                                .h_full()
                                .px(px(7.))
                                .justify_center()
                                .role(AccessibilityRole::Button)
                                .label(title)
                                .test_id(if sort == Sort::Hot {
                                    "comment-sort-hot"
                                } else {
                                    "comment-sort-new"
                                })
                                .accessibility_state(move || selection(active()))
                                .on_press(move || {
                                    if !active() && !self.phone.busy.get_untracked() {
                                        self.toggle_sort(panel)
                                    }
                                })
                                .child(text(title).text_size(px(13.)).text_color(move || {
                                    rgb(if active() { PRIMARY } else { MUTED })
                                }))
                        },
                    )),
            )
            .child(when(
                move || self.located.get() == Some(false),
                || label("无法定位指定评论，以下为其他评论", 13., MUTED).mx(px(14.)),
            ))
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
                .on_load_more(move || self.load(true)),
            )
            .child(when(self.loading, || {
                view().p(px(12.)).child(label("正在加载评论…", 14., MUTED))
            }))
            .child(when(self.failed, move || {
                notice(self.error.get(), Some(("重试", move || self.retry())))
            }))
            .child(when(
                move || !self.loading.get() && !self.failed.get() && self.rows.with(Vec::is_empty),
                || view().p(px(16.)).child(label("暂无评论", 15., MUTED)),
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
        let body = if row.folded {
            "评论已折叠".into()
        } else {
            row.message.clone()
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
        let preview = root.is_none()
            && (row.reply_count > 0 || (pinned && self.anchor.get().is_some_and(|a| a.id != id)));
        view()
            .w_full()
            .px(px(14.))
            .pt(px(12.))
            .flex_row()
            .gap(px(10.))
            .bg(move || {
                if focused() {
                    rgb(tokens::FOCUS_FILL)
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
                            .label(format!("{}，{}", author, body))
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
                                            .bg(rgb(ACCENT).opacity(0.14))
                                            .child(label("UP", 11., ACCENT))
                                    }))
                                    .child(view().flex_1())
                                    .child(label(posted, 11., 0x9299a4).flex_none()),
                            )
                            .child((!meta.is_empty()).then(|| label(meta, 12., ACCENT)))
                            .child(
                                text(body)
                                    .text_color(rgb(0xffffff))
                                    .text_size(px(15.))
                                    .line_height(px(21.75))
                                    .number_of_lines(7),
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
                                            .child(icon(glyph, 17., move || rgb(tint)))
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
                                text(format!("{}：{}", r.author, r.message))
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
                                        if row.reply_count == 0 {
                                            "定位指定回复".into()
                                        } else {
                                            format!("共 {} 条回复", number(row.reply_count))
                                        },
                                        13.,
                                        ACCENT,
                                    ))
                                    .child(icon(CHEVRON_RIGHT, 14., || rgb(ACCENT))),
                            )
                    }))
                    .child(view().h(px(0.5)).bg(rgb(0xffffff).opacity(0.06))),
            )
    }
}
