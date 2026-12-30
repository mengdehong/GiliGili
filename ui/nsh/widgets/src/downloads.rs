use crate::{
    controls::{
        ButtonVariant, SegmentedControl, SegmentedItem, button, cover_scrim, icon_button,
        render_icon_button, selection,
    },
    focus::{focus_chrome, shows_focus},
    icons::{self, DONE, DOWNLOAD, ERASE, icon},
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
    pub fn primary_icon(self) -> &'static str {
        match self {
            Self::Queued | Self::Downloading => icons::PAUSE,
            Self::Paused => DOWNLOAD,
            Self::Failed => icons::REFRESH,
            Self::Complete => icons::PLAY_SOLID,
            Self::Removing | Self::DeleteFailed => ERASE,
        }
    }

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
    pub waiting_for_wifi: bool,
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

    fn has_progress(self) -> bool {
        self.total.is_some_and(|n| n > 0)
            && matches!(
                self.phase,
                Phase::Downloading | Phase::Paused | Phase::Queued
            )
    }

    fn state_label(self) -> &'static str {
        match self.phase {
            Phase::Downloading => "正在下载",
            Phase::Queued if self.waiting_for_wifi => "等待 Wi-Fi",
            Phase::Queued => "等待下载",
            Phase::Paused => "已暂停",
            Phase::Failed => "下载失败",
            Phase::Complete => "已下载",
            Phase::Removing => "正在删除",
            Phase::DeleteFailed => "删除失败",
        }
    }

    fn activity(self, format: fn(u64) -> String) -> String {
        if self.phase == Phase::Downloading
            && let Some(speed) = self.speed.filter(|s| *s > 0)
        {
            return format!("{}/s", format(speed));
        }
        self.state_label().into()
    }

    fn trailing(self, format: fn(u64) -> String) -> String {
        match self.phase {
            Phase::Complete => format(self.bytes),
            Phase::Failed | Phase::DeleteFailed => self.phase.primary().to_owned(),
            _ if self.has_progress() => format!("{:.0}%", self.fraction() * 100.),
            _ if self.bytes > 0 => format(self.bytes),
            _ => String::new(),
        }
    }

    pub fn status(self, format: fn(u64) -> String) -> String {
        let label = match self.phase {
            Phase::Failed => "下载失败，请检查网络与剩余空间后重试",
            Phase::Complete => return format!("已完成 · {}", format(self.bytes)),
            Phase::DeleteFailed => "删除失败，请重试",
            _ => self.state_label(),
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
    const OPTIONS: [(Filter, &str); 4] = [
        (Filter::All, "全部"),
        (Filter::Downloading, "下载中"),
        (Filter::Completed, "已完成"),
        (Filter::Failed, "失败"),
    ];
    let items = OPTIONS
        .into_iter()
        .map(|(_, label)| SegmentedItem::new(label))
        .collect();
    view()
        .flex_none()
        .flex_row()
        .justify_center()
        .px(px(tokens::space::MD))
        .py(px(6.))
        .child(
            SegmentedControl::new()
                .equal_width(true)
                .full_width(true)
                .max_item_width(106.)
                .role(AccessibilityRole::Tab)
                .view(
                    ctx,
                    items,
                    move || OPTIONS.iter().position(|(f, _)| *f == active.get()),
                    |_| false,
                    || true,
                    move |index| {
                        if let Some((filter, _)) = OPTIONS.get(index) {
                            change(*filter);
                        }
                    },
                )
                .max_w(px(430.)),
        )
}

pub fn summary(
    ctx: Memo<impl ControlContext>,
    label: impl IntoReactive<SharedString>,
    notice: impl Fn() -> Option<&'static str> + Copy + 'static,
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
                .child(dynamic(move || {
                    notice().map(|message| {
                        text(message)
                            .test_id("downloads-summary-note")
                            .text_size(size)
                            .text_color(tokens::MUTED)
                            .number_of_lines(1)
                    })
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
    pub selected: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RowAction {
    Primary,
    Menu,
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

fn transfer_line(
    ctx: Memo<impl ControlContext>,
    data: Memo<TaskRow>,
    wide: impl Fn() -> bool + Copy + 'static,
    format: fn(u64) -> String,
) -> View {
    let transfer = move || data.with(|r| r.transfer);
    let phase = computed(move || transfer().phase);
    let progress = computed(move || transfer().has_progress());
    let size = move || px(ctx.get().controls().typography.meta);
    let tone = move || {
        match phase.get() {
            Phase::Complete => tokens::status::SUCCESS,
            Phase::Failed | Phase::DeleteFailed => tokens::status::DANGER,
            Phase::Downloading => tokens::ACCENT,
            _ => tokens::MUTED,
        }
        .rgba()
    };
    view()
        .gap(px(5.))
        .child(when(
            move || progress.get(),
            move || {
                view().h(px(4.)).rounded_full().bg(tokens::SELECTION).child(
                    view()
                        .h_full()
                        .rounded_full()
                        .bg(tone)
                        .w(move || relative(transfer().fraction())),
                )
            },
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(5.))
                .child(dynamic(move || match phase.get() {
                    Phase::Complete => Some(icon(icons::CHECK_CIRCLE, 15., tone)),
                    Phase::Failed | Phase::DeleteFailed => {
                        Some(icon(icons::WARNING_CIRCLE, 15., tone))
                    }
                    _ => None,
                }))
                .child(
                    text(move || transfer().activity(format))
                        .number_of_lines(1)
                        .tabular_nums()
                        .text_color(tone)
                        .text_size(size),
                )
                .child(view().min_w_0().flex_1().child(when(wide, move || {
                    text(move || {
                        let t = transfer();
                        if progress.get() {
                            format!(
                                "{} / {}",
                                format(t.bytes),
                                format(t.total.unwrap_or_default())
                            )
                        } else {
                            String::new()
                        }
                    })
                    .text_color(tokens::MUTED)
                    .text_size(size)
                    .number_of_lines(1)
                })))
                .child(
                    text(move || transfer().trailing(format))
                        .tabular_nums()
                        .number_of_lines(1)
                        .text_color(tokens::MUTED)
                        .text_size(size),
                ),
        )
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
    let secondary = move || focus(true);
    let phase = computed(move || data.with(|r| r.transfer.phase));
    let badges = computed(move || data.with(|r| r.badges.clone()));
    let caption = move || phase.get().primary();
    let details = move || data.with(|r| r.transfer.status(format));
    let cover = computed(move || data.with(|r| r.cover.clone()));
    let duration = computed(move || data.with(|r| r.duration.clone()));
    let poster = view()
        .w(move || {
            px(if tv() {
                180.
            } else if width() < 360. {
                92.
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
            icons::icon_bold(DOWNLOAD, if tv() { 36. } else { 25. }, || {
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
            move || {
                view()
                    .absolute()
                    .inset_0()
                    .pointer_events(PointerEvents::None)
                    .child(cover_scrim(28.))
                    .child(crate::VideoCard::duration(
                        move || duration.get(),
                        move || ctx.get().controls().typography.badge / 11.,
                        rgb(tokens::player::SCRIM).opacity(tokens::player::COVER_SCRIM_ALPHA),
                        rgb(0xffffff),
                    ))
            },
        ))
        .child(when(
            move || !tv() && badges.with(|b| !b.is_empty()),
            move || {
                view()
                    .absolute()
                    .top(px(5.))
                    .left(px(5.))
                    .right(px(5.))
                    .items_start()
                    .child(
                        view()
                            .max_w_full()
                            .rounded(px(4.))
                            .px(px(4.))
                            .bg(rgb(tokens::player::SCRIM).opacity(0.76))
                            .child(
                                text(move || badges.with(|b| b.join(" · ")))
                                    .number_of_lines(1)
                                    .text_size(move || px(ctx.get().controls().typography.badge))
                                    .text_color(rgb(0xffffff)),
                            ),
                    )
            },
        ))
        .child(
            crate::VideoCard::progress(
                move || {
                    if tv() || phase.get() == Phase::Complete {
                        data.with(|r| r.transfer.fraction())
                    } else {
                        0.
                    }
                },
                3.,
            )
            .h(move || px(if tv() { 4. } else { 3. })),
        );
    let selecting = move || data.with(|r| r.selected.is_some());
    let checked = move || data.with(|r| r.selected == Some(true));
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
                if selecting() {
                    format!(
                        "{}，{}",
                        if checked() { "已选中" } else { "选择" },
                        data.with(|row| row.title.clone()),
                    )
                } else {
                    format!(
                        "{}，{}，{}",
                        caption(),
                        data.with(|row| row.title.clone()),
                        details()
                    )
                }
            })
            .accessibility_state(move || {
                selection(if selecting() {
                    checked()
                } else {
                    shows_focus(ctx.get(), selected())
                })
            })
            .on_press(move || press(RowAction::Primary))
            .on_long_press(move || press(RowAction::Menu))
            .on_context_menu(move |_: &nsh_core::ContextMenuEvent| press(RowAction::Menu))
            .child(when(selecting, move || {
                view()
                    .flex_none()
                    .size(px(22.))
                    .rounded(px(tokens::radius::SM))
                    .border_1()
                    .border_color(move || {
                        if checked() {
                            tokens::ACCENT.rgba()
                        } else {
                            tokens::MUTED.rgba()
                        }
                    })
                    .bg(move || {
                        if checked() {
                            tokens::ACCENT.rgba()
                        } else {
                            tokens::transparent()
                        }
                    })
                    .items_center()
                    .justify_center()
                    .child(when(checked, move || {
                        icon(DONE, 15., || tokens::ON_ACCENT.rgba())
                    }))
            }))
            .child(poster)
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(move || px(if tv() { 8. } else { 4. }))
                    .child(
                        text(move || data.with(|row| row.title.clone()))
                            .text_size(move || px(ctx.get().controls().typography.card_title))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens::INK)
                            .number_of_lines(2),
                    )
                    .child(when(tv, move || {
                        view()
                            .gap(px(8.))
                            .child(dynamic(move || {
                                let tags = badges.get();
                                (!tags.is_empty()).then(|| {
                                    view().flex_row().gap(px(4.)).children(tags.into_iter().map(
                                        move |badge| {
                                            let caption = text(badge)
                                                .number_of_lines(1)
                                                .text_size(move || {
                                                    px(ctx.get().controls().typography.badge)
                                                })
                                                .text_color(tokens::MUTED);
                                            view()
                                                .rounded(px(4.))
                                                .bg(tokens::SELECTION)
                                                .px(px(5.))
                                                .child(caption)
                                        },
                                    ))
                                })
                            }))
                            .child(
                                text(details)
                                    .text_size(move || px(ctx.get().controls().typography.meta))
                                    .text_color(tokens::MUTED)
                                    .number_of_lines(1),
                            )
                    }))
                    .child(when(
                        move || !tv(),
                        move || transfer_line(ctx, data, move || !narrow(), format),
                    )),
            )
            .child(when(tv, move || {
                view()
                    .flex_none()
                    .px(px(16.))
                    .h(px(46.))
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
            })),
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
            move || !selecting() && tv(),
            move || {
                icon_button(
                    ctx,
                    ERASE,
                    "删除离线任务",
                    secondary,
                    || false,
                    move || press(RowAction::Delete),
                )
            },
        ))
        .child(when(
            move || !selecting() && !tv(),
            move || {
                view()
                    .flex_none()
                    .items_center()
                    .child(dynamic(move || {
                        let state = phase.get();
                        render_icon_button(
                            ctx,
                            state.primary_icon(),
                            state.primary(),
                            Some(44.),
                            || false,
                            || true,
                            move || state != Phase::Removing,
                            move || press(RowAction::Primary),
                        )
                    }))
                    .child(render_icon_button(
                        ctx,
                        icons::MORE_HORIZ,
                        "更多离线操作",
                        Some(44.),
                        secondary,
                        || false,
                        move || phase.get() != Phase::Removing,
                        move || press(RowAction::Menu),
                    ))
            },
        ))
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
    fn transfer_status_does_not_confuse_file_size_and_playback_progress() {
        let bytes = |n| format!("{n} B");
        let mut t = Transfer {
            phase: Phase::Downloading,
            bytes: 40,
            speed: Some(8),
            ..Default::default()
        };
        assert_eq!(t.activity(bytes), "8 B/s");
        assert_eq!(t.trailing(bytes), "40 B");
        t.total = Some(100);
        assert_eq!(t.trailing(bytes), "40%");
        t.phase = Phase::Paused;
        assert_eq!(t.activity(bytes), "已暂停");
        t.phase = Phase::Complete;
        t.playback = Some((3, 10));
        assert!(!t.has_progress());
        assert_eq!(t.trailing(bytes), "40 B");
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
        task.phase = Phase::Queued;
        task.bytes = 0;
        task.total = None;
        assert_eq!(task.status(|n| format!("{n} B")), "等待下载");
        task.waiting_for_wifi = true;
        assert_eq!(task.status(|n| format!("{n} B")), "等待 Wi-Fi");
    }
}
