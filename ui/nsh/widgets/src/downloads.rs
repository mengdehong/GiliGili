use crate::{
    controls::{ButtonVariant, button, cover_scrim, icon_button, selection},
    focus::{focus_chrome, shows_focus},
    icons::{DOWNLOAD, ERASE, icon},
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
    let caption = move || data.with(|r| r.transfer.phase.primary());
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
        .child(icon_button(
            ctx,
            ERASE,
            "删除离线任务",
            deleting,
            || false,
            move || press(RowAction::Delete),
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
}
