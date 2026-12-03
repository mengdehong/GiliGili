#![cfg(target_os = "linux")]

use std::{
    os::fd::OwnedFd,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, OnceLock},
    time::Duration,
};

use drm_fourcc::DrmFourcc;

#[derive(Clone)]
pub struct Target {
    pub render_node: PathBuf,
}

pub struct Buffer {
    pub fd: OwnedFd,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub offset: u32,
}

impl Buffer {
    pub const FORMAT: DrmFourcc = DrmFourcc::Abgr8888;
    pub const MODIFIER: u64 = 0;
}

#[derive(Default)]
pub struct ImportFeedback(OnceLock<String>);

impl ImportFeedback {
    pub fn failure(&self) -> Option<&str> {
        self.0.get().map(String::as_str)
    }
}

pub struct Frame {
    pub buffer: Arc<Buffer>,
    pub ready: OwnedFd,
    import_feedback: Arc<ImportFeedback>,
    gpu_uses: Mutex<usize>,
    idle: Condvar,
}

impl Frame {
    pub fn new(buffer: Arc<Buffer>, ready: OwnedFd, import_feedback: Arc<ImportFeedback>) -> Self {
        Self {
            buffer,
            ready,
            import_feedback,
            gpu_uses: Mutex::new(0),
            idle: Condvar::new(),
        }
    }

    pub fn reject_import(&self, reason: impl FnOnce() -> String) {
        self.import_feedback.0.get_or_init(reason);
    }

    pub fn try_gpu_use(self: Arc<Self>) -> Option<GpuUse> {
        *self.gpu_uses.try_lock().ok()? += 1;
        Some(GpuUse(self))
    }

    pub fn readback<T>(&self, timeout: Duration, read: impl FnOnce() -> T) -> Option<T> {
        let (uses, _) = self
            .idle
            .wait_timeout_while(self.gpu_uses.lock().unwrap(), timeout, |uses| *uses != 0)
            .unwrap();
        let result = (*uses == 0).then(read);
        drop(uses);
        result
    }
}

pub struct GpuUse(Arc<Frame>);

impl GpuUse {
    pub fn frame(&self) -> &Frame {
        &self.0
    }
}

impl Drop for GpuUse {
    fn drop(&mut self) {
        let mut uses = self.0.gpu_uses.lock().unwrap();
        *uses -= 1;
        if *uses == 0 {
            self.0.idle.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_report_only_the_first_import_failure_to_their_pool() {
        let fd = || std::fs::File::open("/dev/null").unwrap().into();
        let buffer = Arc::new(Buffer {
            fd: fd(),
            width: 1,
            height: 1,
            stride: 4,
            offset: 0,
        });
        let feedback = Arc::<ImportFeedback>::default();
        let first = Frame::new(buffer.clone(), fd(), feedback.clone());
        let next = Frame::new(buffer.clone(), fd(), feedback.clone());
        let other_feedback = Arc::<ImportFeedback>::default();
        let other = Frame::new(buffer, fd(), other_feedback.clone());

        assert_eq!(feedback.failure(), None);
        first.reject_import(|| "sync import failed".into());
        next.reject_import(|| "buffer import failed".into());
        other.reject_import(|| "texture import failed".into());

        assert_eq!(feedback.failure(), Some("sync import failed"));
        assert_eq!(other_feedback.failure(), Some("texture import failed"));
    }

    #[test]
    fn screenshot_excludes_gpu_copy_until_readback_finishes() {
        let fd = || std::fs::File::open("/dev/null").unwrap().into();
        let buffer = Arc::new(Buffer {
            fd: fd(),
            width: 1,
            height: 1,
            stride: 4,
            offset: 0,
        });
        let frame = Arc::new(Frame::new(buffer, fd(), Arc::default()));
        let gpu_use = frame.clone().try_gpu_use().unwrap();
        assert_eq!(frame.readback(Duration::ZERO, || ()), None);
        drop(gpu_use);
        assert_eq!(
            frame.readback(Duration::ZERO, || frame.clone().try_gpu_use().is_none()),
            Some(true),
        );
        assert!(frame.try_gpu_use().is_some());
    }
}
