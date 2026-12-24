use super::*;
use crate::kit::media::MediaRail;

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
                                        .child(icon(PLAY, 14., || ACCENT.rgba()))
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
                                .child(icon(CHEVRON_RIGHT, 14., || MUTED.rgba())),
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
        let shelf = MediaRail::new(self.shell.ui_ctx);
        dynamic(move || {
            let items = self.mine_state.rows[rail as usize].get();
            (!items.is_empty()).then(|| self.shelf_items(shelf, rail, &items))
        })
    }
    pub(super) fn shelf_items(self, shelf: MediaRail, rail: Rail, items: &[Card]) -> Scroll {
        let state = self.mine_state;
        shelf.row(
            &format!("mine-strip-{}", rail.name()),
            state.offsets.get()[rail as usize],
            move |x| state.offsets.with(|v| v[rail as usize] = x),
            move || self.shell.note_touch_input(),
            items.iter().enumerate().map(move |(i, card)| {
                let cover = if matches!(card.target, Target::Offline(_)) {
                    card.cover.clone()
                } else {
                    catalog::thumbnail(card.cover.as_deref(), 480)
                };
                let entry = Video(rail, i);
                shelf.item(
                    &entry.id(),
                    video_item(card, cover),
                    move || self.focused(Focus::Mine(entry)),
                    move || {
                        self.shell.note_touch_input();
                        self.open_mine(entry)
                    },
                )
            }),
        )
    }
}
