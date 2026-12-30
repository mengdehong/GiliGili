//! Shared sleep timer state. The host owns scheduling and the expiration
//! action. Dropping a countdown also drops its host task, if any.
use std::time::Duration;

use media_core::time::Instant;

pub const DEFAULT_MINUTES: u16 = 30;
pub const MINUTE_STOPS: &[u16] = &[5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60, 75, 90, 105, 120];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Pause,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Expired {
    pub action: Action,
    pub wait: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State<T = ()> {
    Idle,
    Counting { deadline: Instant, vod: bool, task: T },
    Waiting(Action),
}

impl<T> State<T> {
    pub fn expire(&mut self, action: Action, wait: bool) -> Option<Expired> {
        self.expire_at(Instant::now(), action, wait)
    }

    fn expire_at(&mut self, now: Instant, action: Action, wait: bool) -> Option<Expired> {
        let Self::Counting { deadline, vod, .. } = *self else {
            return None;
        };
        if now < deadline {
            return None;
        }
        *self = Self::Idle;
        Some(Expired { action, wait: vod && wait })
    }
}

pub fn remaining(deadline: Instant) -> String {
    remaining_at(deadline, Instant::now())
}

fn remaining_at(deadline: Instant, now: Instant) -> String {
    let left = deadline.saturating_duration_since(now).as_secs_f64().ceil() as u64;
    let hours = left / 3600;
    let minutes = left % 3600 / 60;
    let seconds = left % 60;
    if hours > 0 {
        return format!("{hours:02}:{minutes:02}:{seconds:02}");
    }
    format!("{minutes:02}:{seconds:02}")
}

pub fn custom_duration(value: &str) -> Option<Duration> {
    let mut parts = value.split([':', '：']).map(str::trim).map(str::parse::<u64>);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_box_uses_minutes_or_an_exact_time_up_to_a_day() {
        for (input, secs) in [
            ("5", 300),
            ("0:00:03", 3),
            ("0： 00: 03", 3),
            ("1:02:03", 3723),
            ("24:00:00", 86400),
        ] {
            assert_eq!(custom_duration(input), Some(Duration::from_secs(secs)));
        }
        for input in [
            "",
            "0",
            "25:00:00",
            "60:60",
            "1:00:60",
            "-5",
            "1441",
            "1:60:01",
            "18446744073709551615",
        ] {
            assert_eq!(custom_duration(input), None);
        }
    }

    #[test]
    fn expiration_cannot_repeat_or_wait_for_a_live_room_to_end() {
        let start = Instant::now();
        let deadline = start + Duration::from_secs(10);
        for vod in [false, true] {
            let mut state = State::Counting { deadline, vod, task: () };
            assert!(state.expire_at(start, Action::Pause, true).is_none());
            assert_eq!(
                state.expire_at(deadline, Action::Pause, true),
                Some(Expired { action: Action::Pause, wait: vod })
            );
            assert_eq!(state, State::Idle);
            assert!(state.expire_at(deadline, Action::Pause, true).is_none());
        }
    }

    #[test]
    fn remaining_uses_the_deadline_and_rounds_incomplete_seconds_up() {
        let now = Instant::now();
        assert_eq!(remaining_at(now + Duration::from_millis(1), now), "00:01");
        assert_eq!(remaining_at(now + Duration::from_secs(3601), now), "01:00:01");
        assert_eq!(remaining_at(now, now + Duration::from_secs(5)), "00:00");
    }
}
