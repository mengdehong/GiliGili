use super::*;
use crate::kit::{
    controls::{pill_button, sized_icon_button},
    status::Notice,
};

impl Panel {
    fn press(self, focus: Focus) {
        self.shell.note_touch_input();
        self.focus.set(focus);
        self.activate(focus);
    }

    pub(in crate::features::comments) fn action_focused(
        self,
        id: NonZeroU64,
        action: Action,
    ) -> bool {
        self.focused(Focus::Action(id, action))
    }

    pub(in crate::features::comments) fn quote(self, row: &Comment) -> Option<View> {
        let id = row.id;
        if id == self.root_id || self.context.get_untracked().is_some() {
            return None;
        }
        let scale = tokens::TypeScale::for_distance(self.shell.policy_untracked().distance);
        let (title, preview) = self.with_parent(row, |parent| {
            let excerpt = if !parent.folded
                && parent.message.trim().is_empty()
                && !parent.pictures.is_empty()
            {
                "[图片]"
            } else {
                super::super::comment_label(parent)
            };
            let excerpt = excerpt.chars().take(96).collect::<String>();
            let preview = self.discussion.links.reply_preview(
                &parent.author.name,
                &excerpt,
                &parent.emotes,
                scale.meta,
            );
            (format!("{}：{excerpt}", parent.author.name), preview)
        })?;
        let focus = Focus::Action(id, Action::Context);
        Some(
            view()
                .test_id(&format!("reply-context-{id}"))
                .role(AccessibilityRole::Button)
                .label(format!("查看对话，{title}"))
                .disabled(move || {
                    self.loading.get() && !matches!(self.pending.get(), Request::Fill(..))
                })
                .on_press(move || self.press(focus))
                .flex_row()
                .items_center()
                .gap(px(6.))
                .min_h(px(32.))
                .px(px(6.))
                .my(px(4.))
                .rounded(px(tokens::radius::SM))
                .bg(move || {
                    if self.focused(focus) {
                        tokens::SELECTION.rgba()
                    } else {
                        tokens::SURFACE.rgba()
                    }
                })
                .border(move || px(kit::focus::focus_border_width(self.shell.policy())))
                .border_color(move || {
                    if self.focused(focus) {
                        tokens::FOCUS_RING.rgba()
                    } else {
                        transparent()
                    }
                })
                .child(
                    view()
                        .w(px(2.))
                        .h(px(scale.label))
                        .bg(ACCENT.rgba().opacity(0.6)),
                )
                .child(
                    preview
                        .text_color(MUTED.rgba())
                        .number_of_lines(1)
                        .min_w_0()
                        .flex_1(),
                )
                .child(icon(CHEVRON_RIGHT, scale.label, || MUTED.rgba())),
        )
    }

    fn header(self) -> View {
        let ctx = self.shell.ui_ctx;
        let scale = tokens::TypeScale::for_distance(ctx.get_untracked().distance);
        view()
            .flex_none()
            .flex_row()
            .items_center()
            .pl(px(12.))
            .pr(px(4.))
            .py(px(2.))
            .border_b_1()
            .border_color(tokens::hairline)
            .child(
                label(
                    move || {
                        if self.context.get().is_some() {
                            "对话上下文".to_owned()
                        } else {
                            let total = number(self.root.with(|row| row.reply_count));
                            if self.overlay {
                                format!("相关回复共 {total} 条")
                            } else if self.order.get() != Order::Time
                                && (self.previous.get().is_some() || self.next.get().is_some())
                            {
                                format!("{}/{total}", self.loaded.get())
                            } else if self.shell.tv {
                                format!("{total} 条")
                            } else {
                                format!("{total} 条回复")
                            }
                        }
                    },
                    if self.shell.tv { scale.body } else { 12. },
                    MUTED,
                )
                .min_w_0()
                .flex_1(),
            )
            .child(
                when(
                    move || self.context.get().is_none(),
                    move || {
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(2.))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(2.))
                                    .when(!self.shell.tv, |v| {
                                        v.p(px(2.)).rounded(px(7.)).bg(tokens::hairline)
                                    })
                                    .children(
                                        [
                                            (Order::Time, "时间", "reply-time"),
                                            (Order::Hot, "热度", "reply-hot"),
                                            (Order::Tree, "树形", "reply-tree"),
                                        ]
                                        .map(
                                            move |(order, title, test_id)| {
                                                let focus = Focus::Order(order);
                                                super::super::toolbar::sort_button(
                                                    ctx,
                                                    title,
                                                    move || self.focused(focus),
                                                    move || self.order.get() == order,
                                                    move || self.press(focus),
                                                )
                                                .px(px(if self.shell.tv { 8. } else { 5. }))
                                                .min_w(px(if self.overlay { 36. } else { 42. }))
                                                .test_id(test_id)
                                                .accessibility_state(move || {
                                                    selection(self.order.get() == order)
                                                })
                                            },
                                        ),
                                    ),
                            )
                            .child(self.show_refresh().then(|| {
                                sized_icon_button(
                                    ctx,
                                    REFRESH,
                                    "刷新回复",
                                    if self.shell.tv { 36. } else { 30. },
                                    move || self.focused(Focus::Refresh),
                                    || false,
                                    move || self.press(Focus::Refresh),
                                )
                                .test_id("reply-refresh")
                            }))
                    },
                )
                .otherwise(move || {
                    pill_button(
                        ctx,
                        Some(BACK),
                        "全部回复",
                        move || self.focused(Focus::Close),
                        || false,
                        move || self.press(Focus::Close),
                    )
                    .test_id("reply-context-back")
                }),
            )
            .child(when(
                move || !self.overlay && self.context.get().is_none(),
                move || {
                    sized_icon_button(
                        ctx,
                        CLOSE,
                        "收起回复",
                        if self.shell.tv { 48. } else { 32. },
                        move || self.focused(Focus::Close),
                        || false,
                        move || self.press(Focus::Close),
                    )
                    .test_id("comment-thread-close")
                },
            ))
    }

    fn card(self, row: &Comment, depth: usize) -> View {
        let id = row.id;
        let focus = Focus::Row(id);
        let root = id == self.root_id;
        let pinned = self.location.get_untracked() == Location::Found(id);
        let indent = depth.saturating_sub(1).min(3) as f32 * if self.shell.tv { 18. } else { 6. };
        let ctx = self.shell.ui_ctx;
        let item = self.discussion.flat_row(
            row,
            Some(self),
            pinned,
            move || self.focused(focus),
            move || self.press(focus),
            move || self.login(),
        );
        view()
            .w_full()
            .pl(px(indent))
            .accessibility_state(move || selection(self.focused(focus) || pinned))
            .when(root && !self.overlay, |v| {
                v.bg(tokens::SURFACE)
                    .border_b_1()
                    .border_color(tokens::hairline)
            })
            .child(
                view()
                    .when(indent > 0., |v| {
                        v.border_l_1().border_color(ACCENT.rgba().opacity(0.32))
                    })
                    .child(kit::focus::focus_chrome(
                        item,
                        ctx,
                        move || self.focused(focus),
                        move || pinned || self.context.get() == Some(id),
                        tokens::radius::SM,
                    )),
            )
    }

    fn controls(self) -> View {
        view()
            .test_id("comment-replies")
            .bg(tokens::SURFACE)
            .rounded_t(px(tokens::radius::SM))
            .when(self.overlay, |v| v.pt(px(8.)))
            .child(self.header())
            .child(when(
                move || {
                    self.order.get() != Order::Time
                        && self.context.get().is_none()
                        && self.loaded.get() > 0
                        && !self.loading.get()
                        && (self.has_more() || self.error.get().is_some())
                },
                move || {
                    label(
                        move || format!("仅对已加载的 {} 条回复排序", self.loaded.get()),
                        tokens::TypeScale::for_distance(self.shell.policy_untracked().distance)
                            .meta,
                        MUTED,
                    )
                    .mx(px(14.))
                },
            ))
            .child(when(
                move || self.location.get() == Location::Missing,
                || label("未找到指定回复", 13., MUTED).mx(px(14.)),
            ))
            .child(when(
                move || {
                    self.previous.get().is_some()
                        && self.context.get().is_none()
                        && self.order.get() == Order::Time
                },
                move || {
                    pill_button(
                        self.shell.ui_ctx,
                        None,
                        "更早的回复",
                        move || self.focused(Focus::Previous),
                        || false,
                        move || self.press(Focus::Previous),
                    )
                },
            ))
    }

    fn reply(self, index: usize, item: ReplyRow) -> Option<View> {
        let row = self
            .thread
            .with(|thread| thread.as_ref()?.items().get(item.index).cloned())?;
        let id = item.id;
        Some(
            view()
                .test_id(&format!("reply-{index}"))
                .accessibility_state(move || {
                    selection(
                        self.focused(Focus::Row(id)) || self.location.get() == Location::Found(id),
                    )
                })
                .ml(px(if self.shell.tv { 10. } else { 6. }))
                .border_l_1()
                .border_color(tokens::hairline)
                .child(self.card(&row, item.depth))
                .child(item.branch.then(|| {
                    let expanded = self
                        .thread
                        .with(|thread| thread.as_ref().is_some_and(|thread| thread.is_open(id)));
                    let focus = Focus::Action(id, Action::Branch);
                    view().flex_row().pl(px(52.)).child(
                        pill_button(
                            self.shell.ui_ctx,
                            Some(if expanded { CHEVRON_UP } else { CHEVRON_DOWN }),
                            if expanded {
                                "收起子线程"
                            } else {
                                "展开子线程"
                            },
                            move || self.focused(focus),
                            || false,
                            move || self.press(focus),
                        )
                        .test_id(&format!("reply-branch-{id}"))
                        .accessibility_state(move || AccessibilityState {
                            expanded: Some(expanded),
                            ..selection(self.focused(focus))
                        }),
                    )
                })),
        )
    }

    fn footer(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(4.))
            .px(px(6.))
            .bg(tokens::SURFACE)
            .rounded_b(px(tokens::radius::SM))
            .child(dynamic(move || {
                if self.context.get().is_some() {
                    return None;
                }
                if self.loading.get() {
                    return Some(Notice::Loading.inline(ctx, "正在加载回复…"));
                }
                if let Some(error) = self.error.get() {
                    return Some(
                        view()
                            .flex_1()
                            .flex_row()
                            .items_center()
                            .child(label(error, 13., MUTED).min_w_0().flex_1())
                            .child(pill_button(
                                ctx,
                                None,
                                "重试",
                                move || self.focused(Focus::Retry),
                                || false,
                                move || self.press(Focus::Retry),
                            )),
                    );
                }
                if self.has_more() {
                    let caption = if self.location.get() == Location::More {
                        "继续定位"
                    } else if self.order.get() == Order::Time {
                        "更多回复"
                    } else {
                        "继续加载"
                    };
                    return Some(
                        pill_button(
                            ctx,
                            None,
                            caption,
                            move || self.focused(Focus::Next),
                            || false,
                            move || self.press(Focus::Next),
                        )
                        .test_id("reply-more"),
                    );
                }
                self.rows
                    .with(Vec::is_empty)
                    .then(|| Notice::Empty.inline(ctx, "暂无回复"))
            }))
            .child(
                pill_button(
                    ctx,
                    Some(CHEVRON_UP),
                    move || {
                        if self.context.get().is_some() {
                            "全部回复"
                        } else {
                            "收起回复"
                        }
                    },
                    move || self.focused(Focus::End),
                    || false,
                    move || self.press(Focus::End),
                )
                .test_id("reply-collapse"),
            )
    }

    pub(in crate::features::comments) fn reading(self) -> bool {
        self.expanded.get().is_some()
    }

    pub(in crate::features::comments) fn reader(self) -> impl IntoElement {
        let reader = dynamic(move || {
            self.expanded.get().map(|full| {
                self.full_text(full, self.shell.family == crate::policy::UiFamily::Phone)
            })
        });
        if !self.overlay {
            return reader.into_element();
        }
        view()
            .absolute()
            .inset_0()
            .bg(tokens::BG)
            .overflow_hidden()
            .test_id("comment-detail")
            .child(
                view()
                    .flex_none()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .pl(px(14.))
                    .pr(px(6.))
                    .h(px(46.))
                    .border_b_1()
                    .border_color(tokens::hairline)
                    .child(label("评论详情", 16., PRIMARY).font_weight(FontWeight::MEDIUM))
                    .child(
                        sized_icon_button(
                            self.shell.ui_ctx,
                            CLOSE,
                            "关闭评论详情",
                            36.,
                            move || self.focused(Focus::Close),
                            || false,
                            move || self.discussion.close_replies(),
                        )
                        .test_id("comment-thread-close"),
                    ),
            )
            .child(
                self.discussion
                    .discussion_list(self.list, |_, _, _| view())
                    .element_ref(&self.list)
                    .flex_1()
                    .min_h_0()
                    .estimated_item_size(px(158.)),
            )
            .child(self.discussion.reply_editor(self.list))
            .child(reader)
            .into_element()
    }

    fn more_near(self, visible: &ViewableItems) {
        if self.order.get_untracked() != Order::Time
            || self.context.get_untracked().is_some()
            || self.location.get_untracked() != Location::Ordinary
            || self.loading.get_untracked()
            || self.error.get_untracked().is_some()
            || !self.shell.policy_untracked().is_touch()
        {
            return;
        }
        let count = self.rows.with_untracked(Vec::len);
        let footer = self.start.get_untracked() + 2 + count;
        if count > 0
            && visible
                .viewable
                .is_some_and(|(first, last)| first <= footer && last + 2 >= footer)
        {
            self.activate(Focus::Next);
        }
    }
}

#[derive(Clone, Copy)]
enum Cell {
    Comment(usize),
    Root(Panel),
    Controls(Panel),
    Reply(Panel, usize, ReplyRow),
    Footer(Panel),
}

impl Discussion {
    pub(in crate::features::comments) fn inline(self, list: ElementRef) -> Option<Panel> {
        self.thread
            .get()
            .filter(|panel| panel.list == list && !panel.only_text)
    }

    pub(in crate::features::comments) fn reply_editor(self, list: ElementRef) -> impl IntoElement {
        dynamic(move || {
            self.inline(list)
                .filter(|panel| panel.writable())
                .map(|panel| self.composer(Some(panel.root_id), move || panel.login()))
        })
    }

    fn cell(self, list: ElementRef, index: usize) -> Cell {
        let Some(panel) = self.inline(list) else {
            return Cell::Comment(index);
        };
        let Some(offset) = index.checked_sub(panel.start.get()) else {
            return Cell::Comment(index);
        };
        match offset {
            0 => Cell::Root(panel),
            1 => Cell::Controls(panel),
            _ => panel.rows.with(|rows| {
                if let Some(item) = rows.get(offset - 2) {
                    Cell::Reply(panel, offset - 2, *item)
                } else if offset == rows.len() + 2 {
                    Cell::Footer(panel)
                } else {
                    Cell::Comment(index - rows.len() - 2)
                }
            }),
        }
    }

    pub(in crate::features::comments) fn discussion_list(
        self,
        target: ElementRef,
        render: impl Fn(Arc<Comment>, usize, bool) -> View + Copy + 'static,
    ) -> List {
        self.prefixed_list(target, 0, |_| view(), render)
    }

    pub(in crate::features::comments) fn prefixed_list(
        self,
        target: ElementRef,
        count: usize,
        prefix: impl Fn(usize) -> View + Copy + 'static,
        render: impl Fn(Arc<Comment>, usize, bool) -> View + Copy + 'static,
    ) -> List {
        let start = move || {
            if self.inline(target).is_some_and(|p| p.overlay) {
                0
            } else {
                count
            }
        };
        list(
            move || {
                start()
                    + match self.inline(target) {
                        Some(p) if p.overlay => p.rows.with(Vec::len) + 3,
                        Some(p) => self.rows.with(Vec::len) + p.rows.with(Vec::len) + 2,
                        None => self.rows.with(Vec::len),
                    }
            },
            move |at| {
                view().w_full().child(dynamic(move || {
                    let index = at.index();
                    let Some(index) = index.checked_sub(start()) else {
                        return Some(untracked(|| prefix(index)));
                    };
                    match self.cell(target, index) {
                        Cell::Comment(i) => {
                            let row = self.rows.with(|rows| rows.get(i).cloned())?;
                            let pinned = i == 0 && self.located.get() == Some(true);
                            Some(untracked(|| render(row, i, pinned)))
                        }
                        Cell::Root(p) => Some(p.root.with(|row| {
                            untracked(|| p.card(row, 0).test_id(&format!("comment-{index}")))
                        })),
                        Cell::Controls(p) => Some(untracked(|| p.controls())),
                        Cell::Reply(p, i, item) => untracked(|| p.reply(i, item)),
                        Cell::Footer(p) => Some(untracked(|| p.footer())),
                    }
                }))
            },
        )
        .map(crate::kit::transition::changes(
            self.shell.ui_ctx,
            move || self.inline(target).is_some_and(|p| p.overlay),
            |_, open| if *open { 10. } else { -8. },
        ))
        .key_at(move |index| {
            let Some(index) = index.checked_sub(start()) else {
                return Some((4, NonZeroU64::new(index as u64 + 1)?));
            };
            match self.cell(target, index) {
                Cell::Comment(i) => self.rows.with(|rows| rows.get(i).map(|r| (0, r.id))),
                Cell::Root(p) => Some((0, p.root_id)),
                Cell::Controls(p) => Some((1, p.root_id)),
                Cell::Reply(_, _, item) => Some((2, item.id)),
                Cell::Footer(p) => Some((3, p.root_id)),
            }
        })
        .on_viewable_items_change(move |visible: &ViewableItems| {
            if let Some(panel) = self.inline(target) {
                panel.more_near(visible);
            }
        })
        .on_load_more(move || {
            if !self.in_replies() {
                self.more()
            }
        })
    }
}
