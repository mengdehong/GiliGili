use std::{
    fmt,
    time::{Duration, Instant},
};

use crate::danmaku::Clock;

use super::{Phase, Status};

pub const START_TIMEOUT: Duration = Duration::from_secs(12);
pub const VOD_TIMEOUT: Duration = Duration::from_secs(4);
pub const CONNECTION_TIMEOUT_MESSAGE: &str = "连接超时，请稍后刷新。";
const SEEK_TOLERANCE: f64 = 0.15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteTrack {
    Video,
    Audio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExhaustedRoutes {
    pub track: RouteTrack,
    pub paused: bool,
}

impl RouteTrack {
    pub fn failure(self, paused: bool) -> Status {
        let message = match self {
            Self::Video => "无法加载视频，请检查网络后刷新。",
            Self::Audio => "无法加载音频，请检查网络后刷新。",
        };
        Status {
            phase: Phase::Failed(message.into()),
            exhausted_routes: Some(ExhaustedRoutes { track: self, paused }),
            ..Status::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryStep {
    Refresh,
    LowerQuality,
}

#[derive(Default)]
pub struct RouteRecovery {
    attempt: Option<(RecoveryStep, Instant)>,
    playing: Option<(Instant, Duration)>,
}

impl RouteRecovery {
    pub fn advance(&mut self, now: Instant) -> Option<RecoveryStep> {
        let attempt = match self.attempt {
            None => (RecoveryStep::Refresh, now + VOD_TIMEOUT * 2),
            Some((RecoveryStep::Refresh, deadline)) if now < deadline => {
                (RecoveryStep::LowerQuality, deadline)
            }
            _ => return None,
        };
        self.attempt = Some(attempt);
        self.playing = None;
        Some(attempt.0)
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.attempt.map(|(_, deadline)| deadline)
    }

    pub fn observe(&mut self, status: &Status, now: Instant) {
        if self.attempt.is_none() {
            return;
        }
        let Some(position) = status.confirmed_position.filter(|_| status.phase == Phase::Playing) else {
            self.playing = None;
            return;
        };
        let (since, start) = *self.playing.get_or_insert((now, position));
        if now.saturating_duration_since(since) >= Duration::from_secs(15) && position > start {
            *self = Self::default();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lifecycle {
    Opening,
    Loaded { playback_ready: bool },
    Ready { playback_ready: bool, awaiting_initial_progress: bool },
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retry {
    NextCandidate,
    NextUrl,
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamError {
    MissingAudio,
    Timeout,
    Interrupted,
}

impl fmt::Display for StreamError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::MissingAudio => "无法加载音频轨道。",
            Self::Timeout => "等待媒体加载超时，请重试。",
            Self::Interrupted => "视频流已中断，请重试。",
        })
    }
}

pub enum StreamEvent {
    Loaded,
    Seeking,
    Restarted,
    OpenFailed,
}

#[derive(Default)]
pub struct PositionSample {
    pub ended: bool,
    pub paused: bool,
    pub buffering: bool,
    pub seeking: Option<bool>,
    pub position: Option<f64>,
    pub duration: f64,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum SeekState {
    #[default]
    Idle,
    Queued { position: f64, revision: u64 },
    Seeking { position: f64, revision: u64 },
    Restarted { position: f64, revision: u64 },
}

#[derive(Clone, Copy, Default)]
enum StallWatch {
    #[default]
    Idle,
    Watching { position: Option<Duration>, since: Option<Instant> },
    Retried { position: Duration, at: Duration, since: Option<Instant> },
}

impl StallWatch {
    fn pause_timer(&mut self) {
        match self {
            Self::Idle => {}
            Self::Watching { position: None, .. } => *self = Self::Idle,
            Self::Watching { position: Some(_), since } => *since = None,
            Self::Retried { since, .. } => *since = None,
        }
    }

    fn observe_position(&mut self, position: Duration) {
        match *self {
            Self::Idle => {
                *self = Self::Watching { position: Some(position), since: None };
            }
            Self::Watching { position: previous, .. } => {
                if previous.is_none_or(|previous| position > previous) {
                    *self = Self::Watching { position: Some(position), since: None };
                }
            }
            Self::Retried { position: previous, at, since } => {
                let advanced = position > previous;
                let next_position = if advanced { position } else { previous };
                let next_since = if advanced { None } else { since };
                if position >= at.saturating_add(Duration::from_secs(1)) {
                    *self = Self::Watching { position: Some(next_position), since: next_since };
                } else {
                    *self = Self::Retried { position: next_position, at, since: next_since };
                }
            }
        }
    }

    fn poll(
        &mut self,
        now: Instant,
        start: Option<Duration>,
    ) -> Result<Option<Duration>, StreamError> {
        match *self {
            Self::Idle => {
                *self = Self::Watching { position: None, since: Some(now) };
                Ok(None)
            }
            Self::Watching { position, since } => {
                let since = since.unwrap_or(now);
                let elapsed = now.saturating_duration_since(since);
                if elapsed < VOD_TIMEOUT {
                    *self = Self::Watching { position, since: Some(since) };
                    return Ok(None);
                }
                let resume = position.or(start).unwrap_or_default();
                *self = Self::Retried { position: resume, at: resume, since: Some(now) };
                Ok(Some(resume))
            }
            Self::Retried { position, at, since } => {
                let since = since.unwrap_or(now);
                let elapsed = now.saturating_duration_since(since);
                *self = Self::Retried { position, at, since: Some(since) };
                if elapsed >= START_TIMEOUT {
                    Err(StreamError::Timeout)
                } else {
                    Ok(None)
                }
            }
        }
    }

    fn deadline(&self) -> Option<Instant> {
        match *self {
            Self::Idle => None,
            Self::Watching { since, .. } => since.map(|since| since + VOD_TIMEOUT),
            Self::Retried { since, .. } => since.map(|since| since + START_TIMEOUT),
        }
    }
}

pub struct StreamState {
    stall: StallWatch,
    lifecycle: Lifecycle,
    frame_required: bool,
    audio_required: bool,
    seek: SeekState,
    seek_revision: u64,
    clock: Clock,
}

impl StreamState {
    pub fn new(frame_required: bool, audio_required: bool) -> Self {
        Self {
            stall: StallWatch::Idle,
            lifecycle: Lifecycle::Opening,
            frame_required,
            audio_required,
            seek: SeekState::Idle,
            seek_revision: 0,
            clock: Clock::default(),
        }
    }

    pub fn loaded(&self) -> bool {
        match self.lifecycle {
            Lifecycle::Loaded { .. } | Lifecycle::Ready { .. } => true,
            Lifecycle::Opening | Lifecycle::Unavailable => false,
        }
    }

    pub fn waiting_for_restart(&self) -> bool {
        match self.lifecycle {
            Lifecycle::Opening | Lifecycle::Unavailable => true,
            Lifecycle::Loaded { playback_ready } => !playback_ready,
            Lifecycle::Ready { .. } => false,
        }
    }

    pub fn waiting_for_playback(&self) -> bool {
        match self.lifecycle {
            Lifecycle::Loaded { .. } => true,
            Lifecycle::Opening | Lifecycle::Ready { .. } | Lifecycle::Unavailable => false,
        }
    }

    pub fn ready(&self) -> bool {
        match self.lifecycle {
            Lifecycle::Ready { .. } => true,
            Lifecycle::Opening | Lifecycle::Loaded { .. } | Lifecycle::Unavailable => false,
        }
    }

    fn playback_ready(&self) -> bool {
        match self.lifecycle {
            Lifecycle::Opening | Lifecycle::Unavailable => false,
            Lifecycle::Loaded { playback_ready } | Lifecycle::Ready { playback_ready, .. } => {
                playback_ready
            }
        }
    }

    pub fn set_frame_required(&mut self, required: bool) {
        self.frame_required = required;
    }

    pub fn reopen(&mut self, audio_required: bool) -> Option<Duration> {
        self.audio_required = audio_required;
        if !self.awaiting_seek() {
            self.stall.pause_timer();
        }
        self.lifecycle = Lifecycle::Opening;
        self.clock.reset();
        match self.seek {
            SeekState::Idle => None,
            SeekState::Queued { position, revision }
            | SeekState::Seeking { position, revision }
            | SeekState::Restarted { position, revision } => {
                self.seek = SeekState::Seeking { position, revision };
                Duration::try_from_secs_f64(position).ok()
            }
        }
    }

    pub fn retry(&self) -> Retry {
        match self.lifecycle {
            Lifecycle::Opening | Lifecycle::Loaded { .. } => Retry::NextCandidate,
            Lifecycle::Unavailable => Retry::NextUrl,
            Lifecycle::Ready { .. } => Retry::Stop,
        }
    }

    pub fn begin_poll(&mut self) {
        match self.seek {
            SeekState::Restarted { position, revision } => {
                self.seek = SeekState::Seeking { position, revision };
            }
            SeekState::Idle | SeekState::Queued { .. } | SeekState::Seeking { .. } => {}
        }
    }

    pub fn observe(&mut self, event: StreamEvent) {
        match event {
            StreamEvent::Loaded => {
                self.lifecycle = match self.lifecycle {
                    Lifecycle::Opening | Lifecycle::Unavailable => {
                        Lifecycle::Loaded { playback_ready: false }
                    }
                    Lifecycle::Loaded { playback_ready }
                    | Lifecycle::Ready { playback_ready, .. } => {
                        Lifecycle::Loaded { playback_ready }
                    }
                };
            }
            StreamEvent::Seeking => {
                match &mut self.lifecycle {
                    Lifecycle::Opening | Lifecycle::Unavailable => {}
                    Lifecycle::Loaded { playback_ready }
                    | Lifecycle::Ready { playback_ready, .. } => *playback_ready = false,
                }
                self.clock.reset();
                match self.seek {
                    SeekState::Idle => {}
                    SeekState::Queued { position, revision }
                    | SeekState::Seeking { position, revision }
                    | SeekState::Restarted { position, revision } => {
                        self.seek = SeekState::Seeking { position, revision };
                    }
                }
            }
            StreamEvent::Restarted => {
                match &mut self.lifecycle {
                    Lifecycle::Opening | Lifecycle::Unavailable => {}
                    Lifecycle::Loaded { playback_ready }
                    | Lifecycle::Ready { playback_ready, .. } => *playback_ready = true,
                }
                match self.seek {
                    SeekState::Idle | SeekState::Queued { .. } => {}
                    SeekState::Seeking { position, revision }
                    | SeekState::Restarted { position, revision } => {
                        self.seek = SeekState::Restarted { position, revision };
                    }
                }
            }
            StreamEvent::OpenFailed => match self.lifecycle {
                Lifecycle::Opening => self.lifecycle = Lifecycle::Unavailable,
                Lifecycle::Loaded { .. } | Lifecycle::Ready { .. } | Lifecycle::Unavailable => {}
            },
        }
    }

    pub fn end(&self, stopped: bool) -> Result<(), StreamError> {
        if stopped && !self.loaded() {
            Ok(())
        } else {
            Err(StreamError::Interrupted)
        }
    }

    pub fn prepare(
        &mut self,
        elapsed: Duration,
        frame_available: bool,
        audio_available: impl FnOnce() -> bool,
    ) -> Result<bool, StreamError> {
        match self.lifecycle {
            Lifecycle::Loaded { playback_ready: true }
                if !self.frame_required || frame_available =>
            {
                if self.audio_required && !audio_available() {
                    return Err(StreamError::MissingAudio);
                }
                self.lifecycle = Lifecycle::Ready {
                    playback_ready: true,
                    awaiting_initial_progress: self.frame_required && self.audio_required,
                };
                Ok(true)
            }
            Lifecycle::Ready { .. } => Ok(false),
            Lifecycle::Opening | Lifecycle::Loaded { .. } | Lifecycle::Unavailable => {
                if elapsed >= START_TIMEOUT {
                    Err(StreamError::Timeout)
                } else {
                    Ok(false)
                }
            }
        }
    }

    pub fn suspend(&mut self) {
        self.stall.pause_timer();
    }

    pub fn begin_seek(&mut self, position: f64, revision: u64, now: Instant) {
        self.clock.reset();
        match &mut self.lifecycle {
            Lifecycle::Ready { awaiting_initial_progress, .. } => {
                *awaiting_initial_progress = false;
            }
            Lifecycle::Opening | Lifecycle::Loaded { .. } | Lifecycle::Unavailable => {}
        }
        self.stall = StallWatch::Watching {
            position: Duration::try_from_secs_f64(position).ok(),
            since: Some(now),
        };
        self.seek = SeekState::Queued { position, revision };
    }

    pub fn awaiting_seek(&self) -> bool {
        match self.seek {
            SeekState::Idle => false,
            SeekState::Queued { .. } | SeekState::Seeking { .. } | SeekState::Restarted { .. } => {
                true
            }
        }
    }

    pub fn seek_deadline(&self) -> Option<Instant> {
        if !self.awaiting_seek() {
            return None;
        }
        self.stall.deadline()
    }

    pub fn stalled_position(
        &mut self,
        status: &Status,
        now: Instant,
        start: Option<Duration>,
    ) -> Result<Option<Duration>, StreamError> {
        let seeking = self.awaiting_seek();
        if let Some(position) = status.confirmed_position {
            self.stall.observe_position(position);
        }
        if !seeking && !matches!(status.phase, Phase::Playing | Phase::Buffering) {
            self.stall.pause_timer();
            return Ok(None);
        }
        self.stall.poll(now, start)
    }

    pub fn waiting_for_progress(&self) -> bool {
        match self.lifecycle {
            Lifecycle::Ready { awaiting_initial_progress, .. } => awaiting_initial_progress,
            Lifecycle::Opening | Lifecycle::Loaded { .. } | Lifecycle::Unavailable => false,
        }
    }

    pub fn should_report(&self, periodic: bool) -> bool {
        self.ready()
            && (periodic
                || match self.seek {
                    SeekState::Restarted { .. } => true,
                    SeekState::Idle | SeekState::Queued { .. } | SeekState::Seeking { .. } => false,
                })
    }

    pub fn update_status(&mut self, status: &mut Status, sample: PositionSample, observed_at: Instant) {
        status.phase = if sample.ended {
            Phase::Ended
        } else if sample.paused {
            Phase::Paused
        } else if sample.buffering {
            Phase::Buffering
        } else {
            Phase::Playing
        };
        status.duration = sample.duration;
        let position = if sample.ended && sample.duration > 0. {
            Some(sample.duration)
        } else {
            sample.position
        };
        status.position = position.unwrap_or_default();

        let ready = self.playback_ready() && sample.seeking == Some(false);
        if ready && position.is_some() {
            match self.seek {
                SeekState::Restarted { revision, .. } => {
                    self.seek_revision = revision;
                    self.seek = SeekState::Idle;
                }
                SeekState::Seeking { position: target, revision }
                    if (status.position - target).abs() < SEEK_TOLERANCE =>
                {
                    self.seek_revision = revision;
                    self.seek = SeekState::Idle;
                }
                SeekState::Idle | SeekState::Queued { .. } | SeekState::Seeking { .. } => {}
            }
        }
        status.seek_revision = self.seek_revision;
        let confirmed = position.filter(|_| ready && !self.awaiting_seek());
        status.confirmed_position =
            confirmed.map(|position| Duration::from_millis((position * 1000.) as u64));
        if let Some(position) = confirmed {
            let mut waiting = self.waiting_for_progress();
            if waiting
                && let Some((initial, _)) = self.clock.position(observed_at)
                && position > initial
            {
                waiting = false;
                if let Lifecycle::Ready { awaiting_initial_progress, .. } = &mut self.lifecycle {
                    *awaiting_initial_progress = false;
                }
                self.clock.reset();
            }
            if sample.ended {
                self.clock.reset();
            }
            let moving = status.phase == Phase::Playing && !waiting;
            self.clock.observe(position, moving, status.speed, observed_at);
        } else {
            self.clock.reset();
        }
        status.danmaku_clock = self.clock;
    }
}
