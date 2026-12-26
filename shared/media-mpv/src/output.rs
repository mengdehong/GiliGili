use std::time::Instant;

use media_core::playback::{Phase, Status, VideoCommand, session::Reporter};

use crate::diagnostics::Measurements;

pub struct Render<'a, F> {
    pub now: Instant,
    pub status: &'a Status,
    pub ready: bool,
    pub can_render: bool,
    pub reporter: &'a Reporter<F>,
    pub measurements: &'a mut Measurements,
    pub display_size: Option<[u32; 2]>,
    pub rotation: i64,
    pub requested: bool,
    pub redraw: bool,
    pub reconfigured: bool,
    pub visible: bool,
    pub paused: bool,
    pub due: bool,
    pub advanced: bool,
    pub changed: bool,
    pub status_changed: bool,
}

pub trait VideoOutput {
    type Frame;
    type Capture;

    fn command(
        &mut self,
        command: VideoCommand,
        phase: &Phase,
        measurements: &mut Measurements,
    ) -> Changes;
    fn capture(&self, request: Self::Capture);
    fn reset(&mut self) {}
    fn discard(&mut self) {}
    fn loaded(&mut self) {}
    fn reconfigure(&mut self) {}
    fn seek(&mut self) {}
    fn visible(&mut self, _visible: bool) {}
    fn set_video_decoded(&mut self, _decoded: bool, _status: &Status) {}
    fn set_audio_only(&mut self, _audio: bool, _status: &Status) {}
    fn advance(&mut self) -> Result<bool, String> {
        Ok(false)
    }
    fn redraw(&mut self) {}
    fn deadline(&self) -> Option<Instant> {
        None
    }
    fn render(&mut self, pass: &mut Render<Self::Frame>) -> Result<Option<Self::Frame>, String>;
    fn delivered(&mut self, _playing: bool, _delivered: bool) {}
    fn capabilities(&self, _current: &mut Status) {}
    fn statistics(
        &mut self,
        _current: &mut Status,
        _previous: &Status,
        _playing: bool,
        _observed_at: Instant,
    ) {
    }
    fn needs_import_check(_frame: &Self::Frame) -> bool {
        false
    }
    fn retry_at(&mut self, _deadline: Instant) {}
    fn can_fallback(&self) -> bool;
    fn fallback(&mut self) -> Result<(), String>;
}

#[derive(Default)]
pub struct Changes {
    pub status: bool,
    pub redraw: bool,
}
