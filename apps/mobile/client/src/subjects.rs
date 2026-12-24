//! Opt-in online coverage. Keep the compressed track and at most the active
//! and next decoded segment. Forward playback reuses the prefetched segment.
use crate::catalog::{Clip, Detail};
use app_core::{Application, RequestError, danmaku::mask::Track, network::ReadContext};
use native_overlay::subjects::Window;
use std::{sync::Arc, time::Duration};

pub struct Subjects {
    track: Arc<Track>,
    indices: [Option<usize>; 2],
    window: Option<Arc<Window>>,
}

impl Subjects {
    pub fn open(
        app: &Application,
        detail: &Detail,
        clip: impl Into<Clip>,
        position: u64,
    ) -> Result<Option<Self>, RequestError> {
        if detail.local().is_some() {
            return Ok(None);
        }
        let video = &detail.video;
        let cid = clip.into().cid(detail)?;
        let account = app.playback_account()?;
        let track = app
            .danmaku()
            .danmaku_mask(&video.bvid, cid, account.cookie.as_ref())?;
        Ok(track.map(|track| Self::new(track).advance(position)))
    }

    fn new(track: Track) -> Self {
        Self {
            track: Arc::new(track),
            indices: [None; 2],
            window: None,
        }
    }

    pub fn key(&self) -> u64 {
        self.window.as_ref().map_or(0, |w| w.key())
    }

    pub fn covers(&self, position: u64) -> bool {
        self.indices == self.track.segments_near(Duration::from_millis(position))
    }

    pub fn advance(&self, position: u64) -> Self {
        let indices = self.track.segments_near(Duration::from_millis(position));
        let context = ReadContext::current();
        let window = Window::new(indices.map(|index| {
            let n = index?;
            if context.cancelled() {
                return None;
            }
            if let Some(slot) = self.indices.iter().position(|i| *i == index) {
                return self.window.as_ref()?.segments()[slot].clone();
            }
            self.track.segment(n).map(Arc::new)
        }));
        Self {
            track: self.track.clone(),
            indices,
            window,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::danmaku::mask::Segment;
    use std::sync::Mutex;

    #[test]
    fn playback_reuses_prefetch_seeks_directly_and_skips_bad_chunks() {
        let reads = Arc::new(Mutex::new(Vec::new()));
        let recorder = reads.clone();
        let track = Track::new(vec![0, 10, 20, 30, 40, 50], move |n, _, end| {
            recorder.lock().unwrap().push(n);
            (n != 2).then(|| Segment::new(vec![], end.unwrap_or(60)))
        });
        let first = Subjects::new(track).advance(0);
        assert!(first.covers(9));
        assert!(!first.covers(10));
        let second = first.advance(10);
        assert_ne!(first.key(), second.key());
        assert!(second.key() > 0);
        let skipped = second.advance(20);
        assert!(skipped.key() > 0);
        let last = skipped.advance(53);
        assert!(last.covers(54));
        assert_eq!(*reads.lock().unwrap(), [0, 1, 2, 3, 5]);
    }
}
