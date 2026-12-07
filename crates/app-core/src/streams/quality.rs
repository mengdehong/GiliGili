use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::{LiveQuality, VideoQuality};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoQualityPreference {
    #[default]
    Automatic,
    Fixed(VideoQuality),
}

impl VideoQualityPreference {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Automatic => "自动",
            Self::Fixed(quality) => quality.label(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveQualityPreference {
    #[default]
    Automatic,
    Fixed(LiveQuality),
}

impl LiveQualityPreference {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Automatic => "自动",
            Self::Fixed(quality) => quality.label(),
        }
    }

    pub const fn code(self) -> Option<u32> {
        match self {
            Self::Automatic => None,
            Self::Fixed(quality) => Some(quality.code()),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioQualityPreference {
    #[default]
    Automatic,
    Fixed(u32),
}

const SUSTAINED_STALL: Duration = Duration::from_secs(3);
const REPEATED_STALL_WINDOW: Duration = Duration::from_secs(30);
const REPEATED_STALL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RebufferingPhase {
    Playing,
    Buffering,
    Inactive,
}

#[derive(Default)]
pub struct Rebuffering {
    state: RebufferingState,
    recent_starts: [Option<Instant>; 2],
}

#[derive(Default)]
enum RebufferingState {
    #[default]
    Inactive,
    Playing,
    StalledUntil(Instant),
}

impl Rebuffering {
    pub fn observe(&mut self, phase: RebufferingPhase, now: Instant) -> Option<Instant> {
        match phase {
            RebufferingPhase::Inactive => {
                *self = Self::default();
                None
            }
            RebufferingPhase::Playing => {
                self.state = RebufferingState::Playing;
                None
            }
            RebufferingPhase::Buffering => match self.state {
                RebufferingState::Inactive => None,
                RebufferingState::StalledUntil(deadline) => Some(deadline),
                RebufferingState::Playing => {
                    let repeated = self.recent_starts[0]
                        .is_some_and(|start| now.duration_since(start) <= REPEATED_STALL_WINDOW);
                    self.recent_starts = [self.recent_starts[1], Some(now)];
                    let deadline = now
                        + if repeated {
                            REPEATED_STALL
                        } else {
                            SUSTAINED_STALL
                        };
                    self.state = RebufferingState::StalledUntil(deadline);
                    Some(deadline)
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use RebufferingPhase::{Buffering, Inactive, Playing};

    #[test]
    fn buffering_requires_confirmed_playing_and_keeps_its_deadline() {
        let start = Instant::now();
        let mut rebuffering = Rebuffering::default();

        assert_eq!(rebuffering.observe(Buffering, start), None);
        assert_eq!(rebuffering.observe(Playing, start), None);
        let deadline = Some(start + Duration::from_secs(3));
        assert_eq!(rebuffering.observe(Buffering, start), deadline);
        assert_eq!(
            rebuffering.observe(Buffering, start + Duration::from_secs(4)),
            deadline
        );

        assert_eq!(rebuffering.observe(Inactive, start), None);
        assert_eq!(rebuffering.observe(Buffering, start), None);
    }

    #[test]
    fn third_distinct_stall_within_window_uses_shorter_deadline() {
        let start = Instant::now();
        let mut rebuffering = Rebuffering::default();

        for (elapsed, delay) in [(0, 3), (15, 3), (30, 1), (46, 3)] {
            let now = start + Duration::from_secs(elapsed);
            assert_eq!(rebuffering.observe(Playing, now), None);
            assert_eq!(
                rebuffering.observe(Buffering, now),
                Some(now + Duration::from_secs(delay)),
            );
        }
        let now = start + Duration::from_secs(47);
        rebuffering.observe(Inactive, now);
        rebuffering.observe(Playing, now);
        assert_eq!(
            rebuffering.observe(Buffering, now),
            Some(now + Duration::from_secs(3)),
        );
    }
}
