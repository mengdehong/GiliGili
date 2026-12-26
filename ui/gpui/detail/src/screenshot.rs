use std::time::Duration;

use app_core::pgc::SeasonKind;
use gpui_kit::{
    Context, Window,
    component::{WindowExt, button::Button},
};
use ui_core::{export::ScreenshotKind, services::CurrentSettings};
use ui_kit::ui;
use ui_kit::ui::player::frame::{ScreenshotCapture, save_screenshot};

use super::{DetailView, Load, PlaybackKind};

impl DetailView {
    pub(super) fn screenshot_button(&self, cx: &Context<Self>) -> Button {
        ui::button("screenshot", "截取当前画面", false).on_click(cx.listener(|view, _, window, cx| {
            view.close_control_panel();
            view.save_screenshot(window, cx);
            view.show_controls(window, cx);
            cx.notify();
        }))
    }

    pub(super) fn take_screenshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_screenshot(window, cx);
    }

    pub(super) fn save_screenshot(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(frame) = self.frame.read(cx).current.clone() else {
            self.player_hint("截图失败，当前画面尚未就绪。", window, cx);
            return;
        };
        let (player, position) = match self.playback.active() {
            Some(active) => {
                let status = &active.status;
                let position = status.confirmed_position.or_else(|| {
                    (status.position.is_finite() && status.position >= 0.)
                        .then(|| Duration::from_secs_f64(status.position))
                });
                (Some(active.player.as_ref()), position)
            }
            None => (None, None),
        };
        let playback_kind = self.playback_kind();
        let online = playback_kind.is_online();
        let kind = match playback_kind {
            PlaybackKind::Season(SeasonKind::Anime | SeasonKind::Film) => ScreenshotKind::Bangumi,
            _ => ScreenshotKind::Video,
        };
        let (title, author, id) = match &self.detail {
            Load::Ready(video) => (
                Some(video.detail.title.clone()),
                (!video.detail.owner.trim().is_empty()).then(|| video.detail.owner.clone()),
                online.then(|| video.detail.bvid.as_str().to_owned()),
            ),
            _ => (None, None, None),
        };
        let prefs = cx.global::<CurrentSettings>().0.media.screenshot.clone();
        let capture = ScreenshotCapture { title, author, id, position, kind };
        let saving = save_screenshot(frame, player, prefs, capture, cx.background_executor());
        window
            .spawn(cx, async move |cx| {
                let result = saving.await;
                let _ = cx.update(|window, cx| match result {
                    Ok(path) => {
                        window.push_notification(format!("截图已保存到 {}", path.display()), cx);
                    }
                    Err(error) => {
                        window.push_notification(format!("保存截图失败。{error}"), cx);
                    }
                });
            })
            .detach();
    }
}
