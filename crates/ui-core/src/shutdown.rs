use std::time::{Duration, Instant};

use gpui_kit::{Context, Task};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Pause,
    Quit,
}

pub struct Expired {
    pub action: Action,
    pub wait: bool,
}

pub enum State {
    Idle,
    Counting { deadline: Instant, vod: bool, _task: Task<()> },
    Waiting(Action),
}

impl State {
    pub fn countdown<T: 'static>(
        duration: Duration,
        vod: bool,
        cx: &mut Context<T>,
        tick: impl Fn(&mut T, &mut Context<T>) -> bool + 'static,
    ) -> Self {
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
        Self::Counting { deadline, vod, _task: task }
    }

    pub fn expire(&mut self, action: Action, wait: bool) -> Option<Expired> {
        let Self::Counting { deadline, vod, .. } = *self else {
            return None;
        };
        if Instant::now() < deadline {
            return None;
        }
        *self = Self::Idle;
        Some(Expired { action, wait: vod && wait })
    }
}

pub fn remaining(deadline: Instant) -> String {
    let left = deadline.saturating_duration_since(Instant::now()).as_secs_f64().ceil() as u64;
    let hours = left / 3600;
    let minutes = left % 3600 / 60;
    let seconds = left % 60;
    if hours > 0 {
        return format!("{hours:02}:{minutes:02}:{seconds:02}");
    }
    format!("{minutes:02}:{seconds:02}")
}

pub fn custom_duration(value: &str) -> Option<Duration> {
    let mut parts = value.split(':').map(str::parse::<u64>);
    let first = parts.next()?.ok()?;
    let seconds = match (parts.next(), parts.next(), parts.next()) {
        (None, None, None) => first.checked_mul(60)?,
        (Some(Ok(minutes)), Some(Ok(seconds)), None) if minutes < 60 && seconds < 60 => {
            first.checked_mul(3600)?.checked_add(minutes * 60 + seconds)?
        }
        _ => return None,
    };
    (1..=24 * 3600)
        .contains(&seconds)
        .then_some(Duration::from_secs(seconds))
}
