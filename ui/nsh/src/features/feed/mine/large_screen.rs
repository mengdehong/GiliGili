use super::*;
use crate::kit::tabs::TabItem;
use ui_model::design;

fn sections(secure: bool) -> &'static [Entry] {
    if secure {
        &[Media, Favorites, Space]
    } else {
        &[Media]
    }
}

impl Browser {
    pub(in crate::features::feed) fn mine_tools(self, current: Focus, key: &str) -> bool {
        let tv = self.shell.tv;
        if !(matches!(current, Focus::Tool(_)) || tv && matches!(key, "left" | "right")) {
            return false;
        }
        let mut row = Vec::new();
        if self.can_travel(false) {
            row.push(Focus::Tool(BACK_TOOL));
        }
        if self.can_travel(true) {
            row.push(Focus::Tool(FORWARD_TOOL));
        }
        if tv {
            row.extend(
                sections(self.shell.secure_storage)
                    .iter()
                    .copied()
                    .map(Focus::Mine),
            );
        }
        row.extend([SEARCH_TOOL, REFRESH_TOOL, RECORD_TOOL].map(Focus::Tool));
        let Some(index) = row.iter().position(|&item| item == current) else {
            return false;
        };
        let next = match (key, current) {
            ("ok", Focus::Tool(id)) => {
                self.select_tool(id);
                return true;
            }
            ("left" | "shiftTab", _) if index == 0 => Focus::Rail(Primary::Mine),
            ("left" | "shiftTab", _) => row[index - 1],
            ("right", _) if tv && index + 1 == row.len() => current,
            ("right" | "tab", _) => row
                .get(index + 1)
                .copied()
                .unwrap_or_else(|| self.mine_start()),
            ("down", _) => self.mine_start(),
            _ => return false,
        };
        self.step_focus(current, next);
        true
    }

    pub(in crate::features::feed) fn mine_tabs(self) -> usize {
        sections(self.shell.secure_storage).len()
    }

    pub(in crate::features::feed) fn mine_primary(self, route: &Browse) -> Option<usize> {
        match route {
            Browse::Library(q, _) if q.favorites() => Some(1),
            Browse::Library(..) | Browse::Saved(_) | Browse::History(_) => Some(0),
            Browse::Creator(q)
                if q.mine
                    || (!self.shell.policy_untracked().is_tablet()
                        && self.mine_state.user.with_untracked(|u| u.id) == Some(q.at.uid)) =>
            {
                Some(2)
            }
            _ => None,
        }
    }

    pub(in crate::features::feed) fn select_mine_section(self, index: usize) {
        let Some(&item) = sections(self.shell.secure_storage).get(index) else {
            return;
        };
        if self.route.get_untracked() == Browse::Mine {
            self.open_mine(item);
            return;
        }
        if item == Media {
            self.go(Browse::Mine);
        } else if self
            .route
            .with_untracked(|r| self.mine_primary(r) != Some(index))
        {
            let focus = self.focus.get_untracked();
            self.open_mine(item);
            if self.focus.get_untracked() == Focus::Mine(item) {
                self.focus.set(focus);
            }
        }
    }

    pub(in crate::features::feed) fn large_mine_toolbar(self) -> View {
        let tabs = sections(self.shell.secure_storage);
        view()
            .min_w_0()
            .flex_1()
            .items_center()
            .justify_center()
            .child(self.home_tabs.view(
                self.shell.ui_ctx,
                move || {
                    tabs.iter()
                        .zip(["媒体库", "收藏", "空间"])
                        .map(|(entry, title)| TabItem::new(title).with_test_id(entry.id()))
                        .collect()
                },
                move || {
                    self.route
                        .with(|route| self.mine_primary(route).unwrap_or_default())
                },
                move || {
                    tabs.iter().enumerate().position(|(i, e)| {
                        self.focused(Focus::Mine(*e)) || self.focused(Focus::Tool(MEDIA_TOOL + i))
                    })
                },
                move |index| {
                    self.shell.note_touch_input();
                    self.select_mine_section(index);
                },
            ))
    }

    pub(super) fn media_library(self) -> View {
        let state = self.mine_state;
        let ctx = self.shell.ui_ctx;
        let signed = move || state.user.with(|u| u.id.is_some());
        view().flex_1().min_h_0().test_id("mine-page").child(
            scroll()
                .test_id("media-library")
                .element_ref(&state.scroll)
                .flex_1()
                .content_offset(point(px(0.), px(state.offsets.get()[6])))
                .on_scroll(move |event: &ScrollEvent| {
                    state.offsets.with(|all| all[6] = event.offset.y.0.max(0.))
                })
                .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
                .child(
                    view()
                        .w_full()
                        .items_center()
                        .px(move || {
                            px(if ctx.get().safe_width() < 640. {
                                design::ITEM_GAP
                            } else {
                                design::PAGE_INSET
                            })
                        })
                        .py(px(16.))
                        .child(
                            view()
                                .w_full()
                                .gap(px(16.))
                                .child(self.shell.secure_storage.then(|| self.account_strip()))
                                .child(self.shelf(Rail::History))
                                .child(when(signed, move || self.shelf(Rail::Later)))
                                .child(dynamic(move || {
                                    let current = state.reaction.get();
                                    let available =
                                        state.rows[current as usize].with(|r| !r.is_empty());
                                    available.then(|| untracked(|| self.shelf(current)))
                                }))
                                .child(self.shell.offline.then(|| self.shelf(Rail::Downloads)))
                                .child(self.shelf(Rail::Saved)),
                        ),
                ),
        )
    }

    fn account_strip(self) -> View {
        let user = self.mine_state.user;
        let ctx = self.shell.ui_ctx;
        let scale = TypeScale::for_distance(ctx.get_untracked().distance);
        let row = view()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .p(px(10.))
            .child(dynamic(move || {
                rich::avatar(
                    user.get().avatar.as_deref(),
                    if ctx.get().is_tv() { 48. } else { 40. },
                )
                .into_element()
            }))
            .child(dynamic(move || {
                let profile = user.get();
                if profile.id.is_none() {
                    return view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .flex_1()
                        .min_w_0()
                        .child(
                            view()
                                .flex_1()
                                .min_w_0()
                                .gap(px(4.))
                                .child(label(
                                    if profile.name == "登录" {
                                        "登录哔哩哔哩".to_string()
                                    } else if profile.name.is_empty() {
                                        "正在读取主账号…".into()
                                    } else {
                                        profile.name
                                    },
                                    scale.section,
                                    tokens::INK,
                                ))
                                .child(when(
                                    move || ctx.get().safe_width() >= 520.,
                                    move || {
                                        label(
                                            "同步观看进度、稍后再看和收藏。",
                                            scale.meta,
                                            tokens::MUTED,
                                        )
                                    },
                                )),
                        )
                        .child(label("登录主账号", scale.label, tokens::ACCENT));
                }
                let details = [
                    profile.following.map(|v| format!("{} 关注", number(v))),
                    profile.followers.map(|v| format!("{} 粉丝", number(v))),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join("   ");
                view()
                    .flex_1()
                    .min_w_0()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        text(profile.name)
                            .flex_shrink(1.)
                            .min_w_0()
                            .text_size(px(scale.section))
                            .text_color(tokens::INK)
                            .font_weight(FontWeight::MEDIUM)
                            .number_of_lines(1),
                    )
                    .child(icon(CHEVRON_DOWN, 14., || tokens::MUTED.rgba()))
                    .child(
                        profile
                            .level
                            .map(|v| label(format!("LV{v}"), scale.meta, tokens::ACCENT)),
                    )
                    .child(
                        profile
                            .vip
                            .then(|| label("大会员", scale.meta, tokens::ACCENT)),
                    )
                    .child(profile.coins.map(|coin| {
                        when(
                            move || ctx.get().safe_width() >= 600.,
                            move || label(format!("硬币 {coin}"), scale.meta, tokens::MUTED),
                        )
                    }))
                    .child(view().flex_1())
                    .child(when(
                        move || ctx.get().safe_width() >= 690.,
                        move || label(details.clone(), scale.label, tokens::MUTED),
                    ))
                    .child(icon(MORE_HORIZ, 16., || tokens::MUTED.rgba()))
            }));
        view()
            .w_full()
            .rounded(px(tokens::radius::SM))
            .border_1()
            .border_color(tokens::hairline)
            .bg(tokens::SURFACE)
            .child(self.mine_button(Account, row, "主账号管理", || false))
    }

    fn shelf(self, rail: Rail) -> View {
        let state = self.mine_state;
        let rows = state.rows[rail as usize];
        let ctx = self.shell.ui_ctx;
        let scale = TypeScale::for_distance(ctx.get_untracked().distance);
        let shelf = crate::kit::media::MediaRail::new(ctx);
        let heading = move |entry: Entry, title: &'static str, active: bool| {
            self.mine_button(
                entry,
                view()
                    .flex_row()
                    .h(px(36.))
                    .px(px(6.))
                    .items_center()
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
                            move || state.user.with(|u| u.id.is_some()),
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
                            _ => "暂无视频",
                        }
                    };
                    return view()
                        .h(px(42.))
                        .justify_center()
                        .child(label(title, scale.meta, tokens::MUTED))
                        .into_element();
                }
                self.shelf_items(shelf, rail, &items).into_element()
            }))
    }

    pub(super) fn media_lines(self) -> Vec<Vec<Entry>> {
        let state = self.mine_state;
        let signed = state.user.with_untracked(|u| u.id.is_some());
        let mut lines = vec![sections(self.shell.secure_storage).to_vec()];
        if self.shell.secure_storage {
            lines.push(vec![Account]);
        }
        for rail in [
            Rail::History,
            Rail::Later,
            state.reaction.get_untracked(),
            Rail::Downloads,
            Rail::Saved,
        ] {
            let count = state.rows[rail as usize].with_untracked(|v| v.len());
            let mut heading = match rail {
                Rail::Later if !signed => continue,
                Rail::Downloads if !self.shell.offline => continue,
                Rail::History if signed => vec![Cloud],
                Rail::Later if state.playable() => vec![PlayLater],
                Rail::Coins | Rail::Likes if count == 0 => continue,
                Rail::Coins | Rail::Likes => [Rail::Coins, Rail::Likes]
                    .into_iter()
                    .filter(|r| state.rows[*r as usize].with_untracked(|v| !v.is_empty()))
                    .map(Section)
                    .collect(),
                _ => vec![],
            };
            heading.push(if matches!(rail, Rail::Coins | Rail::Likes) {
                AllReactions
            } else {
                Section(rail)
            });
            lines.push(heading);
            if count > 0 {
                lines.push((0..count).map(|i| Video(rail, i)).collect());
            }
        }
        lines
    }
}
