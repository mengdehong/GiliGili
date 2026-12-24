use super::*;
use crate::kit::tabs::TabItem;

impl Browser {
    pub(in crate::features::feed) fn large_social_toolbar(self) -> View {
        view()
            .flex_1()
            .min_w_0()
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
                    tabs(&q, &order, self.shell.secure_storage)
                        .0
                        .into_iter()
                        .enumerate()
                        .map(|(i, button)| {
                            TabItem::new(button.label).with_test_id(format!("social-tab-{i}"))
                        })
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
                move |i| {
                    self.shell.note_touch_input();
                    activate(self, i);
                },
            ))
    }
    pub(in crate::features::feed) fn large_social_header(self) -> View {
        let ctx = self.shell.ui_ctx;
        view().w_full().flex_none().child(
            when(
                move || self.route.with(timeline),
                move || self.following.large_strip(self),
            )
            .otherwise(move || {
                dynamic(move || {
                    let Browse::Social(q) = self.route.get() else {
                        return None;
                    };
                    let scale = TypeScale::for_distance(ctx.get().distance);
                    let title = if matches!(&q.stream,Stream::Topics(term) if term.is_empty()) {
                        "热门话题".to_string()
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
