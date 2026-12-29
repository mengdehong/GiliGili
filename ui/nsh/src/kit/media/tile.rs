use super::*;

pub(crate) trait CardPreview {
    fn cover(&self, cover: View) -> View;
    fn bind(&self, card: View) -> View;
}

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
        self.grid_revealed(index, state, open, options, creator, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn grid_revealed(
        self,
        index: impl Fn() -> usize + Copy + 'static,
        state: impl Fn() -> TileState + 'static,
        open: impl Fn() + 'static,
        options: impl Fn() + Copy + 'static,
        creator: impl Fn() + Copy + 'static,
        reveal: Option<RevealSlot>,
        preview: Option<&dyn CardPreview>,
    ) -> View {
        let state = computed(state);
        let focused = move || state.get().focused;
        let ranked = move || state.get().ranked;
        let editing = move || state.get().editing;
        let hovered = signal(false);
        let ctx = self.cover.ctx;
        let policy = ctx.get_untracked();
        let overflow = policy.card_shows_overflow_button() || preview.is_some();
        let has_menu = move || {
            state.get().has_menu && (overflow || policy.is_tv() && (focused() || hovered.get()))
        };
        let geo = self.metrics;
        let large = policy.family() == UiFamily::LargeScreen;
        let read = move || self.cover.data.get();
        let summary = move || {
            let summary = self.cover.data.get().summary();
            if ranked() {
                format!("第 {} 名，{summary}", index() + 1)
            } else {
                summary
            }
        };
        let art = self
            .cover
            .render_revealed(Format::Grid(geo), reveal)
            .w_full()
            .child(dynamic(move || {
                if ranked() || geo.get().portrait {
                    return None;
                }
                if !ctx.get().is_tv() && read().history {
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
                        .rounded(px(tokens::radius::XS))
                        .bg(rgb(0x101318).opacity(0.76))
                        .child(view().size(px(5.)).rounded_full().bg(rgb(0xff797d)))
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
                Some(PosterCard::badge(label, geo.get().scale))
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
                            .text_size(
                                move || px(TypeScale::for_distance(ctx.get().distance).label),
                            )
                            .text_color(rgb(tokens::player::INK))
                            .font_weight(FontWeight::BOLD)
                            .number_of_lines(1),
                    )
            }));
        let art = match preview {
            Some(preview) => preview.cover(art),
            None => art,
        };
        let caption = self.caption(state, hovered, index, creator, options, overflow);
        let caption = if let Some(slot) = reveal {
            caption.bind_opacity(&slot.text)
        } else {
            caption
        };
        let base = VideoCard::content(summary, art, caption)
            .p(move || {
                px(if large {
                    TileMetrics::INSET
                        - if shows_focus(ctx.get(), focused()) {
                            2.
                        } else {
                            1.
                        }
                } else {
                    0.
                })
            })
            .bind_test_id(move || format!("video-card-{}", index()))
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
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

        let primary = if large {
            VideoCard::interactive(
                base,
                move || shows_focus(ctx.get(), focused()),
                tile_surface,
                open,
                options,
            )
        } else {
            let base = base.on_press(open);
            let base = match preview {
                Some(preview) => preview.bind(base),
                None => with_card_menu(base, options),
            };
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
        if !overflow {
            return wrapper;
        }
        wrapper.child(when(has_menu, move || {
            more_button("更多卡片操作", options)
                .bottom_0()
                .right_0()
                .bind_test_id(move || format!("card-more-{}", index()))
                .w(px(32.))
                .h(px(36.))
                .flex_row()
                .items_end()
                .justify_end()
                .pr(px(2.))
                .pb(move || {
                    px(
                        ((geo.get().metadata * 2. - 16.) / 2. + tokens::focus::POINTER_BORDER)
                            .max(4.),
                    )
                })
                .child(icon(MORE_VERT, 16., || tokens::MUTED.rgba()))
        }))
    }
    fn caption(
        self,
        state: Memo<TileState>,
        hovered: Signal<bool>,
        index: impl Fn() -> usize + Copy + 'static,
        creator: impl Fn() + Copy + 'static,
        options: impl Fn() + Copy + 'static,
        overflow: bool,
    ) -> View {
        let geo = self.metrics;
        let data = self.cover.data;
        let phone = self.cover.ctx.get_untracked().is_phone();
        let meta_height = move || geo.get().metadata_height(phone);
        let owner = move || {
            dynamic(move || {
                let portrait = geo.get().portrait;
                ui_nsh_widgets::tile_owner(
                    move || data.get().owner.clone(),
                    move || geo.get().owner_scale(phone),
                    portrait,
                    move || (if portrait { tokens::MUTED } else { tokens::INK }).rgba(),
                )
            })
            .into_element()
        };
        ui_nsh_widgets::tile_caption(
            move || data.get().title.clone(),
            move || ui_nsh_widgets::TitleMetrics {
                size: geo.get().title,
                line_height: geo.get().title_line(),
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
            self.metadata(
                state,
                overflow,
                self.creator_slot(state, index, creator, options, meta_height, owner),
            ),
        )
        .mt(move || px(design::TITLE_GAP * geo.get().scale))
    }
    fn creator_slot(
        self,
        state: Memo<TileState>,
        index: impl Fn() -> usize + Copy + 'static,
        creator: impl Fn() + Copy + 'static,
        options: impl Fn() + Copy + 'static,
        height: impl Fn() -> f32 + Copy + 'static,
        owner: impl Fn() -> AnyElement + Copy + 'static,
    ) -> impl IntoElement {
        let policy = self.cover.ctx.get_untracked();
        let large = policy.family() == UiFamily::LargeScreen;
        let data = self.cover.data;
        when(
            move || state.get().creator,
            move || {
                view()
                    .flex_1()
                    .min_w_0()
                    .h(move || px(height()))
                    .justify_center()
                    .rounded(px(tokens::radius::XS))
                    .when(!large, |v| {
                        v.hit_slop(EdgeInsets {
                            top: px(4.),
                            bottom: px(8.),
                            left: px(4.),
                            right: px(0.),
                        })
                    })
                    .role(AccessibilityRole::Button)
                    .bind_test_id(move || format!("card-owner-{}", index()))
                    .label(move || format!("打开 {} 的主页", data.get().owner))
                    .tooltip(super::super::controls::icon_hint("打开 UP 主空间"))
                    .on_press(creator)
                    .when(!policy.is_tv(), |v| with_card_menu(v, options))
                    .hover(|v| v.bg(tokens::SELECTION))
                    .active(|v| v.opacity(0.65))
                    .child(owner())
            },
        )
        .otherwise(move || view().flex_1().min_w_0().child(owner()))
    }
    fn metadata(self, state: Memo<TileState>, overflow: bool, owner: impl IntoElement) -> View {
        let geo = self.metrics;
        let policy = self.cover.ctx.get_untracked();
        let phone = policy.is_phone();
        let reserve_menu = policy.is_tv() || overflow;
        let menu = move || {
            if !reserve_menu || !state.get().has_menu {
                0.
            } else if phone {
                18.
            } else {
                geo.get().menu_width()
            }
        };
        let gap = move || {
            if phone {
                6.
            } else if geo.get().width < 210. {
                2.
            } else {
                4.
            }
        };
        let extras = computed(move || {
            let video = self.cover.data.get();
            if (phone && video.history)
                || (video.views.is_none()
                    && video.danmaku.is_none()
                    && (phone || video.published.is_none()))
            {
                return (None, None, None);
            }
            let g = geo.get();
            let scale = font_scale();
            let font = format!("{}px sans-serif", g.metadata * scale);
            let owner_size = 12. * g.owner_scale(phone) * scale;
            let end = video.owner.char_indices().nth(5);
            let owner = end.map_or(video.owner.as_str(), |(end, _)| &video.owner[..end]);
            let minimum = if phone && end.is_some() {
                5. * owner_size
            } else {
                0.
            };
            let owner_width = measure_text(&format!("500 {owner_size}px sans-serif"), owner)
                .0
                .max(minimum)
                .ceil();
            let mut remaining = g.inner_width - menu() - owner_width;
            let mut fits = |count: &u64| {
                let needed =
                    measure_text(&font, &number(*count)).0.ceil() + g.metadata + 3. + gap();
                if needed > remaining {
                    return false;
                }
                remaining -= needed;
                true
            };
            let views = video.views.filter(|n| fits(n) || policy.is_tv());
            let chat = video
                .danmaku
                .filter(|n| (video.views.is_none() || views.is_some()) && fits(n));
            let date = video
                .published
                .as_ref()
                .filter(|_| !phone)
                .map(|date| {
                    if views.is_some() || chat.is_some() {
                        format!("· {date}")
                    } else {
                        date.clone()
                    }
                })
                .filter(|date| measure_text(&font, date).0 + gap() <= remaining);
            (views, chat, date)
        });
        ui_nsh_widgets::tile_metadata(
            move || px(gap()),
            move || px(geo.get().metadata_height(phone)),
            move || px(menu()),
        )
        .child(owner)
        .child(when(
            move || extras.with(|e| e.0.is_some()),
            move || metric(geo, EYE, tokens::MUTED, move || extras.with(|e| e.0)),
        ))
        .child(when(
            move || extras.with(|e| e.1.is_some()),
            move || metric(geo, CHAT, tokens::MUTED, move || extras.with(|e| e.1)),
        ))
        .child(when(
            move || extras.with(|e| e.2.is_some()),
            move || {
                text(move || extras.get().2.unwrap_or_default())
                    .number_of_lines(1)
                    .text_color(tokens::MUTED)
                    .text_size(move || px(geo.get().metadata))
            },
        ))
    }
}

impl TileMetrics {
    fn owner_scale(self, phone: bool) -> f32 {
        if phone {
            self.metadata / 12.
        } else {
            self.scale
        }
    }

    fn metadata_height(self, phone: bool) -> f32 {
        if phone {
            self.metadata * 2.
        } else {
            design::METADATA_HEIGHT * self.scale
        }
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
