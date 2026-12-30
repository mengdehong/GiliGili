use std::{io, pin::Pin, sync::Arc};
#[cfg(not(target_arch = "wasm32"))]
use media_core::playback::session;
use media_core::{
    playback::{
        self, EnhancementPipeline, FrameBackend, HdrOutput, SubtitleFile, VideoCapabilities,
        interpolation,
    },
    source::Source,
};
#[cfg(not(target_arch = "wasm32"))]
pub use media_core::playback::session::OutputGate;
#[cfg(target_arch = "wasm32")]
mod wasm_session;
#[cfg(target_arch = "wasm32")]
pub use wasm_session::OutputGate;
#[cfg(target_arch = "wasm32")]
use wasm_session as session;
pub use video_frame::{BgraImage, SharedFrame, Target};
use video_frame::{Presentation, VideoRange};

pub type Options = playback::Options<Target>;
pub type Command = playback::Command<Capture>;
pub type Update = session::Update<Frame>;
pub type Updates = session::Updates<Frame>;
pub type Reporter = session::Reporter<Frame>;

pub struct Capture {
    pub frame: SharedFrame,
    pub reply: async_channel::Sender<Result<BgraImage, String>>,
}

struct FrameReleaseGuard<F: ?Sized + Fn() + Send + Sync>(F);

impl<F: ?Sized + Fn() + Send + Sync> Drop for FrameReleaseGuard<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

#[derive(Clone)]
pub struct FrameRelease {
    _guard: Arc<FrameReleaseGuard<dyn Fn() + Send + Sync>>,
}

impl FrameRelease {
    pub fn new(on_drop: impl Fn() + Send + Sync + 'static) -> Self {
        let guard: Arc<FrameReleaseGuard<dyn Fn() + Send + Sync>> = Arc::new(FrameReleaseGuard(on_drop));
        Self { _guard: guard }
    }
}

pub enum Frame {
    Pixels(BgraImage),
    Shared(SharedFrame, Option<FrameRelease>),
}

pub fn presentation(
    caps: VideoCapabilities,
    hdr: HdrOutput,
    pipeline: Option<EnhancementPipeline>,
) -> Presentation {
    use media_core::playback::DynamicRange::*;
    let range = match (caps.backend, hdr, caps.range) {
        (FrameBackend::Pixels, _, _) | (_, HdrOutput::Off, _) => VideoRange::Sdr,
        (_, _, Some(Pq | Hdr10 | Hlg | DolbyVision { .. })) => VideoRange::Pq,
        (_, HdrOutput::Expand, Some(Sdr)) => VideoRange::Expand,
        _ => VideoRange::Sdr,
    };
    Presentation {
        range,
        sharpen: matches!(pipeline, Some(EnhancementPipeline::D3d11)),
    }
}

pub trait Backend: Send + Sync {
    fn interpolation_components(
        &self,
        _action: interpolation::ComponentAction,
    ) -> Result<interpolation::Components, String> {
        Ok(Default::default())
    }

    fn warm_up(&self) -> io::Result<()> {
        Ok(())
    }

    fn prepare_video(&self, _options: Options, _user_agent: &'static str) -> io::Result<()> {
        Ok(())
    }

    fn start(
        &self,
        media: Source,
        title: String,
        options: Options,
        user_agent: &'static str,
    ) -> io::Result<(Box<dyn Player>, Updates)>;

    fn start_preview(
        &self,
        media: Source,
        title: String,
        options: Options,
        user_agent: &'static str,
    ) -> io::Result<(Box<dyn Player>, Updates)>;

    fn prepare_vtt(&self, text: &str) -> io::Result<SubtitleFile>;
    fn wait_for_stopped_players(&self);
}

pub trait Player {
    fn switch_audio_only(&self, _enabled: bool) -> bool {
        false
    }

    fn is_running(&self) -> bool {
        true
    }

    fn output_gate(&self) -> OutputGate;
    fn send(&self, command: Command);
    fn resize(&self, width: f32, height: f32, scale: f32);
    fn capture(
        &self,
        frame: SharedFrame,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<BgraImage, String>> + Send>> {
        let (reply, captured) = async_channel::bounded(1);
        self.send(Command::CaptureFrame(Capture { frame, reply }));
        Box::pin(async move { captured.recv().await.map_err(|_| "播放器已关闭。")? })
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn expansion_only_applies_to_known_sdr_on_shared_surfaces() {
        use media_core::playback::DynamicRange::*;
        for backend in [FrameBackend::CoreVideo, FrameBackend::D3d11, FrameBackend::DmaBuf] {
            let range = |source, hdr| {
                presentation(
                    VideoCapabilities { backend, range: source, ..Default::default() },
                    hdr,
                    None,
                )
                .range
            };
            assert_eq!(range(Some(Sdr), HdrOutput::Auto), VideoRange::Sdr);
            assert_eq!(range(Some(Sdr), HdrOutput::Expand), VideoRange::Expand);
            assert_eq!(range(None, HdrOutput::Expand), VideoRange::Sdr);
            for source in [Pq, Hdr10, Hlg, DolbyVision { profile: 8, level: Some(10) }] {
                assert_eq!(range(Some(source), HdrOutput::Expand), VideoRange::Pq);
                assert_eq!(range(Some(source), HdrOutput::Auto), VideoRange::Pq);
                assert_eq!(range(Some(source), HdrOutput::Off), VideoRange::Sdr);
            }
        }
        for source in [Pq, DolbyVision { profile: 8, level: None }] {
            let fallback = VideoCapabilities { range: Some(source), ..Default::default() };
            for hdr in [HdrOutput::Auto, HdrOutput::Expand] {
                assert_eq!(presentation(fallback, hdr, None).range, VideoRange::Sdr);
            }
        }
    }

    #[test]
    fn frame_release_runs_once_only_when_final_clone_drops() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let fires = Arc::new(AtomicUsize::new(0));
        let counter = fires.clone();
        let first = FrameRelease::new(move || {
            counter.fetch_add(1, Ordering::AcqRel);
        });
        let second = first.clone();
        let third = second.clone();

        drop(first);
        assert_eq!(fires.load(Ordering::Acquire), 0);
        drop(second);
        assert_eq!(fires.load(Ordering::Acquire), 0);
        drop(third);
        assert_eq!(fires.load(Ordering::Acquire), 1);
    }
}
