use crate::kit::media::finished;
use app_core::{accounts::Identity, list::HistoryKey};

use super::*;
use std::collections::BTreeSet;

type Selection = Signal<BTreeSet<HistoryKey>>;

pub(super) fn keys(b: Browser) -> Vec<HistoryKey> {
    b.rows.with(|r| {
        let mut seen = BTreeSet::new();
        r.items
            .iter()
            .filter_map(|item| item.history_key.as_ref())
            .filter(|key| seen.insert(*key))
            .cloned()
            .collect()
    })
}

fn key_at(b: Browser, index: usize) -> Option<HistoryKey> {
    b.rows.with(|r| r.items.get(index)?.history_key.clone())
}

pub(super) fn toggle(b: Browser, index: usize, selected: Selection) {
    if let Some(key) = key_at(b, index) {
        selected.update(|set| {
            if !set.remove(&key) {
                set.insert(key);
            }
        });
    }
}

pub(super) fn presets(b: Browser, prefix: &'static str, selected: Selection) -> View {
    let active = signal(0usize);
    let available = computed(move || {
        b.revision.get();
        b.rows.with(|rows| {
            let mut sets = [BTreeSet::new(), BTreeSet::new()];
            for item in &rows.items {
                if let Some(key) = &item.history_key {
                    sets[0].insert(key.clone());
                    if finished(item.progress, item.duration) {
                        sets[1].insert(key.clone());
                    }
                }
            }
            sets
        })
    });
    view()
        .flex_row()
        .items_center()
        .gap(px(tokens::space::XS))
        .children(
            [("all", "全部"), ("completed", "已看完")]
                .into_iter()
                .enumerate()
                .map(move |(index, (id, label))| {
                    let empty = move || available.with(|sets| sets[index].is_empty());
                    let chosen = move || {
                        active.get() == index
                            && !empty()
                            && selected.with(|keys| available.with(|sets| sets[index] == *keys))
                    };
                    crate::kit::controls::pill_button(
                        b.shell.ui_ctx,
                        None,
                        label,
                        || false,
                        chosen,
                        move || {
                            b.shell.note_touch_input();
                            if empty() {
                                return;
                            }
                            if chosen() {
                                selected.set(BTreeSet::new());
                            } else {
                                active.set(index);
                                selected.set(available.with(|sets| sets[index].clone()));
                            }
                        },
                    )
                    .test_id(&format!("{prefix}-select-{id}"))
                    .label(move || {
                        format!(
                            "选择已加载的 {} 条{label}记录",
                            available.with(|sets| sets[index].len())
                        )
                    })
                    .px(px(tokens::space::SM))
                    .disabled(empty)
                    .opacity(move || if empty() { 0.45_f32 } else { 1. })
                }),
        )
}

#[test]
fn completed_history_uses_the_ninety_percent_boundary_and_explicit_status() {
    use app_core::list::Progress;
    use std::time::Duration;
    let total = Some(Duration::from_secs(10));
    let elapsed = |ms| Some(Progress::Elapsed(Duration::from_millis(ms)));
    assert!(finished(Some(Progress::Completed), None));
    assert!(finished(elapsed(9000), total));
    assert!(finished(elapsed(11000), total));
    assert!(!finished(elapsed(8999), total));
    assert!(!finished(elapsed(1), Some(Duration::ZERO)));
    assert!(!finished(elapsed(10000), None));
    assert!(!finished(None, total));
}

pub(super) fn mark(
    b: Browser,
    prefix: &'static str,
    index: impl Fn() -> usize + Copy + 'static,
    selected: Selection,
) -> View {
    let key = computed(move || {
        b.revision.get();
        key_at(b, index())
    });
    library::selection_overlay(
        b,
        prefix,
        index,
        move || key.with(Option::is_some),
        move || key.with(|k| k.as_ref().is_some_and(|k| selected.with(|s| s.contains(k)))),
        move || toggle(b, index(), selected),
    )
}

#[derive(Clone, Copy)]
enum Pending {
    Idle,
    Updating,
    Open(usize),
    Remove(usize),
    Queue(Option<usize>),
}

#[derive(Clone, PartialEq)]
struct Removal {
    identity: Identity,
    item: Option<(Vec<HistoryKey>, String)>,
}

#[derive(Clone, Copy)]
pub(super) struct Manager {
    pub(super) identity: Stored<Option<Identity>>,
    pub(super) editing: Signal<bool>,
    pub(super) list_mode: Signal<bool>,
    selected: Signal<BTreeSet<HistoryKey>>,
    removal: Signal<Option<Removal>>,
    approve: Signal<bool>,
    saving: Signal<bool>,
    failure: Signal<Option<String>>,
    write: Task,
    update: Task,
    pending: Stored<Pending>,
}

impl Manager {
    pub(super) fn new() -> Self {
        Self {
            identity: stored(None),
            editing: signal(false),
            list_mode: signal(false),
            selected: signal(BTreeSet::new()),
            removal: signal(None),
            approve: signal(false),
            saving: signal(false),
            failure: signal(None),
            write: Task::new(),
            update: Task::new(),
            pending: stored(Pending::Idle),
        }
    }

    pub(super) fn reset(self) {
        self.cancel_update();
        self.identity.replace(None);
        self.editing.set(false);
        self.selected.set(BTreeSet::new());
        self.removal.set(None);
        if self.saving.get_untracked() {
            self.write.cancel();
        }
        self.saving.set(false);
    }

    pub(super) fn cancel_update(self) {
        self.update.cancel();
        self.pending.replace(Pending::Idle);
    }

    pub(super) fn listen(self, browser: Browser) {
        let covered = stored(false);
        effect(move || {
            if browser.detail.is_open() {
                covered.replace(true);
                self.cancel_update();
            } else if covered.replace(false) {
                untracked(|| self.reconcile(browser));
            }
        });
    }

    // Wait for the player's ordered save before reusing a local history
    // target. Refresh the resume link, badge and removal key as one card.
    fn reconcile(self, browser: Browser) {
        let Browse::History(keyword) = browser.route.get_untracked() else {
            return;
        };
        let Some(identity) = self.identity.get() else {
            return;
        };
        let Some(newest) = browser.rows.with(|rows| {
            rows.items
                .iter()
                .filter_map(|c| c.history_key.as_ref().map(|k| k.kid))
                .max()
        }) else {
            return;
        };
        let client = browser.shell.client.get();
        self.pending.replace(Pending::Updating);
        self.update.start(async move {
            let result =
                catalog::history_changes(&client, identity, keyword, newest, MAX_CARDS).await;
            let pending = self.pending.replace(Pending::Idle);
            if self.identity.get() != Some(identity) {
                return;
            }
            let Ok(mut changes) = result else {
                browser.notify("暂时无法更新观看进度，请刷新");
                return;
            };
            if !changes.is_empty() {
                let updated = browser.rows.with(|rows| {
                    let mut updated = false;
                    for card in &mut rows.items {
                        if let Some(update) = changes.take(card) {
                            rows.keys.remove(&card.target.key());
                            rows.keys.insert(update.target.key());
                            *card = Rc::new(update);
                            updated = true;
                        }
                    }
                    updated
                });
                if updated {
                    browser.revision.update(|n| *n += 1);
                }
            }
            if browser.sheet.get_untracked().is_some()
                || browser.search.get_untracked()
                || self.confirming()
            {
                return;
            }
            match pending {
                Pending::Open(i) => browser.show(i),
                Pending::Remove(i) => browser.ask_remove(i),
                Pending::Queue(anchor) => browser.offer_queue(anchor),
                _ => {}
            }
        });
    }

    fn defer(self, action: Pending) -> bool {
        if matches!(self.pending.get(), Pending::Idle) {
            return false;
        }
        self.pending.replace(action);
        true
    }

    pub(super) fn opening(self, index: usize) -> bool {
        self.defer(Pending::Open(index))
    }

    pub(super) fn removing(self, index: usize) -> bool {
        self.defer(Pending::Remove(index))
    }

    pub(super) fn queuing(self, anchor: Option<usize>) -> bool {
        self.defer(Pending::Queue(anchor))
    }

    pub(super) fn confirming(self) -> bool {
        self.removal.with(Option::is_some)
    }

    pub(super) fn ask(self, card: Option<&Card>) {
        let Some(identity) = self.identity.get() else {
            return;
        };
        let item = if let Some(card) = card {
            let Some(key) = card.history_key.clone() else {
                return;
            };
            Some((vec![key], card.display_title().into_owned()))
        } else {
            None
        };
        self.failure.set(None);
        self.approve.set(false);
        self.removal.set(Some(Removal { identity, item }));
    }

    pub(super) fn toggle(self, b: Browser, index: usize) -> bool {
        if !self.editing.get_untracked() || b.shell.tv {
            return false;
        }
        toggle(b, index, self.selected);
        true
    }

    pub(super) fn mark(self, b: Browser, index: impl Fn() -> usize + Copy + 'static) -> View {
        mark(b, "history", index, self.selected)
    }

    pub(super) fn phone_tools(self, b: Browser) -> impl IntoElement {
        dynamic(move || {
            let route = b.route.get();
            let later = library::watch_later(&route);
            if (!later && !library::history(&route))
                || self.editing.get()
                || b.cloud_history.selecting.get()
                || b.watch_later_batch.selecting.get()
                || b.count.get() == 0
            {
                return None;
            }
            let list = self.list_mode.get();
            Some(
                view()
                    .flex_row()
                    .items_center()
                    .child(
                        crate::kit::controls::sized_icon_button(
                            b.shell.ui_ctx,
                            if list { MEDIA_IMAGE } else { LIST },
                            if list { "网格视图" } else { "列表视图" },
                            38.,
                            || false,
                            || false,
                            move || {
                                b.shell.note_touch_input();
                                self.list_mode.update(|v| *v = !*v);
                            },
                        )
                        .test_id("history-layout"),
                    )
                    .child(
                        (b.shell.caps.secure_storage && (later || b.cloud_history.can_manage(b)))
                            .then(move || {
                                crate::kit::controls::sized_icon_button(
                                    b.shell.ui_ctx,
                                    EDIT,
                                    "管理",
                                    38.,
                                    || false,
                                    || false,
                                    move || {
                                        b.shell.note_touch_input();
                                        if later {
                                            b.watch_later_batch.enter(b);
                                        } else {
                                            b.cloud_history.enter(b);
                                        }
                                    },
                                )
                                .test_id(if later {
                                    "watch-later-manage"
                                } else {
                                    "cloud-history-manage"
                                })
                            }),
                    ),
            )
        })
    }

    pub(super) fn batch(self, b: Browser) -> View {
        let has = move || {
            b.load.with(|state| matches!(state, FeedLoad::Idle))
                && self.selected.with(|s| !s.is_empty())
        };
        view()
            .flex_row()
            .items_center()
            .px(px(10.))
            .gap(px(6.))
            .h(px(46.))
            .when(!b.shell.policy_untracked().is_phone(), |v| {
                v.bg(tokens::CHROME)
            })
            .child(presets(b, "history", self.selected))
            .child(
                text(move || match self.selected.with(BTreeSet::len) {
                    0 => String::new(),
                    count => format!("已选 {count}"),
                })
                .flex_1()
                .text_color(tokens::ACCENT)
                .text_size(px(14.)),
            )
            .child(
                crate::kit::controls::pill_button(
                    b.shell.ui_ctx,
                    Some(ERASE),
                    "删除",
                    || false,
                    || false,
                    move || {
                        b.shell.note_touch_input();
                        let Some(identity) = self.identity.get() else {
                            return;
                        };
                        let keys: Vec<_> = self.selected.with_untracked(|set| {
                            keys(b).into_iter().filter(|k| set.contains(k)).collect()
                        });
                        if keys.is_empty() {
                            return;
                        }
                        let name = format!("已选 {} 条本机观看记录", keys.len());
                        self.failure.set(None);
                        self.approve.set(false);
                        self.removal.set(Some(Removal {
                            identity,
                            item: Some((keys, name)),
                        }));
                    },
                )
                .disabled(move || !has())
                .opacity(move || if has() { 1_f32 } else { 0.45_f32 })
                .test_id("history-delete-selected"),
            )
    }

    pub(super) fn back(self) -> bool {
        if self.removal.with_untracked(Option::is_some) {
            if !self.saving.get_untracked() {
                self.removal.set(None);
            }
            true
        } else if self.editing.get_untracked() {
            self.editing.set(false);
            self.selected.set(BTreeSet::new());
            true
        } else {
            false
        }
    }

    pub(super) fn intercept(self, browser: Browser, key: &str) -> bool {
        if self.removal.with_untracked(Option::is_none) {
            return false;
        }
        if !self.saving.get_untracked() {
            match key {
                "ok" if self.approve.get_untracked() => self.commit(browser),
                "ok" => self.removal.set(None),
                "left" | "up" => self.approve.set(false),
                "right" | "down" => self.approve.set(true),
                _ => {}
            }
        }
        true
    }

    fn commit(self, browser: Browser) {
        if self.saving.get_untracked() {
            return;
        }
        let Some(Removal { identity, item }) = self.removal.get_untracked() else {
            return;
        };
        if !matches!(browser.route.get_untracked(), Browse::History(_))
            || self.identity.get() != Some(identity)
            || !browser
                .load
                .with_untracked(|state| matches!(state, FeedLoad::Idle))
        {
            self.removal.set(None);
            browser.notify("观看记录来源已变更，请重新选择");
            return;
        }
        self.saving.set(true);
        self.failure.set(None);
        let client = browser.shell.client.get();
        self.write.start(async move {
            let key = item.map(|(key, _)| key);
            let result = client
                .write(move |app| nsh_client::history::delete(app, identity, key.as_deref()))
                .await;
            self.saving.set(false);
            match result {
                Ok(()) => {
                    // Re-read the store. A different process or a resumed video
                    // can make the original recency key obsolete.
                    browser.invalidate_history_views();
                    browser.reset();
                    browser.fetch(Load::Refresh);
                }
                Err(error) => {
                    self.failure.set(Some(describe(&error)));
                    self.approve.set(false);
                }
            }
        });
    }

    pub(super) fn dialog(self, browser: Browser) -> impl IntoElement {
        dynamic(move || {
            let removal = self.removal.get()?;
            let all = removal.item.is_none();
            let batch = removal
                .item
                .as_ref()
                .is_some_and(|(keys, _)| keys.len() > 1);
            let title = if all {
                "清空本机观看历史？"
            } else if batch {
                "移除所选观看记录？"
            } else {
                "移除这条观看记录？"
            };
            let target = match removal.identity {
                Identity::Saved(_) => "当前历史账号",
                Identity::Guest => "游客",
            };
            let description = if all {
                format!(
                    "将移除{target}在本机的全部观看记录及续播进度，包括未加载和筛选隐藏的记录。云端记录、离线文件和离线进度将保留。"
                )
            } else {
                format!(
                    "同时移除{target}在本机的对应续播进度。云端记录、离线文件和离线进度将保留。"
                )
            };
            Some(ui_nsh_widgets::library_list::history_confirmation(
                browser.shell.ui_ctx,
                title,
                removal.item.map(|(_, name)| name),
                description,
                (self.saving, self.failure),
                move |approve| browser.shell.keys.get() && self.approve.get() == approve,
                move |approve| {
                    browser.shell.note_touch_input();
                    if approve {
                        self.commit(browser);
                    } else {
                        self.back();
                    }
                },
            ))
        })
    }
}

fn local_time(at: Option<i64>) -> Option<chrono::DateTime<chrono::Local>> {
    Some(
        chrono::DateTime::from_timestamp(at.filter(|&value| value > 0)?, 0)?
            .with_timezone(&chrono::Local),
    )
}

pub(super) fn time(at: Option<i64>, list: bool, width: f32) -> Option<String> {
    let date = local_time(at)?;
    let today = chrono::Local::now().date_naive();
    if date.date_naive() > today {
        return None;
    }
    if list || width >= 235. {
        return Some(ui_model::format::history_viewed(date, today, !list));
    }
    let pattern = if date.date_naive() == today || Some(date.date_naive()) == today.pred_opt() {
        "%H:%M"
    } else if width < 190. {
        "%m-%d"
    } else {
        "%m-%d %H:%M"
    };
    Some(date.format(pattern).to_string())
}

#[derive(PartialEq, Default)]
pub(super) struct Sections {
    cells: Vec<Option<usize>>,
    positions: Vec<usize>,
    headers: Vec<(usize, &'static str)>,
}

impl Sections {
    pub(super) fn new(
        times: impl Iterator<Item = Option<i64>>,
        columns: usize,
        today: chrono::NaiveDate,
    ) -> Self {
        let mut days = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
        for (i, at) in times.enumerate() {
            let day = local_time(at).map(|d| d.date_naive());
            let group = match day {
                Some(day) if day == today => 0,
                Some(day) if Some(day) == today.pred_opt() => 1,
                Some(day) if day < today => 2,
                _ => 3,
            };
            days[group].push(i);
        }
        let mut sections = Self {
            positions: vec![0; days.iter().map(Vec::len).sum()],
            ..Self::default()
        };
        for (day, items) in ["今天", "昨天", "更早", "未注明日期"].into_iter().zip(days)
        {
            if items.is_empty() {
                continue;
            }
            let start = sections.cells.len().next_multiple_of(columns);
            sections.cells.resize(start, None);
            sections.headers.push((start, day));
            for index in items {
                sections.positions[index] = sections.cells.len();
                sections.cells.push(Some(index));
            }
        }
        sections
    }

    pub(super) fn len(&self) -> usize {
        self.cells.len()
    }

    pub(super) fn item(&self, cell: usize) -> Option<usize> {
        self.cells.get(cell).copied().flatten()
    }

    pub(super) fn position(&self, index: usize) -> usize {
        self.positions.get(index).copied().unwrap_or_default()
    }

    pub(super) fn nearest(&self, cell: usize) -> usize {
        self.cells
            .get(..=cell)
            .and_then(|s| s.iter().rev().flatten().next())
            .copied()
            .unwrap_or_default()
    }

    pub(super) fn heading(&self, cell: usize, columns: usize) -> Option<&'static str> {
        self.headers
            .iter()
            .find(|(start, _)| cell / columns == start / columns)
            .map(|(start, title)| if cell == *start { *title } else { "" })
    }
}

#[test]
fn history_sections_keep_source_indices_across_partial_rows_and_reflow() {
    let today = chrono::Local::now();
    let times = [
        Some((today - chrono::Days::new(1)).timestamp()),
        Some(today.timestamp()),
        None,
        Some((today - chrono::Days::new(2)).timestamp()),
        Some((today + chrono::Days::new(1)).timestamp()),
        Some(0),
    ];
    let grid = Sections::new(times.into_iter(), 2, today.date_naive());
    assert_eq!(
        grid.cells,
        [
            Some(1),
            None,
            Some(0),
            None,
            Some(3),
            None,
            Some(2),
            Some(4),
            Some(5)
        ]
    );
    assert_eq!(grid.heading(0, 2), Some("今天"));
    assert_eq!(grid.heading(2, 2), Some("昨天"));
    assert_eq!(grid.heading(4, 2), Some("更早"));
    assert_eq!(grid.heading(6, 2), Some("未注明日期"));
    assert_eq!(grid.nearest(1), 1);
    assert_eq!(grid.nearest(3), 0);
    let list = Sections::new(times.into_iter(), 1, today.date_naive());
    assert_eq!(
        list.cells,
        [Some(1), Some(0), Some(3), Some(2), Some(4), Some(5)]
    );
    for i in 0..times.len() {
        assert_eq!(grid.item(grid.position(i)), list.item(list.position(i)));
    }
}
