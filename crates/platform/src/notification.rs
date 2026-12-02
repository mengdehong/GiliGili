use std::time::Duration;

use notify_rust::{Notification, NotificationResponse};

use crate::APP_NAME;

pub enum LiveMediaAction {
    Refresh,
    Danmaku,
}

pub async fn show(summary: &str, body: &str) {
    let _ = Notification::new()
        .appname(APP_NAME)
        .summary(summary)
        .body(body)
        .show_async()
        .await;
}

pub async fn live_media_action(
    title: String,
    closed: async_channel::Receiver<()>,
) -> Result<Option<LiveMediaAction>, String> {
    let handle = Notification::new()
        .appname(APP_NAME)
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
                NotificationResponse::Action(id) if id == "refresh-live" => Some(LiveMediaAction::Refresh),
                NotificationResponse::Action(id) if id == "toggle-live-danmaku" => Some(LiveMediaAction::Danmaku),
                _ => None,
            };
        }) => {}
    }
    handle.close_async().await;
    Ok(selected)
}
