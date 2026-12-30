//! An interactive branch is a clip of the original upload, not another P.
//! Keep only its graph state, never an authorized URL, in a return bookmark.
use super::*;
use app_core::interactive::{Prompt, Scene};

#[derive(Clone)]
pub struct Clip {
    number: NonZeroU32,
    scene: Option<Arc<Scene>>,
}

impl From<NonZeroU32> for Clip {
    fn from(number: NonZeroU32) -> Self {
        Self {
            number,
            scene: None,
        }
    }
}

fn stale() -> RequestError {
    RequestError::Unavailable("互动剧情已变化，请重新打开视频。".into())
}

impl Clip {
    pub fn number(&self) -> NonZeroU32 {
        self.number
    }

    pub fn scene(&self) -> Option<&Scene> {
        self.scene.as_deref()
    }

    pub fn cid(&self, detail: &Detail) -> Result<NonZeroU64, RequestError> {
        let part = detail
            .video
            .part(Some(self.number))
            .map_err(RequestError::Unavailable)?;
        match self.scene() {
            Some(scene) if detail.video.interactive && scene.bvid() == &detail.video.bvid => {
                Ok(scene.cid())
            }
            Some(_) => Err(stale()),
            None => Ok(part.cid),
        }
    }

    pub fn expected(&self, detail: &Detail) -> Option<Duration> {
        let part = detail.video.part(Some(self.number)).ok()?;
        if self.cid(detail).ok()? != part.cid {
            return None;
        }
        part.duration
    }

    pub(crate) fn resolve(
        mut self,
        app: &Application,
        detail: &Detail,
    ) -> Result<Self, RequestError> {
        let cid = self.cid(detail)?;
        if detail.video.interactive && self.scene.is_none() {
            let account = app.playback_account()?;
            self.scene = Some(Arc::new(Scene::open(
                app.interactive(),
                detail.video.bvid.clone(),
                cid,
                account.cookie.as_ref(),
            )?));
        }
        Ok(self)
    }

    pub fn follow(
        &self,
        app: &Application,
        prompt: Prompt,
        index: usize,
    ) -> Result<Self, RequestError> {
        let transition = self.scene().ok_or_else(stale)?.choose(prompt, index)?;
        let account = app.playback_account()?;
        let scene = transition.load(app.interactive(), account.cookie.as_ref())?;
        Ok(Self {
            number: self.number,
            scene: Some(Arc::new(scene)),
        })
    }
}
