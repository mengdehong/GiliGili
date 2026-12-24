use super::*;

impl Browser {
    pub(super) fn mine_tools(self, current: Focus, key: &str) -> bool {
        let Focus::Tool(id) = current else {
            return false;
        };
        let tools = [BACK_TOOL, FORWARD_TOOL, SEARCH_TOOL, REFRESH_TOOL];
        let ordered: Vec<_> = tools
            .into_iter()
            .filter(|&id| match id {
                BACK_TOOL => self.can_travel(false),
                FORWARD_TOOL => self.can_travel(true),
                _ => true,
            })
            .collect();
        let position = ordered
            .iter()
            .position(|&tool| tool == id)
            .unwrap_or_default();
        match key {
            "ok" => self.select_tool(id),
            "left" | "shiftTab" => self.focus.set(if position > 0 {
                Focus::Tool(ordered[position - 1])
            } else {
                Focus::Rail(Primary::Mine)
            }),
            "right" | "tab" => self.focus.set(
                ordered
                    .get(position + 1)
                    .copied()
                    .map_or_else(|| self.mine_start(), Focus::Tool),
            ),
            "down" => self.focus.set(self.mine_start()),
            _ => return false,
        }
        true
    }

    pub(super) fn large_workspace(self) -> View {
        let ctx = self.shell.ui_ctx;
        let route = self.route;
        let inline = computed(move || self.inline_sections());
        view()
            .test_id("large-workspace")
            .flex_1()
            .child(self.workspace_toolbar(inline))
            .child(
                view()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .child(dynamic(move || self.rail(false)))
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .child(when(
                                move || {
                                    !inline.get() && route.with(|r| library::keyword(r).is_some())
                                },
                                move || library::bar(self, false),
                            ))
                            .child(when(
                                move || {
                                    route.with(|r| {
                                        r.tab().and_then(Primary::channel).is_none()
                                            && channels::controls(r).is_some()
                                    })
                                },
                                move || channels::bar(self),
                            ))
                            .child(when(
                                move || matches!(route.get(), Browse::Creator(_)),
                                move || self.creator.view(self),
                            ))
                            .child(when(
                                move || matches!(route.get(), Browse::Social(_)),
                                move || self.large_social_header(),
                            ))
                            .child(self.refresh_failure())
                            .child(
                                view()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .pr(move || px(ctx.get().overscan_padding().right))
                                    .pb(move || px(ctx.get().overscan_padding().bottom))
                                    .child(
                                        when(
                                            move || route.get() == Browse::Mine,
                                            move || self.mine(),
                                        )
                                        .otherwise(
                                            move || {
                                                swipe_from(self.shell, move |swipe, x| {
                                                    self.swipe(swipe, x)
                                                })
                                                .flex_1()
                                                .min_w_0()
                                                .min_h_0()
                                                .child(
                                                    when(
                                                        move || {
                                                            matches!(route.get(), Browse::Social(_))
                                                        },
                                                        move || self.large_social_body(),
                                                    )
                                                    .otherwise(move || self.grid(false, false)),
                                                )
                                            },
                                        ),
                                    ),
                            ),
                    ),
            )
    }

    fn history_arrow(self, forward: bool) -> View {
        let enabled = move || self.can_travel(forward);
        let (tool, glyph, name, id) = if forward {
            (FORWARD_TOOL, CHEVRON_RIGHT, "前进", "workspace-forward")
        } else {
            (BACK_TOOL, BACK, "后退", "workspace-back")
        };
        self.tool_icon(tool, glyph, name, id)
            .disabled(move || !enabled())
            .opacity(move || if enabled() { 1. } else { 0.33_f32 })
    }

    fn workspace_toolbar(self, inline: Memo<bool>) -> View {
        let ctx = self.shell.ui_ctx;
        let route = self.route;
        let compact = move || ctx.get().content_width() < 560.;
        let contextual = move || route.with(|r| self.local_tool(r).is_some());
        view()
            .test_id("workspace-toolbar")
            .w_full()
            .flex_none()
            .bg(rgb(tokens::CHROME))
            .pt(move || px(ctx.get().overscan_padding().top))
            .pl(move || px(ctx.get().overscan_padding().left + if compact() { 2. } else { 8. }))
            .pr(move || px(ctx.get().overscan_padding().right + if compact() { 2. } else { 8. }))
            .border_b_1()
            .border_color(rgb(tokens::BORDER))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .h(move || px(ctx.get().top_bar_height()))
                    .items_center()
                    .child(self.history_arrow(false))
                    .child(self.history_arrow(true))
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .justify_center()
                            .child(dynamic(move || {
                                let page = route.get();
                                let merged = inline.get();
                                untracked(|| match page {
                                    _ if page.tab().and_then(Primary::channel).is_some() => {
                                        channels::large_toolbar(self).into_element()
                                    }
                                    Browse::Home(_) | Browse::Channel(_) => {
                                        self.tab_strip(self.home_tabs).into_element()
                                    }
                                    Browse::Mine => self.large_mine_toolbar().into_element(),
                                    Browse::Social(_) => self.large_social_toolbar().into_element(),
                                    Browse::Search(_) => {
                                        filters::search_toolbar(self, self.search_tabs)
                                            .into_element()
                                    }
                                    _ if merged => view()
                                        .test_id("history-heading")
                                        .child(library::bar(self, true))
                                        .into_element(),
                                    _ => self.page_title().into_element(),
                                })
                            })),
                    )
                    .child(when(
                        move || self.shows_feed_button(ctx.get(), &route.get()),
                        move || {
                            self.toolbar_button(
                                FILTER,
                                "过滤",
                                move || self.focused(Focus::Tool(FEED_TOOL)),
                                move || self.shell.preferences.with(|p| p.feed.filters.active()),
                                move || self.select_tool(FEED_TOOL),
                            )
                            .test_id("feed-filter-open")
                        },
                    ))
                    .child(when(contextual, move || {
                        dynamic(move || match route.get() {
                            Browse::History(_) => self.history_tools(),
                            Browse::Live(..) => {
                                self.tool_icon(SEARCH_TOOL, FILTER, "直播分区", "areas-open")
                            }
                            _ => self.tool_icon(
                                SEARCH_TOOL,
                                FILTER,
                                "在当前栏目搜索",
                                "section-find",
                            ),
                        })
                    }))
                    .child(self.search_pill(
                        move || {
                            self.focused(Focus::Tool(if contextual() {
                                GLOBAL_TOOL
                            } else {
                                SEARCH_TOOL
                            }))
                        },
                        move || {
                            self.shell.note_touch_input();
                            self.search.set(true);
                        },
                    ))
                    .child(when(
                        move || !self.history.editing.get(),
                        move || self.tool_icon(REFRESH_TOOL, REFRESH, "刷新", "refresh"),
                    )),
            )
    }

    pub(super) fn local_tool(self, r: &Browse) -> Option<usize> {
        if matches!(r, Browse::History(_) | Browse::Live(..) | Browse::Social(_))
            || creator::searchable(r)
            || library::keyword(r).is_some()
        {
            Some(SEARCH_TOOL)
        } else {
            None
        }
    }
}
