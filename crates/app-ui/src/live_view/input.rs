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
        self.controls_visible = false;
        self.controls_hovered = false;
        self.controls_timer.take();
        self.hint.clear();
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
        } else {
            window.focus(origin.as_ref().unwrap_or(&self.focus), cx);
        }
        self.sync_pip_menu(window, cx);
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
        if self.dismiss_control_menu(window, cx) {
            return true;
        }
        if self.dismiss_chat_pane(window, cx) {
            return true;
        }
        if self.chat_composer_focused(window, cx) {
            self.return_from_chat(window, cx);
            return true;
        }
        if self.dismiss_chat_message(window, cx) {
            return true;
        }
        if self.fullscreen_chat {
            self.return_from_chat(window, cx);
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
                Shortcut::Lock | Shortcut::Fullscreen | Shortcut::Screenshot
            )
        {
            return true;
        }
        match shortcut {
            Shortcut::PlayPause => self.toggle_pause(cx),
            Shortcut::Fullscreen if !self.audio_only => {
                self.change_fullscreen(FullscreenMode::Native, window, cx)
            }
            Shortcut::VolumeUp => self.on_volume_action(VolumeAction::Step(STEP), window, cx),
            Shortcut::VolumeDown => self.on_volume_action(VolumeAction::Step(-STEP), window, cx),
            Shortcut::Danmaku => self.toggle_danmaku(cx),
            Shortcut::Mute => self.on_volume_action(VolumeAction::ToggleMute, window, cx),
            Shortcut::Pip if !fullscreen && !self.audio_only => {
                self.player_window.enter(window, cx)
            }
            Shortcut::Lock if fullscreen => self.toggle_control_lock(window, cx),
            Shortcut::Screenshot if !self.audio_only => self.take_screenshot(window, cx),
            Shortcut::ComposeDanmaku => self.open_keyboard_chat(window, cx),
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

    fn open_keyboard_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_control_panel();
        if self.is_player_fullscreen(window) {
            self.fullscreen_chat = true;
        }
        self.focus_chat_composer(window, cx);
        cx.notify();
    }

    pub(super) fn return_from_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fullscreen_chat = false;
        window.focus(&self.focus, cx);
        self.show_controls(window, cx);
        cx.notify();
    }

    pub(crate) fn cycle_keyboard_region(
        &mut self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.player_window.in_pip()
            || self.is_player_fullscreen(window)
            || crate::ui::player::input::editing_input(window)
        {
            return;
        }
        let regions = [&self.focus, &self.interaction_focus, self.chat_region()];
        let current = regions
            .iter()
            .position(|focus| focus.contains_focused(window, cx));
        let next = match (current, backwards) {
            (Some(index), true) => (index + regions.len() - 1) % regions.len(),
            (Some(index), false) => (index + 1) % regions.len(),
            (None, true) => regions.len() - 1,
            (None, false) => 0,
        };
        window.focus(regions[next], cx);
        cx.notify();
    }

    pub(crate) fn shortcut_available(
        &self,
        shortcut: Shortcut,
        window: &Window,
        cx: &gpui_kit::App,
    ) -> bool {
        let fullscreen = self.is_player_fullscreen(window);
        if crate::ui::player::input::editing_input(window)
            || (shortcut != Shortcut::PlayPause && !self.focus.is_focused(window))
            || self.player_window.in_pip()
        {
            return false;
        }
        if fullscreen
            && self.controls_locked
            && !matches!(
                shortcut,
                Shortcut::Lock | Shortcut::Fullscreen | Shortcut::Screenshot
            )
        {
            return false;
        }
        match shortcut {
            Shortcut::PlayPause => self.active().is_some(),
            Shortcut::Fullscreen => !self.audio_only,
            Shortcut::VolumeUp
            | Shortcut::VolumeDown
            | Shortcut::Mute
            | Shortcut::Danmaku
            | Shortcut::ComposeDanmaku => true,
            Shortcut::Screenshot => !self.audio_only && self.frame.read(cx).current.is_some(),
            Shortcut::Pip => !fullscreen && !self.audio_only && self.active().is_some(),
            Shortcut::Lock => fullscreen,
            _ => false,
        }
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
