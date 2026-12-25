use crate::{
    controls::{ButtonVariant, button, cover_scrim, icon_button, selection},
    focus::{focus_chrome, shows_focus},
    icons::{DOWNLOAD, ERASE, icon},
    status::Notice,
    tokens::{self, ControlContext, ControlLayout},
};
use nsh_core::{element::ImageSrc, prelude::*};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Queued,
    Downloading,
    Paused,
    Failed,
    Complete,
    Removing,
    DeleteFailed,
}

impl Phase {
    pub fn primary(self) -> &'static str {
        match self {
            Self::Complete => "播放",
            Self::Downloading | Self::Queued => "暂停",
            Self::Paused => "继续",
            Self::Failed => "重试",
            Self::Removing => "删除中",
            Self::DeleteFailed => "重试删除",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Downloading,
    Completed,
    Failed,
}

impl Filter {
    pub fn includes(self, phase: Phase) -> bool {
        match self {
            Self::All => true,
            Self::Downloading => {
                matches!(phase, Phase::Queued | Phase::Downloading | Phase::Paused)
            }
            Self::Completed => phase == Phase::Complete,
            Self::Failed => matches!(phase, Phase::Failed | Phase::DeleteFailed),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Transfer {
    pub phase: Phase,
    pub bytes: u64,
    pub total: Option<u64>,
    pub speed: Option<u64>,
    pub playback: Option<(u64, u64)>,
}

impl Transfer {
    pub fn fraction(self) -> f32 {
        let (value, total) = if self.phase == Phase::Complete {
            self.playback.unwrap_or_default()
        } else {
            (self.bytes, self.total.unwrap_or_default())
        };
        if total == 0 {
            0.
        } else {
            (value as f32 / total as f32).min(1.)
        }
    }

    pub fn status(self, format: fn(u64) -> String) -> String {
        let label = match self.phase {
            Phase::Queued => "等待下载",
            Phase::Downloading => "正在下载",
            Phase::Paused => "已暂停",
            Phase::Failed => "下载失败，请检查网络与剩余空间后重试",
            Phase::Complete => return format!("已完成 · {}", format(self.bytes)),
            Phase::Removing => "正在删除",
            Phase::DeleteFailed => "删除失败，请重试",
        };
        let mut value = match self.total.filter(|n| *n > 0) {
            Some(total) => format!(
                "{label} · {:.0}% · {} / {}",
                self.fraction() * 100.,
                format(self.bytes),
                format(total)
            ),
            None if self.bytes > 0 => format!("{label} · {}", format(self.bytes)),
            None => label.into(),
        };
        if self.phase == Phase::Downloading
            && let Some(speed) = self.speed
        {
            value.push_str(&format!(" · {}/s", format(speed)));
        }
        value
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum QueueAction {
    Pause,
    Resume,
    ClearCompleted,
}

pub fn filters(
    ctx: Memo<impl ControlContext>,
    active: Signal<Filter>,
    change: impl Fn(Filter) + Copy + 'static,
) -> View {
    view().flex_none().flex_row().justify_center().children(
        [
            (Filter::All, "全部"),
            (Filter::Downloading, "下载中"),
            (Filter::Completed, "已完成"),
            (Filter::Failed, "失败"),
        ]
        .into_iter()
        .map(move |(filter, label)| {
            button(
                ctx,
                None,
                label,
                ButtonVariant::Ghost,
                || false,
                move || active.get() == filter,
                || true,
                move || change(filter),
            )
            .role(AccessibilityRole::Tab)
            .px(px(8.))
            .flex_1()
            .min_w_0()
            .max_w(px(106.))
        }),
    )
}

pub fn summary(
    ctx: Memo<impl ControlContext>,
    label: impl IntoReactive<SharedString>,
    running: impl Fn() -> bool + Copy + 'static,
    available: impl Fn(QueueAction) -> bool + Copy + 'static,
    press: impl Fn(QueueAction) + Copy + 'static,
) -> View {
    let size = move || px(ctx.get().controls().typography.meta);
    view()
        .flex_none()
        .px(px(12.))
        .py(px(4.))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(
                    text(label)
                        .text_size(size)
                        .text_color(tokens::MUTED)
                        .number_of_lines(1)
                        .flex_1()
                        .min_w_0(),
                )
                .child(when(running, move || {
                    text("离开应用会暂停下载")
                        .text_size(size)
                        .text_color(tokens::MUTED)
                        .number_of_lines(1)
                })),
        )
        .child(
            view().flex_row().flex_wrap().children(
                [
                    (QueueAction::Pause, "全部暂停"),
                    (QueueAction::Resume, "全部继续"),
                    (QueueAction::ClearCompleted, "清除已完成"),
                ]
                .into_iter()
                .map(move |(action, label)| {
                    when(
                        move || available(action),
                        move || {
                            button(
                                ctx,
                                None,
                                label,
                                ButtonVariant::Subtle,
                                || false,
                                || false,
                                || true,
                                move || press(action),
                            )
                            .px(px(6.))
                        },
                    )
                }),
            ),
        )
}

#[derive(Clone, Default, PartialEq)]
pub struct TaskRow {
    pub title: String,
    pub cover: Option<String>,
    pub duration: String,
    pub badges: Vec<String>,
    pub transfer: Transfer,
    pub folder: bool,
    pub prioritize: bool,
}

impl TaskRow {
    fn primary(&self) -> &'static str {
        if self.prioritize && self.transfer.phase == Phase::Queued {
            "优先下载"
        } else {
            self.transfer.phase.primary()
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RowAction {
    Primary,
    Menu,
    Folder,
    Delete,
}

pub fn tasks<K: std::hash::Hash>(
    ctx: Memo<impl ControlContext>,
    handle: ElementRef,
    count: impl Fn() -> usize + 'static,
    key: impl Fn(usize) -> K + 'static,
    tile: impl Fn(Position) -> View + 'static,
    drag: impl Fn() + 'static,
) -> impl IntoElement {
    list(count, tile)
        .test_id("downloads-list")
        .element_ref(&handle)
        .flex_1()
        .estimated_item_size(move || {
            px(if ctx.get().controls().layout == ControlLayout::Tv {
                142.
            } else {
                115.
            })
        })
        .key_at(key)
        .on_scroll_drag_start(move |_: &Point<Points>| drag())
}

pub fn task_row(
    ctx: Memo<impl ControlContext>,
    at: Position,
    data: Memo<TaskRow>,
    width: impl Fn() -> f32 + Copy + 'static,
    format: fn(u64) -> String,
    focus: impl Fn(bool) -> bool + Copy + 'static,
    press: impl Fn(RowAction) + Copy + 'static,
) -> View {
    let tv = move || ctx.get().controls().layout == ControlLayout::Tv;
    let narrow = move || width() < 540.;
    let selected = move || focus(false);
    let deleting = move || focus(true);
    let caption = move || data.with(TaskRow::primary);
    let details = move || data.with(|r| r.transfer.status(format));
    let cover = computed(move || data.with(|r| r.cover.clone()));
    let duration = computed(move || data.with(|r| r.duration.clone()));
    let poster = view()
        .w(move || {
            px(if tv() {
                180.
            } else if width() < 540. {
                108.
            } else {
                152.
            })
        })
        .aspect_ratio(16. / 9.)
        .flex_none()
        .rounded(px(tokens::radius::SM))
        .overflow_hidden()
        .bg(tokens::SELECTION)
        .items_center()
        .justify_center()
        .child(dynamic(move || {
            icon(DOWNLOAD, if tv() { 36. } else { 25. }, || {
                tokens::MUTED.rgba()
            })
        }))
        .child(when(
            move || cover.with(Option::is_some),
            move || {
                image(move || {
                    ImageSrc::from(
                        cover.with(|c| c.as_ref().map_or_else(String::new, |c| c.clone())),
                    )
                })
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ResizeMode::Cover)
            },
        ))
        .child(when(
            move || !duration.get().is_empty(),
            move || cover_scrim(28.),
        ))
        .child(when(
            move || !duration.get().is_empty(),
            move || {
                view()
                    .absolute()
                    .bottom(px(5.))
                    .right(px(5.))
                    .rounded(px(tokens::radius::XS))
                    .px(px(4.))
                    .py(px(1.))
                    .bg(rgb(0x080a0d).opacity(0.68))
                    .child(
                        text(move || duration.get())
                            .text_size(move || px(ctx.get().controls().typography.badge))
                            .text_color(rgb(0xffffff))
                            .number_of_lines(1),
                    )
            },
        ))
        .child(
            view()
                .absolute()
                .left(px(0.))
                .bottom(px(0.))
                .h(move || px(if tv() { 4. } else { 3. }))
                .w(move || relative(data.with(|r| r.transfer.fraction())))
                .bg(tokens::ACCENT),
        );
    let main_row = focus_chrome(
        view()
            .test_id(&format!("download-{}", at.index()))
            .flex_row()
            .items_center()
            .flex_1()
            .min_w_0()
            .p(move || px(if tv() { 10. } else { 8. }))
            .gap(move || px(if narrow() { 10. } else { 16. }))
            .role(AccessibilityRole::Button)
            .label(move || {
                format!(
                    "{}，{}，{}",
                    caption(),
                    data.with(|row| row.title.clone()),
                    details()
                )
            })
            .accessibility_state(move || selection(shows_focus(ctx.get(), selected())))
            .on_press(move || press(RowAction::Primary))
            .on_long_press(move || press(RowAction::Menu))
            .on_context_menu(move |_: &nsh_core::ContextMenuEvent| press(RowAction::Menu))
            .child(poster)
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(move || px(if tv() { 8. } else { 4. }))
                    .child(
                        text(move || data.with(|row| row.title.clone()))
                            .text_size(move || px(ctx.get().controls().typography.card_title))
                            .text_color(tokens::INK)
                            .number_of_lines(2),
                    )
                    .child(dynamic(move || {
                        let badges = data.with(|r| r.badges.clone());
                        (!badges.is_empty()).then(|| {
                            view()
                                .flex_row()
                                .gap(px(4.))
                                .children(badges.into_iter().map(move |badge| {
                                    view()
                                        .rounded(px(4.))
                                        .bg(tokens::SELECTION)
                                        .px(px(5.))
                                        .child(
                                            text(badge)
                                                .number_of_lines(1)
                                                .text_size(move || {
                                                    px(ctx.get().controls().typography.badge)
                                                })
                                                .text_color(tokens::MUTED),
                                        )
                                }))
                        })
                    }))
                    .child(
                        text(details)
                            .text_size(move || px(ctx.get().controls().typography.meta))
                            .text_color(tokens::MUTED)
                            .number_of_lines(1),
                    )
                    .child(when(narrow, move || {
                        text(caption)
                            .text_size(px(13.))
                            .text_color(tokens::ACCENT)
                            .number_of_lines(1)
                    })),
            )
            .child(when(
                move || !narrow(),
                move || {
                    view()
                        .flex_none()
                        .px(px(16.))
                        .h(move || px(if tv() { 46. } else { 38. }))
                        .items_center()
                        .justify_center()
                        .rounded(px(tokens::radius::MD))
                        .bg(tokens::SELECTION)
                        .child(
                            text(caption)
                                .text_size(move || px(ctx.get().controls().typography.label))
                                .text_color(tokens::ACCENT)
                                .number_of_lines(1),
                        )
                },
            )),
        ctx,
        selected,
        || false,
        tokens::radius::LG,
    );

    view()
        .flex_row()
        .items_center()
        .border_b_1()
        .border_color(tokens::hairline)
        .px(move || {
            px(if tv() {
                14.
            } else if width() < 540. {
                4.
            } else {
                10.
            })
        })
        .py(move || px(if tv() { 8. } else { 5. }))
        .gap(move || px(if tv() { 10. } else { 4. }))
        .child(main_row)
        .child(when(
            move || data.with(|r| r.folder),
            move || {
                button(
                    ctx,
                    None,
                    "打开文件夹",
                    ButtonVariant::Ghost,
                    || false,
                    || false,
                    || true,
                    move || press(RowAction::Folder),
                )
            },
        ))
        .child(icon_button(
            ctx,
            ERASE,
            "删除离线任务",
            deleting,
            || false,
            move || press(RowAction::Delete),
        ))
}

#[derive(Clone, PartialEq)]
pub struct Queue<K> {
    pub rows: Vec<(K, TaskRow)>,
    pub loading: bool,
    pub notice: Option<String>,
}

pub enum Command<K> {
    Row(K, RowAction),
    Queue(QueueAction),
}

pub fn manager<K: Clone + Eq + std::hash::Hash + 'static>(
    ctx: Memo<impl ControlContext>,
    queue: Signal<Queue<K>>,
    format: fn(u64) -> String,
    send: impl Fn(Command<K>) + Copy + 'static,
) -> View {
    let filter = signal(Filter::All);
    let handle = element_ref();
    let width = signal(0.);
    let indices = computed(move || {
        let filter = filter.get();
        queue.with(|q| {
            q.rows
                .iter()
                .enumerate()
                .filter_map(|(i, (_, row))| filter.includes(row.transfer.phase).then_some(i))
                .collect::<Vec<_>>()
        })
    });
    let index = move |position: usize| indices.with(|items| items.get(position).copied());
    let key = move |position: usize| {
        index(position).and_then(|i| queue.with(|q| q.rows.get(i).map(|r| r.0.clone())))
    };
    let has =
        move |phase| queue.with(|q| q.rows.iter().any(|(_, row)| row.transfer.phase == phase));
    let running = move || has(Phase::Queued) || has(Phase::Downloading);
    let tile = move |at: Position| {
        let data = computed(move || {
            index(at.index())
                .and_then(|i| queue.with(|q| q.rows.get(i).map(|r| r.1.clone())))
                .unwrap_or_default()
        });
        let anchor = element_ref();
        let menu = signal(None::<K>);
        let press = move |action| {
            if let Some(k) = key(at.index()) {
                if action == RowAction::Menu {
                    menu.set(Some(k))
                } else {
                    send(Command::Row(k, action))
                }
            }
        };
        view()
            .element_ref(&anchor)
            .child(task_row(
                ctx,
                at,
                data,
                move || width.get(),
                format,
                |_| false,
                press,
            ))
            .child(dynamic(move || {
                let k = menu.get()?;
                if Some(k) != key(at.index()) {
                    return None;
                }
                let dismiss = move || menu.set(None);
                let action = move |title: &'static str, event| {
                    button(
                        ctx,
                        None,
                        title,
                        ButtonVariant::Ghost,
                        || false,
                        || false,
                        || true,
                        move || {
                            dismiss();
                            press(event)
                        },
                    )
                };
                let panel = view()
                    .child(action(data.with(|r| r.primary()), RowAction::Primary))
                    .child(
                        data.with(|r| r.folder)
                            .then(|| action("打开文件夹", RowAction::Folder)),
                    )
                    .child(action("删除", RowAction::Delete));
                Some(crate::sheet::anchored_popover(
                    anchor,
                    panel,
                    || px(8.),
                    signal(None),
                    |_| {},
                    dismiss,
                ))
            }))
    };
    view()
        .size_full()
        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
        .child(filters(ctx, filter, move |next| {
            filter.set(next);
            handle.scroll_to_offset(px(0.), false);
        }))
        .child(summary(
            ctx,
            move || {
                queue.with(|q| {
                    let done = q
                        .rows
                        .iter()
                        .filter(|(_, r)| r.transfer.phase == Phase::Complete)
                        .count();
                    let bytes = q
                        .rows
                        .iter()
                        .fold(0u64, |n, (_, r)| n.saturating_add(r.transfer.bytes));
                    format!("已完成 {done}/{} · {}", q.rows.len(), format(bytes))
                })
            },
            running,
            move |action| match action {
                QueueAction::Pause => running(),
                QueueAction::Resume => has(Phase::Paused),
                QueueAction::ClearCompleted => has(Phase::Complete),
            },
            move |action| send(Command::Queue(action)),
        ))
        .child(dynamic(move || {
            queue
                .with(|q| q.notice.clone())
                .map(|message| Notice::Error.inline(ctx, message))
        }))
        .child(
            when(
                move || indices.with(Vec::is_empty),
                move || {
                    dynamic(move || {
                        if queue.with(|q| q.loading) {
                            Notice::Loading.panel(ctx, "正在读取离线任务", None)
                        } else {
                            Notice::Empty.panel(ctx, "暂无下载任务", None)
                        }
                    })
                },
            )
            .otherwise(move || {
                tasks(
                    ctx,
                    handle,
                    move || indices.with(Vec::len),
                    key,
                    tile,
                    || {},
                )
            }),
        )
}

#[derive(Clone, PartialEq)]
pub struct Episode {
    pub id: usize,
    pub title: String,
    pub selected: bool,
    pub available: bool,
}

impl Episode {
    pub fn toggle(&self, range: bool) -> Option<PickerAction> {
        self.available
            .then_some(PickerAction::Check(self.id, !self.selected, range))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerAction {
    Retry,
    RetryStreams,
    AudioOnly(bool),
    Video(u32),
    Audio(u32),
    Codec(u32),
    Subtitles(bool),
    Scope(Option<usize>),
    Check(usize, bool, bool),
    Current,
    All,
    Clear,
    Confirm,
    Manager,
}

#[derive(Clone, Default, PartialEq)]
pub struct Picker {
    pub loading: bool,
    pub error: Option<String>,
    pub audio_only: bool,
    pub subtitles: bool,
    pub streams: Vec<Selector>,
    pub streams_error: Option<String>,
    pub scope: Option<Selector>,
    pub episodes: Vec<Episode>,
    pub current: Option<usize>,
    pub reveal: Option<usize>,
    pub search: bool,
    pub selected: usize,
    pub can_clear: bool,
    pub can_confirm: bool,
    pub estimate: Option<String>,
    pub notice: Option<String>,
}

#[derive(Clone, PartialEq)]
pub struct Selector {
    pub label: String,
    pub options: Vec<(String, bool, PickerAction)>,
}

fn episode_grid(
    ctx: Memo<impl ControlContext>,
    model: Signal<Picker>,
    range: Signal<bool>,
    press: impl Fn(PickerAction) + Copy + 'static,
) -> impl IntoElement {
    let rows = element_ref();
    let reveal = computed(move || model.with(|m| m.reveal));
    effect(move || {
        if let Some(i) = reveal.get() {
            rows.scroll_to_index((i / 3) as u32, Percentage(0.5), px(0.), false);
        }
    });
    let count = move || model.with(|m| m.episodes.len().div_ceil(3));
    list(count, move |pos| {
        let cell = move |col: usize| {
            let item =
                computed(move || model.with(|m| m.episodes.get(pos.index() * 3 + col).cloned()));
            view().flex_1().min_w_0().child(dynamic(move || {
                let e = item.get()?;
                let label = format!("{} {}", if e.selected { "☑" } else { "☐" }, e.title);
                let caption = text(label)
                    .number_of_lines(1)
                    .text_size(move || px(ctx.get().controls().typography.label))
                    .text_color(if e.available {
                        tokens::INK
                    } else {
                        tokens::MUTED
                    });
                let cell = view()
                    .h(px(31.))
                    .justify_center()
                    .rounded(px(5.))
                    .px(px(6.))
                    .role(AccessibilityRole::Checkbox)
                    .label(e.title.clone())
                    .disabled(!e.available)
                    .accessibility_state(selection(e.selected))
                    .bg(if e.selected {
                        tokens::SELECTION
                    } else {
                        tokens::SURFACE
                    })
                    .hover(|v| v.bg(tokens::HOVER))
                    .child(caption)
                    .on_press(move |ev: &nsh_core::PressEvent| {
                        if let Some(a) = e.toggle(range.get() || ev.modifiers.shift) {
                            press(a);
                            range.set(false);
                        }
                    });
                Some(cell)
            }))
        };
        view()
            .flex_row()
            .h(px(34.))
            .gap(px(4.))
            .children((0..3).map(cell))
    })
    .estimated_item_size(px(34.))
    .element_ref(&rows)
    .h(move || px(count().min(5) as f32 * 34.))
}

pub fn picker(
    ctx: Memo<impl ControlContext>,
    model: Signal<Picker>,
    search: impl Fn() -> View + Copy + 'static,
    press: impl Fn(PickerAction) + Copy + 'static,
) -> View {
    use crate::library_list::{choices, flow};
    use PickerAction as A;
    let action = move |label: &'static str, event: A, enabled: bool, active: bool| {
        button(
            ctx,
            None,
            label,
            ButtonVariant::Ghost,
            || false,
            move || active,
            move || enabled,
            move || press(event),
        )
        .px(px(7.))
    };
    let select = move |field: Selector| choices(ctx, field.label, field.options, press);
    let range = signal(false);
    let ready = computed(move || model.with(|m| !m.loading && m.error.is_none()));
    let parameters = move || {
        model.with(|m| {
            let error = m.streams_error.as_ref().map(|error| {
                flow()
                    .child(Notice::Error.inline(ctx, error.clone()))
                    .child(action("重试", A::RetryStreams, true, false))
            });
            let pending = m.streams.is_empty() && error.is_none();
            flow()
                .child(action("视频", A::AudioOnly(false), true, !m.audio_only))
                .child(action("仅音频", A::AudioOnly(true), true, m.audio_only))
                .children(m.streams.iter().cloned().map(select))
                .child(error)
                .child(pending.then(|| Notice::Loading.inline(ctx, "正在读取缓存格式…")))
                .child(action("离线缓存", A::Manager, true, false))
        })
    };
    let episodes = move || {
        let edit = move || {
            model.with(|m| {
                let any = m.episodes.iter().any(|e| e.available && !e.selected);
                flow()
                    .child(action("仅当前集", A::Current, m.current.is_some(), false))
                    .child(action("全选本组", A::All, any, false))
                    .child(action("清空", A::Clear, m.can_clear, false))
            })
        };
        let extend = button(
            ctx,
            None,
            "范围",
            ButtonVariant::Ghost,
            || false,
            move || range.get(),
            || true,
            move || range.update(|v| *v = !*v),
        )
        .px(px(6.));
        let tools = flow()
            .child(dynamic(move || model.with(|m| m.scope.clone().map(select))))
            .child(when(move || model.with(|m| m.search), search))
            .child(dynamic(edit))
            .child(extend);
        view()
            .gap(px(4.))
            .child(tools)
            .child(episode_grid(ctx, model, range, press))
            .child(when(
                move || model.with(|m| m.episodes.is_empty()),
                move || Notice::Empty.inline(ctx, "没有匹配的分集"),
            ))
    };
    let footer = move || {
        model.with(|m| {
            let enabled = m.can_confirm;
            let label = if m.subtitles {
                "☑ 缓存字幕与分段信息"
            } else {
                "☐ 缓存字幕与分段信息"
            };
            let subtitles = (!m.audio_only)
                .then(|| action(label, A::Subtitles(!m.subtitles), true, m.subtitles));
            let estimate = text(m.estimate.clone().unwrap_or_else(|| "大小未知".into()))
                .text_size(px(12.))
                .text_color(tokens::MUTED);
            let confirm = button(
                ctx,
                Some(DOWNLOAD),
                format!("开始缓存 · {} 集", m.selected),
                ButtonVariant::Primary,
                || false,
                || false,
                move || enabled,
                move || press(A::Confirm),
            )
            .test_id("enqueue-cache");
            flow()
                .justify_end()
                .child(subtitles)
                .child(estimate)
                .child(confirm)
        })
    };
    let status = move || {
        model.with(|m| match &m.error {
            Some(error) => flow()
                .child(Notice::Error.inline(ctx, error.clone()))
                .child(action("重试", A::Retry, true, false)),
            None => Notice::Loading.inline(ctx, "正在读取缓存分集…"),
        })
    };
    let content = move || {
        view()
            .gap(px(8.))
            .child(dynamic(parameters))
            .child(when(move || model.with(|m| m.scope.is_some()), episodes))
            .child(dynamic(move || {
                model.with(|m| {
                    m.notice
                        .clone()
                        .map(|message| Notice::Error.inline(ctx, message))
                })
            }))
            .child(dynamic(footer))
    };
    view()
        .w_full()
        .bg(tokens::SURFACE)
        .rounded(px(8.))
        .border_1()
        .border_color(tokens::BORDER)
        .p(px(10.))
        .child(when(ready, content).otherwise(move || dynamic(status)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_filters_keep_paused_transfers_and_failed_deletions_reachable() {
        assert!(Filter::Downloading.includes(Phase::Paused));
        assert!(Filter::Downloading.includes(Phase::Queued));
        assert!(!Filter::Downloading.includes(Phase::Failed));
        assert!(Filter::Failed.includes(Phase::DeleteFailed));
        assert!(Filter::All.includes(Phase::Removing));
        assert!(Filter::Completed.includes(Phase::Complete));
    }

    #[test]
    fn transfer_switches_to_private_playback_progress_on_completion() {
        let mut task = Transfer {
            phase: Phase::Downloading,
            bytes: 500,
            total: Some(400),
            ..Default::default()
        };
        assert_eq!(task.fraction(), 1.);
        assert_eq!(task.phase.primary(), "暂停");
        task.total = Some(0);
        assert_eq!(task.fraction(), 0.);
        task.phase = Phase::Failed;
        assert_eq!(task.phase.primary(), "重试");
        task.phase = Phase::Complete;
        assert_eq!(task.phase.primary(), "播放");
        assert_eq!(task.fraction(), 0.);
        task.playback = Some((20, 80));
        assert_eq!(task.fraction(), 0.25);
    }

    #[test]
    fn episode_choices_skip_existing_downloads_and_extend_ranges() {
        let mut episode = Episode {
            id: 7,
            title: String::new(),
            selected: false,
            available: false,
        };
        assert_eq!(episode.toggle(false), None);
        episode.available = true;
        assert_eq!(
            episode.toggle(true),
            Some(PickerAction::Check(7, true, true))
        );
        episode.selected = true;
        assert_eq!(
            episode.toggle(false),
            Some(PickerAction::Check(7, false, false))
        );
    }
    use nsh_core::{ApproxTextEngine, Core, EventKind, EventPayload, MountItem, element::Root};

    #[component]
    fn QueueFixture() -> impl IntoElement {
        let items = signal(Queue {
            rows: (0..200)
                .map(|i| {
                    (
                        i,
                        TaskRow {
                            title: format!("任务 {i}"),
                            transfer: Transfer {
                                phase: if i == 199 {
                                    Phase::Failed
                                } else {
                                    Phase::Complete
                                },
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                    )
                })
                .collect(),
            loading: false,
            notice: None,
        });
        manager(
            computed(tokens::ControlStyle::default),
            items,
            |v| v.to_string(),
            move |cmd| {
                if let Command::Row(id, RowAction::Primary) = cmd {
                    items.update(|q| q.notice = Some(format!("重试 {id}")));
                }
            },
        )
    }

    #[test]
    fn filtering_a_virtual_queue_resolves_the_original_task_key() -> Result<(), &'static str> {
        let mut core = Core::new(
            ApproxTextEngine,
            Size {
                width: px(760.),
                height: px(520.),
            },
        );
        core.mount_root(&Root::of::<QueueFixture>());
        let batch = core.commit().ok_or("queue")?;
        let visible = |batch: &nsh_core::MountBatch| {
            batch
                .items
                .iter()
                .any(|item| matches!(item,MountItem::Text{text,..} if text.text=="任务 199"))
        };
        let find = |batch: &nsh_core::MountBatch, name: &str| {
            batch.items.iter().find_map(|item| match item {
                MountItem::ViewProps { id, props }
                    if props.test_id.as_deref() == Some(name)
                        || props.accessibility.label.as_deref() == Some(name) =>
                {
                    Some(*id)
                }
                _ => None,
            })
        };
        assert!(!visible(&batch));
        let filter = find(&batch, "失败").ok_or("filter")?;
        core.component_event(filter, EventKind::Press, &EventPayload::None);
        let changes = core.commit().ok_or("filtered queue")?;
        assert!(visible(&changes));
        let retry = find(&changes, "download-0")
            .or_else(|| find(&batch, "download-0"))
            .ok_or("failed task")?;
        core.component_event(retry, EventKind::Press, &EventPayload::None);
        assert!(
            core.commit()
                .ok_or("retry")?
                .items
                .iter()
                .any(|item| matches!(item,MountItem::Text{text,..} if text.text=="重试 199"))
        );
        Ok(())
    }

    #[component]
    fn PickerFixture() -> impl IntoElement {
        let model = signal(Picker {
            scope: Some(Selector {
                label: "分集".into(),
                options: vec![],
            }),
            episodes: vec![Episode {
                id: 5,
                title: "第五集".into(),
                selected: false,
                available: true,
            }],
            ..Default::default()
        });
        picker(
            computed(tokens::ControlStyle::default),
            model,
            view,
            move |event| {
                if event == PickerAction::Check(5, true, false) {
                    model.update(|m| {
                        m.selected = 1;
                        m.can_confirm = true;
                    });
                }
            },
        )
    }

    #[test]
    fn choosing_an_episode_enables_confirmation() -> Result<(), &'static str> {
        let mut core = Core::new(
            ApproxTextEngine,
            Size {
                width: px(650.),
                height: px(450.),
            },
        );
        core.mount_root(&Root::of::<PickerFixture>());
        let batch = core.commit().ok_or("picker")?;
        let episode = batch
            .items
            .iter()
            .find_map(|item| match item {
                MountItem::ViewProps { id, props }
                    if props.accessibility.label.as_deref() == Some("第五集") =>
                {
                    Some(*id)
                }
                _ => None,
            })
            .ok_or("episode")?;
        core.component_event(episode, EventKind::Press, &EventPayload::None);
        assert!(core.commit().ok_or("selection")?.items.iter().any(|item|matches!(item,MountItem::ViewProps{props,..} if props.test_id.as_deref()==Some("enqueue-cache") && !props.accessibility.state.disabled)));
        Ok(())
    }
}
