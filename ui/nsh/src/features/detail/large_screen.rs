use super::*;
use actions::Button;
use kit::focus::focus_chrome;

impl Details {
    pub(super) fn large_workspace(self) -> View {
        let frame = self.inline;
        view()
            .absolute()
            .inset_0()
            .pointer_events(PointerEvents::BoxNone)
            .test_id("large-detail")
            .child(when(
                move || !self.player.fills_window() && !self.player.showing_story(),
                move || {
                    when(move || frame.get().two_pane, move || self.wide_summary())
                        .otherwise(move || self.summary(frame))
                },
            ))
            .child(
                self.inspector(
                    view().flex_none().child(
                        when(
                            move || frame.get().two_pane && self.tab.get() == Tab::Notes,
                            move || {
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(icon_button(
                                        self.shell.ui_ctx,
                                        BACK,
                                        "关闭笔记",
                                        move || matches!(self.focus.get(), Focus::Tab(_)),
                                        || false,
                                        move || self.toggle_notes(),
                                    ))
                                    .child(label(
                                        "视频笔记",
                                        if self.shell.tv { 18. } else { 14. },
                                        tokens::INK,
                                    ))
                            },
                        )
                        .otherwise(move || self.detail_tabs()),
                    ),
                    self.browser_body(std::convert::identity, move |tab| self.section(tab)),
                    when(
                        move || !self.player.fills_window() && !frame.get().two_pane,
                        move || self.discussion.replies(),
                    ),
                )
                .test_id("detail-browser"),
            )
            .child(when(
                move || {
                    frame.get().two_pane
                        && !self.player.fills_window()
                        && self.discussion.in_replies()
                },
                move || {
                    view()
                        .absolute()
                        .left(move || px(frame.get().x))
                        .top(move || px(frame.get().y + frame.get().player_h))
                        .w(move || px(frame.get().player_w))
                        .h(move || px(frame.get().summary_h))
                        .bg(rgb(tokens::BG))
                        .child(
                            self.discussion
                                .workspace_replies(self.workspace.actions().is_some(), move || {
                                    self.action_login()
                                }),
                        )
                },
            ))
    }

    fn summary(self, g: Memo<Layout>) -> View {
        let ctx = self.shell.ui_ctx;
        let data = self.data.get();
        let video = &data.video;
        let local = data.local().is_some();
        let owner = if local {
            "离线播放".to_owned()
        } else {
            video.owner.clone()
        };
        let stats = format_stats_line(video.stats.as_ref());
        let has_stats = !stats.is_empty();
        let preview = intro_preview(&video.description);
        let compact = move || g.get().summary_h < 100.;
        let tv = ctx.get_untracked().is_tv();
        let scale = TypeScale::for_distance(ctx.get_untracked().distance);
        let avatar = video.owner_avatar.clone();
        let show_profile = self.author().is_some();
        let author = view()
            .flex_row()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(tokens::space::SM))
            .when(show_profile, |v| {
                v.role(AccessibilityRole::Button)
                    .label("UP 主空间")
                    .on_press(move || {
                        self.shell.note_touch_input();
                        self.open_author();
                    })
            })
            .child((!local).then(|| rich::avatar(avatar.as_deref(), if tv { 32. } else { 26. })))
            .child(
                text(owner)
                    .text_size(px(scale.label))
                    .text_color(rgb(tokens::INK))
                    .number_of_lines(1)
                    .flex_shrink(1.)
                    .min_w_0(),
            );
        let actions = view()
            .test_id("detail-action-bar")
            .flex_row()
            .items_center()
            .gap(px(tokens::space::XS))
            .child(tv.then(|| {
                action_pill(
                    ctx,
                    PLAY,
                    "全屏播放",
                    || false,
                    move || self.focus.get() == Focus::Fullscreen,
                    move || self.player.set_full(true),
                )
                .test_id("detail-play-fullscreen")
            }))
            .child(data.is_upload().then(|| self.saved.view(self)))
            .child(self.can_download().then(|| {
                icon_button(
                    ctx,
                    DOWNLOAD,
                    "下载",
                    move || self.focus.get() == Focus::Download,
                    || false,
                    move || {
                        self.shell.note_touch_input();
                        self.player.request_download();
                    },
                )
                .test_id("download-open")
            }))
            .child(show_profile.then(|| {
                icon_button(
                    ctx,
                    PROFILE,
                    "UP 主空间",
                    move || self.focus.get() == Focus::Author,
                    || false,
                    move || {
                        self.shell.note_touch_input();
                        self.open_author();
                    },
                )
                .test_id("detail-creator")
            }))
            .child((!tv && !local).then(|| {
                icon_button(
                    ctx,
                    SHARE,
                    "分享",
                    || false,
                    || false,
                    move || {
                        self.shell.note_touch_input();
                        self.player.share_video();
                    },
                )
                .test_id("detail-share")
            }));
        view()
            .test_id("detail-left-info")
            .absolute()
            .left(move || px(g.get().x))
            .top(move || px(g.get().y + g.get().player_h))
            .w(move || px(g.get().player_w))
            .h(move || px(g.get().summary_h))
            .overflow_hidden()
            .bg(rgb(tokens::BG))
            .border_b_1()
            .border_color(tokens::hairline())
            .px(px(tokens::space::MD))
            .pt(move || px(if compact() { 0. } else { tokens::space::SM }))
            .gap(px(tokens::space::XS))
            .child(when(
                move || g.get().summary_h >= 70.,
                move || {
                    text(move || self.player.display_title())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(tokens::INK))
                        .text_size(px(scale.section))
                        .number_of_lines(move || if g.get().summary_h >= 150. { 2_u32 } else { 1 })
                },
            ))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .child(author)
                    .child(actions),
            )
            .child(when(move || !compact() && has_stats, {
                move || {
                    text(stats.clone())
                        .test_id("detail-stats-line")
                        .text_size(px(scale.meta))
                        .text_color(rgb(tokens::MUTED))
                        .number_of_lines(1)
                }
            }))
            .child((!preview.is_empty()).then(|| {
                when(
                    move || g.get().summary_h >= 190.,
                    move || {
                        text(preview.clone())
                            .test_id("detail-intro-preview")
                            .text_size(px(scale.body))
                            .text_color(rgb(tokens::MUTED))
                            .number_of_lines(2)
                    },
                )
            }))
    }
}

impl Details {
    fn wide_summary(self) -> View {
        let g = self.inline;
        let ctx = self.shell.ui_ctx;
        let data = self.data.get();
        let scale = TypeScale::for_distance(ctx.get_untracked().distance);
        let video = &data.video;
        let stats = video.stats.as_ref();
        let time = video.published_at.map(mobile_client::rich::posted);
        let metadata = [
            time,
            stats
                .and_then(|s| s.views)
                .map(|v| format!("{} 播放", number(v))),
            stats
                .and_then(|s| s.danmaku)
                .map(|v| format!("{} 弹幕", number(v))),
        ]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("  ·  ");
        use kit::navigation as chrome;
        let titlebar = chrome::toolbar(
            ctx,
            chrome::actions()
                .child(
                    chrome::history_button(
                        ctx,
                        false,
                        || true,
                        move || self.focus.get() == Focus::Back,
                        move || self.back(),
                    )
                    .test_id("detail-back"),
                )
                .child(self.browser.map(|b| {
                    chrome::history_button(
                        ctx,
                        true,
                        move || b.detail_can_forward(),
                        move || self.focus.get() == Focus::Forward,
                        move || {
                            b.detail_forward();
                        },
                    )
                    .test_id("detail-forward")
                })),
            view().items_center().child(
                label(
                    move || self.player.display_title(),
                    scale.label,
                    tokens::INK,
                )
                .font_weight(FontWeight::MEDIUM),
            ),
            chrome::actions()
                .child(self.browser.map(|b| {
                    chrome::toolbar_button(
                        ctx,
                        SEARCH,
                        "搜索",
                        move || self.focus.get() == Focus::Search,
                        || false,
                        move || b.detail_search(),
                    )
                    .test_id("detail-search")
                }))
                .child(
                    chrome::toolbar_button(
                        ctx,
                        REFRESH,
                        "刷新",
                        move || self.focus.get() == Focus::Refresh,
                        || false,
                        move || self.refresh_workspace(),
                    )
                    .test_id("detail-refresh"),
                ),
        );
        let byline =
            view()
                .w_full()
                .flex_none()
                .gap(px(3.))
                .on_layout(move |b: &Bounds<Points>| {
                    self.byline_height.replace(b.size.height.0);
                })
                .child(dynamic(move || {
                    if self.data.get().local().is_some() {
                        return view()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .child(icon(DOWNLOAD, 18., || rgb(tokens::MUTED)))
                            .child(label("离线播放", scale.label, tokens::MUTED));
                    }
                    let width = g.get().player_w;
                    let items = self.workspace_actions();
                    untracked(|| {
                        view()
                            .w_full()
                            .test_id("detail-action-bar")
                            .flex_row()
                            .gap(px(2.))
                            .items_center()
                            .children(items.into_iter().map(|f| self.action_control(f, width)))
                    })
                }))
                .child((!metadata.is_empty()).then(|| {
                    label(metadata, scale.meta, tokens::MUTED).test_id("detail-stats-line")
                }))
                .child(when(
                    move || self.about_expanded.get(),
                    move || {
                        let current = self.data.get();
                        view()
                            .test_id("detail-inline-description")
                            .w_full()
                            .gap(px(6.))
                            .py(px(8.))
                            .child(
                                text(move || self.player.display_title())
                                    .text_size(px(scale.section))
                                    .text_color(rgb(tokens::INK)),
                            )
                            .child(label(
                                current.video.bvid.to_string(),
                                scale.meta,
                                tokens::MUTED,
                            ))
                            .child(self.links.prose(&current.description, scale.body))
                    },
                ));
        let summary = view()
            .test_id("detail-left-info")
            .absolute()
            .left(move || px(g.get().x))
            .top(move || px(g.get().y + g.get().player_h))
            .w(move || px(g.get().player_w))
            .h(move || px(g.get().summary_h))
            .overflow_hidden()
            .child(if self.comments_enabled() {
                self.main_conversation(byline)
            } else {
                view().flex_1().child(
                    scroll()
                        .element_ref(&self.main_comments)
                        .flex_1()
                        .on_scroll(move |e: &ScrollEvent| {
                            self.main_offset.replace(e.offset.y.0);
                        })
                        .child(byline),
                )
            });
        view()
            .absolute()
            .inset_0()
            .pointer_events(PointerEvents::BoxNone)
            .child(titlebar)
            .child(self.browser.map(|b| {
                view()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .pointer_events(PointerEvents::BoxNone)
                    .child(dynamic(move || b.detail_rail()))
            }))
            .child(summary)
    }
    fn action_control(self, item: Focus, width: f32) -> View {
        let ctx = self.shell.ui_ctx;
        let tv = self.shell.tv;
        let scale = TypeScale::for_distance(ctx.get_untracked().distance);
        let data = self.data.get();
        let video = &data.video;
        let focused = move || self.focus.get() == item;
        let press = move || {
            self.shell.note_touch_input();
            self.submit_workspace(item)
        };
        let compact = width < if tv { 660. } else { 630. };
        let size = if tv { 44. } else { 36. };
        if item == Focus::Author {
            let name = video.owner.clone();
            let row = view()
                .test_id("detail-creator")
                .role(AccessibilityRole::Button)
                .label(format!("打开 {name} 的空间"))
                .on_press(press)
                .flex_row()
                .flex_1()
                .min_w_0()
                .h(px(size))
                .items_center()
                .gap(px(6.))
                .child(rich::avatar(
                    video.owner_avatar.as_deref(),
                    if tv { 32. } else { 28. },
                ))
                .child(
                    label(name, scale.label, tokens::INK)
                        .font_weight(FontWeight::MEDIUM)
                        .min_w_0()
                        .flex_shrink(1.),
                );
            return focus_chrome(row, ctx, focused, || false, tokens::radius::SM);
        }
        if item == Focus::Save {
            return self.saved.compact(self);
        }
        let (id, name, glyph) = match item {
            Focus::Action(b) => b.info(),
            Focus::Download => Button::Download.info(),
            Focus::Notes => ("detail-notes", "笔记", EDIT),
            _ => ("detail-description", "详情", CHEVRON_DOWN),
        };
        let panel = self.workspace.actions();
        let active = move || match (panel, item) {
            (Some(p), Focus::Action(Button::Follow)) => p.following() == Some(true),
            (Some(p), Focus::Action(button)) => p.active(button),
            (_, Focus::Description) => self.about_expanded.get(),
            (_, Focus::Notes) => self.tab.get() == Tab::Notes,
            _ => false,
        };
        let is_follow = item == Focus::Action(Button::Follow);
        let caption = match item {
            Focus::Action(button @ (Button::Coin | Button::Like | Button::Favorite))
                if !compact =>
            {
                let count = button.caption(video.stats.as_ref());
                Some(if width >= 840. && count != name {
                    format!("{name} {count}")
                } else {
                    count
                })
            }
            Focus::Description if !compact => Some(name.to_owned()),
            _ => None,
        };
        let tint = move || {
            rgb(if active() || is_follow {
                tokens::ACCENT
            } else {
                tokens::INK
            })
        };
        let row = view()
            .test_id(id)
            .role(AccessibilityRole::Button)
            .label(name)
            .on_press(press)
            .when(item == Focus::Action(Button::Favorite), |v| {
                v.on_long_press(move || {
                    if let Some(panel) = panel {
                        self.shell.note_touch_input();
                        panel.manage_folders(self);
                    }
                })
            })
            .accessibility_state(move || selection(active() || shows_focus(ctx.get(), focused())))
            .tooltip(kit::controls::icon_hint(name))
            .flex_none()
            .flex_row()
            .gap(px(4.))
            .items_center()
            .justify_center()
            .h(px(size))
            .min_w(px(size))
            .px(px(if compact { 2. } else { 5. }))
            .child((!is_follow).then(|| {
                dynamic(move || {
                    let source = if item == Focus::Description && active() {
                        CHEVRON_UP
                    } else {
                        glyph
                    };
                    icon(source, if tv { 20. } else { 16. }, tint)
                })
            }))
            .child(is_follow.then(|| {
                text(move || if active() { "已关注" } else { "关注" })
                    .text_size(px(scale.meta))
                    .text_color(tint)
                    .number_of_lines(1)
            }))
            .child(caption.map(|caption| {
                text(caption)
                    .text_color(tint)
                    .text_size(px(scale.meta))
                    .number_of_lines(1)
            }));
        focus_chrome(
            row,
            ctx,
            focused,
            move || active() || is_follow,
            tokens::radius::SM,
        )
    }
    fn main_conversation(self, byline: View) -> View {
        let ctx = self.shell.ui_ctx;
        let size = TypeScale::for_distance(ctx.get_untracked().distance).label;
        let selected = move || self.focus.get() == Focus::CommentHeading;
        let title = view()
            .test_id("detail-main-comments")
            .role(AccessibilityRole::Button)
            .label(move || self.comment_title())
            .px(px(6.))
            .h(px(if self.shell.tv { 42. } else { 36. }))
            .flex_row()
            .gap(px(5.))
            .items_center()
            .on_press(move || {
                self.shell.note_touch_input();
                self.focus.set(Focus::CommentHeading);
                self.read_comments.update(|v| *v = !*v);
            })
            .child(
                label(move || self.comment_title(), size, tokens::INK)
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(dynamic(move || {
                icon(
                    if self.read_comments.get() { SMALL } else { BIG },
                    14.,
                    || rgb(tokens::META),
                )
            }));
        let heading = view()
            .w_full()
            .child(byline)
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(focus_chrome(
                        title,
                        ctx,
                        selected,
                        || false,
                        tokens::radius::SM,
                    ))
                    .child(self.discussion.toolbar(
                        move || match self.focus.get() {
                            Focus::CommentTool(tool) => Some(tool),
                            _ => None,
                        },
                        move |t| self.comment_tool(t, false),
                    )),
            )
            .child(self.workspace.actions().map(|_| {
                self.discussion.workspace_editor(
                    self.main_comments,
                    move || self.focus.get() == Focus::Editor,
                    move || self.action_login(),
                )
            }));
        self.discussion.workspace_conversation(
            |list| {
                list.header(heading)
                    .element_ref(&self.main_comments)
                    .on_scroll(move |event: &ScrollEvent| {
                        self.main_offset.replace(event.offset.y.0);
                        if !self.shell.keys.get_untracked()
                            && !self.discussion.in_replies()
                            && keyboard_height().0 == 0.
                        {
                            if event.offset.y.0 > 48. {
                                self.read_comments.set(true);
                            } else if event.offset.y.0 <= 0.
                                && !matches!(self.focus.get_untracked(), Focus::CommentHeading)
                            {
                                self.read_comments.set(false);
                            }
                        }
                    })
                    .on_viewable_items_change(move |event: &ViewableItems| {
                        if let Some((first, _)) = event.viewable {
                            self.main_comment_start.replace(first);
                        }
                    })
                    .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
            },
            move |i| self.focus.get() == Focus::MainComment(i),
            move |i| {
                self.focus.set(Focus::MainComment(i));
                self.discussion.open(i)
            },
            move |i, action| self.focus.get() == Focus::CommentAction(i, action),
            move || self.action_login(),
        )
    }
    pub(super) fn sidebar_recommendations(self) -> View {
        let scale = TypeScale::for_distance(self.shell.policy_untracked().distance);
        view()
            .flex_grow(1.6)
            .basis(px(0.))
            .min_h_0()
            .border_t_1()
            .border_color(tokens::hairline())
            .child(
                label("相关推荐", scale.body, tokens::INK)
                    .font_weight(FontWeight::MEDIUM)
                    .m(px(10.)),
            )
            .child(self.recommendation_rows(false, true))
    }
}
