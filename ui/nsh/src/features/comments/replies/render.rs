use super::*;
use crate::kit::{
    controls::{SegmentedControl, SegmentedItem, pill_button, sized_icon_button},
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
                .disabled(move || self.phase.with(PanelPhase::is_non_fill_loading))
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
            .pl(px(14.))
            .pr(px(6.))
            .py(px(if self.shell.policy_untracked().is_tablet() {
                6.
            } else {
                4.
            }))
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
                            .child(dynamic(move || {
                                let tree = self.supports_tree();
                                let mut items = vec![
                                    SegmentedItem::new("时间").with_test_id("reply-time"),
                                    SegmentedItem::new("热度").with_test_id("reply-hot"),
                                ];
                                if tree {
                                    items.push(
                                        SegmentedItem::new("树形").with_test_id("reply-tree"),
                                    );
                                }
                                let order_for = move |index| match index {
                                    0 => Order::Time,
                                    1 => Order::Hot,
                                    _ if tree => Order::Tree,
                                    _ => Order::Hot,
                                };
                                SegmentedControl::new().compact(true).view(
                                    ctx,
                                    items,
                                    move || match self.order.get() {
                                        Order::Time => Some(0),
                                        Order::Hot => Some(1),
                                        Order::Tree if tree => Some(2),
                                        Order::Tree => Some(0),
                                    },
                                    move |index| self.focused(Focus::Order(order_for(index))),
                                    || true,
                                    move |index| self.press(Focus::Order(order_for(index))),
                                )
                            }))
                            .child(self.show_refresh().then(|| {
                                sized_icon_button(
                                    ctx,
                                    REFRESH,
                                    "刷新回复",
                                    30.,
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

    fn tree_indent(self, depth: usize) -> f32 {
        let level = depth.saturating_sub(1).min(3) as f32;
        if self.shell.tv {
            level * 18.
        } else if self.shell.policy_untracked().is_tablet() {
            level * 26.
        } else {
            0.
        }
    }

    fn card(self, row: &Comment, depth: usize) -> View {
        let id = row.id;
        let focus = Focus::Row(id);
        let root = id == self.root_id;
        let pinned = self.location.get_untracked() == Location::Found(id);
        let tablet = self.shell.policy_untracked().is_tablet();
        let indent = self.tree_indent(depth);
        let nested_levels = if tablet && !self.shell.tv {
            depth.saturating_sub(1).min(3)
        } else {
            0
        };
        let ctx = self.shell.ui_ctx;
        let item = self.discussion.flat_row(
            row,
            Some(self),
            pinned,
            move || self.focused(focus),
            move || self.press(focus),
            move || self.login(),
        );
        let card_body = kit::focus::focus_chrome(
            item,
            ctx,
            move || self.focused(focus),
            move || pinned || self.context.get() == Some(id),
            tokens::radius::SM,
        );
        view()
            .relative()
            .w_full()
            .pl(px(indent))
            .accessibility_state(move || selection(self.focused(focus) || pinned))
            .when(root && !self.overlay, |v| {
                v.bg(tokens::SURFACE)
                    .border_b_1()
                    .border_color(tokens::hairline)
            })
            .children((0..nested_levels).map(move |level| {
                let x = level as f32 * 26. + 22.;
                let active_branch = level + 1 == nested_levels;
                view()
                    .absolute()
                    .left(px(x))
                    .top_0()
                    .bottom_0()
                    .w(px(if active_branch { 1.5 } else { 1. }))
                    .bg(move || {
                        if active_branch {
                            ACCENT.rgba().opacity(0.32)
                        } else {
                            tokens::BORDER.rgba().opacity(0.55)
                        }
                    })
                    .pointer_events(PointerEvents::None)
            }))
            .child(
                view()
                    .when(self.shell.tv && indent > 0., |v| {
                        v.border_l_1().border_color(ACCENT.rgba().opacity(0.32))
                    })
                    .child(card_body),
            )
    }

    fn controls(self) -> View {
        view()
            .test_id("comment-replies")
            .when(!self.overlay, |v| {
                v.bg(tokens::SURFACE).rounded_t(px(tokens::radius::SM))
            })
            .child(self.header())
            .child(when(
                move || {
                    self.order.get() != Order::Time
                        && self.context.get().is_none()
                        && self.loaded.get() > 0
                        && !self.phase.with(PanelPhase::is_loading)
                        && (self.has_more() || self.phase.with(|p| p.error().is_some()))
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
        let tablet = self.shell.policy_untracked().is_tablet();
        let indent = self.tree_indent(item.depth);
        Some(
            view()
                .test_id(&format!("reply-{index}"))
                .accessibility_state(move || {
                    selection(
                        self.focused(Focus::Row(id)) || self.location.get() == Location::Found(id),
                    )
                })
                .when(self.shell.tv, |v| {
                    v.ml(px(10.)).border_l_1().border_color(tokens::hairline)
                })
                .child(self.card(&row, item.depth))
                .child(item.branch.then(|| {
                    let expanded = self
                        .thread
                        .with(|thread| thread.as_ref().is_some_and(|thread| thread.is_open(id)));
                    let focus = Focus::Action(id, Action::Branch);
                    let caption = if expanded {
                        "收起子线程"
                    } else {
                        "展开子线程"
                    };
                    let glyph = if expanded { CHEVRON_UP } else { CHEVRON_DOWN };
                    if tablet && !self.shell.tv {
                        let btn = view()
                            .test_id(&format!("reply-branch-{id}"))
                            .role(AccessibilityRole::Button)
                            .label(caption)
                            .accessibility_state(move || AccessibilityState {
                                expanded: Some(expanded),
                                ..selection(self.focused(focus))
                            })
                            .flex_row()
                            .items_center()
                            .gap(px(4.))
                            .h(px(26.))
                            .px(px(8.))
                            .rounded(px(tokens::radius::SM))
                            .bg(move || {
                                if self.focused(focus) {
                                    tokens::SELECTION.rgba()
                                } else {
                                    tokens::SURFACE.rgba()
                                }
                            })
                            .border(move || px(1. / pixel_ratio().max(1.)))
                            .border_color(tokens::BORDER)
                            .hover(|v| v.bg(tokens::HOVER))
                            .active(|v| v.opacity(0.78))
                            .on_press(move || self.press(focus))
                            .child(icon(glyph, 12., || ACCENT.rgba()))
                            .child(label(caption, 12., ACCENT).font_weight(FontWeight::MEDIUM));
                        return view()
                            .flex_row()
                            .pl(px(indent + 50.))
                            .pb(px(8.))
                            .pt(px(2.))
                            .child(kit::focus::focus_ring_only(
                                btn,
                                self.shell.ui_ctx,
                                move || self.focused(focus),
                                tokens::radius::SM,
                            ));
                    }
                    view().flex_row().pl(px(indent + 52.)).child(
                        pill_button(
                            self.shell.ui_ctx,
                            Some(glyph),
                            caption,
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
            .test_id("reply-footer")
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(4.))
            .px(px(6.))
            .when(!self.overlay, |v| {
                v.bg(tokens::SURFACE).rounded_b(px(tokens::radius::SM))
            })
            .child(dynamic(move || {
                if self.context.get().is_some() {
                    return None;
                }
                match self.phase.get() {
                    PanelPhase::Loading { pull: true, .. } => {
                        return None;
                    }
                    PanelPhase::Loading { pull: false, .. } => {
                        return Some(Notice::Loading.inline(ctx, "正在加载回复…"));
                    }
                    PanelPhase::Failed { message, .. } => {
                        return Some(
                            view()
                                .flex_1()
                                .flex_row()
                                .items_center()
                                .child(label(message, 13., MUTED).min_w_0().flex_1())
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
                    PanelPhase::Idle | PanelPhase::Closed => {}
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
            .child(when(
                move || self.shows_collapse(),
                move || {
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
                    .test_id("reply-collapse")
                },
            ))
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
        let pull = animated_value(0.0);
        let dismiss = signal(false);
        let dismiss_task = Task::new();
        let refreshing = move || self.is_refreshing() || dismiss.get();
        ui_nsh_widgets::comments::drawer(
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
            view()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    self.discussion
                        .discussion_list(self.list, |_, _, _| view())
                        .element_ref(&self.list)
                        .refreshing(refreshing)
                        .pull_value(&pull)
                        .refresh_indicator(Some(px(ui_nsh_widgets::status::pull_refresh_height())))
                        .on_refresh(move || {
                            if !self.pull_refresh() && !self.is_refreshing_untracked() {
                                dismiss.set(true);
                                dismiss_task.start(async move {
                                    next_frame().await;
                                    dismiss.set(false);
                                });
                            }
                        })
                        .estimated_item_size(px(158.)),
                )
                .child(ui_nsh_widgets::status::pull_refresh_indicator(
                    pull, refreshing,
                )),
            self.discussion.reply_editor(self.list),
            reader,
        )
        .map(|v| {
            crate::kit::back::layer(
                v,
                if self.shell.policy_untracked().is_phone() {
                    crate::kit::back::Layer::Bottom
                } else {
                    crate::kit::back::Layer::Drawer
                },
            )
        })
        .into_element()
    }

    fn more_near(self, visible: &ViewableItems) {
        if self.order.get_untracked() != Order::Time
            || self.context.get_untracked().is_some()
            || self.location.get_untracked() != Location::Ordinary
            || !self.phase.with_untracked(|p| matches!(p, PanelPhase::Idle))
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

    fn cell(self, list: ElementRef, index: usize) -> Option<Cell> {
        let Some(panel) = self.inline(list) else {
            return Some(Cell::Comment(index));
        };
        let Some(offset) = index.checked_sub(panel.start.get()) else {
            return Some(Cell::Comment(index));
        };
        match offset {
            0 => Some(Cell::Root(panel)),
            1 => Some(Cell::Controls(panel)),
            _ => panel.rows.with(|rows| {
                if let Some(item) = rows.get(offset - 2) {
                    Some(Cell::Reply(panel, offset - 2, *item))
                } else if offset == rows.len() + 2 && panel.has_footer() {
                    Some(Cell::Footer(panel))
                } else if panel.overlay {
                    None
                } else {
                    Some(Cell::Comment(index - rows.len() - 2))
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
        ui_nsh_widgets::comments::feed(
            move || {
                start()
                    + match self.inline(target) {
                        Some(p) if p.overlay => {
                            p.rows.with(Vec::len) + 2 + usize::from(p.has_footer())
                        }
                        Some(p) => self.rows.with(Vec::len) + p.rows.with(Vec::len) + 2,
                        None => self.rows.with(Vec::len),
                    }
            },
            move |index| {
                let Some(index) = index.checked_sub(start()) else {
                    return Some((4, NonZeroU64::new(index as u64 + 1)?));
                };
                match self.cell(target, index)? {
                    Cell::Comment(i) => self.rows.with(|rows| rows.get(i).map(|r| (0, r.id))),
                    Cell::Root(p) => Some((0, p.root_id)),
                    Cell::Controls(p) => Some((1, p.root_id)),
                    Cell::Reply(_, _, item) => Some((2, item.id)),
                    Cell::Footer(p) => Some((3, p.root_id)),
                }
            },
            move |index| {
                let Some(index) = index.checked_sub(start()) else {
                    return Some(untracked(|| prefix(index)));
                };
                match self.cell(target, index)? {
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
            },
        )
        .when(self.shell.policy_untracked().is_tablet(), |list| {
            list.scrollbar(false)
        })
        .map(crate::kit::transition::changes(
            self.shell.ui_ctx,
            move || self.inline(target).is_some_and(|p| p.overlay),
            |_, open| if *open { 10. } else { -8. },
        ))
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
