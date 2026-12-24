use super::*;
impl Discussion {
    pub(in crate::features) fn view(
        self,
        attach: impl FnOnce(List) -> List,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        press: impl Fn(usize) + Copy + 'static,
    ) -> View {
        view()
            .flex_1()
            .child(when(
                move || self.located.get() == Some(false),
                || {
                    view().p(px(10.)).child(
                        text("无法定位指定评论，以下为其他评论")
                            .text_size(px(15.))
                            .text_color(rgb(MUTED)),
                    )
                },
            ))
            .child(
                attach(list(
                    move || self.rows.with(Vec::len),
                    move |at| {
                        view().w_full().child(dynamic(move || {
                            let index = at.index();
                            let row = self.rows.with(|rows| rows.get(index).cloned())?;
                            let pinned = index == 0 && self.located.get() == Some(true);
                            Some(untracked(|| self.card(row, index, pinned, focused, press)))
                        }))
                    },
                ))
                .flex_1()
                .content_padding(px(tokens::space::SM))
                .row_gap(px(tokens::space::XS))
                .estimated_item_size(px(116.))
                .on_load_more(move || self.load(true)),
            )
            .child(when(self.loading, || {
                view().p(px(14.)).child(label("正在加载评论…", 14., MUTED))
            }))
            .child(when(self.failed, move || {
                notice(
                    if self.error.get().is_empty() {
                        "评论暂时不可用".into()
                    } else {
                        self.error.get()
                    },
                    Some(("重试", move || self.retry())),
                )
            }))
            .child(when(
                move || !self.loading.get() && !self.failed.get() && self.rows.with(Vec::is_empty),
                || view().p(px(16.)).child(label("暂无评论", 15., MUTED)),
            ))
    }

    fn card(
        self,
        row: Arc<Comment>,
        index: usize,
        pinned: bool,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        press: impl Fn(usize) + Copy + 'static,
    ) -> View {
        let scale = tokens::TypeScale::for_distance(self.shell.policy_untracked().distance);
        let mut meta = vec![];
        if pinned {
            meta.push("指定评论");
        }
        if row.pin.is_some() {
            meta.push("置顶");
        }
        if row.author_liked {
            meta.push("UP 主觉得很赞");
        }
        if row.commercial {
            meta.push("推广");
        }
        let posted = prose::posted(row.posted_at);
        if !posted.is_empty() {
            meta.push(&posted);
        }
        let photos = if row.folded {
            vec![]
        } else {
            prose::pictures(&row)
        };
        let replies = if pinned && self.anchor.get().is_some_and(|a| a.id != row.id) {
            Some("定位指定回复  ›".to_owned())
        } else if row.reply_count > 0 {
            Some(format!("{} 条回复  ›", number(row.reply_count)))
        } else if row.folded
            || row.message.chars().nth(80).is_some()
            || row.message.lines().count() > 7
        {
            Some("查看全文  ›".to_owned())
        } else {
            None
        };
        let ctx = self.shell.ui_ctx;
        let is_focused = move || kit::focus::shows_focus(ctx.get(), focused(index));
        view()
            .w_full()
            .rounded(px(tokens::radius::SM))
            .border(move || px(kit::focus::focus_border_width(ctx.get())))
            .p(px(tokens::space::SM + 2.))
            .gap(px(tokens::space::SM - 1.))
            .bg(move || {
                if is_focused() {
                    rgb(tokens::FOCUS_FILL)
                } else {
                    tokens::transparent()
                }
            })
            .border_color(move || {
                if is_focused() {
                    rgb(tokens::FOCUS_RING)
                } else {
                    transparent()
                }
            })
            .hover(|s| s.bg(rgb(tokens::HOVER)))
            .on_press(move || {
                self.shell.note_touch_input();
                press(index);
            })
            .test_id(&format!("comment-{index}"))
            .role(AccessibilityRole::Button)
            .accessibility_state(move || selection(is_focused()))
            .label(format!(
                "{}，{}，{} 条回复",
                row.author.name,
                if row.folded {
                    "已折叠"
                } else {
                    &row.message
                },
                row.reply_count
            ))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(9.))
                    .child(rich::avatar(
                        row.author.avatar.as_deref(),
                        scale.body * 2.25,
                    ))
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.))
                            .child(label(row.author.name.clone(), scale.label, ACCENT))
                            .child(
                                (!meta.is_empty())
                                    .then(|| label(meta.join("  ·  "), scale.meta, MUTED)),
                            ),
                    )
                    .child(label(
                        format!("{} 赞", number(row.likes)),
                        scale.meta,
                        MUTED,
                    )),
            )
            .child(
                text(if row.folded {
                    "评论已折叠".to_owned()
                } else {
                    row.message.clone()
                })
                .text_size(px(scale.body))
                .line_height(px(scale.body * 1.47))
                .text_color(rgb(PRIMARY))
                .number_of_lines(7),
            )
            .child((!photos.is_empty()).then(|| self.links.gallery_grid(&photos, scale.body * 4.8)))
            .children(replies.map(|title| label(title, scale.label, ACCENT)))
    }
}
