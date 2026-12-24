use super::*;
use crate::{
    kit::{
        controls::cover_scrim,
        focus::{focus_card_chrome, shows_focus},
    },
    tokens::{self, TypeScale},
};
use app_core::list::Progress;
use ui_model::design;

impl Browser {
    pub(super) fn card(self, at: Position, directory: bool) -> View {
        let ctx = self.shell.ui_ctx;
        let large = self.shell.family == UiFamily::LargeScreen;
        let focused = move || self.focused(Focus::Card(at.index()));
        let ranked = move || self.route.with(Browse::tab) == Some(Home::Ranking);
        let read = move || {
            self.revision.get();
            let index = at.index();
            self.rows.with(|r| r.items.get(index).cloned())
        };
        if directory {
            return social::tile(self, at, read, focused);
        }
        let geo = self.geometry;
        let width = move || {
            let display = ctx.get().viewport.width.0 * pixel_ratio() / geo.get().columns as f32;
            if display <= 352. {
                352
            } else if display <= 480. {
                480
            } else {
                640
            }
        };
        let cover = computed(move || {
            read().and_then(|item| {
                catalog::cover_url(item.cover.as_deref(), width(), geo.get().portrait)
            })
        });
        let missing = signal(None);
        let has_menu = move || {
            ctx.get().card_shows_overflow_button()
                && !self.route.with(|r| matches!(r, Browse::History(_)))
                && read().is_some_and(|c| matches!(c.target, Target::Online(_)))
        };
        let compact_more = move || ctx.get().is_phone() || geo.get().width < 210.;
        let compact_stats = move || {
            let p = ctx.get();
            geo.get().width < if p.is_tv() { 245. } else { 226. }
        };
        let has_bottom_badge = move || {
            read().is_some_and(|item| {
                item.duration.is_some() || item.badge.is_some() || item.progress.is_some()
            })
        };

        let base = view()
            .w_full()
            .flex_col()
            .p(px(if large { 0. } else { 3. }))
            .on_press(move || {
                self.shell.note_touch_input();
                self.show(at.index())
            })
            .on_long_press(move || {
                self.shell.note_touch_input();
                self.options(at.index());
            })
            .role(AccessibilityRole::Button)
            .bind_test_id(move || format!("video-card-{}", at.index()))
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
            .label(move || {
                read().map_or_else(String::new, |c| {
                    let mut summary = format!("{}，{}", c.display_title(), c.owner);
                    if ranked() {
                        summary = format!("第 {} 名，{summary}", at.index() + 1);
                    }
                    if let Some(n) = c.views {
                        summary.push_str(&format!("，{} 次播放", number(n)));
                    }
                    if let Some(n) = c.danmaku {
                        summary.push_str(&format!("，{} 条弹幕", number(n)));
                    }
                    summary
                })
            })
            .child(
                view()
                    .w_full()
                    .aspect_ratio(move || {
                        if geo.get().portrait {
                            0.75_f32
                        } else {
                            16. / 9.
                        }
                    })
                    .overflow_hidden()
                    .rounded(px(if large {
                        design::COVER_RADIUS
                    } else {
                        tokens::radius::MD
                    }))
                    .bg(rgb(tokens::RAISED))
                    .child(when(
                        move || cover.with(Option::is_some),
                        move || {
                            image(move || ImageSrc::from(cover.get().unwrap_or_default()))
                                .absolute()
                                .inset_0()
                                .size_full()
                                .object_fit(ResizeMode::Cover)
                                .on_load(move |_: &Size<DevicePixels>| missing.set(None))
                                .on_error(move |_: &str| missing.set(Some(at.index())))
                        },
                    ))
                    .child(when(
                        move || cover.with(Option::is_none) || missing.get() == Some(at.index()),
                        move || {
                            let glyph = move || {
                                read().map_or(PLAY, |card| match card.target {
                                    Target::Creator(at)
                                        if matches!(
                                            at.shelf,
                                            mobile_client::creator::Shelf::List(_)
                                        ) =>
                                    {
                                        LIST
                                    }
                                    Target::Creator(_) => PROFILE,
                                    Target::Reading(_) => CHAT,
                                    Target::Live(_) => LIVE,
                                    _ => PLAY,
                                })
                            };
                            view()
                                .absolute()
                                .inset_0()
                                .bg(rgb(tokens::SELECTION))
                                .items_center()
                                .justify_center()
                                .child(dynamic(move || {
                                    let icon_size = if ctx.get().is_tv() { 44. } else { 32. };
                                    icon(glyph(), icon_size, || rgb(tokens::ACCENT))
                                }))
                                .child(view().h(px(5.)))
                                .child(
                                    text(move || {
                                        read().map_or_else(String::new, |card| match card.target {
                                            Target::Creator(at)
                                                if matches!(
                                                    at.shelf,
                                                    mobile_client::creator::Shelf::List(_)
                                                ) =>
                                            {
                                                card.owner.chars().take(12).collect()
                                            }
                                            Target::Reading(_) => "阅读全文".into(),
                                            _ => "查看详情".into(),
                                        })
                                    })
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).meta)
                                    })
                                    .text_color(rgb(tokens::MUTED))
                                    .number_of_lines(1),
                                )
                        },
                    ))
                    // Soft bottom vignette ensures the duration pill stays crisp on
                    // bright thumbnails while keeping covers free of play-count clutter.
                    .child(when(
                        move || !large && has_bottom_badge(),
                        move || {
                            dynamic(move || cover_scrim(if ctx.get().is_tv() { 44. } else { 34. }))
                        },
                    ))
                    .child(when(ranked, move || {
                        view()
                            .absolute()
                            .top(px(6.))
                            .left(px(6.))
                            .rounded(px(tokens::radius::XS))
                            .px(px(7.))
                            .py(px(3.))
                            .bg(move || {
                                if at.index() < 3 {
                                    rgb(tokens::ACCENT_ACTIVE)
                                } else {
                                    rgb(tokens::player::COVER_BADGE)
                                        .opacity(tokens::player::COVER_BADGE_ALPHA)
                                }
                            })
                            .child(
                                text(move || (at.index() + 1).to_string())
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).label)
                                    })
                                    .text_color(rgb(tokens::player::INK))
                                    .font_weight(FontWeight::BOLD)
                                    .number_of_lines(1),
                            )
                    }))
                    .child(when(
                        move || read().is_some_and(|item| item.progress.is_some()),
                        move || {
                            view()
                                .absolute()
                                .left_0()
                                .bottom_0()
                                .h(px(3.))
                                .bg(rgb(tokens::ACCENT))
                                .w(move || {
                                    relative(read().map_or(0., |item| match item.progress {
                                        Some(Progress::Completed) => 1.,
                                        Some(Progress::Elapsed(position)) => {
                                            item.duration.map_or(0., |d| {
                                                (position.as_secs_f32() / d.as_secs_f32().max(1.))
                                                    .min(1.)
                                            })
                                        }
                                        None => 0.,
                                    }))
                                })
                        },
                    ))
                    .child(when(
                        move || {
                            read().is_some_and(|item| {
                                item.duration.is_some()
                                    || item.badge.is_some()
                                    || item.progress.is_some()
                            })
                        },
                        move || {
                            view()
                                .absolute()
                                .right(px(6.))
                                .bottom(px(6.))
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(if large {
                                    design::COVER_RADIUS
                                } else {
                                    tokens::radius::SM
                                }))
                                .bg(rgb(tokens::player::COVER_BADGE)
                                    .opacity(tokens::player::COVER_BADGE_ALPHA))
                                .child(
                                    text(move || {
                                        read().map_or_else(String::new, |card| {
                                            if large && let Some(duration) = card.duration {
                                                return clock(duration.as_secs());
                                            }
                                            match card.progress {
                                                Some(Progress::Completed) => "已看完".into(),
                                                Some(Progress::Elapsed(t)) => {
                                                    format!("看到 {}", clock(t.as_secs()))
                                                }
                                                None => card.duration.map_or_else(
                                                    || card.badge.clone().unwrap_or_default(),
                                                    |d| clock(d.as_secs()),
                                                ),
                                            }
                                        })
                                    })
                                    .text_size(move || px(geo.get().metadata))
                                    .text_color(rgb(tokens::player::INK))
                                    .number_of_lines(1),
                                )
                        },
                    )),
            )
            .child(when(self.history.editing, || {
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
                text(move || read().map_or_else(String::new, |c| c.display_title().into_owned()))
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
                        text(move || read().map_or_else(String::new, |c| c.owner.clone()))
                            .number_of_lines(1)
                            .flex_1()
                            .min_w_0()
                            .text_color(rgb(tokens::MUTED))
                            .text_size(move || px(geo.get().metadata)),
                    )
                    .child(when(
                        move || read().is_some_and(|c| c.views.is_some()),
                        move || {
                            text(move || {
                                read()
                                    .and_then(|c| c.views)
                                    .map_or_else(String::new, number)
                            })
                            .flex_none()
                            .number_of_lines(1)
                            .text_color(rgb(tokens::MUTED))
                            .text_size(move || px(geo.get().metadata))
                        },
                    ))
                    .child(when(
                        move || !compact_stats() && read().is_some_and(|c| c.danmaku.is_some()),
                        move || {
                            metric(geo, CHAT, tokens::MUTED, move || {
                                read().and_then(|c| c.danmaku)
                            })
                        },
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

        // Siblings keep the two accessibility targets independent. The menu's
        // hit area is larger than the painted dots, and hidden on TV.
        view()
            .w_full()
            .child(primary)
            .child(when(has_menu, move || {
                when(compact_more, move || {
                    view()
                        .absolute()
                        .bottom_0()
                        .right_0()
                        .w(px(32.))
                        .h(px(36.))
                        .flex_row()
                        .items_end()
                        .justify_end()
                        .pr(px(2.))
                        .pb(move || px(((geo.get().metadata * 2. - 16.) / 2. + 3.).max(4.)))
                        .bind_test_id(move || format!("card-more-{}", at.index()))
                        .role(AccessibilityRole::Button)
                        .label("更多卡片操作")
                        .rounded(px(tokens::radius::MD))
                        .hover(|s| s.bg(rgb(tokens::HOVER)))
                        .active(|s| s.bg(rgb(tokens::PRESSED)))
                        .on_press(move || {
                            self.shell.note_touch_input();
                            self.options(at.index());
                        })
                        .child(icon(tokens::icons::MORE_VERT, 16., || rgb(tokens::MUTED)))
                })
                .otherwise(move || {
                    view()
                        .absolute()
                        .bottom_0()
                        .right_0()
                        .size(px(44.))
                        .bind_test_id(move || format!("card-more-{}", at.index()))
                        .role(AccessibilityRole::Button)
                        .label("更多卡片操作")
                        .rounded(px(tokens::radius::MD))
                        .items_center()
                        .justify_center()
                        .pt(px(6.))
                        .hover(|s| s.bg(rgb(tokens::HOVER)))
                        .active(|s| s.bg(rgb(tokens::PRESSED)))
                        .on_press(move || {
                            self.shell.note_touch_input();
                            self.options(at.index());
                        })
                        .child(icon(MORE, 19., || rgb(tokens::MUTED)))
                })
            }))
    }
    fn large_caption(
        self,
        read: impl Fn() -> Option<Rc<Card>> + Copy + 'static,
        menu: impl Fn() -> bool + Copy + 'static,
    ) -> View {
        let geo = self.geometry;
        let published = computed(move || read().and_then(|card| card.published_label()));
        let title_height = move || geo.get().title * design::TITLE_LINE / design::CARD_TITLE;
        let metadata_scale = move || geo.get().title / design::CARD_TITLE;
        let owner = move || read().map_or_else(String::new, |c| c.owner.clone());
        view()
            .w_full()
            .mt(move || px(design::TITLE_GAP * metadata_scale()))
            .child(
                text(move || read().map_or_else(String::new, |c| c.display_title().into_owned()))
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
                        move || read().is_some_and(|c| c.views.is_some()),
                        move || {
                            metric(geo, EYE, tokens::MUTED, move || {
                                read().and_then(|c| c.views)
                            })
                        },
                    ))
                    .child(when(
                        move || {
                            geo.get().width >= 240. * metadata_scale() && published.get().is_some()
                        },
                        move || {
                            text(move || {
                                published.get().map_or_else(String::new, |date| {
                                    if read().is_some_and(|c| c.views.is_some()) {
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
    geo: Memo<Geometry>,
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
