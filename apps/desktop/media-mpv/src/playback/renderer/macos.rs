mod corevideo;
mod metal;
mod scaler;

use std::sync::Arc;

use libmpv2::Mpv;
use media_core::playback::{EnhancementState, EnhancementTier, AnimeRestore};
use media_output::{Frame, SharedFrame};
use video_frame::{
    ImportFeedback,
    macos::{Planes, Transfer},
};

use super::{RenderContext, SlotWake};
use crate::playback::wake::Wake;

const POOL_CAPACITY: u32 = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
struct FrameLayout {
    hdr_off: bool,
    size: [u32; 2],
    rotation: i64,
    mirrored: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Anime4k {
    Upscale(EnhancementTier),
    Restore(AnimeRestore),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Direct,
    Apple,
    Fsr,
    Spatial([u32; 2]),
    General { quality: bool },
    Cas(EnhancementTier),
    Anime4k(Anime4k),
}

impl Mode {
    fn filter(self, size: [u32; 2]) -> Option<metal::Filter> {
        Some(match self {
            Self::Fsr => metal::Filter::Fsr(size),
            Self::Cas(tier) => metal::Filter::Cas(tier),
            Self::General { quality } => metal::Filter::General { quality },
            Self::Spatial(target) => metal::Filter::Spatial(target),
            Self::Anime4k(model) => metal::Filter::Anime4k(model),
            Self::Direct | Self::Apple => return None,
        })
    }
}

pub(super) struct Prepared {
    metal: metal::Metal,
    pub(super) samples: [std::time::Duration; 3],
}

unsafe impl Send for Prepared {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PoolStage {
    CoreVideo,
    Scaler,
    Metal,
}

enum PipelineState {
    Idle {
        redraw: bool,
    },
    BlockedOnPool {
        stage: PoolStage,
        redraw: bool,
    },
    Scaling {
        layout: FrameLayout,
        source: corevideo::Source,
        deferred_update: bool,
        stale: bool,
    },
    EncodingMetal {
        submission: metal::Submission,
        deferred_update: bool,
        stale: bool,
    },
    DeferredWake {
        redraw: bool,
    },
}

pub(super) struct NativeRenderer<'mpv> {
    mpv: &'mpv Mpv,
    context: RenderContext<'mpv>,
    native: corevideo::CoreVideo,
    visible: Option<Presentation>,
    metal: Option<metal::Metal>,
    pool: Option<metal::Pool>,
    scaler: Option<scaler::Scaler>,
    layout: Option<FrameLayout>,
    pipeline: PipelineState,
    slot_wake: Arc<SlotWake>,
    pub(super) max_size: u32,
}

impl<'mpv> NativeRenderer<'mpv> {
    pub(super) fn new(mpv: &'mpv Mpv) -> Result<Self, String> {
        let native = corevideo::CoreVideo::load().ok_or("缺少 CoreVideo 输出扩展")?;
        let context = RenderContext::new(mpv, c"corevideo", &[])?;
        Ok(Self {
            mpv,
            context,
            native,
            visible: None,
            metal: None,
            pool: None,
            scaler: None,
            layout: None,
            pipeline: PipelineState::Idle { redraw: false },
            slot_wake: Arc::default(),
            max_size: 16384,
        })
    }

    pub(super) fn preparation(
        &self,
        mode: Mode,
        size: [u32; 2],
    ) -> Option<impl FnOnce() -> Result<Prepared, String> + use<>> {
        let source = self.visible.as_ref()?.source.clone();
        if source.dovi.is_some() || source.frame.yuv()?.planes != Planes::EightBit {
            return None;
        }
        let filter = mode.filter(size)?;
        Some(move || {
            objc2::rc::autoreleasepool(|_| {
                let (metal, samples) = metal::Metal::probe(source, filter)?;
                Ok(Prepared { metal, samples })
            })
        })
    }

    pub(super) fn activate(&mut self, prepared: Prepared) {
        self.metal = Some(prepared.metal);
    }

    pub(super) fn backend(&self) -> media_core::playback::FrameBackend {
        media_core::playback::FrameBackend::CoreVideo
    }

    pub(super) fn supports_hdr(&self) -> bool {
        !self.import_failed()
    }

    pub(super) fn apple_state(&self) -> EnhancementState {
        self.scaler.as_ref().map_or(
            if self.layout.is_none() {
                EnhancementState::Pending
            } else {
                EnhancementState::Unavailable
            },
            scaler::Scaler::enhancement_state,
        )
    }

    pub(super) fn direct(&self) -> bool {
        self.visible.as_ref().is_some_and(|frame| frame.mode == Mode::Direct)
    }

    pub(super) fn context_mut(&mut self) -> &mut RenderContext<'mpv> {
        &mut self.context
    }

    pub(super) fn set_slot_wake(&self, wake: Option<Arc<Wake>>) {
        self.slot_wake.set_wake(wake);
    }

    pub(super) fn take_slot_released(&self) -> bool {
        self.slot_wake.take_released()
    }

    pub(super) fn needs_retry(&self) -> bool {
        matches!(self.pipeline, PipelineState::BlockedOnPool { .. })
    }

    pub(super) fn has_deferred_submission(&self) -> bool {
        matches!(self.pipeline, PipelineState::DeferredWake { .. })
    }

    pub(super) fn import_failed(&self) -> bool {
        self.native.import_failed()
    }

    pub(super) fn redraw(&mut self) {
        match &mut self.pipeline {
            PipelineState::Idle { redraw }
            | PipelineState::BlockedOnPool { redraw, .. }
            | PipelineState::DeferredWake { redraw } => *redraw = true,
            PipelineState::Scaling { stale, .. } | PipelineState::EncodingMetal { stale, .. } => {
                *stale = true;
            }
        }
    }

    pub(super) fn trim(&mut self) {
        self.discard_pending_frame();
        self.trim_metal();
        self.native.pool = None;
    }

    fn poll_idle_scaler(&mut self) -> Result<bool, String> {
        let event = self.scaler.as_mut().and_then(scaler::Scaler::poll);
        match event {
            None | Some(scaler::Event::Output(_)) => Ok(false),
            Some(scaler::Event::Ready) => Ok(self.visible.is_some()),
            Some(scaler::Event::Unavailable) => Err("Apple 低延迟超分不可用".into()),
            Some(scaler::Event::Failed(error)) => {
                eprintln!("{error}，切换缩放算法");
                Err(error)
            }
        }
    }

    pub(super) fn frame(
        &mut self,
        size: [u32; 2],
        rotation: i64,
        mirrored: bool,
        native_mode: Option<Mode>,
        hdr_off: bool,
    ) -> Result<Option<Frame>, String> {
        if let Some(error) = self.native.feedback.failure() {
            return Err(format!("CoreVideo 导入失败（{error}）"));
        }
        let layout = FrameLayout { size, rotation, mirrored, hdr_off };
        let has_new_frame = self.context.has_frame();
        let (updated, force_redraw, requested) =
            match std::mem::replace(&mut self.pipeline, PipelineState::Idle { redraw: false }) {
                PipelineState::Scaling {
                    layout: scaling_layout,
                    source,
                    deferred_update,
                    stale,
                } => {
                    let deferred_update = deferred_update || has_new_frame;
                    let event = self.scaler.as_mut().and_then(scaler::Scaler::poll);
                    match event {
                        None => {
                            self.pipeline = PipelineState::Scaling {
                                layout: scaling_layout,
                                source,
                                deferred_update,
                                stale,
                            };
                            return Ok(None);
                        }
                        Some(scaler::Event::Unavailable) => {
                            self.slot_wake.disarm();
                            return Err("Apple 低延迟超分不可用".into());
                        }
                        Some(scaler::Event::Failed(error)) => {
                            self.slot_wake.disarm();
                            eprintln!("{error}，切换缩放算法");
                            return Err(error);
                        }
                        Some(scaler::Event::Output(None)) => {
                            if self.slot_wake.take_released() {
                                (deferred_update, true, true)
                            } else {
                                self.pipeline = PipelineState::BlockedOnPool {
                                    stage: PoolStage::Scaler,
                                    redraw: true,
                                };
                                return Ok(None);
                            }
                        }
                        Some(scaler::Event::Output(Some(output)))
                            if !stale && scaling_layout == layout && self.visible.is_some() =>
                        {
                            let feedback = self.native.feedback.clone();
                            let submission = self.submit_metal(
                                source,
                                metal::Filter::Apple(output),
                                mirrored,
                                feedback,
                            )?;
                            self.pipeline = match submission {
                                Some(submission) => PipelineState::EncodingMetal {
                                    submission,
                                    deferred_update,
                                    stale: false,
                                },
                                None => PipelineState::BlockedOnPool {
                                    stage: PoolStage::Metal,
                                    redraw: true,
                                },
                            };
                            return Ok(None);
                        }
                        Some(scaler::Event::Output(Some(_)) | scaler::Event::Ready) => {
                            self.slot_wake.disarm();
                            (deferred_update, true, true)
                        }
                    }
                }
                PipelineState::EncodingMetal { submission, deferred_update, stale } => {
                    let scaler_ready = self.poll_idle_scaler()?;
                    let deferred_update = deferred_update || has_new_frame;
                    let layout_changed = self.layout.is_some_and(|previous| previous != layout);
                    let changed = stale || scaler_ready || layout_changed;
                    match submission.complete() {
                        Ok(false) => {
                            self.pipeline = PipelineState::EncodingMetal {
                                submission,
                                deferred_update,
                                stale: changed,
                            };
                            return Ok(None);
                        }
                        Ok(true) if !changed => {
                            self.slot_wake.disarm();
                            if deferred_update {
                                self.pipeline = PipelineState::DeferredWake { redraw: false };
                            }
                            return Ok(Some(Frame::Shared(
                                SharedFrame::CoreVideo(submission.frame),
                                Some(self.slot_wake.release()),
                            )));
                        }
                        Ok(true) => (deferred_update, true, true),
                        Err(error) => return Err(error),
                    }
                }
                PipelineState::Idle { redraw } => {
                    let scaler_ready = self.poll_idle_scaler()?;
                    let redraw = redraw || scaler_ready;
                    let layout_changed = self.layout.is_some_and(|previous| previous != layout);
                    (has_new_frame, redraw, has_new_frame || redraw || layout_changed)
                }
                PipelineState::BlockedOnPool { stage, redraw } => {
                    let scaler_ready = self.poll_idle_scaler()?;
                    let redraw = redraw || scaler_ready;
                    let updated = has_new_frame || stage == PoolStage::CoreVideo;
                    (updated, redraw, true)
                }
                PipelineState::DeferredWake { redraw } => {
                    let scaler_ready = self.poll_idle_scaler()?;
                    (true, redraw || scaler_ready, true)
                }
            };

        if !requested && !self.recover_first_frame() {
            return Ok(None);
        }

        let mode = native_mode.unwrap_or(Mode::Direct);
        let source = if !updated && let Some(frame) = &self.visible {
            frame.source.clone()
        } else {
            loop {
                self.slot_wake.arm();
                match self.native.frame(&self.context) {
                    Ok(corevideo::FrameResult::Frame(frame)) => {
                        self.slot_wake.disarm();
                        break frame;
                    }
                    Ok(corevideo::FrameResult::Empty) => {
                        self.slot_wake.disarm();
                        self.pipeline = PipelineState::Idle { redraw: force_redraw };
                        return Ok(None);
                    }
                    Ok(corevideo::FrameResult::PoolExhausted) => {
                        if self.slot_wake.take_released() {
                            continue;
                        }
                        self.pipeline = PipelineState::BlockedOnPool {
                            stage: PoolStage::CoreVideo,
                            redraw: force_redraw,
                        };
                        return Ok(None);
                    }
                    Err(error) => {
                        self.slot_wake.disarm();
                        return Err(error);
                    }
                }
            }
        };
        let previous = self.layout.replace(layout);
        let feedback = self.native.feedback.clone();
        let yuv = source.frame.yuv().ok_or("CoreVideo 缺少 YUV 参数")?;
        let tone_map = hdr_off && yuv.color.transfer == Transfer::Pq;
        let mode = if yuv.planes != Planes::EightBit || source.dovi.is_some() {
            Mode::Direct
        } else if mode == Mode::Apple {
            let config = scaler::Config::new(&source.frame, size);
            if self.scaler.as_ref().is_none_or(|s| s.config != config) {
                let wake = self.context.wake.clone().ok_or("超分缺少渲染通知")?;
                self.scaler = Some(scaler::Scaler::new(config, feedback.clone(), wake)?);
            }
            if let Some(scaler) = &mut self.scaler
                && scaler.is_ready()
            {
                self.slot_wake.arm();
                if let Err(error) = scaler.submit(source.frame.clone()) {
                    self.slot_wake.disarm();
                    return Err(error);
                }
                self.accept_native(source.clone(), mode);
                self.pipeline = PipelineState::Scaling {
                    layout,
                    source,
                    deferred_update: false,
                    stale: false,
                };
                return Ok(None);
            }
            Mode::Direct
        } else {
            mode
        };
        if !updated
            && !force_redraw
            && previous == Some(layout)
            && self.visible.as_ref().is_some_and(|frame| frame.mode == mode)
        {
            self.slot_wake.disarm();
            return Ok(None);
        }
        if mode == Mode::Direct && !mirrored && rotation == 0 && !tone_map && source.dovi.is_none() {
            self.slot_wake.disarm();
            self.trim_metal();
            self.accept_native(source.clone(), mode);
            return Ok(Some(Frame::Shared(
                SharedFrame::CoreVideo(source.frame),
                Some(self.slot_wake.release()),
            )));
        }
        let filter = if mode == Mode::Direct {
            metal::Filter::Transform { rotation, tone_map }
        } else {
            mode.filter(size).ok_or("Apple 低延迟超分尚未完成")?
        };
        let submission = self.submit_metal(source.clone(), filter, mirrored, feedback)?;
        self.accept_native(source, mode);
        self.pipeline = match submission {
            Some(submission) => {
                PipelineState::EncodingMetal { submission, deferred_update: false, stale: false }
            }
            None => PipelineState::BlockedOnPool { stage: PoolStage::Metal, redraw: true },
        };
        Ok(None)
    }

    fn recover_first_frame(&self) -> bool {
        self.layout.is_none()
            && self
                .mpv
                .get_property::<i64>("frame-drop-count")
                .is_ok_and(|count| count > 0)
            && crate::playback::read_flag(self.mpv, "vo-configured").unwrap_or(false)
    }

    fn trim_metal(&mut self) {
        self.pool = None;
        if let Some(metal) = &mut self.metal {
            metal.trim();
        }
    }

    fn accept_native(&mut self, source: corevideo::Source, mode: Mode) {
        self.visible = Some(Presentation { source, mode });
    }

    fn submit_metal(
        &mut self,
        source: corevideo::Source,
        filter: metal::Filter,
        mirrored: bool,
        feedback: Arc<ImportFeedback>,
    ) -> Result<Option<metal::Submission>, String> {
        loop {
            self.slot_wake.arm();
            let result = objc2::rc::autoreleasepool(|_| {
                let wake = self.context.wake.clone().ok_or("Metal 缺少渲染通知")?;
                let metal = match &mut self.metal {
                    Some(metal) => metal,
                    None => self.metal.insert(metal::Metal::new()?),
                };
                metal.submit(
                    &mut self.pool,
                    source.clone(),
                    filter.clone(),
                    mirrored,
                    feedback.clone(),
                    wake,
                )
            });
            match result {
                Ok(None) if self.slot_wake.take_released() => continue,
                Ok(None) => return Ok(None),
                other => {
                    self.slot_wake.disarm();
                    return other;
                }
            }
        }
    }

    pub(super) fn discard_pending_frame(&mut self) {
        self.visible = None;
        self.layout = None;
        self.cancel_submission();
    }

    pub(super) fn cancel_submission(&mut self) {
        self.slot_wake.disarm();
        self.scaler = None;
        self.pipeline = PipelineState::Idle { redraw: false };
    }
}

struct Presentation {
    source: corevideo::Source,
    mode: Mode,
}
