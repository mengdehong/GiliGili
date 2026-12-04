mod card;
mod panel;

use app_core::dynamics::{FeedItem, Person, Source, Topic, TopicAction, topic_report_url};
use gpui_kit::{
    Context, Div, Entity, FontWeight, Window,
    assets::IconName,
    component::{
        Disableable, Selectable,
        button::{Button, ButtonVariants},
        input::Input,
    },
    div,
    prelude::*,
    px, rgb,
};

use crate::{
    MainView,
    navigation::chrome::{INSET, TOOLBAR_BUTTON, ToolbarButton, ToolbarTab},
    ui::{self, Load},
};

use super::{Body, DynamicsEvent, DynamicsView, Listing, Screen, compose::ComposeMode};

impl Render for DynamicsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.palette;
        if let Some((composer, _)) = &self.composer {
            return div()
                .size_full()
                .min_h_0()
                .child(composer.clone())
                .into_any_element();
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
        let feed = panel.is_none() && matches!(self.body, Body::Feed { .. });
        let max_width = px(if feed { FEED_WIDTH } else { DETAIL_WIDTH });
        let scroll = if panel.is_some() {
            &self.panel_scroll
        } else {
            &self.scroll
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .size_full()
            .children((header.is_some() || self.notice.is_some()).then(|| {
                div()
                    .w_full()
                    .flex_none()
                    .px(px(inset))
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
            .child(ui::scroll_area(
                scroll,
                div()
                    .id(if panel.is_some() {
                        "dynamic-panel-scroll"
                    } else {
                        "dynamic-feed-scroll"
                    })
                    .w_full()
                    .px(px(inset))
                    .child(
                        div()
                            .min_h_full()
                            .w_full()
                            .max_w(max_width)
                            .mx_auto()
                            .py_3()
                            .when(feed, |column| {
                                column
                                    .border_x_1()
                                    .border_color(rgb(palette.border))
                                    .px(px(FEED_PADDING))
                            })
                            .child(content),
                    ),
            ))
            .into_any_element()
    }
}

const AVATAR_SIZE: f32 = 36.;
const AUTHOR_GAP: f32 = 12.;
const FEED_WIDTH: f32 = 644.;
const DETAIL_WIDTH: f32 = 720.;
const FEED_PADDING: f32 = 16.;

impl DynamicsView {
    pub(crate) fn toolbar_tabs(&self, entity: &Entity<Self>) -> Vec<ToolbarTab> {
        let Body::Feed {
            listing, picker, ..
        } = &self.body
        else {
            return Vec::new();
        };
        if self.composer.is_some() || self.panel.is_some() {
            return Vec::new();
        }
        let followed = *picker || matches!(listing.source, Source::Followed(_));
        let mut tabs = [
            (Source::All, "全部"),
            (Source::Video, "投稿"),
            (Source::Pgc, "番剧"),
        ]
        .into_iter()
        .map(|(source, label)| {
            let entity = entity.downgrade();
            ToolbarTab::new(
                label,
                !followed && source == listing.source,
                move |_, _, cx| {
                    let _ = entity.update(cx, |view, cx| view.choose_feed(source, None, cx));
                },
            )
        })
        .collect::<Vec<_>>();
        let entity = entity.downgrade();
        tabs.push(ToolbarTab::new("关注UP", followed, move |_, _, cx| {
            let _ = entity.update(cx, |view, cx| view.toggle_followed(cx));
        }));
        tabs
    }

    pub(crate) fn toolbar_actions(&self, entity: &Entity<Self>) -> Option<[ToolbarButton; 3]> {
        if !matches!(self.body, Body::Feed { .. })
            || self.composer.is_some()
            || self.panel.is_some()
        {
            return None;
        }
        let topics = entity.downgrade();
        let refresh = entity.downgrade();
        let compose = entity.downgrade();
        let busy = self.work.is_some();
        Some([
            ToolbarButton::icon(
                MainView::icon_button("dynamic-topics", IconName::Hash, "话题", TOOLBAR_BUTTON)
                    .on_click(move |_, _, cx| {
                        let _ =
                            topics.update(cx, |_, cx| cx.emit(DynamicsEvent::Open(Screen::Topics)));
                    }),
            ),
            ToolbarButton::icon(
                MainView::icon_button(
                    "dynamic-refresh",
                    IconName::RefreshCw,
                    "刷新动态",
                    TOOLBAR_BUTTON,
                )
                .disabled(busy)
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
        ])
    }

    fn header(&self, cx: &Context<Self>) -> Option<Div> {
        let busy = self.work.is_some();
        let row = flow().justify_between();
        Some(match &self.body {
            Body::Feed { .. } => return None,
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
            Body::Topic { topic, .. } => row.child(heading(format!("#{}#", topic.name))).child(
                flow()
                    .child(self.refresh_button(cx))
                    .child(self.compose_button(Some(topic.clone()), busy, cx)),
            ),
            Body::Folded(topic, _) => row
                .child(heading(format!("#{}# 折叠的动态", topic.name)))
                .child(self.refresh_button(cx)),
            Body::Post(_, _) => row
                .child(heading("动态详情"))
                .child(self.refresh_button(cx)),
            Body::Topics { query, .. } => row.child(heading("动态话题")).child(
                flow()
                    .child(
                        Input::new(query)
                            .w(px(self.width.clamp(280., 600.) * 0.48))
                            .accessibility_id("dynamic-topic-query"),
                    )
                    .child(
                        Button::new("dynamic-topic-search")
                            .label("搜索")
                            .on_click(cx.listener(|view, _, _, cx| view.search_topics(cx))),
                    ),
            ),
        })
    }

    fn content(&self, cx: &Context<Self>) -> Div {
        match &self.body {
            Body::Feed {
                listing,
                picker,
                followed,
                person,
            } => {
                if self.signed_in().is_none() {
                    let message = self.reader.as_ref().err().map_or_else(
                        || "登录主账号后查看关注的 UP 主发布的动态。".into(),
                        |error| error.to_string(),
                    );
                    return div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(ui::notice(self.palette, "关注动态", Some(&message)))
                        .child(
                            flow().justify_center().child(
                                Button::new("dynamic-sign-in")
                                    .ghost()
                                    .label("账号与登录")
                                    .on_click(
                                        cx.listener(|_, _, _, cx| cx.emit(DynamicsEvent::SignIn)),
                                    ),
                            ),
                        );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(
                        person
                            .as_ref()
                            .map(|person| self.muted(person.name.clone())),
                    )
                    .when(*picker, |body| {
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
                                                .on_click(
                                                    cx.listener(|view, _, _, cx| {
                                                        view.own_posts(cx)
                                                    }),
                                                ),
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
                                            app_core::accounts::Purpose::Main,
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
                    })
                    .child(self.listing(listing, cx))
            }
            Body::User(_, listing) | Body::Folded(_, listing) => self.listing(listing, cx),
            Body::Post(_, post) => match post {
                Load::Loading => ui::notice(self.palette, "正在加载动态…", None),
                Load::Ready(post) => div().child(self.post_card(post, true, cx)),
                Load::Failed(error) => {
                    ui::notice(self.palette, "无法打开动态", Some(&error.to_string()))
                        .child(self.refresh_button(cx))
                }
            },
            Body::Topics { results, .. } => match results {
                Load::Loading => ui::notice(self.palette, "正在加载话题…", None),
                Load::Failed(error) => {
                    ui::notice(self.palette, "无法加载话题", Some(&error.to_string()))
                }
                Load::Ready(items) if items.is_empty() => {
                    ui::notice(self.palette, "暂无话题", None)
                }
                Load::Ready(items) => {
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .children(items.iter().map(|topic| {
                            let selected = topic.clone();
                            self.section().child(
                                Button::new(format!("dynamic-topic-{}", topic.id))
                                    .ghost()
                                    .label(format!("#{}#", topic.name))
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(DynamicsEvent::Open(Screen::Topic(
                                            selected.clone(),
                                        )));
                                    })),
                            )
                        }))
                }
            },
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
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                view.topic_action(
                                                    like.clone(),
                                                    TopicAction::Like(!liked),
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
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                view.topic_action(
                                                    favorite.clone(),
                                                    TopicAction::Favorite(!saved),
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(
                                        Button::new("dyn-topic-share")
                                            .ghost()
                                            .label("复制话题链接")
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                view.copy_link(&share, cx)
                                            })),
                                    )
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
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(section)
                    .when(!listing.sorts.is_empty(), |body| {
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
                    })
                    .child(self.listing(listing, cx))
            }
        }
    }

    fn listing(&self, listing: &Listing, cx: &Context<Self>) -> Div {
        let state = &listing.posts;
        let mut visible = state
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| match row {
                FeedItem::Post(post) => self.allows_post(post),
                FeedItem::Folded(_) => true,
            })
            .peekable();
        let empty = visible.peek().is_none();
        div()
            .flex()
            .flex_col()
            .children(std::iter::from_fn(|| {
                let (index, row) = visible.next()?;
                let divider = visible.peek().is_some();
                Some(match row {
                    FeedItem::Post(post) => self
                        .post_card(post, false, cx)
                        .when(divider, |row| {
                            row.border_b_1().border_color(rgb(self.palette.border))
                        })
                        .into_any_element(),
                    FeedItem::Folded(label) => {
                        let target = match (&self.body, listing.source) {
                            (Body::Topic { topic, .. }, Source::Topic { sort, .. }) => {
                                Some(Screen::FoldedTopic {
                                    topic: topic.clone(),
                                    sort,
                                })
                            }
                            _ => None,
                        };
                        self.section()
                            .child(
                                Button::new(("dynamic-folded-topic", index))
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
                })
            }))
            .when(state.request.is_some(), |body| {
                body.child(ui::notice(self.palette, "正在加载动态…", None))
            })
            .when(state.request.is_none() && state.loaded && empty, |body| {
                body.child(ui::notice(self.palette, "暂无动态", None))
            })
            .children(state.error.as_ref().map(|error| {
                let append = error.append;
                let retry = if error.error.needs_sign_in() {
                    crate::account_view::login_button(
                        "dynamic-feed-login",
                        app_core::accounts::Purpose::Main,
                        cx,
                        move |view, _, cx| {
                            view.load_feed(append, cx);
                        },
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
            .when(
                state.next.is_some() && state.request.is_none() && state.error.is_none(),
                |body| {
                    body.child(
                        flow().justify_center().child(
                            Button::new("dynamic-load-more")
                                .label("继续加载")
                                .on_click(cx.listener(|view, _, _, cx| view.load_feed(true, cx))),
                        ),
                    )
                },
            )
    }

    fn refresh_button(&self, cx: &Context<Self>) -> Button {
        Button::new("dynamic-refresh")
            .ghost()
            .label("刷新")
            .disabled(self.work.is_some())
            .on_click(cx.listener(|view, _, _, cx| view.refresh(cx)))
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
