use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use libmpv2::Mpv;
use media_core::playback::{FramePacer, OutputOptions, Phase, Status, VideoCommand};
use media_mpv::{Changes, Render, VideoOutput, diagnostics::Measurements, wake::Wake};
use media_output::{Capture, Frame, Options};

use super::{interpolation, renderer::Renderer};

const RENDER_RETRY: Duration = Duration::from_millis(2);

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

#[derive(Default)]
struct FrameQueue {
    scheduled: Option<ScheduledFrame>,
    retry: Option<Instant>,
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
    audio_only: bool,
    interpolation: interpolation::Session<'m>,
    geometry: Geometry,
    frames: FrameQueue,
}

impl<'r, 'm> DesktopVideo<'r, 'm> {
    pub(super) fn new(
        mpv: &'m Mpv,
        renderer: &'r mut Option<Renderer<'m>>,
        wake: Arc<Wake>,
        options: &Options,
    ) -> Self {
        let output = options.output;
        if let Some(render) = renderer.as_mut() {
            render.set_wake(Some(wake.clone()));
            render.super_resolution.hdr = output.hdr;
            render.set_super_resolution(output.super_resolution);
        }
        Self {
            mpv,
            renderer,
            wake,
            output,
            audio_only: options.mode.audio_only(),
            interpolation: interpolation::Session::new(mpv, output.interpolation),
            geometry: Geometry {
                viewport: [0, 0],
                mirrored: options.video.mirrored,
                pacer: FramePacer::default(),
            },
            frames: FrameQueue::default(),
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
        let frames = &mut self.frames;
        let renderer = self.renderer.as_mut().filter(|_| !self.audio_only);
        match command {
            VideoCommand::SetDisplay(display) => {
                self.geometry.pacer.set_display(display);
                if let Some(output) = &mut frames.scheduled {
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
                if let Some(renderer) = renderer {
                    renderer.redraw();
                    changes.redraw = true;
                }
                self.interpolation.prefs = settings;
                self.interpolation.reset();
                measurements.reset_render();
                changes.status = true;
            }
            VideoCommand::SetHdrOutput(hdr) => {
                if let Some(renderer) = renderer {
                    renderer.super_resolution.hdr = hdr;
                    renderer.redraw();
                }
                changes.redraw = true;
                changes.status = true;
            }
            VideoCommand::SetSuperResolution(mode) => {
                if let Some(renderer) = renderer {
                    renderer.set_super_resolution(mode);
                }
                changes.redraw = true;
                changes.status = true;
            }
        }
        changes
    }

    fn capture(&self, Capture { frame, reply }: Capture) {
        let renderer = self.renderer.as_ref().filter(|_| !self.audio_only);
        if !reply.is_closed() {
            let result = renderer
                .ok_or_else(|| "视频画面不可用".to_owned())
                .and_then(|renderer| renderer.capture(&frame));
            let _ = reply.try_send(result);
        }
    }

    fn reset(&mut self) {
        self.interpolation.reset();
        self.geometry.pacer.reset();
    }

    fn discard(&mut self) {
        self.frames = FrameQueue::default();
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
        if let Some(renderer) = self.renderer.as_mut().filter(|_| !self.audio_only) {
            renderer.super_resolution.invalidate();
        }
    }

    fn seek(&mut self) {
        if let Some(renderer) = self.renderer.as_mut().filter(|_| !self.audio_only) {
            #[cfg(target_os = "macos")]
            renderer.discard_pending_frame();
            renderer.super_resolution.interrupt();
        }
    }

    fn visible(&mut self, visible: bool) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.super_resolution.interrupt();
            if visible {
                renderer.redraw();
            } else {
                renderer.trim();
            }
        }
    }

    fn set_audio_only(&mut self, audio: bool, status: &Status) {
        self.audio_only = audio;
        if let Some(render) = self.renderer.as_mut() {
            if audio {
                render.set_wake(None);
                render.trim();
                self.interpolation.update(None, status.speed, false, &status.stats);
            } else {
                render.set_wake(Some(self.wake.clone()));
            }
        }
    }

    fn advance(&mut self) -> Result<bool, String> {
        self.renderer.as_mut().map_or(Ok(false), Renderer::advance_frame)
    }

    fn redraw(&mut self) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.redraw();
        }
    }

    fn deadline(&self) -> Option<Instant> {
        let deadline = self
            .frames
            .retry
            .into_iter()
            .chain(self.frames.scheduled.as_ref().map(|f| f.deadline))
            .min();
        #[cfg(not(target_os = "macos"))]
        let deadline = deadline.into_iter().chain(self.interpolation.deadline()).min();
        deadline
    }

    fn render(&mut self, pass: &mut Render<Frame>) -> Result<Option<Frame>, String> {
        let now = pass.now;
        let status = pass.status;
        let frames = &mut self.frames;
        let measurements = &mut *pass.measurements;
        let mut renderer = self.renderer.as_mut().filter(|_| !self.audio_only);
        let delivered = frames.scheduled.take_if(|output| now >= output.deadline || pass.paused);
        pass.advanced = delivered.is_some();
        if let Some(output) = delivered {
            measurements.frame();
            pass.reporter.publish(None, Some(output.frame));
        }

        let render_due = pass.due
            || (pass.can_render
                && (frames.retry.is_some_and(|retry| now >= retry || pass.changed)
                    || renderer.as_ref().is_some_and(|r| r.import_failed())));
        #[cfg(not(target_os = "macos"))]
        let mut frame = self.interpolation.due();
        #[cfg(target_os = "macos")]
        let mut frame = None;
        #[cfg(not(target_os = "macos"))]
        let render_due = if frame.is_some() || self.interpolation.deadline().is_some() {
            if render_due {
                frames.retry = Some(self.interpolation.deadline().unwrap_or(now));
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
                && frames.retry.is_none()
                && !renderer.import_failed()
            {
                renderer.skip_covered(&self.geometry.pacer)?;
            }
            #[cfg(not(target_os = "macos"))]
            let timing = self.interpolation.timing(renderer);
            frame = renderer.frame(
                pass.display_size,
                pass.rotation,
                self.geometry.viewport,
                self.geometry.mirrored,
            )?;
            if let Some(elapsed) = renderer.take_render_time() {
                measurements.render_call(elapsed);
            }
            frames.retry = renderer.needs_retry().then(|| Instant::now() + RENDER_RETRY);
            #[cfg(target_os = "macos")]
            if renderer.has_deferred_submission() {
                self.wake.request_render();
            }
            if frame.is_some() {
                frames.scheduled = None;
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
                    if deadline > Instant::now() {
                        frames.scheduled =
                            frame.take().map(|frame| ScheduledFrame { frame, target, deadline });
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
        if let Some(renderer) = self.renderer.as_mut() {
            let sr = &mut renderer.super_resolution;
            if !playing {
                sr.interrupt();
            } else if sr.progressive && delivered_frame && sr.delivered(Instant::now()) {
                sr.downgrade();
                self.wake.request_render();
            }
        }
    }

    fn capabilities(&self, current: &mut Status) {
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
        if let Some(renderer) = self.renderer.as_mut().filter(|_| !self.audio_only) {
            let sr = &mut renderer.super_resolution;
            let fps = target_fps(current, &self.geometry.pacer);
            if !playing || sr.status.pipeline.is_none() || current.speed != status.speed {
                sr.monitor = Default::default();
            } else if sr.monitor.overloaded(observed_at, &current.stats, fps) {
                sr.downgrade();
                self.wake.request_render();
            }
        }
    }

    fn needs_import_check(frame: &Frame) -> bool {
        matches!(frame, Frame::Shared(_))
    }

    fn retry_at(&mut self, deadline: Instant) {
        self.frames.retry.get_or_insert(deadline);
    }

    fn can_fallback(&self) -> bool {
        self.renderer.as_ref().is_some_and(Renderer::has_gpu_output)
    }

    fn fallback(&mut self) -> Result<(), String> {
        let requested = self
            .renderer
            .take()
            .map_or(self.output.super_resolution, |r| r.super_resolution.status.requested);
        let mut renderer = Renderer::software(self.mpv, self.output.hardware, requested)?;
        renderer.set_wake(Some(self.wake.clone()));
        *self.renderer = Some(renderer);
        Ok(())
    }
}
