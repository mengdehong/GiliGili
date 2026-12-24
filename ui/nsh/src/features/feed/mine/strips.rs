use super::*;
use ui_model::design;

fn width(available: f32) -> f32 {
    ((available - 34.) / 2.2).clamp(96., 215.)
}

fn progress(card: &Card) -> (String, f32) {
    match card.progress {
        Some(Progress::Completed) => ("已看完".into(), 1.),
        Some(Progress::Elapsed(time)) if !time.is_zero() => (
            format!("已看 {}", clock(time.as_secs())),
            card.duration
                .filter(|d| !d.is_zero())
                .map_or(0., |d| (time.as_secs_f32() / d.as_secs_f32()).min(1.)),
        ),
        _ => (String::new(), 0.),
    }
}

impl Browser {
    pub(super) fn mine_section(self, rail: Rail) -> View {
        let state = self.mine_state;
        let rows = state.rows[rail as usize];
        let failed = state.failed[rail as usize];
        let action = move || {
            if failed.get() {
                "重新查看"
            } else if rail == Rail::Downloads {
                "下载管理"
            } else if rail == Rail::History && rows.with(|cards| cards.is_empty()) {
                "本机历史"
            } else {
                "全部"
            }
        };
        view()
            .w_full()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .h(px(48.))
                    .px(px(10.))
                    .gap(px(4.))
                    .child(
                        label(rail.label(), 16., tokens::INK)
                            .font_weight(FontWeight::MEDIUM)
                            .flex_1()
                            .pl(px(4.)),
                    )
                    .child(
                        (rail == Rail::History && self.shell.secure_storage).then(|| {
                            self.mine_button(
                                Cloud,
                                view().h(px(42.)).px(px(6.)).justify_center().child(label(
                                    "云端历史",
                                    12.,
                                    MUTED,
                                )),
                                "云端历史",
                                || false,
                            )
                        }),
                    )
                    .child((rail == Rail::Later).then(|| {
                        when(
                            move || state.playable(),
                            move || {
                                self.mine_button(
                                    PlayLater,
                                    view()
                                        .h(px(40.))
                                        .px(px(6.))
                                        .flex_row()
                                        .items_center()
                                        .gap(px(4.))
                                        .child(icon(PLAY, 14., || rgb(ACCENT)))
                                        .child(label("连播", 13., ACCENT)),
                                    "连播已显示的视频",
                                    || false,
                                )
                            },
                        )
                    }))
                    .child(
                        self.mine_button(
                            Section(rail),
                            view()
                                .h(px(42.))
                                .min_w(px(48.))
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .gap(px(3.))
                                .child(label(action, 13., MUTED))
                                .child(icon(CHEVRON_RIGHT, 14., || rgb(MUTED))),
                            format!("{}，查看全部", rail.label()),
                            || false,
                        ),
                    ),
            )
            .child(self.mine_strip(rail))
    }

    pub(super) fn reactions(self) -> impl IntoElement {
        let state = self.mine_state;
        dynamic(move || {
            let available: Vec<_> = [Rail::Coins, Rail::Likes]
                .into_iter()
                .filter(|r| state.rows[*r as usize].with(|cards| !cards.is_empty()))
                .collect();
            let active = state.reaction.get();
            let current = if available.contains(&active) {
                active
            } else {
                *available.first()?
            };
            Some(untracked(|| {
                view()
                    .w_full()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .px(px(8.))
                            .h(px(46.))
                            .gap(px(8.))
                            .children(available.into_iter().map(move |rail| {
                                let selected = rail == current;
                                self.mine_button(
                                    Section(rail),
                                    view().px(px(7.)).h(px(34.)).justify_center().child(label(
                                        rail.label(),
                                        14.,
                                        if selected { ACCENT } else { MUTED },
                                    )),
                                    rail.label(),
                                    move || selected,
                                )
                            })),
                    )
                    .child(self.mine_strip(current))
            }))
        })
    }

    fn mine_strip(self, rail: Rail) -> impl IntoElement {
        let state = self.mine_state;
        let cards = state.rows[rail as usize];
        dynamic(move || {
            let items = cards.get();
            if items.is_empty() {
                return None;
            }
            let card_width = move || width(self.shell.ui_ctx.get().content_width());
            Some(
                scroll()
                    .horizontal()
                    .scrollbar(false)
                    .w_full()
                    .h(move || px(card_width() * 9. / 16. + 55.))
                    .test_id(&format!("mine-strip-{}", rail.name()))
                    .content_offset(point(px(state.offsets.get()[rail as usize]), px(0.)))
                    .on_scroll(move |e: &ScrollEvent| {
                        state
                            .offsets
                            .with(|v| v[rail as usize] = e.offset.x.0.max(0.))
                    })
                    .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
                    .child(
                        view().flex_row().gap(px(6.)).px(px(12.)).children(
                            items
                                .iter()
                                .enumerate()
                                .map(|(i, card)| self.mine_tile(rail, i, card, card_width)),
                        ),
                    ),
            )
        })
    }

    pub(super) fn mine_tile(
        self,
        rail: Rail,
        index: usize,
        card: &Card,
        width: impl Fn() -> f32 + Copy + 'static,
    ) -> View {
        let cover = if matches!(card.target, Target::Offline(_)) {
            card.cover.clone()
        } else {
            catalog::thumbnail(card.cover.as_deref(), 480)
        };
        let (watched, fraction) = progress(card);
        let secondary = [card.owner.as_str(), watched.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let title = card.display_title().into_owned();
        let large = self.shell.family == UiFamily::LargeScreen;
        let scale = TypeScale::for_distance(self.shell.policy_untracked().distance);
        let base = view()
            .w(move || px(width()))
            .flex_none()
            .gap(px(if large { design::TITLE_GAP } else { 4. }))
            .child(
                view()
                    .w_full()
                    .aspect_ratio(16. / 9.)
                    .overflow_hidden()
                    .rounded(px(if large {
                        design::COVER_RADIUS
                    } else {
                        tokens::radius::MD
                    }))
                    .bg(rgb(tokens::RAISED))
                    .items_center()
                    .justify_center()
                    .child(icon(PLAY, 22., || rgb(MUTED)))
                    .child(cover.map(|url| {
                        image(ImageSrc::from(url))
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(ResizeMode::Cover)
                    }))
                    .child(card.duration.filter(|d| !d.is_zero()).map(|d| {
                        view()
                            .absolute()
                            .bottom(px(5.))
                            .right(px(4.))
                            .px(px(4.))
                            .py(px(2.))
                            .bg(rgb(0).opacity(0.72))
                            .rounded(px(3.))
                            .child(label(
                                clock(d.as_secs()),
                                if large { scale.badge } else { 11. },
                                0xffffff,
                            ))
                    }))
                    .child((fraction > 0.).then(|| {
                        view()
                            .absolute()
                            .left_0()
                            .bottom_0()
                            .h(px(2.))
                            .w(relative(fraction))
                            .bg(rgb(tokens::ACCENT))
                    })),
            )
            .child(
                label(
                    title.clone(),
                    if large { scale.card_title } else { 13. },
                    tokens::INK,
                )
                .when(large, |t| t.font_weight(FontWeight(design::CARD_WEIGHT))),
            )
            .child(if large {
                view()
                    .flex_row()
                    .gap(px(4.))
                    .items_center()
                    .child(
                        label(secondary.clone(), scale.meta, tokens::MUTED)
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(card.views.map(|views| {
                        view()
                            .flex_row()
                            .gap(px(3.))
                            .items_center()
                            .child(icon(EYE, scale.meta, || rgb(tokens::MUTED)))
                            .child(label(number(views), scale.meta, tokens::MUTED))
                    }))
                    .into_element()
            } else {
                label(secondary.clone(), 11., MUTED).into_element()
            });
        self.mine_button(
            Video(rail, index),
            base,
            format!("{title} {secondary}"),
            || false,
        )
    }
}
