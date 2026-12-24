use super::*;
use app_core::accounts::{Identity, Purpose};
use mobile_client::{
    downloads,
    playlist::{Entries, Start},
};
use std::time::Duration;

const LIMIT: usize = 10;
fn preserve_parts(previous: &[Card], fresh: &mut [Card]) {
    let position = |item: &Card| {
        previous.iter().position(|old|matches!((&old.target,&item.target),(Target::Online(a),Target::Online(b)) if a.id==b.id && a.part==b.part))
    };
    if previous.len() == fresh.len() && fresh.iter().all(|item| position(item).is_some()) {
        fresh.sort_by_key(position);
    }
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct User {
    pub id: Option<NonZeroU64>,
    pub name: String,
    pub avatar: Option<String>,
    pub level: Option<u32>,
    pub followers: Option<u64>,
    pub following: Option<u64>,
    pub vip: bool,
    pub coins: Option<String>,
}

#[derive(Clone, Copy)]
pub(in crate::features::feed) struct State {
    pub(super) user: Signal<User>,
    pub(super) scroll: ElementRef,
    pub(super) refresh: Signal<u32>,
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
            scroll: element_ref(),
            refresh: signal(0),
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
    fn update(self, b: Browser, rail: Rail, result: Result<Vec<Card>, RequestError>) {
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
        let mut cards: Vec<_> = cards.into_iter().take(LIMIT).collect();
        let rows = self.rows[rail as usize];
        if rail == Rail::History && self.offsets.get()[rail as usize] > 0. {
            rows.with_untracked(|old| preserve_parts(old, &mut cards));
        }
        if b.shell.family == UiFamily::LargeScreen
            && let Focus::Mine(Video(current, index)) = b.focus.get_untracked()
            && current == rail
        {
            let old = rows.with_untracked(|items| items.get(index).map(|item| item.target.key()));
            let next = old.and_then(|id| cards.iter().position(|item| item.target.key() == id));
            let entry = if cards.is_empty() {
                Section(rail)
            } else {
                Video(rail, next.unwrap_or_else(|| index.min(cards.len() - 1)))
            };
            b.focus.set(Focus::Mine(entry));
            b.mine_focus.replace(Some(Focus::Mine(entry)));
        }
        rows.set(Rc::new(cards));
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
        let tasks: [Task; 7] = std::array::from_fn(|_| Task::new());
        self.reset(shell.identity_epoch.get_untracked());
        effect(move || {
            self.refresh.get();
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
            let [history, saved, offline, account, profile, later, summary] = tasks;
            let local = client.clone();
            history.start(async move {
                let result = local
                    .write(|app| catalog::history(app, "", None).map(|(_, p)| p.items))
                    .await;
                if current() {
                    self.update(b, Rail::History, result);
                }
            });
            saved.start(async move {
                let result = client
                    .write(|app| {
                        catalog::browse(app, &library::section(1), None).map(|v| v.page.items)
                    })
                    .await;
                if current() {
                    self.update(b, Rail::Saved, result);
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
                            self.update(b, Rail::Downloads, result);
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
                    if shell.family == UiFamily::LargeScreen {
                        shell.load(
                            summary,
                            Priority::Background,
                            move |app| mobile_client::mine::badges(app, mid),
                            move |result| {
                                if current()
                                    && let Ok((vip, coins)) = result
                                {
                                    self.user.update(|u| {
                                        u.vip = vip;
                                        u.coins = coins;
                                    });
                                }
                            },
                        );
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
                                self.update(b, Rail::Later, result);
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
                                user.followers = data.followers;
                                user.following = data.following;
                            });
                            if data.coins.is_empty() && !data.likes.is_empty() {
                                self.reaction.set(Rail::Likes);
                            }
                            if data.likes.is_empty() && !data.coins.is_empty() {
                                self.reaction.set(Rail::Coins);
                            }
                            self.update(b, Rail::Coins, Ok(data.coins));
                            self.update(b, Rail::Likes, Ok(data.likes));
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
        published: None,
        badge: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::links::{VideoId, VideoLink};
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};

    #[component]
    fn Profile() -> impl IntoElement {
        let state = State::new();
        state.user.set(User {
            id: Some(NonZeroU64::MIN),
            name: "特别长的名字".repeat(30),
            avatar: None,
            level: Some(5),
            ..Default::default()
        });
        view()
            .size_full()
            .child(header(state.user, true, move |entry, base, _| {
                base.test_id(&entry.id()).on_press(move || state.reset(1))
            }))
    }

    #[test]
    fn long_account_name_keeps_space_and_settings_visible_at_320dp() -> Result<(), String> {
        let mut cfg = EngineConfig::new(windowed_root::<Profile>());
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(320.),
            height: px(600.),
        };
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        assert!(ui.shows("LV5  ·  切换账号"));
        for id in [
            "id:mine-account",
            "id:mine-space",
            "id:mine-favorites",
            "id:mine-settings",
        ] {
            let cell = ui.screen().layout(id)?.ok_or(id)?;
            assert!(!cell.clipped && !cell.hidden, "{id}");
            assert!(cell.bounds.size.width.0 >= 42.);
        }
        ui.press("id:mine-account")?;
        assert!(!ui.shows("LV5  ·  切换账号") && ui.screen().id("id:mine-space").is_err());
        Ok(())
    }

    #[test]
    fn return_updates_timestamps_without_moving_a_scrolled_part() {
        let make = |part, seconds| {
            let at = Duration::from_secs(seconds);
            Card {
                target: Target::Online(VideoLink {
                    id: VideoId::Av(NonZeroU64::MIN),
                    part: std::num::NonZeroU32::new(part),
                    start: Some(at),
                }),
                title: part.to_string(),
                owner: String::new(),
                owner_id: None,
                cover: None,
                danmaku: None,
                views: None,
                badge: None,
                document: None,
                post: None,
                published: None,
                history_key: None,
                duration: Some(Duration::from_secs(600)),
                progress: Some(Progress::Elapsed(at)),
            }
        };
        let old = [make(1, 1), make(2, 3)];
        let mut updated = [make(2, 80), make(1, 1)];
        preserve_parts(&old, &mut updated);
        assert_eq!(updated[1].title, "2");
        assert_eq!(
            updated[1].progress,
            Some(Progress::Elapsed(Duration::from_secs(80)))
        );
        let mut changed = [make(3, 80), make(1, 1)];
        preserve_parts(&old, &mut changed);
        assert_eq!(changed[0].title, "3");
    }
}
