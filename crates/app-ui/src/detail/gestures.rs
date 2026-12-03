use std::time::Duration;

use gpui_kit::{ClickEvent, Context, Div, Task, Window, div, prelude::*, rgb};

use app_core::history::PlaybackSettings;

use crate::{LocalHistory, ui};

use super::{DetailView, Playback, input::Direction, options::OptionsPage};

const DOUBLE_CLICK_SEEK_DELAY: Duration = Duration::from_millis(500);

pub(super) struct PendingStageClick {
    direction: Direction,
    _task: Task<()>,
}

impl DetailView {
    pub(super) fn refresh_settings(&mut self, cx: &Context<Self>) {
        match cx
            .global::<LocalHistory>()
            .store()
            .and_then(|store| store.playback_settings().map_err(|error| error.to_string()))
        {
            Ok(settings) => {
                self.settings = settings;
                self.settings_error = None;
            }
            Err(error) => self.settings_error = Some(format!("无法读取播放设置。{error}")),
        }
    }

    fn change_settings(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut PlaybackSettings),
    ) {
        if crate::settings_view::DataSettings::busy(cx) {
            self.settings_error = Some("应用数据操作正在进行，请稍候。".into());
            cx.notify();
            return;
        }
        match cx.global::<LocalHistory>().store().and_then(|store| {
            let mut settings = store
                .playback_settings()
                .map_err(|error| error.to_string())?;
            edit(&mut settings);
            store
                .set_playback_settings(settings)
                .map_err(|error| error.to_string())?;
            Ok(settings)
        }) {
            Ok(settings) => {
                self.settings = settings;
                self.settings_error = None;
            }
            Err(error) => self.settings_error = Some(format!("无法保存播放设置。{error}")),
        }
        cx.notify();
    }

    pub(super) fn settings_panel(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.option_tabs(cx))
            .when(self.options_page == OptionsPage::Playback, |panel| {
                panel
                    .child(self.playback_checkbox(
                        "double-click-seek",
                        "左侧双击快退，右侧双击快进",
                        self.settings.double_click_seek,
                        cx.listener(|view, checked: &bool, _, cx| {
                            view.change_settings(cx, |settings| {
                                settings.double_click_seek = *checked
                            });
                        }),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(self.palette.muted))
                                    .child("双击跳转时长"),
                            )
                            .children([5, 10, 15].map(|seconds| {
                                ui::chip(
                                    ("double-click-seconds", seconds as usize),
                                    format!("{seconds} 秒"),
                                    self.settings.seek_seconds == seconds,
                                    self.palette,
                                )
                                .on_click(cx.listener(
                                    move |view, _, _, cx| {
                                        view.change_settings(cx, |settings| {
                                            settings.seek_seconds = seconds
                                        });
                                    },
                                ))
                            })),
                    )
            })
            .child(self.option_content(cx))
            .children(self.settings_error.as_ref().map(|error| {
                div()
                    .text_sm()
                    .text_color(rgb(self.palette.muted))
                    .child(error.clone())
            }))
    }

    pub(super) fn stage_clicks(&self, cx: &Context<Self>) -> Div {
        div().absolute().inset_0().flex().children(
            [Some(Direction::Backward), None, Some(Direction::Forward)]
                .into_iter()
                .enumerate()
                .map(|(index, direction)| {
                    div()
                        .id(("video-stage", index))
                        .h_full()
                        .flex_1()
                        .on_click(cx.listener(move |view, event, window, cx| {
                            view.click_stage(direction, event, window, cx);
                        }))
                }),
        )
    }

    fn click_stage(
        &mut self,
        direction: Option<Direction>,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.controls_locked(window) || self.speed_hold.applied() {
            return;
        }
        let seek_direction = direction.filter(|_| {
            self.settings.double_click_seek
                && matches!(self.playback, Playback::Active { .. })
                && matches!(event, ClickEvent::Mouse(_))
        });
        if let Some(pending) = self.pending_stage_click.take() {
            if seek_direction == Some(pending.direction)
                && matches!(event, ClickEvent::Mouse(mouse) if mouse.up.click_count == 2)
            {
                let seconds = match pending.direction {
                    Direction::Backward => -self.settings.seek_seconds,
                    Direction::Forward => self.settings.seek_seconds,
                };
                self.seek(seconds, cx);
                return;
            }
            self.toggle(window, cx);
        }
        if let Some(direction) = seek_direction {
            self.pending_stage_click = Some(PendingStageClick {
                direction,
                _task: cx.spawn_in(window, async move |view, cx| {
                    cx.background_executor()
                        .timer(DOUBLE_CLICK_SEEK_DELAY)
                        .await;
                    let _ = view.update_in(cx, |view, window, cx| {
                        view.pending_stage_click.take();
                        view.toggle(window, cx);
                    });
                }),
            });
        } else {
            self.toggle(window, cx);
        }
    }
}
