//! Capture the confirmed playhead once. A QR code must stay still while
//! playback continues, and an unconfirmed scrub must not enter the URL.
use super::*;
use crate::picker::{Prompt, filter_dialog};
use nsh_core::element::ImageSrc;
use ui_model::{
    format::{format_time, seek_position},
    qr,
};

#[derive(Clone, PartialEq, Eq)]
enum Action {
    Seek,
    Share(String, Option<u64>),
    ClearWatched,
}

#[derive(Clone, Copy)]
pub(super) struct Tools {
    choices: Stored<Vec<Action>>,
    direct: Stored<bool>,
    active: Signal<Option<Action>>,
    input: Signal<String>,
    field: ElementRef,
    hint: Signal<&'static str>,
    render: Task,
    code: Signal<Option<ImageSrc>>,
}

impl Tools {
    pub(super) fn new() -> Self {
        Self {
            choices: stored(vec![]),
            direct: stored(false),
            active: signal(None),
            input: signal(String::new()),
            field: element_ref(),
            hint: signal(""),
            render: Task::new(),
            code: signal_with(None, SignalEquals::Never),
        }
    }

    pub(super) fn close(self) -> bool {
        if self.active.with_untracked(Option::is_none) {
            return false;
        }
        self.render.cancel();
        self.code.set(None);
        self.active.set(None);
        true
    }
}

impl Player {
    pub(in crate::features) fn confirmed(self) -> Option<u64> {
        if self.access.get_untracked().is_limited()
            || self
                .session
                .with_untracked(SessionState::pending_seek)
                .is_some()
            || self.has_error_untracked()
        {
            return None;
        }
        self.with_native_untracked(|s| {
            let s = s?;
            (s.output_ready() && s.duration_ms > 0 && !s.is_released())
                .then_some(s.position_ms.min(s.duration_ms))
        })
    }

    pub(in crate::features) fn public_address(self, at: Option<u64>) -> Option<String> {
        self.detail
            .get()
            .share_address(self.part.get_untracked(), at.map(Duration::from_millis))
    }

    pub(super) fn time_labels(self) -> Vec<String> {
        let mut labels = Vec::new();
        let mut actions = Vec::new();
        if !self.shell.tv
            && self.with_native_untracked(|s| {
                s.is_some_and(|s| s.output_ready() && !s.is_released() && s.duration_ms > 0)
            })
        {
            labels.push("跳转到时间".to_owned());
            actions.push(Action::Seek);
        }
        if let Some(position) = self.confirmed()
            && let Some(address) = self.public_address(Some(position))
        {
            labels.push(format!("分享当前时间点  ·  {}", clock(position / 1000)));
            actions.push(Action::Share(address, Some(position)));
        }
        if let Some(address) = self.public_address(None) {
            labels.push("分享视频链接".to_owned());
            actions.push(Action::Share(address, None));
        }
        if self.has_watched_ranges() {
            labels.push("清除已看区间".to_owned());
            actions.push(Action::ClearWatched);
        }
        self.time.choices.replace(actions);
        labels
    }

    pub(super) fn choose_time(self, index: usize) {
        let tools = self.time;
        let Some(action) = tools.choices.with(|items| items.get(index).cloned()) else {
            return;
        };
        if action == Action::ClearWatched {
            self.set_surface(PlayerSurface::None);
            self.clear_watched();
            return;
        }
        self.item.set(index);
        self.open_time_action(action, false);
    }

    pub(in crate::features) fn share_video(self) {
        let Some(address) = self.public_address(None) else {
            self.message("当前视频没有可分享的链接");
            return;
        };
        self.show_menu(Menu::Time);
        self.open_time_action(Action::Share(address, None), true);
    }

    pub(super) fn close_time_action(self) -> bool {
        if !self.time.close() {
            return false;
        }
        if self.time.direct.get() {
            self.set_surface(PlayerSurface::None);
        }
        true
    }

    fn open_time_action(self, action: Action, direct: bool) {
        if self.shell.tv && matches!(action, Action::Seek) {
            return;
        }
        let tools = self.time;
        tools.direct.replace(direct);
        tools.hint.set("");
        tools.code.set(None);
        match &action {
            Action::Seek => tools.input.set(if self.shell.tv {
                String::new()
            } else {
                format_time(self.position() as f64 / 1000.)
            }),
            Action::ClearWatched => return,
            Action::Share(address, _) => {
                let address = address.clone();
                self.shell.load(
                    tools.render,
                    Priority::Interactive,
                    move |_| {
                        qr::render(&address, qr::Size::Large)
                            .ok_or_else(|| RequestError::Unavailable("无法生成二维码".into()))
                    },
                    move |result| match result {
                        Ok(code) => tools
                            .code
                            .set(Some(ImageSrc::rgba(code.side, code.side, code.rgba))),
                        Err(_) => tools.hint.set("无法生成二维码"),
                    },
                );
            }
        }
        tools.active.set(Some(action));
    }

    pub(super) fn time_key(self, key: &str) -> bool {
        let Some(action) = self.time.active.get_untracked() else {
            return false;
        };
        match (key, action) {
            ("ok", Action::Seek) if self.shell.caps.fullscreen_input => self.time.field.focus(),
            ("ok", Action::Seek) => self.submit_time(&self.time.input.get_untracked()),
            ("ok", Action::Share(address, _)) if self.shell.caps.clipboard => {
                self.copy_address(address, true);
            }
            ("left" | "ok" | "menu", _) => {
                self.close_time_action();
            }
            _ => {}
        }
        true
    }

    fn submit_time(self, input: &str) {
        if self.active_menu_untracked() != Some(Menu::Time)
            || self.time.active.get_untracked() != Some(Action::Seek)
        {
            return;
        }
        let duration = self.duration_ms_untracked() as f64 / 1000.;
        match seek_position(input, duration) {
            Ok(seconds) => {
                self.time.close();
                self.set_surface(PlayerSurface::None);
                let target = (seconds * 1000.).round() as u64;
                self.command("seek", json!(target));
                self.show_sample(target, true);
                self.reveal();
            }
            Err(reason) => self.time.hint.set(reason),
        }
    }

    pub(in crate::features) fn copy_position(self) {
        if let Some(address) = self
            .confirmed()
            .and_then(|at| self.public_address(Some(at)))
        {
            self.copy_address(address, false);
        } else {
            self.message("当前没有可分享的播放位置");
        }
    }

    pub(in crate::features) fn copy_address(self, address: String, panel: bool) {
        self.copy_text(address, panel, "链接已复制");
    }

    pub(in crate::features) fn copy_text(self, value: String, panel: bool, success: &'static str) {
        if !self.shell.caps.clipboard {
            return;
        }
        let answer = kit::status::copy_text(value, success);
        self.clear_hint.owner.run(|| {
            spawn(async move {
                let message = answer.await;
                if panel {
                    self.time.hint.set(message);
                } else {
                    self.message(message);
                }
            });
        });
    }

    pub(super) fn time_overlay(self) -> Option<View> {
        let tools = self.time;
        let tv = self.shell.tv;
        let close = move || {
            self.close_time_action();
        };
        match tools.active.get()? {
            Action::ClearWatched => None,
            Action::Seek => Some(filter_dialog(
                self.shell,
                tools.input,
                "seek-time",
                Prompt::Seek(tools.field),
                move || {
                    let duration = self.duration_ms_untracked();
                    if !tools.hint.get().is_empty()
                        && let Err(reason) =
                            seek_position(&tools.input.get(), duration as f64 / 1000.)
                    {
                        return reason.to_owned();
                    }
                    format!(
                        "输入秒数或时:分:秒，当前 {} / {}",
                        format_time(self.position() as f64 / 1000.),
                        clock(duration / 1000)
                    )
                },
                close,
                move |s| self.submit_time(s),
            )),
            Action::Share(address, at) => {
                let side = move || {
                    let w = window();
                    px((w.height.0 - 170.)
                        .min(w.width.0 - 60.)
                        .clamp(96., if tv { 320. } else { 268. }))
                };
                let title = at.map_or_else(
                    || "分享视频链接".to_owned(),
                    |ms| format!("从 {} 开始播放", format_time(ms as f64 / 1000.)),
                );
                Some(
                    view()
                        .test_id("video-share")
                        .absolute()
                        .inset_0()
                        .bg(rgb(0).opacity(0.75))
                        .items_center()
                        .justify_center()
                        .child(view().absolute().inset_0().on_press(close))
                        .child(
                            view()
                                .bg(RAISED)
                                .rounded(px(12.))
                                .p(px(12.))
                                .max_w(move || px((window().width.0 - 20.).clamp(190., 460.)))
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(crate::kit::controls::sized_icon_button(
                                            self.shell.ui_ctx,
                                            BACK,
                                            "返回",
                                            44.,
                                            || false,
                                            || false,
                                            close,
                                        ))
                                        .child(label(title, if tv { 18. } else { 15. }, PRIMARY))
                                        .child(self.shell.caps.clipboard.then(|| {
                                            crate::kit::controls::sized_icon_button(
                                                self.shell.ui_ctx,
                                                COPY,
                                                "复制链接",
                                                44.,
                                                move || self.shell.keys.get(),
                                                || false,
                                                move || self.copy_address(address.clone(), true),
                                            )
                                            .test_id("share-copy")
                                        })),
                                )
                                .child(view().w(side).h(side).bg(rgb(0xffffff)).child(dynamic(
                                    move || {
                                        tools.code.get().map(|source| {
                                            image(source).test_id("share-qr").size_full()
                                        })
                                    },
                                )))
                                .child(label(
                                    move || {
                                        let hint = tools.hint.get();
                                        if hint.is_empty() {
                                            "用手机扫码打开视频"
                                        } else {
                                            hint
                                        }
                                    },
                                    if tv { 16. } else { 14. },
                                    MUTED,
                                )),
                        ),
                )
            }
        }
    }
}
