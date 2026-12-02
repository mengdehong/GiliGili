use gpui_kit::{
    AnyElement, Context, Div, FontWeight, IntoElement, ObjectFit, SharedString, Window,
    component::{checkbox::Checkbox, input::Input},
    div,
    prelude::*,
    px, rgb,
};

use giligili::{
    bilibili::{
        RequestError,
        links::{FavoriteFolderLink, LinkTarget, SpaceLink},
        search::{Category, SearchItem},
    },
    history::SearchHint,
};

use crate::{
    content::list_playback_buttons,
    gallery::{VideoCardMenu, VideoCreator},
    ui::{self, Load},
};
use url::Url;

use super::{Results, SearchView, numeric_uid};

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
        let bar = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div().min_w_0().flex_1().child(
                    Input::new(&self.input)
                        .h(px((36. * scale).clamp(28., 48.)))
                        .cleanable(true),
                ),
            )
            .child(
                ui::button(self.palette, "submit-search", "搜索", true).on_click(cx.listener(
                    |view, _, window, cx| {
                        view.submit(window, cx);
                    },
                )),
            )
            .child(
                ui::button(self.palette, "search-options", "选项", self.options_open).on_click(
                    cx.listener(|view, _, _, cx| {
                        view.options_open = !view.options_open;
                        cx.notify();
                    }),
                ),
            );
        let suggestions = &self.hints[SearchHint::Suggestions as usize].words;
        let body = match &self.results {
            Some(results) => self.results_panel(results, cx).into_any_element(),
            None => self.home_panel(width, cx).into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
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
                            .child(bar)
                            .children(uid.map(|uid| {
                                div().flex().child(
                                    ui::button(self.palette, "open-uid", "打开 UID 主页", false)
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            view.open_target(
                                                LinkTarget::Page(LinkTarget::user_home(uid)),
                                                None,
                                                false,
                                                cx,
                                            );
                                        })),
                                )
                            }))
                            .children(
                                self.link_request
                                    .as_ref()
                                    .map(|_| self.note("正在解析短链接…")),
                            )
                            .children(self.notice.as_ref().map(|notice| self.note(notice.clone()))),
                    ),
            )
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
    fn home_panel(&self, width: f32, cx: &Context<Self>) -> Div {
        let history = match &self.history {
            Ok(history) => self
                .panel()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(title("搜索历史"))
                        .when(!history.terms.is_empty(), |row| {
                            row.child(
                                ui::button(self.palette, "clear-search-history", "清空", false)
                                    .min_h_8()
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.change_history(
                                            |store| store.clear_search_history(),
                                            cx,
                                        );
                                    })),
                            )
                        }),
                )
                .when(history.terms.is_empty(), |section| {
                    section.child(self.note(if history.recording {
                        "暂无搜索历史"
                    } else {
                        "搜索历史记录已关闭"
                    }))
                })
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
                                ui::button(self.palette, ("history-word", index), term, false)
                                    .min_h_8()
                                    .max_w(px(220.))
                                    .border_0()
                                    .overflow_hidden()
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.search_term(keyword.clone(), window, cx);
                                    })),
                            )
                            .child(
                                ui::button(self.palette, ("remove-history", index), "×", false)
                                    .min_h_8()
                                    .border_0()
                                    .px_2()
                                    .aria_label(format!("删除搜索历史 {term}"))
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.change_history(
                                            |store| store.remove_search(&removed),
                                            cx,
                                        );
                                    })),
                            )
                    }),
                )),
            Err(error) => self
                .panel()
                .child(title("搜索历史"))
                .child(self.note(format!("无法读取本地搜索历史。{error}"))),
        };

        div().flex().flex_col().gap_4().child(history).child(
            div()
                .flex()
                .gap_4()
                .map(|row| {
                    if width < 680. {
                        row.flex_col()
                    } else {
                        row.items_start()
                    }
                })
                .children(
                    [
                        (SearchHint::Hot, "热搜"),
                        (SearchHint::Discovery, "搜索发现"),
                    ]
                    .into_iter()
                    .filter_map(|(hint, label)| {
                        let words = &self.hints[hint as usize].words;
                        (!words.is_empty()).then(|| {
                            self.panel()
                                .min_w_0()
                                .flex_1()
                                .child(title(label))
                                .child(self.word_buttons(label, words, cx))
                        })
                    }),
                ),
        )
    }

    fn word_buttons(&self, id: &'static str, words: &[String], cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(words.iter().enumerate().map(|(index, word)| {
                let word = word.clone();
                ui::button(self.palette, (id, index), &word, false)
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
                    self.palette,
                    category.label(),
                    category.label(),
                    category == self.category,
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    if view.category != category {
                        view.category = category;
                        view.change_page(1, cx);
                    }
                }))
            }));
        let (body, next) = self.results_body(results, cx);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(format!("“{}”的搜索结果", results.keyword)),
            )
            .child(tabs)
            .child(self.filters.render(self.category, cx))
            .child(body)
            .when(results.page > 1 || next, |panel| {
                panel.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .py_2()
                        .when(results.page > 1, |row| {
                            row.child(
                                ui::button(self.palette, "previous-search-page", "上一页", false)
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        if let Some(results) = &view.results {
                                            view.change_page(results.page - 1, cx);
                                        }
                                    })),
                            )
                        })
                        .child(self.note(format!("第 {} 页", results.page)))
                        .when(next, |row| {
                            row.child(
                                ui::button(self.palette, "next-search-page", "下一页", false)
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        if let Some(results) = &view.results {
                                            view.change_page(results.page.saturating_add(1), cx);
                                        }
                                    })),
                            )
                        }),
                )
            })
    }

    fn results_body(&self, results: &Results, cx: &Context<Self>) -> (AnyElement, bool) {
        match &results.data {
            Load::Loading => (
                ui::notice(self.palette, "正在搜索…", None).into_any_element(),
                false,
            ),
            Load::Failed(error) => {
                let mut url = Url::parse("https://search.bilibili.com/all")
                    .expect("search page URL is valid");
                url.query_pairs_mut()
                    .append_pair("keyword", &results.keyword);
                let actions = div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap_2()
                    .when(matches!(error, RequestError::Retryable(_)), |row| {
                        row.child(
                            ui::button(self.palette, "retry-search", "重试", true).on_click(
                                cx.listener(|view, _, _, cx| {
                                    if let Some(results) = &view.results {
                                        view.change_page(results.page, cx);
                                    }
                                }),
                            ),
                        )
                    })
                    .child(
                        ui::button(self.palette, "open-search-web", "在浏览器中搜索", false)
                            .on_click(move |_, _, cx| cx.open_url(url.as_str())),
                    );
                (
                    ui::notice(self.palette, "搜索未完成", Some(&error.to_string()))
                        .child(actions)
                        .into_any_element(),
                    false,
                )
            }
            Load::Ready(page) => {
                let mut items = page
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| self.result_visible(item))
                    .peekable();
                let body =
                    if items.peek().is_none() {
                        ui::notice(self.palette, "暂无搜索结果", None)
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .when(
                                items
                                    .clone()
                                    .any(|(_, item)| matches!(item.target, LinkTarget::Video(_))),
                                |list| {
                                    list.child(div().flex().flex_wrap().gap_2().children(
                                        list_playback_buttons(
                                            self.palette,
                                            false,
                                            |view: &mut SearchView, action, _, cx| {
                                                view.play_results(action, cx)
                                            },
                                            cx,
                                        ),
                                    ))
                                },
                            )
                            .child(div().flex().flex_wrap().gap(px(self.grid.0)).children(
                                items.map(|(index, item)| self.result_row(index, item, cx)),
                            ))
                    };
                (body.into_any_element(), page.has_next)
            }
        }
    }

    fn result_row(&self, index: usize, item: &SearchItem, cx: &Context<Self>) -> impl IntoElement {
        let external = matches!(&item.target, LinkTarget::Page(url)
            if crate::PlaybackLink::from_url(url).is_none()
                && FavoriteFolderLink::from_url(url).is_none()
                && giligili::bilibili::article::ArticleSource::from_url(url).is_none()
                && SpaceLink::from_url(url).is_none()
                && giligili::bilibili::comments::Source::from_url(url).is_none());
        let width = self.grid.1;
        let stacked = width < 320.;
        let accent = self.palette.accent;
        let creator = VideoCreator::known(item.uid, item.author.as_deref().unwrap_or_default());
        let target = item.target.clone();
        let video = VideoCardMenu::from_link(&target, &item.title, item.cover.as_deref(), creator)
            .map(|video| {
                let target = target.clone();
                video.on_play(cx.listener(move |view, _, _, cx| {
                    view.open_result(index, &target, true, cx)
                }))
            });
        let element = div().id(("search-result", index))
            .w(px(width))
            .flex_none()
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_3()
            .p_2()
            .rounded_lg()
            .bg(rgb(self.palette.surface))
            .border_1()
            .border_color(rgb(self.palette.border))
            .when(stacked, |row| row.flex_col().items_start())
            .hover(move |row| row.border_color(rgb(accent)))
            .focus(move |row| row.border_color(rgb(accent)))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.open_result(index, &target, false, cx)
            }))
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
        VideoCardMenu::bind(element, video)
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
                            .checked(self.hint_visible(hint))
                            .on_click(cx.listener(move |view, checked: &bool, window, cx| {
                                view.toggle_hint(hint, *checked, window, cx);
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
                            .child(
                                ui::button(self.palette, "block-search-uid", "屏蔽", false)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.block_user(window, cx)
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .children(history.blocked.iter().map(|&uid| {
                                ui::button(
                                    self.palette,
                                    ("unblock-search-uid", uid.get()),
                                    &format!("{uid} ×"),
                                    false,
                                )
                                .min_h_8()
                                .aria_label(format!("解除对 UID {uid} 的屏蔽"))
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
