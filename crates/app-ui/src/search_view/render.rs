use std::rc::Rc;

use gpui_kit::{
    Anchor, AnyElement, App, Context, Div, Entity, FocusHandle, FontWeight, IntoElement,
    SharedString, Window,
    accesskit::Role,
    assets::IconName,
    base::Button as BaseButton,
    component::{
        Disableable, Icon, Sizable, Size,
        button::{Button, ButtonCustomVariant, ButtonVariants, DropdownButton},
        checkbox::Checkbox,
        input::Input,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rems, rgb, transparent_black,
};

use app_core::{
    history::SearchHint,
    links::LinkTarget,
    list::ListAction,
    search::{Category, SearchItem, SearchVideo},
};

use crate::{
    content::selection_outline,
    gallery::{VideoCardMenu, VideoCreator, VideoTile},
    navigation::{chrome::ToolbarButton, links::NativePageLink},
    ui::{
        self,
        browse::{
            CONTROL_HEIGHT, SubTabAlignment, filter_button, filter_fill, ghost_colors, sub_tab,
            sub_tab_bar,
        },
    },
};
use chrono::Local;
use url::Url;

use super::{
    BrowseHints, ReadyResults, Results, ResultsState, SearchAccount, SearchView, SetFiltersOpen,
    filters::SearchFilters, hints::BrowseHint, numeric_uid,
};

const EMPTY_RESULTS_HEIGHT: f32 = 192.;

impl Render for SearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = f32::from(window.rem_size()) / 16.;
        let inset = self.layout.inset;
        let width = self.layout.width;
        let content = || div().w(width).max_w_full().mx_auto();
        let uid = numeric_uid(self.input.read(cx).value().trim());
        let feedback = (uid.is_some() || self.notice.is_some()).then(|| {
            div()
                .flex_none()
                .bg(rgb(self.palette.surface))
                .border_b_1()
                .border_color(rgb(self.palette.border))
                .px(inset)
                .py_2()
                .child(
                    content()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .children(uid.map(|uid| {
                            div().flex().child(
                                ui::button("open-uid", "打开 UID 主页", false).on_click(
                                    cx.listener(move |view, _, _, cx| {
                                        view.open_target(
                                            LinkTarget::Page(LinkTarget::user_home(uid)),
                                            None,
                                            None,
                                            false,
                                            cx,
                                        );
                                    }),
                                ),
                            )
                        }))
                        .children(self.notice.as_ref().map(|notice| self.note(notice.clone()))),
                )
        });
        let suggestions = &self.suggestions.words;
        let body = match &self.results {
            Some(results) => self.results_panel(results, window, cx).into_any_element(),
            None => self
                .home_panel(f32::from(width) / scale, cx)
                .into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .children(feedback)
            .child(
                div()
                    .id("search-content")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .track_focus(&self.results_focus)
                    .px(inset)
                    .py_2()
                    .child(
                        content()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .when(self.options_open, |page| page.child(self.options_panel(cx)))
                            .when(!suggestions.is_empty(), |page| {
                                page.child(
                                    self.panel()
                                        .child(title("搜索联想"))
                                        .child(self.word_buttons("suggestions", suggestions, cx)),
                                )
                            })
                            .child(body),
                    ),
            )
    }
}

impl SearchView {
    pub(crate) fn toolbar_input(&self, view: &Entity<Self>, scale: f32, window: &Window) -> Input {
        ui::page::titlebar_search_input(&self.input, scale, self.palette).prefix(
            Button::new("submit-search")
                .ghost()
                .with_size(Size::Size(px(20. * scale)))
                .icon(IconName::Search)
                .accessibility_label("搜索")
                .tooltip("搜索")
                .on_click(window.listener_for(view, |view, _, window, cx| view.submit(window, cx))),
        )
    }

    pub(crate) fn toolbar_refresh(&self, cx: &App) -> Option<ToolbarButton> {
        if !self.input.read(cx).value().is_empty() {
            return None;
        }
        let hint = BrowseHints::entity(cx).read(cx).default.as_ref()?;
        let label = if matches!(hint, BrowseHint::Failed(_)) {
            "换词失败，重试"
        } else {
            "换一个搜索推荐"
        };
        Some(ToolbarButton::icon(
            ui::page::icon_button("next-default-search", IconName::RefreshCw, label)
                .disabled(hint.is_loading())
                .on_click(|_, _, cx| {
                    BrowseHints::entity(cx)
                        .clone()
                        .update(cx, BrowseHints::reload_default);
                }),
        ))
    }

    pub(crate) fn toolbar_options(view: &Entity<Self>, cx: &App) -> PopupMenuItem {
        let open = view.read(cx).options_open;
        let view = view.downgrade();
        PopupMenuItem::new("搜索设置")
            .checked(open)
            .on_click(move |_, _, cx| {
                let _ = view.update(cx, |view, cx| {
                    view.options_open = !view.options_open;
                    if view.options_open {
                        view.scroll.set_offset(Default::default());
                    }
                    cx.notify();
                });
            })
    }

    fn home_panel(&self, width: f32, cx: &Context<Self>) -> Div {
        let accent = rgb(self.palette.accent);
        let history = match &self.history {
            Ok(history) if history.terms.is_empty() => None,
            Ok(history) => Some(
                self.panel()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(title("搜索历史"))
                            .child(
                                Button::new("clear-search-history")
                                    .ghost()
                                    .small()
                                    .label("清空")
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.change_history(
                                            |store| store.clear_search_history(),
                                            cx,
                                        );
                                    })),
                            ),
                    )
                    .child(div().flex().flex_wrap().gap_2().children(
                        history.terms.iter().enumerate().map(|(index, term)| {
                            let keyword = term.clone();
                            let removed = term.clone();
                            div()
                                .id(("history-pill", index))
                                .flex()
                                .items_center()
                                .h(px(26.))
                                .rounded_full()
                                .border_1()
                                .border_color(transparent_black())
                                .bg(rgb(self.palette.hover))
                                .text_color(rgb(self.palette.muted))
                                .hover(move |pill| {
                                    pill.bg(accent.opacity(0.1))
                                        .border_color(accent.opacity(0.25))
                                        .text_color(accent)
                                })
                                .child(
                                    BaseButton::new(("history-word", index))
                                        .h_full()
                                        .pl_2()
                                        .justify_start()
                                        .min_w_0()
                                        .text_xs()
                                        .focus_visible(|button| button.underline())
                                        .child(
                                            div()
                                                .min_w_0()
                                                .max_w(px(204.))
                                                .truncate()
                                                .child(term.clone()),
                                        )
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.search_term(keyword.clone(), window, cx);
                                        })),
                                )
                                .child(
                                    Button::new(("remove-history", index))
                                        .custom(
                                            ButtonCustomVariant::new(cx)
                                                .hover_foreground(accent.into()),
                                        )
                                        .rounded_full()
                                        .h_full()
                                        .label("×")
                                        .px_2()
                                        .accessibility_label(format!("删除搜索历史 {term}"))
                                        .tooltip("删除搜索历史")
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            view.change_history(
                                                |store| store.remove_search(&removed),
                                                cx,
                                            );
                                        })),
                                )
                        }),
                    )),
            ),
            Err(error) => Some(
                self.panel()
                    .child(title("搜索历史"))
                    .child(self.note(format!("无法读取本地搜索历史。{error}"))),
            ),
        };

        let hints = BrowseHints::entity(cx).read(cx);
        let hot = hints.hot.as_ref();
        let discovery = hints.discovery.as_ref();
        let side_by_side = width >= 880. && hot.is_some() && discovery.is_some();
        let hot_columns = if width >= 560. { 2 } else { 1 };

        div().flex().flex_col().gap_4().children(history).child(
            div()
                .grid()
                .grid_cols(if side_by_side { 3 } else { 1 })
                .items_start()
                .gap_4()
                .children(hot.map(|hint| {
                    self.panel()
                        .min_w_0()
                        .child(title("热搜"))
                        .child(self.hint_body(hint, |words| self.hot_words(words, hot_columns, cx)))
                        .when(side_by_side, |panel| panel.col_span(2))
                }))
                .children(discovery.map(|hint| {
                    self.panel().min_w_0().child(title("搜索发现")).child(
                        self.hint_body(hint, |words| self.word_buttons("搜索发现", words, cx)),
                    )
                })),
        )
    }

    fn hint_body(
        &self,
        hint: &BrowseHint<Vec<String>>,
        content: impl FnOnce(&[String]) -> Div,
    ) -> Div {
        match hint {
            BrowseHint::Ready(words)
            | BrowseHint::Loading {
                snapshot: Some(words),
                ..
            }
            | BrowseHint::Failed(Some(words))
                if !words.is_empty() =>
            {
                content(words)
            }
            BrowseHint::Ready(_) => self.note("暂无内容"),
            BrowseHint::Loading { .. } => self.note("正在加载…"),
            BrowseHint::Failed(_) => self.note("加载失败"),
        }
    }

    fn hot_words(&self, words: &[String], columns: u16, cx: &Context<Self>) -> Div {
        ui::page::ranked_columns(words, columns, |index, word| {
            let word = word.clone();
            ui::page::ranked_row(("hot-search", index), index + 1, word.clone(), self.palette)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.search_text(&word, window, cx);
                }))
        })
    }

    fn word_buttons(&self, id: &'static str, words: &[String], cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(words.iter().enumerate().map(|(index, word)| {
                let word = word.clone();
                ui::soft_pill((id, index), word.clone(), self.palette)
                    .max_w(px(260.))
                    .overflow_hidden()
                    .on_click(
                        cx.listener(move |view, _, window, cx| view.search_text(&word, window, cx)),
                    )
            }))
    }

    fn results_panel(&self, results: &Results, window: &Window, cx: &Context<Self>) -> Div {
        let tabs = sub_tab_bar(
            "search-category-tabs",
            Category::ALL.map(|category| {
                sub_tab(
                    category.label(),
                    category.label(),
                    None,
                    category == self.category,
                    self.palette,
                )
                .on_click(cx.listener(move |view, _, _, cx| view.select_category(category, cx)))
            }),
            self.palette,
            SubTabAlignment::Start,
        );
        let loading = results.is_loading();
        let updating = matches!(
            results.state,
            ResultsState::Loading {
                snapshot: Some(_),
                delay: None,
                ..
            }
        );
        let previous = results.previous_page().is_some();
        let next = results.has_next();
        let has_filters = SearchFilters::available(self.category);
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(tabs))
                    .when(updating, |row| {
                        row.child(self.note("正在更新…").flex_none())
                    })
                    .when(has_filters, |row| row.child(self.filter_control(cx)))
                    .when(self.category == Category::All, |row| {
                        row.child(self.playback_control(results, window, cx))
                    }),
            )
            .when(has_filters && self.layout.filters_open, |panel| {
                panel.child(self.filters.render(self.category, self.palette, cx))
            })
            .child(self.results_body(results, window, cx))
            .when(previous || next, |panel| {
                panel.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .py_2()
                        .when(previous, |row| {
                            row.child(
                                ui::button("previous-search-page", "上一页", false)
                                    .disabled(loading)
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        if let Some(results) = &view.results
                                            && !results.is_loading()
                                            && let Some(page) = results.previous_page()
                                        {
                                            view.change_page(page, cx);
                                        }
                                    })),
                            )
                        })
                        .child(self.note(format!("第 {} 页", results.key.page)))
                        .when(next, |row| {
                            row.child(
                                ui::button("next-search-page", "下一页", false)
                                    .disabled(loading)
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        if let Some(results) = &view.results
                                            && !results.is_loading()
                                            && results.has_next()
                                        {
                                            view.change_page(
                                                results.key.page.saturating_add(1),
                                                cx,
                                            );
                                        }
                                    })),
                            )
                        }),
                )
            })
    }

    fn filter_control(&self, cx: &Context<Self>) -> Button {
        let count = self.filters.active_count(self.category);
        let open = self.layout.filters_open;
        let highlighted = !open && count > 0;
        filter_button("search-filter-toggle", highlighted, self.palette, cx)
            .flex_none()
            .icon(IconName::SlidersHorizontal)
            .when(highlighted, |button| {
                button
                    .label(format!("筛选 · {count}"))
                    .accessibility_label(format!("筛选，{count} 项非默认条件"))
            })
            .when(!highlighted, |button| button.label("筛选"))
            .tooltip(if open { "收起筛选" } else { "展开筛选" })
            .aria_expanded(open)
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(SetFiltersOpen(!open))))
    }

    fn playback_control(&self, results: &Results, window: &Window, cx: &Context<Self>) -> Div {
        let enabled = matches!(&results.state, ResultsState::Ready(ready)
            if results.key.account == SearchAccount::current(cx)
                && ready.visible_items(self.history.as_ref().ok()).any(|(_, item)| item.video.is_some()));
        let view = cx.weak_entity();
        let rem = window.rem_size();
        let height = CONTROL_HEIGHT.to_pixels(rem);
        let divider = rems(1.).to_pixels(rem);
        let palette = self.palette;
        let split = DropdownButton::new("search-playback")
            .flex_none()
            .with_size(Size::Size(height))
            .custom(ghost_colors(palette.muted, palette, cx))
            .disabled(!enabled)
            .button(
                Button::new("search-play-all")
                    .h(height)
                    .accessibility_label("播放全部")
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_sm()
                            .child(
                                Icon::empty()
                                    .path("iconoir/play-outline.svg")
                                    .size(rems(1.)),
                            )
                            .child("播放全部"),
                    )
                    .on_click(cx.listener(|view, _, _, cx| view.play_results(ListAction::All, cx))),
            )
            .menu_accessibility_label("更多播放方式")
            .dropdown_menu(move |menu, _, _| {
                [
                    (ListAction::Reverse, "倒序播放"),
                    (ListAction::Continue, "继续播放"),
                ]
                .into_iter()
                .fold(menu, |menu, (action, label)| {
                    let view = view.clone();
                    menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                        let _ = view.update(cx, |view, cx| view.play_results(action, cx));
                    }))
                })
            });
        div()
            .relative()
            .flex_none()
            .rounded_md()
            .bg(filter_fill(palette))
            .child(split)
            .child(
                div()
                    .absolute()
                    .right(height)
                    .top((height - divider) / 2.)
                    .h(divider)
                    .w(px(1.))
                    .bg(rgb(palette.muted).opacity(0.23)),
            )
    }

    fn results_body(&self, results: &Results, window: &Window, cx: &Context<Self>) -> Div {
        match &results.state {
            ResultsState::Loading {
                snapshot: Some(ready),
                ..
            } => self.results_grid(ready, false, window, cx),
            ResultsState::Loading { delay, .. } => div()
                .min_h(px(EMPTY_RESULTS_HEIGHT))
                .flex()
                .items_center()
                .justify_center()
                .when(delay.is_none(), |region| {
                    region.child(self.note("正在搜索…"))
                }),
            ResultsState::InvalidFilters(message) => {
                self.results_error(results, message, false, cx)
            }
            ResultsState::Failed(error) => {
                self.results_error(results, &error.to_string(), error.can_retry(), cx)
            }
            ResultsState::Ready(ready) => self.results_grid(
                ready,
                results.key.account == SearchAccount::current(cx),
                window,
                cx,
            ),
        }
    }

    fn results_grid(
        &self,
        ready: &ReadyResults,
        interactive: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let mut items = ready.visible_items(self.history.as_ref().ok()).peekable();
        ready
            .keyboard
            .borrow_mut()
            .layout(items.clone().map(|(index, _)| index));
        let active = ready.keyboard.borrow().active().copied();
        let keyboard = ready.keyboard.clone();
        let scroll = self.scroll.clone();
        let grid = self.layout.grid;
        let columns = usize::from(grid.columns);
        let previous_focus = std::mem::take(&mut *ready.card_focus.borrow_mut());
        if items.peek().is_none() {
            return ui::notice(self.palette, "暂无搜索结果", None);
        }
        let tile = VideoTile::new(grid.width, f32::from(window.rem_size()) / 16., window);
        grid.container()
            .gap_y(px(24. * tile.scale))
            .on_children_prepainted(move |bounds, _, _| {
                keyboard
                    .borrow_mut()
                    .track_measured(columns, &scroll, &bounds);
            })
            .children(items.map(|(index, item)| {
                let focus = interactive.then(|| {
                    let focus = previous_focus
                        .iter()
                        .find(|(row, _)| *row == index)
                        .map(|(_, focus)| focus.clone())
                        .unwrap_or_else(|| cx.focus_handle().tab_stop(true));
                    ready.card_focus.borrow_mut().push((index, focus.clone()));
                    focus
                });
                match &item.video {
                    Some(video) => self.video_result(
                        index,
                        item,
                        video,
                        tile,
                        focus,
                        active == Some(index),
                        cx,
                    ),
                    None => self.result_row(index, item, focus, active == Some(index), cx),
                }
            }))
    }

    fn results_error(
        &self,
        results: &Results,
        message: &str,
        can_retry: bool,
        cx: &Context<Self>,
    ) -> Div {
        let mut url =
            Url::parse("https://search.bilibili.com/all").expect("search page URL is valid");
        url.query_pairs_mut()
            .append_pair("keyword", &results.key.keyword);
        let actions = div()
            .flex()
            .flex_wrap()
            .justify_center()
            .gap_2()
            .when(can_retry, |row| {
                row.child(
                    ui::button("retry-search", "重试", true).on_click(cx.listener(
                        |view, _, _, cx| {
                            if let Some(results) = &view.results {
                                view.change_page(results.key.page, cx);
                            }
                        },
                    )),
                )
            })
            .child(
                ui::button("open-search-web", "在浏览器中搜索", false)
                    .on_click(move |_, _, cx| cx.open_url(url.as_str())),
            );
        ui::notice(self.palette, "搜索未完成", Some(message)).child(actions)
    }

    fn video_result(
        &self,
        index: usize,
        item: &SearchItem,
        video: &SearchVideo,
        tile: VideoTile,
        focus: Option<FocusHandle>,
        selected: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let palette = self.palette;
        let target = item.target.clone();
        let creator = VideoCreator::known(item.uid, video.author.as_deref().unwrap_or_default());
        let menu =
            focus.as_ref().and_then(|_| {
                VideoCardMenu::from_link(&target, &item.title, item.cover.as_deref(), creator).map(
                    |menu| {
                        let target = target.clone();
                        menu.on_play(cx.listener(move |view, _, _, cx| {
                            view.open_result(index, &target, true, cx)
                        }))
                    },
                )
            });
        let open = Rc::new(cx.listener(move |view, _: &gpui_kit::ClickEvent, _, cx| {
            view.open_result(index, &target, false, cx);
        }));
        let cover = tile.cover(item.cover.as_deref(), None, video.duration);
        let title = tile.title(item.title.clone(), tile.title_line * 2., palette);
        let (cover, title) = if let Some(focus) = focus {
            let open_cover = open.clone();
            (
                Button::new("search-video-cover")
                    .ghost()
                    .p_0()
                    .h(tile.cover_height)
                    .w_full()
                    .track_focus(&focus)
                    .accessibility_label(format!("打开 {}", item.title))
                    .on_click(move |event, window, cx| open_cover(event, window, cx))
                    .child(cover)
                    .into_any_element(),
                title
                    .id("search-video-title")
                    .cursor_pointer()
                    .hover(move |title| title.text_color(rgb(palette.accent)))
                    .on_click(move |event, window, cx| open(event, window, cx))
                    .into_any_element(),
            )
        } else {
            (cover.into_any_element(), title.into_any_element())
        };
        let dropdown = menu.clone();
        let card = div()
            .id(("search-video", index))
            .relative()
            .w_full()
            .min_w_0()
            .child(cover)
            .child(title)
            .child(
                tile.metadata(palette)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(palette.ink))
                            .children(video.author.clone()),
                    )
                    .children(video.views.map(|count| tile.metric(IconName::Eye, count)))
                    .children(video.published.map(|date| {
                        let date = date.with_timezone(&Local).format("%Y-%m");
                        let label = if video.views.is_some() {
                            format!("· {date}")
                        } else {
                            date.to_string()
                        };
                        div().flex_none().child(label)
                    }))
                    .children(dropdown.map(|menu| {
                        tile.more_button("search-video-more")
                            .dropdown_menu_with_anchor(Anchor::TopRight, move |popup, _, cx| {
                                menu.items(popup, cx)
                            })
                    })),
            )
            .when(selected, |card| card.child(selection_outline(palette)));
        VideoCardMenu::bind(card, menu)
    }

    fn result_row(
        &self,
        index: usize,
        item: &SearchItem,
        focus: Option<FocusHandle>,
        selected: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let external = matches!(&item.target, LinkTarget::Page(url)
            if NativePageLink::from_url(url).is_none());
        let width = self.layout.grid.width;
        let stacked = width < 320.;
        let accent = self.palette.accent;
        let element = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap_3()
            .p_2()
            .rounded_lg()
            .bg(rgb(self.palette.surface))
            .border_1()
            .border_color(rgb(if selected {
                accent
            } else {
                self.palette.border
            }))
            .when(stacked, |row| row.flex_col().items_start())
            .children(item.cover.as_ref().map(|cover| {
                div()
                    .flex_none()
                    .when(stacked, |cover| {
                        cover.w_full().h(px((width * 9. / 16.).min(160.)))
                    })
                    .when(!stacked, |cover| cover.w(px(108.)).h(px(64.)))
                    .rounded_md()
                    .overflow_hidden()
                    .child(ui::video_cover(Some(cover)))
            }))
            .child(
                div()
                    .when(stacked, |details| details.w_full())
                    .when(!stacked, |details| details.flex_1())
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_clamp(2)
                            .child(item.title.clone()),
                    )
                    .when(!item.subtitle.is_empty(), |details| {
                        details.child(self.note(item.subtitle.clone()).truncate())
                    }),
            )
            .when(external, |row| row.child(self.note("↗")));
        let Some(focus) = focus else {
            return element.into_any_element();
        };
        let target = item.target.clone();
        element
            .id(("search-result", index))
            .role(Role::Link)
            .aria_label(item.title.clone())
            .when(!item.subtitle.is_empty(), |row| {
                row.aria_description(item.subtitle.clone())
            })
            .track_focus(&focus)
            .cursor_pointer()
            .hover(move |row| row.border_color(rgb(accent)))
            .focus(move |row| row.border_color(rgb(accent)))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.open_result(index, &target, false, cx);
            }))
            .into_any_element()
    }

    fn options_panel(&self, cx: &Context<Self>) -> Div {
        let Ok(history) = &self.history else {
            return self.panel().child(self.note("无法读取本地搜索设置。"));
        };
        let features = [
            (SearchHint::Suggestions, "搜索联想"),
            (SearchHint::Hot, "热搜"),
            (SearchHint::Discovery, "搜索发现"),
            (SearchHint::Default, "默认搜索词"),
        ];
        self.panel()
            .child(title("搜索选项"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_4()
                    .child(
                        Checkbox::new("record-search-history")
                            .label("记录搜索历史")
                            .checked(history.recording)
                            .on_click(cx.listener(|view, checked: &bool, _, cx| {
                                view.change_history(
                                    |store| store.set_search_recording_enabled(*checked),
                                    cx,
                                );
                            })),
                    )
                    .children(features.map(|(hint, label)| {
                        Checkbox::new(("search-hint", hint as usize))
                            .label(label)
                            .checked(self.hint_visible(hint, cx))
                            .on_click(cx.listener(move |view, checked: &bool, _, cx| {
                                view.toggle_hint(hint, *checked, cx);
                            }))
                    })),
            )
            .child(
                div()
                    .border_t_1()
                    .border_color(rgb(self.palette.border))
                    .pt_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(title("本地搜索黑名单"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .max_w(px(220.))
                                    .child(Input::new(&self.block_input)),
                            )
                            .child(ui::button("block-search-uid", "屏蔽", false).on_click(
                                cx.listener(|view, _, window, cx| view.block_user(window, cx)),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .children(history.blocked.iter().map(|&uid| {
                                ui::button(
                                    ("unblock-search-uid", uid.get()),
                                    &format!("{uid} ×"),
                                    false,
                                )
                                .min_h_8()
                                .accessibility_label(format!("解除对 UID {uid} 的屏蔽"))
                                .on_click(cx.listener(
                                    move |view, _, _, cx| {
                                        view.change_history(
                                            |store| store.set_search_user_blocked(uid, false),
                                            cx,
                                        );
                                    },
                                ))
                            })),
                    ),
            )
    }

    fn panel(&self) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(rgb(self.palette.border))
            .bg(rgb(self.palette.surface))
    }

    fn note(&self, label: impl Into<SharedString>) -> Div {
        div()
            .text_sm()
            .text_color(rgb(self.palette.muted))
            .child(label.into())
    }
}

fn title(label: &'static str) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(label)
}
