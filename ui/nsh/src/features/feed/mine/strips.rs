use super::*;
use crate::kit::media::MediaRail;

impl Browser {
    pub(super) fn library_sections(self) -> impl IntoElement {
        let state = self.mine_state;
        view()
            .w_full()
            .gap(px(if self.shell.family == UiFamily::LargeScreen {
                12.
            } else {
                6.
            }))
            .child(self.shelf(Rail::History))
            .child(when(
                move || {
                    self.shell.secure_storage
                        && (!self.shell.ui_ctx.get().is_tv() || state.user.with(|u| u.id.is_some()))
                },
                move || self.shelf(Rail::Later),
            ))
            .child(dynamic(move || {
                let current = state.reaction.get();
                let available = state.rows[current as usize].with(|r| !r.is_empty());
                available.then(|| untracked(|| self.shelf(current)))
            }))
            .child(self.shell.offline.then(|| self.shelf(Rail::Downloads)))
            .child(self.shelf(Rail::Saved))
    }
    fn shelf(self, rail: Rail) -> View {
        let state = self.mine_state;
        let rows = state.rows[rail as usize];
        let ctx = self.shell.ui_ctx;
        let scale = TypeScale::for_distance(ctx.get_untracked().distance);
        let shelf = MediaRail::new(ctx);
        let phone = self.shell.family != UiFamily::LargeScreen;
        let heading = move |entry: Entry, title: &'static str, active: bool| {
            self.mine_button(
                entry,
                view()
                    .flex_row()
                    .h(px(36.))
                    .px(px(6.))
                    .items_center()
                    .child((entry == PlayLater).then(|| icon(PLAY, 15., || ACCENT.rgba())))
                    .child(label(
                        title,
                        scale.label,
                        if active {
                            tokens::ACCENT
                        } else {
                            tokens::MUTED
                        },
                    )),
                title,
                move || active,
            )
        };
        let transition = move |forward: bool| {
            shelf.page(
                rows.with_untracked(|v| v.len()),
                state.offsets.get()[rail as usize],
                forward,
            )
        };
        let reactions = matches!(rail, Rail::Likes | Rail::Coins);
        let all = if reactions {
            AllReactions
        } else {
            Section(rail)
        };
        let all_title = if rail == Rail::Downloads {
            "下载管理"
        } else {
            "查看全部"
        };
        view()
            .w_full()
            .gap(px(4.))
            .child(
                view()
                    .w_full()
                    .px(px(if phone { 10. } else { 0. }))
                    .flex_row()
                    .items_center()
                    .gap(px(4.))
                    .child(if reactions {
                        view()
                            .flex_row()
                            .children([Rail::Coins, Rail::Likes].map(move |choice| {
                                when(
                                    move || state.rows[choice as usize].with(|v| !v.is_empty()),
                                    move || {
                                        heading(Section(choice), choice.label(), choice == rail)
                                    },
                                )
                            }))
                    } else {
                        view().flex_shrink(1.).min_w_0().child(
                            label(rail.label(), scale.section, tokens::INK)
                                .font_weight(FontWeight::MEDIUM),
                        )
                    })
                    .child(view().flex_1())
                    .child((rail == Rail::History).then(|| {
                        when(
                            move || {
                                (phone && self.shell.secure_storage)
                                    || state.user.with(|u| u.id.is_some())
                            },
                            move || heading(Cloud, "云端历史", false),
                        )
                    }))
                    .child((rail == Rail::Later).then(|| {
                        when(
                            move || state.playable(),
                            move || heading(PlayLater, "播放全部", true),
                        )
                    }))
                    .child(when(
                        move || shelf.has_controls(rows.with(|v| v.len())),
                        move || {
                            view().flex_row().children(
                                [(BACK, "上一组", false), (CHEVRON_RIGHT, "下一组", true)].map(
                                    move |(glyph, title, forward)| {
                                        crate::kit::controls::sized_icon_button(
                                            ctx,
                                            glyph,
                                            title,
                                            34.,
                                            || false,
                                            || false,
                                            move || {
                                                self.shell.note_touch_input();
                                                transition(forward);
                                            },
                                        )
                                    },
                                ),
                            )
                        },
                    ))
                    .child(
                        self.mine_button(
                            all,
                            view()
                                .flex_row()
                                .items_center()
                                .h(px(40.))
                                .px(px(4.))
                                .gap(px(3.))
                                .child(label(all_title, scale.label, tokens::INK))
                                .child(icon(CHEVRON_RIGHT, 14., || tokens::MUTED.rgba())),
                            format!("{} {all_title}", rail.label()),
                            || false,
                        ),
                    ),
            )
            .child(dynamic(move || {
                let items = rows.get();
                if items.is_empty() {
                    let title = if state.failed[rail as usize].get() {
                        "读取失败，请刷新"
                    } else {
                        match rail {
                            Rail::History => "暂无观看记录",
                            Rail::Downloads => "暂无离线缓存",
                            Rail::Saved => "本机片单为空",
                            Rail::Later if state.user.with(|u| u.id.is_none()) => {
                                "登录后查看稍后再看"
                            }
                            _ => "暂无视频",
                        }
                    };
                    if !ctx.get().is_tv() {
                        let (glyph, hint) = match rail {
                            Rail::History => (HISTORY, "看过的视频会显示在这里"),
                            Rail::Downloads => (DOWNLOAD, "在详情页选择缓存，即可离线观看"),
                            Rail::Saved => (LIST, "在视频详情页将视频加入本机片单"),
                            _ => (CLOCK, "加入稍后再看的视频会显示在这里"),
                        };
                        return view()
                            .test_id(&format!("mine-empty-{}", rail.name()))
                            .mx(px(if phone { 14. } else { 0. }))
                            .h(px(64.))
                            .flex_row()
                            .items_center()
                            .px(px(16.))
                            .gap(px(12.))
                            .bg(tokens::SURFACE)
                            .border_1()
                            .border_color(tokens::hairline)
                            .rounded(px(6.))
                            .child(icon(glyph, 22., || tokens::MUTED.rgba()))
                            .child(
                                view()
                                    .flex_1()
                                    .gap(px(3.))
                                    .child(label(title, scale.label, tokens::INK))
                                    .child(
                                        (!state.failed[rail as usize].get()
                                            && !(rail == Rail::Later
                                                && state.user.with(|u| u.id.is_none())))
                                        .then(|| label(hint, scale.meta, tokens::MUTED)),
                                    ),
                            )
                            .into_element();
                    }
                    return view()
                        .h(px(42.))
                        .justify_center()
                        .child(label(title, scale.meta, tokens::MUTED))
                        .into_element();
                }
                self.shelf_items(shelf, rail, &items).into_element()
            }))
    }

    pub(super) fn mine_options(self, rail: Rail, index: usize) {
        if self.mine_state.rows[rail as usize]
            .with_untracked(|rows| rows.get(index).and_then(Card::preview).is_some())
        {
            self.focus.set(Focus::Mine(Video(rail, index)));
            self.sheet.set(Some(Sheet::MineCard(rail, index)));
        }
    }

    pub(in crate::features::feed) fn mine_actions(self, rail: Rail, index: usize) -> View {
        let source =
            self.mine_state.rows[rail as usize].with_untracked(|rows| rows.get(index).cloned());
        if let Some(source) = source
            && let Some(card) = source.preview()
        {
            return actions::card_menu(self, Rc::new(source), card);
        }
        self.sheet.set(None);
        view()
    }

    fn shelf_items(self, shelf: MediaRail, rail: Rail, items: &[Card]) -> Scroll {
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
                    card.preview()
                        .is_some()
                        .then(|| move || self.mine_options(rail, i)),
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
