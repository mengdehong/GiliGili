use gpui_kit::{Context, Window, component::WindowExt};
use platform::notification::{LiveMediaAction, live_media_action};

use super::LiveView;

impl LiveView {
    pub(super) fn toggle_media_notification(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.media_notification.take().is_some() {
            cx.notify();
            return;
        }
        let (lifetime, closed) = async_channel::bounded::<()>(1);
        self.media_notification = Some(lifetime);
        let title = self.title();
        cx.spawn_in(window, async move |view, cx| {
            while !closed.is_closed() {
                let result = cx
                    .background_executor()
                    .spawn(live_media_action(title.clone(), closed.clone()))
                    .await;
                if closed.is_closed() {
                    break;
                }
                let updated = view.update_in(cx, |view, window, cx| {
                    match result {
                        Ok(Some(LiveMediaAction::Refresh)) => view.load(window, cx),
                        Ok(Some(LiveMediaAction::Danmaku)) => view.toggle_danmaku(cx),
                        Ok(None) => {
                            view.media_notification.take();
                            cx.notify();
                            return false;
                        }
                        Err(error) => {
                            view.media_notification.take();
                            window.push_notification(format!("无法显示媒体通知。{error}"), cx);
                            cx.notify();
                            return false;
                        }
                    }
                    true
                });
                if !matches!(updated, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
}
