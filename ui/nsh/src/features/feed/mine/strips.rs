use super::state::RailStatus;
use super::*;
use crate::kit::{SegmentedControl, SegmentedItem, media::MediaRail};

impl Browser {
    pub(super) fn library_sections(self, viewport: Option<ElementRef>) -> impl IntoElement {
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
                move || self.shows_later(),
                move || self.shelf(Rail::Later),
            ))
            .child(dynamic(move || {
                let current = state.reaction.get();
                let has_items = state.rows[current as usize].with(|r| !r.is_empty());
                let loading = state.user.with(|u| u.id.is_some())
                    && state.status[current as usize].get() == RailStatus::Loading;
                (has_items || loading).then(|| untracked(|| self.shelf(current)))
            }))
            .child(self.shell.caps.offline.then(|| self.shelf(Rail::Downloads)))
            .child(when(
                move || {
                    state
                        .preview
                        .with(|p| !p.folders.is_empty() || !p.following.is_empty())
                },
                move || {
                    ui_nsh_widgets::mine::Preview::render(
                        state.preview,
                        self.shell.ui_ctx,
                        viewport,
                        move |entry, base, title| self.mine_button(entry, base, title, || false),
                    )
                    .px(px(if self.shell.family == UiFamily::Phone {
                        14.
                    } else {
                        0.
                    }))
                },
            ))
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
        let all_title = match rail {
            Rail::History if self.shell.tv => "观看历史",
            Rail::History => "观看记录",
            Rail::Downloads => "下载管理",
            _ => "查看全部",
        };
        view()
            .w_full()
            .gap(px(4.))
            .child(
                view()
                    .w_full()
                    .px(px(if phone { 12. } else { 0. }))
                    .flex_row()
                    .items_center()
                    .gap(px(4.))
                    .child(if reactions {
                        view().child(dynamic(move || {
                            let choices = [Rail::Coins, Rail::Likes];
                            let available =
                                |choice: Rail| state.rows[choice as usize].with(|v| !v.is_empty());
                            if !choices.into_iter().any(available) {
                                return view().flex_shrink(1.).min_w_0().child(
                                    label(rail.label(), scale.section, tokens::INK)
                                        .font_weight(FontWeight::MEDIUM),
                                );
                            }
                            if phone && choices.into_iter().all(available) {
                                let focused =
                                    move |i: usize| self.focused(Focus::Mine(Section(choices[i])));
                                let reveal = reveal_focused(ctx, move || focused(0) || focused(1));
                                return SegmentedControl::new()
                                    .compact(true)
                                    .view(
                                        ctx,
                                        choices
                                            .into_iter()
                                            .map(|choice| {
                                                SegmentedItem::new(choice.label())
                                                    .with_test_id(Section(choice).id())
                                            })
                                            .collect(),
                                        move || usize::from(rail == Rail::Likes),
                                        focused,
                                        || true,
                                        move |i| {
                                            self.shell.note_touch_input();
                                            self.open_mine(Section(choices[i]));
                                        },
                                    )
                                    .element_ref(&reveal);
                            }
                            view().flex_row().children(
                                choices.into_iter().filter(|r| available(*r)).map(|choice| {
                                    heading(Section(choice), choice.label(), choice == rail)
                                }),
                            )
                        }))
                    } else {
                        view().flex_shrink(1.).min_w_0().child(
                            label(rail.label(), scale.section, tokens::INK)
                                .font_weight(FontWeight::MEDIUM),
                        )
                    })
                    .child(view().flex_1())
                    .child(dynamic(move || {
                        match state.shelf_action(self.shell.tv, rail) {
                            Some(Cloud) => Some(heading(Cloud, "云端历史", false)),
                            Some(PlayLater) => Some(heading(PlayLater, "播放全部", true)),
                            _ => None,
                        }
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
                                .child(label(all_title, scale.label, tokens::MUTED))
                                .child(icon(CHEVRON_RIGHT, 14., || tokens::MUTED.rgba())),
                            format!("{} {all_title}", rail.label()),
                            || false,
                        ),
                    ),
            )
            .child(dynamic(move || {
                let items = rows.get();
                let status = state.status[rail as usize];
                if items.is_empty() {
                    if status.get() == RailStatus::Loading {
                        return shelf.placeholder().into_element();
                    }
                    let title = match status.get() {
                        RailStatus::Loading => "加载中…",
                        RailStatus::Failed => "读取失败，请刷新",
                        RailStatus::Notice(message) => message,
                        RailStatus::SignIn if rail == Rail::Later => "登录后查看稍后再看",
                        RailStatus::SignIn => "登录后查看",
                        RailStatus::Ready => match rail {
                            Rail::History if self.shell.tv => "暂无观看记录",
                            Rail::History => "暂无未看完的视频",
                            Rail::Downloads => "暂无离线缓存",
                            Rail::Later => "暂无稍后再看",
                            _ => "暂无视频",
                        },
                    };
                    if !ctx.get().is_tv() {
                        return ui_nsh_widgets::mine::strip_empty(rail, title, scale.label)
                            .mx(px(if phone { 14. } else { 0. }))
                            .into_element();
                    }
                    return view()
                        .h(px(42.))
                        .justify_center()
                        .child(label(title, scale.meta, tokens::MUTED))
                        .into_element();
                }
                view()
                    .w_full()
                    .child(dynamic(move || {
                        let warning = match status.get() {
                            RailStatus::Notice(message) => Some(message),
                            RailStatus::Failed => Some("刷新失败，显示上次结果"),
                            _ => None,
                        };
                        warning.map(|message| {
                            label(message, scale.meta, tokens::MUTED).mx(px(if phone {
                                14.
                            } else {
                                0.
                            }))
                        })
                    }))
                    .child(self.shelf_items(shelf, rail, &items))
                    .into_element()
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
        let row = super::state::reveal_row(rail);
        let initial = state.offsets.get()[rail as usize];
        let offset = signal(initial);
        let covers = shelf.covers(offset);
        let visible_cols = shelf.visible_columns();
        let nearby = covers.get_untracked();
        state.reveal.begin_row(row, items.len(), visible_cols);
        let cards: Vec<View> = items
            .iter()
            .enumerate()
            .map(|(i, card)| {
                let cover = if matches!(card.target, Target::Offline(_)) {
                    card.cover.clone()
                } else {
                    catalog::thumbnail(card.cover.as_deref(), 480)
                };
                if self.shell.family == UiFamily::Phone
                    && nearby.contains(&i)
                    && let Some(url) = &cover
                    && !matches!(card.target, Target::Offline(_))
                {
                    drop(prefetch_image(url.clone()));
                }
                let identity = format!("{}|{}", card.target.key(), cover.as_deref().unwrap_or(""));
                let slot = state.reveal.slot(row, i, identity, cover.is_some());
                let entry = Video(rail, i);
                shelf.item_revealed(
                    &entry.id(),
                    video_item(card, cover),
                    card.preview()
                        .is_some()
                        .then_some(move || self.mine_options(rail, i)),
                    move || self.focused(Focus::Mine(entry)),
                    move || {
                        self.shell.note_touch_input();
                        self.open_mine(entry)
                    },
                    Some((
                        slot,
                        computed(move || covers.with(|window| window.contains(&i))),
                    )),
                )
            })
            .collect();
        state.reveal.flush();
        shelf.row(
            &format!("mine-strip-{}", rail.name()),
            initial,
            move |x| {
                offset.set(x);
                state.offsets.with(|v| v[rail as usize] = x);
                if x > 1. {
                    state.reveal.on_scroll();
                }
            },
            move || {
                self.shell.note_touch_input();
                state.reveal.on_scroll();
            },
            cards,
        )
    }
}
