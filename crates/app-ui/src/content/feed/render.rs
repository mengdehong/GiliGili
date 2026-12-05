use std::rc::Rc;

use app_core::{
    feed::{Card, CardTarget, RankCategory, Source},
    links::{LinkTarget, SpaceLink, VideoLink},
    list::ListAction,
};
use chrono::{DateTime, Local};
use gpui_kit::{
    Anchor, AnyElement, App, ClipboardItem, Context, Div, FontWeight, Pixels, RenderOnce,
    SharedString, TextOverflow, TextStyle, Window,
    assets::IconName,
    component::{
        Disableable, Icon, Sizable, Size, WindowExt,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
        skeleton::Skeleton,
    },
    div,
    prelude::*,
    px, rgb, rgba,
};

use crate::{
    InterfaceFonts, MainView,
    content::{CardGrid, PaginationTrigger, browse_sections},
    gallery::{VideoCardMenu, VideoCreator},
    navigation::{HomeTab, Page},
    preferences::feed::FeedPrefs,
    shortcuts::GridCommand,
    ui::{
        self, Palette, Read,
        browse::{ScrollArrows, SubTabAlignment, sub_tab, sub_tab_bar},
    },
};

use super::{AppendTrigger, CardFocus, Feed, Popular, Start, Status, actions::Feedback};

impl MainView {
    pub(crate) fn home_grid_available(&self, tab: HomeTab, command: GridCommand) -> bool {
        match command {
            GridCommand::PreviousCategory | GridCommand::NextCategory => {
                matches!(tab, HomeTab::Ranking | HomeTab::Popular)
            }
            GridCommand::Top => true,
            _ => {
                let home = self.home_feed().borrow();
                home.current(tab)
                    .and_then(|feed| home.lists.get(&feed))
                    .is_some_and(|state| state.keyboard.borrow().has_items())
            }
        }
    }

    pub(crate) fn navigate_home_feed(
        &mut self,
        tab: HomeTab,
        command: GridCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match command {
            GridCommand::PreviousCategory | GridCommand::NextCategory => {
                let direction = command == GridCommand::NextCategory;
                match tab {
                    HomeTab::Ranking => {
                        let active = self.home_feed().borrow().region;
                        if let Some(category) =
                            super::super::adjacent_category(&RankCategory::ALL, active, direction)
                        {
                            self.select_ranking(category, cx);
                        }
                    }
                    HomeTab::Popular => {
                        let active = self.home_feed().borrow().popular;
                        if let Some(category) = super::super::adjacent_category(
                            &[Popular::Videos, Popular::Weekly, Popular::Classics],
                            active,
                            direction,
                        ) {
                            self.select_popular(category, cx);
                        }
                    }
                    _ => return false,
                }
                return true;
            }
            GridCommand::Top => {
                let home = self.home_feed().borrow();
                if let Some(state) = home.current(tab).and_then(|feed| home.lists.get(&feed)) {
                    state.keyboard.borrow_mut().clear();
                }
                self.feed_page().reset_scroll();
                cx.notify();
                return true;
            }
            _ => {}
        }
        let (feed, target) =
            {
                let home = self.home_feed().borrow();
                let Some((feed, state)) = home
                    .current(tab)
                    .and_then(|feed| home.lists.get(&feed).map(|state| (feed, state)))
                else {
                    return false;
                };
                let mut keyboard = state.keyboard.borrow_mut();
                if let Some((target, _)) = home.focus.borrow().iter().find(|(_, focus)| {
                    focus.play.is_focused(window) || focus.later.is_focused(window)
                }) {
                    keyboard.select(target);
                }
                let Some(target) = keyboard.navigate(command) else {
                    return false;
                };
                if !state.cards.iter().any(|card| {
                    card.target == target && self.home_feeds.allows(&self.settings.feed, feed, card)
                }) {
                    return false;
                }
                (feed, target)
            };
        match command {
            GridCommand::Open => {
                *self.feed_page().resume_focus.borrow_mut() = Some(self.grid_focus.clone());
                self.open_card(feed, &target, true, window, cx);
            }
            GridCommand::OpenInNewWindow => {
                self.open_link_in_new_window(card_link(&target), window, cx);
            }
            _ => self.grid_focus.focus(window, cx),
        }
        cx.notify();
        true
    }

    pub(crate) fn feed_contents(
        &self,
        tab: HomeTab,
        grid: CardGrid,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let controls = match tab {
            HomeTab::Ranking => Some(self.ranking_categories(palette, cx)),
            HomeTab::Popular => Some(self.popular_entries(palette, cx)),
            _ => None,
        };
        browse_sections(controls, self.settings.scale()).children(
            self.home_feed()
                .borrow()
                .current(tab)
                .map(|feed| self.feed_items(feed, grid, palette, window, cx)),
        )
    }

    pub(crate) fn home_feed_menu(
        &self,
        tab: HomeTab,
        cx: &Context<Self>,
    ) -> Option<impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static>
    {
        if !tab.has_feed() {
            return None;
        }
        let home = self.home_feed().borrow();
        let feed = home.current(tab)?;
        let selected = self.settings.feed.source;
        let active_source = home.source;
        let has_videos = home.lists.get(&feed).is_some_and(|state| {
            state
                .cards
                .iter()
                .any(|card| matches!(card.target, CardTarget::Video(_)))
        });
        if !has_videos && tab != HomeTab::Recommend {
            return None;
        }
        let weak = cx.weak_entity();
        Some(
            move |mut menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>| {
                if tab == HomeTab::Recommend {
                    let weak = weak.clone();
                    menu = menu.submenu(
                        "推荐来源",
                        window,
                        cx,
                        move |mut menu: PopupMenu, _, _| {
                            for (source, label) in FeedPrefs::SOURCES {
                                let weak = weak.clone();
                                let title = if source.is_none() && selected.is_none() {
                                    format!("{label}（{}）", active_source.label())
                                } else {
                                    label.to_owned()
                                };
                                menu = menu.item(
                                    PopupMenuItem::new(title)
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
                        menu =
                            menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                                let _ = weak.update(cx, |view, cx| {
                                    view.open_feed_video(feed, Start::List(action), window, cx);
                                });
                            }));
                    }
                }
                menu
            },
        )
    }

    fn ranking_categories(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let region = self.home_feed().borrow().region;
        div().flex().child(sub_tab_bar(
            "ranking-categories",
            RankCategory::ALL.map(|category| {
                sub_tab(
                    ("ranking-category", category as usize),
                    category.label(),
                    None,
                    region == category,
                    palette,
                )
                .on_click(cx.listener(move |view, _, _, cx| view.select_ranking(category, cx)))
            }),
            ScrollArrows::Hidden,
            SubTabAlignment::Center,
        ))
    }

    fn popular_entries(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let active = self.home_feed().borrow().popular;
        let category = |page, label, icon| {
            sub_tab(label, label, Some(icon), active == page, palette)
                .on_click(cx.listener(move |view, _, _, cx| view.select_popular(page, cx)))
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(sub_tab_bar(
                "popular-entries",
                [
                    category(Popular::Videos, "综合热门", IconName::Activity),
                    sub_tab(
                        "popular-ranking",
                        "排行榜",
                        Some(IconName::SortDescending),
                        false,
                        palette,
                    )
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.open_page(Page::Home(HomeTab::Ranking), window, cx)
                    })),
                    category(Popular::Weekly, "每周必看", IconName::Calendar),
                    category(Popular::Classics, "入站必刷", IconName::Star),
                ],
                ScrollArrows::OnOverflow(palette),
                SubTabAlignment::Center,
            ))
            .when(active == Popular::Weekly, |bar| {
                bar.child(
                    div()
                        .flex()
                        .justify_end()
                        .child(self.weekly_controls(palette, cx)),
                )
            })
    }

    fn weekly_controls(&self, palette: Palette, cx: &Context<Self>) -> AnyElement {
        let status = |label| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_sm()
                .text_color(rgb(palette.muted))
                .child(label)
        };
        let retry = || {
            Button::new("retry-weekly")
                .small()
                .label("重新加载")
                .on_click(
                    cx.listener(|view, _, _, cx| Self::load_weekly_issues(view.feed_page(), cx)),
                )
        };
        let state = self.home_feed().borrow();
        match &state.weekly {
            Read::Ready(weekly) if weekly.selected.is_some() => {
                let selected = weekly.selected;
                let issues = weekly.issues.clone();
                let name = issues
                    .iter()
                    .find(|issue| Some(issue.number) == selected)
                    .map(|issue| issue.name.clone())
                    .unwrap_or_else(|| "切换期数".into());
                let view = cx.weak_entity();
                Button::new("weekly-issue")
                    .label(name)
                    .dropdown_caret(true)
                    .accessibility_label("切换每周必看期数")
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                        menu = menu.scrollable(true).max_h(px(267.));
                        for issue in &issues {
                            let number = issue.number;
                            let label = SharedString::from(issue.name.clone());
                            let text = label.clone();
                            let view = view.clone();
                            menu = menu.item(
                                PopupMenuItem::element(move |_, _| {
                                    div()
                                        .min_w_0()
                                        .py_2()
                                        .truncate()
                                        .text_base()
                                        .child(text.clone())
                                })
                                .accessibility_label(label)
                                .checked(selected == Some(number))
                                .on_click(move |_, _, cx| {
                                    let _ =
                                        view.update(cx, |view, cx| view.select_weekly(number, cx));
                                }),
                            );
                        }
                        menu
                    })
                    .into_any_element()
            }
            Read::Ready(_) => status("暂无每周必看").child(retry()).into_any_element(),
            Read::Failed(error) => status("期数加载失败")
                .child(retry().tooltip(error.to_string()))
                .into_any_element(),
            Read::Idle | Read::Loading { .. } => status("正在加载期数…").into_any_element(),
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
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.undo_feedback(feed, window, cx)
                            })),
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
        grid: CardGrid,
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
        let mut indices: Vec<_> = state
            .cards
            .iter()
            .enumerate()
            .filter_map(|(index, card)| {
                self.home_feeds
                    .allows(&self.settings.feed, feed, card)
                    .then_some(index)
            })
            .collect();
        state.keyboard.borrow_mut().layout(
            indices
                .iter()
                .map(|&index| state.cards[index].target.clone()),
        );
        let visible_cards = indices.len();
        let any = visible_cards > 0;
        if any {
            let scale = self.settings.scale();
            let card = FeedCardLayout::new(grid.width, scale, window);
            let columns = usize::from(grid.columns);
            let mut title_style = window.text_style();
            title_style.font_family = cx
                .global::<InterfaceFonts>()
                .resolve(&self.settings)
                .to_owned()
                .into();
            title_style.font_weight = FeedCardLayout::TITLE_WEIGHT;
            let cards = |first, indices: Vec<usize>| {
                let heights = indices.chunks(columns).map(|row| {
                    let wraps = row.iter().any(|&index| {
                        card.title_wraps(&state.cards[index].title, &title_style, window)
                    });
                    let lines = if wraps { 2. } else { 1. };
                    card.height_without_title() + card.title_line * lines
                });
                let preview = self.home_feeds.preview.as_ref().and_then(|preview| {
                    let position = indices.iter().position(|&index| {
                        matches!(&state.cards[index].target, CardTarget::Video(id) if *id == preview.id)
                    })?;
                    Some((position / columns, preview.frame.entity_id()))
                });
                let view = cx.weak_entity();
                grid.visible_rows_with_heights(
                    indices.len(),
                    heights.collect::<Vec<_>>().into_iter(),
                    scale,
                    window,
                    move |rows, window, cx| {
                        if let Some((row, frame)) = preview
                            && !rows.cover_visible(row, card.cover)
                        {
                            let view = view.clone();
                            window.defer(cx, move |window, cx| {
                                let _ =
                                    view.update(cx, |view, cx| {
                                        if view.home_feeds.preview.as_ref().is_some_and(|preview| {
                                            preview.frame.entity_id() == frame
                                        }) {
                                            view.stop_feed_preview(window, cx);
                                        }
                                    });
                            });
                        }
                        if rows.is_empty() {
                            return Vec::new();
                        }
                        view.update(cx, |view, cx| {
                            let home = view.home_feed().borrow();
                            let state = &home.lists[&feed];
                            rows.render_with_height(|position, height| {
                                let index = indices[position];
                                view.feed_card(
                                    feed,
                                    &state.cards[index],
                                    index,
                                    card,
                                    height - card.height_without_title(),
                                    palette,
                                    window,
                                    cx,
                                )
                            })
                        })
                        .unwrap_or_default()
                    },
                )
                .keyboard(
                    first,
                    &self.feed_page().scroll,
                    &mut state.keyboard.borrow_mut(),
                )
            };
            let marker = state
                .retained
                .as_ref()
                .filter(|_| self.settings.feed.show_marker && self.settings.feed.keep_on_refresh)
                .and_then(|range| {
                    let split = indices.partition_point(|&index| index < range.start);
                    (split > 0 && indices.get(split).is_some_and(|&index| index < range.end))
                        .then_some(split)
                });
            body = match marker {
                Some(at) => {
                    let retained = indices.split_off(at);
                    body.child(cards(0, indices))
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
                        .child(cards(at, retained))
                }
                None => body.child(cards(0, indices)),
            };
        }
        match &state.status {
            Status::Loading { visible: true, .. } if !any => {
                body = body.child(self.feed_skeleton(grid, palette, cx))
            }
            Status::Loading { visible: true, .. } => {
                body = body.child(ui::append_loading(cx));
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
            if !matches!(feed, Feed::Recommended(_)) || state.can_prefetch(visible_cards) {
                body = self.on_list_near_bottom(
                    body,
                    PaginationTrigger::HalfViewportBeforeBottom,
                    cx,
                    move |view, page, cx| {
                        view.append_home_feed(
                            page,
                            feed,
                            cursor,
                            AppendTrigger::Prefetch { visible_cards },
                            cx,
                        );
                    },
                );
            } else {
                body = body.child(div().flex().justify_center().child(
                    ui::button("more-recommendations", "继续加载", false).on_click(cx.listener(
                        move |view, _, _, cx| {
                            let page = view.feed_page().clone();
                            view.append_home_feed(&page, feed, cursor, AppendTrigger::Button, cx);
                        },
                    )),
                ));
            }
        }
        body
    }

    fn feed_skeleton(&self, grid: CardGrid, palette: Palette, cx: &Context<Self>) -> Div {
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
            .child(grid.container().gap_y(px(24. * scale)).children(
                (0..usize::from(grid.columns) * 2).map(|_| {
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(placeholder(card_width, card_width * 9. / 16.))
                        .child(placeholder(card_width * 0.9, 14. * scale))
                        .child(placeholder(card_width * 0.66, 14. * scale))
                        .child(placeholder(card_width * 0.42, 12. * scale))
                }),
            ))
            .when(cx.reduce_motion(), |status| {
                status.child(div().text_center().child("加载中"))
            })
    }

    fn feed_card(
        &self,
        feed: Feed,
        card: &Card,
        index: usize,
        layout: FeedCardLayout,
        title_height: Pixels,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let FeedCardLayout { width, scale, .. } = layout;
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
                .text_color(rgb(palette.ink))
                .tooltip(format!("打开 {} 的主页", card.owner))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12. * scale))
                        .font_weight(FontWeight::MEDIUM)
                        .line_height(px(18. * scale))
                        .child(card.owner.clone()),
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.open_space(SpaceLink::home(uid), window, cx);
                }))
                .into_any_element(),
            None => div()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(palette.ink))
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
                view.open_card(feed, &target, false, window, cx);
            }),
        );
        let open_cover = open.clone();
        let cover = div()
            .relative()
            .w_full()
            .h(layout.cover)
            .rounded(px(4.))
            .overflow_hidden()
            .child(ui::feed_cover(card.cover.as_deref()))
            .children(preview.map(|frame| div().absolute().inset_0().child(frame)))
            .child(ui::CoverOutline(ui::COVER_RADIUS))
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
        let selected = self.home_feed().borrow().lists[&feed]
            .keyboard
            .borrow()
            .active()
            == Some(&card.target);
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
                            .h(layout.cover)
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
                    .mt(layout.title_margin)
                    .w_full()
                    .h(title_height)
                    .overflow_hidden()
                    .text_size(layout.title_size)
                    .text_color(rgb(palette.ink))
                    .font_weight(FeedCardLayout::TITLE_WEIGHT)
                    .line_height(layout.title_line)
                    .line_clamp(2)
                    .text_overflow(TextOverflow::Truncate("...".into()))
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
                    .h(layout.metadata)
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
        let element = element.when(selected, |element| {
            element.child(super::super::selection_outline(palette))
        });
        let menu = self.card_menu_items(feed, card, video.is_none(), cx);
        VideoCardMenu::bind_with_menu(element, video, menu)
    }

    fn card_menu(&self, feed: Feed, card: &Card, cx: &Context<Self>) -> impl IntoElement {
        Button::new("feed-card-more")
            .ghost()
            .with_size(Size::Size(px(28. * self.settings.scale())))
            .icon(IconName::Ellipsis)
            .accessibility_label("更多卡片操作")
            .tooltip("更多")
            .dropdown_menu_with_anchor(Anchor::TopRight, self.card_menu_items(feed, card, true, cx))
    }

    fn card_menu_items(
        &self,
        feed: Feed,
        card: &Card,
        standalone: bool,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let view = cx.weak_entity();
        let card = card.clone();
        let ai = self.settings.video.ai_summary;
        let accounts = super::AccountRevision::read(cx);
        move |mut menu, window, cx| {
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
            if standalone {
                menu = menu.item(action(
                    "复制链接",
                    MenuAction::CopyLink(card_link(&card.target)),
                ));
            }
            if let CardTarget::Video(id) = &card.target {
                if let Some(bvid) = card.bvid() {
                    menu = menu.item(action("复制 BV 号", MenuAction::Copy(bvid.to_string())));
                }
                if standalone {
                    menu = menu.item(action("加入稍后再看", MenuAction::Later(id.clone())));
                }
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
                                            move |_, window, cx| {
                                                let _ = view.update(cx, |view, cx| {
                                                    if view.card_accounts_current(accounts, cx) {
                                                        view.submit_feedback(
                                                            source,
                                                            target.clone(),
                                                            Feedback::App(
                                                                feedback.clone(),
                                                                reason.clone(),
                                                            ),
                                                            window,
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
                        MenuAction::Feedback(source, card.target.clone(), Feedback::Dislike(aid)),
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
            menu
        }
    }
}

fn card_link(target: &CardTarget) -> LinkTarget {
    match target {
        CardTarget::Video(id) => LinkTarget::Video(VideoLink {
            id: id.clone(),
            part: None,
            start: None,
        }),
        CardTarget::Season(url) | CardTarget::Dynamic(url) => LinkTarget::Page(url.clone()),
    }
}

#[derive(Clone, Copy)]
struct FeedCardLayout {
    width: f32,
    scale: f32,
    cover: Pixels,
    title_margin: Pixels,
    title_size: Pixels,
    title_line: Pixels,
    metadata: Pixels,
}

impl FeedCardLayout {
    const TITLE_WEIGHT: FontWeight = FontWeight::SEMIBOLD;

    fn new(width: f32, scale: f32, window: &Window) -> Self {
        Self {
            width,
            scale,
            cover: window.pixel_snap(px(width * 9. / 16.)),
            title_margin: window.pixel_snap(px(6. * scale)),
            title_size: px(15. * scale),
            title_line: window.pixel_snap(px(22. * scale)),
            metadata: window.pixel_snap(px(28. * scale)),
        }
    }

    fn height_without_title(self) -> Pixels {
        self.cover + self.title_margin + self.metadata
    }

    fn title_wraps(self, title: &str, style: &TextStyle, window: &Window) -> bool {
        window
            .text_system()
            .shape_text(
                title.into(),
                self.title_size,
                &[style.to_run(title.len())],
                Some(px(self.width)),
                Some(2),
            )
            .is_ok_and(|lines| {
                lines.len() > 1
                    || lines
                        .first()
                        .is_some_and(|line| line.size(self.title_line).height > self.title_line)
            })
    }
}

#[derive(Clone)]
enum MenuAction {
    Copy(String),
    CopyLink(LinkTarget),
    Later(app_core::links::VideoId),
    Summary(Feed, Box<Card>),
    Feedback(Source, CardTarget, Feedback),
    Creator(std::num::NonZeroU64),
    Hide(std::num::NonZeroU64, String),
    Block(std::num::NonZeroU64, String),
}

impl MenuAction {
    fn run(self, view: &mut MainView, window: &mut Window, cx: &mut Context<MainView>) {
        match self {
            Self::Copy(bvid) => {
                cx.write_to_clipboard(ClipboardItem::new_string(bvid));
                window.push_notification("已复制 BV 号", cx);
            }
            Self::CopyLink(link) => {
                let url = match link {
                    LinkTarget::Video(link) => link.to_url(),
                    LinkTarget::Page(url) => url,
                    _ => return,
                };
                cx.write_to_clipboard(ClipboardItem::new_string(url.to_string()));
                window.push_notification("已复制链接", cx);
            }
            Self::Later(id) => view.add_watch_later(id, window, cx),
            Self::Summary(feed, card) => view.open_ai_summary(feed, *card, window, cx),
            Self::Feedback(source, target, feedback) => {
                view.submit_feedback(source, target, feedback, window, cx)
            }
            Self::Creator(uid) => view.open_space(SpaceLink::home(uid), window, cx),
            Self::Hide(uid, name) => view.hide_creator(uid, &name, window, cx),
            Self::Block(uid, name) => view.confirm_creator_block(uid, &name, window, cx),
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
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4. * scale))
        .child(Icon::new(icon).size(px(12. * scale)))
        .child(ui::abbreviated_count(count))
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
