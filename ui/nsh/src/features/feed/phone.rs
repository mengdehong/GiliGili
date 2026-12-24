use super::*;

impl Browser {
    pub(super) fn phone_workspace(self) -> View {
        let b = self;
        let shell = self.shell;
        let route = self.route;
        let ctx = shell.ui_ctx;
        let in_chart = computed(move || route.with(chart));
        view()
            .flex_1()
            .child(
                view()
                    .flex_1()
                    .min_h_0()
                    .flex_row()
                    .child(when(
                        move || !b.geometry.get().bottom && !in_chart.get(),
                        move || dynamic(move || b.rail(false)),
                    ))
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .flex_col()
                            .pt(move || {
                                px(if route.get() == Browse::Mine {
                                    ctx.get().overscan_padding().top
                                } else {
                                    0.
                                })
                            })
                            .child(when(
                                move || route.get() != Browse::Mine && !in_chart.get(),
                                move || {
                                    when(
                                        move || route.with(Tab::of).is_some(),
                                        move || b.phone_header(false),
                                    )
                                    .otherwise(move || {
                                        when(
                                            move || route.with(social::phone_index).is_some(),
                                            move || b.phone_header(true),
                                        )
                                        .otherwise(move || b.phone_subpage_bar())
                                    })
                                },
                            ))
                            .child(when(in_chart, move || b.chart_header()))
                            .child(when(
                                move || route.with(|r| library::keyword(r).is_some()),
                                move || library::bar(b, false),
                            ))
                            .child(when(
                                move || {
                                    !in_chart.get()
                                        && route.with(|r| channels::controls(r).is_some())
                                },
                                move || channels::bar(b),
                            ))
                            .child(when(
                                move || matches!(route.get(), Browse::Creator(_)),
                                move || b.creator.view(b),
                            ))
                            .child(when(
                                move || {
                                    route.with(|r| {
                                        matches!(r, Browse::Social(_)) && social::topic(r)
                                    })
                                },
                                move || b.social.view(b, false),
                            ))
                            .child(b.refresh_failure())
                            .child(when(
                                move || route.with(social::timeline),
                                move || b.following.strip(b),
                            ))
                            .child(
                                view()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .pl(move || {
                                        if b.geometry.get().bottom || in_chart.get() {
                                            px(ctx.get().overscan_padding().left)
                                        } else {
                                            px(0.)
                                        }
                                    })
                                    .pr(move || px(ctx.get().overscan_padding().right))
                                    .pb(move || {
                                        if b.geometry.get().bottom {
                                            px(0.)
                                        } else {
                                            px(ctx.get().overscan_padding().bottom)
                                        }
                                    })
                                    .child(
                                        when(move || route.get() == Browse::Mine, move || b.mine())
                                            .otherwise(move || {
                                                swipe_from(shell, move |swipe, x| b.swipe(swipe, x))
                                                    .flex_1()
                                                    .min_w_0()
                                                    .min_h_0()
                                                    .child(
                                                        when(
                                                            move || route.with(social::directory),
                                                            move || b.grid(true, false),
                                                        )
                                                        .otherwise(move || {
                                                            when(
                                                                move || route.with(social::posts),
                                                                move || b.grid(false, true),
                                                            )
                                                            .otherwise(move || b.grid(false, false))
                                                        }),
                                                    )
                                            }),
                                    ),
                            ),
                    ),
            )
            .child(when(
                move || b.geometry.get().bottom,
                move || dynamic(move || b.rail(true)),
            ))
    }
    fn phone_header(self, social: bool) -> View {
        let ctx = self.shell.ui_ctx;
        let live = move || matches!(self.route.get(), Browse::Live(..));
        let private = move || !self.shell.preferences.with(|prefs| prefs.remember());
        view()
            .w_full()
            .flex_none()
            .bg(rgb(tokens::CHROME))
            .border_b_1()
            .border_color(tokens::hairline())
            .pt(move || px(ctx.get().overscan_padding().top))
            .pl(move || px(self.left_inset()))
            .pr(move || px(ctx.get().overscan_padding().right))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .h(px(48.))
                    .child(self.phone_tabs(social))
                    .child(crate::kit::search::search_trigger(
                        ctx,
                        move || self.focused(Focus::Tool(SEARCH_TOOL)),
                        move || {
                            self.shell.note_touch_input();
                            self.select_tool(SEARCH_TOOL);
                        },
                    )),
            )
            .child(when(
                move || !social && (live() || private()),
                move || {
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(tokens::space::MD))
                        .px(px(tokens::space::SM))
                        .pb(px(tokens::space::XS))
                        .child(when(live, move || {
                            crate::kit::controls::pill_button(
                                ctx,
                                Some(FILTER),
                                move || match self.route.get() {
                                    Browse::Live(
                                        mobile_client::live::Browse::Area { .. },
                                        name,
                                    ) => name.chars().take(10).collect::<String>(),
                                    _ => "直播分区".to_owned(),
                                },
                                move || self.focused(Focus::Tool(AREAS_TOOL)),
                                || false,
                                move || {
                                    self.shell.note_touch_input();
                                    self.select_tool(AREAS_TOOL);
                                },
                            )
                            .test_id("areas-open")
                        }))
                        .child(when(private, move || {
                            text(move || self.shell.preferences.with(|p| p.history_mode.label()))
                                .text_color(rgb(tokens::status::WARNING))
                                .text_size(px(13.))
                        }))
                },
            ))
    }

    fn phone_subpage_bar(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .flex_none()
            .bg(rgb(tokens::CHROME))
            .pt(move || px(ctx.get().overscan_padding().top))
            .pl(move || px(self.left_inset() + 4.))
            .pr(move || px(ctx.get().overscan_padding().right + 4.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .h(move || px(ctx.get().top_bar_height()))
                    .child(
                        when(
                            move || matches!(self.route.get(), Browse::Search(_)),
                            move || filters::search_toolbar(self, self.search_tabs),
                        )
                        .otherwise(move || {
                            view()
                                .flex_row()
                                .flex_1()
                                .items_center()
                                .child(self.tool_icon(BACK_TOOL, BACK, "返回", "browse-back"))
                                .child(self.page_title())
                                .child(
                                    when(
                                        move || matches!(self.route.get(), Browse::History(_)),
                                        move || self.history_tools(),
                                    )
                                    .otherwise(move || {
                                        self.tool_icon(SEARCH_TOOL, SEARCH, "搜索", "search-open")
                                    }),
                                )
                        }),
                    ),
            )
    }
}
