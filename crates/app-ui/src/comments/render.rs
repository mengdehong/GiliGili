use std::{collections::BTreeMap, ops::Range, sync::Arc};

use app_core::{
    article::ArticleSource,
    comments::{Action, Comment, Emote, Pin, Sort, Source, Vote},
    links::{CommentAnchor, SpaceLink},
};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, Div, FontWeight, HighlightStyle, ObjectFit, Stateful,
    Window,
    base::{SelectableText, TextSelection},
    component::{
        Disableable, Icon, Selectable, Sizable,
        button::{Button, ButtonVariants},
        input::{Input, Textarea},
        menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};
use url::Url;

use super::{
    CommentsView, Id, Panel, SECTION_WIDTH, Thread, ThreadMode, compose::Picker, format, scroll_to,
};
use crate::ui::{self, Load};
use crate::{
    OpenSpace,
    article_view::OpenArticleLink,
    download_panel::{DownloadPanel, bangumi_source},
};

impl Render for CommentsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.scroll_to_selected {
            self.scroll_to_selected = false;
            scroll_to(&self.selected_anchor, window, cx);
        }
        if self.source.is_none() {
            return self.section(window, cx).into_any_element();
        }

        let shell = div()
            .id("content-comments")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px_4()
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
                    .on_click(move |_, window, cx| crate::webview::open(url.as_str(), window, cx)),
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
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if view.download_panel.take().is_none() {
                                view.download_panel =
                                    Some(cx.new(|cx| DownloadPanel::new(source.clone(), cx)));
                            }
                            cx.notify();
                        })),
                )
            });

        let body = match &self.content {
            Load::Loading => ui::notice(self.palette, "正在加载内容…", None).into_any_element(),
            Load::Failed(error) if error.needs_sign_in() => ui::status(
                self.palette,
                ui::Notice::SignIn,
                "登录后查看此评论",
                Some(&error.to_string()),
            )
            .child(crate::account_view::login_button(
                "login-comment-content",
                app_core::accounts::Purpose::Main,
                cx,
                |view, _, cx| {
                    if !view.sync_reader(cx) {
                        view.start(cx);
                    }
                },
            ))
            .into_any_element(),
            Load::Failed(error) => self
                .retry(
                    "内容加载失败",
                    error.to_string(),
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
                        let text = without_emote_tokens(&content.description, &content.emotes);
                        body.when(!text.trim().is_empty(), |body| {
                            body.child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(self.palette.muted))
                                    .child(SelectableText::new("content-summary", text)),
                            )
                        })
                    })
                    .children(self.resources(
                        None,
                        &content.description,
                        &content.emotes,
                        &BTreeMap::new(),
                        &BTreeMap::new(),
                        cx,
                    ))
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
                            body.child(
                                div()
                                    .id("comment-episode-list")
                                    .max_h(px(178.))
                                    .overflow_y_scroll()
                                    .child(flow().children(content.episodes.iter().map(
                                        |(episode, title)| {
                                            let episode = *episode;
                                            Button::new(("comment-episode", episode.get() as usize))
                                                .secondary()
                                                .label(title.clone())
                                                .selected(
                                                    self.source == Some(Source::Episode(episode)),
                                                )
                                                .disabled(self.work.is_some())
                                                .on_click(cx.listener(
                                                    move |view, _, window, cx| {
                                                        view.switch_episode(episode, window, cx);
                                                    },
                                                ))
                                        },
                                    ))),
                            )
                        })
                    })
                    .when(
                        !bangumi
                            || self.prefs.show_bangumi
                            || CommentAnchor::parse(&self.url).is_some(),
                        |body| body.child(self.section(window, cx)),
                    )
                    .into_any_element()
            }
        };
        shell
            .child(
                div()
                    .w_full()
                    .max_w(px(940.))
                    .mx_auto()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(header)
                    .children(self.download_panel.clone())
                    .child(body),
            )
            .into_any_element()
    }
}

impl CommentsView {
    fn switch_episode(&mut self, episode: Id, window: &mut Window, cx: &mut Context<Self>) {
        let source = Source::Episode(episode);
        if self.source == Some(source) {
            return;
        }
        self.source = Some(source);
        self.download_panel = None;
        self.url = Url::parse(&format!(
            "https://www.bilibili.com/bangumi/play/ep{episode}"
        ))
        .expect("episode id forms a valid URL");
        self.content = Load::Loading;
        self.page = Load::Loading;
        self.panel = Panel::Comments;
        self.selected = None;
        self.expanded.clear();
        self.notice = None;
        self.row_notice = None;
        self.emote_hint = None;
        self.episodes_open = false;
        self.request.take();
        self.checks.clear();
        self.composer = super::Composer::new(self.scroll.clone(), window, cx);
        self.start(cx);
    }

    fn section(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let title = match &self.panel {
            Panel::Comments => match &self.page {
                Load::Ready(page) => page
                    .total
                    .map_or_else(|| "评论".into(), |total| format!("评论 · {total}")),
                _ => "评论".into(),
            },
            Panel::Thread(_) => "楼中楼".into(),
            Panel::Sent { .. } => "已发送评论".into(),
            Panel::Blocked => "已屏蔽作者".into(),
        };
        let busy = self.work.is_some();
        let controls = if matches!(self.panel, Panel::Comments) {
            flow()
                .child(
                    Button::new("comments-hot")
                        .ghost()
                        .label("热门")
                        .selected(self.sort == Sort::Hot)
                        .disabled(busy)
                        .on_click(cx.listener(|view, _, _, cx| view.sort_page(Sort::Hot, cx))),
                )
                .child(
                    Button::new("comments-new")
                        .ghost()
                        .label("最新")
                        .selected(self.sort == Sort::New)
                        .disabled(busy)
                        .on_click(cx.listener(|view, _, _, cx| view.sort_page(Sort::New, cx))),
                )
                .child(
                    Button::new("comments-refresh")
                        .ghost()
                        .label("刷新")
                        .disabled(busy)
                        .on_click(cx.listener(|view, _, _, cx| {
                            if !view.sync_reader(cx) {
                                view.load_page(true, cx);
                            }
                        })),
                )
                .child(
                    Button::new("sent-comments")
                        .ghost()
                        .label("已发送")
                        .disabled(busy)
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.sent(false, cx);
                            view.scroll_to_top(window, cx);
                        })),
                )
                .when(!self.blocked.is_empty(), |bar| {
                    bar.child(
                        Button::new("blocked-authors")
                            .ghost()
                            .label("已屏蔽作者")
                            .disabled(busy)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.request.take();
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
            Panel::Comments => self.main_rows(window, cx),
            Panel::Thread(thread) => self.thread_view(thread, window, cx),
            Panel::Sent { rows, more } => self.sent_view(rows, *more, cx),
            Panel::Blocked => div()
                .flex()
                .flex_col()
                .gap_2()
                .when(self.blocked.is_empty(), |body| {
                    body.child(ui::notice(self.palette, "没有已屏蔽的作者", None))
                })
                .children(self.blocked.iter().map(|blocked| {
                    let uid = blocked.uid;
                    flow()
                        .justify_between()
                        .child(div().child(blocked.label()))
                        .child(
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
        div()
            .id("comment-section")
            .anchor_scroll(Some(self.top.clone()))
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_3()
            .max_w(px(if self.source.is_none() {
                SECTION_WIDTH
            } else {
                720.
            }))
            .when(self.source.is_some(), |section| section.mx_auto())
            .child(
                flow()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .font_features(ui::tabular_numbers())
                            .child(title),
                    )
                    .child(controls),
            )
            .when(
                matches!(self.panel, Panel::Comments | Panel::Thread(_)),
                |body| body.child(self.editor(cx)),
            )
            .children(self.notice.as_ref().map(|notice| {
                div()
                    .text_sm()
                    .text_color(rgb(self.palette.accent))
                    .child(notice.clone())
            }))
            .child(rows)
    }

    fn sort_page(&mut self, sort: Sort, cx: &mut Context<Self>) {
        if self.sort != sort {
            self.sort = sort;
            self.selected = None;
            if !self.sync_reader(cx) {
                self.load_page(true, cx);
            }
        }
    }

    fn main_rows(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        match &self.page {
            Load::Loading => ui::notice(self.palette, "正在加载评论…", None).into_any_element(),
            Load::Failed(error) if error.needs_sign_in() => ui::status(
                self.palette,
                ui::Notice::SignIn,
                "登录后查看此评论",
                Some(&error.to_string()),
            )
            .child(crate::account_view::login_button(
                "login-comment-list",
                app_core::accounts::Purpose::Main,
                cx,
                |view, _, cx| {
                    if !view.sync_reader(cx) {
                        view.load_page(true, cx);
                    }
                },
            ))
            .into_any_element(),
            Load::Failed(error) => self
                .retry(
                    "评论加载失败",
                    error.to_string(),
                    |view, cx| {
                        if !view.sync_reader(cx) {
                            view.load_page(true, cx);
                        }
                    },
                    cx,
                )
                .into_any_element(),
            Load::Ready(page) => {
                let visible = page
                    .items
                    .iter()
                    .filter(|row| self.visible(row) || self.selected == Some(row.id));
                let count = visible.clone().count();
                div()
                    .flex()
                    .flex_col()
                    .when(count == 0, |rows| {
                        rows.child(ui::notice(
                            self.palette,
                            if page.items.is_empty() {
                                "暂无评论"
                            } else {
                                "本页评论已被过滤"
                            },
                            None,
                        ))
                    })
                    .children(visible.enumerate().map(|(index, row)| {
                        div()
                            .when(index + 1 < count, |item| {
                                item.border_b_1().border_color(rgb(self.palette.border))
                            })
                            .child(self.card(row, 0, false, window, cx))
                    }))
                    .when(page.next.is_some(), |rows| {
                        rows.child(self.more_button(
                            "more-comments",
                            "加载更多评论",
                            |view, cx| {
                                if !view.sync_reader(cx) {
                                    view.load_page(false, cx);
                                }
                            },
                            cx,
                        ))
                    })
                    .into_any_element()
            }
        }
    }

    fn thread_view(&self, thread: &Thread, window: &Window, cx: &Context<Self>) -> AnyElement {
        let replies = match &thread.data {
            Load::Loading => {
                return ui::notice(self.palette, "正在加载楼中楼…", None).into_any_element();
            }
            Load::Failed(error) => {
                return self
                    .retry("楼中楼加载失败", error.to_string(), Self::load_thread, cx)
                    .into_any_element();
            }
            Load::Ready(replies) => replies,
        };
        let rows = thread.rows(usize::from(self.prefs.fold_depth), |row| {
            self.visible(row) || self.selected == Some(row.id)
        });
        let controls = flow()
            .child(
                Button::new("thread-hot")
                    .ghost()
                    .label("按热度")
                    .selected(thread.sort == Sort::Hot)
                    .disabled(self.request.is_some() || self.work.is_some())
                    .on_click(cx.listener(|view, _, _, cx| view.sort_thread(Sort::Hot, cx))),
            )
            .child(
                Button::new("thread-new")
                    .ghost()
                    .label("按时间")
                    .selected(thread.sort == Sort::New)
                    .disabled(self.request.is_some() || self.work.is_some())
                    .on_click(cx.listener(|view, _, _, cx| view.sort_thread(Sort::New, cx))),
            )
            .child(
                Button::new("thread-flat")
                    .ghost()
                    .label("平铺")
                    .selected(thread.mode == ThreadMode::List)
                    .on_click(cx.listener(|view, _, _, cx| view.thread_mode(ThreadMode::List, cx))),
            )
            .child(
                Button::new("thread-tree")
                    .ghost()
                    .label("线程")
                    .selected(thread.mode == ThreadMode::Tree)
                    .disabled(self.request.is_some() || self.work.is_some())
                    .on_click(cx.listener(|view, _, _, cx| view.thread_mode(ThreadMode::Tree, cx))),
            )
            .when(replies.next.is_none(), |bar| {
                let export = std::iter::once((replies.root.clone(), 0))
                    .chain(
                        thread
                            .rows(0, |row| self.visible(row))
                            .into_iter()
                            .map(|row| (row.comment.clone(), row.depth)),
                    )
                    .collect::<Vec<_>>();
                bar.child(
                    Button::new("export-thread")
                        .ghost()
                        .label("保存评论链 PNG")
                        .disabled(self.work.is_some())
                        .on_click(
                            cx.listener(move |view, _, _, cx| view.export(export.clone(), cx)),
                        ),
                )
            });
        div()
            .flex()
            .flex_col()
            .child(self.card(&replies.root, 0, false, window, cx))
            .child(controls)
            .when(matches!(thread.mode, ThreadMode::Context(_)), |body| {
                body.child(
                    div()
                        .text_sm()
                        .text_color(rgb(self.palette.muted))
                        .child("回复上下文"),
                )
            })
            .when(
                replies.next.is_some() && self.request.is_some() && thread.mode != ThreadMode::List,
                |body| {
                    body.child(
                        div()
                            .text_sm()
                            .text_color(rgb(self.palette.muted))
                            .child("正在加载全部回复…"),
                    )
                },
            )
            .children(
                rows.into_iter()
                    .map(|row| self.card(row.comment, row.depth, row.branch, window, cx)),
            )
            .when(replies.items.is_empty(), |body| {
                body.child(ui::notice(self.palette, "暂无回复", None))
            })
            .when(replies.next.is_some(), |body| {
                body.child(self.more_button("more-replies", "加载更多回复", Self::load_thread, cx))
            })
            .into_any_element()
    }

    fn card(
        &self,
        row: &Comment,
        depth: usize,
        branch: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let id = row.id;
        let selected = self.selected == Some(id);
        let palette = self.palette;
        let author = row.author.id;
        let own = self.uid().is_some_and(|uid| author == Some(uid));
        let owner = self.content().and_then(|content| content.owner);
        let can_manage = self.uid().is_some_and(|uid| owner == Some(uid));
        let is_publisher = author.is_some() && author == owner;
        let expanded = self.expanded.contains(&id);
        let platform_fold = row.folded && !expanded;
        let text_width = (self.width - 110. - depth.min(6) as f32 * 14.).clamp(100., 800.);
        let lines = usize::from(self.prefs.fold_lines);
        let message = super::inline::Message::new(&row.message, &row.emotes);
        let long = message.exceeds_lines(px(text_width), lines, window);
        let clamped = long && !expanded;
        let tokens = row.mentions.keys().map(|name| format!("@{name}"))
            .chain(row.links.keys().cloned()).collect();
        let linked = self.resources(
            Some(id),
            &row.message,
            &BTreeMap::new(),
            &row.mentions,
            &row.links,
            cx,
        );
        let card = div()
            .id(("comment-card", id.get() as usize))
            .when(selected, |card| {
                card.anchor_scroll(Some(self.selected_anchor.clone()))
                    .bg(rgb(palette.hover))
            })
            .ml(px(if depth > 0 { 60. } else { 0. }))
            .min_w_0()
            .flex()
            .gap_3()
            .py(px(if depth > 0 { 4. } else { 12. }))
            .border_color(rgb(palette.border))
            .when(depth > 0, |card| card.border_l_1().pl(px(12.)))
            .child(
                div()
                    .size(px(32.))
                    .flex_none()
                    .rounded_full()
                    .overflow_hidden()
                    .child(ui::avatar(row.author.avatar.as_ref())),
            );
        let name = match author {
            Some(uid) => Button::new(("comment-author", id.get() as usize))
                .ghost()
                .label(row.author.name.clone())
                .on_click(move |_, window, cx| {
                    window.dispatch_action(Box::new(OpenSpace(SpaceLink::home(uid))), cx);
                })
                .into_any_element(),
            None => div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(row.author.name.clone())
                .into_any_element(),
        };
        let author_bar = flow()
            .child(name)
            .when(is_publisher, |bar| {
                bar.child(ui::badge(palette, "UP 主", None, false))
            })
            .when(row.author.vip, |bar| {
                bar.child(ui::badge(palette, "大会员", None, false))
            })
            .when(row.pin.is_some(), |bar| {
                bar.child(ui::badge(palette, "置顶", Some(palette.info), false))
            })
            .when(row.author_liked, |bar| {
                bar.child(ui::badge(palette, "UP 主点赞", None, false))
            })
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.meta))
                    .font_features(ui::tabular_numbers())
                    .child(format::timestamp(row.posted_at)),
            );

        let content = if platform_fold {
            div()
                .text_sm()
                .text_color(rgb(palette.muted))
                .child("平台已折叠这条评论")
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap_2()
                .when(!message.text().trim().is_empty(), |body| {
                    let height = message.line_height();
                    let inline = message.has_emotes();
                    body.child(
                        div()
                            .text_size(px(14.))
                            .line_height(height)
                            .when(clamped, |text| {
                                text.overflow_hidden().when(inline, |text| text.max_h(height * lines as f32))
                                    .when(!inline, |text| text.line_clamp(lines).text_ellipsis())
                            })
                            .child(message.into_text(tokens, self.prefs.emote_hints, palette)),
                    )
                })
                .children(linked)
                .when(!row.pictures.is_empty(), |body| {
                    let pictures: Arc<[_]> = row.pictures.clone().into();
                    body.child(flow().children((0..pictures.len()).map(|index| {
                        super::pictures::Thumbnail { pictures: pictures.clone(), index }
                    })))
                })
                .into_any_element()
        };
        let busy = self.work.is_some() || self.request.is_some();
        let vote = |target, label, key, icon| {
            let previous = row.vote;
            let active = previous == target;
            let next = if active { Vote::None } else { target };
            self.action_icon(key, icon, label, active)
                .when(target == Vote::Like, |button| {
                    button.child(
                        div()
                            .font_features(ui::tabular_numbers())
                            .child(row.likes.to_string()),
                    )
                })
                .disabled(busy)
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.action(id, Action::Vote { previous, next }, cx)
                }))
        };
        let reply = row.clone();
        let open_thread = matches!(self.panel, Panel::Comments) && row.reply_count > 0;
        let mut operations = flow()
            .gap_x_1()
            .child(vote(
                Vote::Like,
                if row.vote == Vote::Like {
                    "取消点赞"
                } else {
                    "点赞"
                },
                "comment-like",
                "thumbs-up",
            ))
            .child(vote(
                Vote::Dislike,
                if row.vote == Vote::Dislike {
                    "取消点踩"
                } else {
                    "点踩"
                },
                "comment-dislike",
                "thumbs-down",
            ))
            .child(
                self.action_icon("reply-to-comment", "chat-lines", "回复", false)
                    .child("回复")
                    .disabled(self.work.is_some())
                    .on_click(
                        cx.listener(move |view, _, window, cx| view.reply_to(&reply, window, cx)),
                    ),
            )
            .when(open_thread, |bar| {
                bar.child(
                    Button::new("open-comment-thread")
                        .ghost()
                        .label(format!("查看 {} 条回复", row.reply_count))
                        .disabled(self.work.is_some())
                        .when(self.thread_buttons.opener == Some(id), |button| {
                            button.track_focus(&self.thread_buttons.open)
                        })
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.open_thread_from_list(id, window, cx);
                        })),
                )
            })
            .when(row.root.is_some(), |bar| {
                bar.child(
                    Button::new("open-reply-context")
                        .ghost()
                        .label("对话上下文")
                        .disabled(busy)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.thread_mode(ThreadMode::Context(id), cx);
                        })),
                )
            })
            .when(long || row.folded, |bar| {
                bar.child(
                    Button::new("expand-comment")
                        .ghost()
                        .label(if expanded {
                            "收起正文"
                        } else {
                            "展开正文"
                        })
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if !view.expanded.remove(&id) {
                                view.expanded.insert(id);
                            }
                            cx.notify();
                        })),
                )
            });
        if branch && let Panel::Thread(thread) = &self.panel {
            operations = operations.child(
                Button::new("expand-branch")
                    .ghost()
                    .label(if thread.open_branches.contains(&id) {
                        "折叠子线程"
                    } else {
                        "展开子线程"
                    })
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if let Panel::Thread(thread) = &mut view.panel
                            && !thread.open_branches.remove(&id)
                        {
                            thread.open_branches.insert(id);
                        }
                        cx.notify();
                    })),
            );
        }
        let copy = row.message.clone();
        let link = self.link_for(row);
        let export = row.clone();
        let author_name = row.author.name.clone();
        let pinned = row.pin == Some(Pin::Owner);
        let anchor = CommentAnchor { id, root: row.root };
        let top_level = row.root.is_none();
        let view = cx.weak_entity();
        let menu = move |mut menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>| {
            let selection = TextSelection::selected_text(window, cx);
            if !selection.is_empty() {
                menu = menu.item(
                    PopupMenuItem::new("复制所选文字").on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(selection.clone()));
                    }),
                );
            }
            let copy = copy.clone();
            let link = link.to_string();
            let handle = view.clone();
            let export = export.clone();
            menu = menu
                .item(
                    PopupMenuItem::new("复制整条评论").on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                    }),
                )
                .item(
                    PopupMenuItem::new("复制评论链接").on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
                    }),
                )
                .item(
                    PopupMenuItem::new("保存评论 PNG").on_click(move |_, _, cx| {
                        let _ = handle
                            .update(cx, |view, cx| view.export(vec![(export.clone(), 0)], cx));
                    }),
                );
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
                menu = menu.item(PopupMenuItem::new("删除").on_click(move |_, window, cx| {
                    let _ = handle.update(cx, |view, cx| view.confirm_delete(id, window, cx));
                }));
            }
            if can_manage && top_level {
                let handle = view.clone();
                menu = menu.item(
                    PopupMenuItem::new(if pinned { "取消置顶" } else { "置顶" }).on_click(
                        move |_, _, cx| {
                            let _ = handle
                                .update(cx, |view, cx| view.action(id, Action::Pin(!pinned), cx));
                        },
                    ),
                );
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
                    menu = menu.item(PopupMenuItem::new("屏蔽评论作者").on_click(
                        move |_, _, cx| {
                            let _ = handle
                                .update(cx, |view, cx| view.change_block(uid, Some(&name), cx));
                        },
                    ));
                }
            }
            menu
        };
        card.child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(author_bar)
                .child(content)
                .child(
                    operations.child(
                        Button::new("comment-menu")
                            .ghost()
                            .label("更多")
                            .dropdown_menu(menu.clone()),
                    ),
                )
                .children(
                    self.row_notice
                        .as_ref()
                        .filter(|(target, _)| *target == id)
                        .map(|(_, notice)| {
                            div()
                                .text_sm()
                                .text_color(rgb(palette.accent))
                                .child(notice.clone())
                        }),
                ),
        )
        .context_menu(menu)
    }

    fn action_icon(&self, id: &'static str, icon: &str, label: &str, active: bool) -> Button {
        ui::chip(id, "", active, self.palette)
            .px_2()
            .when(!active, |button| button.text_color(rgb(self.palette.muted)))
            .icon(
                Icon::empty()
                    .path(format!("iconoir/{icon}.svg"))
                    .size(px(15.)),
            )
            .tooltip(label.to_owned())
            .accessibility_label(label.to_owned())
    }

    fn editor(&self, cx: &Context<Self>) -> impl IntoElement {
        let busy = self.work.is_some();
        let math = if self.composer.math_on(cx) {
            "恢复 LaTeX 原文"
        } else {
            "LaTeX 转 Unicode"
        };
        let field = Textarea::new(&self.composer.input)
            .disabled(busy)
            .accessibility_id("comment-editor");
        let draft = div()
            .id("comment-draft")
            .anchor_scroll(Some(self.composer.anchor()))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(self.palette.muted))
                    .child(crate::account_view::composer_account(self.account())),
            )
            .child(field)
            .children(self.composer.reply.as_ref().map(|reply| {
                flow()
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(self.palette.accent))
                            .child(format!("回复 @{}", reply.name)),
                    )
                    .child(
                        Button::new("cancel-reply")
                            .ghost()
                            .label("取消回复")
                            .disabled(busy)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.composer.reply = None;
                                cx.notify();
                            })),
                    )
            }))
            .when(!self.composer.paths.is_empty(), |draft| {
                draft.child(flow().children(self.composer.paths.iter().enumerate().map(
                    |(index, path)| {
                        let name = path
                            .file_name()
                            .unwrap_or(path.as_os_str())
                            .to_string_lossy()
                            .into_owned();
                        Button::new(("remove-picture", index))
                            .secondary()
                            .label(format!("{name} ×"))
                            .disabled(busy)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                if index < view.composer.paths.len() {
                                    view.composer.paths.remove(index);
                                }
                                cx.notify();
                            }))
                    },
                )))
            });
        let tools =
            flow()
                .gap_x_1()
                .child(
                    self.action_icon("pick-pictures", "image", "添加图片", false)
                        .disabled(
                            busy || self.composer.picking_files.is_some()
                                || self.composer.paths.len() >= 9,
                        )
                        .on_click(cx.listener(|view, _, _, cx| view.choose_pictures(cx))),
                )
                .child(
                    self.action_icon(
                        "pick-emotes",
                        "user-circle",
                        "表情",
                        self.composer.picker == Some(Picker::Emotes),
                    )
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.toggle_picker(Picker::Emotes, window, cx)
                    })),
                )
                .child(
                    self.action_icon(
                        "pick-user",
                        "at-sign",
                        "@ 用户",
                        self.composer.picker == Some(Picker::Users),
                    )
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.toggle_picker(Picker::Users, window, cx)
                    })),
                )
                .child(
                    self.action_icon("comment-math", "asterisk", math, self.composer.math_on(cx))
                        .disabled(busy)
                        .on_click(cx.listener(|view, _, window, cx| view.toggle_math(window, cx))),
                )
                .child(
                    ui::submit_button(
                        "send-comment",
                        if self.composer.reply.is_some() || matches!(self.panel, Panel::Thread(_)) {
                            "发送回复"
                        } else {
                            "发表评论"
                        },
                        busy || self.request.is_some() || self.composer.picking_files.is_some(),
                    )
                    .ml_auto()
                    .small()
                    .on_click(cx.listener(|view, _, window, cx| view.send(window, cx))),
                );
        draft
            .child(tools)
            .children(match self.composer.picker {
                Some(Picker::Emotes) => Some(self.emote_picker(cx)),
                Some(Picker::Users) => Some(self.user_picker(cx)),
                None => None,
            })
            .children(
                self.composer
                    .report
                    .as_ref()
                    .map(|report| self.report_form(report, cx)),
            )
    }

    fn emote_picker(&self, cx: &Context<Self>) -> AnyElement {
        match &self.composer.emotes {
            Some(Load::Ready(emotes)) if emotes.is_empty() => {
                ui::notice(self.palette, "暂无可用表情", None).into_any_element()
            }
            Some(Load::Ready(emotes)) => div()
                .id("comment-emote-grid")
                .max_h(px(172.))
                .overflow_y_scroll()
                .child(
                    flow().children(emotes.iter().enumerate().map(|(index, emote)| {
                        let token = emote.clone();
                        div()
                            .id(("emote-choice", index))
                            .size(px(35.))
                            .rounded_md()
                            .p_1()
                            .cursor_pointer()
                            .hover(|item| item.bg(rgb(self.palette.hover)))
                            .child(ui::cover(Some(&emote.url), ObjectFit::Contain))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.insert_emote(&token, window, cx)
                            }))
                    })),
                )
                .into_any_element(),
            Some(Load::Failed(error)) => self
                .retry("表情加载失败", error.to_string(), Self::fetch_emotes, cx)
                .into_any_element(),
            _ => ui::notice(self.palette, "正在加载表情…", None).into_any_element(),
        }
    }

    fn user_picker(&self, cx: &Context<Self>) -> AnyElement {
        let user = |uid: Id, name: &str| {
            let name = name.to_owned();
            Button::new(("mention-result", uid.get() as usize))
                .secondary()
                .label(format!("@{name}"))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.insert_mention(&name, uid, window, cx)
                }))
        };
        let reply_user = self
            .composer
            .reply
            .as_ref()
            .and_then(|reply| reply.author.map(|uid| (uid, reply.name.as_str())));
        let controls = flow()
            .child(Input::new(&self.composer.user_input).w(px(190.)))
            .child(
                Button::new("search-mention-user")
                    .secondary()
                    .label("查找")
                    .on_click(cx.listener(|view, _, _, cx| view.search_users(cx))),
            );
        let mut body = div().flex().flex_col().gap_2().child(controls);
        if let Some((uid, name)) = reply_user {
            body = body.child(flow().child(user(uid, name)));
        }
        match &self.composer.users {
            Some(Load::Ready(items)) if items.is_empty() => body = body.child("没有匹配的用户"),
            Some(Load::Ready(items)) => {
                body = body.child(flow().children(items.iter().filter_map(|item| {
                    let uid = item.uid?;
                    (reply_user.map(|(id, _)| id) != Some(uid))
                        .then(|| user(uid, item.title.as_str()))
                })));
            }
            Some(Load::Loading) => body = body.child("正在查找用户…"),
            Some(Load::Failed(error)) => body = body.child(error.to_string()),
            None => {}
        }
        body.into_any_element()
    }

    fn report_form(&self, report: &super::compose::Report, cx: &Context<Self>) -> impl IntoElement {
        let selected = report.reason;
        let causes = [
            (9, "违法违规"),
            (2, "色情"),
            (10, "低俗"),
            (12, "赌博诈骗"),
            (23, "违法信息外链"),
            (19, "涉政谣言"),
            (22, "虚假不实信息"),
            (20, "涉社会事件谣言"),
            (7, "人身攻击"),
            (15, "侵犯隐私"),
            (1, "垃圾广告"),
            (4, "引战"),
            (5, "剧透"),
            (3, "刷屏"),
            (8, "视频不相关"),
            (18, "违规抽奖"),
            (17, "青少年不良信息"),
            (0, "其他"),
        ];
        div()
            .flex()
            .flex_col()
            .p_3()
            .gap_2()
            .bg(rgb(self.palette.background))
            .rounded_md()
            .child(div().font_weight(FontWeight::SEMIBOLD).child("举报评论"))
            .child(flow().children(causes.map(|(reason, label)| {
                Button::new(("report-reason", reason as usize))
                    .secondary()
                    .label(label)
                    .selected(selected == Some(reason))
                    .disabled(self.work.is_some())
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if let Some(report) = &mut view.composer.report {
                            report.reason = Some(reason);
                        }
                        cx.notify();
                    }))
            })))
            .child(Input::new(&self.composer.report_input).disabled(self.work.is_some()))
            .child(
                flow()
                    .children(report.author.clone().map(|(uid, name)| {
                        Button::new("report-block-author")
                            .label("本地屏蔽")
                            .disabled(self.work.is_some())
                            .on_click(cx.listener(move |view, _, _, cx| {
                                if view.change_block(uid, Some(&name), cx) {
                                    view.composer.report = None;
                                }
                            }))
                    }))
                    .child(
                        Button::new("submit-report")
                            .primary()
                            .label("提交举报")
                            .disabled(self.work.is_some())
                            .on_click(cx.listener(|view, _, _, cx| view.report(cx))),
                    )
                    .child(
                        Button::new("cancel-report")
                            .ghost()
                            .label("取消")
                            .disabled(self.work.is_some())
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.composer.report = None;
                                cx.notify();
                            })),
                    ),
            )
    }

    fn sent_view(
        &self,
        rows: &[app_core::history::SentComment],
        more: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .when(rows.is_empty(), |body| {
                body.child(ui::notice(self.palette, "没有已发送评论的记录", None))
            })
            .children(rows.iter().map(|row| {
                let link = row.link.clone();
                let url = Url::parse(&link).ok();
                let anchor = url.as_ref().and_then(CommentAnchor::parse);
                let same = url.as_ref().is_some_and(|url| {
                    url.host_str() == self.url.host_str() && url.path() == self.url.path()
                });
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .border_t_1()
                    .border_color(rgb(self.palette.border))
                    .pt_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(self.palette.muted))
                            .child(format::timestamp(row.created_at)),
                    )
                    .child(SelectableText::new(
                        ("sent-text", row.id.get() as usize),
                        row.message.clone(),
                    ))
                    .child(
                        flow()
                            .child(
                                Button::new(("sent-jump", row.id.get() as usize))
                                    .ghost()
                                    .label("打开评论")
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        if same && let Some(anchor) = anchor {
                                            view.open_anchor(anchor, cx);
                                        } else if let Some(url) = &url {
                                            crate::webview::open(url.as_str(), window, cx);
                                        }
                                    })),
                            )
                            .child(
                                Button::new(("sent-copy", row.id.get() as usize))
                                    .ghost()
                                    .label("复制链接")
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            link.clone(),
                                        ))
                                    }),
                            ),
                    )
            }))
            .when(more, |body| {
                body.child(self.more_button(
                    "more-sent",
                    "加载更多记录",
                    |view, cx| view.sent(true, cx),
                    cx,
                ))
            })
            .into_any_element()
    }

    fn resources(
        &self,
        target: Option<Id>,
        message: &str,
        emotes: &BTreeMap<String, Emote>,
        mentions: &BTreeMap<String, Id>,
        links: &BTreeMap<String, String>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if emotes.is_empty() && mentions.is_empty() && links.is_empty() {
            return None;
        }
        let mut emotes = emotes
            .values()
            .filter(|emote| !emote.token.is_empty())
            .flat_map(|emote| {
                message
                    .match_indices(&emote.token)
                    .map(move |(at, _)| (at, emote))
            })
            .collect::<Vec<_>>();
        emotes.sort_by_key(|(at, _)| *at);
        let hint = self
            .emote_hint
            .as_ref()
            .filter(|(id, _)| self.prefs.emote_hints && *id == target)
            .map(|(_, hint)| hint.clone());
        Some(
            flow()
                .children(emotes.into_iter().enumerate().map(|(index, (_, emote))| {
                    let hint = emote.label.clone();
                    div()
                        .id(("comment-emote", index))
                        .size(px(30.))
                        .rounded_md()
                        .when(self.prefs.emote_hints, |div| {
                            div.cursor_pointer()
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    let open = view
                                        .emote_hint
                                        .as_ref()
                                        .is_some_and(|(id, text)| *id == target && *text == hint);
                                    view.emote_hint = (!open).then(|| (target, hint.clone()));
                                    cx.notify();
                                }))
                        })
                        .child(ui::cover(Some(&emote.url), ObjectFit::Contain))
                }))
                .children(mentions.iter().map(|(name, uid)| {
                    let uid = *uid;
                    Button::new(("comment-mention", uid.get() as usize))
                        .ghost()
                        .label(format!("@{name}"))
                        .on_click(move |_, window, cx| {
                            window.dispatch_action(Box::new(OpenSpace(SpaceLink::home(uid))), cx);
                        })
                }))
                .children(links.iter().filter_map(|(title, url)| {
                    let url = web_link(url)?;
                    Some(
                        Button::new(title.clone())
                            .ghost()
                            .label(title.clone())
                            .on_click(move |_, window, cx| {
                                if ArticleSource::from_url(&url).is_some() {
                                    window.dispatch_action(
                                        Box::new(OpenArticleLink(url.clone())),
                                        cx,
                                    );
                                } else {
                                    crate::webview::open(url.as_str(), window, cx);
                                }
                            }),
                    )
                }))
                .children(hint.map(|hint| {
                    div()
                        .text_sm()
                        .text_color(rgb(self.palette.accent))
                        .child(hint)
                })),
        )
    }

    fn retry(
        &self,
        title: &str,
        error: String,
        retry: fn(&mut Self, &mut Context<Self>),
        cx: &Context<Self>,
    ) -> Div {
        ui::notice(self.palette, title, Some(&error)).child(
            Button::new("retry-comments")
                .secondary()
                .label("重试")
                .on_click(cx.listener(move |view, _, _, cx| retry(view, cx))),
        )
    }

    fn more_button(
        &self,
        id: &'static str,
        title: &'static str,
        load: fn(&mut Self, &mut Context<Self>),
        cx: &Context<Self>,
    ) -> Div {
        div().flex().justify_center().pt_2().child(
            Button::new(id)
                .secondary()
                .label(if self.request.is_some() {
                    "加载中…"
                } else {
                    title
                })
                .disabled(self.request.is_some() || self.work.is_some())
                .on_click(cx.listener(move |view, _, _, cx| load(view, cx))),
        )
    }
}

fn flow() -> Div {
    div().flex().flex_wrap().items_center().gap_x_2().gap_y_1()
}

fn without_emote_tokens(message: &str, emotes: &BTreeMap<String, Emote>) -> String {
    let mut text = message.to_owned();
    for emote in emotes.values().filter(|emote| !emote.token.is_empty()) {
        text = text.replace(&emote.token, "");
    }
    text
}

fn web_link(input: &str) -> Option<Url> {
    let url = Url::parse(input).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.host_str().is_some()).then_some(url)
}

pub(super) fn highlights(
    text: &str,
    tokens: impl IntoIterator<Item = String>,
    accent: u32,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut ranges = tokens
        .into_iter()
        .filter(|token| !token.is_empty())
        .flat_map(|token| {
            text.match_indices(&token)
                .map(|(start, value)| start..start + value.len())
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    ranges.sort_by_key(|range| (range.start, std::cmp::Reverse(range.end)));
    let mut end = 0;
    ranges
        .into_iter()
        .filter_map(|range| {
            if range.start < end {
                return None;
            }
            end = range.end;
            Some((
                range,
                HighlightStyle {
                    color: Some(rgb(accent).into()),
                    ..Default::default()
                },
            ))
        })
        .collect()
}
