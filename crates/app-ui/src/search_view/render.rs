use gpui_kit::{
    Anchor, AnyElement, Context, Div, Entity, FocusHandle, FontWeight, IntoElement, SharedString,
    Window,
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
    navigation::links::NativePageLink,
    ui::{
        self,
        browse::{
            BrowseSections, CONTROL_HEIGHT, SubTabAlignment, filter_button, filter_fill,
            ghost_colors, sub_tab, sub_tab_bar, sub_tab_row,
        },
    },
};
use chrono::Local;
use url::Url;

use super::{
    BrowseHints, Results, ResultsState, SearchAccount, SearchView, SetFiltersOpen,
    cards::card_action, filters::SearchFilters, hints::BrowseHint, numeric_uid,
};

const EMPTY_RESULTS_HEIGHT: f32 = 192.;

impl Render for SearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = f32::from(window.rem_size()) / 16.;
        let inset = self.layout.inset;
        let width = self.layout.width;
        let center_content = |content: Div| content.w(width).max_w_full().mx_auto();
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
                    center_content(div())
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
        let sections = BrowseSections::new()
            .leading(self.options_open.then(|| self.options_panel(cx)))
            .leading((!suggestions.is_empty()).then(|| {
                self.panel()
                    .child(title("搜索联想"))
                    .child(self.word_buttons("suggestions", suggestions, cx))
            }));
        let (header, body) = match &self.results {
            Some(results) => (
                Some(self.results_header(results, window, cx)),
                self.results_body(results, window, cx),
            ),
            None => (
                None,
                div()
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .child(self.search_settings_control(cx)),
                    )
                    .child(self.home_panel(f32::from(width) / scale, cx)),
            ),
        };
        let has_results = self.results.is_some();
        let show_actions = has_results && ui::browse::scroll_actions_visible(&self.scroll);
        let scroll = self.scroll.clone();
        let view = cx.weak_entity();
        let waiting = self
            .results
            .as_ref()
            .is_some_and(|results| matches!(results.state, ResultsState::Waiting(_)));
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .children(feedback)
            .children(
                header.map(|header| div().flex_none().px(inset).child(center_content(header))),
            )
            .child(
                ui::scroll_area(
                    &self.scroll,
                    div()
                        .id("search-content")
                        .track_focus(&self.results_focus)
                        .px(inset)
                        .pb_2()
                        .child(center_content(sections.render()).child(body)),
                )
                .on_children_prepainted(move |_, window, cx| {
                    let changed =
                        has_results && ui::browse::scroll_actions_visible(&scroll) != show_actions;
                    let prefetch = waiting && ui::browse::near_scroll_end(&scroll);
                    if changed || prefetch {
                        let view = view.clone();
                        window.defer(cx, move |_, cx| {
                            let _ = view.update(cx, |view, cx| {
                                if prefetch {
                                    view.prefetch_next_page(cx);
                                }
                                if changed {
                                    cx.notify();
                                }
                            });
                        });
                    }
                }),
            )
            .when(show_actions, |root| {
                root.child(ui::browse::scroll_actions(
                    self.palette,
                    None,
                    ui::page::icon_button("search-scroll-top", IconName::ArrowUp, "回到顶部")
                        .on_click(cx.listener(|view, _, _, cx| view.scroll_to_top(cx))),
                    cx,
                ))
            })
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

    fn search_settings_control(&self, cx: &Context<Self>) -> Button {
        let open = self.options_open;
        ui::page::icon_button("search-options", IconName::Settings, "搜索设置")
            .aria_expanded(open)
            .on_click(cx.listener(|view, _, _, cx| {
                view.options_open = !view.options_open;
                if view.options_open {
                    view.scroll.set_offset(Default::default());
                }
                cx.notify();
            }))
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

    fn results_header(&self, results: &Results, window: &Window, cx: &Context<Self>) -> Div {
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
                .on_click(cx.listener(
                    move |view, event: &gpui_kit::ClickEvent, _, cx| {
                        if ui::browse::scroll_reselected_tab(
                            view.category == category,
                            event.click_count(),
                            || view.scroll_to_top(cx),
                        ) {
                            cx.stop_propagation();
                        } else {
                            view.select_category(category, cx);
                        }
                    },
                ))
            }),
            self.palette,
            SubTabAlignment::Start,
        );
        let has_filters = SearchFilters::available(self.category);
        let header = sub_tab_row()
            .child(div().flex_1().min_w_0().child(tabs))
            .when(has_filters, |row| row.child(self.filter_control(cx)))
            .when(self.category == Category::All, |row| {
                row.child(self.playback_control(results, window, cx))
            })
            .child(self.search_settings_control(cx).flex_none());
        let header = div().flex().flex_col().gap_3().child(header).children(
            (has_filters && self.layout.filters_open)
                .then(|| self.filters.render(self.category, self.palette, cx)),
        );
        BrowseSections::tabbed(header, self.palette).render()
    }

    fn filter_control(&self, cx: &Context<Self>) -> Button {
        let count = self.filters.active_count(self.category);
        let open = self.layout.filters_open;
        let has_active_filters = count > 0;
        let highlighted = open || has_active_filters;
        filter_button("search-filter-toggle", highlighted, self.palette, cx)
            .flex_none()
            .icon(IconName::SlidersHorizontal)
            .when(has_active_filters, |button| {
                button
                    .label(format!("筛选 · {count}"))
                    .accessibility_label(format!("筛选，{count} 项非默认条件"))
            })
            .when(!has_active_filters, |button| button.label("筛选"))
            .tooltip(if open { "收起筛选" } else { "展开筛选" })
            .aria_expanded(open)
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(SetFiltersOpen(!open))))
    }

    fn playback_control(&self, results: &Results, window: &Window, cx: &Context<Self>) -> Div {
        let enabled = results.key.account == SearchAccount::current(cx)
            && results
                .ready
                .visible_items(self.history.as_ref().ok())
                .any(|(_, item)| item.video().is_some());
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
            ResultsState::InvalidFilters(message) => {
                return self.results_error(results, message, false, cx);
            }
            ResultsState::Failed { error, .. } if results.ready.items.is_empty() => {
                return self.results_error(results, &error.to_string(), error.can_retry(), cx);
            }
            _ => {}
        }
        let interactive = results.key.account == SearchAccount::current(cx);
        let empty = results
            .ready
            .visible_items(self.history.as_ref().ok())
            .next()
            .is_none();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .when(!empty, |body| {
                body.child(self.results_grid(results, interactive, window, cx))
            })
            .when(
                empty && matches!(results.state, ResultsState::End),
                |body| body.child(ui::notice(self.palette, "暂无搜索结果", None)),
            )
            .child(self.results_footer(&results.state, empty, cx))
    }

    fn results_footer(&self, state: &ResultsState, empty: bool, cx: &Context<Self>) -> Div {
        let footer = ui::browse::pagination_footer(self.palette);
        match state {
            ResultsState::Loading { delay, .. } if empty => footer
                .min_h(px(EMPTY_RESULTS_HEIGHT))
                .when(delay.is_none(), |footer| {
                    footer.child(ui::append_loading(cx))
                }),
            ResultsState::Loading { delay: None, .. } => footer.child(ui::append_loading(cx)),
            ResultsState::Failed { error, .. } => footer
                .child(self.note(format!("加载失败 · {error}")))
                .when(error.can_retry(), |footer| {
                    footer.child(
                        ui::button("retry-search-page", "点击重试", false)
                            .on_click(cx.listener(|view, _, _, cx| view.retry_page(cx))),
                    )
                }),
            ResultsState::End if !empty => footer.child("— 已显示全部结果 —"),
            _ => footer,
        }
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
                    ui::button("retry-search", "点击重试", true)
                        .on_click(cx.listener(|view, _, _, cx| view.retry_page(cx))),
                )
            })
            .child(
                ui::button("open-search-web", "在浏览器中搜索", false)
                    .on_click(move |_, _, cx| cx.open_url(url.as_str())),
            );
        let label = if matches!(results.state, ResultsState::InvalidFilters(_)) {
            "请检查筛选条件"
        } else {
            "加载失败"
        };
        ui::notice(self.palette, label, Some(message)).child(actions)
    }

    pub(super) fn video_result(
        &self,
        index: usize,
        item: &SearchItem,
        video: &SearchVideo,
        tile: VideoTile,
        keyword: &str,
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
        let cover = tile.cover(item.cover.as_deref(), None, video.duration);
        let title = tile
            .title_container(tile.title_line * 2., palette)
            .child(self.highlighted_title(&item.title, keyword));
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
                        card_action(
                            "search-video-menu-trigger",
                            tile.more_button("search-video-more")
                                .dropdown_menu_with_anchor(
                                    Anchor::TopRight,
                                    move |popup, _, cx| menu.items(popup, cx),
                                ),
                        )
                    })),
            )
            .when(selected, |card| card.child(selection_outline(palette)));
        VideoCardMenu::bind(self.open_card(card, index, item, focus, cx), menu)
    }

    pub(super) fn result_row(
        &self,
        index: usize,
        item: &SearchItem,
        subtitle: &str,
        keyword: &str,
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
                            .child(self.highlighted_title(&item.title, keyword)),
                    )
                    .when(!subtitle.is_empty(), |details| {
                        details.child(self.note(subtitle.to_owned()).truncate())
                    }),
            )
            .when(external, |row| row.child(self.note("↗")));
        let card = element
            .id(("search-result", index))
            .when(!subtitle.is_empty(), |row| {
                row.aria_description(subtitle.to_owned())
            })
            .when(focus.is_some(), |row| {
                row.hover(move |row| row.border_color(rgb(accent)))
            });
        self.open_card(card, index, item, focus, cx)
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
