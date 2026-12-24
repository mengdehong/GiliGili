//! Commit device-only changes on the ordered writer. A dismissed panel cannot
//! cancel a queued write or receive its response. The grid still sees it.
use super::*;
use app_core::VideoCard;
use mobile_client::{creator, saved};
use std::num::NonZeroU64;

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct CreatorChange {
    pub uid: NonZeroU64,
    pub hidden: bool,
}

impl Shell {
    pub fn toggle_saved(
        self,
        owner: Owner,
        card: VideoCard,
        before: saved::State,
        done: impl FnOnce(Result<saved::State, RequestError>) + 'static,
    ) {
        let client = self.client.get();
        let bvid = card.bvid.clone();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |_| saved::set(card, before.identity, !before.present))
                    .await;
                if let Ok(updated) = result {
                    self.saved.try_set(Some((bvid, updated)));
                }
                if owner.is_live() {
                    done(result);
                }
            });
        });
    }

    pub fn set_hidden(
        self,
        owner: Owner,
        uid: NonZeroU64,
        hide_name: Option<String>,
        done: impl FnOnce(Result<(), RequestError>) + 'static,
    ) {
        let client = self.client.get();
        let hidden = hide_name.is_some();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| match hide_name {
                        Some(name) => creator::hide(app, uid, &name),
                        None => creator::unhide(app, uid),
                    })
                    .await;
                if result.is_ok() {
                    self.creator_change
                        .try_set(Some(CreatorChange { uid, hidden }));
                }
                if owner.is_live() {
                    done(result);
                }
            });
        });
    }
}
