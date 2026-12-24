use super::*;
use crate::kit::navigation as chrome;

impl Browser {
    pub(super) fn mine_tools(self, current: Focus, key: &str) -> bool {
        let Focus::Tool(id) = current else {
            return false;
        };
        let tools = [
            BACK_TOOL,
            FORWARD_TOOL,
            SEARCH_TOOL,
            REFRESH_TOOL,
            RECORD_TOOL,
        ];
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
        let header = computed(move || {
            if ctx.get().is_tablet() && route.get() == Browse::Home(Home::Anime) {
                return GridHeader::Anime;
            }
            self.revision.get();
            if self.count.get() > 0 && self.rows.with(|rows| rows.related.is_some()) {
                GridHeader::Related
            } else {
                GridHeader::None
            }
        });
        let favorites = move || route.with(|r| library::favorites::active(ctx.get(), r));
        let wide = move || library::favorites::width(ctx.get()) > 0.;
        let content =
            view()
                .flex_1()
                .min_w_0()
                .child(when(
                    move || matches!(route.get(), Browse::Search(_)),
                    move || filters::search_toolbar(self, self.search_tabs),
                ))
                .child(when(favorites, move || self.favorites.bar(self)))
                .child(when(
                    move || !favorites() && route.with(|r| library::keyword(r).is_some()),
                    move || library::large_bar(self),
                ))
                .child(self.sections.bar(self))
                .child(when(
                    move || matches!(route.get(), Browse::Creator(_)),
                    move || {
                        dynamic(move || {
                            if self.route.with(mine::space::own) {
                                self.space.header(self)
                            } else {
                                self.creator.view(self)
                            }
                        })
                    },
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
                            when(move || route.get() == Browse::Mine, move || self.mine())
                                .otherwise(move || {
                                    swipe_from(self.shell, move |swipe, x| self.swipe(swipe, x))
                                        .flex_1()
                                        .min_w_0()
                                        .min_h_0()
                                        .child(
                                            when(
                                                move || matches!(route.get(), Browse::Social(_)),
                                                move || self.large_social_body(),
                                            )
                                            .otherwise(move || {
                                                dynamic(move || {
                                                    if let Some((uid, section)) =
                                                        route.with(mine::space::account)
                                                    {
                                                        return untracked(|| {
                                                            self.space.account(self, uid, section)
                                                        });
                                                    }
                                                    self.grid_with_header(
                                                        route.with(social::directory),
                                                        route.with(social::posts),
                                                        header.get(),
                                                    )
                                                })
                                            }),
                                        )
                                }),
                        )
                        .child(self.grid_width.overlay(self)),
                );
        let content = view()
            .flex_row()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(when(
                move || favorites() && wide(),
                move || self.favorites.view(self),
            ))
            .child(content)
            .child(when(
                move || favorites() && !wide() && self.favorites.expanded.get(),
                move || self.favorites.view(self),
            ));
        chrome::workspace(self.workspace_toolbar(), self.browse_rail(), content)
            .test_id("large-workspace")
    }

    fn history_arrow(self, forward: bool) -> View {
        let (tool, id) = if forward {
            (FORWARD_TOOL, "workspace-forward")
        } else {
            (BACK_TOOL, "workspace-back")
        };
        chrome::history_button(
            self.shell.ui_ctx,
            forward,
            move || self.can_travel(forward),
            move || self.focused(Focus::Tool(tool)),
            move || {
                self.shell.note_touch_input();
                self.select_tool(tool);
            },
        )
        .test_id(id)
    }

    fn workspace_toolbar(self) -> View {
        let ctx = self.shell.ui_ctx;
        let route = self.route;
        let contextual = move || route.with(|r| self.local_tool(r).is_some());
        let tabs = dynamic(move || {
            let page = route.get();
            let library = self.mine_primary(&page).is_some() && !self.history.editing.get();
            untracked(|| match page {
                _ if page.tab().and_then(Primary::channel).is_some() => {
                    channels::large_toolbar(self).into_element()
                }
                Browse::Home(_) | Browse::Channel(_) => {
                    self.tab_strip(self.home_tabs).into_element()
                }
                Browse::Mine => self.large_mine_toolbar().into_element(),
                Browse::Social(_) => self.large_social_toolbar().into_element(),
                Browse::Search(query) => crate::kit::search::query_field(
                    ctx,
                    query.term,
                    "search-open",
                    move || self.focused(Focus::Tool(SEARCH_TOOL)),
                    move || {
                        self.shell.note_touch_input();
                        self.search.set(true)
                    },
                )
                .into_element(),
                _ if library => self
                    .large_mine_toolbar()
                    .test_id("history-heading")
                    .into_element(),
                _ => self.page_title().into_element(),
            })
        });
        let actions = chrome::actions()
            .child(when(
                move || contextual() && !route.with(social::topics),
                move || {
                    dynamic(move || match route.get() {
                        Browse::History(_) => self.history_tools(),
                        route if channels::rank_queue(&route) => {
                            self.tool_icon(SEARCH_TOOL, PLAY, "播放全部", "play-list")
                        }
                        Browse::Social(_) => crate::kit::controls::pill_button(
                            ctx,
                            None,
                            "#",
                            move || self.focused(Focus::Tool(SEARCH_TOOL)),
                            || false,
                            move || {
                                self.shell.note_touch_input();
                                self.search_topics("");
                            },
                        )
                        .test_id("social-topics")
                        .label("话题广场")
                        .tooltip(crate::kit::controls::icon_hint("话题广场")),
                        Browse::Live(..) => {
                            self.tool_icon(SEARCH_TOOL, FILTER, "直播分区", "areas-open")
                        }
                        _ => self.tool_icon(SEARCH_TOOL, FILTER, "在当前栏目搜索", "section-find"),
                    })
                },
            ))
            .child(when(
                move || !matches!(route.get(), Browse::Search(_)),
                move || {
                    crate::kit::search::search_trigger(
                        ctx,
                        move || {
                            self.focused(Focus::Tool(if contextual() {
                                GLOBAL_TOOL
                            } else {
                                SEARCH_TOOL
                            }))
                        },
                        move || {
                            self.shell.note_touch_input();
                            self.search.set(true)
                        },
                    )
                },
            ))
            .child(when(
                move || !self.history.editing.get(),
                move || self.tool_icon(REFRESH_TOOL, REFRESH, "刷新", "refresh"),
            ))
            .child(when(
                move || route.with(|r| self.shows_recording(ctx.get(), r)),
                move || {
                    dynamic(move || {
                        let mode = self.shell.preferences.with(|prefs| prefs.history_mode);
                        let focused = move || self.focused(Focus::Tool(RECORD_TOOL));
                        let press = move || {
                            self.shell.note_touch_input();
                            self.select_tool(RECORD_TOOL);
                        };
                        if mode == mobile_client::preferences::HistoryMode::Remember {
                            chrome::toolbar_button(
                                ctx,
                                EYE,
                                "本机观看和搜索记录",
                                focused,
                                || false,
                                press,
                            )
                        } else if ctx.get().content_width() >= 840. {
                            crate::kit::pill_button(
                                ctx,
                                Some(HIDDEN),
                                mode.label(),
                                focused,
                                || true,
                                press,
                            )
                        } else {
                            chrome::toolbar_button(
                                ctx,
                                HIDDEN,
                                mode.label(),
                                focused,
                                || true,
                                press,
                            )
                        }
                        .test_id("recording-mode")
                    })
                },
            ));
        let travel = chrome::actions()
            .child(self.history_arrow(false))
            .child(self.history_arrow(true));
        chrome::toolbar_at(
            ctx,
            move || !matches!(route.get(), Browse::Search(_)),
            travel,
            tabs,
            actions,
        )
        .test_id("workspace-toolbar")
    }

    pub(super) fn shows_recording(self, ctx: UiContext, r: &Browse) -> bool {
        self.local_tool(r).is_none() || ctx.content_width() >= 640.
    }

    pub(super) fn local_tool(self, r: &Browse) -> Option<usize> {
        if matches!(r, Browse::History(_) | Browse::Live(..) | Browse::Social(_))
            || channels::rank_queue(r)
            || creator::searchable(r)
            || (library::keyword(r).is_some()
                && !library::favorites::active(self.shell.policy_untracked(), r))
        {
            Some(SEARCH_TOOL)
        } else {
            None
        }
    }
}
