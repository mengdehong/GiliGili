mod large_screen;
pub(super) mod space;
mod state;
use crate::policy::UiFamily;
mod strips;

use super::*;
use crate::kit::focus::{focus_chrome, reveal_focused};
pub(super) use state::State;
use std::num::NonZeroU64;

use Entry::*;
pub(super) use ui_nsh_widgets::mine::{Entry, Rail, header};
impl Browser {
    pub(super) fn mine_start(self) -> Focus {
        Focus::Mine(if self.shell.family == UiFamily::LargeScreen {
            Media
        } else if self.shell.caps.secure_storage {
            Account
        } else {
            Settings
        })
    }

    pub(super) fn open_mine(self, entry: Entry) {
        self.focus.set(Focus::Mine(entry));
        let state = self.mine_state;
        match entry {
            Media => state.scroll.scroll_to_offset(px(0.), true),
            AllReactions => {
                use nsh_client::creator::{Location, Shelf};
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
            Section(Rail::Downloads) => {
                if self.shell.caps.offline {
                    self.sheet.set(Some(Sheet::Downloads));
                }
            }
            Section(Rail::History) => {
                self.entered_from_mine.set(true);
                self.history_page();
            }
            Section(Rail::Later) => {
                self.entered_from_mine.set(true);
                self.go(library::section(1));
            }
            Favorites | AllFolders => {
                self.entered_from_mine.set(true);
                self.go(library::section(2));
            }
            AllFollowing => self.open_grid(
                Browse::Social(nsh_client::social::Stream::Authors.into()),
                None,
            ),
            Creator(uid) => self.open(Target::Creator(uid.into())),
            Folder(id) => {
                use nsh_client::library::{Collection, FolderKey, Query, Sort};
                if let Some(uid) = self.main_uid()
                    && let Some(title) = state.preview.with_untracked(|preview| {
                        preview
                            .folders
                            .iter()
                            .find(|f| f.0 == id)
                            .map(|f| f.1.clone())
                    })
                {
                    let query = if self.shell.policy_untracked().is_tv() {
                        Query::Favorites {
                            folder: Some(FolderKey { account: uid, id }),
                            order: Sort::Added,
                            keyword: String::new(),
                        }
                    } else {
                        Query::Collection(Collection::new(
                            uid,
                            app_core::favorites::SubscriptionId::Folder(id),
                        ))
                    };
                    self.entered_from_mine.set(true);
                    self.go(Browse::Library(query, title));
                }
            }

            Cloud => {
                self.entered_from_mine.set(true);
                self.go(library::section(3));
            }
            Space => {
                if let Some(uid) = state.user.with_untracked(|user| user.id) {
                    self.mine_focus.replace(Some(Focus::Mine(Space)));
                    if !self.shell.tv {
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
                    if rail == Rail::Later && matches!(target, Target::Online(_)) {
                        self.detail.start_watch_later(target);
                    } else {
                        self.open(target);
                    }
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

    pub(super) fn mine_header(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .test_id("mine-header")
            .w_full()
            .flex_none()
            .border_b_1()
            .border_color(tokens::hairline)
            .pt(move || px(ctx.get().overscan_padding().top))
            .pl(move || px(self.left_inset()))
            .pr(move || px(ctx.get().overscan_padding().right))
            .child(header(
                self.mine_state.user,
                self.notices.total,
                self.shell.caps.secure_storage,
                move |entry, base, title| self.mine_button(entry, base, title, || false),
            ))
    }

    pub(super) fn mine(self) -> View {
        let state = self.mine_state;
        state.observe(self);
        if self.shell.family == UiFamily::LargeScreen {
            return self.media_library();
        }
        let shell = self.shell;
        let viewport = element_ref();
        view().test_id("mine-page").w_full().flex_1().child(
            scroll()
                .element_ref(&viewport)
                .test_id("media-library")
                .scrollable(move || !self.covered())
                .flex_1()
                .content_offset(point(px(0.), px(state.offsets.get()[5])))
                .on_scroll(move |e: &ScrollEvent| {
                    let y = e.offset.y.0.max(0.);
                    state.offsets.with(|v| v[5] = y);
                    if y > 1. {
                        state.reveal.on_scroll();
                    }
                })
                .on_scroll_drag_start(move |_: &Point<Points>| {
                    shell.note_touch_input();
                    state.reveal.on_scroll();
                })
                .child(
                    view()
                        .w_full()
                        .pb(px(18.))
                        .child(self.library_sections(Some(viewport))),
                ),
        )
    }

    fn shows_later(self) -> bool {
        self.shell.caps.secure_storage
            && (!self.shell.tv || self.mine_state.user.with(|u| u.id.is_some()))
    }

    fn append_media_lines(self, lines: &mut Vec<Vec<Entry>>) {
        let state = self.mine_state;
        for rail in ui_nsh_widgets::mine::strips(
            untracked(|| self.shows_later()),
            Some(state.reaction.get_untracked()),
            self.shell.caps.offline,
        ) {
            let count = state.rows[rail as usize].with_untracked(|cards| cards.len());
            let headings = match rail {
                Rail::Coins | Rail::Likes => {
                    if count == 0 {
                        continue;
                    }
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
                _ => untracked(|| state.shelf_action(self.shell.tv, rail))
                    .into_iter()
                    .chain([Section(rail)])
                    .collect(),
            };
            lines.push(headings);
            if count > 0 {
                lines.push((0..count).map(|i| Video(rail, i)).collect());
            }
        }
        lines.extend(state.preview.with_untracked(|p| p.lines()));
    }

    fn mine_lines(self) -> Vec<Vec<Entry>> {
        let shell = self.shell;
        let state = self.mine_state;
        if shell.family == UiFamily::LargeScreen {
            return self.media_lines();
        }
        let mut first = vec![];
        if shell.caps.secure_storage {
            first.push(Account);
            if state.user.with_untracked(|u| u.id.is_some()) {
                first.push(Space);
            }
            first.push(Favorites);
        }
        first.extend([Messages, Settings]);
        let mut lines = vec![first];
        self.append_media_lines(&mut lines);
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
            (Focus::Rail(_), "up" | "down") if !bottom => nav.adjacent(current, key == "down"),
            (Focus::Rail(_), "left" | "right") if bottom => nav.adjacent(current, key == "right"),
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
