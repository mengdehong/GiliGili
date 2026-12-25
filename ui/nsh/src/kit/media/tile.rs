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
        let base = ui_nsh_widgets::video_tile()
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
                    .child(dynamic(move || {
                        if ranked() || geo.get().portrait {
                            return None;
                        }
                        let badge = read().badge.clone()?;
                        let live = (!large || ctx.get().is_tablet()) && badge == "直播中";
                        if !large && !live {
                            return None;
                        }
                        let base = view().absolute().left(px(6.)).top(px(6.)).py(px(2.));
                        let base = if live {
                            base.flex_row()
                                .items_center()
                                .gap(px(4.))
                                .px(px(6.))
                                .rounded(px(12.))
                                .bg(rgb(0x101318).opacity(0.76))
                                .child(view().size(px(5.)).rounded(px(3.)).bg(rgb(0xff797d)))
                        } else {
                            base.px(px(5.))
                                .rounded(px(4.))
                                .bg(move || tokens::CHROME.rgba().opacity(0.85))
                        };
                        Some(
                            base.child(
                                text(badge)
                                    .number_of_lines(1)
                                    .text_size(move || px(11. * geo.get().scale))
                                    .text_color(move || {
                                        if live {
                                            rgb(0xffffff)
                                        } else {
                                            tokens::INK.rgba()
                                        }
                                    }),
                            ),
                        )
                    }))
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
                                    tokens::status::WARNING_TINT.rgba()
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
                                            tokens::status::WARNING.rgba()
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
                                    tokens::ACCENT_ACTIVE.rgba()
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
                    .bg(move || tokens::status::DANGER_TINT.rgba().opacity(0.92))
                    .child(icon(ERASE, 20., || tokens::status::DANGER.rgba()))
            }));
        let base = if large {
            base.child(self.large_caption(state, hovered, index, creator))
        } else {
            base.child(
                text(move || read().title.clone())
                    .mt(px(8.))
                    .number_of_lines(2)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens::INK)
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
                            .text_color(tokens::MUTED)
                            .text_size(move || px(geo.get().metadata)),
                    )
                    .child(when(
                        move || read().views.is_some(),
                        move || metric(geo, EYE, tokens::MUTED, move || read().views),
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
                        tokens::FOCUS_RING.rgba()
                    } else {
                        tokens::transparent()
                    }
                })
                .bg(move || {
                    if ring() {
                        tokens::FOCUS_SURFACE.rgba()
                    } else {
                        tile_surface()
                    }
                })
                .hover(|v| v.bg(tokens::HOVER))
                .active(|v| v.opacity(0.8))
        } else {
            focus_card_chrome(base, ctx, focused, tokens::radius::LG).bg(move || {
                if shows_focus(ctx.get(), focused()) {
                    tokens::FOCUS_SURFACE.rgba()
                } else {
                    tile_surface()
                }
            })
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
                        .child(icon(MORE_HORIZ, 18., || tokens::MUTED.rgba()))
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
                    .child(icon(MORE_VERT, 16., || tokens::MUTED.rgba()))
            })
            .otherwise(move || {
                button()
                    .size(px(44.))
                    .items_center()
                    .justify_center()
                    .pt(px(6.))
                    .child(icon(MORE, 19., || tokens::MUTED.rgba()))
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
        let extras = computed(move || {
            let video = data.get();
            let g = geo.get();
            let font = format!("{}px sans-serif", g.metadata);
            let width = |count| measure_text(&font, &number(count)).0 + g.metadata + 8.;
            let views = video.views.map_or(0., width);
            let minimum = if video.owner.is_empty() {
                0.
            } else {
                5. * 12. * g.scale
            };
            let mut remaining = g.width - 2. * TileMetrics::INSET - menu() - views - minimum - 8.;
            let chat = video.danmaku.filter(|&count| {
                let needed = width(count);
                if needed > remaining {
                    return false;
                }
                remaining -= needed;
                true
            });
            let date = video
                .published
                .as_ref()
                .map(|date| {
                    if video.views.is_some() || chat.is_some() {
                        format!("· {date}")
                    } else {
                        date.clone()
                    }
                })
                .filter(|text| measure_text(&font, text).0 <= remaining);
            (chat, date)
        });
        let owner = move || {
            dynamic(move || {
                let portrait = geo.get().portrait;
                ui_nsh_widgets::tile_owner(
                    move || data.get().owner.clone(),
                    move || geo.get().scale,
                    portrait,
                    (if portrait { tokens::MUTED } else { tokens::INK }).rgba(),
                )
            })
        };
        ui_nsh_widgets::tile_caption(
            move || data.get().title.clone(),
            move || ui_nsh_widgets::TitleMetrics {
                size: geo.get().title,
                line_height: line(),
                single_line: state.get().single_line,
            },
            FontWeight(design::CARD_WEIGHT),
            move || {
                (if hovered.get() {
                    tokens::ACCENT
                } else {
                    tokens::INK
                })
                .rgba()
            },
            ui_nsh_widgets::tile_metadata(
                move || px(if geo.get().width < 210. { 2. } else { 4. }),
                move || px(meta_height()),
                move || px(menu()),
            )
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
                            .hover(|v| v.bg(tokens::SELECTION))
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
                move || extras.with(|(chat, _)| chat.is_some()),
                move || metric(geo, CHAT, tokens::MUTED, move || extras.get().0),
            ))
            .child(when(
                move || extras.with(|(_, date)| date.is_some()),
                move || {
                    text(move || extras.get().1.unwrap_or_default())
                        .number_of_lines(1)
                        .text_color(tokens::MUTED)
                        .text_size(move || px(geo.get().metadata))
                },
            )),
        )
        .mt(move || px(design::TITLE_GAP * geo.get().scale))
    }
}

fn tile_surface() -> Rgba {
    let surface = tokens::SURFACE.rgba();
    if crate::theme::local::backdrop().is_some() {
        surface.opacity(0.78)
    } else {
        tokens::transparent()
    }
}

fn metric(
    geo: Memo<TileMetrics>,
    glyph: &'static str,
    color: tokens::Tone,
    value: impl Fn() -> Option<u64> + Copy + 'static,
) -> View {
    view()
        .flex_none()
        .flex_row()
        .items_center()
        .gap(px(3.))
        .child(dynamic(move || {
            let size = geo.get().metadata;
            icon(glyph, size, move || color.rgba())
        }))
        .child(
            text(move || value().map_or_else(String::new, number))
                .number_of_lines(1)
                .text_color(color)
                .text_size(move || px(geo.get().metadata)),
        )
}
