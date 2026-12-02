use gpui_kit::component::button::Button;
use gpui_kit::{
    ClickEvent, Context, Div,
    component::{Selectable, checkbox::Checkbox},
    div,
    prelude::*,
    rgb,
};

use app_core::history::PlaybackSettings;

use crate::{LocalHistory, ui};

use super::{DetailView, Playback, options::OptionsPage};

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

    fn change_settings(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut PlaybackSettings)) {
        if crate::settings_view::DataSettings::busy(cx) {
            self.settings_error = Some("应用数据操作正在进行，请稍候。".into());
            cx.notify();
            return;
        }
        match cx.global::<LocalHistory>().store().and_then(|store| {
            let mut settings = store.playback_settings().map_err(|error| error.to_string())?;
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

    pub(super) fn settings_button(&self, cx: &Context<Self>) -> Button {
        ui::player::icon_button("playback-settings", "settings", "播放设置", cx)
            .selected(self.settings_open)
            .aria_expanded(self.settings_open)
            .on_click(cx.listener(|view, _, window, cx| {
                view.settings_open = !view.settings_open;
                if view.is_player_fullscreen(window) {
                    view.show_controls(window, cx);
                }
                cx.notify();
            }))
    }

    pub(super) fn settings_panel(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(rgb(self.palette.border))
            .child(self.option_tabs(cx))
            .when(self.options_page == OptionsPage::Playback, |panel| {
                panel
                    .child(
                        Checkbox::new("double-click-seek")
                            .label("左侧双击快退，右侧双击快进")
                            .checked(self.settings.double_click_seek)
                            .on_change(cx.listener(|view, checked: &bool, _, cx| {
                                view.change_settings(cx, |settings| settings.double_click_seek = *checked);
                            })),
                    )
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
                                ui::button(
                                    ("double-click-seconds", seconds as usize),
                                    &format!("{seconds} 秒"),
                                    self.settings.seek_seconds == seconds,
                                )
                                .on_click(cx.listener(
                                    move |view, _, _, cx| {
                                        view.change_settings(cx, |settings| settings.seek_seconds = seconds);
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
        div()
            .absolute()
            .inset_0()
            .flex()
            .children(
                [-1, 0, 1]
                    .into_iter()
                    .enumerate()
                    .map(|(index, direction)| {
                        div()
                    .id(("video-stage", index))
                    .h_full()
                    .flex_1()
                    .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                        if matches!(event, ClickEvent::Mouse(mouse) if mouse.up.click_count == 2)
                            && !view.controls_locked(window)
                            && !view.speed_hold.applied()
                        {
                            if direction != 0
                                && view.settings.double_click_seek
                                && matches!(view.playback, Playback::Active { .. })
                            {
                                view.seek(direction * view.settings.seek_seconds, cx);
                            } else {
                                view.toggle(window, cx);
                            }
                        }
                    }))
                    }),
            )
    }
}
