use super::*;

impl Browser {
    pub(in crate::features::feed) fn large_social_toolbar(self) -> View {
        if self.shell.tv {
            return view()
                .flex_1()
                .min_w_0()
                .items_center()
                .test_id("social-header")
                .child(self.page_title());
        }
        if let Browse::Social(Query {
            stream: Stream::Topics(term),
            ..
        }) = self.route.get_untracked()
        {
            return crate::kit::search::query_field(
                self.shell.ui_ctx,
                if term.is_empty() {
                    "搜索话题".into()
                } else {
                    term
                },
                "topic-search",
                move || self.focused(Focus::Tool(SEARCH_TOOL)),
                move || self.select_tool(FIND_TOOL),
            )
            .test_id("social-header");
        }
        if self.route.with_untracked(topic) {
            return view()
                .flex_1()
                .min_w_0()
                .items_center()
                .child(self.page_title());
        }
        view()
            .flex_1()
            .min_w_0()
            .flex_row()
            .items_center()
            .justify_center()
            .test_id("social-header")
            .child(self.home_tabs.view(
                self.shell.ui_ctx,
                move || {
                    let Browse::Social(q) = self.route.get() else {
                        return vec![];
                    };
                    self.revision.get();
                    let order = self.rows.with(|r| r.order.clone()).unwrap_or_default();
                    tabs(&q, &order, self.shell.caps.secure_storage)
                        .0
                        .into_iter()
                        .take(FeedTab::TABS.len())
                        .enumerate()
                        .map(|(i, button)| ui_nsh_widgets::dynamics::category(i, button.label))
                        .collect()
                },
                move || {
                    self.revision.get();
                    if let Browse::Social(q) = self.route.get() {
                        controls(self, &q).0
                    } else {
                        0
                    }
                },
                move || match self.focus.get() {
                    Focus::Filter(i) => Some(i),
                    _ => None,
                },
                self.grid_tab_press(
                    move || {
                        self.route.with_untracked(|route| match route {
                            Browse::Social(q) if matches!(q.stream, Stream::Timeline(_)) => {
                                controls(self, q).0
                            }
                            _ => usize::MAX,
                        })
                    },
                    move |i| activate(self, i),
                ),
            ))
    }
    pub(in crate::features::feed) fn large_social_header(self) -> View {
        let ctx = self.shell.ui_ctx;
        let bar = crate::kit::navigation::SectionBar::new(self.shell);
        view().w_full().flex_none().child(
            when(
                move || self.route.with(timeline),
                move || {
                    view()
                        .w_full()
                        .when(!self.shell.tv, |v| {
                            v.px(move || {
                                let geo = self.geometry.get();
                                let inset = if geo.columns > 1 {
                                    geo.margin
                                } else {
                                    geo.margin + tokens::space::LG
                                };
                                px(inset.max(16.))
                            })
                        })
                        .child(self.following.strip(self, true))
                },
            )
            .otherwise(move || {
                dynamic(move || {
                    let Browse::Social(q) = self.route.get() else {
                        return None;
                    };
                    let scale = TypeScale::for_distance(ctx.get().distance);
                    if matches!(&q.stream, Stream::Topic { .. }) {
                        self.revision.get();
                        let order = self.rows.with(|r| r.order.clone()).unwrap_or_default();
                        let active = controls(self, &q).0;
                        let mut row = view().flex_row().items_center().gap(px(2.));
                        for (i, sort) in order.sorts.into_iter().enumerate() {
                            row = row.child(bar.tab(
                                &format!("topic-sort-{i}"),
                                sort.label,
                                active == i,
                                move || self.focused(Focus::Filter(i)),
                                move || activate(self, i),
                            ));
                        }
                        let details = self
                            .social
                            .data
                            .get()
                            .map(|data| data.description.clone())
                            .filter(|s| !s.is_empty());
                        return Some(
                            view()
                                .w_full()
                                .flex_col()
                                .child(when(
                                    move || self.social.data.with(Option::is_some),
                                    move || {
                                        view()
                                            .w_full()
                                            .flex_col()
                                            .px(move || px(self.geometry.get().margin.max(18.)))
                                            .pt(px(8.))
                                            .gap(px(6.))
                                            .child(details.clone().map(|desc| {
                                                label(desc, scale.meta, tokens::MUTED)
                                                    .test_id("topic-description")
                                            }))
                                            .child(self.social.topic_actions_row(self))
                                    },
                                ))
                                .child(
                                    bar.view(move || self.geometry.get().margin.max(12.), row)
                                        .test_id("topic-sorts"),
                                ),
                        );
                    }
                    let title = if matches!(&q.stream,Stream::Topics(term) if term.is_empty()) {
                        "热门话题".to_owned()
                    } else {
                        self.social.title(&q)
                    };
                    let details = self
                        .social
                        .data
                        .get()
                        .map(|data| data.description.clone())
                        .filter(|s| !s.is_empty());
                    Some(
                        view()
                            .flex_col()
                            .px(px(18.))
                            .py(px(10.))
                            .gap(px(4.))
                            .child(
                                label(title, scale.section, tokens::INK)
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(details.map(|text| label(text, scale.meta, tokens::MUTED))),
                    )
                })
            }),
        )
    }
    pub(in crate::features::feed) fn large_social_body(self) -> View {
        view()
            .flex_1()
            .min_h_0()
            .test_id("large-social-body")
            .child(
                when(
                    move || self.route.with(directory),
                    move || self.grid(true, false),
                )
                .otherwise(move || self.grid(false, true)),
            )
    }
}
