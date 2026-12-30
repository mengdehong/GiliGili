mod filter;
mod large_screen;
use crate::policy::UiFamily;
use large_screen::Section;
mod menu;
mod rows;

use nsh_core::time::{Instant, now};
use std::{cell::RefCell, collections::HashSet, rc::Rc, time::Duration};
use ui_nsh_widgets::downloads::{Filter, filters};

use app_core::offline::{Key, UpdateKind};
use nsh_client::downloads::{BatchReport, Row, Snapshot, State};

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
use nsh_client::catalog::Target;

impl Shell {
    pub(super) async fn request_download_notifications(self) {
        if self.caps.background_download
            && self.caps.download_notification_permission
            && lifecycle() != Lifecycle::Background
        {
            let _ = request_notification_permission().await;
        }
    }
}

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
    RemoveSelected(Vec<Key>),
    ClearPositions,
    ClearCompleted(Vec<Key>),
}

enum Operation {
    Remove(Key),
    RemoveSelected(Vec<Key>),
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
    rows: Signal<Vec<Row>>,
    phase: Signal<Filter>,
    sample: Stored<Option<(Key, u64, Instant)>>,
    speed: Signal<Option<(Key, u64)>>,
    section: Signal<Option<Section>>,
    other_rows: Stored<Vec<Row>>,
    counts: Signal<(usize, usize)>,
    hidden_complete: Stored<Vec<Row>>,
    filter: filter::Search,
    selecting: Signal<bool>,
    selected: Signal<HashSet<Key>>,
    focus: Signal<Focus>,
    error: Signal<Option<String>>,
    operation_note: Signal<Option<String>>,
    waiting_for_wifi: Signal<bool>,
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
) -> View {
    page_inner(shell, browser, covered, nav, close, false)
}

pub(super) fn embedded_page(
    shell: Shell,
    browser: Browser,
    covered: impl Fn() -> bool + Copy + 'static,
    nav: detail::Navigation,
    close: impl Fn() + Copy + 'static,
) -> View {
    page_inner(shell, browser, covered, nav, close, true)
}

fn page_inner(
    shell: Shell,
    browser: Browser,
    covered: impl Fn() -> bool + Copy + 'static,
    nav: detail::Navigation,
    close: impl Fn() + Copy + 'static,
    embedded: bool,
) -> View {
    let work = signal(ManagerWork::InitialLoading);
    let manager = Manager {
        rail: PageRail::new(Some(browser), Primary::Mine, move || work.get().is_busy()),
        shell,
        nav,
        modal: signal(ManagerModal::None),
        picker: Picker::for_shell(shell),
        phase: signal(Filter::All),
        sample: stored(None),
        speed: signal(None),
        rows: signal_with(Vec::new(), SignalEquals::Never),
        other_rows: stored(Vec::new()),
        section: signal((shell.family == UiFamily::LargeScreen).then_some(Section::Cached)),
        counts: signal((0, 0)),
        hidden_complete: stored(Vec::new()),
        filter: filter::Search::new(),
        selecting: signal(false),
        selected: signal(HashSet::new()),
        focus: signal(Focus::Back),
        error: signal(None),
        operation_note: signal(None),
        waiting_for_wifi: signal(false),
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
    effect(move || {
        let route = crate::map_network(network());
        let _wifi_only = shell.preferences.with(|p| p.wifi_only_download);
        shell.client.get().set_network(route);
        if manager.active.get_untracked() && !manager.work.get_untracked().is_loading() {
            untracked(|| manager.refresh());
        }
    });
    shell.on_key(move |key| {
        if manager.active.get_untracked() && !covered() {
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
    let root = if embedded {
        view().flex_1().min_w_0().min_h_0()
    } else {
        view().size_full()
    };
    #[cfg(feature = "screenshots")]
    let root = if shell.screenshot_route.get().as_deref() == Some("downloads") {
        super::feed::screenshots::report(root, move || {
            if manager.work.get_untracked().is_loading() {
                "loading"
            } else if manager.error.with_untracked(Option::is_some) {
                "error"
            } else if empty.get_untracked() {
                "empty"
            } else {
                "ready"
            }
        })
    } else {
        root
    };
    let toolbar_actions = move || {
        actions()
            .child(when(
                move || !empty.get() && !manager.selecting.get(),
                move || {
                    crate::kit::controls::pill_button(
                        ctx,
                        None,
                        "多选",
                        || false,
                        || false,
                        move || {
                            shell.note_touch_input();
                            manager.enter_select();
                        },
                    )
                    .test_id("downloads-select-mode")
                },
            ))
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
            ))
    };
    let body_content = view()
        .flex_1()
        .min_h_0()
        .child(when(
            move || shell.family == UiFamily::LargeScreen && !inline(),
            move || {
                view()
                    .pl(px(tokens::space::SM))
                    .pr(move || px(ctx.get().overscan_padding().right + tokens::space::SM))
                    .child(manager.sections())
            },
        ))
        .child((shell.family == UiFamily::Phone).then(|| {
            filters(ctx, manager.phase, move |phase| {
                shell.note_touch_input();
                manager.select_phase(phase);
            })
        }))
        .child(when(
            move || manager.selecting.get() && !empty.get(),
            move || manager.batch_bar(),
        ))
        .child(when(
            move || !empty.get() && !manager.selecting.get(),
            move || manager.summary(),
        ))
        .child(
            manager
                .content()
                .flex_1()
                .min_h_0()
                .pr(move || px(ctx.get().overscan_padding().right))
                .pb(move || {
                    if embedded && ctx.get().uses_bottom_nav() {
                        px(0.)
                    } else {
                        px(ctx.get().overscan_padding().bottom)
                    }
                })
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
                    .pr(move || px(ctx.get().overscan_padding().right + tokens::space::LG))
                    .pb(move || {
                        px(if embedded && ctx.get().uses_bottom_nav() {
                            tokens::space::SM
                        } else {
                            ctx.get().overscan_padding().bottom + tokens::space::SM
                        })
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
        ));
    root.bg(tokens::BG)
        .accessibility_elements_hidden(covered)
        .style_when(covered, |s| s.invisible())
        .child(
            view()
                .flex_1()
                .flex_col()
                .map(crate::kit::transition::reveal(
                    ctx,
                    move || !embedded && covered(),
                    move || manager.modal(),
                ))
                .accessibility_elements_hidden(move || manager.modal())
                .child(if embedded {
                    view()
                        .w_full()
                        .flex_none()
                        .border_b_1()
                        .border_color(tokens::hairline)
                        .pt(move || px(ctx.get().overscan_padding().top))
                        .pl(move || {
                            px(if ctx.get().uses_bottom_nav() {
                                ctx.get().overscan_padding().left + tokens::space::SM
                            } else {
                                tokens::space::SM
                            })
                        })
                        .pr(move || px(ctx.get().overscan_padding().right + 4.))
                        .child(
                            view()
                                .flex_row()
                                .h(move || px(ctx.get().top_bar_height()))
                                .items_center()
                                .gap(px(tokens::space::XS))
                                .child(
                                    text(move || manager.title())
                                        .test_id("downloads-heading")
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(move || {
                                            px(TypeScale::for_distance(ctx.get().distance).section)
                                        })
                                        .text_color(tokens::INK)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .number_of_lines(1),
                                )
                                .child(toolbar_actions()),
                        )
                } else {
                    toolbar(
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
                        toolbar_actions(),
                    )
                })
                .child(if embedded {
                    body_content.pl(move || {
                        px(if ctx.get().uses_bottom_nav() {
                            ctx.get().overscan_padding().left
                        } else {
                            0.
                        })
                    })
                } else {
                    manager.rail.body(ctx, body_content, covered)
                }),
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
    pub(super) fn select_phase(self, phase: Filter) {
        if self.work.get_untracked().is_busy() || self.phase.get_untracked() == phase {
            return;
        }
        self.exit_select();
        self.phase.set(phase);
        self.list.scroll_to_offset(px(0.), false);
        self.refresh();
    }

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
        let term = self.filter.term.get_untracked();
        let query = term.clone();
        let client = self.shell.client.get();
        self.shell.load_local(
            self.read,
            move |_| {
                let Some(service) = client.downloads() else {
                    return Ok(None);
                };
                let _ = service.set_network(client.network());
                service.snapshot(&query).map(Some)
            },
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
                    Ok(None) => self
                        .error
                        .set(Some("离线队列暂时不可用，请重新打开应用".into())),
                    Ok(Some(snapshot)) => self.apply(snapshot),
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
        let waiting_for_wifi = snapshot.waiting_for_wifi;
        let running = poll_needed(&snapshot.rows, waiting_for_wifi);
        let now = now();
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
        self.waiting_for_wifi.set(waiting_for_wifi);
        self.error.set(
            snapshot
                .notice
                .map(|_| "离线队列写入失败，请检查剩余空间后重试".into()),
        );
        let changed = self.rows.with_untracked(|rows| *rows != snapshot.rows);
        if changed {
            self.rows.set(snapshot.rows);
        }
        if self.selecting.get_untracked() {
            let visible: HashSet<Key> = self
                .rows
                .with_untracked(|rows| rows.iter().map(|r| r.key.clone()).collect());
            if visible.is_empty() {
                self.exit_select();
            } else {
                self.selected
                    .update(|selected| selected.retain(|key| visible.contains(key)));
            }
        }
        self.restore_after_search();
        if running && self.active.get_untracked() {
            self.poll
                .replace(Some(set_timeout(Duration::from_secs(1), move || {
                    self.refresh()
                })));
        }
    }

    fn enter_select(self) {
        if self.work.get_untracked().is_busy()
            || !self.active.get_untracked()
            || self.rows.with_untracked(Vec::is_empty)
        {
            return;
        }
        self.selected.set(HashSet::new());
        self.selecting.set(true);
    }

    pub(super) fn exit_select(self) {
        if self.selecting.get_untracked() {
            self.selecting.set(false);
            self.selected.set(HashSet::new());
        }
    }

    pub(super) fn toggle_select(self, key: Key) {
        self.selected.update(|selected| {
            if !selected.remove(&key) {
                selected.insert(key);
            }
        });
    }

    pub(super) fn all_selected(self) -> bool {
        self.rows.with(|rows| {
            !rows.is_empty()
                && self
                    .selected
                    .with(|selected| rows.iter().all(|row| selected.contains(&row.key)))
        })
    }

    pub(super) fn toggle_select_all(self) {
        if untracked(|| self.all_selected()) {
            self.selected.set(HashSet::new());
        } else {
            let all = self
                .rows
                .with_untracked(|rows| rows.iter().map(|row| row.key.clone()).collect());
            self.selected.set(all);
        }
    }

    pub(super) fn selected_keys(self) -> Vec<Key> {
        let selected = self.selected.get_untracked();
        self.rows.with_untracked(|rows| {
            rows.iter()
                .filter(|row| selected.contains(&row.key))
                .map(|row| row.key.clone())
                .collect()
        })
    }

    pub(super) fn selected_complete_keys(self, video_only: bool) -> Vec<Key> {
        let selected = self.selected.get_untracked();
        self.rows.with_untracked(|rows| {
            rows.iter()
                .filter(|row| {
                    selected.contains(&row.key)
                        && row.state == State::Complete
                        && (!video_only || row.key.kind == app_core::offline::Kind::Video)
                })
                .map(|row| row.key.clone())
                .collect()
        })
    }

    fn update_kind(self, key: Key, kind: UpdateKind) {
        if !self.active.get_untracked() || self.work.get_untracked().is_busy() {
            return;
        }
        self.stop_poll();
        self.read.cancel();
        self.error.set(None);
        self.work.set(ManagerWork::UpdatingMetadata);
        self.operation_note
            .set(Some(format!("正在更新本集{}…", kind.label())));
        let client = self.shell.client.get();
        let sponsor_server = client.sponsor_endpoint();
        self.shell.load(
            self.update,
            Priority::Background,
            move |_| {
                let service = client
                    .downloads()
                    .ok_or_else(|| RequestError::Unavailable("离线存储暂不可用".into()))?;
                if kind == UpdateKind::PlayInfo {
                    service.update_play_info(&key).map(Some)
                } else {
                    service
                        .refresh_entry(&key, kind, sponsor_server.as_ref())
                        .map(|()| None)
                }
            },
            move |result| {
                self.work.set(ManagerWork::Idle);
                self.operation_note.set(Some(match result {
                    Ok(Some(saved)) => format!(
                        "本集已更新  ·  {} 条字幕轨道  ·  {} 个章节",
                        saved.subtitles, saved.chapters
                    ),
                    Ok(None) => format!("已更新本集{}", kind.label()),
                    Err(error) => {
                        let detail = describe(&error);
                        if detail.is_empty() {
                            format!("{}更新失败，请检查网络和下载账号后重试", kind.label())
                        } else {
                            detail
                        }
                    }
                }));
                self.refresh();
            },
        );
    }

    pub(super) fn batch_update(self, keys: Vec<Key>, kind: UpdateKind) {
        if keys.is_empty() || !self.active.get_untracked() || self.work.get_untracked().is_busy() {
            return;
        }
        self.stop_poll();
        self.read.cancel();
        self.error.set(None);
        self.work.set(ManagerWork::UpdatingMetadata);
        self.operation_note.set(Some(format!(
            "正在批量更新{}（共 {} 项）…",
            kind.label(),
            keys.len()
        )));
        let client = self.shell.client.get();
        let sponsor_server = client.sponsor_endpoint();
        self.shell.load(
            self.update,
            Priority::Background,
            move |_| {
                let service = client
                    .downloads()
                    .ok_or_else(|| RequestError::Unavailable("离线存储暂不可用".into()))?;
                service.refresh_entries(&keys, kind, sponsor_server.as_ref())
            },
            move |result| {
                self.work.set(ManagerWork::Idle);
                self.operation_note.set(Some(match result {
                    Ok(report) => format_batch_refresh(kind, report),
                    Err(error) => describe(&error),
                }));
                self.exit_select();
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
        self.stop_poll();
        self.read.cancel();
        self.work.set(ManagerWork::Operating);
        self.error.set(None);
        self.operation_note.set(None);
        let client = self.shell.client.get();
        let write_client = client.clone();
        let resuming = matches!(
            operation,
            Operation::Resume(_) | Operation::SetPaused(false)
        );
        self.write.start(async move {
            let result = client
                .write(move |_| {
                    let service = write_client
                        .downloads()
                        .ok_or_else(|| RequestError::Unavailable("离线存储暂不可用".into()))?;
                    match operation {
                        Operation::ClearCompleted(keys) => service.remove_many(&keys).map(Some),
                        Operation::RemoveSelected(keys) => service.remove_many(&keys).map(Some),
                        Operation::Remove(key) => service.remove(&key).map(|()| None),
                        Operation::Pause(key) => service.pause(&key).map(|()| None),
                        Operation::Resume(key) => service.resume(&key).map(|()| None),
                        Operation::SetPaused(yes) => service.set_paused(yes).map(|()| None),
                        Operation::ClearPositions => service.clear_positions().map(|()| None),
                    }
                })
                .await;
            self.work.set(ManagerWork::Idle);
            if matches!(self.modal.get_untracked(), ManagerModal::Confirm(_)) {
                self.modal.set(ManagerModal::None);
            }
            match result {
                Ok(Some(report)) => {
                    self.operation_note.set(Some(format_batch_delete(report)));
                    self.exit_select();
                }
                Ok(None) if resuming => self.shell.request_download_notifications().await,
                Ok(None) => {}
                Err(_) => {
                    self.operation_note
                        .set(Some("操作未完成，请检查应用状态与剩余空间后重试".into()));
                }
            }
            self.refresh();
        });
    }

    pub(super) fn toggle_wifi_only(self) {
        if self.work.get_untracked().is_busy() || !self.active.get_untracked() {
            return;
        }
        self.stop_poll();
        self.read.cancel();
        self.work.set(ManagerWork::Operating);
        self.error.set(None);
        self.operation_note.set(None);
        let expected = self.shell.preferences.get_untracked();
        let mut next = expected.clone();
        next.wifi_only_download = !expected.wifi_only_download;
        let enabled = next.wifi_only_download;
        let client = self.shell.client.get();
        self.write.start(async move {
            let result = client.update_preferences(expected, next.clone()).await;
            self.work.set(ManagerWork::Idle);
            match result {
                Ok(()) => {
                    self.shell.preferences.set(next);
                    self.operation_note.set(Some(
                        if enabled {
                            "已开启仅 Wi-Fi 下载"
                        } else {
                            "已关闭仅 Wi-Fi 下载"
                        }
                        .into(),
                    ));
                }
                Err(_) => {
                    self.operation_note.set(Some("设置保存失败，请重试".into()));
                }
            }
            self.refresh();
        });
    }

    fn primary(self, key: Key) {
        if self.work.get_untracked().is_busy() {
            return;
        }
        if self.selecting.get_untracked() {
            self.toggle_select(key);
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

    pub(super) fn confirm_batch_delete(self) {
        if self.work.get_untracked().is_busy() {
            return;
        }
        let keys = self.selected_keys();
        if keys.is_empty() {
            return;
        }
        self.confirm_action.set(false);
        self.modal
            .set(ManagerModal::Confirm(Confirmation::RemoveSelected(keys)));
    }

    fn accept(self) {
        match self.modal.get_untracked() {
            ManagerModal::Confirm(Confirmation::ClearCompleted(keys)) => {
                self.operate(Operation::ClearCompleted(keys))
            }
            ManagerModal::Confirm(Confirmation::RemoveSelected(keys)) => {
                self.operate(Operation::RemoveSelected(keys))
            }
            ManagerModal::Confirm(Confirmation::Remove(key)) => {
                self.operate(Operation::Remove(key))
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
                if self.selecting.get_untracked() {
                    self.exit_select();
                } else if self.filtered() {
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
                if self.shell.policy().is_tv() {
                    self.confirm(key);
                } else {
                    self.offer(Some(key));
                }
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
        let (title, message, action) = match confirmation {
            Confirmation::ClearCompleted(_) => (
                "清除已完成的下载？".to_owned(),
                "将删除已完成的媒体文件和对应离线进度。此操作无法撤销。",
                "清除",
            ),
            Confirmation::RemoveSelected(keys) => (
                format!("删除所选 {} 项离线任务？", keys.len()),
                "已下载的媒体和相关离线数据会一并删除。此操作无法撤销。",
                "删除",
            ),
            Confirmation::ClearPositions => (
                "清空离线播放进度？".to_owned(),
                "会清空此设备所有离线音频和视频的进度。下载文件、账号观看历史和云端记录将保留。",
                "清空",
            ),
            Confirmation::Remove(key) if key.kind == app_core::offline::Kind::Audio => (
                "删除这条离线音频？".to_owned(),
                "将删除音频文件和对应进度，保留同一分集的视频下载。此操作无法撤销。",
                "删除",
            ),
            Confirmation::Remove(_) => (
                "删除此离线视频？".to_owned(),
                "已下载的媒体和相关离线数据会一并删除。此操作无法撤销。",
                "删除",
            ),
        };
        confirmation_dialog(
            self.shell,
            title,
            Some(message.into()),
            action,
            true,
            self.confirm_action,
            move || !self.work.get().is_busy(),
            move |yes| self.finish_confirmation(yes),
        )
    }
}

fn format_batch_refresh(kind: UpdateKind, report: BatchReport) -> String {
    let label = kind.label();
    let mut parts = Vec::new();
    if report.succeeded > 0 {
        parts.push(format!("已更新 {} 项{label}", report.succeeded));
    }
    if report.skipped > 0 {
        parts.push(format!("跳过 {} 项", report.skipped));
    }
    if report.failed > 0 {
        parts.push(format!("{} 项失败", report.failed));
    }
    if parts.is_empty() {
        format!("没有可更新的{label}")
    } else {
        parts.join("，")
    }
}

fn format_batch_delete(report: BatchReport) -> String {
    match (report.succeeded, report.failed) {
        (0, 0) => "没有删除离线任务".into(),
        (ok, 0) => format!("已删除 {ok} 项离线任务"),
        (0, fail) => format!("{fail} 项删除失败，请检查状态后重试"),
        (ok, fail) => format!("已删除 {ok} 项，{fail} 项删除失败"),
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

fn poll_needed(rows: &[Row], waiting_for_wifi: bool) -> bool {
    rows.iter().any(|row| match row.state {
        State::Downloading | State::Removing => true,
        State::Queued => !waiting_for_wifi,
        State::Paused | State::Complete | State::Failed(_) | State::DeleteFailed(_) => false,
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
        assert!(poll_needed(&queue, false));
    }

    #[test]
    fn inactive_tasks_do_not_keep_a_refresh_timer() {
        assert!(!poll_needed(&[], false));
        for state in [
            State::Paused,
            State::Complete,
            State::Failed("failure".into()),
            State::DeleteFailed("failure".into()),
        ] {
            assert!(!poll_needed(&[row(state)], false));
        }
        for state in [State::Queued, State::Downloading, State::Removing] {
            assert!(poll_needed(&[row(state)], false));
        }
        assert!(!poll_needed(&[row(State::Queued)], true));
        assert!(poll_needed(&[row(State::Downloading)], true));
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

    #[test]
    fn batch_reports_surface_partial_failures_and_skips() {
        assert_eq!(
            format_batch_refresh(
                UpdateKind::Danmaku,
                BatchReport {
                    succeeded: 3,
                    skipped: 0,
                    failed: 1
                }
            ),
            "已更新 3 项弹幕，1 项失败"
        );
        assert_eq!(
            format_batch_refresh(
                UpdateKind::PlayInfo,
                BatchReport {
                    succeeded: 2,
                    skipped: 1,
                    failed: 0
                }
            ),
            "已更新 2 项字幕和分段信息，跳过 1 项"
        );
        assert_eq!(
            format_batch_delete(BatchReport {
                succeeded: 2,
                skipped: 0,
                failed: 1
            }),
            "已删除 2 项，1 项删除失败"
        );
        assert_eq!(
            format_batch_delete(BatchReport {
                succeeded: 4,
                skipped: 0,
                failed: 0
            }),
            "已删除 4 项离线任务"
        );
    }
}
