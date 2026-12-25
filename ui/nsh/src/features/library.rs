//! Commit device-only changes on the ordered writer. A dismissed panel cannot
//! cancel a queued write or receive its response. The grid still sees it.
use super::*;
use app_core::VideoCard;
use mobile_client::{blocks::Scope, creator, saved};
use std::num::NonZeroU64;

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct CreatorChange {
    pub uid: NonZeroU64,
    pub hidden: bool,
    pub scope: Scope,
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
        self.change_block(
            owner,
            CreatorChange {
                uid,
                hidden: hide_name.is_some(),
                scope: Scope::Local,
            },
            hide_name,
            done,
        )
    }

    pub fn change_block(
        self,
        owner: Owner,
        change: CreatorChange,
        name: Option<String>,
        done: impl FnOnce(Result<(), RequestError>) + 'static,
    ) {
        let client = self.client.get();
        let epoch = self.identity_epoch.get_untracked();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| match name {
                        Some(name) if change.scope == Scope::Local && change.hidden => {
                            creator::hide(app, change.uid, &name)
                        }
                        _ => change.scope.set(app, change.uid, change.hidden),
                    })
                    .await;
                if matches!(change.scope, Scope::Platform(_))
                    && self.identity_epoch.try_get() != Some(epoch)
                {
                    if owner.is_live() {
                        done(Err(RequestError::Unavailable(
                            "主账号已变化，请重新打开名单。".into(),
                        )));
                    }
                    return;
                }
                if result.is_ok() {
                    self.creator_change.try_set(Some(change));
                }
                if owner.is_live() {
                    done(result);
                }
            });
        });
    }
}
