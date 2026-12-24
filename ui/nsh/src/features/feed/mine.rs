use super::*;
use crate::kit::{
    controls::{grouped_row, grouped_surface, icon_button},
    focus::focus_chrome,
};
use app_core::accounts::{Identity, Purpose};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    Account,
    Settings,
    Downloads,
    History,
    Favorites,
    Later,
    Saved,
    Cloud,
}

use Entry::*;

impl Entry {
    fn info(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Account => ("mine-account", "账号管理", PROFILE),
            Settings => ("mine-settings", "设置", SETTINGS),
            Downloads => ("mine-downloads", "离线缓存", DOWNLOAD),
            History => ("mine-history", "历史记录", HISTORY),
            Favorites => ("mine-favorites", "我的收藏", SAVE),
            Later => ("mine-later", "稍后再看", CLOCK),
            Saved => ("mine-saved", "本机片单", LIST),
            Cloud => ("mine-cloud", "云端历史", HISTORY),
        }
    }

    fn available(self, shell: Shell) -> bool {
        match self {
            Account | Favorites | Later | Cloud => shell.secure_storage,
            Downloads => shell.offline,
            _ => true,
        }
    }
}

const HEADER: [Entry; 2] = [Account, Settings];
const SHORTCUTS: [Entry; 4] = [Downloads, History, Favorites, Later];
const ROWS: [Entry; 2] = [Saved, Cloud];

fn identity(shell: Shell) -> View {
    let name = signal(String::from("账号"));
    let avatar = signal(None::<String>);
    let picture = Task::new();
    shell.load(
        Task::new(),
        Priority::Interactive,
        |app| {
            let snapshot = mobile_client::account::snapshot(app)
                .map_err(|_| RequestError::Retryable("读取账号失败".into()))?;
            let Identity::Saved(mid) = snapshot.selected[Purpose::Main.index()].1 else {
                return Ok(None);
            };
            Ok(Some((
                mid,
                snapshot
                    .accounts
                    .into_iter()
                    .find(|a| a.mid == mid)
                    .map(|a| a.name)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| format!("UID {mid}")),
            )))
        },
        move |result| match result {
            Ok(None) => name.set("点击登录".into()),
            Err(_) => name.set("账号暂不可用".into()),
            Ok(Some((mid, local))) => {
                name.set(local);
                shell.load(
                    picture,
                    Priority::Cover,
                    move |app| mobile_client::creator::profile(app, mid),
                    move |result| {
                        if let Ok(profile) = result
                            && profile.uid == mid
                        {
                            avatar.set(profile.avatar);
                            if !profile.name.trim().is_empty() {
                                name.set(profile.name);
                            }
                        }
                    },
                );
            }
        },
    );
    view()
        .flex_1()
        .min_w_0()
        .flex_row()
        .items_center()
        .gap(px(tokens::space::MD))
        .child(dynamic(move || {
            rich::avatar(avatar.get().as_deref(), 60.).into_element()
        }))
        .child(
            view()
                .flex_1()
                .min_w_0()
                .flex_col()
                .gap(px(4.))
                .child(
                    text(move || name.get())
                        .number_of_lines(1)
                        .text_size(move || {
                            px(TypeScale::for_distance(shell.ui_ctx.get().distance).page_title)
                        })
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(tokens::INK)),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .child(label("账号管理", 12., tokens::MUTED))
                        .child(icon(CHEVRON_RIGHT, 14., || rgb(tokens::MUTED))),
                ),
        )
}

impl Browser {
    pub(super) fn mine_start(self) -> Focus {
        Focus::Mine(if self.shell.secure_storage {
            Account
        } else {
            Settings
        })
    }

    fn open_mine(self, entry: Entry) {
        self.focus.set(Focus::Mine(entry));
        match entry {
            Account => self.select_rail(Primary::Account),
            Settings => self.select_rail(Primary::Settings),
            Downloads => self.select_rail(Primary::Downloads),
            History => self.select_rail(Primary::History),
            Saved => self.go(library::section(1)),
            Later => self.go(library::section(2)),
            Favorites => self.go(library::section(3)),
            Cloud => self.go(library::section(4)),
        }
    }

    fn press_mine(self, entry: Entry) {
        self.shell.note_touch_input();
        self.open_mine(entry);
    }

    pub(super) fn mine(self) -> View {
        let shell = self.shell;
        let ctx = shell.ui_ctx;
        let list = element_ref();
        effect(move || {
            if shell.keys.get()
                && let Focus::Mine(entry) = self.focus.get()
            {
                if HEADER.contains(&entry) {
                    list.scroll_to_offset(px(0.), false);
                } else if ROWS.contains(&entry) {
                    list.scroll_to_end(false);
                }
            }
        });
        let header = view()
            .flex_row()
            .items_center()
            .justify_between()
            .child(if shell.secure_storage {
                let button = view()
                    .flex_1()
                    .min_w_0()
                    .p(px(6.))
                    .test_id(Account.info().0)
                    .role(AccessibilityRole::Button)
                    .label("登录或管理账号")
                    .on_press(move || self.press_mine(Account))
                    .child(dynamic(move || {
                        shell.identity_epoch.get();
                        identity(shell)
                    }));
                focus_chrome(
                    button,
                    ctx,
                    move || self.focused(Focus::Mine(Account)),
                    || false,
                    tokens::radius::MD,
                )
            } else {
                view().child(label("我的", 18., tokens::INK))
            })
            .child(
                icon_button(
                    ctx,
                    SETTINGS,
                    "设置",
                    move || self.focused(Focus::Mine(Settings)),
                    || false,
                    move || self.press_mine(Settings),
                )
                .test_id(Settings.info().0),
            );
        let shortcuts = view().w_full().flex_row().children(
            SHORTCUTS
                .into_iter()
                .filter(move |entry| entry.available(shell))
                .map(move |entry| {
                    let (id, title, glyph) = entry.info();
                    let button = view()
                        .test_id(id)
                        .flex_1()
                        .min_w_0()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .h(px(78.))
                        .gap(px(7.))
                        .role(AccessibilityRole::Button)
                        .label(title)
                        .on_press(move || self.press_mine(entry))
                        .child(icon(glyph, 25., || rgb(tokens::ACCENT)))
                        .child(
                            text(title)
                                .number_of_lines(1)
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).meta)
                                })
                                .text_color(rgb(tokens::INK)),
                        );
                    focus_chrome(
                        button,
                        ctx,
                        move || self.focused(Focus::Mine(entry)),
                        || false,
                        tokens::radius::MD,
                    )
                }),
        );
        let rows = view().flex_col().children(
            ROWS.into_iter()
                .filter(move |entry| entry.available(shell))
                .map(move |entry| {
                    let (id, title, glyph) = entry.info();
                    grouped_row(
                        ctx,
                        Some(glyph),
                        title,
                        None,
                        icon(CHEVRON_RIGHT, 17., || rgb(tokens::MUTED)),
                        entry == Saved && Cloud.available(shell),
                        48.,
                        move || self.focused(Focus::Mine(entry)),
                        move || self.press_mine(entry),
                    )
                    .test_id(id)
                }),
        );
        view().test_id("mine-page").flex_1().w_full().child(
            scroll()
                .element_ref(&list)
                .flex_1()
                .on_scroll_drag_start(move |_: &Point<Points>| shell.note_touch_input())
                .child(
                    view().w_full().items_center().child(
                        view()
                            .w_full()
                            .max_w(px(tokens::space::SETTINGS_MAX_WIDTH))
                            .flex_col()
                            .p(px(tokens::space::LG))
                            .gap(px(tokens::space::LG))
                            .child(header)
                            .child(shortcuts)
                            .child(grouped_surface(ctx, rows)),
                    ),
                ),
        )
    }

    pub(super) fn mine_key(self, key: &str) -> bool {
        let ctx = self.shell.policy_untracked();
        let nav = self.chrome.get_untracked();
        let bottom = nav.uses_bottom(ctx);
        let current = self.focus.get_untracked();
        let entries = || {
            HEADER
                .into_iter()
                .chain(SHORTCUTS)
                .chain(ROWS)
                .filter(|e| e.available(self.shell))
        };
        let first = if self.shell.offline {
            Downloads
        } else {
            History
        };
        let last = if self.shell.secure_storage {
            Cloud
        } else {
            Saved
        };
        let rail = Focus::Rail(Primary::Mine);
        let next = match (current, key) {
            (Focus::Mine(entry), "ok") => {
                self.open_mine(entry);
                return true;
            }
            (Focus::Rail(item), "ok") => {
                self.select_rail(item);
                return true;
            }
            (Focus::Rail(_), "tab") => self.mine_start(),
            (Focus::Rail(_), "shiftTab") => Focus::Mine(last),
            (Focus::Rail(_), "up") if bottom => Focus::Mine(last),
            (Focus::Rail(_), "right") if !bottom => self.mine_start(),
            (Focus::Rail(_), "left" | "right") if bottom => {
                nav.adjacent(ctx, current, key == "right")
            }
            (Focus::Rail(_), "up" | "down") if !bottom => nav.adjacent(ctx, current, key == "down"),
            (Focus::Mine(entry), "tab") => entries()
                .skip_while(|&e| e != entry)
                .nth(1)
                .map_or(rail, Focus::Mine),
            (Focus::Mine(entry), "shiftTab") => entries()
                .take_while(|&e| e != entry)
                .last()
                .map_or(rail, Focus::Mine),
            (Focus::Mine(Account | Settings), "down") => Focus::Mine(first),
            (Focus::Mine(Saved), "down") => {
                if last == Saved {
                    rail
                } else {
                    Focus::Mine(last)
                }
            }
            (Focus::Mine(Cloud), "down") => rail,
            (Focus::Mine(_), "down") => Focus::Mine(Saved),
            (Focus::Mine(Cloud), "up") => Focus::Mine(Saved),
            (Focus::Mine(Saved), "up") => Focus::Mine(first),
            (Focus::Mine(_), "up") => self.mine_start(),
            (Focus::Mine(entry), "left")
                if entry == first || ROWS.contains(&entry) || current == self.mine_start() =>
            {
                if bottom {
                    current
                } else {
                    rail
                }
            }
            (Focus::Mine(entry), "left") => entries()
                .take_while(|&e| e != entry)
                .last()
                .map_or(current, Focus::Mine),
            (Focus::Mine(Account), "right") => Focus::Mine(Settings),
            (Focus::Mine(entry), "right") => entries()
                .skip_while(|&e| e != entry)
                .nth(1)
                .filter(|e| SHORTCUTS.contains(e))
                .map_or(current, Focus::Mine),
            _ => return false,
        };
        self.focus.set(next);
        true
    }
}
