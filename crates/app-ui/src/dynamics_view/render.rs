mod body;
mod card;
mod panel;

use app_core::{
    accounts::Purpose,
    dynamics::{Person, Post, Source, Topic, TopicAction, topic_report_url},
};
use gpui_kit::{
    AnyElement, Context, Div, Entity, FontWeight, Stateful, Window,
    assets::IconName,
    component::{
        Disableable, Selectable,
        button::{Button, ButtonVariants},
    },
    div, list,
    prelude::*,
    px, rgb,
};

use crate::{
    MainView,
    content::ReadingPage,
    navigation::chrome::{INSET, TOOLBAR_BUTTON, ToolbarButton, ToolbarTab},
    ui::{self, Load},
};

use super::{
    Body, Discussion, DiscussionTab, DynamicsEvent, DynamicsView, FeedRow, FeedTab, Listing,
    Reader, Screen, actions::ReactionKind, allows_post, compose::ComposeMode,
};

impl Render for DynamicsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.palette;
        if let Some((composer, _)) = &self.composer {
            return div()
                .size_full()
                .min_h_0()
                .child(composer.clone())
                .into_any_element();
        }

        if matches!(self.body, Body::Feed(_)) {
            match &self.reader {
                Ok(reader) if reader.writer.is_none() => {
                    return ui::AuthGateEmptyState::Dynamics
                        .render(palette, cx)
                        .into_any_element();
                }
                Err(error) => {
                    return ui::status(
                        palette,
                        ui::Notice::Error,
                        "无法读取动态账号",
                        Some(&error.to_string()),
                    )
                    .child(Button::new("retry-dynamic-account").label("重试").on_click(
                        cx.listener(|view, _, _, cx| {
                            view.reader = Reader::selected(&view.api);
                            view.refresh(cx);
                        }),
                    ))
                    .into_any_element();
                }
                Ok(_) => {}
            }
        }

        if self.panel.is_none() {
            self.ensure_detail_comments(window, cx);
            if let Some(listing) = self.body.listing_mut() {
                let prefs = &self.prefs;
                let blocked = &self.blocked_authors;
                listing.sync(|post| allows_post(prefs, blocked, post));
            }
        }

        let panel = self.panel.as_ref();
        let header = panel.map_or_else(
            || self.header(cx),
            |panel| {
                Some(
                    flow()
                        .justify_between()
                        .child(heading(panel.title()))
                        .child(
                            Button::new("dynamic-panel-close")
                                .label("返回动态")
                                .disabled(self.work.is_some())
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.close_panel();
                                    cx.notify();
                                })),
                        ),
                )
            },
        );
        let content = panel.map_or_else(|| self.content(cx), |panel| self.panel(panel, cx));
        let inset = INSET;
        let feed = panel.is_none() && matches!(self.body, Body::Feed(_));
        let detail = panel.is_none() && matches!(self.body, Body::Post(..));
        let max_width = px(if detail {
            self.column_width
                .unwrap_or(ReadingPage::DynamicDetail.default_width())
        } else if feed {
            self.feed_column_width()
        } else if matches!(self.body, Body::Topics { .. }) {
            920.
        } else {
            ReadingPage::DynamicDetail.default_width()
        });
        let virtualized = panel.is_none() && self.body.listing().is_some();
        let scroll = if panel.is_some() {
            &self.panel_scroll
        } else {
            self.scroll_handle()
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .size_full()
            .relative()
            .children((header.is_some() || self.notice.is_some()).then(|| {
                div()
                    .w_full()
                    .flex_none()
                    .when_else(
                        feed || detail,
                        |header| {
                            header.max_w(max_width).mx_auto().px(px(if feed {
                                FEED_PADDING
                            } else {
                                DETAIL_GUTTER
                            }))
                        },
                        |header| header.px(px(inset)),
                    )
                    .py_2()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .bg(rgb(palette.background))
                    .child(
                        div()
                            .w_full()
                            .max_w(max_width)
                            .mx_auto()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(header)
                            .children(self.notice.as_ref().map(|notice| {
                                self.muted(notice.clone())
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .bg(rgb(palette.hover))
                            })),
                    )
            }))
            .child({
                let column = div()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .w_full()
                    .when(!virtualized, |column| column.max_w(max_width).mx_auto())
                    .when(!detail, |column| column.py_3())
                    .when(feed && !virtualized, |column| column.px(px(FEED_PADDING)))
                    .when(virtualized, |column| column.flex_1())
                    .child(content);
                if virtualized {
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .when(!feed, |viewport| viewport.px(px(inset)))
                        .child(column)
                } else {
                    ui::scroll_area(
                        scroll,
                        div()
                            .id(if panel.is_some() {
                                "dynamic-panel-scroll"
                            } else {
                                "dynamic-feed-scroll"
                            })
                            .w_full()
                            .when(!feed && !detail, |viewport| viewport.px(px(inset)))
                            .child(column.min_h_full()),
                    )
                }
            })
            .children(feed.then(|| self.feed_status(cx)).flatten())
            .into_any_element()
    }
}

const AVATAR_SIZE: f32 = 36.;
const AUTHOR_GAP: f32 = 12.;
const DETAIL_GUTTER: f32 = 16.;
const FEED_PADDING: f32 = 17.;

impl DynamicsView {
    pub(crate) fn topic_query(&self) -> Option<&Entity<gpui_kit::base::input::InputState>> {
        match &self.body {
            Body::Topics { query, .. } => Some(query),
            _ => None,
        }
    }

    fn feed_column_width(&self) -> f32 {
        self.column_width.unwrap_or_else(|| {
            (self.width - 2. * INSET).clamp(1., ReadingPage::DynamicsFeed.default_width())
        })
    }

    fn detail_content_width(&self) -> f32 {
        let width = self
            .column_width
            .unwrap_or(self.width.min(ReadingPage::DynamicDetail.default_width()));
        (width - 2. * DETAIL_GUTTER).max(1.)
    }

    fn indented_content_width(&self) -> f32 {
        let width = if matches!(self.body, Body::Feed(_)) {
            self.feed_column_width() - 2. * FEED_PADDING
        } else {
            (self.width - 2. * INSET).min(ReadingPage::DynamicDetail.default_width())
        };
        width - AVATAR_SIZE - AUTHOR_GAP
    }

    pub(super) fn comments_width(&self) -> f32 {
        if matches!(self.body, Body::Post(..)) {
            return self.detail_content_width();
        }
        (self.indented_content_width() - 24.).max(1.)
    }

    pub(crate) fn toolbar_tabs(&self, entity: &Entity<Self>) -> Vec<ToolbarTab> {
        let Body::Feed(feed) = &self.body else {
            return Vec::new();
        };
        if self.signed_in().is_none() || self.composer.is_some() || self.panel.is_some() {
            return Vec::new();
        }
        let followed = feed.picker || matches!(feed.active.listing.source, Source::Followed(_));
        let feed_tab = |target, label| {
            let entity = entity.downgrade();
            ToolbarTab::new(label, !followed && target == feed.tab, move |_, _, cx| {
                let _ = entity.update(cx, |_, cx| cx.emit(DynamicsEvent::SelectFeed(target)));
            })
        };
        let followed_entity = entity.downgrade();
        vec![
            feed_tab(FeedTab::All, "全部"),
            ToolbarTab::new("关注UP", followed, move |_, _, cx| {
                let _ = followed_entity.update(cx, |view, cx| view.toggle_followed(cx));
            }),
            feed_tab(FeedTab::Video, "投稿"),
            feed_tab(FeedTab::Pgc, "番剧"),
        ]
    }

    pub(crate) fn toolbar_actions(
        &self,
        entity: &Entity<Self>,
        cx: &gpui_kit::App,
    ) -> Vec<ToolbarButton> {
        if self.composer.is_some() || self.panel.is_some() {
            return Vec::new();
        }
        if matches!(self.body, Body::Topics { .. }) {
            let owner = entity.downgrade();
            return vec![ToolbarButton::icon(
                MainView::icon_button(
                    "dynamic-topic-refresh",
                    IconName::RefreshCw,
                    "刷新动态话题",
                    TOOLBAR_BUTTON,
                )
                .disabled(self.request.is_some())
                .on_click(move |_, _, cx| {
                    let _ = owner.update(cx, |view, cx| view.refresh(cx));
                }),
            )];
        }
        let Body::Feed(feed) = &self.body else {
            return Vec::new();
        };
        if self.signed_in().is_none() {
            return Vec::new();
        }
        let topics = entity.downgrade();
        let refresh = entity.downgrade();
        let compose = entity.downgrade();
        let busy = self.work.is_some();
        vec![
            ToolbarButton::icon(
                MainView::icon_button("dynamic-topics", IconName::Hash, "话题", TOOLBAR_BUTTON)
                    .on_click(move |_, _, cx| {
                        let _ = topics.update(cx, |_, cx| {
                            cx.emit(DynamicsEvent::Open(Screen::Topics(String::new())))
                        });
                    }),
            ),
            ToolbarButton::icon(
                MainView::icon_button(
                    "dynamic-refresh",
                    if feed
                        .active
                        .refreshed_unchanged
                        .as_ref()
                        .is_some_and(|feedback| feedback.read(cx).active())
                    {
                        IconName::Check
                    } else {
                        IconName::RefreshCw
                    },
                    "刷新动态",
                    TOOLBAR_BUTTON,
                )
                .disabled(busy)
                .loading(feed.active.loading_head())
                .on_click(move |_, _, cx| {
                    let _ = refresh.update(cx, |view, cx| view.refresh(cx));
                }),
            ),
            ToolbarButton::labeled(
                Button::new("dynamic-compose")
                    .secondary()
                    .icon(IconName::Plus)
                    .accessibility_label("发布动态")
                    .disabled(busy)
                    .on_click(move |_, window, cx| {
                        let _ = compose.update(cx, |view, cx| {
                            view.open_editor(ComposeMode::New(None), window, cx)
                        });
                    }),
                "发布动态",
                100.,
            ),
        ]
    }

    fn header(&self, cx: &Context<Self>) -> Option<Div> {
        let busy = self.work.is_some();
        let row = flow().justify_between();
        Some(match &self.body {
            Body::Feed(_) | Body::Topics { .. } => return None,
            Body::User(person, _) => {
                let own = self
                    .signed_in()
                    .is_some_and(|writer| writer.uid() == person.id);
                row.child(heading(if own {
                    "我的动态".into()
                } else {
                    person.name.clone()
                }))
                .child(
                    flow().child(self.refresh_button(cx)).when(own, |actions| {
                        actions.child(self.compose_button(None, busy, cx))
                    }),
                )
            }
            Body::Topic { topic, .. } => row
                .child(heading(if topic.name.is_empty() {
                    "话题".into()
                } else {
                    format!("#{}#", topic.name)
                }))
                .child(
                    flow()
                        .child(self.refresh_button(cx))
                        .child(self.compose_button(
                            Some(topic.clone()),
                            busy || topic.name.is_empty(),
                            cx,
                        )),
                ),
            Body::Folded(topic, _) => row
                .child(heading(if topic.name.is_empty() {
                    "折叠的动态".into()
                } else {
                    format!("#{}# 折叠的动态", topic.name)
                }))
                .child(self.refresh_button(cx)),
            Body::Post(..) => row.child(heading("动态详情")).child(
                ui::page::icon_button("dynamic-refresh", IconName::RefreshCw, "刷新")
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
            ),
        })
    }

    fn content(&self, cx: &Context<Self>) -> Div {
        match &self.body {
            Body::Feed(feed) => self.listing(&feed.active.listing, cx),
            Body::User(_, listing) | Body::Folded(_, listing) => self.listing(listing, cx),
            Body::Post(_, post, discussion) => match post {
                Load::Loading => ui::notice(self.palette, "正在加载动态…", None)
                    .mx(px(DETAIL_GUTTER))
                    .my_3(),
                Load::Ready(post) => div()
                    .child(
                        div()
                            .px(px(DETAIL_GUTTER))
                            .child(self.post_card(post, true, cx)),
                    )
                    .child(self.discussion(post, discussion, cx)),
                Load::Failed(error) => {
                    ui::notice(self.palette, "无法打开动态", Some(&error.to_string()))
                        .mx(px(DETAIL_GUTTER))
                        .my_3()
                        .child(self.refresh_button(cx))
                }
            },
            Body::Topics {
                results, keyword, ..
            } => match results {
                Load::Loading => ui::notice(self.palette, "正在加载话题…", None),
                Load::Failed(error) => {
                    ui::notice(self.palette, "无法加载话题", Some(&error.to_string()))
                        .child(self.refresh_button(cx))
                }
                Load::Ready(items) if items.is_empty() => ui::notice(
                    self.palette,
                    if keyword.is_empty() {
                        "暂无热门话题"
                    } else {
                        "没有匹配的话题"
                    },
                    None,
                ),
                Load::Ready(items) => {
                    let columns = if self.width >= 560. { 2 } else { 1 };
                    self.section()
                        .p_4()
                        .rounded_lg()
                        .bg(rgb(self.palette.surface))
                        .border_1()
                        .border_color(rgb(self.palette.border))
                        .child(heading(if keyword.is_empty() {
                            "热门话题"
                        } else {
                            "话题搜索结果"
                        }))
                        .child(ui::page::ranked_columns(items, columns, |index, topic| {
                            let topic = topic.clone();
                            ui::page::ranked_row(
                                format!("dynamic-topic-{}", topic.id),
                                index + 1,
                                topic.name.clone(),
                                self.palette,
                            )
                            .on_click(cx.listener(
                                move |_, _, _, cx| {
                                    cx.emit(DynamicsEvent::Open(Screen::Topic(topic.clone())));
                                },
                            ))
                        }))
                }
            },
            Body::Topic { listing, .. } => self.listing(listing, cx),
        }
    }

    fn listing_header(&self, cx: &Context<Self>) -> Div {
        let controls = match &self.body {
            Body::Feed(feed) => {
                let entry = &feed.active;
                let followed = &feed.followed;
                let controls =
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .children(
                            entry
                                .person
                                .as_ref()
                                .map(|person| self.muted(person.name.clone())),
                        )
                        .when(feed.picker, |body| {
                            body.child(
                                self.section()
                                    .child(
                                        flow()
                                            .justify_between()
                                            .child(heading("关注的 UP 主"))
                                            .child(
                                                Button::new("dynamic-mine")
                                                    .ghost()
                                                    .label("我的动态")
                                                    .on_click(cx.listener(|view, _, _, cx| {
                                                        view.own_posts(cx)
                                                    })),
                                            ),
                                    )
                                    .child(flow().children(followed.rows.iter().map(|person| {
                                        let author = person.clone();
                                        Button::new(format!("dynamic-up-{}", person.id))
                                            .ghost()
                                            .label(person.name.clone())
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                view.choose_feed(
                                                    Source::Followed(author.id),
                                                    Some(author.clone()),
                                                    cx,
                                                );
                                            }))
                                    })))
                                    .children(followed.error.as_ref().map(|error| {
                                        let append = error.append;
                                        let retry = if error.error.needs_sign_in() {
                                            crate::account_view::login_button(
                                                "dynamic-up-login",
                                                Purpose::Main,
                                                cx,
                                                move |view, _, cx| {
                                                    view.load_followed(append, cx);
                                                },
                                            )
                                            .secondary()
                                        } else {
                                            Button::new("dynamic-up-retry").label("重试").on_click(
                                                cx.listener(move |view, _, _, cx| {
                                                    view.load_followed(append, cx);
                                                }),
                                            )
                                        };
                                        flow()
                                            .child(self.muted(error.error.to_string()))
                                            .child(retry)
                                    }))
                                    .when(followed.request.is_some(), |body| {
                                        body.child(self.muted("正在加载关注列表…"))
                                    })
                                    .when(followed.loaded && followed.rows.is_empty(), |body| {
                                        body.child(self.muted("关注列表为空。"))
                                    })
                                    .when(
                                        followed.next.is_some() && followed.request.is_none(),
                                        |body| {
                                            body.child(
                                                Button::new("dynamic-more-up")
                                                    .ghost()
                                                    .label("更多 UP 主")
                                                    .on_click(cx.listener(|view, _, _, cx| {
                                                        view.load_followed(true, cx)
                                                    })),
                                            )
                                        },
                                    ),
                            )
                        });
                if entry.person.is_some() || feed.picker {
                    controls
                } else {
                    div()
                }
            }
            Body::Topic {
                details, listing, ..
            } => {
                let busy = self.work.is_some();
                let section = match details {
                    Load::Loading => self.muted("正在加载话题信息…"),
                    Load::Failed(error) => self.muted(error.to_string()),
                    Load::Ready(detail) => {
                        let like = detail.topic.clone();
                        let favorite = detail.topic.clone();
                        let share = detail.topic.url();
                        let report = topic_report_url(&detail.topic);
                        let liked = detail.liked;
                        let saved = detail.favorite;
                        self.section()
                            .children(
                                (!detail.description.is_empty())
                                    .then(|| div().child(detail.description.clone())),
                            )
                            .child(
                                flow()
                                    .child(
                                        Button::new("dyn-topic-like")
                                            .ghost()
                                            .disabled(busy)
                                            .selected(liked)
                                            .label(format!(
                                                "{} {}",
                                                if liked { "已点赞" } else { "点赞" },
                                                detail.likes
                                            ))
                                            .on_click(cx.listener(move |view, _, window, cx| {
                                                view.topic_action(
                                                    like.clone(),
                                                    TopicAction::Like(!liked),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(
                                        Button::new("dyn-topic-favorite")
                                            .ghost()
                                            .disabled(busy)
                                            .selected(saved)
                                            .label(if saved { "取消收藏" } else { "收藏" })
                                            .on_click(cx.listener(move |view, _, window, cx| {
                                                view.topic_action(
                                                    favorite.clone(),
                                                    TopicAction::Favorite(!saved),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(ui::feedback::copy_button(
                                        "dyn-topic-share",
                                        "复制话题链接",
                                        share.to_string(),
                                        |button| button.ghost(),
                                    ))
                                    .child(
                                        Button::new("dyn-topic-report")
                                            .ghost()
                                            .label("举报话题")
                                            .on_click(move |_, _, cx| cx.open_url(report.as_str())),
                                    ),
                            )
                    }
                };
                let active = match listing.source {
                    Source::Topic { sort, .. } => sort,
                    _ => None,
                };
                div().flex().flex_col().gap_3().child(section).when(
                    !listing.sorts.is_empty(),
                    |body| {
                        body.child(flow().children(listing.sorts.iter().map(|sort| {
                            let id = sort.id;
                            Button::new(format!("dynamic-sort-{id}"))
                                .ghost()
                                .label(sort.label.clone())
                                .selected(Some(id) == active)
                                .on_click(
                                    cx.listener(move |view, _, _, cx| view.choose_sort(id, cx)),
                                )
                        })))
                    },
                )
            }
            _ => div(),
        };
        div().w_full().child(controls)
    }

    pub(super) fn discussion_tabs(&self, owner: &Entity<Self>) -> Option<AnyElement> {
        let Body::Post(_, Load::Ready(post), discussion) = &self.body else {
            return None;
        };
        let tabs = [
            (
                DiscussionTab::Comments,
                "discussion-comments",
                "评论",
                post.stats.comments,
            ),
            (
                DiscussionTab::Reactions(ReactionKind::Reposts),
                "discussion-reposts",
                ReactionKind::Reposts.label(),
                post.stats.forwards,
            ),
            (
                DiscussionTab::Reactions(ReactionKind::Likes),
                "discussion-likes",
                ReactionKind::Likes.label(),
                post.stats.likes,
            ),
        ];
        let owner = owner.downgrade();
        Some(
            ui::page::underline_tabs("dynamic-discussion-tabs")
                .font_features(ui::tabular_numbers())
                .children(tabs.map(|(tab, id, label, count)| {
                    let owner = owner.clone();
                    ui::page::underline_tab(
                        id,
                        format!("{label} {}", ui::reaction_count(count)),
                        discussion.active == tab,
                        self.palette,
                    )
                    .px_0()
                    .mr_3()
                    .on_click(move |_, _, cx| {
                        let _ = owner.update(cx, |view, cx| view.select_discussion(tab, cx));
                    })
                }))
                .into_any_element(),
        )
    }

    fn discussion(
        &self,
        post: &Post,
        discussion: &Discussion,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let section = div()
            .id("dynamic-discussion")
            .anchor_scroll(Some(self.discussion_anchor.clone()))
            .w_full()
            .min_h(self.scroll.bounds().size.height)
            .border_t_1()
            .border_color(rgb(self.palette.border))
            .px(px(DETAIL_GUTTER))
            .py_3();
        if let Some(comments) = self.visible_comments() {
            return section.child(comments.view.clone());
        }
        section
            .flex()
            .flex_col()
            .gap_3()
            .children(self.discussion_tabs(&cx.entity()))
            .child(match discussion.active {
                DiscussionTab::Comments => self.muted(if post.comments_closed {
                    "评论已关闭"
                } else {
                    "评论不可用"
                }),
                DiscussionTab::Reactions(kind) => {
                    self.reaction_rows(kind, discussion.reactions(kind), cx)
                }
            })
    }

    fn listing(&self, listing: &Listing, cx: &Context<Self>) -> Div {
        let count = listing.viewport.len();
        let state = listing.viewport.state.clone();
        let owner = cx.weak_entity();
        let source = listing.source;
        let rows = list(state.clone(), move |index, _, cx| {
            owner
                .update(cx, |view, cx| {
                    if let Some(listing) = view
                        .body
                        .listing_mut()
                        .filter(|listing| listing.source == source)
                        && let Some(position) = listing.viewport.position(index)
                    {
                        listing.posts.rows.prepare(position);
                    }
                    let element = (|| {
                        let Some(listing) = view
                            .body
                            .listing()
                            .filter(|listing| listing.source == source)
                        else {
                            return div().into_any_element();
                        };
                        if index == 0 {
                            return view.listing_header(cx).into_any_element();
                        }
                        let Some(position) = listing.viewport.position(index) else {
                            return view
                                .listing_status(listing, count == 0, cx)
                                .into_any_element();
                        };
                        let Some(row) = listing.posts.rows.get(position) else {
                            return div().into_any_element();
                        };
                        match row {
                            FeedRow::Post(post) => view
                                .post_card(post, false, cx)
                                .when(index < count, |row| {
                                    row.border_b_1().border_color(rgb(view.palette.border))
                                })
                                .into_any_element(),
                            FeedRow::Folded(label) => {
                                let target = match (&view.body, listing.source) {
                                    (Body::Topic { topic, .. }, Source::Topic { sort, .. }) => {
                                        Some(Screen::FoldedTopic {
                                            topic: topic.clone(),
                                            sort,
                                        })
                                    }
                                    _ => None,
                                };
                                view.section()
                                    .child(
                                        Button::new(("dynamic-folded-topic", position))
                                            .ghost()
                                            .label(label.clone())
                                            .disabled(target.is_none())
                                            .on_click(cx.listener(move |_, _, _, cx| {
                                                if let Some(target) = &target {
                                                    cx.emit(DynamicsEvent::Open(target.clone()));
                                                }
                                            })),
                                    )
                                    .into_any_element()
                            }
                        }
                    })();
                    let feed = matches!(view.body, Body::Feed(_));
                    div()
                        .w_full()
                        .child(
                            div()
                                .w_full()
                                .max_w(px(if feed {
                                    view.feed_column_width()
                                } else {
                                    ReadingPage::DynamicDetail.default_width()
                                }))
                                .mx_auto()
                                .when(feed, |row| row.px(px(FEED_PADDING)))
                                .child(element),
                        )
                        .into_any_element()
                })
                .unwrap_or_else(|_| div().into_any_element())
        })
        .size_full();
        let owner = cx.weak_entity();
        let cursor = listing.posts.next.clone();
        let can_append =
            cursor.is_some() && listing.posts.request.is_none() && listing.posts.error.is_none();
        div().flex().flex_col().flex_1().min_h_0().w_full().child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(rows)
                .child(ui::theme::EdgeScrollbarTheme::scope(
                    gpui_kit::component::scroll::Scrollbar::vertical(&listing.viewport.state),
                    cx,
                ))
                .when(can_append, |body| {
                    body.on_children_prepainted(move |_, window, cx| {
                        let viewport = state.viewport_bounds();
                        let near_bottom = state.bounds_for_item(count + 1).is_some_and(|last| {
                            last.top() <= viewport.bottom() + viewport.size.height / 2.
                        });
                        if viewport.size.height <= px(0.) || !near_bottom {
                            return;
                        }
                        let owner = owner.clone();
                        let cursor = cursor.clone();
                        window.defer(cx, move |_, cx| {
                            let _ = owner.update(cx, |view, cx| {
                                if view.panel.is_none()
                                    && view.composer.is_none()
                                    && view.body.listing().is_some_and(|listing| {
                                        listing.source == source
                                            && listing.posts.next == cursor
                                            && listing.posts.error.is_none()
                                            && listing.posts.request.is_none()
                                    })
                                {
                                    view.load_feed(true, cx);
                                }
                            });
                        });
                    })
                }),
        )
    }

    fn listing_status(&self, listing: &Listing, empty: bool, cx: &Context<Self>) -> Div {
        let state = &listing.posts;
        div()
            .w_full()
            .min_h(px(1.))
            .when(
                empty
                    && state.loaded
                    && state.request.is_none()
                    && state.error.is_none()
                    && state.next.is_none(),
                |body| body.child(ui::notice(self.palette, "暂无动态", None)),
            )
            .when(
                state.request.is_some()
                    || matches!(&self.body, Body::Feed(feed) if feed.active.loading_head()),
                |body| body.child(ui::notice(self.palette, "正在加载动态…", None)),
            )
            .children(state.error.as_ref().map(|error| {
                let append = error.append;
                let retry = if error.error.needs_sign_in() {
                    crate::account_view::login_button(
                        "dynamic-feed-login",
                        Purpose::Main,
                        cx,
                        move |view, _, cx| view.load_feed(append, cx),
                    )
                    .secondary()
                } else {
                    Button::new("dynamic-feed-retry")
                        .label("重试")
                        .on_click(cx.listener(move |view, _, _, cx| view.load_feed(append, cx)))
                };
                ui::notice(self.palette, "无法加载动态", Some(&error.error.to_string()))
                    .child(retry)
            }))
    }

    fn refresh_button(&self, cx: &Context<Self>) -> Button {
        Button::new("dynamic-refresh")
            .ghost()
            .label("刷新")
            .disabled(self.work.is_some())
            .on_click(cx.listener(|view, _, _, cx| view.refresh(cx)))
    }

    fn feed_status(&self, cx: &Context<Self>) -> Option<Div> {
        let Body::Feed(feed) = &self.body else {
            return None;
        };
        let entry = &feed.active;
        let status = div().flex().items_center().gap_2();
        let status = if let Some(error) = &entry.refresh_error {
            status
                .rounded_md()
                .bg(rgb(self.palette.background))
                .border_1()
                .border_color(rgb(self.palette.border))
                .pl_3()
                .child(self.muted("动态刷新失败"))
                .child(
                    Button::new("dynamic-refresh-retry")
                        .ghost()
                        .label("重试")
                        .tooltip(error.to_string())
                        .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
                )
        } else if entry.has_new_page() && !entry.loading_head() {
            status.child(
                Button::new("dynamic-new-posts")
                    .primary()
                    .rounded_full()
                    .label("有新动态")
                    .on_click(cx.listener(|view, _, _, cx| view.accept_new_feed(cx))),
            )
        } else {
            return None;
        };
        Some(
            div()
                .absolute()
                .top_3()
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(status),
        )
    }

    fn compose_button(&self, topic: Option<Topic>, busy: bool, cx: &Context<Self>) -> Button {
        Button::new("dynamic-compose")
            .primary()
            .label("发布动态")
            .disabled(busy)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.open_editor(ComposeMode::New(topic.clone()), window, cx);
            }))
    }

    fn avatar(&self, person: Option<&Person>) -> Div {
        div()
            .size(px(AVATAR_SIZE))
            .flex_none()
            .rounded_full()
            .overflow_hidden()
            .child(ui::original_avatar(
                person.and_then(|person| person.avatar.as_ref()),
            ))
    }

    fn section(&self) -> Div {
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_3()
            .py(px(12.))
    }

    fn muted(&self, text: impl Into<gpui_kit::SharedString>) -> Div {
        div()
            .text_sm()
            .text_color(rgb(self.palette.muted))
            .child(text.into())
    }
}

fn flow() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}

fn heading(text: impl Into<gpui_kit::SharedString>) -> Div {
    div()
        .text_base()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}
