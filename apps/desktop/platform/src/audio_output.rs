use gpui_kit::{App, Task};

#[cfg(target_os = "linux")]
#[path = "audio_output/linux.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "audio_output/macos.rs"]
mod platform;
#[cfg(target_os = "windows")]
#[path = "audio_output/windows.rs"]
mod platform;

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn watch(cx: &App, disconnected: impl Fn() + 'static) -> Task<()> {
    platform::watch(cx, disconnected)
}

#[cfg(target_arch = "wasm32")]
pub fn watch(_cx: &App, _disconnected: impl Fn() + 'static) -> Task<()> {
    Task::ready(())
}

#[cfg(target_os = "windows")]
pub fn watch(cx: &App, disconnected: impl Fn() + 'static) -> Task<()> {
    use std::time::Duration;

    const SAMPLE_INTERVAL: Duration = Duration::from_millis(250);
    cx.spawn(async move |cx| {
        let executor = cx.background_executor();
        let Some(mut output) = executor.spawn(async { platform::Output::new() }).await else {
            return;
        };
        loop {
            executor.timer(SAMPLE_INTERVAL).await;
            let (updated, lost) = executor
                .spawn(async move {
                    let lost = output.disconnected();
                    (output, lost)
                })
                .await;
            output = updated;
            if lost {
                disconnected();
            }
        }
    })
}
