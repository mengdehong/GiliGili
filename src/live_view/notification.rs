use std::time::Duration;

use gpui_kit::{Context, Window};
use notify_rust::{Notification, NotificationResponse};

use super::LiveView;

#[derive(Clone, Copy)]
enum Action {
    Refresh,
    Danmaku,
}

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
                    .spawn(media_action(title.clone(), closed.clone()))
                    .await;
                if closed.is_closed() {
                    break;
                }
                let updated = view.update_in(cx, |view, window, cx| {
                    match result {
                        Ok(Some(Action::Refresh)) => view.load(window, cx),
                        Ok(Some(Action::Danmaku)) => view.toggle_danmaku(cx),
                        Ok(None) => {
                            view.media_notification.take();
                            cx.notify();
                            return false;
                        }
                        Err(error) => {
                            view.media_notification.take();
                            view.feedback = Some(format!("无法显示媒体通知。{error}"));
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

async fn media_action(
    title: String,
    closed: async_channel::Receiver<()>,
) -> Result<Option<Action>, String> {
    let handle = Notification::new()
        .appname("GiliGili")
        .summary(&title)
        .body("直播播放")
        .action("refresh-live", "刷新直播")
        .action("toggle-live-danmaku", "切换弹幕")
        .timeout(Duration::from_secs(30))
        .show_async()
        .await
        .map_err(|error| error.to_string())?;
    let mut selected = None;
    tokio::select! {
        _ = closed.recv() => {}
        _ = handle.wait_for_action_async(|response: &NotificationResponse| {
            selected = match response {
                NotificationResponse::Action(id) if id == "refresh-live" => Some(Action::Refresh),
                NotificationResponse::Action(id) if id == "toggle-live-danmaku" => Some(Action::Danmaku),
                _ => None,
            };
        }) => {}
    }
    handle.close_async().await;
    Ok(selected)
}
