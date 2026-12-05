use crate::{
    playback::render_frame,
    shortcuts::Shortcut,
    ui::{
        self,
        player::{
            input::PressedKeys,
            pip::{PipAction, PipContent, PipControls, PipKeyResult, PipSource, PlayerWindow},
        },
    },
};
use gpui_kit::{
    App, Context, Div, FocusHandle, KeyDownEvent, KeyUpEvent, ScrollEvent, Window,
    component::button::Button, div, prelude::*,
};

use super::{DetailView, Phase, Playback};

impl DetailView {
    pub(super) fn player_pin_button(&self, cx: &Context<Self>) -> Option<Button> {
        let label = self.player_window.parent_pin_label(cx)?;
        let pin =
            ui::button("pin-player", label, false).on_click(cx.listener(|view, _, window, cx| {
                view.close_control_panel();
                view.toggle_player_pin(window, cx);
            }));
        Some(self.menu_row(pin, "arrow-up", None, cx))
    }

    pub(super) fn toggle_player_pin(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.player_window.toggle_parent_pin(window, cx);
        #[cfg(target_os = "macos")]
        if let Playback::Active { media_track, .. } = &self.playback {
            media_track
                .update_menu_controls(|controls| controls.pinned = self.player_window.is_pinned());
        }
        cx.notify();
    }

    pub(super) fn enter_pip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.player_window.in_pip()
            || self.is_player_fullscreen(window)
            || !matches!(self.playback, Playback::Active { .. })
        {
            return;
        }
        if self.pip_display_size(cx).is_some() {
            self.cancel_player_input(cx);
        }
        self.player_window.enter(window, cx);
    }

    pub(super) fn pip_placeholder(&self, cx: &Context<Self>) -> Div {
        self.player_window.placeholder(cx)
    }

    pub(super) fn player_window_notice(&self) -> Option<Div> {
        self.player_window.notice(self.palette.player())
    }

    pub(super) fn stop_player_window(&mut self, window: Option<&Window>, cx: &mut Context<Self>) {
        self.player_window.reset(window, cx);
    }
}

impl PipSource for DetailView {
    fn pip_activated(&self, window: &Window, cx: &mut Context<Self>) {
        self.focus_player(window, cx);
    }

    fn pip_changed(&self, window: &Window, cx: &App) {
        self.sync_menu_controls(window, cx);
    }

    fn pip_window(&self) -> &PlayerWindow<Self> {
        &self.player_window
    }

    fn pip_window_mut(&mut self) -> &mut PlayerWindow<Self> {
        &mut self.player_window
    }

    fn playback_page_visible(&self) -> bool {
        self.page_visible
    }

    fn pip_focus(&self) -> &FocusHandle {
        &self.focus
    }

    fn pip_display_size(&self, cx: &App) -> Option<[u32; 2]> {
        let Playback::Active { status, .. } = &self.playback else {
            return None;
        };
        self.frame
            .read(cx)
            .current
            .is_some()
            .then(|| status.display_size.unwrap_or([16, 9]))
    }

    fn pip_content(&self, available: [f32; 2], window: &mut Window, cx: &App) -> PipContent {
        let Playback::Active {
            player,
            status,
            progress,
            ..
        } = &self.playback
        else {
            return PipContent {
                stage: div(),
                controls: PipControls::Video { paused: false },
            };
        };
        let (frame, picture) = render_frame(
            player.as_ref(),
            self.video_options().fit,
            status.display_size,
            &self.frame,
            available,
            self.player_window.pip_output(window),
        );
        PipContent {
            stage: div()
                .size_full()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .child(frame)
                .children(
                    self.danmaku_overlay(status, progress, false, picture, None, cx)
                        .map(|overlay| div().absolute().inset_0().child(overlay)),
                ),
            controls: PipControls::Video {
                paused: matches!(status.phase, Phase::Paused | Phase::Ended),
            },
        }
    }

    fn pip_action(&mut self, action: PipAction, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(action, PipAction::PlayPause) {
            self.toggle(window, cx);
        }
    }

    fn pip_fullscreen(&self, window: &Window) -> bool {
        self.is_player_fullscreen(window)
    }

    fn pip_key_down(
        &mut self,
        shortcut: Shortcut,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PipKeyResult {
        match shortcut {
            _ if !self.player_window.in_pip() && self.playback_key(shortcut, event, window, cx) => {
                PipKeyResult::Handled
            }
            Shortcut::ComposeDanmaku
                if !event.is_held && self.cached.is_none() && !self.media.audio_only =>
            {
                PipKeyResult::RestoreParent
            }
            Shortcut::PreviousEpisode | Shortcut::NextEpisode if !event.is_held => {
                let parent = window.window_handle();
                let entity = cx.weak_entity();
                let event = event.clone();
                cx.defer(move |cx| {
                    let _ = parent.update(cx, |_, window, cx| {
                        let _ = entity.update(cx, |view, cx| {
                            view.playback_key(shortcut, &event, window, cx)
                        });
                    });
                });
                PipKeyResult::Handled
            }
            Shortcut::Coin | Shortcut::Favorite if !event.is_held => PipKeyResult::RestoreParent,
            _ if self.playback_key(shortcut, event, window, cx) => PipKeyResult::Handled,
            _ => PipKeyResult::Ignored,
        }
    }

    fn pip_keys(&mut self) -> &mut PressedKeys {
        &mut self.pressed_keys
    }

    fn pip_key_up(
        &mut self,
        event: &KeyUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.on_key_up(event, window, cx)
    }

    fn pip_cancel_input(&mut self, cx: &mut Context<Self>) {
        self.cancel_player_input(cx);
    }

    fn pip_scroll(
        &mut self,
        event: &ScrollEvent,
        size: [f32; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.player_scroll(event, size, window, cx)
    }
}
