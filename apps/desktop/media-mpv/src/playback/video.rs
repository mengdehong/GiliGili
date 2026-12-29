use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use libmpv2::Mpv;
use media_core::playback::{FramePacer, OutputOptions, Phase, Status, VideoCommand};
use media_mpv::{Changes, Render, VideoOutput, diagnostics::Measurements, wake::Wake};
use media_output::{Capture, Frame, Options};

use super::{interpolation, renderer::Renderer};

const RENDER_RETRY_MIN: Duration = Duration::from_millis(16);
const RENDER_RETRY_MAX: Duration = Duration::from_millis(500);

struct Geometry {
    viewport: [u32; 2],
    mirrored: bool,
    pacer: FramePacer,
}

struct ScheduledFrame {
    frame: Frame,
    target: Instant,
    deadline: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputMode {
    Video,
    AudioOnly,
}

#[derive(Default)]
enum FrameSchedule {
    #[default]
    Idle,
    Scheduled(ScheduledFrame),
    RetryAt(Instant),
    ScheduledWithRetry {
        frame: ScheduledFrame,
        retry: Instant,
    },
}

impl FrameSchedule {
    fn deadline(&self) -> Option<Instant> {
        match self {
            Self::Idle => None,
            Self::Scheduled(frame) => Some(frame.deadline),
            Self::RetryAt(retry) => Some(*retry),
            Self::ScheduledWithRetry { frame, retry } => Some(frame.deadline.min(*retry)),
        }
    }

    fn scheduled_mut(&mut self) -> Option<&mut ScheduledFrame> {
        match self {
            Self::Scheduled(frame) | Self::ScheduledWithRetry { frame, .. } => Some(frame),
            Self::Idle | Self::RetryAt(_) => None,
        }
    }

    fn take_due(&mut self, now: Instant, paused: bool) -> Option<ScheduledFrame> {
        let is_due = match self {
            Self::Scheduled(frame) | Self::ScheduledWithRetry { frame, .. } => {
                now >= frame.deadline || paused
            }
            Self::Idle | Self::RetryAt(_) => return None,
        };
        if !is_due {
            return None;
        }
        match std::mem::take(self) {
            Self::Scheduled(frame) => Some(frame),
            Self::ScheduledWithRetry { frame, retry } => {
                *self = Self::RetryAt(retry);
                Some(frame)
            }
            Self::Idle | Self::RetryAt(_) => None,
        }
    }

    fn has_retry(&self) -> bool {
        match self {
            Self::RetryAt(_) | Self::ScheduledWithRetry { .. } => true,
            Self::Idle | Self::Scheduled(_) => false,
        }
    }

    fn has_pending_retry(&self, now: Instant) -> bool {
        match self {
            Self::RetryAt(retry) | Self::ScheduledWithRetry { retry, .. } => *retry > now,
            Self::Idle | Self::Scheduled(_) => false,
        }
    }

    fn retry_due(&self, now: Instant, changed: bool) -> bool {
        match self {
            Self::RetryAt(retry) | Self::ScheduledWithRetry { retry, .. } => now >= *retry || changed,
            Self::Idle | Self::Scheduled(_) => false,
        }
    }

    fn set_retry(&mut self, next: Option<Instant>) {
        *self = match (std::mem::take(self), next) {
            (Self::Scheduled(frame) | Self::ScheduledWithRetry { frame, .. }, Some(retry)) => {
                Self::ScheduledWithRetry { frame, retry }
            }
            (Self::Scheduled(frame) | Self::ScheduledWithRetry { frame, .. }, None) => {
                Self::Scheduled(frame)
            }
            (Self::Idle | Self::RetryAt(_), Some(retry)) => Self::RetryAt(retry),
            (Self::Idle | Self::RetryAt(_), None) => Self::Idle,
        };
    }

    fn ensure_retry(&mut self, deadline: Instant) {
        if !self.has_retry() {
            self.set_retry(Some(deadline));
        }
    }

    fn clear_scheduled(&mut self) {
        *self = match std::mem::take(self) {
            Self::Idle | Self::Scheduled(_) => Self::Idle,
            Self::RetryAt(retry) | Self::ScheduledWithRetry { retry, .. } => Self::RetryAt(retry),
        };
    }

    fn schedule(&mut self, frame: ScheduledFrame) {
        *self = match std::mem::take(self) {
            Self::Idle | Self::Scheduled(_) => Self::Scheduled(frame),
            Self::RetryAt(retry) | Self::ScheduledWithRetry { retry, .. } => {
                Self::ScheduledWithRetry { frame, retry }
            }
        };
    }
}

fn target_fps(status: &Status, pacer: &FramePacer) -> Option<f64> {
    let fps = status.info.as_ref()?.video.as_ref()?.source_fps? * status.speed;
    Some(pacer.refresh_rate().map_or(fps, |hz| fps.min(hz)))
}

pub(super) struct DesktopVideo<'r, 'm> {
    mpv: &'m Mpv,
    renderer: &'r mut Option<Renderer<'m>>,
    wake: Arc<Wake>,
    output: OutputOptions,
    mode: OutputMode,
    interpolation: interpolation::Session<'m>,
    geometry: Geometry,
    frames: FrameSchedule,
    retry_delay: Duration,
}

impl<'r, 'm> DesktopVideo<'r, 'm> {
    pub(super) fn new(
        mpv: &'m Mpv,
        renderer: &'r mut Option<Renderer<'m>>,
        wake: Arc<Wake>,
        options: &Options,
    ) -> Self {
        let output = options.output;
        let mode = if options.mode.audio_only() {
            OutputMode::AudioOnly
        } else {
            OutputMode::Video
        };
        if let Some(render) = renderer.as_mut() {
            render.set_wake(match mode {
                OutputMode::Video => Some(wake.clone()),
                OutputMode::AudioOnly => None,
            });
            render.super_resolution.hdr = output.hdr;
            render.set_super_resolution(output.super_resolution);
        }
        Self {
            mpv,
            renderer,
            wake,
            output,
            mode,
            interpolation: interpolation::Session::new(mpv, output.interpolation),
            geometry: Geometry {
                viewport: [0, 0],
                mirrored: options.video.mirrored,
                pacer: FramePacer::default(),
            },
            frames: FrameSchedule::Idle,
            retry_delay: RENDER_RETRY_MIN,
        }
    }

    fn video_renderer(&self) -> Option<&Renderer<'m>> {
        match self.mode {
            OutputMode::Video => self.renderer.as_ref(),
            OutputMode::AudioOnly => None,
        }
    }

    fn video_renderer_mut(&mut self) -> Option<&mut Renderer<'m>> {
        match self.mode {
            OutputMode::Video => self.renderer.as_mut(),
            OutputMode::AudioOnly => None,
        }
    }
}

impl VideoOutput for DesktopVideo<'_, '_> {
    type Frame = Frame;
    type Capture = Capture;

    fn command(
        &mut self,
        command: VideoCommand,
        phase: &Phase,
        measurements: &mut Measurements,
    ) -> Changes {
        let mut changes = Changes::default();
        match command {
            VideoCommand::SetDisplay(display) => {
                self.geometry.pacer.set_display(display);
                if let Some(output) = self.frames.scheduled_mut() {
                    output.deadline = self.geometry.pacer.deadline(output.target).min(output.target);
                }
                measurements.reset_timings();
            }
            VideoCommand::Resize(size) => {
                self.geometry.viewport = size;
                #[cfg(not(target_os = "macos"))]
                self.interpolation.discard();
                measurements.reset_timings();
                changes.redraw = *phase != Phase::Playing;
            }
            VideoCommand::SetMirror(mirrored) => {
                self.geometry.mirrored = mirrored;
                #[cfg(not(target_os = "macos"))]
                self.interpolation.discard();
                measurements.reset_timings();
                changes.redraw = true;
            }
            VideoCommand::SetInterpolation(settings) => {
                if let Some(renderer) = self.video_renderer_mut() {
                    renderer.redraw();
                    changes.redraw = true;
                }
                self.interpolation.prefs = settings;
                self.interpolation.reset();
                measurements.reset_render();
                changes.status = true;
            }
            VideoCommand::SetHdrOutput(hdr) => {
                if let Some(renderer) = self.video_renderer_mut() {
                    renderer.super_resolution.hdr = hdr;
                    renderer.redraw();
                }
                changes.redraw = true;
                changes.status = true;
            }
            VideoCommand::SetSuperResolution(mode) => {
                if let Some(renderer) = self.video_renderer_mut() {
                    renderer.set_super_resolution(mode);
                }
                changes.redraw = true;
                changes.status = true;
            }
        }
        changes
    }

    fn capture(&self, Capture { frame, reply }: Capture) {
        if !reply.is_closed() {
            let result = self
                .video_renderer()
                .ok_or_else(|| "视频画面不可用".to_owned())
                .and_then(|renderer| renderer.capture(&frame));
            let _ = reply.try_send(result);
        }
    }

    fn reset(&mut self) {
        self.interpolation.reset();
        self.geometry.pacer.reset();
        self.retry_delay = RENDER_RETRY_MIN;
    }

    fn discard(&mut self) {
        self.frames = FrameSchedule::Idle;
        self.retry_delay = RENDER_RETRY_MIN;
    }

    fn loaded(&mut self) {
        if let Some(renderer) = self.renderer.as_mut() {
            #[cfg(target_os = "macos")]
            renderer.discard_pending_frame();
            renderer.super_resolution.invalidate();
        }
    }

    fn reconfigure(&mut self) {
        self.interpolation.reset();
        if let Some(renderer) = self.video_renderer_mut() {
            renderer.super_resolution.invalidate();
        }
    }

    fn seek(&mut self) {
        if let Some(renderer) = self.video_renderer_mut() {
            #[cfg(target_os = "macos")]
            renderer.discard_pending_frame();
            renderer.super_resolution.interrupt();
        }
    }

    fn visible(&mut self, visible: bool) {
        if let Some(renderer) = self.video_renderer_mut() {
            renderer.super_resolution.interrupt();
            if visible {
                renderer.redraw();
            } else {
                renderer.trim();
                self.retry_delay = RENDER_RETRY_MIN;
            }
        }
    }

    fn set_video_decoded(&mut self, decoded: bool, status: &Status) {
        if self.mode != OutputMode::Video {
            return;
        }
        if let Some(render) = self.renderer.as_mut() {
            if decoded {
                render.super_resolution.invalidate();
                render.set_wake(Some(self.wake.clone()));
                render.redraw();
            } else {
                self.frames = FrameSchedule::Idle;
                self.retry_delay = RENDER_RETRY_MIN;
                render.super_resolution.interrupt();
                render.set_wake(None);
                render.trim();
                self.interpolation.reset();
                self.interpolation.update(None, status.speed, false, &status.stats);
            }
        }
    }

    fn set_audio_only(&mut self, audio: bool, status: &Status) {
        self.mode = if audio {
            OutputMode::AudioOnly
        } else {
            OutputMode::Video
        };
        if let Some(render) = self.renderer.as_mut() {
            match self.mode {
                OutputMode::AudioOnly => {
                    self.frames = FrameSchedule::Idle;
                    self.retry_delay = RENDER_RETRY_MIN;
                    render.set_wake(None);
                    render.trim();
                    self.interpolation.update(None, status.speed, false, &status.stats);
                }
                OutputMode::Video => {
                    render.set_wake(Some(self.wake.clone()));
                }
            }
        }
    }

    fn advance(&mut self) -> Result<bool, String> {
        self.video_renderer_mut().map_or(Ok(false), Renderer::advance_frame)
    }

    fn redraw(&mut self) {
        if let Some(renderer) = self.video_renderer_mut() {
            renderer.redraw();
        }
    }

    fn deadline(&self) -> Option<Instant> {
        let deadline = self.frames.deadline();
        #[cfg(not(target_os = "macos"))]
        let deadline = deadline.into_iter().chain(self.interpolation.deadline()).min();
        deadline
    }

    fn render(&mut self, pass: &mut Render<Frame>) -> Result<Option<Frame>, String> {
        let now = pass.now;
        let status = pass.status;
        let frames = &mut self.frames;
        let measurements = &mut *pass.measurements;
        let mut renderer = match self.mode {
            OutputMode::Video => self.renderer.as_mut(),
            OutputMode::AudioOnly => None,
        };
        let delivered = frames.take_due(now, pass.paused);
        pass.advanced = delivered.is_some();
        if let Some(output) = delivered {
            measurements.frame();
            pass.reporter.publish(None, Some(output.frame));
        }

        let render_due = pass.due
            || (pass.can_render
                && (frames.retry_due(now, pass.changed)
                    || renderer.as_ref().is_some_and(|r| r.import_failed())));
        #[cfg(not(target_os = "macos"))]
        let mut frame = self.interpolation.due();
        #[cfg(target_os = "macos")]
        let mut frame = None;
        #[cfg(not(target_os = "macos"))]
        let render_due = if frame.is_some() || self.interpolation.deadline().is_some() {
            if render_due {
                frames.set_retry(Some(self.interpolation.deadline().unwrap_or(now)));
            }
            false
        } else {
            render_due
        };

        if pass.visible
            && render_due
            && let Some(renderer) = renderer.as_deref_mut()
        {
            renderer.super_resolution.progressive = !pass.paused;
            renderer.super_resolution.fps = target_fps(status, &self.geometry.pacer);
            let faster_than_display = status
                .info
                .as_ref()
                .and_then(|info| info.video.as_ref()?.source_fps)
                .zip(self.geometry.pacer.refresh_rate())
                .is_some_and(|(fps, hz)| fps * status.speed > hz + 0.01);
            if faster_than_display
                && pass.requested
                && !pass.paused
                && !pass.redraw
                && !pass.reconfigured
                && !frames.has_retry()
                && !renderer.import_failed()
            {
                renderer.skip_covered(&self.geometry.pacer)?;
            }
            #[cfg(not(target_os = "macos"))]
            let timing = self.interpolation.timing(renderer);
            let mut slot_released = renderer.take_slot_released();
            frame = renderer.frame(
                pass.display_size,
                pass.rotation,
                self.geometry.viewport,
                self.geometry.mirrored,
            )?;
            if let Some(elapsed) = renderer.take_render_time() {
                measurements.render_call(elapsed);
            }
            slot_released |= renderer.take_slot_released();
            if renderer.needs_retry() {
                let retry_now = Instant::now();
                if slot_released {
                    frames.set_retry(Some(retry_now + RENDER_RETRY_MIN));
                    self.retry_delay = (RENDER_RETRY_MIN * 2).min(RENDER_RETRY_MAX);
                } else if !frames.has_pending_retry(retry_now) {
                    let delay = self.retry_delay;
                    frames.set_retry(Some(retry_now + delay));
                    self.retry_delay = (delay * 2).min(RENDER_RETRY_MAX);
                }
            } else {
                self.retry_delay = RENDER_RETRY_MIN;
                frames.set_retry(None);
            }
            #[cfg(target_os = "macos")]
            if renderer.has_deferred_submission() {
                self.wake.request_render();
            }
            if frame.is_some() {
                frames.clear_scheduled();
                let target = renderer.take_target();
                #[cfg(not(target_os = "macos"))]
                let target = if timing.is_some() && pass.ready && !pass.paused {
                    frame = frame.and_then(|frame| self.interpolation.schedule(renderer, timing, frame));
                    None
                } else {
                    target
                };
                if pass.ready
                    && !pass.paused
                    && let Some(target) = target
                {
                    let deadline = self.geometry.pacer.deadline(target).min(target);
                    if deadline > Instant::now()
                        && let Some(scheduled) = frame.take()
                    {
                        frames.schedule(ScheduledFrame { frame: scheduled, target, deadline });
                    }
                }
            }
        }
        if let Some(renderer) = renderer
            && renderer.enhancement() != status.super_resolution
        {
            measurements.reset_render();
            pass.status_changed = true;
        }

        Ok(frame)
    }

    fn delivered(&mut self, playing: bool, delivered_frame: bool) {
        let wake = self.wake.clone();
        if let Some(renderer) = self.video_renderer_mut() {
            let sr = &mut renderer.super_resolution;
            if !playing {
                sr.interrupt();
            } else if sr.progressive && delivered_frame && sr.delivered(Instant::now()) {
                sr.downgrade();
                wake.request_render();
            }
        }
    }

    fn capabilities(&self, current: &mut Status) {
        #[cfg(feature = "memory-soak")]
        {
            current.video_track_enabled =
                self.mpv
                    .get_property::<String>("vid")
                    .ok()
                    .and_then(|vid| match vid.as_str() {
                        "no" => Some(false),
                        _ => vid.parse::<std::num::NonZeroU64>().ok().map(|_| true),
                    });
        }
        if let Some(renderer) = self.renderer.as_ref() {
            current.super_resolution = renderer.enhancement();
            current.supports_super_resolution = renderer.super_resolution.available;
        }
    }

    fn statistics(
        &mut self,
        current: &mut Status,
        status: &Status,
        playing: bool,
        observed_at: Instant,
    ) {
        let Some(info) = current.info.as_ref() else {
            return;
        };
        current.interpolation =
            self.interpolation
                .update(info.video.as_ref(), current.speed, playing, &current.stats);
        let fps = target_fps(current, &self.geometry.pacer);
        let wake = self.wake.clone();
        if let Some(renderer) = self.video_renderer_mut() {
            let sr = &mut renderer.super_resolution;
            if !playing || !sr.has_active_pipeline() || current.speed != status.speed {
                sr.monitor = Default::default();
            } else if sr.monitor.overloaded(observed_at, &current.stats, fps) {
                sr.downgrade();
                wake.request_render();
            }
        }
    }

    fn needs_import_check(frame: &Frame) -> bool {
        matches!(frame, Frame::Shared(_, _))
    }

    fn retry_at(&mut self, deadline: Instant) {
        self.frames.ensure_retry(deadline);
    }

    fn can_fallback(&self) -> bool {
        self.renderer.as_ref().is_some_and(Renderer::has_gpu_output)
    }

    fn fallback(&mut self) -> Result<(), String> {
        let requested = self
            .renderer
            .take()
            .map_or(self.output.super_resolution, |r| r.super_resolution.requested());
        let mut renderer = Renderer::software(self.mpv, self.output.hardware, requested)?;
        renderer.set_wake(Some(self.wake.clone()));
        *self.renderer = Some(renderer);
        Ok(())
    }
}
