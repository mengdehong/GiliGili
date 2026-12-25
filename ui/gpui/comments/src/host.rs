use gpui_kit::component::tooltip::ManagedTooltipExt as _;
use std::{collections::BTreeMap, rc::Rc};

use app_core::{
    RequestError,
    accounts::Purpose,
    download,
    comments::{Action, Comment, Pin, Sort, Source},
    links::CommentAnchor,
};
use gpui_kit::{
    AnyElement, App, Context, Div, FontWeight, KeyContext, ListSizingBehavior, Pixels, Rems, Stateful,
    Window,
    assets::IconName,
    base::TextSelection,
    component::{
        Disableable, Selectable, WindowExt,
        button::{Button, ButtonVariants},
        menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
        tooltip::Tooltip,
    },
    div, list,
    prelude::*,
    px, rems, rgb,
};
use url::Url;

use super::{
    CommentsView, Id, Pagination, Panel, Thread, ThreadMode,
    compose::{Destination, Editor, Picker, SendOrigin},
    format,
    sent::{Filter, Sent},
};
use ui_core::{
    actions::Dismiss,
    browser,
    snapshot::Load,
    shortcuts::{
        COMMENT_INPUT_CONTEXT, COMMENT_REPLIES_CONTEXT, CommentCommand, FixedAction, MovePlayerPane,
        SendComment,
    },
};
use ui_kit::ui::{self, rem, scroll_latch::NestedListRouting};

const AVATAR_SIZE: f32 = 32.;
const REPLY_AVATAR_SIZE: f32 = 24.;
const COMMENT_GAP: f32 = 12.;
const COMMENT_PADDING: f32 = 14.;
const REPLY_INDENT: Rems = rem(AVATAR_SIZE + COMMENT_GAP);
#[cfg(test)]
const REPLY_TEXT_INDENT: Rems = rem(REPLY_AVATAR_SIZE + COMMENT_GAP);
const TREE_INDENT: Rems = rem(60.);
const TREE_PADDING: Rems = rem(12.);
const THREAD_PADDING: Rems = rems(0.75);
const PAGE_PADDING: Rems = rems(1.);
const COMMENTS_MAX_WIDTH: Pixels = px(ui_core::preferences::DEFAULT_COMMENT_WIDTH);

pub(super) const INLINE_REPLY_LIMIT: usize = 12;

fn prefetch_comments(rows: Div, append: impl FnOnce(&mut App) + Clone + 'static) -> Div {
    ui::page::on_list_near_bottom(
        rows,
        ui::page::PaginationTrigger::HalfViewportBeforeBottom,
        px(0.),
        append,
    )
}

fn sidebar_viewport(
    frame: &ui::scroll_latch::ScrollFrame<gpui_kit::ElementId>,
    scroll: &gpui_kit::ScrollHandle,
    section: impl IntoElement,
) -> Div {
    frame
        .scroll_area(scroll, div().id("player-sidebar-comments-scroll").child(section), true)
        .size_full()
}

fn nested_picker(
    frame: Option<&ui::scroll_latch::ScrollFrame<gpui_kit::ElementId>>,
    id: &'static str,
    scroll: &gpui_kit::ScrollHandle,
    height: Rems,
    content: impl IntoElement,
) -> Stateful<Div> {
    let picker = div()
        .id(id)
        .max_h(height)
        .overflow_y_scroll()
        .track_scroll(scroll)
        .child(content);
    match frame {
        Some(frame) => frame.chain_vertical_scroll(id.into(), scroll, picker),
        None => picker,
    }
}

impl Render for CommentsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for editor in [Editor::Main, Editor::Reply] {
            let composer = &self.composers[editor];
            let _ = composer
                .settings
                .theme
                .sync(&composer.input, self.palette, ui::scale(window), cx);
        }
        let can_toggle_replies = self.sync_keyboard(window).is_some();
        if self.pending_reveal.is_some() {
            self.keyboard.clear_reveal();
        }
        if self.scroll.presentation == super::CommentsPresentation::PlayerSidebar {
            let frame = self.scroll.latch.frame();
            self.scroll.frame = Some(frame.clone());
            return sidebar_viewport(
                &frame,
                self.scroll.active().target.area(),
                self.section(can_toggle_replies, window, cx),
            )
            .into_any_element();
        }
        let local_frame = self.scroll.page_frame.is_none().then(|| self.scroll.latch.frame());
        self.scroll.frame = self.scroll.page_frame.clone().or_else(|| local_frame.clone());
        if self.source.is_none() {
            return self
                .section(can_toggle_replies, window, cx)
                .when_some(local_frame, |section, frame| frame.observe(section))
                .into_any_element();
        }

        let shell = div()
            .id("content-comments")
            .when_some(self.palette.reading_surface(), |shell, fill| shell.bg(fill))
            .flex_1()
            .min_h_0()
            .px(PAGE_PADDING)
            .py_5();
        let title = match self.source {
            Some(Source::Episode(_) | Source::Season(_) | Source::Media(_)) => "番剧",
            Some(Source::Article(_)) => "专栏",
            _ => "动态",
        };
        let url = self.url.clone();
        let header = flow()
            .justify_between()
            .child(
                div().text_lg().font_weight(FontWeight::SEMIBOLD).child(
                    self.content()
                        .map(|content| content.title.clone())
                        .unwrap_or_else(|| title.into()),
                ),
            )
            .child(
                Button::new("open-content-source")
                    .secondary()
                    .label("打开原内容")
                    .on_click(move |_, _, cx| browser::open(url.as_str(), cx)),
            )
            .when_some(self.source.and_then(bangumi_source), |header, source| {
                header.child(
                    Button::new("cache-bangumi")
                        .secondary()
                        .label(if self.download_panel.is_some() {
                            "收起缓存面板"
                        } else {
                            "缓存番剧"
                        })
                        .on_click(cx.listener(move |view, _, window, cx| {
                            if view.download_panel.take().is_none() {
                                view.download_panel =
                                    Some((view.integrations.download_panel)(source.clone(), window, cx));
                            }
                            cx.notify();
                        })),
                )
            });

        let body = match &self.content {
            Load::Loading => ui::notice(self.palette, "正在加载内容…", None).into_any_element(),
            Load::Failed(error) => self
                .request_notice(
                    "内容加载失败",
                    error,
                    |view, cx| {
                        if !view.sync_reader(cx) {
                            view.start(cx);
                        }
                    },
                    cx,
                )
                .into_any_element(),
            Load::Ready(content) => {
                let bangumi = matches!(
                    self.source,
                    Some(Source::Episode(_) | Source::Season(_) | Source::Media(_))
                );
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .when(!content.description.trim().is_empty(), |body| {
                        let links = BTreeMap::new();
                        let summary = format::comment_body(
                            &content.description,
                            &content.emotes,
                            &BTreeMap::new(),
                            &links,
                            false,
                        );
                        let message =
                            super::inline::Message::from_fragments(summary.fragments, window.rem_size());
                        body.child(
                            div()
                                .id("content-summary")
                                .text_sm()
                                .line_height(message.line_height())
                                .text_color(rgb(self.palette.muted))
                                .child(message.into_text(Vec::new(), true, self.palette)),
                        )
                    })
                    .when(!content.episodes.is_empty(), |body| {
                        body.child(
                            flow().child(
                                Button::new("comment-episodes")
                                    .secondary()
                                    .label(if self.episodes_open {
                                        "收起选集"
                                    } else {
                                        "选择剧集"
                                    })
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.episodes_open = !view.episodes_open;
                                        cx.notify();
                                    })),
                            ),
                        )
                        .when(self.episodes_open, |body| {
                            let width = f32::from(self.content_width(window));
                            let scale = ui::scale(window);
                            let columns = (width / (160. * scale)).floor().clamp(1., 5.) as u16;
                            let grid = ui::grid::CardGrid::fit(width, 6. * scale, columns);
                            let episodes = grid.items(
                                content.episodes.len(),
                                px(30. * scale),
                                cx,
                                |view, index, cx| {
                                    let Load::Ready(content) = &view.content else {
                                        return None;
                                    };
                                    let (episode, title) = content.episodes.get(index)?;
                                    let episode = *episode;
                                    Some(
                                        Button::new(("comment-episode", episode.get() as usize))
                                            .secondary()
                                            .w_full()
                                            .min_w_0()
                                            .tooltip(title.clone())
                                            .child(div().min_w_0().truncate().child(title.clone()))
                                            .selected(view.source == Some(Source::Episode(episode)))
                                            .disabled(view.work.is_some())
                                            .on_click(cx.listener(move |view, _, window, cx| {
                                                view.switch_episode(episode, window, cx);
                                            }))
                                            .into_any_element(),
                                    )
                                },
                            );
                            body.child(nested_picker(
                                self.scroll.frame.as_ref(),
                                "comment-episode-list",
                                &self.scroll.episodes,
                                rem(178.),
                                episodes,
                            ))
                        })
                    })
                    .when(
                        !bangumi || self.prefs.show_bangumi || CommentAnchor::parse(&self.url).is_some(),
                        |body| body.child(self.section(can_toggle_replies, window, cx)),
                    )
                    .into_any_element()
            }
        };
        let shell = shell.child(
            div()
                .w_full()
                .max_w(COMMENTS_MAX_WIDTH)
                .mx_auto()
                .flex()
                .flex_col()
                .gap_4()
                .child(header)
                .children(self.download_panel.clone())
                .child(body),
        );
        let scroll = self.scroll.active().target.area();
        match local_frame {
            Some(frame) => frame.scroll_area(scroll, shell, false),
            None => ui::scroll_area_without_scrollbar(scroll, shell),
        }
        .into_any_element()
    }
}

impl CommentsView {
    pub(super) fn content_width(&self, window: &Window) -> Pixels {
        let width = px(self.width);
        if self.resizable_width && self.scroll.presentation == super::CommentsPresentation::Page {
            return width.max(px(1.));
        }
        let width = if self.source.is_none() {
            width
        } else {
            width - PAGE_PADDING.to_pixels(window.rem_size()) * 2.
        };
        width.clamp(px(1.), COMMENTS_MAX_WIDTH)
    }

    fn switch_episode(&mut self, episode: Id, window: &mut Window, cx: &mut Context<Self>) {
        let source = Source::Episode(episode);
        if self.source == Some(source) {
            return;
        }
        let url = match Url::parse(&format!("https://www.bilibili.com/bangumi/play/ep{episode}")) {
            Ok(url) => url,
            Err(error) => {
                eprintln!("无法生成剧集 {episode} 的评论地址：{error}");
                return;
            }
        };
        self.source = Some(source);
        self.download_panel = None;
        self.url = url;
        self.content = Load::Loading;
        self.page = Load::Loading;
        self.panel = Panel::Comments;
        self.clear_selection();
        self.keyboard.reset();
        self.expanded.clear();
        self.notice = None;
        self.row_notice = None;
        self.episodes_open = false;
        self.request.take();
        self.thread_request.take();
        self.sent = Sent::default();
        self.checks.clear();
        self.composers = super::Composers::new(window, cx);
        self.start(cx);
    }

    fn section(&self, can_toggle_replies: bool, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let show_main = !matches!(self.panel, Panel::Blocked);
        let in_sidebar = self.scroll.presentation == super::CommentsPresentation::PlayerSidebar;
        let count = self.total_count().filter(|_| show_main);
        let busy = self.work.is_some();
        let controls = if show_main {
            flow()
                .child(
                    div()
                        .relative()
                        .when(in_sidebar, |v| v.w_full())
                        .when(!in_sidebar, |v| v.w(rem(if self.sent.available() { 196. } else { 150. })))
                        .child(self.toolbar(in_sidebar, cx))
                        .children(
                            self.shortcut_hints
                                .cap(FixedAction::Comment(CommentCommand::Sort), cx)
                                .map(|cap| cap.absolute().right(px(-4.)).top(px(-6.))),
                        ),
                )
                .when(!in_sidebar && !self.blocked.is_empty(), |bar| {
                    bar.child(
                        Button::new("blocked-authors")
                            .ghost()
                            .label("已屏蔽作者")
                            .disabled(busy)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.thread_request.take();
                                view.panel = Panel::Blocked;
                                view.notice = None;
                                view.scroll_to_top(window, cx);
                            })),
                    )
                })
        } else {
            flow().child(
                Button::new("all-comments")
                    .ghost()
                    .label("返回全部评论")
                    .track_focus(&self.thread_buttons.back)
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, window, cx| view.close_panel(window, cx))),
            )
        };
        let rows = match &self.panel {
            Panel::Comments | Panel::Thread(_) => self.main_rows(window, cx),
            Panel::Blocked => div()
                .flex()
                .flex_col()
                .gap_2()
                .when(self.blocked.is_empty(), |body| {
                    body.child(ui::notice(self.palette, "没有已屏蔽的作者", None))
                })
                .children(self.blocked.iter().map(|blocked| {
                    let uid = blocked.uid;
                    flow().justify_between().child(div().child(blocked.label())).child(
                        Button::new(("unblock-author", uid.get() as usize))
                            .secondary()
                            .label("解除屏蔽")
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.change_block(uid, None, cx);
                            })),
                    )
                }))
                .into_any_element(),
        };
        let heading = (!in_sidebar).then(|| {
            self.section_heading
                .as_ref()
                .and_then(|heading| heading(self.total_count(), window, cx))
                .unwrap_or_else(|| {
                    flow()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(if show_main {
                            "评论"
                        } else {
                            "已屏蔽作者"
                        }))
                        .children(count.map(|count| {
                            div()
                                .text_xs()
                                .text_color(rgb(self.palette.muted))
                                .font_features(ui::tabular_numbers())
                                .child(ui::grouped_count(count))
                        }))
                        .into_any_element()
                })
        });
        let mut key_context = KeyContext::default();
        key_context.add("CommentList");
        if self.player_pane {
            key_context.add("PlayerLists");
        }
        if can_toggle_replies {
            key_context.add(COMMENT_REPLIES_CONTEXT);
        }
        let header = if in_sidebar {
            controls.w_full().gap_x_1()
        } else {
            flow()
                .justify_between()
                .child(
                    div().relative().children(heading).children(
                        self.shortcut_hints
                            .cap(FixedAction::Pane(MovePlayerPane::Down), cx)
                            .map(|cap| cap.absolute().left_full().ml_2().top_1()),
                    ),
                )
                .child(controls)
        };
        div()
            .id("comment-section")
            .key_context(key_context)
            .track_focus(&self.keyboard_focus)
            .on_action(cx.listener(|view, command: &CommentCommand, window, cx| {
                view.keyboard_command(*command, window, cx);
            }))
            .on_action(cx.listener(|view, _: &Dismiss, window, cx| {
                if view.keyboard_thread_focused(window) {
                    view.close_panel(window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .map(|element| self.scroll.active().top.attach(element))
            .w_full()
            .when(!self.resizable_width || in_sidebar, |section| {
                section.max_w(COMMENTS_MAX_WIDTH)
            })
            .mx_auto()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(header)
            .when(show_main, |body| {
                body.child(self.editor(Destination::Main, self.content_width(window), window, cx))
            })
            .children(self.notice.as_ref().map(|notice| {
                div()
                    .text_sm()
                    .text_color(rgb(self.palette.accent))
                    .child(notice.clone())
            }))
            .child(rows)
    }

    pub(super) fn sort_page(&mut self, sort: Sort, cx: &mut Context<Self>) {
        if self.sent.active() {
            self.sent.filter = Filter::Off;
            self.thread_request.take();
            self.panel = Panel::Comments;
            self.clear_selection();
            self.keyboard.reset();
            self.notice = None;
            cx.notify();
        }
        if self.sort != sort {
            self.sort = sort;
            if self.inline_thread().is_none() {
                self.clear_selection();
            }
            if !self.sync_reader(cx) {
                self.load_page(true, cx);
            }
        }
    }

    fn main_rows(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let thread = self.inline_thread();
        let visible = self.feed_entries();
        let count = visible.len();
        let status = match &self.sent.filter {
            Filter::Loading { .. } => Some(self.status(
                "sent-loading",
                ui_nsh_widgets::comments::Status::Disabled("正在加载我的评论…".into()),
            )),
            Filter::Ready(_) | Filter::Failed => None,
            Filter::Off => match &self.page {
                Load::Loading => {
                    Some(self.status("comments-loading", ui_nsh_widgets::comments::Status::Loading))
                }
                Load::Failed(error) => Some(
                    self.request_notice(
                        "评论加载失败",
                        error,
                        |view, cx| {
                            if !view.sync_reader(cx) {
                                view.load_page(true, cx);
                            }
                        },
                        cx,
                    )
                    .into_any_element(),
                ),
                Load::Ready(page) if count == 0 => Some(self.status(
                    "comments-empty",
                    if page.items.is_empty() {
                        ui_nsh_widgets::comments::Status::Empty
                    } else {
                        ui_nsh_widgets::comments::Status::Disabled("本页评论已被过滤".into())
                    },
                )),
                Load::Ready(_) => None,
            },
        };
        let rows = div()
            .flex()
            .flex_col()
            .children(
                thread
                    .filter(|thread| visible.iter().all(|(_, row)| row.id != thread.root))
                    .map(|thread| {
                        self.thread_panel(
                            thread.root,
                            0,
                            Some(thread),
                            self.content_width(window),
                            window,
                            cx,
                        )
                    }),
            )
            .children(self.feed_elements(visible, window, cx))
            .children(status)
            .when(!self.sent.active() && self.history_truncated, |rows| {
                rows.child(self.more_button(
                    "reload-cached-comments",
                    "重新加载评论",
                    self.request.is_some(),
                    |view, cx| {
                        if !view.sync_reader(cx) {
                            view.load_page(true, cx);
                        }
                    },
                    cx,
                ))
            });
        let Some(offset) = self.next_offset() else {
            return rows.into_any_element();
        };
        let rows = match &self.pagination {
            Pagination::Failed(error) => {
                rows.child(self.request_notice("更多评论加载失败", error, Self::append_page, cx))
            }
            Pagination::Manual => rows.child(self.more_button(
                "more-comments",
                "加载更多评论",
                false,
                Self::append_page,
                cx,
            )),
            _ if self.request.is_some() => rows.child(
                div()
                    .pt_2()
                    .text_center()
                    .text_sm()
                    .text_color(rgb(self.palette.muted))
                    .child("正在加载更多评论…"),
            ),
            _ if self.prefetch_offset().is_some() => {
                let owner = cx.weak_entity();
                let offset = offset.to_owned();
                let subject = self.subject();
                let sort = self.sort;
                prefetch_comments(rows, move |cx| {
                    let _ = owner.update(cx, |view, cx| {
                        if view.subject() == subject
                            && view.sort == sort
                            && view.prefetch_offset() == Some(offset.as_str())
                        {
                            view.append_page(cx);
                        }
                    });
                })
            }
            _ => rows,
        };
        rows.into_any_element()
    }

    pub(super) fn feed_row(
        &self,
        row: &Comment,
        separated: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let active = self.inline_thread().filter(|thread| thread.root == row.id);
        let width = self.content_width(window);
        let has_replies = self.can_open_replies(row);
        let preview = has_replies
            && active.is_none()
            && !row.previews.is_empty()
            && (!row.folded || self.expanded.contains(&row.id));
        let content = div()
            .id(("comment-row", row.id.get()))
            .w_full()
            .relative()
            .child(self.card(row, 0, false, width, window, cx))
            .when(preview && self.thread_buttons.opener == Some(row.id), |item| {
                item.track_focus(&self.thread_buttons.open)
            })
            .when(has_replies && !preview, |item| {
                let width = width - REPLY_INDENT.to_pixels(window.rem_size());
                item.child(
                    self.thread_panel(row.id, row.reply_count, active, width, window, cx)
                        .ml(REPLY_INDENT)
                        .mt_1(),
                )
            })
            .children(active.and_then(|thread| {
                self.thread_reveal_marker(thread, cx)
                    .map(|marker| marker.absolute().inset_0())
            }))
            .when_some(active.map(|thread| thread.root), |item, root| {
                item.on_action(cx.listener(move |view, _: &Dismiss, window, cx| {
                    view.dismiss_thread(root, window, cx);
                }))
            })
            .when(active.is_some(), |item| item.child(self.thread_guide(cx)));
        div()
            .w_full()
            .child(content.when(has_replies, |content| content.mb(rem(COMMENT_PADDING))))
            .when(separated, |item| {
                item.child(div().ml(REPLY_INDENT).h(px(1.)).bg(self.palette.panel_border()))
            })
            .into_any_element()
    }

    fn thread_guide(&self, cx: &Context<Self>) -> impl IntoElement {
        let border = self.palette.panel_border().opacity(0.7);
        let accent = rgb(self.palette.accent);
        div()
            .id("collapse-thread-guide")
            .group("thread-guide")
            .absolute()
            .left(rem((AVATAR_SIZE - COMMENT_GAP) / 2.))
            .top(rem(AVATAR_SIZE + COMMENT_PADDING))
            .bottom_0()
            .w(rem(COMMENT_GAP))
            .flex()
            .justify_center()
            .items_stretch()
            .cursor_pointer()
            .role(gpui_kit::accesskit::Role::Button)
            .aria_label("沿引导线收起回复")
            .managed_tooltip(|window, cx| Tooltip::new("点击收起回复").build(window, cx))
            .on_click(cx.listener(|view, _, window, cx| view.close_panel(window, cx)))
            .child(
                div()
                    .w(px(1.))
                    .bg(border)
                    .group_hover("thread-guide", move |line| line.bg(accent)),
            )
    }

    fn thread_panel(
        &self,
        root: Id,
        reply_count: u64,
        thread: Option<&Thread>,
        width: Pixels,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let expanded = thread.is_some();
        let total = match thread.map(|thread| &thread.data) {
            Some(Load::Ready(data)) if reply_count == 0 => data.replies.root.reply_count,
            _ => reply_count,
        };
        let label: String = match (expanded, total) {
            (true, 0) => "收起回复".into(),
            (true, total) => format!("收起 {} 条回复", ui::grouped_count(total)),
            (false, total) => format!("查看 {} 条回复", ui::grouped_count(total)),
        };
        let latest = thread
            .filter(|t| matches!(t.data, Load::Ready(_)))
            .map(|t| t.sort == Sort::New);
        let busy = self.work.is_some();
        let owner = cx.weak_entity();
        let header = div()
            .relative()
            .flex_none()
            .min_w_0()
            .when(self.thread_buttons.opener == Some(root), |v| {
                v.track_focus(&self.thread_buttons.open)
            })
            .child(super::surface::region(
                ("thread-header", root.get()),
                self.palette,
                (label, expanded, latest, busy),
                |(label, expanded, latest, busy), tx, style| {
                    use nsh_core::prelude::*;
                    let tx = stored(tx);
                    ui_nsh_widgets::comments::thread_header(
                        style,
                        label.clone(),
                        *expanded,
                        *latest,
                        *busy,
                        move |action| {
                            let _ = tx.with(|tx| tx.try_send(action));
                        },
                    )
                },
                move |action, _, window, cx| {
                    use ui_nsh_widgets::comments::ThreadAction;
                    let _ = owner.update(cx, |view, cx| match action {
                        ThreadAction::Toggle => view.open_thread_from_list(root, window, cx),
                        _ if view.inline_thread().is_some_and(|t| t.root == root)
                            && view.work.is_none() =>
                        {
                            view.sort_thread(
                                if action == ThreadAction::Hot {
                                    Sort::Hot
                                } else {
                                    Sort::New
                                },
                                cx,
                            )
                        }
                        _ => {}
                    });
                },
            ))
            .when(self.keyboard_row_focused(root, window), |v| {
                v.children(
                    self.shortcut_hints
                        .cap(FixedAction::Comment(CommentCommand::ToggleReplies), cx)
                        .map(|cap| cap.absolute().top_0().left(rem(112.))),
                )
            });
        let border = self.palette.panel_border();
        div()
            .id(("inline-replies", root.get()))
            .min_w_0()
            .flex()
            .flex_col()
            .map(|panel| match thread {
                None => panel.child(header),
                Some(thread) => {
                    let (height, measurement) = self.scroll.active().thread_viewport(window);
                    let width = width - THREAD_PADDING.to_pixels(window.rem_size()) * 2.;
                    panel
                        .max_h(height)
                        .relative()
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .left(rems(-0.25))
                                .rounded_md()
                                .border_1()
                                .border_color(border)
                                .bg(self.palette.surface_fill()),
                        )
                        .child(measurement.absolute().inset_0())
                        .on_action(cx.listener(move |view, _: &Dismiss, window, cx| {
                            view.dismiss_thread(root, window, cx);
                        }))
                        .child(header.border_b_1().border_color(border))
                        .child(self.thread_body(thread, height, width, window, cx))
                }
            })
    }

    fn thread_body(
        &self,
        thread: &Thread,
        height: Pixels,
        width: Pixels,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let body = div().min_w_0().min_h_0().flex().flex_col().px(THREAD_PADDING).pb_2();
        let data = match &thread.data {
            Load::Loading => {
                return body
                    .child(self.status(
                        "reply-loading",
                        ui_nsh_widgets::comments::Status::Disabled("正在加载回复…".into()),
                    ))
                    .into_any_element();
            }
            Load::Failed(error) => {
                return body
                    .child(self.request_notice("回复加载失败", error, Self::load_thread, cx))
                    .into_any_element();
            }
            Load::Ready(replies) => replies,
        };
        let replies = &data.replies;
        let rem_size = window.rem_size();
        let rows = thread.layout_rows(self, self.keyboard_row_to_reveal(window), rem_size);
        let compact =
            rows.len() <= INLINE_REPLY_LIMIT && data.previous().is_none() && replies.next.is_none();
        let empty = rows.is_empty();
        let automatic = thread.time_list() && thread.page_error.is_none();
        let loading = self.thread_request.is_some();
        let scrollbar = super::scroll::ReplyScrollbar::new(thread, data, rem_size);
        let rows = (!empty).then(|| {
            let owner = cx.weak_entity();
            let root = thread.root;
            let pending = ui::scroll_latch::PendingEdges {
                before: automatic && data.previous().is_some(),
                after: automatic && replies.next.is_some(),
            };
            let overscroll = &thread.scroll.overscroll;
            let (travel, glow) = overscroll.frame(&thread.list, pending, self.palette, cx);
            let routing = self.scroll.frame.as_ref().map(|frame| NestedListRouting {
                frame,
                id: ("inline-replies", root.get()).into(),
                pending,
                overscroll: overscroll.clone(),
            });
            let rows = list(thread.list.clone(), move |index, window, cx| {
                owner
                    .update(cx, |view, cx| {
                        let Some(row) = rows.get(index) else {
                            return div().into_any_element();
                        };
                        if let Some(thread) = view.inline_thread()
                            && thread.root == root
                            && let Load::Ready(data) = &thread.data
                            && let Some(comment) = data.replies.items.get(row.index)
                            && comment.id == row.id
                        {
                            reply_row(width, travel, |card_width| {
                                view.card(comment, row.depth, row.branch, card_width, window, cx)
                            })
                        } else {
                            div().into_any_element()
                        }
                    })
                    .unwrap_or_else(|_| div().into_any_element())
            })
            .w_full()
            .min_h_0()
            .max_h(height);
            let rows = if compact {
                rows.with_sizing_behavior(ListSizingBehavior::Infer)
            } else {
                rows.h(height)
            };
            ui::nested_list(&thread.list, rows, &scrollbar, routing)
                .children(glow.map(|glow| glow.absolute().inset_0()))
                .when(automatic && !loading && self.work.is_none(), |list| {
                    list.child(scrollbar.prefetch(root, cx).absolute().inset_0())
                })
        });
        body.when(matches!(thread.mode, ThreadMode::Context(_)), |body| {
            body.child(
                div()
                    .flex_none()
                    .text_sm()
                    .text_color(rgb(self.palette.muted))
                    .child("回复上下文"),
            )
        })
        .children(rows)
        .when(empty && automatic && !loading && self.work.is_none(), |body| {
            body.relative()
                .child(scrollbar.prefetch(thread.root, cx).absolute().inset_0())
        })
        .when(empty && !loading && thread.page_error.is_none(), |body| {
            body.child(ui::notice(
                self.palette,
                if replies.items.is_empty() {
                    "暂无回复"
                } else {
                    "本页回复已被过滤"
                },
                None,
            ))
        })
        .when(loading, |body| {
            body.relative().child(
                div()
                    .when(!empty, |status| status.absolute().bottom_0().right_3())
                    .rounded_sm()
                    .px_2()
                    .bg(self.palette.surface_fill())
                    .text_xs()
                    .text_color(rgb(self.palette.muted))
                    .child(if thread.time_list() {
                        "正在加载回复…"
                    } else {
                        "正在加载全部回复…"
                    }),
            )
        })
        .when_some(thread.page_error.as_ref(), |body, (_, error)| {
            body.child(self.request_notice("回复加载失败", error, Self::load_thread, cx))
        })
        .into_any_element()
    }

    fn card(
        &self,
        row: &Comment,
        depth: usize,
        branch: bool,
        width: Pixels,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let id = row.id;
        let focused = self.keyboard_row_focused(id, window);
        let selected = self.selected == Some(id);
        let palette = self.palette;
        let author = row.author.id;
        let own = self.uid().is_some_and(|uid| author == Some(uid));
        let owner = self.content().and_then(|content| content.owner);
        let can_manage = self.uid().is_some_and(|uid| owner == Some(uid));
        let rem_size = window.rem_size();
        let is_reply = row.root.is_some();
        let avatar = rem(if is_reply { REPLY_AVATAR_SIZE } else { AVATAR_SIZE }).to_pixels(rem_size);
        let gap = rem(COMMENT_GAP).to_pixels(rem_size);
        let tree_indent = tree_text_indent(depth > 0, rem_size);
        let (surface, actions) = self.card_surface(row, branch, window, cx);
        let inline_actions: Rc<[_]> = actions.into();
        let busy = self.work.is_some() || self.request.is_some() || self.thread_request.is_some();
        let copy = row.message.clone();
        let link = self.link_for(row);
        let export = row.clone();
        let author_name = row.author.name.clone();
        let pinned = row.pin == Some(Pin::Owner);
        let anchor = CommentAnchor { id, root: row.root };
        let has_reply_context = row.parent.is_some() && row.parent != row.root;
        let view = cx.weak_entity();
        let seek = self.seek_timestamp.clone();
        let menu = move |mut menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>| {
            let selection = TextSelection::selected_text(window, cx);
            if !selection.is_empty() {
                menu = menu.item(ui::feedback::copy_text_item("复制所选文字", selection));
            }
            let copy = copy.clone();
            let link = link.to_string();
            menu = menu
                .item(ui::feedback::copy_text_item("复制整条评论", copy))
                .item(ui::feedback::copy_text_item("复制评论链接", link));
            if !inline_actions.is_empty() {
                let inline_actions = inline_actions.clone();
                let seek = seek.clone();
                menu = menu.submenu("正文链接", window, cx, move |mut menu, _, _| {
                    for (label, action) in inline_actions.iter() {
                        let item = match action {
                            format::InlineAction::Open(_) | format::InlineAction::Mention(_) => {
                                PopupMenuItem::new(label.clone())
                            }
                            format::InlineAction::Seek(_) => {
                                PopupMenuItem::new(format!("跳转到 {label}"))
                            }
                        };
                        let action = action.clone();
                        let seek = seek.clone();
                        menu = menu.item(item.on_click(move |_, window, cx| {
                            super::inline::activate(&action, seek.as_ref(), None, window, cx);
                        }));
                    }
                    menu
                });
            }
            menu = super::export::menu(menu, &view, &export, window, cx);
            if has_reply_context {
                let handle = view.clone();
                menu = menu.item(PopupMenuItem::new("查看对话上下文").disabled(busy).on_click(
                    move |_, _, cx| {
                        let _ =
                            handle.update(cx, |view, cx| view.thread_mode(ThreadMode::Context(id), cx));
                    },
                ));
            }
            if let Some(mode) = view.upgrade().and_then(|view| {
                view.read(cx)
                    .inline_thread()
                    .filter(|thread| thread.root == id)
                    .map(|thread| thread.mode)
            }) {
                let (label, mode) = match mode {
                    ThreadMode::Tree => ("平铺查看回复", ThreadMode::List),
                    _ => ("按回复关系查看", ThreadMode::Tree),
                };
                let handle = view.clone();
                menu = menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                    let _ = handle.update(cx, |view, cx| view.thread_mode(mode, cx));
                }));
            }
            if own {
                let handle = view.clone();
                menu = menu.item(PopupMenuItem::new("检查可见性").on_click(move |_, _, cx| {
                    let _ = handle.update(cx, |view, cx| {
                        if view.writer(cx).is_some() {
                            view.check_visibility(anchor, false, cx);
                        }
                    });
                }));
            }
            if own || can_manage {
                let handle = view.clone();
                let message = export.message.clone();
                menu = menu.item(PopupMenuItem::new("删除").on_click(move |_, window, cx| {
                    let _ = handle.update(cx, |view, cx| {
                        view.confirm_delete(id, &message, window, cx);
                    });
                }));
            }
            if can_manage && !is_reply {
                let handle = view.clone();
                menu = menu.item(PopupMenuItem::new(if pinned { "取消置顶" } else { "置顶" }).on_click(
                    move |_, window, cx| {
                        let _ = handle
                            .update(cx, |view, cx| view.action(id, Action::Pin(!pinned), window, cx));
                    },
                ));
            }
            if !own {
                let handle = view.clone();
                let report_author = author.map(|uid| (uid, author_name.clone()));
                menu = menu.item(PopupMenuItem::new("举报").on_click(move |_, window, cx| {
                    let _ = handle.update(cx, |view, cx| {
                        view.start_report(id, report_author.clone(), window, cx);
                    });
                }));
                if let Some(uid) = author {
                    let handle = view.clone();
                    let name = author_name.clone();
                    menu =
                        menu.item(PopupMenuItem::new("屏蔽评论作者").on_click(move |_, window, cx| {
                            let _ = handle.update(cx, |view, cx| {
                                if view.change_block(uid, Some(&name), cx) {
                                    window.push_notification(format!("已在本地屏蔽 {name} 的评论"), cx);
                                }
                            });
                        }));
                }
            }
            menu
        };
        let menu_button = ui::page::icon_button("comment-menu", IconName::Ellipsis, "更多")
            .dropdown_menu_with_anchor(gpui_kit::Anchor::TopCenter, menu.clone());
        let card = div()
            .id(("comment-card", id.get()))
            .relative()
            .min_w_0()
            .w_full()
            .when(depth > 0, |card| {
                card.ml(TREE_INDENT)
                    .border_l_1()
                    .border_color(palette.panel_border())
                    .pl(TREE_PADDING)
                    .w((width - tree_indent).max(px(1.)))
            })
            .when(self.keyboard_row_to_reveal(window) == Some(id), |card| {
                card.child(self.keyboard_reveal_marker(id, cx).absolute().inset_0())
            })
            .when(selected && self.pending_reveal == Some(id), |card| {
                self.track_selected_card(card, id, cx)
            })
            .child(
                div()
                    .relative()
                    .child(surface)
                    .child(div().absolute().top_1().right_1().child(menu_button)),
            )
            .when(focused, |card| {
                card.child(
                    flow().children(
                        [CommentCommand::Like, CommentCommand::Reply, CommentCommand::OpenPicture]
                            .into_iter()
                            .filter_map(|command| {
                                self.shortcut_hints.cap(FixedAction::Comment(command), cx)
                            }),
                    ),
                )
            })
            .when(self.composers.replying_to(id), |card| {
                card.child(div().ml(avatar + gap).child(self.editor(
                    Destination::Reply(id),
                    width - avatar - gap - tree_indent,
                    window,
                    cx,
                )))
            })
            .children(self.row_notice.as_ref().filter(|(target, _)| *target == id).map(
                |(_, notice)| div().text_sm().text_color(rgb(palette.accent)).child(notice.clone()),
            ));
        card.context_menu(menu)
    }

    fn editor(
        &self,
        destination: Destination,
        _width: Pixels,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let editor = destination.editor();
        let composer = &self.composers[editor];
        let focused = composer.focus.contains_focused(window, cx);
        div()
            .id("comment-draft")
            .when(editor == Editor::Main, |v| self.scroll.active().draft.attach(v))
            .relative()
            .track_focus(&composer.focus)
            .flex()
            .flex_col()
            .min_w_0()
            .w_full()
            .when(composer.picker == Some(Picker::Emotes), |draft| {
                draft.on_action(cx.listener(move |view, _: &Dismiss, window, cx| {
                    view.dismiss_emotes(editor, window, cx)
                }))
            })
            .child(
                div()
                    .relative()
                    .key_context(COMMENT_INPUT_CONTEXT)
                    .on_action(cx.listener(move |view, _: &SendComment, window, cx| {
                        if !view.composers[editor].composing {
                            view.send(destination, SendOrigin::Shortcut, window, cx);
                        }
                    }))
                    .child(self.field(editor, cx))
                    .when(editor == Editor::Main && !focused, |v| {
                        v.children(
                            self.shortcut_hints
                                .cap(FixedAction::Comment(CommentCommand::Compose), cx)
                                .map(|cap| cap.absolute().right_2().top_2()),
                        )
                    }),
            )
            .children(composer.notice.as_ref().map(|notice| {
                div()
                    .px_2()
                    .text_sm()
                    .text_color(rgb(self.palette.accent))
                    .child(notice.clone())
            }))
    }

    fn status(&self, id: &'static str, state: ui_nsh_widgets::comments::Status) -> AnyElement {
        super::surface::region(
            id,
            self.palette,
            state,
            |state, _: async_channel::Sender<()>, style| {
                ui_nsh_widgets::comments::status(style, state.clone(), || false, || {})
            },
            |_, _, _, _| {},
        )
    }
    pub(super) fn request_notice(
        &self,
        title: &'static str,
        error: &RequestError,
        retry: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Div {
        use ui_nsh_widgets::comments::Status;
        if error.needs_sign_in() {
            let login =
                (self.integrations.login_button)("login-comments", Purpose::Main, cx, |view, _, cx| {
                    if !view.sync_reader(cx) {
                        view.start(cx);
                    }
                });
            return div()
                .child(self.status(title, Status::Disabled("登录后查看评论".into())))
                .child(login);
        }
        let message = format!("{title} · {error}");
        if !error.can_retry() {
            return div().child(self.status(title, Status::Disabled(message)));
        }
        let owner = cx.weak_entity();
        div().child(super::surface::region(
            title,
            self.palette,
            Status::Error(message),
            |state, send, style| {
                ui_nsh_widgets::comments::status(
                    style,
                    state.clone(),
                    || false,
                    move || {
                        let _ = send.try_send(());
                    },
                )
            },
            move |(), _, _, cx| {
                let _ = owner.update(cx, |view, cx| retry(view, cx));
            },
        ))
    }

    fn more_button(
        &self,
        id: &'static str,
        title: &'static str,
        loading: bool,
        load: fn(&mut Self, &mut Context<Self>),
        cx: &Context<Self>,
    ) -> Div {
        div().flex().justify_center().pt_2().child(
            Button::new(id)
                .secondary()
                .label(if loading { "加载中…" } else { title })
                .disabled(loading || self.work.is_some())
                .on_click(cx.listener(move |view, _, _, cx| load(view, cx))),
        )
    }
}

fn flow() -> Div {
    div().flex().flex_wrap().items_center().gap_x_2().gap_y_1()
}

fn reply_row<E: IntoElement>(
    width: Pixels,
    travel: Pixels,
    card: impl FnOnce(Pixels) -> E,
) -> AnyElement {
    let scrollbar = px(ui::theme::SCROLLBAR_TRACK_WIDTH);
    let row = div().w_full().max_w(width).pr(scrollbar);
    let card = card((width - scrollbar).max(px(1.)));
    if travel == Pixels::ZERO {
        row.child(card)
    } else {
        row.child(div().relative().top(travel).child(card))
    }
    .into_any_element()
}

fn tree_text_indent(nested: bool, rem_size: Pixels) -> Pixels {
    if nested {
        (TREE_INDENT + TREE_PADDING).to_pixels(rem_size) + px(1.)
    } else {
        Pixels::ZERO
    }
}

fn bangumi_source(source: Source) -> Option<download::Source> {
    match source {
        Source::Episode(id) => Some(download::Source::Episode(id)),
        Source::Season(id) => Some(download::Source::Season(id)),
        Source::Media(id) => Some(download::Source::Media(id)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use super::*;
    use gpui_kit::{TestAppContext, TestDispatcher};

    #[test]
    fn comments_prefetch_with_half_a_viewport_left_in_both_scroll_containers() {
        use gpui_kit::{ListAlignment, ListState, ScrollHandle, point, size};

        struct Feed {
            in_list: bool,
            height: Pixels,
            loaded: Rc<Cell<bool>>,
        }

        impl Render for Feed {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let height = self.height;
                let signal = self.loaded.clone();
                let rows = move || {
                    let signal = signal.clone();
                    prefetch_comments(div().w_full().child(div().h(height)), move |_| {
                        signal.set(true);
                    })
                    .into_any_element()
                };
                if self.in_list {
                    let state = ListState::new(1, ListAlignment::Top, px(480.));
                    list(state, move |_, _, _| rows()).size_full().into_any_element()
                } else {
                    div()
                        .id("comments")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&ScrollHandle::new())
                        .child(rows())
                        .into_any_element()
                }
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let cx = app.add_empty_window();
        for in_list in [false, true] {
            for (height, expected) in [(601., false), (600., true), (240., true)] {
                let loaded = Rc::new(Cell::new(false));
                let feed = cx.update(|_, cx| {
                    cx.new(|_| Feed {
                        in_list,
                        height: px(height),
                        loaded: loaded.clone(),
                    })
                });
                cx.draw(point(px(0.), px(0.)), size(px(360.), px(400.)), |_, _| {
                    feed.clone().into_any_element()
                });
                assert_eq!(loaded.get(), expected, "in_list={in_list} height={height}");
            }
        }
    }

    #[test]
    fn nested_episode_picker_keeps_each_scroll_gesture_in_its_starting_view() {
        use crate::CommentScroll;
        use gpui_kit::{ScrollDelta, ScrollEvent, ScrollHandle, ScrollSource, TouchPhase, point};

        struct Page(CommentScroll, ScrollHandle);

        impl Render for Page {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let frame = self.0.latch.frame();
                div().size(px(300.)).flex().child(
                    frame.scroll_area(
                        self.0.active().target.area(),
                        div()
                            .id("page")
                            .child(div().h(px(100.)))
                            .child(nested_picker(
                                Some(&frame),
                                "comment-emote-grid",
                                &self.1,
                                rem(100.),
                                div().h(px(500.)),
                            ))
                            .child(div().h(px(500.))),
                        false,
                    ),
                )
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let page = ScrollHandle::new();
        let grid = ScrollHandle::new();
        let (_, cx) = app.add_window_view(|_, _| Page(CommentScroll::new(page.clone()), grid.clone()));
        cx.run_until_parked();
        let mut scroll = |source, phase, dy| {
            cx.simulate_event(ScrollEvent {
                position: point(px(50.), px(80.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                source,
                touch_phase: phase,
                ..Default::default()
            });
        };
        scroll(ScrollSource::Trackpad, TouchPhase::Started, -40.);
        scroll(ScrollSource::Trackpad, TouchPhase::Moved, -10.);
        assert_eq!(page.offset().y, px(-50.));
        assert_eq!(grid.offset().y, px(0.));
        scroll(ScrollSource::Trackpad, TouchPhase::Ended, 0.);
        scroll(ScrollSource::Trackpad, TouchPhase::Started, -20.);
        assert_eq!(grid.offset().y, px(-20.));
        assert_eq!(page.offset().y, px(-50.));
        scroll(ScrollSource::Trackpad, TouchPhase::Ended, 0.);
        scroll(ScrollSource::Wheel, TouchPhase::Moved, 20.);
        assert_eq!(grid.offset().y, px(0.));
        assert_eq!(page.offset().y, px(-50.));
        scroll(ScrollSource::Wheel, TouchPhase::Moved, 10.);
        assert_eq!(grid.offset().y, px(0.));
        assert_eq!(page.offset().y, px(-40.));
        scroll(ScrollSource::Wheel, TouchPhase::Moved, -6.);
        scroll(ScrollSource::Wheel, TouchPhase::Moved, 15.);
        assert_eq!(grid.offset().y, px(0.));
        assert_eq!(page.offset().y, px(-31.));
        scroll(ScrollSource::Touch, TouchPhase::Started, -20.);
        scroll(ScrollSource::Touch, TouchPhase::Ended, 0.);
        scroll(ScrollSource::Touch, TouchPhase::Moved, -500.);
        scroll(ScrollSource::Touch, TouchPhase::Moved, -50.);
        scroll(ScrollSource::Touch, TouchPhase::Ended, -1.);
        assert_eq!(grid.offset().y, -grid.max_offset().y);
        assert_eq!(page.offset().y, px(-31.));
        scroll(ScrollSource::Touch, TouchPhase::Started, -20.);
        scroll(ScrollSource::Touch, TouchPhase::Ended, 0.);
        assert_eq!(page.offset().y, px(-51.));
        cx.simulate_event(ScrollEvent {
            position: point(px(50.), px(80.)),
            delta: ScrollDelta::Pixels(point(px(40.), px(0.))),
            source: ScrollSource::Touch,
            touch_phase: TouchPhase::Started,
            ..Default::default()
        });
        assert_eq!(grid.offset().y, -grid.max_offset().y);
        assert_eq!(page.offset().y, px(-51.));
    }

    #[test]
    fn cached_sidebar_viewport_follows_the_panel_instead_of_comment_width() {
        use gpui_kit::{ScrollHandle, StyleRefinement, point, size};

        struct Comments(ScrollHandle, Pixels);

        impl Render for Comments {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                sidebar_viewport(
                    &ui::scroll_latch::ScrollLatch::default().frame(),
                    &self.0,
                    div().w(self.1).h(px(700.)),
                )
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let cx = app.add_empty_window();
        let scroll = ScrollHandle::new();
        let comments = cx.update(|_, cx| cx.new(|_| Comments(scroll.clone(), px(0.))));
        for (width, content) in [(360., 90.), (360., 560.), (270., 90.)] {
            cx.update(|_, cx| {
                comments.update(cx, |view, cx| {
                    view.1 = px(content);
                    cx.notify();
                })
            });
            let panel = size(px(width), px(400.));
            cx.draw(point(px(0.), px(0.)), panel, |_, _| {
                div().size_full().flex().flex_col().child(
                    comments
                        .clone()
                        .cached(StyleRefinement::default().min_h_0().flex_1().w_full()),
                )
            });
            assert_eq!(scroll.bounds().size, panel);
        }
    }

    #[test]
    fn reply_bounce_moves_the_card_without_resizing_the_row() {
        use gpui_kit::{canvas, point, size};

        let mut cx = TestAppContext::build(TestDispatcher::new(0), None);
        let cx = cx.add_empty_window();
        for travel in [px(0.), px(12.), px(-12.), px(0.)] {
            let card = Rc::new(Cell::new(None));
            let next = Rc::new(Cell::new(None));
            let card_top = card.clone();
            let next_top = next.clone();
            cx.draw(point(px(0.), px(0.)), size(px(360.), px(200.)), |_, _| {
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .child(reply_row(px(360.), travel, |_| {
                        canvas(move |bounds, _, _| card_top.set(Some(bounds.top())), |_, _, _, _| ())
                            .w_full()
                            .h(px(72.))
                    }))
                    .child(
                        canvas(move |bounds, _, _| next_top.set(Some(bounds.top())), |_, _, _, _| ())
                            .w_full()
                            .h(px(30.)),
                    )
                    .into_any_element()
            });
            assert_eq!(card.get(), Some(travel));
            assert_eq!(next.get(), Some(px(72.)));
        }
    }

    #[test]
    fn long_replies_wrap_before_the_scrollbar() {
        use gpui_kit::{AvailableSpace, point, size};

        let mut cx = TestAppContext::build(TestDispatcher::new(0), None);
        let cx = cx.add_empty_window();
        for (width, nested, available) in [
            (px(360.), false, AvailableSpace::Definite(px(360.))),
            (px(270.), true, AvailableSpace::Definite(px(270.))),
            (px(360.), true, AvailableSpace::MaxContent),
        ] {
            let text = ui::inline_text(
                format!("{}{}", ui::INLINE_OBJECT, "这是一条很长的回复".repeat(12)),
                vec![],
                vec![(0, px(22.))],
            );
            let layout = text.layout().clone();
            let space = size(available, AvailableSpace::MinContent);
            cx.draw(point(px(0.), px(0.)), space, |_, _| {
                reply_row(width, Pixels::ZERO, |_| {
                    div()
                        .flex()
                        .min_w_0()
                        .when(nested, |row| row.ml(TREE_INDENT).border_l_1().pl(TREE_PADDING))
                        .child(div().w(REPLY_TEXT_INDENT).flex_none())
                        .child(div().flex_1().min_w_0().child(text))
                })
            });
            assert!(layout.bounds().right() <= width - px(ui::theme::SCROLLBAR_TRACK_WIDTH));
            assert!(!layout.line_layouts()[0].wrap_boundaries().is_empty());
        }
    }
}
