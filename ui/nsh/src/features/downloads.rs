mod filter;
mod large_screen;
use crate::policy::UiFamily;
use large_screen::Section;
mod menu;
mod rows;

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};
use ui_nsh_widgets::downloads::{Filter, filters};

use app_core::offline::Key;
use mobile_client::downloads::{Downloads, Row, Snapshot, State};

use super::feed::{Browser, PageRail};
use super::*;
use crate::{
    kit::{
        controls::{ButtonVariant, button},
        navigation::{actions, toolbar, toolbar_button},
        sheet::{confirmation_dialog, confirmation_key},
        status::Notice,
    },
    picker::Picker,
    tokens::{self, TypeScale},
};
use menu::Menu;
use mobile_client::catalog::Target;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Focus {
    Section,
    Back,
    Search,
    Empty,
    Actions,
    Refresh,
    Row(Key, bool),
}

#[derive(Clone, PartialEq, Eq)]
enum Confirmation {
    Remove(Key),
    Resume,
    ClearPositions,
    ClearCompleted(Vec<Key>),
}

enum Operation {
    Remove(Key),
    Pause(Key),
    Resume(Key),
    SetPaused(bool),
    ClearPositions,
    ClearCompleted(Vec<Key>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ManagerWork {
    InitialLoading,
    Idle,
    Operating,
    UpdatingMetadata,
}

impl ManagerWork {
    fn is_loading(self) -> bool {
        matches!(self, Self::InitialLoading)
    }

    fn is_busy(self) -> bool {
        matches!(self, Self::Operating | Self::UpdatingMetadata)
    }

    fn is_updating(self) -> bool {
        matches!(self, Self::UpdatingMetadata)
    }
}

#[derive(Clone)]
enum ManagerModal {
    None,
    Search,
    ActionMenu(Rc<RefCell<Option<Menu>>>),
    Confirm(Confirmation),
}

impl PartialEq for ManagerModal {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::None, Self::None) | (Self::Search, Self::Search) => true,
            (Self::ActionMenu(a), Self::ActionMenu(b)) => Rc::ptr_eq(a, b),
            (Self::Confirm(a), Self::Confirm(b)) => a == b,
            _ => false,
        }
    }
}

impl ManagerModal {
    fn is_open(&self) -> bool {
        match self {
            Self::None => false,
            Self::Search | Self::ActionMenu(_) | Self::Confirm(_) => true,
        }
    }
}

#[derive(Clone, Copy)]
struct Manager {
    nav: detail::Navigation,
    modal: Signal<ManagerModal>,
    picker: Picker,
    rail: PageRail,
    shell: Shell,
    service: Stored<Option<Downloads>>,
    rows: Signal<Vec<Row>>,
    phase: Signal<Filter>,
    sample: Stored<Option<(Key, u64, Instant)>>,
    speed: Signal<Option<(Key, u64)>>,
    section: Signal<Option<Section>>,
    other_rows: Stored<Vec<Row>>,
    counts: Signal<(usize, usize)>,
    hidden_complete: Stored<Vec<Row>>,
    filter: filter::Search,
    focus: Signal<Focus>,
    error: Signal<Option<String>>,
    operation_note: Signal<Option<String>>,
    work: Signal<ManagerWork>,
    update: Task,
    confirm_action: Signal<bool>,
    list: ElementRef,
    read: Task,
    write: Task,
    poll: Stored<Option<Spawned<()>>>,
    active: Signal<bool>,
}

pub(super) fn page(
    shell: Shell,
    browser: Browser,
    covered: impl Fn() -> bool + Copy + 'static,
    nav: detail::Navigation,
    close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let work = signal(ManagerWork::InitialLoading);
    let manager = Manager {
        rail: PageRail::new(Some(browser), Primary::Mine, move || work.get().is_busy()),
        shell,
        nav,
        modal: signal(ManagerModal::None),
        picker: Picker::for_shell(shell),
        service: stored(shell.client.get().downloads()),
        phase: signal(Filter::All),
        sample: stored(None),
        speed: signal(None),
        rows: signal_with(Vec::new(), SignalEquals::Never),
        other_rows: stored(Vec::new()),
        section: signal((shell.family == UiFamily::LargeScreen).then_some(Section::Cached)),
        counts: signal((0, 0)),
        hidden_complete: stored(Vec::new()),
        filter: filter::Search::new(),
        focus: signal(Focus::Back),
        error: signal(None),
        operation_note: signal(None),
        work,
        update: Task::new(),
        confirm_action: signal(false),
        list: element_ref(),
        read: Task::new(),
        write: Task::new(),
        poll: stored(None),
        active: signal(false),
    };
    let empty = computed(move || manager.rows.with(Vec::is_empty));
    effect(move || {
        let active = !covered() && lifecycle() != Lifecycle::Background;
        manager.active.set(active);
        manager.stop_poll();
        manager.read.cancel();
        if active {
            untracked(|| manager.refresh());
        } else {
            manager.cancel_update();
        }
    });
    on_host_event("giligili.key", move |event| {
        if manager.active.get_untracked()
            && !covered()
            && let Some(key) = event.as_str()
        {
            manager.key(step_key(key, false), close);
        }
    });
    on_back_press(move || {
        if !manager.active.get_untracked() || covered() {
            return false;
        }
        manager.back(close);
        true
    });
    let ctx = shell.ui_ctx;
    let inline = move || {
        shell.family == UiFamily::LargeScreen
            && ctx.get().safe_width() >= 540.
            && !manager.filtered()
    };
    view()
        .size_full()
        .bg(tokens::BG)
        .accessibility_elements_hidden(covered)
        .style_when(covered, |s| s.invisible())
        .child(
            view()
                .flex_1()
                .flex_col()
                .accessibility_elements_hidden(move || manager.modal())
                .child(toolbar(
                    ctx,
                    toolbar_button(
                        ctx,
                        BACK,
                        "返回",
                        move || manager.focused(&Focus::Back),
                        || false,
                        move || {
                            shell.note_touch_input();
                            manager.back(close);
                        },
                    ),
                    when(inline, move || manager.sections()).otherwise(move || {
                        text(move || manager.title())
                            .text_size(move || {
                                px(TypeScale::for_distance(ctx.get().distance).section)
                            })
                            .text_color(tokens::INK)
                            .font_weight(FontWeight::SEMIBOLD)
                            .number_of_lines(1)
                    }),
                    actions()
                        .child(
                            toolbar_button(
                                ctx,
                                SEARCH,
                                "搜索离线下载",
                                move || manager.focused(&Focus::Search),
                                move || manager.filtered(),
                                move || {
                                    shell.note_touch_input();
                                    manager.start_search();
                                },
                            )
                            .test_id("downloads-search"),
                        )
                        .child(
                            toolbar_button(
                                ctx,
                                LIST,
                                "连播与下载管理",
                                move || manager.focused(&Focus::Actions),
                                || false,
                                move || {
                                    shell.note_touch_input();
                                    manager.offer(None);
                                },
                            )
                            .test_id("downloads-actions"),
                        )
                        .child(toolbar_button(
                            ctx,
                            REFRESH,
                            "刷新下载",
                            move || manager.focused(&Focus::Refresh),
                            || false,
                            move || {
                                shell.note_touch_input();
                                manager.refresh();
                            },
                        )),
                ))
                .child(
                    manager.rail.body(
                        ctx,
                        view()
                            .flex_1()
                            .min_h_0()
                            .child(when(
                                move || shell.family == UiFamily::LargeScreen && !inline(),
                                move || {
                                    view()
                                        .pl(px(tokens::space::SM))
                                        .pr(move || {
                                            px(ctx.get().overscan_padding().right
                                                + tokens::space::SM)
                                        })
                                        .child(manager.sections())
                                },
                            ))
                            .child((shell.family == UiFamily::Phone).then(|| {
                                filters(ctx, manager.phase, move |phase| {
                                    if manager.work.get_untracked().is_busy()
                                        || manager.phase.get_untracked() == phase
                                    {
                                        return;
                                    }
                                    shell.note_touch_input();
                                    manager.phase.set(phase);
                                    manager.list.scroll_to_offset(px(0.), false);
                                    manager.refresh();
                                })
                            }))
                            .child(when(move || !empty.get(), move || manager.summary()))
                            .child(
                                manager
                                    .content()
                                    .flex_1()
                                    .min_h_0()
                                    .pr(move || px(ctx.get().overscan_padding().right))
                                    .pb(move || px(ctx.get().overscan_padding().bottom))
                                    .child(dynamic(move || {
                                        if manager.work.get().is_loading() && empty.get() {
                                            return Notice::Loading
                                                .panel(ctx, "正在读取离线任务", None)
                                                .into_element();
                                        }
                                        if empty.get() {
                                            return manager.empty_view().into_element();
                                        }
                                        manager.list().into_element()
                                    })),
                            )
                            .child(when(
                                move || manager.message().is_some() && !empty.get(),
                                move || {
                                    view()
                                        .pl(px(tokens::space::LG))
                                        .pr(move || {
                                            px(ctx.get().overscan_padding().right
                                                + tokens::space::LG)
                                        })
                                        .pb(move || {
                                            px(ctx.get().overscan_padding().bottom
                                                + tokens::space::SM)
                                        })
                                        .pt(px(tokens::space::SM))
                                        .bg(tokens::CHROME)
                                        .border_t_1()
                                        .border_color(tokens::hairline)
                                        .child(label(
                                            move || manager.message().unwrap_or_default(),
                                            14.,
                                            tokens::MUTED,
                                        ))
                                },
                            )),
                        covered,
                    ),
                ),
        )
        .child(dynamic(move || match manager.modal.get() {
            ManagerModal::None => None,
            ManagerModal::Search => Some(manager.search_dialog().into_element()),
            ManagerModal::ActionMenu(_) => Some(
                manager
                    .picker
                    .view(
                        move || manager.dismiss(),
                        move |index| manager.choose(index),
                    )
                    .into_element(),
            ),
            ManagerModal::Confirm(confirmation) => {
                Some(manager.dialog(confirmation).into_element())
            }
        }))
}

impl Manager {
    fn activate_empty(self) {
        if self.work.get_untracked().is_loading() {
            return;
        }
        if self.filtered() && self.message().is_none() {
            self.filter_by("");
        } else {
            self.refresh();
        }
    }

    fn empty_view(self) -> View {
        let ctx = self.shell.ui_ctx;
        let no_matches = move || self.filtered() && self.message().is_none();
        let notice = if self.error.get().is_some() {
            Notice::Error
        } else {
            Notice::Empty
        };
        notice
            .panel(
                ctx,
                move || {
                    self.message().unwrap_or_else(|| {
                        if self.filtered() {
                            "没有匹配的离线任务".into()
                        } else {
                            match self.section.get() {
                                Some(Section::Cached) => "暂无已缓存媒体",
                                Some(Section::Queue) => "暂无下载任务",
                                None => "暂无下载，可在视频详情页添加",
                            }
                            .into()
                        }
                    })
                },
                None,
            )
            .child(
                button(
                    ctx,
                    None,
                    move || {
                        if no_matches() {
                            "清除搜索"
                        } else {
                            "刷新"
                        }
                    },
                    ButtonVariant::Outlined,
                    move || self.focused(&Focus::Empty),
                    || false,
                    move || !self.work.get().is_busy(),
                    move || self.activate_empty(),
                )
                .test_id("downloads-empty-action"),
            )
    }

    fn message(self) -> Option<String> {
        self.error.get().or_else(|| self.operation_note.get())
    }

    fn modal(self) -> bool {
        self.modal.with(ManagerModal::is_open)
    }

    fn focused(self, focus: &Focus) -> bool {
        self.shell.keys.get() && !self.rail.focused() && !self.modal() && self.focus.get() == *focus
    }

    fn stop_poll(self) {
        if let Some(timer) = self.poll.replace(None) {
            timer.cancel();
        }
    }

    fn refresh(self) {
        if self.work.get_untracked().is_busy() || !self.active.get_untracked() {
            return;
        }
        self.stop_poll();
        let Some(service) = self.service.get() else {
            self.work.set(ManagerWork::Idle);
            self.error
                .set(Some("离线队列暂时不可用，请重新打开应用".into()));
            return;
        };
        let term = self.filter.term.get_untracked();
        let query = term.clone();
        self.shell.load(
            self.read,
            Priority::Background,
            move |_| service.snapshot(&query),
            move |result| {
                if self.filter.term.get_untracked() != term {
                    return;
                }
                if self.work.get_untracked().is_loading() {
                    self.work.set(ManagerWork::Idle);
                }
                if !self.active.get_untracked() {
                    return;
                }
                match result {
                    Err(_) => self.error.set(Some("无法读取离线任务，请刷新重试".into())),
                    Ok(snapshot) => self.apply(snapshot),
                }
            },
        );
    }

    fn apply(self, mut snapshot: Snapshot) {
        let previous = self.focus.get_untracked();
        let old_index = match &previous {
            Focus::Row(key, _) => self
                .rows
                .with(|rows| rows.iter().position(|row| row.key == *key))
                .unwrap_or(0),
            _ => 0,
        };
        let running = poll_needed(&snapshot.rows);
        let now = Instant::now();
        let sample = snapshot
            .rows
            .iter()
            .find(|row| row.state == State::Downloading)
            .map(|row| (row.key.clone(), row.progress.bytes, now));
        let prior_sample = self.sample.replace(sample.clone());
        self.speed.set(sample.zip(prior_sample).and_then(
            |((key, bytes, _), (last, before, time))| {
                let seconds = now.duration_since(time).as_secs_f64();
                (key == last && seconds >= 0.25)
                    .then(|| (key, (bytes.saturating_sub(before) as f64 / seconds) as u64))
            },
        ));
        let phase = self.phase.get_untracked();
        snapshot
            .rows
            .retain(|row| phase.includes(rows::phase(&row.state)));
        if let Some(section) = self.section.get_untracked() {
            let (visible, other) = section.split(snapshot.rows);
            self.counts.set(match section {
                Section::Cached => (visible.len(), other.len()),
                Section::Queue => (other.len(), visible.len()),
            });
            snapshot.rows = visible;
            self.other_rows.replace(other);
        }
        self.hidden_complete.replace(snapshot.hidden_complete);
        if previous == Focus::Empty
            && let Some(first) = snapshot.rows.first()
        {
            self.focus.set(Focus::Row(first.key.clone(), false));
        }
        if let Focus::Row(key, action) = previous
            && !snapshot.rows.iter().any(|row| row.key == key)
        {
            self.focus.set(
                snapshot
                    .rows
                    .get(old_index.min(snapshot.rows.len().saturating_sub(1)))
                    .map_or(Focus::Empty, |row| Focus::Row(row.key.clone(), action)),
            );
        }
        if let ManagerModal::Confirm(Confirmation::Remove(key)) = self.modal.get_untracked()
            && !snapshot.rows.iter().any(|row| row.key == key)
        {
            self.modal.set(ManagerModal::None);
        }
        self.error.set(
            snapshot
                .notice
                .map(|_| "离线队列写入失败，请检查剩余空间后重试".into()),
        );
        let changed = self.rows.with_untracked(|rows| *rows != snapshot.rows);
        if changed {
            self.rows.set(snapshot.rows);
        }
        self.restore_after_search();
        if running && self.active.get_untracked() {
            self.poll
                .replace(Some(set_timeout(Duration::from_secs(1), move || {
                    self.refresh()
                })));
        }
    }

    fn update_info(self, key: Key) {
        let Some(service) = self.service.get() else {
            return;
        };
        if !self.active.get_untracked() || self.work.get_untracked().is_busy() {
            return;
        }
        self.stop_poll();
        self.read.cancel();
        self.error.set(None);
        self.work.set(ManagerWork::UpdatingMetadata);
        self.operation_note
            .set(Some("正在更新本集字幕和分段信息…".into()));
        self.shell.load(
            self.update,
            Priority::Background,
            move |_| service.update_play_info(&key),
            move |result| {
                self.work.set(ManagerWork::Idle);
                self.operation_note.set(Some(match result {
                    Ok(saved) => format!(
                        "本集已更新  ·  {} 条字幕轨道  ·  {} 个章节",
                        saved.subtitles, saved.chapters
                    ),
                    Err(_) => "未能完整更新，请检查网络和下载账号后重试".to_owned(),
                }));
                self.refresh();
            },
        );
    }

    fn cancel_update(self) {
        if self.work.get_untracked().is_updating() {
            self.update.cancel();
            self.work.set(ManagerWork::Idle);
            self.operation_note.set(None);
        }
    }

    fn operate(self, operation: Operation) {
        if self.work.get_untracked().is_busy() || !self.active.get_untracked() {
            return;
        }
        let Some(service) = self.service.get() else {
            return;
        };
        self.stop_poll();
        self.read.cancel();
        self.work.set(ManagerWork::Operating);
        self.error.set(None);
        self.operation_note.set(None);
        let client = self.shell.client.get();
        self.write.start(async move {
            let result = client
                .write(move |_| match operation {
                    Operation::ClearCompleted(keys) => {
                        keys.iter().try_for_each(|key| service.remove(key))
                    }
                    Operation::Remove(key) => service.remove(&key),
                    Operation::Pause(key) => service.pause(&key),
                    Operation::Resume(key) => service.resume(&key),
                    Operation::SetPaused(yes) => service.set_paused(yes),
                    Operation::ClearPositions => service.clear_positions(),
                })
                .await;
            self.work.set(ManagerWork::Idle);
            if matches!(self.modal.get_untracked(), ManagerModal::Confirm(_)) {
                self.modal.set(ManagerModal::None);
            }
            if result.is_err() {
                self.operation_note
                    .set(Some("操作未完成，请检查应用状态与剩余空间后重试".into()));
            }
            self.refresh();
        });
    }

    fn primary(self, key: Key) {
        if self.work.get_untracked().is_busy() {
            return;
        }
        let state = self.rows.with_untracked(|rows| {
            rows.iter()
                .find(|row| row.key == key)
                .map(|row| row.state.clone())
        });
        self.focus.set(Focus::Row(key.clone(), false));
        match state {
            Some(State::Complete) => self.nav.start(Target::Offline(key)),
            Some(State::DeleteFailed(_)) => self.confirm(key),
            Some(State::Removing) | None => {}
            Some(State::Downloading | State::Queued) => self.operate(Operation::Pause(key)),
            Some(State::Paused | State::Failed(_)) => self.operate(Operation::Resume(key)),
        }
    }

    fn confirm(self, key: Key) {
        if self.work.get_untracked().is_busy() {
            return;
        }
        self.focus.set(Focus::Row(key.clone(), true));
        self.confirm_action.set(false);
        self.modal
            .set(ManagerModal::Confirm(Confirmation::Remove(key)));
    }

    fn accept(self) {
        match self.modal.get_untracked() {
            ManagerModal::Confirm(Confirmation::ClearCompleted(keys)) => {
                self.operate(Operation::ClearCompleted(keys))
            }
            ManagerModal::Confirm(Confirmation::Remove(key)) => {
                self.operate(Operation::Remove(key))
            }
            ManagerModal::Confirm(Confirmation::Resume) => {
                self.operate(Operation::SetPaused(false))
            }
            ManagerModal::Confirm(Confirmation::ClearPositions) => {
                self.operate(Operation::ClearPositions)
            }
            ManagerModal::None | ManagerModal::Search | ManagerModal::ActionMenu(_) => {}
        }
    }

    fn back(self, close: impl Fn()) {
        if self.rail.key("back", false) {
            return;
        }
        match self.modal.get_untracked() {
            ManagerModal::Search => self.cancel_search(),
            ManagerModal::ActionMenu(_) => self.dismiss(),
            ManagerModal::Confirm(_) => self.modal.set(ManagerModal::None),
            ManagerModal::None => {
                if self.filtered() {
                    self.filter_by("");
                } else {
                    self.stop_poll();
                    self.read.cancel();
                    self.cancel_update();
                    close();
                }
            }
        }
    }

    fn key(self, key: &str, close: impl Fn()) {
        self.shell.note_key_event(key);
        if key == "back" {
            self.back(close);
            return;
        }
        match self.modal.get_untracked() {
            ManagerModal::Search => {
                if matches!(key, "ok" | "down") {
                    self.filter_by(&self.filter.draft.get_untracked());
                }
                return;
            }
            ManagerModal::ActionMenu(_) => {
                self.picker
                    .key(key, move || self.dismiss(), move |index| self.choose(index));
                return;
            }
            ManagerModal::Confirm(_) => {
                confirmation_key(key, self.confirm_action, move |yes| {
                    self.finish_confirmation(yes)
                });
                return;
            }
            ManagerModal::None => {}
        }
        let focus = self.focus.get_untracked();
        if self.rail.key(key, focus == Focus::Back) {
            return;
        }
        if self.section_key(&focus, key) {
            return;
        }
        let next = match (focus, key) {
            (Focus::Back, "ok") => {
                self.back(close);
                return;
            }
            (Focus::Empty, "ok") => {
                self.activate_empty();
                return;
            }
            (Focus::Search, "ok") | (_, "search") => {
                self.start_search();
                return;
            }
            (Focus::Row(target, _), "menu") => {
                self.offer(Some(target));
                return;
            }
            (Focus::Actions, "ok") | (_, "menu") => {
                self.offer(None);
                return;
            }
            (Focus::Refresh, "ok") => {
                self.refresh();
                return;
            }
            (Focus::Row(key, false), "ok" | "toggle") => {
                self.primary(key);
                return;
            }
            (Focus::Row(key, true), "ok") => {
                self.confirm(key);
                return;
            }
            (focus, direction) => {
                let Some(next) = self
                    .rows
                    .with_untracked(|rows| navigate(rows, focus, direction))
                else {
                    return;
                };
                next
            }
        };
        if let Focus::Row(key, _) = &next
            && let Some(index) = self
                .rows
                .with_untracked(|rows| rows.iter().position(|row| row.key == *key))
        {
            self.list
                .scroll_to_index(index as u32, Percentage(0.5), px(0.), false);
        }
        self.focus.set(next);
    }

    fn finish_confirmation(self, yes: bool) {
        if yes {
            self.accept()
        } else {
            self.modal.set(ManagerModal::None)
        }
    }

    fn dialog(self, confirmation: Confirmation) -> impl IntoElement {
        let destructive = !matches!(confirmation, Confirmation::Resume);
        let (title, message, action) = match confirmation {
            Confirmation::ClearCompleted(_) => (
                "清除已完成的下载？",
                "将删除已完成的媒体文件和对应离线进度。此操作无法撤销。",
                "清除",
            ),
            Confirmation::Resume => (
                "继续全部已暂停任务？",
                "应用在前台时会依次继续下载，可能消耗流量。失败的任务需单独重试。",
                "继续",
            ),
            Confirmation::ClearPositions => (
                "清空离线播放进度？",
                "会清空此设备所有离线音频和视频的进度。下载文件、账号观看历史和云端记录将保留。",
                "清空",
            ),
            Confirmation::Remove(key) if key.kind == app_core::offline::Kind::Audio => (
                "删除这条离线音频？",
                "将删除音频文件和对应进度，保留同一分集的视频下载。此操作无法撤销。",
                "删除",
            ),
            Confirmation::Remove(_) => (
                "删除此离线视频？",
                "已下载的媒体和相关离线数据会一并删除。此操作无法撤销。",
                "删除",
            ),
        };
        confirmation_dialog(
            self.shell,
            title,
            Some(message.into()),
            action,
            destructive,
            self.confirm_action,
            move || !self.work.get().is_busy(),
            move |yes| self.finish_confirmation(yes),
        )
    }
}

fn navigate(rows: &[Row], focus: Focus, direction: &str) -> Option<Focus> {
    let first = |index: usize, action: bool| {
        rows.get(index)
            .map(|row| Focus::Row(row.key.clone(), action))
    };
    match (focus, direction) {
        (Focus::Back, "right") | (Focus::Actions, "left") => Some(Focus::Search),
        (Focus::Search, "left") => Some(Focus::Back),
        (Focus::Search, "right") | (Focus::Refresh, "left") => Some(Focus::Actions),
        (Focus::Actions, "right") => Some(Focus::Refresh),
        (Focus::Back | Focus::Search | Focus::Actions | Focus::Refresh, "down") => {
            first(0, false).or(Some(Focus::Empty))
        }
        (Focus::Empty, "up") => Some(Focus::Search),
        (Focus::Row(key, _), "left") => Some(Focus::Row(key, false)),
        (Focus::Row(key, _), "right") => Some(Focus::Row(key, true)),
        (Focus::Row(target, action), direction) => {
            let index = rows.iter().position(|row| row.key == target)?;
            let last = rows.len().saturating_sub(1);
            let next = match direction {
                "up" if index == 0 => return Some(Focus::Back),
                "up" => index - 1,
                "pageUp" => index.saturating_sub(5),
                "pageDown" => (index + 5).min(last),
                "down" => (index + 1).min(last),
                _ => return None,
            };
            first(next, action)
        }
        _ => None,
    }
}

fn poll_needed(rows: &[Row]) -> bool {
    rows.iter().any(|row| {
        matches!(
            row.state,
            State::Downloading | State::Queued | State::Removing
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::{
        links::Bvid,
        offline::{Kind, Progress},
    };
    use std::num::NonZeroU64;

    fn row(state: State) -> Row {
        Row {
            key: Key {
                bvid: Bvid::parse("BV1B7411m7LV").unwrap(),
                cid: NonZeroU64::MIN,
                kind: Kind::Video,
            },
            title: "视频".into(),
            cover: None,
            quality: None,
            order: (0, 1),
            group: app_core::offline::GroupKey::Video(Bvid::parse("BV1B7411m7LV").unwrap()),
            state,
            progress: Progress::default(),
            duration_ms: 0,
            position_ms: 0,
        }
    }

    #[test]
    fn large_screen_splits_complete_media_and_active_tasks_without_losing_counts() {
        let items = vec![
            row(State::Complete),
            row(State::Failed("error".into())),
            row(State::Downloading),
        ];
        let (items, queue) = Section::Cached.split(items);
        assert_eq!((items.len(), queue.len()), (1, 2));
        assert_eq!(items.len(), 1);
        assert!(items[0].state == State::Complete);
        let (active, completed) =
            Section::Queue.split(items.iter().chain(&queue).cloned().collect());
        assert!(active == queue);
        assert!(completed == items);
        assert!(matches!(queue[0].state, State::Failed(_)));
        assert!(poll_needed(&queue));
    }

    #[test]
    fn inactive_tasks_do_not_keep_a_refresh_timer() {
        assert!(!poll_needed(&[]));
        for state in [
            State::Paused,
            State::Complete,
            State::Failed("failure".into()),
            State::DeleteFailed("failure".into()),
        ] {
            assert!(!poll_needed(&[row(state)]));
        }
        for state in [State::Queued, State::Downloading, State::Removing] {
            assert!(poll_needed(&[row(state)]));
        }
    }

    #[test]
    fn progress_changes_update_rows_while_identical_snapshots_keep_the_list() {
        let before = row(State::Downloading);
        let mut after = before.clone();
        assert!(before == after);
        after.progress.bytes = 1024;
        assert!(before != after);
        after = before.clone();
        after.state = State::Paused;
        assert!(before != after);
    }

    #[test]
    fn navigation_preserves_action_and_has_no_implicit_delete_on_entry() {
        let rows: Vec<_> = (1..=8)
            .map(|cid| {
                let mut item = row(State::Complete);
                item.key.cid = NonZeroU64::new(cid).unwrap();
                item
            })
            .collect();
        assert_eq!(navigate(&[], Focus::Back, "down"), Some(Focus::Empty));
        assert_eq!(navigate(&[], Focus::Search, "down"), Some(Focus::Empty));
        assert_eq!(navigate(&[], Focus::Empty, "up"), Some(Focus::Search));
        let first = navigate(&rows, Focus::Actions, "down").unwrap();
        assert_eq!(first, Focus::Row(rows[0].key.clone(), false));
        let delete = navigate(&rows, first, "right").unwrap();
        assert_eq!(navigate(&rows, delete.clone(), "up"), Some(Focus::Back));
        let later = navigate(&rows, delete, "pageDown").unwrap();
        assert_eq!(later, Focus::Row(rows[5].key.clone(), true));
        let play = navigate(&rows, later, "left").unwrap();
        assert_eq!(
            navigate(&rows, play, "pageDown"),
            Some(Focus::Row(rows[7].key.clone(), false))
        );
    }

    #[test]
    fn watch_position_is_hidden_in_private_mode_and_transfer_progress_is_bounded() {
        let mut item = row(State::Complete);
        item.duration_ms = 1000;
        item.position_ms = 250;
        assert_eq!(rows::fraction(&item, true), 0.25);
        assert_eq!(rows::fraction(&item, false), 0.);
        item.state = State::Paused;
        item.progress.bytes = 110;
        assert_eq!(rows::fraction(&item, false), 0.);
        item.progress.total = Some(100);
        assert_eq!(rows::fraction(&item, false), 1.);
    }
}
