use super::*;
use crate::picker::{Choice, Picker};
use std::num::NonZeroU64;

#[derive(Clone, Copy)]
pub(super) struct Follows {
    values: Signal<std::collections::BTreeSet<NonZeroU64>>,
    busy: Signal<Option<NonZeroU64>>,
    request: Task,
}

impl Follows {
    pub(super) fn new() -> Self {
        Self {
            values: signal(Default::default()),
            busy: signal(None),
            request: Task::new(),
        }
    }

    pub(super) fn observe(self, b: Browser) {
        let checked = stored(0usize);
        let scope = stored(None);
        let account = stored(None);
        effect(move || {
            let epoch = b.shell.identity_epoch.get();
            if account.replace(Some(epoch)) != Some(epoch) {
                self.busy.set(None);
            }
            let route = b.route.get();
            let uid = b.main_uid();
            let key = (
                epoch,
                uid,
                route.clone(),
                b.revision.get(),
                b.detail.current.with(Option::is_some),
            );
            if scope.with(|old| old.as_ref() != Some(&key)) {
                scope.replace(Some(key));
                checked.replace(0);
                self.values.set(Default::default());
            }
            self.request.cancel();
            let Some(owner) = uid else { return };
            if self.busy.get().is_some() || b.detail.current.get().is_some() {
                return;
            }
            let end = if matches!(route, Browse::Search(_)) {
                b.count.get()
            } else {
                0
            };
            let targets = match route {
                Browse::Creator(q) if !q.mine => vec![q.at.uid],
                Browse::Search(q)
                    if matches!(
                        q.category,
                        app_core::search::Category::User | app_core::search::Category::All
                    ) =>
                {
                    b.rows.with(|r| {
                        let start = checked.get().min(end);
                        r.items
                            .iter()
                            .skip(start)
                            .chain(r.related.iter().filter(|_| start == 0))
                            .filter_map(|card| match card.target {
                                Target::Creator(at) => Some(at.uid),
                                _ => None,
                            })
                            .collect()
                    })
                }
                _ => return,
            };
            if targets.is_empty() {
                return;
            }
            b.shell.load(
                self.request,
                Priority::Background,
                move |app| {
                    let client = app.space_client()?;
                    if client.uid() != Some(owner) {
                        return Err(RequestError::PermissionDenied);
                    }
                    client.followed_users(owner, &targets)
                },
                move |r| {
                    if let Ok(values) = r {
                        checked.replace(end);
                        self.values.update(|known| known.extend(values));
                    }
                },
            );
        });
    }

    pub(super) fn button(self, b: Browser, uid: NonZeroU64) -> View {
        use crate::kit::controls::{ButtonVariant, button};
        let following = move || self.values.with(|values| values.contains(&uid));
        view().flex_none().child(when(
            move || b.main_uid() != Some(uid) && b.shell.secure_storage,
            move || {
                button(
                    b.shell.ui_ctx,
                    None,
                    move || {
                        if self.busy.get() == Some(uid) {
                            "处理中"
                        } else if following() {
                            "已关注"
                        } else {
                            "＋ 关注"
                        }
                    },
                    ButtonVariant::Ghost,
                    || false,
                    move || !following(),
                    move || self.busy.get().is_none(),
                    move || {
                        b.shell.note_touch_input();
                        if b.main_uid().is_none() {
                            b.sheet
                                .set(Some(Sheet::AccountFor(app_core::accounts::Purpose::Main)));
                        } else if following() {
                            b.sheet.set(Some(Sheet::Unfollow(uid)))
                        } else {
                            self.change(b, uid, true)
                        }
                    },
                )
                .test_id(&format!("follow-{uid}"))
            },
        ))
    }

    pub(super) fn confirm(self, b: Browser, uid: NonZeroU64) -> View {
        let picker = Picker::for_shell(b.shell);
        picker.set(
            "取消关注这位 UP 主？",
            vec![
                Choice::new("取消", "", false),
                Choice::new("取消关注", "", false),
            ],
            Some(0),
        );
        let close = move || b.sheet.set(None);
        let choose = move |i| {
            close();
            if i == 1 {
                self.change(b, uid, false)
            }
        };
        on_back_press(move || {
            close();
            true
        });
        on_host_event("giligili.key", move |event| {
            if let Some(key) = event.as_str() {
                picker.key(key, close, choose)
            }
        });
        picker.view(close, choose)
    }

    fn change(self, b: Browser, uid: NonZeroU64, follow: bool) {
        use mobile_client::catalog::engagement;
        let Some(actor) = b.main_uid() else {
            return;
        };
        if self.busy.get_untracked().is_some() {
            return;
        }
        let epoch = b.shell.identity_epoch.get_untracked();
        self.busy.set(Some(uid));
        let client = b.shell.client.get();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| engagement::set_follow(app, actor, uid, follow))
                    .await;
                if b.shell.identity_epoch.try_get() != Some(epoch)
                    || self.busy.try_get() != Some(Some(uid))
                {
                    return;
                }
                self.busy.set(None);
                match result {
                    Ok(status) => {
                        self.values.update(|values| {
                            if status.following {
                                values.insert(uid);
                            } else {
                                values.remove(&uid);
                            }
                        });
                        b.following.clear();
                        if b.route.with_untracked(social::timeline) {
                            b.following.load(b.shell, true);
                        }
                        b.notify(if status.following {
                            "已关注"
                        } else {
                            "已取消关注"
                        });
                    }
                    Err(error) => b.notify(describe(&error)),
                }
            })
        });
    }
}
