use super::*;
use crate::features::comments::Discussion;
use crate::kit::status::Notice;
use mobile_client::replies::Change;

impl Panel {
    pub(in crate::features::comments) fn apply(self, change: &Change) {
        self.thread.with(|thread| {
            if let Some(thread) = thread {
                thread.apply(change);
            }
        });
        self.rebuild();
    }

    pub(in crate::features::comments) fn phone_view(
        self,
        discussion: Discussion,
        login: impl Fn() + Copy + 'static,
    ) -> View {
        let close = move || discussion.close_replies();
        let offset = signal(if reduce_motion() { 0. } else { 72. });
        drop(request_animation_frame(move |_| offset.set(0.)));
        view()
            .size_full()
            .bg(rgb(BG))
            .rounded_t(px(10.))
            .overflow_hidden()
            .translate_y(move || px(offset.get()))
            .transition_transform()
            .duration(180.)
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .h(px(42.))
                    .flex_none()
                    .pl(px(14.))
                    .child(
                        label(
                            move || format!("{} 条回复", number(self.root.with(|r| r.reply_count))),
                            15.,
                            PRIMARY,
                        )
                        .flex_1(),
                    )
                    .child(self.button(
                        move || {
                            if self.sort.get() == Sort::Hot {
                                "按时间"
                            } else {
                                "按热度"
                            }
                        },
                        "切换已加载回复排序",
                        1,
                        close,
                    ))
                    .child(
                        crate::kit::controls::sized_icon_button(
                            self.shell.ui_ctx,
                            CLOSE,
                            "关闭回复",
                            40.,
                            move || self.focused(Focus::Tool(0)),
                            || false,
                            close,
                        )
                        .test_id("comment-thread-close"),
                    ),
            )
            .child(when(
                move || self.location.get() == Location::Missing,
                || label("未找到指定回复", 13., MUTED).mx(px(14.)),
            ))
            .child(
                list(
                    move || self.rows.with(Vec::len),
                    move |at| {
                        view().w_full().child(dynamic(move || {
                            let index = at.index();
                            let row = self.rows.with(|rows| rows.get(index).cloned())?;
                            let id = row.id;
                            Some(untracked(|| {
                                discussion
                                    .flat_row(
                                        &row,
                                        Some(self.root_id),
                                        self.location.get_untracked() == Location::Found(id),
                                        move || self.focused(Focus::Row(id)),
                                        move || {
                                            if let Some(row) = self.rows.with_untracked(|rows| {
                                                rows.iter().find(|r| r.id == id).cloned()
                                            }) {
                                                self.expand(row)
                                            }
                                        },
                                        login,
                                    )
                                    .test_id(&format!("reply-{index}"))
                            }))
                        }))
                    },
                )
                .element_ref(&self.list)
                .flex_1()
                .estimated_item_size(px(108.))
                .header(
                    view()
                        .child(dynamic(move || {
                            let row = self.root.get();
                            untracked(|| {
                                discussion.flat_row(
                                    &row,
                                    Some(self.root_id),
                                    false,
                                    move || self.focused(Focus::Root),
                                    move || self.expand(self.root.get_untracked()),
                                    login,
                                )
                            })
                        }))
                        .child(when(
                            move || self.previous.get().is_some(),
                            move || self.button("上一页", "读取之前的回复", 2, close),
                        )),
                )
                .footer(when(
                    move || {
                        self.next.get().is_some()
                            && !self.loading.get()
                            && self.error.get().is_none()
                    },
                    move || {
                        self.button(
                            move || {
                                if self.location.get() == Location::More {
                                    "继续定位"
                                } else {
                                    "更多回复"
                                }
                            },
                            "更多回复",
                            4,
                            close,
                        )
                    },
                )),
            )
            .child(when(self.loading, move || {
                Notice::Loading.inline(discussion.shell.ui_ctx, "正在加载回复…")
            }))
            .child(dynamic(move || {
                self.error.get().map(|e| {
                    Notice::Error.action(
                        discussion.shell.ui_ctx,
                        e,
                        "重试",
                        move || self.focused(Focus::Tool(3)),
                        move || self.tool(3, close),
                    )
                })
            }))
            .child(discussion.composer(Some(self.root_id), login))
            .child(dynamic(move || {
                self.expanded
                    .get()
                    .map(|full| self.full_text(full, close, true))
            }))
    }
}
