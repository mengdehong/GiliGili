use gpui_kit::{Context, ScrollEvent, Window};

use crate::{
    detail::{
        input::{FullscreenMode, ScrollAction},
        screenshot::write_png,
    },
    shortcuts::Shortcut,
    volume_control,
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
        self.panel = None;
        self.controls_locked = false;
        FullscreenMode::toggle(&mut self.fullscreen, mode, window);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn toggle_control_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.controls_locked = !self.controls_locked;
        if self.controls_locked {
            self.panel = None;
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(crate) fn dismiss_player(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.panel.take().is_some() {
            window.focus(&self.focus, cx);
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
                Shortcut::Lock | Shortcut::Fullscreen | Shortcut::InAppFullscreen | Shortcut::Screenshot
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
            Shortcut::VolumeUp => self.step_player_volume(volume_control::STEP, window, cx),
            Shortcut::VolumeDown => self.step_player_volume(-volume_control::STEP, window, cx),
            Shortcut::Danmaku => self.toggle_danmaku(cx),
            Shortcut::Mute => self.toggle_player_mute(window, cx),
            Shortcut::Pip if !fullscreen && !self.audio_only => {
                self.player_window.enter(window, cx)
            }
            Shortcut::Lock if fullscreen => self.toggle_control_lock(window, cx),
            Shortcut::Screenshot if fullscreen => self.take_screenshot(cx),
            Shortcut::SkipOrCompose => {
                if fullscreen {
                    self.toggle_fullscreen(window, cx);
                }
                self.focus_chat_composer(window, cx);
            }
            Shortcut::TripleOrRefresh => self.load(window, cx),
            _ => return false,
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
            self.step_player_volume(delta, window, cx);
            return true;
        }
        false
    }

    fn take_screenshot(&mut self, cx: &mut Context<Self>) {
        if self.screenshot.is_some() {
            return;
        }
        let Some(frame) = self.frame.read(cx).image.clone() else {
            self.feedback = Some("截图失败，当前画面尚未就绪。".into());
            cx.notify();
            return;
        };
        self.screenshot = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { write_png(&frame) })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.screenshot = None;
                view.feedback = Some(match result {
                    Ok(path) => format!("截图已保存到 {}", path.display()),
                    Err(error) => format!("截图失败。{error}"),
                });
                cx.notify();
            });
        }));
    }
}
