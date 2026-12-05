use gpui_kit::{Context, ScrollEvent, Window, component::WindowExt};

use crate::{
    detail::screenshot::save_png,
    shortcuts::Shortcut,
    ui::player::{
        input::{FullscreenMode, ScrollAction},
        volume::{STEP, VolumeAction},
    },
};

use super::LiveView;

impl LiveView {
    pub(crate) fn is_player_fullscreen(&self, window: &Window) -> bool {
        FullscreenMode::active(self.fullscreen, window)
    }

    pub fn toggle_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change_fullscreen(FullscreenMode::Native, window, cx);
    }

    pub(super) fn change_fullscreen(
        &mut self,
        mode: FullscreenMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.player_window.in_pip() {
            return;
        }
        let origin = if self.is_player_fullscreen(window) {
            self.fullscreen_focus.take()
        } else {
            window.focused(cx)
        };
        self.close_control_panel();
        self.controls_locked = false;
        self.controls_hovered = false;
        self.controls_timer.take();
        FullscreenMode::toggle(&mut self.fullscreen, mode, window);
        if self.fullscreen.is_some() {
            self.fullscreen_focus = origin;
            self.long_controls = cx
                .global::<crate::LocalHistory>()
                .store()
                .ok()
                .and_then(|store| store.player_options().ok())
                .is_some_and(|options| options.long_controls);
            window.focus(&self.focus, cx);
            self.show_controls(window, cx);
            self.player_hint("按 Esc 退出全屏", window, cx);
        } else {
            self.hint.clear();
            window.focus(origin.as_ref().unwrap_or(&self.focus), cx);
        }
        cx.notify();
    }

    pub(super) fn keep_controls(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        self.controls_hovered
            || self.control_menu.active().is_some()
            || self.active().is_none_or(|active| active.paused)
            || window.focused(cx).is_some_and(|focus| focus != self.focus)
    }

    pub(super) fn show_controls(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.controls_locked || (!self.is_player_fullscreen(window) && self.fullscreen.is_none())
        {
            return;
        }
        if !self.controls_visible {
            self.controls_visible = true;
            cx.notify();
        }
        self.controls_timer.take();
        if self.keep_controls(window, cx) || !window.visibility().is_visible() {
            return;
        }
        let delay = crate::ui::player::control_delay(self.long_controls);
        self.controls_timer = Some(cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(delay).await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.controls_timer.take();
                if view.is_player_fullscreen(window) && !view.keep_controls(window, cx) {
                    view.controls_visible = false;
                    cx.notify();
                }
            });
        }));
    }

    pub(crate) fn player_hint(
        &mut self,
        text: impl Into<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.hint =
            crate::ui::player::Hint::show(|view: &mut Self| &mut view.hint, text, window, cx);
        cx.notify();
    }

    pub(crate) fn hide_overlay(&mut self, cx: &mut Context<Self>) {
        self.controls_timer.take();
        self.hint.clear();
        self.controls_visible = false;
        cx.notify();
    }

    pub(super) fn toggle_control_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.controls_locked = !self.controls_locked;
        if self.controls_locked {
            self.close_control_panel();
            self.controls_timer.take();
        } else {
            self.show_controls(window, cx);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(crate) fn dismiss_player(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.close_control_panel() {
            window.focus(&self.focus, cx);
            self.show_controls(window, cx);
            cx.notify();
            return true;
        }
        if self.is_player_fullscreen(window) {
            self.toggle_fullscreen(window, cx);
            return true;
        }
        false
    }

    pub(super) fn playback_key(
        &mut self,
        shortcut: Shortcut,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let fullscreen = self.is_player_fullscreen(window);
        if fullscreen
            && self.controls_locked
            && !matches!(
                shortcut,
                Shortcut::Lock
                    | Shortcut::Fullscreen
                    | Shortcut::InAppFullscreen
                    | Shortcut::Screenshot
            )
        {
            return true;
        }
        match shortcut {
            Shortcut::PlayPause => self.toggle_pause(cx),
            Shortcut::Fullscreen if !self.audio_only => {
                self.change_fullscreen(FullscreenMode::Native, window, cx)
            }
            Shortcut::InAppFullscreen if !self.audio_only => {
                self.change_fullscreen(FullscreenMode::InApp, window, cx)
            }
            Shortcut::VolumeUp => self.on_volume_action(VolumeAction::Step(STEP), window, cx),
            Shortcut::VolumeDown => self.on_volume_action(VolumeAction::Step(-STEP), window, cx),
            Shortcut::Danmaku => self.toggle_danmaku(cx),
            Shortcut::Mute => self.on_volume_action(VolumeAction::ToggleMute, window, cx),
            Shortcut::Pip if !fullscreen && !self.audio_only => {
                self.player_window.enter(window, cx)
            }
            Shortcut::Lock if fullscreen => self.toggle_control_lock(window, cx),
            Shortcut::Screenshot if fullscreen => self.take_screenshot(window, cx),
            Shortcut::SkipOrCompose => {
                if fullscreen {
                    self.toggle_fullscreen(window, cx);
                }
                self.focus_chat_composer(window, cx);
            }
            Shortcut::TripleOrRefresh => self.load(window, cx),
            _ => return false,
        }
        if fullscreen && self.is_player_fullscreen(window) {
            let message = match shortcut {
                Shortcut::VolumeUp | Shortcut::VolumeDown | Shortcut::Mute => {
                    Some(format!("音量 {}%", self.player_volume().level))
                }
                Shortcut::Danmaku => Some(if self.prefs.live_display.danmaku {
                    "弹幕已开启".into()
                } else {
                    "弹幕已关闭".into()
                }),
                _ => None,
            };
            if let Some(message) = message {
                self.player_hint(message, window, cx);
            }
            if shortcut == Shortcut::PlayPause {
                self.show_controls(window, cx);
            }
        }
        true
    }

    pub(super) fn player_scroll(
        &mut self,
        event: &ScrollEvent,
        size: [f32; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if (self.is_player_fullscreen(window) && self.controls_locked) || self.active().is_none() {
            return false;
        }
        if let Some(ScrollAction::Volume(delta)) =
            ScrollAction::from_event(event, self.prefs.wheel_volume, size)
        {
            self.on_volume_action(VolumeAction::Step(delta), window, cx);
            return true;
        }
        false
    }

    fn take_screenshot(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.screenshot.is_some() {
            return;
        }
        let Some(frame) = self.frame.read(cx).current.clone() else {
            self.player_hint("截图失败，当前画面尚未就绪。", window, cx);
            return;
        };
        let player = self.active().map(|active| active.player.as_ref());
        let saving = save_png(frame, player, cx.background_executor());
        self.screenshot = Some(cx.spawn_in(window, async move |view, cx| {
            let result = saving.await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.screenshot = None;
                match result {
                    Ok(path) => {
                        window.push_notification(format!("截图已保存到 {}", path.display()), cx);
                    }
                    Err(error) => window.push_notification(format!("截图失败。{error}"), cx),
                }
                cx.notify();
            });
        }));
    }
}
