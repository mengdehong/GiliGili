use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use app_core::{
    feed::{Card, CardTarget, RankCategory, Source},
    links::{LinkTarget, SpaceLink, VideoId, VideoLink},
};
use chrono::{DateTime, Local};
use gpui_kit::{
    Anchor, AnyElement, App, Context, Div, FontWeight, Pixels, RenderOnce, Window,
    assets::IconName,
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};

use crate::{
    InterfaceFonts, MainView,
    browse_nav::BrowseSubpage,
    content::{CardGrid, PaginationTrigger, plain_browse_grid},
    gallery::{VideoCardMenu, VideoCreator, VideoTile},
    navigation::{HomeTab, Subpage},
    shortcuts::GridCommand,
    ui::{
        self, Palette,
        browse::{
            BrowseSections, FilterSelection, SubTabAlignment, filter_select, sub_tab, sub_tab_bar,
            sub_tab_row,
        },
    },
};

use super::{AppendTrigger, CardFocus, Feed, Popular, Start, Status, actions::Feedback};

impl MainView {
    pub(crate) fn home_grid_available(&self, tab: HomeTab, command: GridCommand) -> bool {
        match command {
            GridCommand::PreviousCategory | GridCommand::NextCategory => tab == HomeTab::Popular,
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
                if tab != HomeTab::Popular {
                    return false;
                }
                let active = self.home_feed().borrow().popular;
                let categories = Popular::ENTRIES.map(|(category, _, _)| category);
                if let Some(category) = super::super::adjacent_category(
                    &categories,
                    active,
                    command == GridCommand::NextCategory,
                ) {
                    self.open_subpage(
                        Subpage::Browse(BrowseSubpage::Popular(category)),
                        window,
                        cx,
                    );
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
        let body = if tab == HomeTab::Popular {
            BrowseSections::tabbed(self.popular_entries(grid, palette, cx), palette).render()
        } else {
            plain_browse_grid(self.settings.scale())
        };
        body.children(
            self.home_feed()
                .borrow()
                .current(tab)
                .map(|feed| self.feed_items(feed, grid, palette, window, cx)),
        )
    }

    fn weekly_playback(&self, cx: &Context<Self>) -> impl IntoElement {
        let state = self.home_feed().borrow();
        let enabled = state
            .current(HomeTab::Popular)
            .and_then(|feed| state.lists.get(&feed).map(|list| (feed, list)))
            .is_some_and(|(feed, list)| {
                list.cards.iter().any(|card| {
                    matches!(card.target, CardTarget::Video(_))
                        && self.home_feeds.allows(&self.settings.feed, feed, card)
                })
            });
        ui::page::list_playback_button(
            "weekly-playback",
            enabled,
            "播放本期视频",
            cx,
            |view, action, window, cx| {
                let Some(page) = view.current_page() else {
                    return;
                };
                let crate::PageContent::HomeFeed(home) = &page.content else {
                    return;
                };
                let feed = home.borrow().current(HomeTab::Popular);
                if let Some(feed @ Feed::Weekly(_)) = feed {
                    view.open_feed_video(feed, Start::List(action), window, cx);
                }
            },
        )
    }

    fn ranking_categories(&self, palette: Palette, cx: &Context<Self>) -> impl IntoElement {
        let region = self.home_feed().borrow().region;
        let view = cx.weak_entity();
        filter_select(
            "ranking-categories",
            FilterSelection::Value {
                name: region.label(),
                selected: None,
            },
            palette,
            cx,
        )
        .accessibility_label(format!("排行榜分区 · {}", region.label()))
        .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
            menu = menu.scrollable(true).max_h(px(288.));
            for category in RankCategory::ALL {
                let view = view.clone();
                menu = menu.item(
                    PopupMenuItem::new(category.label())
                        .checked(region == category)
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |view, cx| view.select_ranking(category, cx));
                        }),
                );
            }
            menu
        })
    }

    fn popular_entries(&self, grid: CardGrid, palette: Palette, cx: &Context<Self>) -> Div {
        const FULL_TOOLBAR_WIDTH: f32 = 548.;
        const FULL_TABS_WIDTH: f32 = 328.;
        const COMPACT_TABS_WIDTH: f32 = 276.;
        const RANKING_CONTROL_WIDTH: f32 = 56.;
        const WEEKLY_CONTROL_WIDTH: f32 = 212.;
        const PLAYBACK_CONTROL_WIDTH: f32 = 120.;
        const COMPACT_WEEKLY_CONTROL_WIDTH: f32 = 120.;
        const CONTROL_GAP: f32 = 8.;

        let scale = self.settings.scale();
        let width = grid.width * f32::from(grid.columns) + grid.gap * f32::from(grid.columns - 1);
        let active = self.home_feed().borrow().popular;
        let weekly = active == Popular::Weekly;
        let extra = if weekly { PLAYBACK_CONTROL_WIDTH + CONTROL_GAP } else { 0. };
        let compact = width < (FULL_TOOLBAR_WIDTH + extra) * scale;
        let controls = if active == Popular::Ranking {
            Some((
                RANKING_CONTROL_WIDTH,
                self.ranking_categories(palette, cx).into_any_element(),
            ))
        } else if active == Popular::Weekly {
            let control_width = if compact {
                COMPACT_WEEKLY_CONTROL_WIDTH
            } else {
                WEEKLY_CONTROL_WIDTH
            };
            Some((
                control_width + extra,
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap(px(CONTROL_GAP * scale))
                    .child(self.weekly_controls(compact, palette, cx))
                    .child(self.weekly_playback(cx))
                    .into_any_element(),
            ))
        } else {
            None
        };
        let tabs_width = if compact {
            COMPACT_TABS_WIDTH
        } else {
            FULL_TABS_WIDTH
        };
        let (controls, lower_controls) = if weekly && compact {
            (None, controls.map(|(_, control)| control))
        } else {
            (controls, None)
        };
        let leading = controls.as_ref().map_or(0., |(control_width, _)| {
            let available = width / scale - tabs_width - control_width - 2. * CONTROL_GAP;
            available.clamp(0., *control_width) * scale
        });
        let categories = Popular::ENTRIES.map(|(page, label, icon)| {
            sub_tab(
                label,
                label,
                (!compact).then_some(icon),
                active == page,
                palette,
            )
            .on_click(cx.listener(move |view, _, window, cx| {
                view.open_subpage(Subpage::Browse(BrowseSubpage::Popular(page)), window, cx);
            }))
        });
        let tabs = sub_tab_row()
            .gap(px(CONTROL_GAP * scale))
            .children((leading > 0.).then(|| div().flex_none().w(px(leading))))
            .child(
                sub_tab_bar(
                    "popular-entries",
                    categories,
                    palette,
                    SubTabAlignment::Center,
                )
                .flex_1(),
            )
            .children(controls.map(|(_, control)| div().flex_none().child(control)));
        div()
            .flex()
            .flex_col()
            .gap(px(CONTROL_GAP * scale))
            .child(tabs)
            .children(lower_controls)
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
                                    ui::page::duration_label(Duration::from_secs(point.seconds)),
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
            let card = VideoTile::new(grid.width, scale, window);
            let columns = usize::from(grid.columns);
            let mut title_style = window.text_style();
            title_style.font_family = cx
                .global::<InterfaceFonts>()
                .resolve(&self.settings)
                .to_owned()
                .into();
            title_style.font_weight = VideoTile::TITLE_WEIGHT;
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
                            && !rows.cover_visible(row, card.cover_height)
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
                            let mut covers = state.cover_reveal.borrow_mut();
                            let mut reveal = covers.frame(Instant::now(), !cx.reduce_motion());
                            let elements = rows.render_rows(|positions, height, row| {
                                let row_index = positions.start / columns;
                                let indices = &indices[positions];
                                let ordered = rows.cover_visible(row_index, card.cover_height)
                                    && indices.iter().any(|&index| reveal.tracks(index));
                                let images = ordered.then(|| {
                                    let cover_size =
                                        gpui_kit::size(px(card.width), card.cover_height);
                                    indices
                                        .iter()
                                        .map(|&index| {
                                            state.cards[index].cover.as_deref().map(|url| {
                                                ui::load_feed_cover(url, cover_size, window, cx)
                                            })
                                        })
                                        .collect::<Vec<_>>()
                                });
                                if let Some(images) = &images {
                                    reveal.row(
                                        indices,
                                        images
                                            .iter()
                                            .map(|image| image.as_ref().map(Option::is_some)),
                                    );
                                }
                                row.children(indices.iter().enumerate().map(|(column, &index)| {
                                    let item = &state.cards[index];
                                    let cover = if let Some(images) = &images {
                                        let image = images[column].as_ref().and_then(Clone::clone);
                                        let opacity =
                                            image.as_ref().map_or(0., |_| reveal.opacity(index));
                                        ui::present_feed_cover(image, opacity, cx)
                                    } else {
                                        ui::feed_cover(item.cover.as_deref())
                                    };
                                    view.feed_card(
                                        feed,
                                        item,
                                        card,
                                        cover,
                                        height - card.height_without_title(),
                                        palette,
                                        window,
                                        cx,
                                    )
                                }))
                            });
                            if first == 0 {
                                reveal.finish(window, cx);
                            }
                            elements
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
                .filter(|_| self.settings.feed.keep_on_refresh)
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
            Status::Failed(kind, error) if matches!(feed, Feed::Recommended(_)) && any => {
                let kind = *kind;
                body =
                    body.child(
                        ui::browse::pagination_footer(palette)
                            .child(format!("加载失败 · {error}"))
                            .child(ui::button("retry-feed", "点击重试", false).on_click(
                                cx.listener(move |view, _, _, cx| {
                                    Self::load_home_feed(view.feed_page(), feed, kind, cx)
                                }),
                            )),
                    );
            }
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
            Status::Ready if matches!(feed, Feed::Recommended(_)) && state.next.is_none() => {
                body =
                    body.child(ui::browse::pagination_footer(palette).child("— 已显示全部结果 —"));
            }
            Status::Ready => {}
        }
        if let Some(cursor) = state.ready_cursor() {
            if !matches!(feed, Feed::Recommended(_)) || state.can_prefetch(visible_cards) {
                body = self.on_list_near_bottom(
                    body,
                    if matches!(feed, Feed::Recommended(_)) {
                        PaginationTrigger::OneViewportBeforeBottom
                    } else {
                        PaginationTrigger::HalfViewportBeforeBottom
                    },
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
                body = body.child(
                    ui::browse::pagination_footer(palette)
                        .child("这批没有可显示的新推荐")
                        .child(
                            ui::button("more-recommendations", "点击重试", false).on_click(
                                cx.listener(move |view, _, _, cx| {
                                    let page = view.feed_page().clone();
                                    view.append_home_feed(
                                        &page,
                                        feed,
                                        cursor,
                                        AppendTrigger::Button,
                                        cx,
                                    );
                                }),
                            ),
                        ),
                );
            }
        }
        body
    }

    fn feed_skeleton(&self, grid: CardGrid, palette: Palette, cx: &Context<Self>) -> Div {
        let card_width = grid.width;
        let scale = self.settings.scale();
        let placeholder = |width: f32, height: f32| {
            div()
                .w(px(width))
                .h(px(height))
                .rounded(px(4.))
                .bg(rgb(palette.hover))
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
        layout: VideoTile,
        cover: Div,
        title_height: Pixels,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (width, scale) = (layout.width, layout.scale);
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
        let cover = layout
            .cover_content(
                cover,
                preview.map(IntoElement::into_any_element),
                card.duration.map(Duration::from_secs),
            )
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
        let id = match &card.target {
            CardTarget::Video(VideoId::Av(id)) => {
                gpui_kit::ElementId::from(("feed-card-av", id.get()))
            }
            CardTarget::Video(VideoId::Bv(id)) => format!("feed-card-{id}").into(),
            CardTarget::Season(url) => format!("feed-card-season-{url}").into(),
            CardTarget::Dynamic(url) => format!("feed-card-dynamic-{url}").into(),
        };
        let element = div()
            .id(id)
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
                            .h(layout.cover_height)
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
                layout
                    .title(title, title_height, palette)
                    .id("card-title")
                    .cursor_pointer()
                    .hover(move |title| title.text_color(rgb(palette.accent)))
                    .on_click(move |event, window, cx| open(event, window, cx)),
            )
            .child(
                layout
                    .metadata(palette)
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
                    .children(card.views.map(|count| layout.metric(IconName::Eye, count)))
                    .children(
                        card.danmaku
                            .map(|count| layout.metric(IconName::Captions, count)),
                    )
                    .child(
                        layout
                            .more_button("feed-card-more")
                            .dropdown_menu_with_anchor(
                                Anchor::TopRight,
                                self.card_menu_items(feed, card, true, cx),
                            ),
                    ),
            );
        let element = element.when(selected, |element| {
            element.child(super::super::selection_outline(palette))
        });
        let menu = self.card_menu_items(feed, card, video.is_none(), cx);
        VideoCardMenu::bind_with_menu(element, video, menu)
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
                let link = match &card.target {
                    CardTarget::Video(id) => VideoLink {
                        id: id.clone(),
                        part: None,
                        start: None,
                    }
                    .to_url()
                    .to_string(),
                    CardTarget::Season(url) | CardTarget::Dynamic(url) => url.to_string(),
                };
                menu = menu.item(ui::feedback::copy_text_item("复制链接", link));
            }
            if let CardTarget::Video(id) = &card.target {
                if let Some(bvid) = card.bvid() {
                    menu = menu.item(ui::feedback::copy_text_item("复制 BV 号", bvid.to_string()));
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

#[derive(Clone)]
enum MenuAction {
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
