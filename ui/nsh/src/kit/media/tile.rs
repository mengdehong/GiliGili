use super::*;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct TileState {
    pub focused: bool,
    pub ranked: bool,
    pub editing: bool,
    pub has_menu: bool,
    pub creator: bool,
    pub single_line: bool,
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
        creator: impl Fn() + Copy + 'static,
    ) -> View {
        let state = computed(state);
        let focused = move || state.get().focused;
        let ranked = move || state.get().ranked;
        let editing = move || state.get().editing;
        let hovered = signal(false);
        let ctx = self.cover.ctx;
        let has_menu = move || {
            state.get().has_menu
                && (ctx.get().card_shows_overflow_button() || focused() || hovered.get())
        };
        let geo = self.metrics;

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
            .p(move || {
                px(if large {
                    TileMetrics::INSET
                        - if shows_focus(ctx.get(), focused()) {
                            2.
                        } else {
                            1.
                        }
                } else {
                    3.
                })
            })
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
                        move || {
                            if large {
                                11. * geo.get().scale
                            } else {
                                geo.get().metadata
                            }
                        },
                        move || geo.get().portrait,
                    )
                    .w_full()
                    .child(when(
                        move || large && !ranked() && !geo.get().portrait && read().badge.is_some(),
                        move || {
                            view()
                                .absolute()
                                .left(px(6.))
                                .top(px(6.))
                                .px(px(5.))
                                .py(px(2.))
                                .rounded(px(4.))
                                .bg(rgb(tokens::CHROME).opacity(0.85))
                                .child(
                                    text(move || read().badge.clone().unwrap_or_default())
                                        .number_of_lines(1)
                                        .text_size(move || px(11. * geo.get().scale))
                                        .text_color(rgb(tokens::INK)),
                                )
                        },
                    ))
                    .child(dynamic(move || {
                        if !large || !geo.get().portrait {
                            return None;
                        }
                        let label = read().badge.clone()?;
                        let vip = label.contains("会员");
                        let scale = geo.get().scale;
                        let label = if label == "会员" {
                            "大会员".to_string()
                        } else {
                            label
                        };
                        Some(
                            view()
                                .absolute()
                                .bottom(px(8. * scale))
                                .left(px(8. * scale))
                                .min_h(px(18. * scale))
                                .justify_center()
                                .px(px(4. * scale))
                                .rounded(px(4. * scale))
                                .bg(if vip {
                                    rgb(tokens::status::WARNING_TINT)
                                } else {
                                    rgb(0).opacity(0.65)
                                })
                                .when(!vip, |v| {
                                    v.border_1().border_color(rgb(0xffffff).opacity(0.14))
                                })
                                .child(
                                    text(label)
                                        .number_of_lines(1)
                                        .text_size(px(11. * scale))
                                        .line_height(px(16. * scale))
                                        .text_color(if vip {
                                            rgb(tokens::status::WARNING)
                                        } else {
                                            rgb(0xffffff).opacity(0.92)
                                        }),
                                ),
                        )
                    }))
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
            base.child(self.large_caption(state, hovered, index, creator))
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
        let primary = if large {
            let ring = move || shows_focus(ctx.get(), focused());
            base.rounded(px(8.))
                .border(move || px(if ring() { 2. } else { 1. }))
                .border_color(move || {
                    if ring() {
                        rgb(tokens::FOCUS_RING)
                    } else {
                        rgb(tokens::INK).opacity(if hovered.get() { 0.20 } else { 0.08 })
                    }
                })
                .bg(move || {
                    if ring() {
                        rgb(tokens::FOCUS_SURFACE)
                    } else {
                        rgb(tokens::SURFACE)
                    }
                })
                .hover(|v| v.bg(rgb(tokens::HOVER)))
                .active(|v| v.opacity(0.8))
        } else {
            focus_card_chrome(base, ctx, focused, tokens::radius::LG)
        };
        let wrapper = view().w_full().child(primary);
        if large {
            return wrapper
                .on_mouse_enter(move |_: &MouseEvent| hovered.set(true))
                .on_mouse_leave(move |_: &MouseEvent| hovered.set(false))
                .child(when(has_menu, move || {
                    more_button("更多卡片操作", options)
                        .bind_test_id(move || format!("card-more-{}", index()))
                        .right_0()
                        .bottom_0()
                        .items_center()
                        .justify_center()
                        .w(move || px(geo.get().menu_width() + TileMetrics::INSET))
                        .h(move || {
                            px(design::METADATA_HEIGHT * geo.get().scale + 2. * TileMetrics::INSET)
                        })
                        .pr(px(TileMetrics::INSET))
                        .child(icon(MORE_HORIZ, 18., || rgb(tokens::MUTED)))
                }));
        }
        wrapper.child(when(has_menu, move || {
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
        state: Memo<TileState>,
        hovered: Signal<bool>,
        index: impl Fn() -> usize + Copy + 'static,
        creator: impl Fn() + Copy + 'static,
    ) -> View {
        let geo = self.metrics;
        let data = self.cover.data;
        let line = move || geo.get().title * design::TITLE_LINE / design::CARD_TITLE;
        let meta_height = move || design::METADATA_HEIGHT * geo.get().scale;
        let menu = move || {
            if state.get().has_menu {
                geo.get().menu_width()
            } else {
                0.
            }
        };
        let date = computed(move || {
            let video = data.get();
            let date = video.published.as_ref()?;
            let g = geo.get();
            let text = if video.views.is_some() {
                format!("· {date}")
            } else {
                date.clone()
            };
            let font = format!("{}px sans-serif", g.metadata);
            let views = video.views.map_or(0., |count| {
                measure_text(&font, &number(count)).0 + g.metadata + 8.
            });
            let minimum = if video.owner.is_empty() {
                0.
            } else {
                5. * 12. * g.scale
            };
            (g.width - 2. * TileMetrics::INSET - menu() - views - measure_text(&font, &text).0 - 8.
                >= minimum)
                .then_some(text)
        });
        let owner = move || {
            dynamic(move || {
                let portrait = geo.get().portrait;
                text(move || data.get().owner.clone())
                    .number_of_lines(1)
                    .font_weight(if portrait {
                        FontWeight::NORMAL
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(rgb(if portrait { tokens::MUTED } else { tokens::INK }))
                    .text_size(move || px(12. * geo.get().scale))
            })
        };
        view()
            .w_full()
            .mt(move || px(design::TITLE_GAP * geo.get().scale))
            .child(
                text(move || data.get().title.clone())
                    .number_of_lines(2)
                    .h(move || px(line() * if state.get().single_line { 1. } else { 2. }))
                    .line_height(move || px(line()))
                    .font_weight(FontWeight(design::CARD_WEIGHT))
                    .text_size(move || px(geo.get().title))
                    .text_color(move || {
                        rgb(if hovered.get() {
                            tokens::ACCENT
                        } else {
                            tokens::INK
                        })
                    }),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(move || px(if geo.get().width < 210. { 2. } else { 4. }))
                    .h(move || px(meta_height()))
                    .pr(move || px(menu()))
                    .child(
                        when(
                            move || state.get().creator,
                            move || {
                                view()
                                    .flex_1()
                                    .min_w_0()
                                    .h(move || px(meta_height()))
                                    .justify_center()
                                    .role(AccessibilityRole::Button)
                                    .bind_test_id(move || format!("card-owner-{}", index()))
                                    .label(move || format!("打开 {} 的主页", data.get().owner))
                                    .tooltip(super::super::controls::icon_hint("打开 UP 主空间"))
                                    .on_press(creator)
                                    .hover(|v| v.bg(rgb(tokens::SELECTION)))
                                    .child(owner())
                            },
                        )
                        .otherwise(move || view().flex_1().min_w_0().child(owner())),
                    )
                    .child(when(
                        move || data.get().views.is_some(),
                        move || metric(geo, EYE, tokens::MUTED, move || data.get().views),
                    ))
                    .child(when(
                        move || date.with(Option::is_some),
                        move || {
                            text(move || date.get().unwrap_or_default())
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
            let size = if glyph == EYE {
                geo.get().metadata
            } else if geo.get().metadata > 14. {
                16.
            } else {
                13.
            };
            icon(glyph, size, move || rgb(color))
        }))
        .child(
            text(move || value().map_or_else(String::new, number))
                .number_of_lines(1)
                .text_color(rgb(color))
                .text_size(move || px(geo.get().metadata)),
        )
}
