use super::*;
use crate::kit::navigation as chrome;

#[derive(Clone, Copy, PartialEq, Eq)]
enum LargeContentKind {
    SpaceAccount(std::num::NonZeroU64, nsh_client::creator::Section),
    Grid {
        directory: bool,
        posts: bool,
        header: GridHeader,
    },
}

impl Browser {
    pub(super) fn large_workspace(self) -> View {
        let ctx = self.shell.ui_ctx;
        let route = self.route;
        let header = computed(move || {
            if ctx.get().is_tv() && route.get() == Browse::Home(Home::Recommended) {
                return GridHeader::ContinueWatching;
            }
            if route.get() == Browse::Home(Home::Anime) {
                return GridHeader::Anime;
            }
            if route.get() == Browse::Home(Home::Film) {
                return GridHeader::Film;
            }
            if matches!(route.get(), Browse::Live(nsh_client::live::Browse::Hot, _)) {
                return GridHeader::Live;
            }
            self.revision.get();
            if self.count.get() > 0 && self.rows.with(|rows| rows.related.is_some()) {
                GridHeader::Related
            } else {
                GridHeader::None
            }
        });
        let content_kind = computed(move || {
            if let Some((uid, section)) = route.with(mine::space::account) {
                LargeContentKind::SpaceAccount(uid, section)
            } else {
                LargeContentKind::Grid {
                    directory: route.with(social::directory)
                        || (ctx.get().is_tablet() && route.with(filters::users)),
                    posts: route.with(social::posts),
                    header: header.get(),
                }
            }
        });
        let favorites = move || route.with(|r| library::favorites::active(ctx.get(), r));
        let wide = move || library::favorites::width(ctx.get()) > 0.;
        let content =
            view()
                .map(crate::kit::transition::changes_when(
                    ctx,
                    move || route.get(),
                    |old, new| {
                        if let Some(delta) = subpage_slide(old, new) {
                            return Some(delta);
                        }
                        match (old, new) {
                            (Browse::Creator(a), Browse::Creator(b))
                                if a.mine == b.mine && a.at.uid == b.at.uid =>
                            {
                                None
                            }
                            (_, Browse::Creator(_)) => Some(12.),
                            (Browse::Creator(_), _) => Some(-10.),
                            _ => None,
                        }
                    },
                ))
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
                        when(
                            move || self.route.with(mine::space::own),
                            move || self.space.header(self),
                        )
                        .otherwise(move || self.creator.view(self))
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
                                                dynamic(move || match content_kind.get() {
                                                    LargeContentKind::SpaceAccount(
                                                        uid,
                                                        section,
                                                    ) => untracked(|| {
                                                        self.space.account(self, uid, section)
                                                    }),
                                                    LargeContentKind::Grid {
                                                        directory,
                                                        posts,
                                                        header,
                                                    } => self
                                                        .grid_with_header(directory, posts, header),
                                                })
                                            }),
                                        )
                                }),
                        )
                        .child(self.grid_width.overlay(self)),
                )
                .pb(move || px(ctx.get().overscan_padding().bottom))
                .child(self.detail.audio_strip(self.shell));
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
        let toolbar = self.workspace_toolbar();
        chrome::workspace(toolbar, self.browse_rail(), content).test_id("large-workspace")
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
                Browse::Live(nsh_client::live::Browse::Following, _)
                | Browse::Channel(Channel::Following(_)) => self.page_title().into_element(),
                Browse::Live(..) => channels::large_toolbar(self).into_element(),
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
                        Browse::Social(ref query) if !self.shell.tv => {
                            let is_feed = matches!(
                                query.stream,
                                nsh_client::social::Stream::Timeline(_)
                                    | nsh_client::social::Stream::Following(_)
                            );
                            chrome::actions()
                                .child(self.tool_icon(
                                    SEARCH_TOOL,
                                    SOCIAL,
                                    "话题广场",
                                    "social-topics",
                                ))
                                .child((is_feed && self.shell.caps.secure_storage).then(
                                    move || {
                                        chrome::toolbar_button(
                                            ctx,
                                            COMPOSE,
                                            "发布动态",
                                            || false,
                                            || false,
                                            move || {
                                                self.shell.note_touch_input();
                                                self.social.open_compose(self, None);
                                            },
                                        )
                                        .test_id("social-compose")
                                    },
                                ))
                        }
                        Browse::Social(_) => view(),
                        Browse::Live(..) if ctx.get().is_tablet() => {
                            self.tool_icon(SEARCH_TOOL, LOG_IN, "打开直播间", "live-open")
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
                        if mode == nsh_client::preferences::HistoryMode::Remember {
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
        if matches!(r, Browse::History(_))
            || (!self.shell.tv && matches!(r, Browse::Social(_)))
            || (matches!(r, Browse::Live(..)) && self.shell.policy_untracked().is_tablet())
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
