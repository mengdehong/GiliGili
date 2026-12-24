use super::*;
use app_core::comments::Vote;
use mobile_client::replies::Edit;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::features) enum Interaction {
    Like,
    Reply,
}

use crate::kit::status::Notice;
impl Discussion {
    pub(in crate::features) fn workspace_editor(
        self,
        panel: ElementRef,
        focused: impl Fn() -> bool + Copy + 'static,
        login: impl Fn() + Copy + 'static,
    ) -> View {
        self.phone.panel.replace(panel);
        kit::focus::focus_ring_only(
            self.composer(None, login),
            self.shell.ui_ctx,
            focused,
            tokens::radius::SM,
        )
    }

    pub(in crate::features) fn workspace_replies(
        self,
        writable: bool,
        login: impl Fn() + Copy + 'static,
    ) -> impl IntoElement {
        self.layer(move |panel| {
            let editor = writable.then(|| panel.editor(self, login));
            view()
                .size_full()
                .child(
                    view()
                        .flex_1()
                        .min_h_0()
                        .child(panel.view(move || self.close_replies())),
                )
                .child(editor)
        })
    }

    pub(in crate::features) fn view(
        self,
        attach: impl FnOnce(List) -> List,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        press: impl Fn(usize) + Copy + 'static,
    ) -> View {
        self.conversation(attach, focused, move |row, index, pinned| {
            self.card(row, index, pinned, focused, press)
        })
    }

    fn conversation(
        self,
        attach: impl FnOnce(List) -> List,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        render: impl Fn(Arc<Comment>, usize, bool) -> View + Copy + 'static,
    ) -> View {
        view()
            .flex_1()
            .child(self.status())
            .child(
                attach(list(
                    move || self.rows.with(Vec::len),
                    move |at| {
                        view().w_full().child(dynamic(move || {
                            let index = at.index();
                            let row = self.rows.with(|rows| rows.get(index).cloned())?;
                            let pinned = index == 0 && self.located.get() == Some(true);
                            Some(untracked(|| render(row, index, pinned)))
                        }))
                    },
                ))
                .flex_1()
                .content_padding(px(tokens::space::SM))
                .row_gap(px(tokens::space::XS))
                .estimated_item_size(px(116.))
                .on_load_more(move || self.load(true)),
            )
            .child(when(self.loading, move || {
                Notice::Loading.inline(self.shell.ui_ctx, "正在加载评论…")
            }))
            .child(when(self.failed, move || {
                Notice::Error.action(
                    self.shell.ui_ctx,
                    if self.error.get().is_empty() {
                        "评论暂时不可用".into()
                    } else {
                        self.error.get()
                    },
                    "重试",
                    move || focused(0),
                    move || self.retry(),
                )
            }))
            .child(when(
                move || !self.loading.get() && !self.failed.get() && self.rows.with(Vec::is_empty),
                move || Notice::Empty.inline(self.shell.ui_ctx, "暂无评论"),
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
        let replies = if self.my_reply(row.id).is_some() {
            Some("定位我的回复  ›".to_owned())
        } else if pinned && self.anchor.get().is_some_and(|a| a.id != row.id) {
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

    pub(in crate::features) fn interact(
        self,
        index: usize,
        action: Interaction,
        login: impl Fn() + Copy + 'static,
    ) {
        let Some(row) = self.rows.with_untracked(|rows| rows.get(index).cloned()) else {
            return;
        };
        match action {
            Interaction::Like => self.write(
                Edit::Vote {
                    id: row.id,
                    previous: row.vote,
                    button: Vote::Like,
                },
                None,
                login,
            ),
            Interaction::Reply => {
                self.reply(None, row.id, row.author.name.clone(), login);
                self.phone.panel.get().scroll_to_offset(px(0.), false);
            }
        }
    }

    pub(in crate::features) fn workspace_conversation(
        self,
        attach: impl FnOnce(List) -> List,
        focused: impl Fn(usize) -> bool + Copy + 'static,
        press: impl Fn(usize) + Copy + 'static,
        action_focus: impl Fn(usize, Interaction) -> bool + Copy + 'static,
        login: impl Fn() + Copy + 'static,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let scale = tokens::TypeScale::for_distance(ctx.get_untracked().distance);
        let writable = self.topic.is_some_and(Topic::phone_interactions);
        self.conversation(attach, focused, move |row, index, pinned| {
            let up = row.author.id.is_some() && row.author.id == self.topic.and_then(Topic::owner);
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
            let photos = if row.folded {
                Vec::new()
            } else {
                prose::pictures(&row)
            };
            let open = move || {
                self.shell.note_touch_input();
                press(index);
            };
            let message = if row.folded {
                "评论已折叠".to_owned()
            } else {
                row.message.clone()
            };
            let like = row.vote == Vote::Like;
            let action =
                move |kind: Interaction, icon_name, title: &'static str, caption: String| {
                    let active = like && kind == Interaction::Like;
                    let tint = if active { ACCENT } else { MUTED };
                    let target = view()
                        .test_id(&format!(
                            "comment-{}-{index}",
                            if kind == Interaction::Like {
                                "like"
                            } else {
                                "reply"
                            }
                        ))
                        .role(AccessibilityRole::Button)
                        .label(title)
                        .accessibility_state(move || selection(active))
                        .on_press(move || {
                            self.shell.note_touch_input();
                            self.interact(index, kind, login);
                        })
                        .flex_row()
                        .items_center()
                        .gap(px(5.))
                        .h(px(if self.shell.tv { 38. } else { 32. }))
                        .min_w(px(44.))
                        .px(px(4.))
                        .child(icon(icon_name, scale.body, move || rgb(tint)))
                        .child(label(caption, scale.meta, tint));
                    kit::focus::focus_chrome(
                        target,
                        ctx,
                        move || action_focus(index, kind),
                        move || active,
                        tokens::radius::SM,
                    )
                };
            let replies = if self.my_reply(row.id).is_some() {
                Some("定位我的回复".to_owned())
            } else if pinned && self.anchor.get().is_some_and(|a| a.id != row.id) {
                Some("定位指定回复".to_owned())
            } else if row.reply_count > 0 {
                Some(format!("{} 条回复", number(row.reply_count)))
            } else if row.folded
                || row.message.chars().nth(80).is_some()
                || row.message.lines().count() > 7
            {
                Some("查看全文".to_owned())
            } else {
                None
            };
            let body =
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .border_b_1()
                    .border_color(tokens::hairline())
                    .child(
                        view()
                            .role(AccessibilityRole::Button)
                            .test_id(&format!("comment-{index}"))
                            .label(format!("{}，{}", row.author.name, message))
                            .on_press(open)
                            .accessibility_state(move || {
                                selection(kit::focus::shows_focus(ctx.get(), focused(index)))
                            })
                            .gap(px(5.))
                            .child(
                                view()
                                    .flex_row()
                                    .gap(px(7.))
                                    .items_center()
                                    .child(
                                        label(row.author.name.clone(), scale.label, PRIMARY)
                                            .min_w_0()
                                            .flex_shrink(1.)
                                            .font_weight(FontWeight::MEDIUM),
                                    )
                                    .child(up.then(|| label("UP", scale.meta, ACCENT)))
                                    .child(label(prose::posted(row.posted_at), scale.meta, MUTED))
                                    .child((!meta.is_empty()).then(|| {
                                        label(meta, scale.meta, MUTED).min_w_0().flex_shrink(1.)
                                    })),
                            )
                            .child(
                                text(message)
                                    .text_color(rgb(PRIMARY))
                                    .text_size(px(scale.body))
                                    .line_height(px(scale.body * 1.45))
                                    .number_of_lines(7),
                            ),
                    )
                    .child(
                        (!photos.is_empty())
                            .then(|| self.links.gallery_grid(&photos, scale.body * 4.8)),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .child(writable.then(|| {
                                action(
                                    Interaction::Like,
                                    THUMB,
                                    if like { "取消点赞" } else { "点赞" },
                                    number(row.likes),
                                )
                            }))
                            .child(writable.then(|| {
                                action(Interaction::Reply, CHAT, "回复", "回复".to_owned())
                            }))
                            .child(replies.map(|title| {
                                view()
                                    .role(AccessibilityRole::Button)
                                    .label(title.clone())
                                    .on_press(open)
                                    .h(px(32.))
                                    .flex_row()
                                    .items_center()
                                    .gap(px(3.))
                                    .child(label(title, scale.meta, MUTED))
                                    .child(icon(CHEVRON_RIGHT, scale.meta, || rgb(MUTED)))
                            })),
                    );
            let item = view()
                .flex_row()
                .gap(px(11.))
                .pt(px(7.))
                .px(px(4.))
                .items_start()
                .child(view().on_press(open).child(rich::avatar(
                    row.author.avatar.as_deref(),
                    scale.body * 2.25,
                )))
                .child(body);
            kit::focus::focus_chrome(
                item,
                ctx,
                move || focused(index),
                || false,
                tokens::radius::SM,
            )
        })
    }
}
