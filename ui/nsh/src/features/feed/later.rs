use super::*;
use app_core::links::{Bvid, VideoId};
use nsh_client::catalog::engagement;
use std::num::NonZeroU64;

#[derive(Clone)]
enum Membership {
    Loading,
    Guest,
    Failed,
    Ready(NonZeroU64, Rc<HashSet<Bvid>>),
}

#[derive(Clone, Copy)]
pub(super) struct Later {
    request: Task,
    refresh: Stored<bool>,
    membership: Signal<Option<(u64, Membership)>>,
    pending: Signal<HashSet<(u64, Bvid)>>,
}

impl Later {
    pub(super) fn new() -> Self {
        Self {
            request: Task::new(),
            refresh: stored(false),
            membership: signal_with(None, SignalEquals::Never),
            pending: signal(HashSet::new()),
        }
    }

    pub(super) fn invalidate(self) {
        self.request.cancel();
        self.refresh.replace(true);
        self.membership.set(None);
    }

    fn load(self, b: Browser) {
        let shell = b.shell;
        let epoch = shell.identity_epoch.get();
        if self
            .membership
            .with(|state| matches!(state, Some((e, _)) if *e == epoch))
        {
            return;
        }
        self.membership.set(Some((epoch, Membership::Loading)));
        let client = shell.client.get();
        let refresh = self.refresh.replace(false);
        self.request.start(async move {
            if !refresh && shell.family == UiFamily::Phone {
                timer(std::time::Duration::from_millis(450)).await;
            }
            let page = client
                .read(Priority::Background, move |app| {
                    nsh_client::library::watch_later_index(app, refresh)
                })
                .await;
            if shell.identity_epoch.get_untracked() != epoch {
                return;
            }
            let result = match page {
                Ok((uid, ids)) => Membership::Ready(uid, Rc::new(ids)),
                Err(error) if error.needs_sign_in() => Membership::Guest,
                Err(error) => {
                    log::warn!("watch later: {}", error.diagnostic());
                    Membership::Failed
                }
            };
            self.membership.set(Some((epoch, result)));
        });
    }

    fn toggle(self, b: Browser, id: VideoId, key: Bvid) {
        let shell = b.shell;
        let epoch = shell.identity_epoch.get_untracked();
        let Some((loaded, state)) = self.membership.get_untracked() else {
            return;
        };
        if loaded != epoch {
            return;
        }
        let (uid, remove) = match state {
            Membership::Loading => return,
            Membership::Guest => return b.sheet.set(Some(Sheet::Account)),
            Membership::Failed => {
                b.notify("正在重新读取稍后再看");
                return self.invalidate();
            }
            Membership::Ready(uid, saved) => (uid, saved.contains(&key)),
        };
        let operation = (epoch, key.clone());
        if self
            .pending
            .with_untracked(|keys| keys.contains(&operation))
        {
            return;
        }
        self.pending.update(|keys| {
            keys.insert(operation.clone());
        });
        let client = shell.client.get();
        shell.owner.run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| {
                        if remove {
                            engagement::remove_watch_later(app, &id, uid)
                        } else {
                            engagement::add_watch_later(app, &id, uid)
                        }
                    })
                    .await;
                self.pending.update(|keys| {
                    keys.remove(&operation);
                });
                if shell.identity_epoch.get_untracked() != epoch {
                    return;
                }
                match result {
                    Ok(()) => {
                        let current = self.membership.get_untracked();
                        if remove {
                            b.watch_later_removed_video(&key);
                        } else {
                            b.watch_later_changed();
                        }
                        if let Some((_, Membership::Ready(_, mut ids))) = current {
                            if remove {
                                Rc::make_mut(&mut ids).remove(&key);
                            } else {
                                Rc::make_mut(&mut ids).insert(key);
                            }
                            self.membership
                                .set(Some((epoch, Membership::Ready(uid, ids))));
                        }
                    }
                    Err(error) if error.needs_sign_in() => b.sheet.set(Some(Sheet::Account)),
                    Err(error) => b.notify(describe(&error)),
                }
            });
        });
    }

    pub(super) fn saved(self, epoch: u64, key: &Bvid) -> bool {
        self.membership.with(|state| {
            matches!(state, Some((loaded, Membership::Ready(_, ids))) if *loaded == epoch && ids.contains(key))
        })
    }

    pub(super) fn button(
        self,
        b: Browser,
        active_index: Option<usize>,
        video: &VideoId,
    ) -> Option<View> {
        if !b.shell.caps.secure_storage {
            return None;
        }
        let key = stored(video.bvid()?.into_owned());
        let saved = move || key.with(|id| self.saved(b.shell.identity_epoch.get(), id));
        let busy = move || {
            self.membership
                .with(|state| matches!(state, None | Some((_, Membership::Loading))))
                || self
                    .pending
                    .with(|keys| keys.contains(&(b.shell.identity_epoch.get(), key.get())))
        };
        let Some(index) = active_index else {
            return Some(ui_nsh_widgets::VideoCard::watch_later_button(
                ui_model::design::WATCH_LATER_BG_ALPHA,
                saved,
                busy,
                || {},
            ));
        };
        let video = video.clone();
        effect(move || self.load(b));
        Some(ui_nsh_widgets::VideoCard::watch_later_button(
            ui_model::design::WATCH_LATER_BG_ALPHA,
            saved,
            busy,
            move || {
                b.shell.note_touch_input();
                b.focus.set(Focus::Card(index));
                self.toggle(b, video.clone(), key.get());
            },
        ))
    }
}
