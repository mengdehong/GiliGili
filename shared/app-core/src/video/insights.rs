use super::{VideoAccount, VideoIdentity, VideoTarget};
use crate::{
    RequestError, SITE,
    accounts::{Identity, Purpose},
};
use std::num::{NonZeroU32, NonZeroU64};
use url::Url;

pub struct Note {
    pub id: NonZeroU64,
    pub author: String,
    pub summary: String,
    pub published_at: String,
}

pub struct NotePage {
    pub notes: Vec<Note>,
    pub has_more: bool,
}

impl crate::VideoDetail {
    pub fn note_editor_url(&self) -> Option<Url> {
        let oid = self.aid()?.to_string();
        Url::parse_with_params(
            &format!("{SITE}h5/note-app"),
            [
                ("oid", oid.as_str()),
                ("pagefrom", "ugcvideo"),
                ("is_stein_gate", if self.interactive { "1" } else { "0" }),
            ],
        )
        .ok()
    }
}

pub trait VideoInsights {
    fn video_notes(
        &self,
        target: &VideoTarget,
        owner: Option<NonZeroU64>,
        page: NonZeroU32,
        account: Option<&VideoAccount<'_>>,
    ) -> Result<NotePage, RequestError>;
}

impl crate::Application {
    /// Public notes on an upload. The guest path never requires a session.
    pub fn video_notes(
        &self,
        target: &VideoTarget,
        owner: Option<NonZeroU64>,
        page: NonZeroU32,
    ) -> Result<NotePage, RequestError> {
        let viewer = VideoIdentity::selected(self)?;
        let account = viewer.as_ref().map(VideoIdentity::account);
        let result = self
            .video_insights()
            .video_notes(target, owner, page, account.as_ref())?;
        let expected = viewer
            .as_ref()
            .map_or(Identity::Guest, |viewer| Identity::Saved(viewer.mid()));
        self.verify_reader(Purpose::Main, expected)?;
        Ok(result)
    }
}
