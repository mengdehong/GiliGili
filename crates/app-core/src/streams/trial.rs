use std::{
    num::NonZeroU32,
    time::{Duration, Instant},
};

use super::VideoQuality;

pub const fn is_vip_trial_quality(quality: u32) -> bool {
    quality >= VideoQuality::P1080High.code() && quality != VideoQuality::DolbyVision.code()
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum QualityTrialKind {
    Count { remaining: NonZeroU32 },
    Window { strategy_id: Option<String> },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QualityTrial {
    pub kind: QualityTrialKind,
    pub duration: Duration,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QualityTrialAction {
    Start,
    Close,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct QualityTrialTick {
    pub expired: bool,
    pub display_changed: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum TrialStatus {
    #[default]
    Unused,
    Active,
    Ended,
    Closed,
}

const MAX_TICK_DELTA: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, Default)]
pub struct QualityTrialSession {
    trial: Option<QualityTrial>,
    status: TrialStatus,
    elapsed: Duration,
    last_tick: Option<Instant>,
    last_remaining_secs: Option<u64>,
    last_in_window: Option<bool>,
}

impl QualityTrialSession {
    pub fn new(trial: Option<QualityTrial>) -> Self {
        Self { trial, ..Self::default() }
    }

    pub fn trial(&self) -> Option<&QualityTrial> {
        self.trial.as_ref()
    }

    pub fn is_active(&self) -> bool {
        self.trial.is_some() && self.status == TrialStatus::Active
    }

    pub fn is_available(&self, position: f64) -> bool {
        let Some(trial) = &self.trial else {
            return false;
        };
        if matches!(self.status, TrialStatus::Ended | TrialStatus::Closed) {
            return false;
        }
        match trial.kind {
            QualityTrialKind::Count { .. } => true,
            QualityTrialKind::Window { .. } => Self::within_window(trial.duration, position),
        }
    }

    pub fn start(&mut self, position: f64, now: Instant) -> Option<QualityTrial> {
        if !self.is_available(position) {
            return None;
        }
        let trial = self.trial.clone()?;
        if self.status != TrialStatus::Unused {
            return None;
        }
        self.status = TrialStatus::Active;
        self.elapsed = Duration::ZERO;
        self.last_tick = Some(now);
        self.last_remaining_secs = self.remaining_secs(position);
        self.last_in_window = Some(true);
        Some(trial)
    }

    pub fn close(&mut self) -> Option<QualityTrial> {
        let trial = self.trial.clone()?;
        if matches!(self.status, TrialStatus::Ended | TrialStatus::Closed) {
            return None;
        }
        self.status = TrialStatus::Closed;
        self.last_tick = None;
        self.last_remaining_secs = None;
        Some(trial)
    }

    pub fn remaining(&self, position: f64) -> Option<Duration> {
        if !self.is_active() {
            return None;
        }
        let trial = self.trial.as_ref()?;
        Some(match trial.kind {
            QualityTrialKind::Count { .. } => trial.duration.saturating_sub(self.elapsed),
            QualityTrialKind::Window { .. } => {
                let left = (trial.duration.as_secs_f64() - position.max(0.0)).max(0.0);
                Duration::try_from_secs_f64(left).unwrap_or(Duration::ZERO)
            }
        })
    }

    pub fn observe(&mut self, position: f64, playing: bool, now: Instant) -> QualityTrialTick {
        let Some(trial) = &self.trial else {
            return QualityTrialTick::default();
        };
        match trial.kind {
            QualityTrialKind::Count { .. } => {
                if self.status != TrialStatus::Active {
                    self.last_tick = None;
                    return QualityTrialTick::default();
                }
                if playing {
                    if let Some(previous) = self.last_tick {
                        let delta = now.saturating_duration_since(previous).min(MAX_TICK_DELTA);
                        self.elapsed = self.elapsed.saturating_add(delta);
                    }
                    self.last_tick = Some(now);
                } else {
                    self.last_tick = None;
                }
                if self.elapsed >= trial.duration {
                    self.status = TrialStatus::Ended;
                    self.last_tick = None;
                    self.last_remaining_secs = None;
                    return QualityTrialTick { expired: true, display_changed: true };
                }
                let next_secs = self.remaining_secs(position);
                let display_changed = self.last_remaining_secs != next_secs;
                self.last_remaining_secs = next_secs;
                QualityTrialTick { expired: false, display_changed }
            }
            QualityTrialKind::Window { .. } => {
                let in_window = Self::within_window(trial.duration, position);
                let boundary_changed = self.last_in_window.is_some_and(|prev| prev != in_window);
                self.last_in_window = Some(in_window);
                if self.status == TrialStatus::Active {
                    if !in_window {
                        self.status = TrialStatus::Ended;
                        self.last_remaining_secs = None;
                        return QualityTrialTick { expired: true, display_changed: true };
                    }
                    let next_secs = self.remaining_secs(position);
                    let display_changed = boundary_changed || self.last_remaining_secs != next_secs;
                    self.last_remaining_secs = next_secs;
                    return QualityTrialTick { expired: false, display_changed };
                }
                QualityTrialTick { expired: false, display_changed: boundary_changed }
            }
        }
    }

    fn remaining_secs(&self, position: f64) -> Option<u64> {
        let left = self.remaining(position)?;
        let secs = left.as_secs();
        Some(if left.subsec_nanos() > 0 {
            secs.saturating_add(1)
        } else {
            secs
        })
    }

    fn within_window(duration: Duration, position: f64) -> bool {
        position.is_finite() && position >= 0.0 && position <= duration.as_secs_f64()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vip_trial_quality_covers_vip_tiers_except_dolby_vision_and_ai() {
        for quality in [112, 116, 120, 122, 125, 127, 129] {
            assert!(is_vip_trial_quality(quality), "{quality}");
        }
        for quality in [16, 32, 64, 74, 80, 100, 126] {
            assert!(!is_vip_trial_quality(quality), "{quality}");
        }
    }

    #[test]
    fn count_trial_starts_once_pauses_cleanly_and_expires_after_duration() {
        let trial = QualityTrial {
            kind: QualityTrialKind::Count { remaining: NonZeroU32::new(3).unwrap() },
            duration: Duration::from_secs(10),
        };
        let mut session = QualityTrialSession::new(Some(trial.clone()));
        let t0 = Instant::now();
        assert!(session.is_available(0.0));
        assert!(!session.is_active());

        assert_eq!(session.start(0.0, t0), Some(trial));
        assert!(session.is_active());
        assert_eq!(session.start(1.0, t0 + Duration::from_secs(1)), None);

        let tick = session.observe(4.0, true, t0 + Duration::from_secs(4));
        assert!(!tick.expired);
        assert!(tick.display_changed);
        assert_eq!(session.remaining(4.0), Some(Duration::from_secs(6)));

        let paused = session.observe(4.0, false, t0 + Duration::from_secs(20));
        assert!(!paused.expired);
        assert_eq!(session.remaining(4.0), Some(Duration::from_secs(6)));

        let resumed = session.observe(4.0, true, t0 + Duration::from_secs(25));
        assert!(!resumed.expired);
        assert_eq!(session.remaining(4.0), Some(Duration::from_secs(6)));

        let almost = session.observe(8.0, true, t0 + Duration::from_secs(29));
        assert!(!almost.expired);
        assert_eq!(session.remaining(8.0), Some(Duration::from_secs(2)));

        let ended = session.observe(10.0, true, t0 + Duration::from_secs(31));
        assert!(ended.expired);
        assert!(ended.display_changed);
        assert!(!session.is_active());
        assert!(!session.is_available(0.0));
        assert_eq!(session.close(), None);
    }

    #[test]
    fn window_trial_enforces_position_boundary_and_supports_closing() {
        let trial = QualityTrial {
            kind: QualityTrialKind::Window { strategy_id: Some("uuid-1".into()) },
            duration: Duration::from_secs(60),
        };
        let mut session = QualityTrialSession::new(Some(trial.clone()));
        let now = Instant::now();
        assert!(session.is_available(30.0));
        assert!(!session.is_available(61.0));
        assert_eq!(session.start(61.0, now), None);

        assert_eq!(session.start(10.0, now), Some(trial.clone()));
        assert!(session.is_active());
        assert!(!session.observe(59.0, true, now).expired);
        assert!(session.observe(60.5, true, now).expired);
        assert!(!session.is_active());
        assert!(!session.is_available(10.0));

        let mut closable = QualityTrialSession::new(Some(trial.clone()));
        assert_eq!(closable.start(5.0, now), Some(trial.clone()));
        assert_eq!(closable.close(), Some(trial));
        assert!(!closable.is_active());
        assert!(!closable.is_available(5.0));
        assert_eq!(closable.close(), None);
    }
}
