use std::rc::Rc;

use app_core::{
    feed::{Card, CardTarget, RankCategory, Source},
    links::{SpaceLink, VideoLink},
    list::ListAction,
};
use chrono::{DateTime, Local};
use gpui_kit::{
    Anchor, AnyElement, App, Context, Div, FontWeight, ObjectFit, RenderOnce, Window,
    assets::IconName,
    component::{
        Disableable, Icon, Selectable, Sizable, Size,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
        skeleton::Skeleton,
        spinner::Spinner,
    },
    div,
    prelude::*,
    px, rgb, rgba,
};

use crate::{
    Incognito, MainView,
    gallery::{VideoCardMenu, VideoCreator},
    navigation::{HomeTab, Page},
    ui::{self, Load, Palette},
};

use super::{CardFocus, Feed, Popular, Start, Status, actions::Feedback};

impl MainView {
    pub(crate) fn feed_contents(
        &self,
        tab: HomeTab,
        width: f32,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let controls = match tab {
            HomeTab::Ranking => Some(self.ranking_categories(cx)),
            HomeTab::Popular => Some(self.popular_entries(palette, cx)),
            _ => None,
        };
        div().flex().flex_col().gap_3().children(controls).children(
            self.home_feed()
                .borrow()
                .current(tab)
                .map(|feed| self.feed_items(feed, width, palette, window, cx)),
        )
    }

    pub(crate) fn home_feed_actions(&self, tab: HomeTab, cx: &Context<Self>) -> Div {
        let size = 28. * self.settings.scale();
        if !tab.has_feed() {
            return div();
        }
        let home = self.home_feed().borrow();
        let feed = home.current(tab);
        let selected = home.source;
        let has_videos = feed
            .and_then(|feed| home.lists.get(&feed))
            .is_some_and(|state| {
                state
                    .cards
                    .iter()
                    .any(|card| matches!(card.target, CardTarget::Video(_)))
            });
        let weak = cx.weak_entity();
        div().flex().items_center().gap_1().when_some(
            feed.filter(|_| has_videos || tab == HomeTab::Recommend),
            |row, feed| {
                row.child(
                    Self::icon_button("home-feed-actions", IconName::Ellipsis, "浏览选项", size)
                        .dropdown_menu_with_anchor(
                            Anchor::TopRight,
                            move |mut menu, window, cx| {
                                if tab == HomeTab::Recommend {
                                    let weak = weak.clone();
                                    menu = menu.submenu(
                                        "推荐来源",
                                        window,
                                        cx,
                                        move |mut menu: PopupMenu, _, _| {
                                            for source in Source::ALL {
                                                let weak = weak.clone();
                                                menu = menu.item(
                                                    PopupMenuItem::new(source.label())
                                                        .checked(source == selected)
                                                        .on_click(move |_, window, cx| {
                                                            let _ = weak.update(cx, |view, cx| {
                                                                view.choose_recommendation_source(
                                                                    source, window, cx,
                                                                );
                                                            });
                                                        }),
                                                );
                                            }
                                            menu
                                        },
                                    );
                                    if has_videos {
                                        menu = menu.separator();
                                    }
                                }
                                if has_videos {
                                    for (action, label) in [
                                        (ListAction::All, "播放全部"),
                                        (ListAction::Continue, "继续播放"),
                                        (ListAction::Reverse, "倒序播放"),
                                    ] {
                                        let weak = weak.clone();
                                        menu = menu.item(PopupMenuItem::new(label).on_click(
                                            move |_, window, cx| {
                                                let _ = weak.update(cx, |view, cx| {
                                                    view.open_feed_video(
                                                        feed,
                                                        Start::List(action),
                                                        window,
                                                        cx,
                                                    )
                                                });
                                            },
                                        ));
                                    }
                                }
                                menu
                            },
                        ),
                )
            },
        )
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
            Button::new("retry-weekly").label("重新加载").on_click(
                cx.listener(|view, _, _, cx| Self::load_weekly_issues(view.feed_page(), cx)),
            )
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

    fn feed_items(
        &self,
        feed: Feed,
        width: f32,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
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
            return body;
        };
        let visible = |range: &[Card]| {
            range
                .iter()
                .any(|card| self.home_feeds.allows(&self.settings.feed, feed, card))
        };
        let any = visible(&state.cards);
        if any {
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
                    .child(self.card_grid(feed, &state.cards[..at], 0, width, palette, window, cx))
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
                    .child(self.card_grid(
                        feed,
                        &state.cards[at..],
                        at,
                        width,
                        palette,
                        window,
                        cx,
                    )),
                None => {
                    body.child(self.card_grid(feed, &state.cards, 0, width, palette, window, cx))
                }
            };
        }
        match &state.status {
            Status::Loading { visible: true, .. } if !any => {
                body = body.child(self.feed_skeleton(width, palette, cx))
            }
            Status::Loading { visible: true, .. } => {
                body = body.child(
                    div()
                        .flex()
                        .justify_center()
                        .items_center()
                        .gap_2()
                        .py_2()
                        .when(!cx.reduce_motion(), |row| row.child(Spinner::new()))
                        .child("加载中"),
                );
            }
            Status::Loading { visible: false, .. } => {}
            Status::Failed(kind, error) => {
                let kind = *kind;
                body = body.child(
                    ui::status(
                        palette,
                        ui::Notice::Error,
                        "列表加载失败",
                        Some(&error.to_string()),
                    )
                    .child(
                        Button::new("retry-feed")
                            .primary()
                            .mt_2()
                            .label("重试")
                            .on_click(cx.listener(move |view, _, _, cx| {
                                Self::load_home_feed(view.feed_page(), feed, kind, cx)
                            })),
                    ),
                );
            }
            Status::Ready if !any => {
                body = body.child(ui::notice(palette, "暂无符合条件的内容", None))
            }
            Status::Ready => {}
        }
        if let Some(cursor) = state.ready_cursor() {
            let page = Rc::downgrade(self.feed_page());
            let view = cx.weak_entity();
            let threshold = px(24. * self.settings.scale());
            body = body.on_children_prepainted(move |children, window, cx| {
                let viewport = window.content_mask().bounds;
                if viewport.size.height <= px(0.)
                    || children
                        .last()
                        .is_some_and(|bounds| bounds.bottom() > viewport.bottom() + threshold)
                {
                    return;
                }
                let page = page.clone();
                let view = view.clone();
                window.defer(cx, move |_, cx| {
                    if let Some(page) = page.upgrade() {
                        let _ = view.update(cx, |view, cx| {
                            view.append_home_feed(&page, feed, cursor, cx);
                        });
                    }
                });
            });
        }
        body
    }

    fn feed_skeleton(&self, width: f32, palette: Palette, cx: &Context<Self>) -> Div {
        let grid = self.card_dimensions(width, true);
        let card_width = grid.width;
        let scale = self.settings.scale();
        let placeholder = |width: f32, height: f32| {
            if cx.reduce_motion() {
                div()
                    .w(px(width))
                    .h(px(height))
                    .rounded(px(4.))
                    .bg(rgb(palette.hover))
                    .into_any_element()
            } else {
                Skeleton::new()
                    .w(px(width))
                    .h(px(height))
                    .rounded(px(4.))
                    .into_any_element()
            }
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                grid.container()
                    .gap_y(px(24. * scale))
                    .children((0..usize::from(grid.columns) * 2).map(|_| {
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(placeholder(card_width, card_width * 9. / 16.))
                            .child(placeholder(card_width * 0.9, 14. * scale))
                            .child(placeholder(card_width * 0.66, 14. * scale))
                            .child(placeholder(card_width * 0.42, 12. * scale))
                    })),
            )
            .when(cx.reduce_motion(), |status| {
                status.child(div().text_center().child("加载中"))
            })
    }

    fn card_grid(
        &self,
        feed: Feed,
        cards: &[Card],
        offset: usize,
        width: f32,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let grid = self.card_dimensions(width, true);
        grid.container()
            .gap_y(px(24. * self.settings.scale()))
            .children(cards.iter().enumerate().filter_map(|(index, card)| {
                self.home_feeds
                    .allows(&self.settings.feed, feed, card)
                    .then(|| {
                        self.feed_card(feed, card, offset + index, grid.width, palette, window, cx)
                    })
            }))
    }

    fn feed_card(
        &self,
        feed: Feed,
        card: &Card,
        index: usize,
        width: f32,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let scale = self.settings.scale();
        let target = card.target.clone();
        let focus = self
            .home_feed()
            .borrow()
            .focus
            .borrow_mut()
            .entry(target.clone())
            .or_insert_with(|| CardFocus {
                play: cx.focus_handle().tab_stop(true),
                later: cx.focus_handle().tab_stop(true),
            })
            .clone();
        let (video, preview, later) = match &card.target {
            CardTarget::Video(id) => {
                let play = id.clone();
                let menu = VideoCardMenu::new(
                    VideoLink {
                        id: id.clone(),
                        part: None,
                        start: None,
                    },
                    &card.title,
                    card.cover.as_deref(),
                    VideoCreator::known(card.owner_id, &card.owner),
                )
                .on_play(cx.listener(move |view, _, window, cx| {
                    view.open_feed_video(
                        feed,
                        Start::Video {
                            id: play.clone(),
                            play_now: true,
                        },
                        window,
                        cx,
                    );
                }));
                let preview = self
                    .home_feeds
                    .preview
                    .as_ref()
                    .filter(|preview| preview.id == *id);
                let id = id.clone();
                let accounts = super::AccountRevision::read(cx);
                let later =
                    Self::icon_button("watch-later", IconName::Clock, "稍后再看", 28. * scale)
                        .track_focus(&focus.later)
                        .bg(rgb(palette.popover))
                        .border_1()
                        .border_color(rgb(palette.border))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.stop_feed_preview(window, cx);
                            if view.card_accounts_current(accounts, cx) {
                                MenuAction::Later(id.clone()).run(view, window, cx);
                            }
                        }));
                (
                    Some(menu),
                    preview.map(|preview| preview.frame.clone()),
                    Some(later),
                )
            }
            _ => (None, None, None),
        };
        let keyboard_focus = window.last_input_was_keyboard()
            && (focus.play.is_focused(window) || focus.later.is_focused(window));
        let expose_later = preview.is_some() || keyboard_focus;
        let date = match feed {
            Feed::Recommended(Source::Web | Source::Desktop) => card
                .published
                .and_then(|unix| DateTime::from_timestamp(unix, 0))
                .map(|date| date.with_timezone(&Local).format("%Y-%m-%d").to_string()),
            _ => None,
        };
        let creator = match card.owner_id {
            Some(uid) => Button::new("card-creator")
                .ghost()
                .compact()
                .p_0()
                .w_full()
                .h(px(22. * scale))
                .max_w_full()
                .justify_start()
                .text_color(rgb(palette.muted))
                .tooltip(format!("打开 {} 的主页", card.owner))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12. * scale))
                        .line_height(px(18. * scale))
                        .child(card.owner.clone()),
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.open_space(SpaceLink::home(uid), window, cx);
                }))
                .into_any_element(),
            None => div()
                .truncate()
                .child(card.owner.clone())
                .into_any_element(),
        };
        let hover_card = Rc::new(card.clone());
        let hover_end = hover_card.clone();
        let play_focus = focus.play.clone();
        let title = card.title.clone();
        let cover_badge = match &card.target {
            CardTarget::Season(_) => card.badge.as_deref().or(Some("番剧")),
            CardTarget::Dynamic(_) => Some("动态"),
            CardTarget::Video(_) => card.badge.as_deref(),
        };
        let open = Rc::new(
            cx.listener(move |view, _: &gpui_kit::ClickEvent, window, cx| {
                *view.feed_page().resume_focus.borrow_mut() = Some(play_focus.clone());
                view.open_card(feed, &target, window, cx);
            }),
        );
        let open_cover = open.clone();
        let cover = div()
            .relative()
            .w_full()
            .h(px(width * 9. / 16.))
            .rounded(px(4.))
            .overflow_hidden()
            .child(ui::cover(card.cover.as_ref(), ObjectFit::Cover))
            .children(preview.map(|frame| div().absolute().inset_0().child(frame)))
            .children(card.duration.map(|time| {
                div()
                    .absolute()
                    .bottom(px(6. * scale))
                    .right(px(6. * scale))
                    .child(cover_label(duration_label(time), scale))
            }))
            .children(cover_badge.map(|label| {
                div()
                    .absolute()
                    .top(px(6. * scale))
                    .left(px(6. * scale))
                    .child(ui::badge(palette, label.to_owned(), None, false))
            }));
        let element = div()
            .id(("feed-card", index))
            .relative()
            .w_full()
            .min_w_0()
            .child(
                div()
                    .id("card-cover")
                    .relative()
                    .on_mouse_move(cx.listener(move |view, _, window, cx| {
                        view.hover_feed_cover(&hover_card, true, width, window, cx);
                    }))
                    .on_hover(cx.listener(move |view, hovered, window, cx| {
                        if !hovered {
                            view.hover_feed_cover(&hover_end, false, width, window, cx);
                        }
                    }))
                    .child(
                        Button::new("play-card")
                            .ghost()
                            .p_0()
                            .h_auto()
                            .w_full()
                            .track_focus(&focus.play)
                            .accessibility_label(format!("播放 {title}"))
                            .on_click(move |event, window, cx| open_cover(event, window, cx))
                            .child(cover),
                    )
                    .children(later.map(|button| WatchLater {
                        button,
                        visible: expose_later,
                        keyboard_focus,
                        scale,
                    })),
            )
            .child(
                div()
                    .id("card-title")
                    .mt(px(6. * scale))
                    .w_full()
                    .h(px(44. * scale))
                    .overflow_hidden()
                    .text_size(px(14. * scale))
                    .text_color(rgb(palette.ink))
                    .font_weight(FontWeight::MEDIUM)
                    .line_height(px(22. * scale))
                    .line_clamp(2)
                    .cursor_pointer()
                    .hover(move |title| title.text_color(rgb(palette.accent)))
                    .on_click(move |event, window, cx| open(event, window, cx))
                    .child(title),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .h(px(28. * scale))
                    .gap(px(6. * scale))
                    .text_size(px(12. * scale))
                    .line_height(px(18. * scale))
                    .text_color(rgb(palette.muted))
                    .child(div().flex_1().min_w_0().truncate().child(creator))
                    .children(
                        card.followed
                            .then(|| ui::badge(palette, "已关注", None, false)),
                    )
                    .children(
                        (width >= 350. * scale)
                            .then_some(date)
                            .flatten()
                            .map(|date| div().flex_none().child(date)),
                    )
                    .children(card.views.map(|count| metric(IconName::Eye, count, scale)))
                    .children(
                        card.danmaku
                            .map(|count| metric(IconName::Captions, count, scale)),
                    )
                    .child(self.card_menu(feed, card, cx)),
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
            .with_size(Size::Size(px(28. * self.settings.scale())))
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
                if let Some(reason) = &card.reason {
                    menu = menu.label(reason.clone()).separator();
                }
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
    Later(app_core::links::VideoId),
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

#[derive(IntoElement)]
struct WatchLater {
    button: Button,
    visible: bool,
    keyboard_focus: bool,
    scale: f32,
}

impl RenderOnce for WatchLater {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let opacity = ui::player::presence(
            "watch-later-fade",
            self.visible,
            self.keyboard_focus,
            window,
            cx,
        );
        div()
            .absolute()
            .top(px(6. * self.scale))
            .right(px(6. * self.scale))
            .opacity(opacity.progress)
            .child(self.button)
    }
}

fn cover_label(text: String, scale: f32) -> Div {
    div()
        .max_w_full()
        .truncate()
        .px(px(4. * scale))
        .rounded(px(4.))
        .text_size(px(11. * scale))
        .line_height(px(14. * scale))
        .bg(rgba(ui::theme::COVER_TIME))
        .text_color(rgb(ui::theme::player::INK))
        .child(text)
}

fn metric(icon: IconName, count: u64, scale: f32) -> Div {
    let label = match count {
        100_000_000.. => format!("{:.1}亿", count as f64 / 100_000_000.),
        10_000.. => format!("{:.1}万", count as f64 / 10_000.),
        _ => count.to_string(),
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4. * scale))
        .child(Icon::new(icon).size(px(12. * scale)))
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
