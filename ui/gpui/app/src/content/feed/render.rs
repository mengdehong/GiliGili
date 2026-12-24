use std::{
    rc::{Rc, Weak},
    time::Duration,
};

use app_core::{
    feed::{Card, CardTarget, RankCategory, Source},
    links::{LinkTarget, SpaceLink, VideoId, VideoLink},
};
use chrono::{DateTime, Local};
use gpui_kit::{
    AnyElement, Context, Div, Pixels, Window,
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
        menu::{PopupMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};

use crate::{
    MainView, PageState,
    content::{CardGrid, PaginationTrigger, TitleLayout, plain_browse_grid},
    gallery::{CardMenu, CardOverlay, LaterAction, VideoCardMenu, VideoCreator, VideoTile},
    navigation::HomeTab,
    shortcuts::GridCommand,
    ui::{
        self, Palette,
        reveal::CoverStyle,
        browse::{BrowseSections, StripPlacement, sub_tab, sub_tab_bar},
    },
};

use super::{AppendTrigger, CardFocus, Feed, FeedItem, LoadKind, Status, actions::Feedback};

#[cfg(feature = "nsh")]
impl FeedItem {
    fn grid_card(&self, _cx: &gpui_kit::App) -> Option<&ui::nsh::GridCard> {
        #[cfg(feature = "playback-test")]
        if crate::playback_test::home_reference(_cx) {
            return None;
        }
        self.tile.as_ref()
    }
}

struct FeedCard<'a> {
    item: &'a FeedItem,
    now: DateTime<Local>,
    background: Div,
    keyboard: &'a std::cell::RefCell<super::super::GridSelection<CardTarget>>,
    feed: Feed,
    visit: Weak<PageState>,
    focus: CardFocus,
    selected: bool,
    cover: ui::reveal::CoverTile,
    title_height: Pixels,
}

impl MainView {
    pub(crate) fn home_grid_available(&self, tab: HomeTab, command: GridCommand) -> bool {
        let Some(page) = self.feed_page() else {
            return false;
        };
        match command {
            GridCommand::PreviousCategory | GridCommand::NextCategory => tab == HomeTab::Ranking,
            GridCommand::Top => true,
            _ => {
                let home = page.feed().borrow();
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
        let Some(page) = self.feed_page() else {
            return false;
        };
        match command {
            GridCommand::PreviousCategory | GridCommand::NextCategory => {
                if tab != HomeTab::Ranking {
                    return false;
                }
                let category = page
                    .feed()
                    .borrow()
                    .adjacent_rank_category(command == GridCommand::NextCategory);
                if let Some(category) = category {
                    self.select_ranking(category, cx);
                }
                return true;
            }
            GridCommand::Top => {
                let home = page.feed().borrow();
                if let Some(state) = home.current(tab).and_then(|feed| home.lists.get(&feed)) {
                    state.keyboard.borrow_mut().clear();
                }
                page.reset_scroll();
                cx.notify();
                return true;
            }
            _ => {}
        }
        let (feed, target) = {
            let home = page.feed().borrow();
            let Some((feed, state)) = home
                .current(tab)
                .and_then(|feed| home.lists.get(&feed).map(|state| (feed, state)))
            else {
                return false;
            };
            let mut keyboard = state.keyboard.borrow_mut();
            if command == GridCommand::QuickLook {
                let focused = home.focus.borrow();
                let target = if self.grid_owns_focus(window, cx) {
                    keyboard.pointed_or_active()
                } else {
                    let card = focused
                        .iter()
                        .find(|(_, focus)| focus.play.is_focused(window))
                        .map(|(target, _)| target);
                    keyboard.pointed_or_focused(card)
                };
                let Some(CardTarget::Video(id)) = &target else {
                    return false;
                };
                let Some(card) = state.cards.iter().find(|card| {
                    Some(&card.target) == target.as_ref()
                        && self.home_feeds.allows(&self.settings.feed, feed, card)
                }) else {
                    return false;
                };
                let (menu, _) = self.feed_video_menu(feed, card, id, cx);
                return menu.quick_look(window, cx);
            }
            if let Some((target, _)) = home
                .focus
                .borrow()
                .iter()
                .find(|(_, focus)| focus.play.is_focused(window) || focus.later.is_focused(window))
            {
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
                *page.resume_focus.borrow_mut() = Some(self.grid_focus.clone());
                self.open_card(feed, &target, true, window, cx);
            }
            GridCommand::OpenInNewWindow => {
                if let CardTarget::Video(id) = &target {
                    self.open_feed_video(
                        feed,
                        id,
                        false,
                        Some(ui_core::actions::WindowMode::Browser),
                        window,
                        cx,
                    );
                } else {
                    self.open_link_in_new_window(card_link(&target), window, cx);
                }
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
        width: f32,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let Some(page) = self.feed_page() else {
            return div();
        };
        let body = match tab {
            HomeTab::Ranking => {
                BrowseSections::tabbed(self.ranking_categories(page, palette, cx), palette).render()
            }
            HomeTab::Weekly => {
                BrowseSections::tabbed(self.weekly_toolbar(page, width, palette, cx), palette).render()
            }
            HomeTab::Recommend | HomeTab::Popular | HomeTab::Classics => {
                plain_browse_grid(self.settings.scale())
            }
        };
        body.children(
            page.feed()
                .borrow()
                .current(tab)
                .map(|feed| self.feed_items(page, feed, grid, palette, window, cx)),
        )
    }

    fn ranking_categories(
        &self,
        page: &Rc<PageState>,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let region = page.feed().borrow().region;
        let tabs = RankCategory::ALL.map(|category| {
            let label = category.label();
            sub_tab(label, label, None, region == category, palette)
                .on_click(cx.listener(move |view, _, _, cx| view.select_ranking(category, cx)))
        });
        sub_tab_bar("ranking-categories", tabs, palette, StripPlacement::InPage)
    }

    fn feed_items(
        &self,
        page: &Rc<PageState>,
        feed: Feed,
        grid: CardGrid,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let mut body = div().flex().flex_col().gap_3();
        let home = page.feed().borrow();
        let Some(state) = home.lists.get(&feed) else {
            return body;
        };
        let mut indices: Vec<_> = state
            .cards
            .iter()
            .enumerate()
            .filter_map(|(index, card)| {
                self.home_feeds.allows(&self.settings.feed, feed, card).then_some(index)
            })
            .collect();
        state
            .keyboard
            .borrow_mut()
            .layout(indices.iter().map(|&index| state.cards[index].target.clone()));
        let visible_cards = indices.len();
        let any = visible_cards > 0;
        if any {
            let scale = self.settings.scale();
            let card = VideoTile::feed(grid.width, scale, window);
            #[cfg(feature = "nsh")]
            let card = state.cards[indices[0]]
                .grid_card(cx)
                .map_or(card, |tile| card.with_grid_style(tile, scale, window));
            let columns = usize::from(grid.columns);
            let mut cache = state.titles.borrow_mut();
            let layout = TitleLayout::prepare(
                &mut cache,
                state.cards.len(),
                card.width,
                card.title_size,
                self.card_title_style(card.title_weight, window, cx),
            );
            let now = Local::now();
            let mut cards = |first, indices: Vec<usize>| {
                let heights = indices.chunks(columns).map(|row| {
                    let wraps = row
                        .iter()
                        .any(|&index| layout.wraps(index, &state.cards[index].title, window));
                    let lines = if wraps { card.title_lines as f32 } else { 1. };
                    card.height_without_title() + card.title_line * lines
                });
                let preview = self.home_feeds.preview.as_ref().and_then(|preview| {
                    let position = indices.iter().position(|&index| {
                        matches!(&state.cards[index].target, CardTarget::Video(id) if *id == preview.id)
                    })?;
                    Some((position / columns, preview.frame.entity_id()))
                });
                let view = cx.weak_entity();
                let visit = Rc::downgrade(page);
                grid.visible_rows_with_row_gap(
                    indices.len(),
                    heights.collect::<Vec<_>>().into_iter(),
                    window.pixel_snap(px(card.row_gap())),
                    move |rows, window, cx| {
                        if let Some((row, frame)) = preview
                            && !rows.cover_visible(row, card.cover_height)
                        {
                            let view = view.clone();
                            window.defer(cx, move |window, cx| {
                                let _ = view.update(cx, |view, cx| {
                                    if view
                                        .home_feeds
                                        .preview
                                        .as_ref()
                                        .is_some_and(|preview| preview.frame.entity_id() == frame)
                                    {
                                        view.stop_feed_preview(window, cx);
                                    }
                                });
                            });
                        }
                        if rows.is_empty() {
                            return Vec::new();
                        }
                        view.update(cx, |view, cx| {
                            let Some(page) = view.active_page(&visit) else {
                                return Vec::new();
                            };
                            let home = page.feed().borrow();
                            let Some(state) = home.lists.get(&feed) else {
                                return Vec::new();
                            };
                            let active_target = state.keyboard.borrow().active().cloned();
                            let style =
                                CoverStyle::Feed(gpui_kit::size(px(card.width), card.cover_height));
                            let cover = |position: usize| state.cards[indices[position]].cover.as_ref();
                            rows.preload_covers(card.cover_height, style, cover, window, cx);
                            let covers = state.cover_reveal.borrow_mut().prepare(
                                rows.cover_viewport(card.cover_height, &page.scroll),
                                style,
                                |position| (indices[position], cover(position)),
                                window,
                                cx,
                            );
                            let background = ui::wallpaper::card_backgrounds(palette);
                            rows.render_with_height(|position, height| {
                                let index = indices[position];
                                let item = &state.cards[index];
                                let cover = covers.render(position, item.cover.as_ref(), cx);
                                let focus = home
                                    .focus
                                    .borrow_mut()
                                    .entry(item.target.clone())
                                    .or_insert_with(|| CardFocus {
                                        play: cx.focus_handle().tab_stop(true),
                                        later: cx.focus_handle().tab_stop(true),
                                    })
                                    .clone();
                                view.feed_card(
                                    FeedCard {
                                        item,
                                        now,
                                        background: background(),
                                        keyboard: &state.keyboard,
                                        feed,
                                        visit: visit.clone(),
                                        focus,
                                        selected: active_target.as_ref() == Some(&item.target),
                                        cover,
                                        title_height: height - card.height_without_title(),
                                    },
                                    card,
                                    palette,
                                    cx,
                                )
                            })
                        })
                        .unwrap_or_default()
                    },
                )
                .keyboard(first, &page.scroll, &mut state.keyboard.borrow_mut())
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
                                .border_color(palette.panel_border())
                                .text_color(rgb(palette.muted))
                                .child("上次看到这里"),
                        )
                        .child(cards(at, retained))
                }
                None => body.child(cards(0, indices)),
            };
        }
        let retry = |kind| {
            let visit = Rc::downgrade(page);
            cx.listener(move |view, _, _, cx| {
                if let Some(page) = view.active_page(&visit) {
                    Self::load_home_feed(&page, feed, kind, cx);
                }
            })
        };
        match &state.status {
            Status::Loading { .. } if !any => {
                body = body.child(self.feed_skeleton(grid, palette, window, cx))
            }
            Status::Loading { visible: true, .. } => {
                body = body.child(ui::append_loading(cx));
            }
            Status::Loading { visible: false, .. } => {}
            Status::Failed(kind @ LoadKind::More(_), error) if any => {
                let kind = *kind;
                body = body.child(
                    ui::browse::pagination_footer(palette)
                        .child(format!("加载失败 · {error}"))
                        .child(ui::button("retry-feed", "点击重试", false).on_click(retry(kind))),
                );
            }
            Status::Failed(kind, error) => {
                let kind = *kind;
                body = body.child(
                    ui::status(palette, ui::Notice::Error, "列表加载失败", Some(&error.to_string()))
                        .child(
                            Button::new("retry-feed")
                                .primary()
                                .mt_2()
                                .label("重试")
                                .on_click(retry(kind)),
                        ),
                );
            }
            Status::Ready if !any => body = body.child(ui::notice(palette, "暂无符合条件的内容", None)),
            Status::Ready if matches!(feed, Feed::Recommended(_)) && state.next.is_none() => {
                body = body.child(ui::browse::pagination_footer(palette).child("— 已显示全部结果 —"));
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
                let visit = Rc::downgrade(page);
                body = body.child(
                    ui::browse::pagination_footer(palette)
                        .child("这批没有可显示的新推荐")
                        .child(ui::button("more-recommendations", "点击重试", false).on_click(
                            cx.listener(move |view, _, _, cx| {
                                if let Some(page) = view.active_page(&visit) {
                                    view.append_home_feed(
                                        &page,
                                        feed,
                                        cursor,
                                        AppendTrigger::Button,
                                        cx,
                                    );
                                }
                            }),
                        )),
                );
            }
        }
        body
    }

    fn feed_skeleton(
        &self,
        grid: CardGrid,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let card_width = grid.width;
        let card = VideoTile::feed(grid.width, self.settings.scale(), window);
        let scale = card.scale;
        let placeholder = |width: f32, height: f32| {
            div()
                .w(px(width))
                .h(px(height))
                .rounded(px(4.))
                .bg(palette.subtle_fill())
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(grid.container().gap_y(px(card.row_gap())).children(
                (0..usize::from(grid.columns) * 2).map(|_| {
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            placeholder(card_width, f32::from(card.cover_height))
                                .relative()
                                .rounded(ui::COVER_RADIUS)
                                .child(ui::CoverOutline(ui::COVER_RADIUS)),
                        )
                        .child(placeholder(card_width * 0.9, 14. * scale))
                        .child(placeholder(card_width * 0.66, 14. * scale))
                        .child(placeholder(card_width * 0.42, 12. * scale))
                }),
            ))
            .when(cx.reduce_motion(), |status| status.child(div().text_center().child("加载中")))
    }

    fn feed_card(
        &self,
        input: FeedCard<'_>,
        layout: VideoTile,
        palette: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let FeedCard {
            item,
            now,
            background,
            keyboard,
            feed,
            visit,
            focus,
            selected,
            cover,
            title_height,
        } = input;
        let (width, scale) = (layout.width, layout.scale);
        let card = &item.card;
        let (title, owner) = (&card.title, &card.owner);
        #[cfg(feature = "nsh")]
        let tile = item.grid_card(cx);
        #[cfg(feature = "nsh")]
        let (title, owner) = tile.map_or((title, owner), |tile| (&tile.title.text, &tile.owner.text));
        let target = card.target.clone();
        let (video, preview, later) = match &card.target {
            CardTarget::Video(id) => {
                let (menu, later) = self.feed_video_menu(feed, card, id, cx);
                let preview = self.home_feeds.preview.as_ref().filter(|preview| preview.id == *id);
                let later = later.overlay(scale).with_focus(&focus.play, &focus.later);
                (Some(menu), preview.map(|preview| preview.frame.clone()), Some(later))
            }
            _ => (None, None, None),
        };
        let published = card.published.and_then(|unix| DateTime::from_timestamp(unix, 0));
        let creator = match card.owner_id {
            Some(uid) => Button::new("card-creator")
                .ghost()
                .compact()
                .p_0()
                .min_w_0()
                .w_full()
                .h(px(22. * scale))
                .max_w_full()
                .justify_start()
                .text_color(rgb(palette.panel_ink()))
                .tooltip(format!("打开 {owner} 的主页"))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .text_size(layout.owner_size)
                        .font_weight(layout.owner_weight)
                        .line_height(px(18. * scale))
                        .child(owner.clone()),
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.open_space(SpaceLink::home(uid), window, cx);
                }))
                .into_any_element(),
            None => owner.clone().into_any_element(),
        };
        let shared = Rc::new(card.clone());
        let hover_card = shared.clone();
        let menu = CardMenu::new(video, self.card_menu_items(feed, shared, cx))
            .with_target(Some(&card_link(&target)));
        let opener = menu.window_opener();
        let hover_end = hover_card.clone();
        let play_focus = focus.play.clone();
        let cover_badge = match &card.target {
            CardTarget::Season(_) => card.badge.as_deref().or(Some("番剧")),
            CardTarget::Dynamic(_) => Some("动态"),
            CardTarget::Video(_) => card.badge.as_deref().or(card.followed.then_some("已关注")),
        };
        let open = cx.listener(move |view, event: &gpui_kit::ClickEvent, window, cx| {
            if let Some(page) = view.active_page(&visit) {
                if opener
                    .as_ref()
                    .is_some_and(|opener| opener.handle_click(event, window, cx))
                {
                    return;
                }
                *page.resume_focus.borrow_mut() = Some(play_focus.clone());
                view.open_card(feed, &target, false, window, cx);
            }
        });
        let visual = cover.visual;
        let cover = layout
            .cover_content(
                cover,
                preview.map(IntoElement::into_any_element),
                card.duration.map(Duration::from_secs),
            )
            .children(cover_badge.map(|label| {
                div()
                    .absolute()
                    .opacity(visual.opacity)
                    .top(px(6. * scale))
                    .left(px(6. * scale))
                    .child(
                        ui::badge(palette, label.to_owned(), None, false)
                            .text_size(px(11. * scale))
                            .line_height(px(16. * scale))
                            .min_h(px(18. * scale))
                            .px(px(4. * scale)),
                    )
            }));
        let id = match &card.target {
            CardTarget::Video(VideoId::Av(id)) => gpui_kit::ElementId::from(("feed-card-av", id.get())),
            CardTarget::Video(VideoId::Bv(id)) => format!("feed-card-{id}").into(),
            CardTarget::Season(url) => format!("feed-card-season-{url}").into(),
            CardTarget::Dynamic(url) => format!("feed-card-dynamic-{url}").into(),
        };
        let metadata = if matches!(card.target, CardTarget::Video(_)) {
            layout.video_metadata_at(
                palette,
                creator,
                card.views,
                published.map(|date| (date, now)),
                Some(&menu),
            )
        } else {
            let date = published.filter(|_| {
                matches!(feed, Feed::Recommended(Source::Web | Source::Desktop)) && width >= 350. * scale
            });
            layout
                .metadata(palette, creator)
                .children(card.followed.then(|| ui::badge(palette, "已关注", None, false)))
                .children(date.map(|date| {
                    div()
                        .flex_none()
                        .child(date.with_timezone(&Local).format("%Y-%m-%d").to_string())
                }))
                .children(card.views.map(|count| layout.metric(IconName::Eye, count)))
                .children(card.danmaku.map(|count| layout.metric(IconName::Captions, count)))
                .child(menu.trigger(layout.more_button("feed-card-more")))
        };
        let cover_container = div();
        #[cfg(feature = "playback-test")]
        let cover_container = crate::playback_test::track_cover(cover_container, &card.target);
        let cover = cover_container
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
            .child(cover);
        let element = div();
        #[cfg(feature = "playback-test")]
        let element = crate::playback_test::track_card(
            element,
            card,
            palette.has_wallpaper(),
            selected,
            #[cfg(feature = "nsh")]
            tile.is_some(),
            #[cfg(not(feature = "nsh"))]
            false,
            cx,
        );
        let element = element
            .id(id)
            .group(CardOverlay::GROUP)
            .relative()
            .child(background)
            .w_full()
            .min_w_0()
            .child(
                layout
                    .play_button(cover, title.clone(), title_height, palette, visual.text)
                    .track_focus(&focus.play)
                    .on_click(open),
            )
            .children(later)
            .child(metadata.opacity(visual.text));
        let element =
            element.when(selected, |element| element.child(super::super::selection_outline(palette)));
        let element = keyboard.borrow().track_hover(element, card.target.clone());
        menu.bind(element)
    }

    fn feed_video_menu(
        &self,
        feed: Feed,
        card: &Card,
        id: &VideoId,
        cx: &Context<Self>,
    ) -> (VideoCardMenu, LaterAction) {
        let play = id.clone();
        let new_window = id.clone();
        VideoCardMenu::new(
            VideoLink { id: play.clone(), part: None, start: None },
            &card.title,
            card.cover.as_deref(),
            VideoCreator::known(card.owner_id, &card.owner),
        )
        .metrics(card.duration.map(Duration::from_secs), card.views, card.danmaku)
        .on_window(cx.listener(move |view, mode, window, cx| {
            view.open_feed_video(feed, &new_window, false, Some(*mode), window, cx);
        }))
        .on_play(cx.listener(move |view, _, window, cx| {
            view.open_feed_video(feed, &play, true, None, window, cx);
        }))
        .with_watch_later(card.aid, cx)
    }

    fn card_menu_items(
        &self,
        feed: Feed,
        card: Rc<Card>,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let view = cx.weak_entity();
        let accounts = super::AccountRevision::read(cx);
        move |mut menu, window, cx| {
            let pending = view
                .upgrade()
                .is_none_or(|view| view.read(cx).home_feeds.actions.pending());
            let action = |label, command: MenuAction| {
                let disabled =
                    pending && matches!(command, MenuAction::Feedback(..) | MenuAction::Block(..));
                let view = view.clone();
                PopupMenuItem::new(label)
                    .disabled(disabled)
                    .on_click(move |_, window, cx| {
                        let command = command.clone();
                        let _ = view.update(cx, |view, cx| {
                            if view.card_accounts_current(accounts, window, cx) {
                                command.run(view, window, cx);
                            }
                        });
                    })
            };
            if let Some(reason) = &card.reason {
                menu = menu.label(reason.clone()).separator();
            }
            if let CardTarget::Season(url) | CardTarget::Dynamic(url) = &card.target {
                menu = menu.item(ui::feedback::copy_text_item("复制链接", url.to_string()));
            }
            if let Feed::Recommended(source) = feed {
                if source == Source::App {
                    if pending && card.app_feedback.is_some() {
                        menu = menu.item(PopupMenuItem::new("不感兴趣").disabled(true));
                    } else if let Some(feedback) = &card.app_feedback {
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
                                    menu = menu.item(PopupMenuItem::new(reason.label.clone()).on_click(
                                        move |_, window, cx| {
                                            let _ = view.update(cx, |view, cx| {
                                                if view.card_accounts_current(accounts, window, cx) {
                                                    view.submit_feedback(
                                                        source,
                                                        target.clone(),
                                                        Feedback::App(feedback.clone(), reason.clone()),
                                                        window,
                                                        cx,
                                                    );
                                                }
                                            });
                                        },
                                    ));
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
            if !card.categories.is_empty() {
                let view = view.clone();
                let card = card.clone();
                menu = menu.submenu("按分区关键词屏蔽", window, cx, move |mut menu, _, cx| {
                    let filters = &cx.global::<ui_core::services::CurrentSettings>().0.feed.filters;
                    if matches!(feed, Feed::Recommended(_)) && card.followed && filters.exempt_followed {
                        menu = menu.label("已关注 UP 主仍会显示");
                    }
                    for name in &card.categories {
                        let blocked = crate::preferences::contains_keyword(&filters.categories, name);
                        let view = view.clone();
                        let name = name.clone();
                        menu = menu.item(
                            PopupMenuItem::new(name.clone())
                                .checked(blocked)
                                .disabled(blocked)
                                .on_click(move |_, window, cx| {
                                    let _ = view.update(cx, |view, cx| {
                                        view.edit_settings(window, cx, |settings| {
                                            crate::preferences::append_keywords(
                                                &mut settings.feed.filters.categories,
                                                &name,
                                            );
                                        });
                                        if let Some(error) = view.settings_panel.error(cx) {
                                            view.notify_feed_failure(error.to_owned(), cx);
                                        }
                                    });
                                }),
                        );
                    }
                    menu
                });
            }
            if let Some(uid) = card.owner_id {
                if !matches!(card.target, CardTarget::Video(_)) {
                    menu = menu
                        .separator()
                        .item(action("打开 UP 主主页", MenuAction::Creator(uid)))
                        .item(action("本地屏蔽 UP 主", MenuAction::Hide(uid, card.owner.clone())));
                }
                menu = menu.item(action("拉黑 UP 主", MenuAction::Block(uid, card.owner.clone())));
            }
            menu
        }
    }
}

fn card_link(target: &CardTarget) -> LinkTarget {
    match target {
        CardTarget::Video(id) => {
            LinkTarget::Video(VideoLink { id: id.clone(), part: None, start: None })
        }
        CardTarget::Season(url) | CardTarget::Dynamic(url) => LinkTarget::Page(url.clone()),
    }
}

#[derive(Clone)]
enum MenuAction {
    Feedback(Source, CardTarget, Feedback),
    Creator(std::num::NonZeroU64),
    Hide(std::num::NonZeroU64, String),
    Block(std::num::NonZeroU64, String),
}

impl MenuAction {
    fn run(self, view: &mut MainView, window: &mut Window, cx: &mut Context<MainView>) {
        match self {
            Self::Feedback(source, target, feedback) => {
                view.submit_feedback(source, target, feedback, window, cx)
            }
            Self::Creator(uid) => view.open_space(SpaceLink::home(uid), window, cx),
            Self::Hide(uid, name) => view.hide_creator(uid, &name, window, cx),
            Self::Block(uid, name) => view.confirm_creator_block(uid, &name, window, cx),
        }
    }
}
