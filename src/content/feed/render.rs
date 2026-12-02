use chrono::{DateTime, Local};
use giligili::bilibili::{
    feed::{Card, CardTarget, RankCategory, Source},
    links::{SpaceLink, VideoLink},
};
use gpui_kit::{
    Anchor, AnyElement, Context, Div, FontWeight, ObjectFit, Window,
    assets::IconName,
    component::{
        Disableable, Icon, Selectable, Sizable,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rems, rgb, rgba,
};

use crate::{
    Incognito, MainView,
    gallery::{VideoCardMenu, VideoCreator},
    navigation::{HomeTab, Page},
    ui::{self, Load, Palette},
};

use super::super::list_playback_buttons;
use super::{Feed, LoadKind, Popular, Start, Status, actions::Feedback};

impl MainView {
    pub(crate) fn feed_contents(
        &self,
        tab: HomeTab,
        width: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let controls = match tab {
            HomeTab::Recommend => self.recommendation_sources(self.home_feed().borrow().source, cx),
            HomeTab::Ranking => self.ranking_categories(cx),
            HomeTab::Popular => self.popular_entries(palette, cx),
            _ => unreachable!(),
        };
        div().flex().flex_col().gap_3().child(controls).children(
            self.home_feed()
                .borrow()
                .current(tab)
                .map(|feed| self.feed_items(feed, width, palette, cx)),
        )
    }

    pub(crate) fn recommendation_sources(&self, selected: Source, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(Source::ALL.map(|source| {
                Button::new(("recommendation-source", source as usize))
                    .small()
                    .label(source.label())
                    .selected(selected == source)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.choose_recommendation_source(source, window, cx);
                    }))
            }))
    }

    fn ranking_categories(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(RankCategory::ALL.map(|category| {
                Button::new(("ranking-category", category as usize))
                    .small()
                    .label(category.label())
                    .selected(self.home_feed().borrow().region == category)
                    .on_click(cx.listener(move |view, _, _, cx| view.select_ranking(category, cx)))
            }))
    }

    fn popular_entries(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let active = self.home_feed().borrow().popular;
        let controls = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(self.popular_button(Popular::Videos, "综合热门", cx))
            .child(
                Button::new("popular-ranking")
                    .small()
                    .ghost()
                    .label("排行榜")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.open_page(Page::Home(HomeTab::Ranking), window, cx)
                    })),
            )
            .child(self.popular_button(Popular::Weekly, "每周必看", cx))
            .child(self.popular_button(Popular::Classics, "入站必刷", cx));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(controls)
            .when(active == Popular::Weekly, |bar| {
                bar.child(self.weekly_controls(palette, cx))
            })
    }

    fn popular_button(&self, page: Popular, label: &'static str, cx: &Context<Self>) -> Button {
        Button::new(label)
            .small()
            .ghost()
            .label(label)
            .selected(self.home_feed().borrow().popular == page)
            .on_click(cx.listener(move |view, _, _, cx| view.select_popular(page, cx)))
    }

    fn weekly_controls(&self, palette: Palette, cx: &Context<Self>) -> AnyElement {
        let retry = || {
            Button::new("retry-weekly")
                .label("重新加载")
                .on_click(cx.listener(|view, _, _, cx| Self::load_weekly_issues(view.feed_page(), cx)))
        };
        let state = self.home_feed().borrow();
        let Some(weekly) = &state.weekly else {
            return ui::notice(palette, "正在加载每周必看…", None).into_any_element();
        };
        match &weekly.issues {
            Load::Ready(issues) if weekly.selected.is_some() => {
                let selected = weekly.selected;
                let issues = issues.clone();
                let name = issues
                    .iter()
                    .find(|issue| Some(issue.number) == selected)
                    .map(|issue| issue.name.clone())
                    .unwrap_or_else(|| "切换期数".into());
                let view = cx.weak_entity();
                Button::new("weekly-issue")
                    .label(name)
                    .icon(IconName::ChevronDown)
                    .accessibility_label("切换每周必看期数")
                    .dropdown_menu(move |mut menu, _, _| {
                        menu = menu.scrollable(true).max_h(px(400.));
                        for issue in &issues {
                            let number = issue.number;
                            let view = view.clone();
                            menu = menu.item(
                                PopupMenuItem::new(issue.name.clone())
                                    .checked(selected == Some(number))
                                    .on_click(move |_, _, cx| {
                                        let _ = view
                                            .update(cx, |view, cx| view.select_weekly(number, cx));
                                    }),
                            );
                        }
                        menu
                    })
                    .into_any_element()
            }
            Load::Ready(_) => ui::notice(palette, "暂无每周必看", None)
                .child(retry())
                .into_any_element(),
            Load::Failed(error) => ui::notice(palette, "期数加载失败", Some(&error.to_string()))
                .child(retry())
                .into_any_element(),
            Load::Loading => ui::notice(palette, "正在加载每周必看…", None).into_any_element(),
        }
    }

    pub(crate) fn feed_status_bar(
        &self,
        tab: HomeTab,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if !tab.has_feed() {
            return None;
        }
        let feed = self.home_feed().borrow().current(tab)?;
        let actions = &self.home_feeds.actions;
        let busy = actions.pending();
        let undo = actions.can_undo(feed, self.home_feeds.feedback_uid(feed));
        let notice = if busy {
            Some("正在处理…")
        } else {
            actions
                .notice
                .as_deref()
                .or(self.home_feeds.platform_notice.as_deref())
        };
        if !(undo || notice.is_some()) {
            return None;
        }
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .py_1()
                .px_3()
                .bg(rgb(palette.surface))
                .border_b_1()
                .border_color(rgb(palette.border))
                .children(notice.map(|notice| {
                    div()
                        .text_sm()
                        .text_color(rgb(palette.muted))
                        .child(notice.to_owned())
                }))
                .when(undo, |row| {
                    row.child(
                        Button::new("undo-feed-feedback")
                            .small()
                            .label("撤销反馈")
                            .disabled(busy)
                            .on_click(
                                cx.listener(move |view, _, _, cx| view.undo_feedback(feed, cx)),
                            ),
                    )
                })
                .when(actions.notice.is_some(), |row| {
                    row.child(
                        Button::new("close-feed-notice")
                            .small()
                            .ghost()
                            .icon(IconName::X)
                            .tooltip("关闭提示")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.home_feeds.actions.notice = None;
                                cx.notify();
                            })),
                    )
                }),
        )
    }

    fn feed_items(&self, feed: Feed, width: f32, palette: Palette, cx: &Context<Self>) -> Div {
        let mut body = div().flex().flex_col().gap_3();
        if let Some((summary_feed, title, summary)) = &self.home_feeds.actions.summary
            && *summary_feed == feed
        {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_4()
                    .rounded_lg()
                    .bg(rgb(palette.surface))
                    .border_1()
                    .border_color(rgb(palette.border))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("AI 总结"))
                            .child(
                                Button::new("close-feed-summary")
                                    .small()
                                    .ghost()
                                    .label("关闭")
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.home_feeds.actions.summary = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(palette.muted))
                            .child(title.clone()),
                    )
                    .child(summary.summary.clone())
                    .children(summary.sections.iter().map(|section| {
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .text_sm()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(section.title.clone()),
                            )
                            .children(section.points.iter().map(|point| {
                                div().child(format!(
                                    "{}  {}",
                                    duration_label(point.seconds),
                                    point.text
                                ))
                            }))
                    })),
            );
        }
        let home = self.home_feed().borrow();
        let Some(state) = home.lists.get(&feed) else {
            return body.child(ui::notice(palette, "正在加载…", None));
        };
        let loading = matches!(state.status, Status::Loading { .. });
        let visible = |range: &[Card]| {
            range
                .iter()
                .any(|card| self.home_feeds.allows(&self.settings.feed, feed, card))
        };
        let any = visible(&state.cards);
        if any {
            if state.cards.iter().any(|card| {
                matches!(card.target, CardTarget::Video(_))
                    && self.home_feeds.allows(&self.settings.feed, feed, card)
            }) {
                body = body.child(div().flex().flex_wrap().gap_2().children(
                    list_playback_buttons(
                        palette,
                        false,
                        move |view: &mut MainView, action, window, cx| {
                            view.open_feed_video(feed, Start::List(action), window, cx)
                        },
                        cx,
                    ),
                ));
            }
            let marker = state
                .retained
                .as_ref()
                .filter(|range| {
                    self.settings.feed.show_marker
                        && self.settings.feed.keep_on_refresh
                        && visible(&state.cards[..range.start])
                        && visible(&state.cards[range.start..range.end])
                })
                .map(|range| range.start);
            body = match marker {
                Some(at) => body
                    .child(self.card_grid(feed, &state.cards[..at], 0, width, palette, cx))
                    .child(
                        div()
                            .text_center()
                            .py_2()
                            .text_sm()
                            .border_y_1()
                            .border_color(rgb(palette.border))
                            .text_color(rgb(palette.muted))
                            .child("上次看到这里"),
                    )
                    .child(self.card_grid(feed, &state.cards[at..], at, width, palette, cx)),
                None => body.child(self.card_grid(feed, &state.cards, 0, width, palette, cx)),
            };
        }
        match &state.status {
            Status::Loading { .. } => body = body.child(ui::notice(palette, "正在加载…", None)),
            Status::Failed(kind, error) => {
                let kind = *kind;
                body = body.child(
                    ui::notice(palette, "列表加载失败", Some(&error.to_string())).child(
                        Button::new("retry-feed").label("重试").on_click(
                            cx.listener(move |view, _, _, cx| Self::load_home_feed(view.feed_page(), feed, kind, cx)),
                        ),
                    ),
                );
            }
            Status::Ready if !any => {
                body = body.child(ui::notice(palette, "暂无符合条件的内容", None))
            }
            Status::Ready => {}
        }
        if let Some(next) = state.next {
            body = body.child(
                div().flex().justify_center().child(
                    Button::new("feed-load-more")
                        .label("加载更多")
                        .disabled(loading)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            Self::load_home_feed(view.feed_page(), feed, LoadKind::More(next), cx)
                        })),
                ),
            );
        }
        body
    }

    fn card_grid(
        &self,
        feed: Feed,
        cards: &[Card],
        offset: usize,
        width: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let (gap, card_width) = self.card_dimensions(width, true);
        div()
            .flex()
            .flex_wrap()
            .gap(px(gap))
            .children(cards.iter().enumerate().filter_map(|(index, card)| {
                self.home_feeds
                    .allows(&self.settings.feed, feed, card)
                    .then(|| self.feed_card(feed, card, offset + index, card_width, palette, cx))
            }))
    }

    fn feed_card(
        &self,
        feed: Feed,
        card: &Card,
        index: usize,
        width: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let target = card.target.clone();
        let open_key = target.clone();
        let video = match &card.target {
            CardTarget::Video(id) => {
                let play = id.clone();
                Some(
                    VideoCardMenu::new(
                        VideoLink { id: id.clone(), part: None, start: None },
                        &card.title,
                        card.cover.as_deref(),
                        VideoCreator::known(card.owner_id, &card.owner),
                    )
                    .on_play(cx.listener(move |view, _, window, cx| {
                        view.open_feed_video(
                            feed,
                            Start::Video { id: play.clone(), play_now: true },
                            window,
                            cx,
                        );
                    })),
                )
            }
            _ => None,
        };
        let time = card.duration.map(duration_label);
        let badge = match &card.target {
            CardTarget::Season(_) => card
                .badge
                .as_deref()
                .filter(|badge| *badge != "番剧")
                .map_or_else(
                    || Some("番剧".into()),
                    |badge| Some(format!("番剧 · {badge}")),
                ),
            CardTarget::Dynamic(_) => Some("动态".into()),
            CardTarget::Video(_) => card.badge.clone(),
        };
        let date = match feed {
            Feed::Recommended(Source::Web | Source::Desktop) => card
                .published
                .and_then(|unix| DateTime::from_timestamp(unix, 0))
                .map(|date| date.with_timezone(&Local).format("%Y-%m-%d").to_string()),
            _ => None,
        };
        let owner = card.owner_id.map(|uid| {
            Button::new("card-creator")
                .small()
                .ghost()
                .label(card.owner.clone())
                .max_w_full()
                .justify_start()
                .tooltip(format!("打开 {} 的主页", card.owner))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.open_space(SpaceLink::home(uid), window, cx)
                }))
        });
        let element = div()
            .id(("feed-card", index))
            .w(px(width))
            .flex_none()
            .rounded_lg()
            .border_1()
            .overflow_hidden()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .hover(move |style| style.border_color(rgb(palette.accent)))
            .child(
                div().id("play-card")
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .focus(move |style| style.bg(rgb(palette.hover)))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.open_card(feed, &target, window, cx)
                    }))
                    .on_key_down(cx.listener(
                        move |view, event: &gpui_kit::KeyDownEvent, window, cx| {
                            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                cx.stop_propagation();
                                view.open_card(feed, &open_key, window, cx);
                            }
                        },
                    ))
                    .child(
                        div()
                            .w_full()
                            .h(px((width * 9. / 16.).min(360.)))
                            .relative()
                            .child(ui::cover(card.cover.as_ref(), ObjectFit::Cover))
                            .children(time.map(|time| {
                                div()
                                    .absolute()
                                    .bottom_2()
                                    .right_2()
                                    .child(cover_label(time))
                            }))
                            .children(badge.map(|badge| {
                                div().absolute().top_2().left_2().child(cover_label(badge))
                            })),
                    )
                    .child(
                        div()
                            .px_2()
                            .pt_2()
                            .h(rems(3.15))
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(rems(1.25))
                            .line_clamp(2)
                            .child(card.title.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_2()
                    .pb_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(rgb(palette.muted))
                            .children(card.views.map(|count| metric(IconName::CirclePlay, count)))
                            .children(card.danmaku.map(|count| metric(IconName::Captions, count)))
                            .children(date.map(|date| div().ml_auto().truncate().child(date))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(rgb(palette.muted))
                                    .children(owner)
                                    .when(card.owner_id.is_none(), |line| {
                                        line.child(card.owner.clone())
                                    }),
                            )
                            .child(self.card_menu(feed, card, cx)),
                    )
                    .children(card.followed.then(|| card_tag("已关注", palette)))
                    .children(
                        card.reason
                            .as_deref()
                            .map(|reason| card_tag(reason, palette)),
                    ),
            );
        VideoCardMenu::bind(element, video)
    }

    fn card_menu(&self, feed: Feed, card: &Card, cx: &Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        let card = card.clone();
        let ai = self.settings.video.ai_summary;
        let private = cx.global::<Incognito>().is_enabled();
        let accounts = super::AccountRevision::read(cx);
        Button::new("feed-card-more")
            .ghost()
            .small()
            .icon(IconName::Ellipsis)
            .accessibility_label("更多卡片操作")
            .tooltip("更多")
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, window, cx| {
                let action = |label, command: MenuAction| {
                    let view = view.clone();
                    PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        let command = command.clone();
                        let _ = view.update(cx, |view, cx| {
                            if view.card_accounts_current(accounts, cx) {
                                command.run(view, window, cx);
                            }
                        });
                    })
                };
                if let CardTarget::Video(id) = &card.target {
                    if let Some(bvid) = card.bvid() {
                        menu = menu.item(action("复制 BV 号", MenuAction::Copy(bvid.to_string())));
                    }
                    menu = menu.item(action("加入稍后再看", MenuAction::Later(id.clone())));
                    if ai {
                        menu = menu.item(action(
                            "AI 总结",
                            MenuAction::Summary(feed, Box::new(card.clone())),
                        ));
                    }
                }
                if let Feed::Recommended(source) = feed {
                    if source == Source::App {
                        if let Some(feedback) = &card.app_feedback {
                            let view = view.clone();
                            let feedback = feedback.clone();
                            let target = card.target.clone();
                            menu = menu.submenu(
                                "不感兴趣",
                                window,
                                cx,
                                move |mut menu: PopupMenu, _, _| {
                                    for reason in &feedback.reasons {
                                        let view = view.clone();
                                        let reason = reason.clone();
                                        let target = target.clone();
                                        let feedback = feedback.clone();
                                        menu = menu.item(
                                            PopupMenuItem::new(reason.label.clone()).on_click(
                                                move |_, _, cx| {
                                                    let _ = view.update(cx, |view, cx| {
                                                        if view.card_accounts_current(accounts, cx)
                                                        {
                                                            view.submit_feedback(
                                                                source,
                                                                target.clone(),
                                                                Feedback::App(
                                                                    feedback.clone(),
                                                                    reason.clone(),
                                                                ),
                                                                cx,
                                                            );
                                                        }
                                                    });
                                                },
                                            ),
                                        );
                                    }
                                    menu
                                },
                            );
                        }
                    } else if let Some(aid) = card.aid {
                        menu = menu.item(action(
                            "点踩 · 不感兴趣",
                            MenuAction::Feedback(
                                source,
                                card.target.clone(),
                                Feedback::Dislike(aid),
                            ),
                        ));
                    }
                }
                if let Some(uid) = card.owner_id {
                    menu = menu
                        .separator()
                        .item(action("打开 UP 主主页", MenuAction::Creator(uid)))
                        .item(action(
                            "本地屏蔽 UP 主",
                            MenuAction::Hide(uid, card.owner.clone()),
                        ))
                        .item(action(
                            "拉黑 UP 主",
                            MenuAction::Block(uid, card.owner.clone()),
                        ));
                }
                menu.separator().item(action(
                    if private {
                        "退出无痕模式"
                    } else {
                        "进入无痕模式"
                    },
                    MenuAction::Incognito,
                ))
            })
    }
}

#[derive(Clone)]
enum MenuAction {
    Copy(String),
    Later(giligili::bilibili::links::VideoId),
    Summary(Feed, Box<Card>),
    Feedback(Source, CardTarget, Feedback),
    Creator(std::num::NonZeroU64),
    Hide(std::num::NonZeroU64, String),
    Block(std::num::NonZeroU64, String),
    Incognito,
}

impl MenuAction {
    fn run(self, view: &mut MainView, window: &mut Window, cx: &mut Context<MainView>) {
        match self {
            Self::Copy(bvid) => view.copy_bvid(bvid, cx),
            Self::Later(id) => view.add_watch_later(id, cx),
            Self::Summary(feed, card) => view.open_ai_summary(feed, *card, cx),
            Self::Feedback(source, target, feedback) => {
                view.submit_feedback(source, target, feedback, cx)
            }
            Self::Creator(uid) => view.open_space(SpaceLink::home(uid), window, cx),
            Self::Hide(uid, name) => view.hide_creator(uid, &name, cx),
            Self::Block(uid, name) => view.confirm_creator_block(uid, &name, window, cx),
            Self::Incognito => view.toggle_incognito(window, cx),
        }
    }
}

fn cover_label(text: String) -> Div {
    div()
        .max_w_full()
        .truncate()
        .px_1()
        .rounded_sm()
        .text_xs()
        .bg(rgba(0x101218db))
        .text_color(rgb(0xffffff))
        .child(text)
}

fn card_tag(text: &str, palette: Palette) -> Div {
    div()
        .truncate()
        .text_xs()
        .text_color(rgb(palette.accent))
        .child(text.to_owned())
}

fn metric(icon: IconName, count: u64) -> Div {
    let label = match count {
        100_000_000.. => format!("{:.1}亿", count as f64 / 100_000_000.),
        10_000.. => format!("{:.1}万", count as f64 / 10_000.),
        _ => count.to_string(),
    };
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(Icon::new(icon).size(px(12.)))
        .child(label)
}

fn duration_label(seconds: u64) -> String {
    let hours = seconds / 3600;
    let minutes = seconds / 60 % 60;
    let seconds = seconds % 60;
    if hours == 0 {
        format!("{minutes:02}:{seconds:02}")
    } else {
        format!("{hours}:{minutes:02}:{seconds:02}")
    }
}
