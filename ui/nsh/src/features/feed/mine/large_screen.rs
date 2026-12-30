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
                sections(self.shell.caps.secure_storage)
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

    pub(in crate::features::feed) fn main_uid(self) -> Option<NonZeroU64> {
        self.mine_state.user.with(|u| u.id)
    }

    pub(in crate::features::feed) fn mine_top(self) {
        self.mine_state
            .scroll
            .scroll_to_offset(px(0.), !reduce_motion());
    }

    pub(in crate::features::feed) fn enter_mine(self) {
        use nsh_client::preferences::navigation::MineStart;
        let start = self
            .shell
            .preferences
            .with_untracked(|p| p.navigation.mine_start);
        if self
            .mine_state
            .user
            .with_untracked(|user| user.id.is_some())
        {
            match start {
                MineStart::Favorites => return self.open_mine(Favorites),
                MineStart::Profile => return self.open_mine(Space),
                MineStart::Media => {}
            }
        }
        self.go(Browse::Mine);
    }

    pub(in crate::features::feed) fn mine_tabs(self) -> usize {
        sections(self.shell.caps.secure_storage).len()
    }

    pub(in crate::features::feed) fn mine_primary(self, route: &Browse) -> Option<usize> {
        match route {
            Browse::Library(q, _) if q.favorites() => Some(1),
            Browse::Library(..) | Browse::History(_) => Some(0),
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
        let Some(&item) = sections(self.shell.caps.secure_storage).get(index) else {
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
        let tabs = sections(self.shell.caps.secure_storage);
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
        let tablet = ctx.get_untracked().is_tablet();
        let pull = animated_value(0.0);
        let pulling = signal(false);
        if tablet {
            effect(move || {
                if state.pending.get() == 0 {
                    pulling.set(false);
                }
            });
        }
        view()
            .relative()
            .flex_1()
            .min_h_0()
            .test_id("mine-page")
            .child(
                scroll()
                    .test_id("media-library")
                    .when(tablet, |v| {
                        v.refreshing(pulling)
                            .pull_value(&pull)
                            .refresh_indicator(Some(px(
                                ui_nsh_widgets::status::pull_refresh_height(),
                            )))
                            .on_refresh(move || {
                                pulling.set(true);
                                self.refresh_mine();
                            })
                    })
                    .element_ref(&state.scroll)
                    .flex_1()
                    .content_offset(point(px(0.), px(state.offsets.get()[5])))
                    .on_scroll(move |event: &ScrollEvent| {
                        let y = event.offset.y.0.max(0.);
                        state.offsets.with(|all| all[5] = y);
                        if y > 1. {
                            state.reveal.on_scroll();
                        }
                    })
                    .on_scroll_drag_start(move |_: &Point<Points>| {
                        self.shell.note_touch_input();
                        state.reveal.on_scroll();
                    })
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
                                    .child(
                                        self.shell
                                            .caps
                                            .secure_storage
                                            .then(|| self.account_strip()),
                                    )
                                    .child(self.library_sections(None)),
                            ),
                    ),
            )
            .child(tablet.then(|| ui_nsh_widgets::status::pull_refresh_indicator(pull, pulling)))
    }

    fn account_strip(self) -> View {
        let user = self.mine_state.user;
        let ctx = self.shell.ui_ctx;
        let row =
            ui_nsh_widgets::mine::account_strip(ctx, user, move || ctx.get().safe_width(), number);
        view()
            .w_full()
            .rounded(px(tokens::radius::SM))
            .border_1()
            .border_color(tokens::hairline)
            .bg(tokens::SURFACE)
            .child(self.mine_button(
                Account,
                row,
                if self.shell.tv {
                    "切换成员与游客"
                } else {
                    "主账号管理"
                },
                || false,
            ))
    }

    pub(super) fn media_lines(self) -> Vec<Vec<Entry>> {
        let mut lines = vec![sections(self.shell.caps.secure_storage).to_vec()];
        if self.shell.caps.secure_storage {
            lines.push(vec![Account]);
        }
        self.append_media_lines(&mut lines);
        lines
    }
}
