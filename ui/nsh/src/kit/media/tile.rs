use super::*;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct TileState {
    pub focused: bool,
    pub ranked: bool,
    pub editing: bool,
    pub has_menu: bool,
}

#[derive(Clone, Copy)]
pub struct VideoTile {
    pub cover: VideoCover,
    pub metrics: Memo<TileMetrics>,
}
impl VideoTile {
    pub fn grid(
        self,
        index: impl Fn() -> usize + Copy + 'static,
        state: impl Fn() -> TileState + 'static,
        open: impl Fn() + 'static,
        options: impl Fn() + Copy + 'static,
    ) -> View {
        let state = computed(state);
        let focused = move || state.get().focused;
        let ranked = move || state.get().ranked;
        let editing = move || state.get().editing;
        let has_menu = move || state.get().has_menu;
        let geo = self.metrics;
        let ctx = self.cover.ctx;
        let large = ctx.get_untracked().family() == UiFamily::LargeScreen;
        let read = move || self.cover.data.get();
        let compact_more = move || ctx.get().is_phone() || geo.get().width < 210.;
        let compact_stats = move || {
            let p = ctx.get();
            geo.get().width < if p.is_tv() { 245. } else { 226. }
        };
        let base = view()
            .w_full()
            .flex_col()
            .p(px(if large { 0. } else { 3. }))
            .on_press(open)
            .on_long_press(options)
            .role(AccessibilityRole::Button)
            .bind_test_id(move || format!("video-card-{}", index()))
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
            .label(move || {
                let summary = self.cover.data.get().summary();
                if ranked() {
                    format!("第 {} 名，{summary}", index() + 1)
                } else {
                    summary
                }
            })
            .child(
                self.cover
                    .render(
                        Format::Grid,
                        move || geo.get().metadata,
                        move || geo.get().portrait,
                    )
                    .w_full()
                    .child(when(ranked, move || {
                        view()
                            .absolute()
                            .top(px(6.))
                            .left(px(6.))
                            .rounded(px(tokens::radius::XS))
                            .px(px(7.))
                            .py(px(3.))
                            .bg(move || {
                                if index() < 3 {
                                    rgb(tokens::ACCENT_ACTIVE)
                                } else {
                                    rgb(tokens::player::COVER_BADGE)
                                        .opacity(tokens::player::COVER_BADGE_ALPHA)
                                }
                            })
                            .child(
                                text(move || (index() + 1).to_string())
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).label)
                                    })
                                    .text_color(rgb(tokens::player::INK))
                                    .font_weight(FontWeight::BOLD)
                                    .number_of_lines(1),
                            )
                    })),
            )
            .child(when(editing, || {
                view()
                    .absolute()
                    .top(px(10.))
                    .right(px(10.))
                    .size(px(36.))
                    .rounded_full()
                    .pointer_events(PointerEvents::None)
                    .items_center()
                    .justify_center()
                    .bg(rgb(tokens::status::DANGER_TINT).opacity(0.92))
                    .child(icon(ERASE, 20., || rgb(tokens::status::DANGER)))
            }));
        let base = if large {
            base.child(self.large_caption(read, has_menu))
        } else {
            base.child(
                text(move || read().title.clone())
                    .mt(px(8.))
                    .number_of_lines(2)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(tokens::INK))
                    .text_size(move || px(geo.get().title))
                    .h(move || px(geo.get().title * 2.85)),
            )
            .child(
                view()
                    .flex_row()
                    .gap(px(6.))
                    .items_center()
                    .h(move || px(geo.get().metadata * 2.))
                    .pr(move || {
                        px(if !has_menu() {
                            0.
                        } else if compact_more() {
                            18.
                        } else {
                            32.
                        })
                    })
                    .child(
                        text(move || read().owner.clone())
                            .number_of_lines(1)
                            .flex_1()
                            .min_w_0()
                            .text_color(rgb(tokens::MUTED))
                            .text_size(move || px(geo.get().metadata)),
                    )
                    .child(when(
                        move || read().views.is_some(),
                        move || {
                            text(move || read().views.map_or_else(String::new, number))
                                .flex_none()
                                .number_of_lines(1)
                                .text_color(rgb(tokens::MUTED))
                                .text_size(move || px(geo.get().metadata))
                        },
                    ))
                    .child(when(
                        move || !compact_stats() && read().danmaku.is_some(),
                        move || metric(geo, CHAT, tokens::MUTED, move || read().danmaku),
                    )),
            )
        };
        let primary = focus_card_chrome(
            base,
            ctx,
            focused,
            if large {
                tokens::radius::SM
            } else {
                tokens::radius::LG
            },
        );

        view()
            .w_full()
            .child(primary)
            .child(when(has_menu, move || {
                let button = move || {
                    more_button("更多卡片操作", options)
                        .bottom_0()
                        .right_0()
                        .bind_test_id(move || format!("card-more-{}", index()))
                };
                when(compact_more, move || {
                    button()
                        .w(px(32.))
                        .h(px(36.))
                        .flex_row()
                        .items_end()
                        .justify_end()
                        .pr(px(2.))
                        .pb(move || px(((geo.get().metadata * 2. - 16.) / 2. + 3.).max(4.)))
                        .child(icon(MORE_VERT, 16., || rgb(tokens::MUTED)))
                })
                .otherwise(move || {
                    button()
                        .size(px(44.))
                        .items_center()
                        .justify_center()
                        .pt(px(6.))
                        .child(icon(MORE, 19., || rgb(tokens::MUTED)))
                })
            }))
    }
    fn large_caption(
        self,
        read: impl Fn() -> Rc<Video> + Copy + 'static,
        menu: impl Fn() -> bool + Copy + 'static,
    ) -> View {
        let geo = self.metrics;
        let published = computed(move || read().published.clone());
        let title_height = move || geo.get().title * design::TITLE_LINE / design::CARD_TITLE;
        let metadata_scale = move || geo.get().title / design::CARD_TITLE;
        let owner = move || read().owner.clone();
        view()
            .w_full()
            .mt(move || px(design::TITLE_GAP * metadata_scale()))
            .child(
                text(move || read().title.clone())
                    .number_of_lines(2)
                    .h(move || px(2. * title_height()))
                    .line_height(move || px(title_height()))
                    .font_weight(FontWeight(design::CARD_WEIGHT))
                    .text_size(move || px(geo.get().title))
                    .text_color(rgb(tokens::INK)),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(4.))
                    .h(move || px(design::METADATA_HEIGHT * metadata_scale()))
                    .pr(move || {
                        px(if menu() {
                            if geo.get().width < 210. { 22. } else { 36. }
                        } else {
                            0.
                        })
                    })
                    .child(
                        view().flex_1().min_w_0().child(
                            text(owner)
                                .number_of_lines(1)
                                .font_weight(tokens::TITLE_WEIGHT)
                                .text_color(rgb(tokens::INK))
                                .text_size(move || px(geo.get().metadata)),
                        ),
                    )
                    .child(when(
                        move || read().views.is_some(),
                        move || metric(geo, EYE, tokens::MUTED, move || read().views),
                    ))
                    .child(when(
                        move || {
                            geo.get().width >= 240. * metadata_scale() && published.get().is_some()
                        },
                        move || {
                            text(move || {
                                published.get().map_or_else(String::new, |date| {
                                    if read().views.is_some() {
                                        format!("· {date}")
                                    } else {
                                        date
                                    }
                                })
                            })
                            .number_of_lines(1)
                            .text_color(rgb(tokens::MUTED))
                            .text_size(move || px(geo.get().metadata))
                        },
                    )),
            )
    }
}

fn metric(
    geo: Memo<TileMetrics>,
    glyph: &'static str,
    color: u32,
    value: impl Fn() -> Option<u64> + Copy + 'static,
) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(3.))
        .child(dynamic(move || {
            let size = if geo.get().metadata > 14. { 16. } else { 13. };
            icon(glyph, size, move || rgb(color))
        }))
        .child(
            text(move || value().map_or_else(String::new, number))
                .number_of_lines(1)
                .text_color(rgb(color))
                .text_size(move || px(geo.get().metadata)),
        )
}
