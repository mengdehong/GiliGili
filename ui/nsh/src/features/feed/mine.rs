mod large_screen;
pub(super) mod space;
mod state;
use crate::policy::UiFamily;
mod strips;

use super::*;
use crate::kit::focus::{focus_chrome, reveal_focused};
use app_core::list::Progress;
pub(super) use state::State;
use std::num::NonZeroU64;

use Entry::*;
pub(super) use ui_nsh_widgets::mine::{Entry, Rail, header};
impl Browser {
    pub(super) fn mine_start(self) -> Focus {
        Focus::Mine(if self.shell.family == UiFamily::LargeScreen {
            Media
        } else if self.shell.secure_storage {
            Account
        } else {
            Settings
        })
    }

    fn open_mine(self, entry: Entry) {
        self.focus.set(Focus::Mine(entry));
        let state = self.mine_state;
        match entry {
            Media => state.scroll.scroll_to_offset(px(0.), true),
            AllReactions => {
                use mobile_client::creator::{Location, Shelf};
                if let Some(uid) = state.user.with_untracked(|u| u.id) {
                    let shelf = if state.reaction.get_untracked() == Rail::Coins {
                        Shelf::RecentCoins
                    } else {
                        Shelf::RecentLikes
                    };
                    self.open(Target::Creator(Location { uid, shelf }));
                }
            }
            Space | Favorites
                if self.shell.family == UiFamily::LargeScreen
                    && state.user.with_untracked(|u| u.id.is_none()) =>
            {
                self.select_rail(Primary::Account)
            }
            Account => self.select_rail(Primary::Account),
            Messages => self.sheet.set(Some(Sheet::Notifications)),
            Settings => self.select_rail(Primary::Settings),
            Section(Rail::Downloads) => self.select_rail(Primary::Downloads),
            Section(Rail::History) => self.select_rail(Primary::History),
            Section(Rail::Later) => self.go(library::section(1)),
            Favorites | AllFolders => self.go(library::section(2)),
            AllFollowing => self.open_grid(
                Browse::Social(mobile_client::social::Stream::Authors.into()),
                None,
            ),
            Creator(uid) => self.open(Target::Creator(uid.into())),
            Folder(id) => {
                use mobile_client::library::{Collection, Query};
                if let Some(uid) = self.main_uid()
                    && let Some(title) = state.preview.with_untracked(|preview| {
                        preview
                            .folders
                            .iter()
                            .find(|f| f.0 == id)
                            .map(|f| f.1.clone())
                    })
                {
                    self.go(Browse::Library(
                        Query::Collection(Collection::new(
                            uid,
                            app_core::favorites::SubscriptionId::Folder(id),
                        )),
                        title,
                    ));
                }
            }

            Cloud => self.go(library::section(3)),
            Space => {
                if let Some(uid) = state.user.with_untracked(|user| user.id) {
                    self.mine_focus.replace(Some(Focus::Mine(Space)));
                    if self.shell.policy_untracked().is_tablet() {
                        self.go(self.space.start(uid));
                    } else {
                        self.open(Target::Creator(uid.into()));
                    }
                }
            }
            Section(rail) => state.reaction.set(rail),
            PlayLater => state.play_later(self),
            Video(rail, index) => {
                if let Some(target) = state.rows[rail as usize]
                    .with_untracked(|rows| rows.get(index).map(|c| c.target.clone()))
                {
                    self.open(target);
                }
            }
        }
    }

    fn mine_button(
        self,
        entry: Entry,
        base: View,
        name: impl IntoReactive<SharedString>,
        active: impl Fn() -> bool + Copy + 'static,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(Focus::Mine(entry));
        focus_chrome(
            base.test_id(&entry.id())
                .element_ref(&reveal_focused(ctx, focused))
                .role(AccessibilityRole::Button)
                .label(name)
                .accessibility_state(move || selection(focused() || active()))
                .on_press(move || {
                    self.shell.note_touch_input();
                    self.open_mine(entry);
                }),
            ctx,
            focused,
            active,
            tokens::radius::MD,
        )
    }

    pub(super) fn refresh_mine(self) {
        self.mine_state.refresh.update(|v| *v = v.wrapping_add(1));
    }

    pub(super) fn mine(self) -> View {
        let state = self.mine_state;
        state.observe(self);
        if self.shell.family == UiFamily::LargeScreen {
            return self.media_library();
        }
        let shell = self.shell;
        view().test_id("mine-page").w_full().flex_1().child(
            scroll()
                .test_id("media-library")
                .flex_1()
                .content_offset(point(px(0.), px(state.offsets.get()[5])))
                .on_scroll(move |e: &ScrollEvent| {
                    state.offsets.with(|v| v[5] = e.offset.y.0.max(0.))
                })
                .on_scroll_drag_start(move |_: &Point<Points>| shell.note_touch_input())
                .child(
                    view()
                        .w_full()
                        .pb(px(18.))
                        .child(header(
                            state.user,
                            self.notices.total,
                            shell.secure_storage,
                            move |entry, base, title| {
                                self.mine_button(entry, base, title, || false)
                            },
                        ))
                        .child(self.library_sections()),
                ),
        )
    }

    fn mine_lines(self) -> Vec<Vec<Entry>> {
        let shell = self.shell;
        let state = self.mine_state;
        if shell.family == UiFamily::LargeScreen {
            return self.media_lines();
        }
        let mut first = vec![];
        if shell.secure_storage {
            first.push(Account);
            if state.user.with_untracked(|u| u.id.is_some()) {
                first.push(Space);
            }
            first.push(Favorites);
        }
        first.extend([Messages, Settings]);
        let mut lines = vec![first];
        for rail in ui_nsh_widgets::mine::strips(
            self.shell.secure_storage,
            Some(state.reaction.get_untracked()),
            self.shell.offline,
        ) {
            let n = state.rows[rail as usize].with_untracked(|cards| cards.len());
            let headings = match rail {
                Rail::History if shell.secure_storage => vec![Cloud, Section(rail)],

                Rail::Later if state.playable() => vec![PlayLater, Section(rail)],
                Rail::Coins | Rail::Likes => {
                    let available: Vec<_> = [Rail::Coins, Rail::Likes]
                        .into_iter()
                        .filter(|r| {
                            state.rows[*r as usize].with_untracked(|cards| !cards.is_empty())
                        })
                        .map(Section)
                        .collect();
                    if available.is_empty() {
                        continue;
                    }
                    available.into_iter().chain([AllReactions]).collect()
                }

                _ => vec![Section(rail)],
            };
            lines.push(headings);
            if n > 0 {
                lines.push((0..n).map(|i| Video(rail, i)).collect());
            }
        }
        lines.extend(state.preview.with_untracked(|p| p.lines()));
        lines
    }

    pub(super) fn mine_key(self, key: &str) -> bool {
        let current = self.focus.get_untracked();
        let nav = self.chrome.get_untracked();
        let ctx = self.shell.policy_untracked();
        let rail = Focus::Rail(Primary::Mine);
        let bottom = nav.uses_bottom(ctx);
        let lines = self.mine_lines();
        let last = lines
            .last()
            .and_then(|row| row.last())
            .copied()
            .map_or(rail, Focus::Mine);
        let next = match (current, key) {
            (Focus::Rail(item), "ok") => {
                self.select_rail(item);
                return true;
            }
            (Focus::Rail(_), "tab") => self.mine_start(),
            (Focus::Rail(_), "shiftTab") => last,
            (Focus::Rail(_), "up") if bottom => last,
            (Focus::Rail(_), "right") if !bottom => self.mine_start(),
            (Focus::Rail(_), "up" | "down") if !bottom => nav.adjacent(ctx, current, key == "down"),
            (Focus::Rail(_), "left" | "right") if bottom => {
                nav.adjacent(ctx, current, key == "right")
            }
            (Focus::Mine(Video(rail, i)), "menu") => {
                self.mine_options(rail, i);
                return true;
            }
            (Focus::Mine(entry), "ok") => {
                self.open_mine(entry);
                return true;
            }
            (Focus::Mine(entry), _) => {
                let (y, x) = lines
                    .iter()
                    .enumerate()
                    .find_map(|(i, line)| line.iter().position(|e| *e == entry).map(|x| (i, x)))
                    .unwrap_or_default();
                let to = |y: usize, x: usize| {
                    lines
                        .get(y)
                        .map_or(rail, |line| Focus::Mine(line[x.min(line.len() - 1)]))
                };
                match key {
                    "right" => to(y, x + 1),
                    "left" if !bottom && x == 0 => rail,
                    "left" => to(y, x.saturating_sub(1)),
                    "up" if y == 0 && self.shell.family == UiFamily::LargeScreen => {
                        Focus::Tool(SEARCH_TOOL)
                    }
                    "up" => to(y.saturating_sub(1), x),
                    "down" => to(y + 1, x),
                    "tab" if x + 1 < lines[y].len() => to(y, x + 1),
                    "tab" => to(y + 1, 0),
                    "shiftTab" if x > 0 => to(y, x - 1),
                    "shiftTab" if y > 0 => to(y - 1, usize::MAX),
                    "shiftTab" => rail,
                    _ => return false,
                }
            }
            _ => return false,
        };
        self.step_focus(current, next);
        true
    }
}
