use gpui_kit::{
    AnyElement, Context, Div, Entity, FontWeight, IntoElement, SharedString, Window,
    assets::IconName,
    base::Button as BaseButton,
    component::{
        Icon, Sizable, Size,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        input::Input,
    },
    div,
    prelude::*,
    px, rems, rgb, transparent_black,
};

use app_core::{
    links::LinkTarget,
    search::{Category, SearchItem, SearchVideo},
};

use ui_core::{content_links::NativePageLink, network::Priority};

use ui_kit::{
    gallery::{CardMenu, VideoCardMenu, VideoCreator, VideoTile},
    ui::{
        self,
        browse::{BrowseSections, StripPlacement, sub_tab, sub_tab_bar, sub_tab_row},
        grid::selection_outline,
    },
};

use super::{
    BrowseHints, Results, ResultsState, SearchAccount, SearchView, cards::ResultCard,
    filters::SearchFilters, hints::BrowseHint,
};

const EMPTY_RESULTS_HEIGHT: f32 = 192.;

impl Render for SearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = ui::scale(window);
        let inset = self.layout.inset;
        let width = self.layout.width;
        let center_content = |content: Div| content.w(width).max_w_full().mx_auto();
        let feedback = self.notice.as_ref().map(|notice| {
            div()
                .flex_none()
                .bg(self.palette.surface_fill())
                .border_b_1()
                .border_color(self.palette.panel_border())
                .px(inset)
                .py_2()
                .child(center_content(self.note(notice.clone())))
        });
        let sections = BrowseSections::new().leading(self.suggestion_panel(cx));
        let (header, body) = match &self.results {
            Some(results) => {
                (Some(self.results_header(window, cx)), self.results_body(results, window, cx))
            }
            None => (None, self.home_panel(f32::from(width) / scale, cx)),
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
            .children(header.map(|header| div().flex_none().px(inset).child(center_content(header))))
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
                    width,
                    None,
                    ui::browse::scroll_top_button("search-scroll-top")
                        .on_click(cx.listener(|view, _, _, cx| view.scroll_to_top(cx))),
                    cx,
                ))
            })
    }
}

impl SearchView {
    pub fn toolbar_input(&self, view: &Entity<Self>, scale: f32, window: &Window) -> Input {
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
                                        view.change_history(|store| store.clear_search_history(), cx);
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
                                .h(ui::rem(26.))
                                .rounded_full()
                                .border_1()
                                .border_color(transparent_black())
                                .bg(self.palette.subtle_fill())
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
                                                .max_w(ui::rem(204.))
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
                                            ButtonCustomVariant::new(cx).hover_foreground(accent.into()),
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
        let side_by_side = width >= 770. && hot.is_some() && discovery.is_some();
        let hot_columns = if width >= 490. { 2 } else { 1 };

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
                        .child(self.hint_body(hint, |words| self.word_buttons("搜索发现", words, cx)))
                })),
        )
    }

    fn hint_body(&self, hint: &BrowseHint<Vec<String>>, content: impl FnOnce(&[String]) -> Div) -> Div {
        match hint {
            BrowseHint::Ready(words)
            | BrowseHint::Loading { snapshot: Some(words), .. }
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
            ui::page::ranked_row(("hot-search", index), index + 1, word.clone(), self.palette).on_click(
                cx.listener(move |view, _, window, cx| {
                    view.search_text(&word, window, cx);
                }),
            )
        })
    }

    fn suggestion_panel(&self, cx: &Context<Self>) -> Option<Div> {
        let suggestions = &self.suggestions;
        if suggestions.words.is_empty() && suggestions.uid.is_none() {
            return None;
        }
        let words = self.word_buttons("suggestions", &suggestions.words, cx);
        let uid_button = suggestions.uid.map(|uid| {
            ui::soft_pill("open-uid", format!("UID {uid}"), self.palette)
                .flex_row_reverse()
                .gap_1()
                .child(Icon::new(IconName::User).size(ui::rem(14.)))
                .accessibility_label(format!("打开 UID {uid} 的个人主页"))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.open_target(
                        LinkTarget::Page(LinkTarget::user_home(uid)),
                        None,
                        None,
                        false,
                        cx,
                    );
                }))
        });
        Some(self.panel().child(title("搜索联想")).child(words.children(uid_button)))
    }

    fn word_buttons(&self, id: &'static str, words: &[String], cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(words.iter().enumerate().map(|(index, word)| {
                let word = word.clone();
                ui::soft_pill((id, index), word.clone(), self.palette)
                    .max_w(ui::rem(260.))
                    .overflow_hidden()
                    .on_click(
                        cx.listener(move |view, _, window, cx| view.search_text(&word, window, cx)),
                    )
            }))
    }

    fn results_header(&self, window: &Window, cx: &Context<Self>) -> Div {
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
            StripPlacement::Standalone,
        );
        let header = if SearchFilters::available(self.category) {
            let controls = self.filters.render(self.category, self.palette, cx);
            let rem = window.rem_size();
            if self.layout.width >= self.filters.inline_width(self.category).to_pixels(rem) {
                let leading = sub_tab_row()
                    .flex_none()
                    .child(div().w(SearchFilters::TAB_WIDTH).child(tabs))
                    .child(
                        div()
                            .h(rems(1.))
                            .w(px(1.))
                            .bg(self.palette.panel_border().opacity(0.65)),
                    );
                div().child(controls.leading_filter(leading))
            } else {
                div().flex().flex_col().gap_2().child(tabs).child(controls)
            }
        } else {
            div().child(tabs)
        };
        BrowseSections::tabbed(header, self.palette).render()
    }

    fn results_body(&self, results: &Results, window: &Window, cx: &Context<Self>) -> Div {
        match &results.state {
            ResultsState::InvalidFilters(_) => {
                if let Some(spec) = results_error_spec(&results.state) {
                    return self.results_error(results, spec, cx);
                }
            }
            ResultsState::Failed { .. } if results.ready.items.is_empty() => {
                if let Some(spec) = results_error_spec(&results.state) {
                    return self.results_error(results, spec, cx);
                }
            }
            _ => {}
        }
        let interactive = results.key.account == SearchAccount::current(cx);
        let empty = results.ready.visible_items(self.visibility()).next().is_none();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .when(!empty, |body| body.child(self.results_grid(results, interactive, window, cx)))
            .when(empty && matches!(results.state, ResultsState::End), |body| {
                body.child(ui::notice(self.palette, "暂无搜索结果", None))
            })
            .child(self.results_footer(&results.state, empty, cx))
    }

    fn results_footer(&self, state: &ResultsState, empty: bool, cx: &Context<Self>) -> Div {
        let footer = ui::browse::pagination_footer(self.palette);
        let loading = || {
            if self.embedded_player_visible {
                ui::append_loading(cx)
            } else {
                ui::append_loading_retained(cx)
            }
        };
        match state {
            ResultsState::Paused(_) => footer.child(
                ui::button("resume-search-page", "使用当前身份继续搜索", false)
                    .on_click(cx.listener(|view, _, _, cx| view.resume_page(cx))),
            ),
            ResultsState::Loading { delay, .. } if empty => footer
                .min_h(ui::rem(EMPTY_RESULTS_HEIGHT))
                .when(delay.is_none(), |footer| footer.child(loading())),
            ResultsState::Loading { delay: None, .. } => footer.child(loading()),
            ResultsState::Failed { error, .. } => {
                let footer = footer.child(self.note(format!("加载失败 · {error}")));
                match ui::request_notice_spec("加载失败", error).action {
                    ui::RequestNoticeAction::SignIn => {
                        footer.child(ui::open_accounts_button("sign-in-search-page", false))
                    }
                    ui::RequestNoticeAction::Retry => footer.child(
                        ui::button("retry-search-page", "点击重试", false)
                            .on_click(cx.listener(|view, _, _, cx| view.retry_failed_page(cx))),
                    ),
                    ui::RequestNoticeAction::None => footer,
                }
            }
            ResultsState::End if !empty => footer.child("— 已显示全部结果 —"),
            _ => footer,
        }
    }

    fn retry_failed_page(&mut self, cx: &mut Context<Self>) {
        let Some(Results { key, state: ResultsState::Failed { page, error }, .. }) = &self.results
        else {
            return;
        };
        if key.account != SearchAccount::current(cx) {
            return;
        }
        if error.can_retry() {
            self.retry_page(cx);
        } else if ui::can_retry_request(error) {
            let page = *page;
            self.load_page(page, Priority::Interactive, cx);
        }
    }

    fn results_error(
        &self,
        results: &Results,
        spec: ui::RequestNoticeSpec,
        cx: &Context<Self>,
    ) -> Div {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("keyword", &results.key.keyword)
            .finish();
        let url = format!("https://search.bilibili.com/all?{query}");
        let actions = div()
            .flex()
            .flex_wrap()
            .justify_center()
            .gap_2()
            .when(spec.action == ui::RequestNoticeAction::Retry, |row| {
                row.child(
                    ui::button("retry-search", "点击重试", true)
                        .on_click(cx.listener(|view, _, _, cx| view.retry_failed_page(cx))),
                )
            })
            .when(spec.action == ui::RequestNoticeAction::SignIn, |row| {
                row.child(ui::open_accounts_button("sign-in-search", true))
            })
            .child(
                ui::button("open-search-web", "在浏览器中搜索", false)
                    .on_click(move |_, _, cx| cx.open_url(url.as_str())),
            );
        ui::status(self.palette, spec.state, &spec.title, spec.message.as_deref()).child(actions)
    }

    pub(super) fn video_menu(
        index: usize,
        item: &SearchItem,
        video: &SearchVideo,
        cx: &Context<Self>,
    ) -> Option<VideoCardMenu> {
        let target = item.target.clone();
        let creator = VideoCreator::known(item.uid, video.author.as_deref().unwrap_or_default());
        let menu = VideoCardMenu::from_link(&target, &item.title, item.cover.as_deref(), creator)?;
        Some(
            menu.metrics(video.duration, video.views, None)
                .on_window(cx.listener({
                    let target = target.clone();
                    move |view, mode, _, cx| view.open_result(index, &target, false, Some(*mode), cx)
                }))
                .on_play(
                    cx.listener(move |view, _, _, cx| view.open_result(index, &target, true, None, cx)),
                ),
        )
    }

    pub(super) fn video_result(
        &self,
        result: ResultCard<'_>,
        video: &SearchVideo,
        tile: VideoTile,
        background: Div,
        cx: &Context<Self>,
    ) -> AnyElement {
        let ResultCard { index, item, keyword, ref focus, selected } = result;
        let palette = self.palette;
        let menu = focus.as_ref().and_then(|_| Self::video_menu(index, item, video, cx));
        let cover = tile.cover(item.cover.as_deref(), None, video.duration);
        let later = menu
            .as_ref()
            .map(|video| video.later(cx).overlay(tile.scale).selected(selected));
        let menu = menu.map(VideoCardMenu::menu);
        let metadata = tile.video_metadata(
            palette,
            video.author.clone().unwrap_or_default(),
            video.views,
            video.published,
            menu.as_ref(),
        );
        let card = tile
            .card(
                div().id(("search-video", index)),
                palette,
                background,
                cover,
                self.highlighted_title(&item.title, keyword),
                metadata,
            )
            .children(later)
            .when(selected, |card| card.child(selection_outline(palette)));
        let card = self.open_card(card, result, cx);
        match menu {
            Some(menu) => menu.bind(card),
            None => card.into_any_element(),
        }
    }

    pub(super) fn result_row(
        &self,
        result: ResultCard<'_>,
        subtitle: &str,
        scale: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let ResultCard { index, item, keyword, ref focus, selected } = result;
        let external = matches!(&item.target, LinkTarget::Page(url)
            if NativePageLink::from_url(url).is_none());
        let width = self.layout.grid.width;
        let stacked = width < 320. * scale;
        let accent = self.palette.accent;
        let element = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap_3()
            .p_2()
            .rounded_lg()
            .bg(self.palette.surface_fill())
            .border_1()
            .border_color(if selected {
                rgb(accent)
            } else {
                self.palette.panel_border()
            })
            .when(stacked, |row| row.flex_col().items_start())
            .children(item.cover.as_ref().map(|cover| {
                div()
                    .flex_none()
                    .when(stacked, |cover| cover.w_full().h(px((width * 9. / 16.).min(160. * scale))))
                    .when(!stacked, |cover| cover.w(ui::rem(108.)).h(ui::rem(64.)))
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
            .when(!subtitle.is_empty(), |row| row.aria_description(subtitle.to_owned()));
        let menu = focus
            .as_ref()
            .and_then(|_| CardMenu::managed(None, Some(&item.target), None));
        let card = self.open_card(card, result, cx);
        match menu {
            Some(menu) => menu.attach(card.pr(ui::rem(26.))),
            None => card.into_any_element(),
        }
    }

    fn panel(&self) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(self.palette.panel_border())
            .bg(self.palette.surface_fill())
    }

    fn note(&self, label: impl Into<SharedString>) -> Div {
        ui::caption(self.palette).text_sm().child(label.into())
    }
}

fn results_error_spec(state: &ResultsState) -> Option<ui::RequestNoticeSpec> {
    match state {
        ResultsState::InvalidFilters(message) => Some(ui::RequestNoticeSpec {
            state: ui::Notice::Error,
            title: "请检查筛选条件".into(),
            message: Some((*message).to_owned()),
            action: ui::RequestNoticeAction::None,
        }),
        ResultsState::Failed { error, .. } => Some(ui::request_notice_spec("加载失败", error)),
        _ => None,
    }
}

fn title(label: &'static str) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(label)
}

#[cfg(test)]
mod tests {
    use super::results_error_spec;
    use crate::ResultsState;
    use app_core::RequestError;
    use std::num::NonZeroU32;
    use ui_kit::ui::{Notice, RequestNoticeAction};

    #[test]
    fn search_error_spec_handles_sign_in_risk_control_retryable_and_filters() {
        let sign_in = results_error_spec(&ResultsState::Failed {
            page: NonZeroU32::MIN,
            error: RequestError::SignIn("请登录主账号。".into()),
        })
        .expect("sign-in spec");
        assert_eq!(sign_in.state, Notice::SignIn);
        assert_eq!(sign_in.action, RequestNoticeAction::SignIn);

        let risk = results_error_spec(&ResultsState::Failed {
            page: NonZeroU32::MIN,
            error: RequestError::RiskControl,
        })
        .expect("risk-control spec");
        assert_eq!(risk.state, Notice::Error);
        assert_eq!(risk.action, RequestNoticeAction::Retry);

        let retryable = results_error_spec(&ResultsState::Failed {
            page: NonZeroU32::MIN,
            error: RequestError::Retryable("网络超时".into()),
        })
        .expect("retryable spec");
        assert_eq!(retryable.state, Notice::Error);
        assert_eq!(retryable.action, RequestNoticeAction::Retry);

        let invalid =
            results_error_spec(&ResultsState::InvalidFilters("时间范围无效")).expect("filter spec");
        assert_eq!(invalid.state, Notice::Error);
        assert_eq!(invalid.title, "请检查筛选条件");
        assert_eq!(invalid.message.as_deref(), Some("时间范围无效"));
        assert_eq!(invalid.action, RequestNoticeAction::None);
    }
}
