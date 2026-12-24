use super::*;
use crate::{
    kit::{
        controls::{cover_scrim, icon_button},
        focus::{focus_chrome, shows_focus},
    },
    policy::{InputMode, WindowClass},
    tokens::{self, TypeScale},
};
use nsh_core::element::ImageSrc;

fn primary_label(state: &State) -> &'static str {
    match state {
        State::Complete => "播放",
        State::Downloading | State::Queued => "暂停",
        State::Paused => "继续",
        State::Failed(_) => "重试",
        State::Removing => "删除中",
        State::DeleteFailed(_) => "重试删除",
    }
}

fn status(row: &Row) -> String {
    let info = transfer_status(row);
    if row.key.kind == app_core::offline::Kind::Audio {
        format!("音频 · {info}")
    } else {
        info
    }
}

fn transfer_status(row: &Row) -> String {
    let state = match &row.state {
        State::Queued => "等待下载",
        State::Downloading => "正在下载",
        State::Paused => "已暂停",
        State::Failed(_) => "下载失败，请检查网络与剩余空间后重试",
        State::Complete => {
            let quality = row.quality.map_or("已完成", |q| q.label());
            return format!("{quality}   ·   {}", format_size(row.progress.bytes));
        }
        State::Removing => "正在删除",
        State::DeleteFailed(_) => "删除失败，请重试",
    };
    match row.progress.total.filter(|total| *total > 0) {
        Some(total) => format!(
            "{state} · {:.0}% · {:.1} / {:.1} MiB",
            (row.progress.bytes as f64 / total as f64 * 100.).min(100.),
            row.progress.bytes as f64 / 1048576.,
            total as f64 / 1048576.
        ),
        None if row.progress.bytes > 0 => {
            format!("{state} · {:.1} MiB", row.progress.bytes as f64 / 1048576.)
        }
        None => state.into(),
    }
}

pub(super) fn fraction(row: &Row, remember: bool) -> f32 {
    let (position, total) = if row.state == State::Complete {
        if !remember {
            return 0.;
        }
        (row.position_ms, row.duration_ms)
    } else {
        (row.progress.bytes, row.progress.total.unwrap_or_default())
    };
    if total > 0 {
        (position as f32 / total as f32).min(1.)
    } else {
        0.
    }
}

use ui_model::format::format_bytes as format_size;

impl Manager {
    pub(super) fn summary(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .flex_none()
            .flex_row()
            .items_center()
            .pl(move || {
                let p = ctx.get();
                px(p.overscan_padding().left + if p.is_tv() { 24. } else { 16. })
            })
            .pr(move || {
                let p = ctx.get();
                px(p.overscan_padding().right + if p.is_tv() { 24. } else { 16. })
            })
            .py(px(10.))
            .gap(px(10.))
            .child(
                text(move || {
                    self.rows.with(|rows| {
                        if rows.is_empty() {
                            return "离开应用会暂停下载，返回后可继续".to_owned();
                        }
                        let complete = rows
                            .iter()
                            .filter(|row| row.state == State::Complete)
                            .count();
                        let bytes = rows
                            .iter()
                            .fold(0u64, |bytes, row| bytes.saturating_add(row.progress.bytes));
                        format!(
                            "已完成 {complete} / {}   ·   {}",
                            rows.len(),
                            format_size(bytes)
                        )
                    })
                })
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                .text_color(rgb(tokens::MUTED))
                .number_of_lines(1)
                .flex_1()
                .min_w_0(),
            )
            .child(when(
                move || self.rows.with(|r| !r.is_empty()),
                move || {
                    text(move || {
                        let p = ctx.get();
                        match p.input {
                            InputMode::DpadRemote => "菜单键按组连播   ·   离开应用会暂停下载",
                            InputMode::SiriRemote => "顶部管理可按组连播   ·   离开应用会暂停下载",
                            InputMode::Touch | InputMode::PointerKeyboard => {
                                if p.window == WindowClass::Compact {
                                    "长按连播"
                                } else {
                                    "长按已完成项可按组连播   ·   离开应用会暂停下载"
                                }
                            }
                        }
                    })
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                    .text_color(rgb(tokens::MUTED))
                    .number_of_lines(1)
                },
            ))
    }

    pub(super) fn list(self) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        list(
            move || self.rows.with(Vec::len),
            move |at| Tile { manager: self, at }.view(),
        )
        .test_id("downloads-list")
        .element_ref(&self.list)
        .flex_1()
        .estimated_item_size(move || px(if ctx.get().is_tv() { 142. } else { 115. }))
        .key_at(move |index| {
            self.rows
                .with(|rows| rows.get(index).map(|row| row.key.clone()))
        })
        .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
    }
}

#[derive(Clone, Copy)]
struct Tile {
    manager: Manager,
    at: Position,
}

impl Tile {
    fn read<T>(self, read: impl FnOnce(&Row) -> T) -> Option<T> {
        let index = self.at.index();
        self.manager.rows.with(|rows| rows.get(index).map(read))
    }

    fn key(self) -> Option<Key> {
        self.read(|row| row.key.clone())
    }

    fn poster(self) -> View {
        let shell = self.manager.shell;
        let ctx = shell.ui_ctx;
        let cover = computed(move || self.read(|row| row.cover.clone()).flatten());
        let duration = computed(move || self.read(|row| row.duration_ms / 1000).unwrap_or(0));
        view()
            .w(move || {
                let p = ctx.get();
                px(if p.is_tv() {
                    180.
                } else if p.window == WindowClass::Compact {
                    108.
                } else {
                    152.
                })
            })
            .aspect_ratio(16. / 9.)
            .flex_none()
            .rounded(px(tokens::radius::SM))
            .overflow_hidden()
            .bg(rgb(tokens::SELECTION))
            .items_center()
            .justify_center()
            .child(dynamic(move || {
                icon(DOWNLOAD, if ctx.get().is_tv() { 36. } else { 25. }, || {
                    rgb(tokens::MUTED)
                })
            }))
            .child(when(
                move || cover.with(Option::is_some),
                move || {
                    image(move || {
                        ImageSrc::from(
                            cover.with(|c| {
                                c.as_ref().map_or_else(String::new, |c| c.uri().to_owned())
                            }),
                        )
                    })
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ResizeMode::Cover)
                },
            ))
            .child(when(move || duration.get() > 0, move || cover_scrim(28.)))
            .child(when(
                move || duration.get() > 0,
                move || {
                    view()
                        .absolute()
                        .bottom(px(5.))
                        .right(px(5.))
                        .rounded(px(tokens::radius::XS))
                        .px(px(4.))
                        .py(px(1.))
                        .bg(rgb(tokens::player::COVER_BADGE)
                            .opacity(tokens::player::COVER_BADGE_ALPHA))
                        .child(
                            text(move || clock(duration.get()))
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).badge)
                                })
                                .text_color(rgb(tokens::player::INK))
                                .number_of_lines(1),
                        )
                },
            ))
            .child(
                view()
                    .absolute()
                    .left(px(0.))
                    .bottom(px(0.))
                    .h(move || px(if ctx.get().is_tv() { 4. } else { 3. }))
                    .w(move || {
                        let remember = shell.preferences.with(|prefs| prefs.remember());
                        relative(self.read(|row| fraction(row, remember)).unwrap_or_default())
                    })
                    .bg(rgb(tokens::ACCENT)),
            )
    }

    fn view(self) -> View {
        let manager = self.manager;
        let ctx = manager.shell.ui_ctx;
        let narrow = move || ctx.get().window == WindowClass::Compact;
        let selected = move || {
            self.key()
                .is_some_and(|k| manager.focused(&Focus::Row(k, false)))
        };
        let deleting = move || {
            self.key()
                .is_some_and(|k| manager.focused(&Focus::Row(k, true)))
        };
        let caption = move || {
            self.read(|row| primary_label(&row.state))
                .unwrap_or_default()
        };
        let details = move || self.read(status).unwrap_or_default();

        let main_row = focus_chrome(
            view()
                .bind_test_id(move || format!("download-{}", self.at.index()))
                .flex_row()
                .items_center()
                .flex_1()
                .min_w_0()
                .p(move || px(if ctx.get().is_tv() { 10. } else { 8. }))
                .gap(move || px(if narrow() { 10. } else { 16. }))
                .role(AccessibilityRole::Button)
                .label(move || {
                    format!(
                        "{}，{}，{}",
                        caption(),
                        self.read(|row| row.title.clone()).unwrap_or_default(),
                        details()
                    )
                })
                .accessibility_state(move || selection(shows_focus(ctx.get(), selected())))
                .on_press(move || {
                    if let Some(key) = self.key() {
                        manager.shell.note_touch_input();
                        manager.primary(key);
                    }
                })
                .on_long_press(move || {
                    if let Some(key) = self.key() {
                        manager.shell.note_touch_input();
                        manager.offer(Some(key));
                    }
                })
                .child(self.poster())
                .child(
                    view()
                        .flex_1()
                        .min_w_0()
                        .gap(move || px(if ctx.get().is_tv() { 8. } else { 4. }))
                        .child(
                            text(move || self.read(|row| row.title.clone()).unwrap_or_default())
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).card_title)
                                })
                                .text_color(rgb(tokens::INK))
                                .number_of_lines(2),
                        )
                        .child(
                            text(details)
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).meta)
                                })
                                .text_color(rgb(tokens::MUTED))
                                .number_of_lines(1),
                        )
                        .child(when(narrow, move || {
                            text(caption)
                                .text_size(px(13.))
                                .text_color(rgb(tokens::ACCENT))
                                .number_of_lines(1)
                        })),
                )
                .child(when(
                    move || !narrow(),
                    move || {
                        view()
                            .flex_none()
                            .px(px(16.))
                            .h(move || px(if ctx.get().is_tv() { 46. } else { 38. }))
                            .items_center()
                            .justify_center()
                            .rounded(px(tokens::radius::MD))
                            .bg(rgb(tokens::SELECTION))
                            .child(
                                text(caption)
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).label)
                                    })
                                    .text_color(rgb(tokens::ACCENT))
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
            .border_color(tokens::hairline())
            .px(move || {
                let p = ctx.get();
                px(if p.is_tv() {
                    14.
                } else if p.window == WindowClass::Compact {
                    4.
                } else {
                    10.
                })
            })
            .py(move || px(if ctx.get().is_tv() { 8. } else { 5. }))
            .gap(move || px(if ctx.get().is_tv() { 10. } else { 4. }))
            .child(main_row)
            .child(icon_button(
                ctx,
                ERASE,
                "删除离线任务",
                deleting,
                || false,
                move || {
                    if let Some(key) = self.key() {
                        manager.shell.note_touch_input();
                        manager.confirm(key);
                    }
                },
            ))
    }
}
