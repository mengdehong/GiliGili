use super::*;
use app_core::accounts::{Identity, Purpose};
use mobile_client::{
    downloads,
    playlist::{Entries, Start},
};
use std::time::Duration;

const LIMIT: usize = 10;

#[derive(Clone, Default, PartialEq)]
pub(super) struct User {
    pub id: Option<NonZeroU64>,
    pub name: String,
    pub avatar: Option<String>,
    pub level: Option<u32>,
}

#[derive(Clone, Copy)]
pub(in crate::features::feed) struct State {
    pub(super) user: Signal<User>,
    pub(super) reaction: Signal<Rail>,
    pub(super) offsets: Stored<[f32; 7]>,
    pub(super) rows: [Signal<Rc<Vec<Card>>>; 6],
    pub(super) failed: [Signal<bool>; 6],
    epoch: Stored<u64>,
    queue: Task,
}

impl State {
    pub(in crate::features::feed) fn new() -> Self {
        Self {
            user: signal(User::default()),
            reaction: signal(Rail::Coins),
            offsets: stored([0.; 7]),
            rows: std::array::from_fn(|_| signal_with(Rc::default(), SignalEquals::Never)),
            failed: std::array::from_fn(|_| signal(false)),
            epoch: stored(0),
            queue: Task::new(),
        }
    }
    fn reset(self, epoch: u64) {
        if self.epoch.replace(epoch) != epoch {
            self.user.set(User::default());
            self.offsets.replace([0.; 7]);
            self.reaction.set(Rail::Coins);
            for rows in self.rows {
                rows.set(Rc::default());
            }
            for failed in self.failed {
                failed.set(false);
            }
        }
    }
    fn update(self, rail: Rail, result: Result<Vec<Card>, RequestError>) {
        self.failed[rail as usize].set(result.is_err());
        let cards = match result {
            Ok(cards) => cards,
            Err(err) => {
                log::warn!("mine {rail:?}: {}", err.diagnostic());
                if !err.needs_sign_in() {
                    return;
                }
                Vec::new()
            }
        };
        let cards = cards.into_iter().take(LIMIT).collect();
        self.rows[rail as usize].set(Rc::new(cards));
    }
    pub(super) fn playable(self) -> bool {
        self.rows[Rail::Later as usize].with(|cards| {
            cards
                .iter()
                .filter(|c| matches!(c.target, Target::Online(_)))
                .nth(1)
                .is_some()
        })
    }
    pub(super) fn play_later(self, b: Browser) {
        let entries = self.rows[Rail::Later as usize]
            .with_untracked(|cards| Entries::capture(cards.iter(), None));
        let epoch = self.epoch.get();
        b.shell.load(
            self.queue,
            Priority::Interactive,
            move |app| entries.start(app, Start::First, false),
            move |result| {
                if b.shell.identity_epoch.get_untracked() != epoch
                    || b.covered()
                    || b.route.get_untracked() != Browse::Mine
                {
                    return;
                }
                match result {
                    Ok(queue) => b.detail.start_queue(queue),
                    Err(err) => b.notify(describe(&err)),
                }
            },
        );
    }

    pub(super) fn observe(self, b: Browser) {
        let shell = b.shell;
        let tasks: [Task; 6] = std::array::from_fn(|_| Task::new());
        self.reset(shell.identity_epoch.get_untracked());
        effect(move || {
            let epoch = shell.identity_epoch.get();
            for task in tasks {
                task.cancel();
            }
            self.queue.cancel();
            self.reset(epoch);
            if b.covered() || lifecycle() == Lifecycle::Background {
                return;
            }
            let current = move || shell.identity_epoch.get_untracked() == epoch;
            let client = shell.client.get();
            let [history, saved, offline, account, profile, later] = tasks;
            let local = client.clone();
            history.start(async move {
                let result = local
                    .write(|app| catalog::history(app, "", None).map(|(_, p)| p.items))
                    .await;
                if current() {
                    self.update(Rail::History, result);
                }
            });
            saved.start(async move {
                let result = client
                    .write(|app| {
                        catalog::browse(app, &library::section(1), None).map(|v| v.page.items)
                    })
                    .await;
                if current() {
                    self.update(Rail::Saved, result);
                }
            });
            if shell.offline
                && let Some(downloads) = shell.client.get().downloads()
            {
                shell.load(
                    offline,
                    Priority::Interactive,
                    move |_| {
                        downloads.snapshot("").map(|snapshot| {
                            snapshot
                                .rows
                                .into_iter()
                                .filter_map(offline_card)
                                .take(LIMIT)
                                .collect()
                        })
                    },
                    move |result| {
                        if current() {
                            self.update(Rail::Downloads, result);
                        }
                    },
                );
            }
            if !shell.secure_storage {
                return;
            }
            shell.load(
                account,
                Priority::Interactive,
                |app| {
                    mobile_client::account::snapshot(app)
                        .map_err(|_| RequestError::Retryable("读取账号失败".into()))
                },
                move |result| {
                    if !current() {
                        return;
                    }
                    let Ok(accounts) = result else {
                        self.user.set(User {
                            name: "账号暂不可用".into(),
                            ..Default::default()
                        });
                        return;
                    };
                    let Identity::Saved(mid) = accounts.selected[Purpose::Main.index()].1 else {
                        self.user.set(User {
                            name: "登录".into(),
                            ..Default::default()
                        });
                        return;
                    };
                    if self.user.with_untracked(|user| user.id) != Some(mid) {
                        self.user.set(User {
                            id: Some(mid),
                            name: accounts
                                .accounts
                                .into_iter()
                                .find(|a| a.mid == mid)
                                .map(|a| a.name)
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or_else(|| format!("UID {mid}")),
                            ..Default::default()
                        });
                    }
                    shell.load(
                        later,
                        Priority::Interactive,
                        move |app| {
                            let loaded = catalog::browse(app, &library::section(2), None)?;
                            if loaded.identity != Some(Identity::Saved(mid)) {
                                return Err(RequestError::Unavailable("主账号已变更".into()));
                            }
                            Ok(loaded.page.items)
                        },
                        move |result| {
                            if current() {
                                self.update(Rail::Later, result);
                            }
                        },
                    );
                    shell.load(
                        profile,
                        Priority::Background,
                        move |app| mobile_client::mine::profile(app, mid),
                        move |result| {
                            if !current() {
                                return;
                            }
                            let Ok(data) = result else { return };
                            self.user.update(|user| {
                                if !data.name.trim().is_empty() {
                                    user.name = data.name;
                                }
                                user.avatar = data.avatar;
                                user.level = data.level;
                            });
                            if data.coins.is_empty() && !data.likes.is_empty() {
                                self.reaction.set(Rail::Likes);
                            }
                            if data.likes.is_empty() && !data.coins.is_empty() {
                                self.reaction.set(Rail::Coins);
                            }
                            self.update(Rail::Coins, Ok(data.coins));
                            self.update(Rail::Likes, Ok(data.likes));
                        },
                    );
                },
            );
        });
    }
}

fn offline_card(row: downloads::Row) -> Option<Card> {
    if row.state != downloads::State::Complete {
        return None;
    }
    Some(Card {
        target: Target::Offline(row.key),
        title: row.title,
        owner: row
            .quality
            .map(|q| q.label().to_owned())
            .unwrap_or_default(),
        owner_id: None,
        danmaku: None,
        cover: row.cover.map(|c| c.uri().to_owned()),
        duration: (row.duration_ms > 0).then(|| Duration::from_millis(row.duration_ms)),
        progress: (row.position_ms > 0)
            .then(|| Progress::Elapsed(Duration::from_millis(row.position_ms))),
        history_key: None,
        views: None,
        document: None,
        post: None,
        badge: None,
    })
}
