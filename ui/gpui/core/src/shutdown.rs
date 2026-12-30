use std::time::Duration;

use crate::time::Instant;

use gpui_kit::{Context, Task};

pub use ui_model::shutdown::{Action, DEFAULT_MINUTES, Expired, MINUTE_STOPS, custom_duration, remaining};

pub type State = ui_model::shutdown::State<Task<()>>;

pub fn countdown<T: 'static>(
    duration: Duration,
    vod: bool,
    cx: &mut Context<T>,
    tick: impl Fn(&mut T, &mut Context<T>) -> bool + 'static,
) -> State {
    let deadline = Instant::now() + duration;
    let task = cx.spawn(async move |entity, cx| {
        loop {
            let now = Instant::now();
            if now < deadline {
                cx.background_executor()
                    .timer((deadline - now).min(Duration::from_secs(1)))
                    .await;
            }
            if !entity.update(cx, |view, cx| tick(view, cx)).unwrap_or(false) {
                break;
            }
        }
    });
    State::Counting { deadline, vod, task }
}
