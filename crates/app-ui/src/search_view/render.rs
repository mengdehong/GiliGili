use gpui_kit::{
    AnyElement, App, Context, Div, Entity, FontWeight, IntoElement, ObjectFit, SharedString,
    Window,
    accesskit::Role,
    assets::IconName,
    component::{
        Disableable, Selectable, Sizable, Size,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        input::Input,
    },
    div,
    prelude::*,
    px, rgb,
};

use app_core::{
    history::SearchHint,
    links::{FavoriteFolderLink, LinkTarget, SpaceLink},
    search::{Category, SearchItem},
};

use crate::{
    content::list_playback_buttons,
    gallery::{VideoCardMenu, VideoCreator},
    navigation::chrome::ToolbarButton,
    ui,
};
use url::Url;

use super::{
    BrowseHints, ReadyResults, Results, ResultsState, SearchView, hints::BrowseHint, numeric_uid,
};

const EMPTY_RESULTS_HEIGHT: f32 = 192.;

impl Render for SearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = f32::from(window.rem_size()) / 16.;
        let width = self.content_width;
        let inset = px(if width / scale < 560. {
            12.
        } else {
            24. * scale
        });
        let uid = numeric_uid(self.input.read(cx).value().trim());
        let feedback = (uid.is_some() || self.link_request.is_some() || self.notice.is_some())
            .then(|| {
                div()
                    .flex_none()
                    .bg(rgb(self.palette.surface))
                    .border_b_1()
                    .border_color(rgb(self.palette.border))
                    .px(inset)
                    .py_2()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(1280. * scale))
                            .mx_auto()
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
                            .children(
                                self.link_request
                                    .as_ref()
                                    .map(|_| self.note("正在解析短链接…")),
                            )
                            .children(self.notice.as_ref().map(|notice| self.note(notice.clone()))),
                    )
            });
        let suggestions = &self.suggestions.words;
        let body = match &self.results {
            Some(results) => self.results_panel(results, cx).into_any_element(),
            None => self
                .home_panel((width - 2. * f32::from(inset)) / scale, cx)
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
                    .px(inset)
                    .py_2()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(1280. * scale))
                            .mx_auto()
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
    pub(crate) fn toolbar_input(
        &self,
        view: &Entity<Self>,
        scale: f32,
        window: &Window,
        cx: &App,
    ) -> Input {
        let default = BrowseHints::entity(cx)
            .read(cx)
            .default
            .as_ref()
            .filter(|_| self.input.read(cx).value().is_empty());
        let icon_size = Size::Size(px(24. * scale));
        Styled::h(Input::new(&self.input), px(36. * scale))
            .text_size(px(14. * scale))
            .line_height(px(20. * scale))
            .cleanable(true)
            .prefix(
                Button::new("submit-search")
                    .ghost()
                    .with_size(icon_size)
                    .icon(IconName::Search)
                    .accessibility_label("搜索")
                    .tooltip("搜索")
                    .on_click(
                        window.listener_for(view, |view, _, window, cx| view.submit(window, cx)),
                    ),
            )
            .when_some(default, |input, hint| {
                let label = if matches!(hint, BrowseHint::Failed(_)) {
                    "换词失败，重试"
                } else {
                    "换一个搜索推荐"
                };
                input.suffix(
                    Button::new("next-default-search")
                        .ghost()
                        .with_size(icon_size)
                        .icon(IconName::RefreshCw)
                        .accessibility_label(label)
                        .tooltip(label)
                        .disabled(hint.is_loading())
                        .on_click(|_, _, cx| {
                            BrowseHints::entity(cx)
                                .clone()
                                .update(cx, BrowseHints::reload_default);
                        }),
                )
            })
    }

    pub(crate) fn toolbar_action(&self, view: &Entity<Self>, window: &Window) -> ToolbarButton {
        let label = "筛选选项";
        ToolbarButton::labeled(
            Button::new("search-options")
                .ghost()
                .icon(IconName::Settings)
                .accessibility_label(label)
                .selected(self.options_open)
                .aria_expanded(self.options_open)
                .on_click(window.listener_for(view, |view, _, _, cx| {
                    view.options_open = !view.options_open;
                    if view.options_open {
                        view.scroll.set_offset(Default::default());
                    }
                    cx.notify();
                })),
            label,
            112.,
        )
    }

    fn home_panel(&self, width: f32, cx: &Context<Self>) -> Div {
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
                                ui::button("clear-search-history", "清空", false)
                                    .min_h_8()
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
                                .flex()
                                .items_center()
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(self.palette.border))
                                .child(
                                    ui::button(("history-word", index), term, false)
                                        .min_h_8()
                                        .max_w(px(220.))
                                        .border_0()
                                        .overflow_hidden()
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.search_term(keyword.clone(), window, cx);
                                        })),
                                )
                                .child(
                                    ui::button(("remove-history", index), "×", false)
                                        .min_h_8()
                                        .border_0()
                                        .px_2()
                                        .accessibility_label(format!("删除搜索历史 {term}"))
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
        let hot_columns = if discovery.is_none() && width >= 880. {
            3
        } else if width >= 560. {
            2
        } else {
            1
        };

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
                    self.panel()
                        .min_w_0()
                        .child(title("搜索发现"))
                        .child(self.hint_body(hint, |words| {
                            self.word_buttons("搜索发现", words, cx)
                        }))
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
            | BrowseHint::Loading { snapshot: Some(words), .. }
            | BrowseHint::Failed(Some(words)) if !words.is_empty() => content(words),
            BrowseHint::Ready(_) => self.note("暂无内容"),
            BrowseHint::Loading { .. } => self.note("正在加载…"),
            BrowseHint::Failed(_) => self.note("加载失败"),
        }
    }

    fn hot_words(&self, words: &[String], columns: u16, cx: &Context<Self>) -> Div {
        div()
            .grid()
            .grid_cols(columns)
            .gap_x_4()
            .gap_y_1()
            .children(words.iter().enumerate().map(|(index, word)| {
                let rank = index + 1;
                let color = if rank <= 3 {
                    self.palette.accent
                } else {
                    self.palette.muted
                };
                let word = word.clone();
                Button::new(("hot-search", index))
                    .ghost()
                    .w_full()
                    .min_w_0()
                    .px_2()
                    .accessibility_label(format!("第 {rank} 名，{word}"))
                    .tooltip(word.clone())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .w_full()
                            .min_w_0()
                            .child(
                                div()
                                    .flex_none()
                                    .w_6()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(color))
                                    .child(rank.to_string()),
                            )
                            .child(div().min_w_0().truncate().child(word.clone())),
                    )
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.search_text(&word, window, cx);
                    }))
            }))
    }

    fn word_buttons(&self, id: &'static str, words: &[String], cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(words.iter().enumerate().map(|(index, word)| {
                let word = word.clone();
                ui::button((id, index), &word, false)
                    .min_h_8()
                    .max_w(px(260.))
                    .overflow_hidden()
                    .on_click(
                        cx.listener(move |view, _, window, cx| view.search_text(&word, window, cx)),
                    )
            }))
    }

    fn results_panel(&self, results: &Results, cx: &Context<Self>) -> Div {
        let tabs = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(Category::ALL.into_iter().map(|category| {
                ui::button(
                    category.label(),
                    category.label(),
                    category == self.category,
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.select_category(category, cx);
                }))
            }));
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
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(format!("“{}”的搜索结果", results.key.keyword)),
                    )
                    .when(updating, |row| {
                        row.child(self.note("正在更新…").flex_none())
                    }),
            )
            .child(tabs)
            .child(self.filters.render(self.category, cx))
            .child(self.results_body(results, cx))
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

    fn results_body(&self, results: &Results, cx: &Context<Self>) -> Div {
        match &results.state {
            ResultsState::Loading {
                snapshot: Some(ready),
                ..
            } => self.results_grid(ready, false, cx),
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
            ResultsState::Ready(ready) => self.results_grid(ready, true, cx),
        }
    }

    fn results_grid(&self, ready: &ReadyResults, interactive: bool, cx: &Context<Self>) -> Div {
        let mut items = ready.visible_items(self.history.as_ref().ok()).peekable();
        if items.peek().is_none() {
            return ui::notice(self.palette, "暂无搜索结果", None);
        }
        div()
            .flex()
            .flex_col()
            .gap_3()
            .when(
                items
                    .clone()
                    .any(|(_, item)| matches!(item.target, LinkTarget::Video(_))),
                |list| {
                    list.child(
                        div().flex().flex_wrap().gap_2().children(
                            list_playback_buttons(
                                false,
                                |view: &mut SearchView, action, _, cx| {
                                    view.play_results(action, cx)
                                },
                                cx,
                            )
                            .map(|button| button.disabled(!interactive)),
                        ),
                    )
                },
            )
            .child(
                self.grid.container().gap_y(px(self.grid.gap)).children(
                    items.map(|(index, item)| self.result_row(index, item, interactive, cx)),
                ),
            )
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

    fn result_row(
        &self,
        index: usize,
        item: &SearchItem,
        interactive: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let external = matches!(&item.target, LinkTarget::Page(url)
            if crate::PlaybackLink::from_url(url).is_none()
                && FavoriteFolderLink::from_url(url).is_none()
                && app_core::article::ArticleSource::from_url(url).is_none()
                && SpaceLink::from_url(url).is_none()
                && app_core::comments::Source::from_url(url).is_none());
        let width = self.grid.width;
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
            .border_color(rgb(self.palette.border))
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
                    .child(ui::cover(Some(cover), ObjectFit::Cover))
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
        if !interactive {
            return element.into_any_element();
        }
        let creator = VideoCreator::known(item.uid, item.author.as_deref().unwrap_or_default());
        let target = item.target.clone();
        let video = VideoCardMenu::from_link(&target, &item.title, item.cover.as_deref(), creator)
            .map(|video| {
                let target = target.clone();
                video.on_play(
                    cx.listener(move |view, _, _, cx| view.open_result(index, &target, true, cx)),
                )
            });
        VideoCardMenu::bind(
            element
                .id(("search-result", index))
                .role(Role::Link)
                .aria_label(item.title.clone())
                .when(!item.subtitle.is_empty(), |row| {
                    row.aria_description(item.subtitle.clone())
                })
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .hover(move |row| row.border_color(rgb(accent)))
                .focus(move |row| row.border_color(rgb(accent)))
                .on_click(
                    cx.listener(move |view, _, _, cx| view.open_result(index, &target, false, cx)),
                ),
            video,
        )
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
