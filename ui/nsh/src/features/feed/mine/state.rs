use super::*;
use crate::kit::{navigation::RailProfile, reveal::CoverReveal};
use app_core::snapshots::SnapshotLoad;
use mobile_client::playlist::{Entries, Start};

const LIMIT: usize = 10;

pub(super) fn reveal_row(rail: Rail) -> usize {
    match rail {
        Rail::History => 0,
        Rail::Later => 1,
        Rail::Coins | Rail::Likes => 2,
        Rail::Downloads => 3,
    }
}

fn cover_url(card: &Card) -> Option<String> {
    if matches!(card.target, Target::Offline(_)) {
        card.cover.clone()
    } else {
        catalog::thumbnail(card.cover.as_deref(), 480)
    }
}

fn prefetch_ordered(rows: &[&[Card]], visible_cols: usize) {
    let visible = visible_cols.max(1);
    for row in rows {
        for card in row.iter().take(visible) {
            if let Some(url) = cover_url(card) {
                drop(prefetch_image(url));
            }
        }
    }
    for row in rows {
        for card in row.iter().skip(visible) {
            if let Some(url) = cover_url(card) {
                drop(prefetch_image(url));
            }
        }
    }
}
fn preserve_parts(previous: &[Card], fresh: &mut [Card]) {
    let position = |item: &Card| {
        previous.iter().position(|old|matches!((&old.target,&item.target),(Target::Online(a),Target::Online(b)) if a.id==b.id && a.part==b.part))
    };
    if previous.len() == fresh.len() && fresh.iter().all(|item| position(item).is_some()) {
        fresh.sort_by_key(position);
    }
}

use ui_nsh_widgets::mine::{Preview, User};

fn apply(user: &mut User, badges: mobile_client::mine::Badges) {
    if badges.avatar.is_some() {
        user.avatar = badges.avatar;
    }
    if let Some(level) = badges.level {
        user.level = crate::kit::user_level(level);
    }
    user.vip = badges.vip;
    user.coins = badges.coins;
    user.bcoins = badges.bcoins;
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RailStatus {
    Loading,
    Ready,
    Notice(&'static str),
    Failed,
    SignIn,
}

#[derive(Clone, Copy)]
pub(in crate::features::feed) struct State {
    pub(in crate::features::feed) user: Signal<User>,
    pub(super) preview: Signal<Preview>,
    pub(super) scroll: ElementRef,
    pub(super) refresh: Signal<u32>,
    pub(super) pending: Signal<u8>,
    pub(super) reaction: Signal<Rail>,
    pub(super) offsets: Stored<[f32; 6]>,
    pub(super) rows: [Signal<Rc<Vec<Card>>>; 5],
    pub(super) status: [Signal<RailStatus>; 5],
    pub(super) reveal: CoverReveal,
    epoch: Stored<u64>,
    queue: Task,
}

impl State {
    pub(in crate::features::feed) fn new() -> Self {
        Self {
            user: signal(User::default()),
            preview: signal(Preview::default()),
            scroll: element_ref(),
            refresh: signal(0),
            pending: signal(0),
            reaction: signal(Rail::Coins),
            offsets: stored([0.; 6]),
            rows: std::array::from_fn(|_| signal_with(Rc::default(), SignalEquals::Never)),
            status: std::array::from_fn(|_| signal(RailStatus::Loading)),
            reveal: CoverReveal::new(4),
            epoch: stored(0),
            queue: Task::new(),
        }
    }
    fn reset(self, epoch: u64) {
        if self.epoch.replace(epoch) != epoch {
            self.user.set(User::default());
            self.preview.set(Preview::default());
            self.offsets.replace([0.; 6]);
            self.reaction.set(Rail::Coins);
            self.reveal.reset();
            for rows in self.rows {
                rows.set(Rc::default());
            }
            for status in self.status {
                status.set(RailStatus::Loading);
            }
        }
    }
    fn update(self, b: Browser, rail: Rail, result: Result<Vec<Card>, RequestError>) {
        let status = self.status[rail as usize];
        let cards = match result {
            Ok(cards) => {
                status.set(RailStatus::Ready);
                cards
            }
            Err(err) => {
                log::warn!("mine {rail:?}: {}", err.diagnostic());
                if !err.needs_sign_in() {
                    status.set(RailStatus::Failed);
                    if self.rows[rail as usize].with_untracked(|items| items.is_empty()) {
                        self.reveal.set_row_empty(reveal_row(rail));
                    }
                    return;
                }
                status.set(RailStatus::SignIn);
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
        let empty = cards.is_empty();
        rows.set(Rc::new(cards));
        if empty {
            self.reveal.set_row_empty(reveal_row(rail));
        }
    }
    pub(in crate::features::feed) fn has_later(self, predicate: impl Fn(&Card) -> bool) -> bool {
        self.rows[Rail::Later as usize].with_untracked(|items| items.iter().any(predicate))
    }

    pub(in crate::features::feed) fn remove_later(self, remove: impl Fn(&Card) -> bool) {
        let rows = self.rows[Rail::Later as usize];
        let updated = rows.with_untracked(|items| {
            items.iter().any(&remove).then(|| {
                items
                    .iter()
                    .filter(|card| !remove(card))
                    .cloned()
                    .collect::<Vec<_>>()
            })
        });
        if let Some(items) = updated {
            rows.set(Rc::new(items));
        }
    }

    pub(super) fn shelf_action(self, tv: bool, rail: Rail) -> Option<Entry> {
        if !tv {
            return None;
        }
        match rail {
            Rail::History if self.user.with(|u| u.id.is_some()) => Some(Cloud),
            Rail::Later => self.rows[rail as usize].with(|cards| {
                cards
                    .iter()
                    .filter(|c| matches!(c.target, Target::Online(_)))
                    .nth(1)
                    .map(|_| PlayLater)
            }),
            _ => None,
        }
    }

    pub(super) fn play_later(self, b: Browser) {
        let entries = self.rows[Rail::Later as usize]
            .with_untracked(|cards| Entries::capture(cards.iter(), None));
        let epoch = self.epoch.get();
        b.shell.load(
            self.queue,
            Priority::Interactive,
            move |app| entries.start(app, Start::First, false, false),
            move |result| {
                if b.shell.identity_epoch.get_untracked() != epoch
                    || b.covered()
                    || b.route.get_untracked() != Browse::Mine
                {
                    return;
                }
                match result {
                    Ok(mut queue) => {
                        queue.watch_later = true;
                        b.detail.start_queue(queue);
                    }
                    Err(err) => b.notify(describe(&err)),
                }
            },
        );
    }

    pub(in crate::features::feed) fn rail_profile(self) -> Memo<Option<RailProfile>> {
        computed(move || {
            self.user.with(|u| {
                u.id.map(|_| RailProfile {
                    name: u.name.clone(),
                    avatar: u.avatar.clone(),
                })
            })
        })
    }

    pub(in crate::features::feed) fn observe_account(self, shell: Shell) {
        let account = Task::new();
        let summary = Task::new();
        let last_refresh = stored(self.refresh.get_untracked());
        effect(move || {
            let epoch = shell.identity_epoch.get();
            let refresh = self.refresh.get();
            account.cancel();
            summary.cancel();
            self.reset(epoch);
            if !shell.secure_storage || lifecycle() == Lifecycle::Background {
                return;
            }
            let forced = last_refresh.replace(refresh) != refresh;
            let current = move || shell.identity_epoch.get_untracked() == epoch;
            shell.load_local(
                account,
                move |app| mobile_client::mine::main_account(app, true),
                move |result| {
                    if !current() {
                        return;
                    }
                    let account = match result {
                        Ok(Some(account)) => account,
                        other => {
                            self.status[Rail::Later as usize].set(if other.is_err() {
                                RailStatus::Failed
                            } else {
                                RailStatus::SignIn
                            });
                            self.user.set(User {
                                name: if other.is_err() {
                                    "账号暂不可用"
                                } else {
                                    "登录"
                                }
                                .into(),
                                ..Default::default()
                            });
                            return;
                        }
                    };
                    let mid = account.mid;
                    if self.user.with_untracked(|user| user.id) != Some(mid) {
                        let mut user = User {
                            id: Some(mid),
                            name: account.name,
                            ..Default::default()
                        };
                        apply(&mut user, account.badges);
                        self.user.set(user);
                    } else if let Some(level) = account.badges.level {
                        self.user.update(|u| {
                            u.level = u.level.or_else(|| crate::kit::user_level(level));
                        });
                    }
                    if account.refresh || forced {
                        shell.load(
                            summary,
                            Priority::Background,
                            move |app| mobile_client::mine::badges(app, mid),
                            move |result| {
                                if current()
                                    && let Ok(data) = result
                                {
                                    self.user.update(|u| apply(u, data));
                                }
                            },
                        );
                    }
                },
            );
        });
    }

    fn apply_summary(self, b: Browser, data: mobile_client::mine::Summary) {
        self.user.update(|user| {
            if !data.name.trim().is_empty() {
                user.name = data.name;
            }
            if data.avatar.is_some() {
                user.avatar = data.avatar;
            }
            if data.level.is_some() {
                user.level = data.level.and_then(crate::kit::user_level);
            }
            if data.followers.is_some() {
                user.followers = data.followers;
            }
            if data.following.is_some() {
                user.following = data.following;
            }
        });
        if data.coins.is_empty() && !data.likes.is_empty() {
            self.reaction.set(Rail::Likes);
        }
        if data.likes.is_empty() && !data.coins.is_empty() {
            self.reaction.set(Rail::Coins);
        }
        let reaction_empty = data.coins.is_empty() && data.likes.is_empty();
        self.update(b, Rail::Coins, Ok(data.coins));
        self.update(b, Rail::Likes, Ok(data.likes));
        if reaction_empty {
            self.reveal.set_row_empty(reveal_row(Rail::Coins));
        }
    }

    pub(super) fn observe(self, b: Browser) {
        let shell = b.shell;
        let open = Task::new();
        let history = Task::new();
        let later = Task::new();
        let profile = Task::new();
        let folders = Task::new();
        let following = Task::new();
        let identity = computed(move || {
            self.user.with(|u| {
                (
                    u.id,
                    !shell.secure_storage || u.id.is_some() || !u.name.is_empty(),
                )
            })
        });
        let last_refresh = stored(self.refresh.get_untracked());
        effect(move || {
            let refresh = self.refresh.get();
            let epoch = shell.identity_epoch.get();
            let (mid, account_ready) = identity.get();
            open.cancel();
            history.cancel();
            later.cancel();
            profile.cancel();
            folders.cancel();
            following.cancel();
            self.queue.cancel();
            self.pending.set(0);
            if b.covered() || lifecycle() == Lifecycle::Background || !account_ready {
                return;
            }
            let forced = last_refresh.replace(refresh) != refresh;
            let mode = if forced {
                SnapshotLoad::Refresh
            } else {
                SnapshotLoad::Open
            };
            self.reveal.reset_viewport();
            let current = move || {
                shell.identity_epoch.get_untracked() == epoch
                    && self.user.with_untracked(|u| u.id) == mid
            };
            let client = shell.client.get();
            let offline = shell.offline;
            let route = Browser::initial_history(shell);
            let unfinished_only = !shell.tv;
            let visible_cols = if shell.family == UiFamily::LargeScreen {
                5
            } else {
                3
            };

            let mark_loading = |rail: Rail| {
                let status = self.status[rail as usize];
                if !matches!(
                    status.get_untracked(),
                    RailStatus::Ready | RailStatus::Notice(_)
                ) {
                    status.set(RailStatus::Loading);
                }
                if self.rows[rail as usize].with_untracked(|items| items.is_empty()) {
                    self.reveal.set_row_loading(reveal_row(rail), true);
                }
            };
            mark_loading(Rail::History);
            if mid.is_some() {
                mark_loading(Rail::Later);
                mark_loading(self.reaction.get_untracked());
            } else {
                self.reveal.set_row_empty(reveal_row(Rail::Later));
                self.reveal.set_row_empty(reveal_row(Rail::Coins));
            }
            if offline {
                mark_loading(Rail::Downloads);
            } else {
                self.reveal.set_row_empty(reveal_row(Rail::Downloads));
            }

            self.pending.set(1);
            let done = move || self.pending.update(|n| *n = n.saturating_sub(1));
            let open_route = route.clone();
            let open_client = client.clone();
            open.start(async move {
                if matches!(
                    &open_route,
                    Browse::Library(
                        mobile_client::library::Query::History { merged: true, .. },
                        _
                    )
                ) {
                    let _ = open_client.write(|_| Ok(())).await;
                }
                let downloads_client = open_client.clone();
                let opened = open_client
                    .read_local(move |app| {
                        let downloads = offline.then(|| downloads_client.downloads()).flatten();
                        Ok(mobile_client::mine::open_cached(
                            app,
                            mid,
                            &open_route,
                            unfinished_only,
                            downloads.as_ref(),
                            mode,
                        ))
                    })
                    .await;
                if !current() {
                    return;
                }
                let Ok(opening) = opened else {
                    done();
                    return;
                };

                let mut prefetch_sets: Vec<Vec<Card>> = Vec::with_capacity(4);

                let history_cached = opening.history.data.is_some();
                if let Some(preview) = opening.history.data {
                    prefetch_sets.push(preview.items.clone());
                    let warning = preview.warning;
                    self.update(b, Rail::History, Ok(preview.items));
                    if let Some(message) = warning {
                        self.status[Rail::History as usize].set(RailStatus::Notice(message));
                    }
                }

                let later_cached = opening.later.data.is_some();
                if let Some(cards) = opening.later.data {
                    prefetch_sets.push(cards.clone());
                    self.update(b, Rail::Later, Ok(cards));
                }

                let profile_cached = opening.profile.data.is_some();
                if let Some(summary) = opening.profile.data {
                    let reaction_cards = if self.reaction.get_untracked() == Rail::Likes
                        && !summary.likes.is_empty()
                    {
                        summary.likes.clone()
                    } else if !summary.coins.is_empty() {
                        summary.coins.clone()
                    } else {
                        summary.likes.clone()
                    };
                    prefetch_sets.push(reaction_cards);
                    self.apply_summary(b, summary);
                }

                if let Some(result) = opening.downloads {
                    if let Ok(ref cards) = result {
                        prefetch_sets.push(cards.clone());
                    }
                    self.update(b, Rail::Downloads, result);
                } else if offline {
                    self.status[Rail::Downloads as usize].set(RailStatus::Failed);
                    self.reveal.set_row_empty(reveal_row(Rail::Downloads));
                }

                if let Some(items) = opening.folders.data {
                    self.preview.update(|preview| preview.folders = items);
                }
                if let Some(items) = opening.following.data {
                    self.preview.update(|preview| preview.following = items);
                }

                if !prefetch_sets.is_empty() {
                    let refs: Vec<&[Card]> = prefetch_sets.iter().map(Vec::as_slice).collect();
                    prefetch_ordered(&refs, visible_cols);
                }

                let extra = u8::from(opening.history.refresh)
                    + u8::from(mid.is_some() && opening.later.refresh)
                    + u8::from(mid.is_some() && opening.profile.refresh);
                if extra > 0 {
                    self.pending.update(|n| *n = n.saturating_add(extra));
                }
                done();

                if opening.history.refresh {
                    let history_status = self.status[Rail::History as usize];
                    let client = client.clone();
                    let route = route.clone();
                    history.start(async move {
                        let result = mobile_client::mine::history_preview_with_mode(
                            &client,
                            route,
                            unfinished_only,
                            SnapshotLoad::Refresh,
                        )
                        .await;
                        if current() {
                            if let Ok(ref preview) = result {
                                prefetch_ordered(&[preview.items.as_slice()], visible_cols);
                            }
                            let warning = result.as_ref().ok().and_then(|preview| preview.warning);
                            self.update(b, Rail::History, result.map(|preview| preview.items));
                            if let Some(message) = warning {
                                history_status.set(RailStatus::Notice(message));
                            }
                            done();
                        }
                    });
                }

                let Some(mid) = mid else {
                    return;
                };

                if opening.later.refresh {
                    let priority = if later_cached {
                        Priority::Background
                    } else {
                        Priority::Interactive
                    };
                    shell.load(
                        later,
                        priority,
                        move |app| {
                            mobile_client::mine::watch_later(app, mid, SnapshotLoad::Refresh)
                        },
                        move |result| {
                            if current() {
                                if let Ok(ref cards) = result {
                                    prefetch_ordered(&[cards.as_slice()], visible_cols);
                                }
                                self.update(b, Rail::Later, result);
                                done();
                            }
                        },
                    );
                }

                if opening.profile.refresh {
                    let priority = if profile_cached {
                        Priority::Background
                    } else {
                        Priority::Interactive
                    };
                    shell.load(
                        profile,
                        priority,
                        move |app| mobile_client::mine::profile(app, mid),
                        move |result| {
                            if !current() {
                                return;
                            }
                            match result {
                                Ok(data) => {
                                    let active = if self.reaction.get_untracked() == Rail::Likes
                                        && !data.likes.is_empty()
                                    {
                                        data.likes.as_slice()
                                    } else if !data.coins.is_empty() {
                                        data.coins.as_slice()
                                    } else {
                                        data.likes.as_slice()
                                    };
                                    prefetch_ordered(&[active], visible_cols);
                                    self.apply_summary(b, data);
                                }
                                Err(err) => {
                                    log::warn!("mine profile: {}", err.diagnostic());
                                    if !profile_cached {
                                        let next = if err.needs_sign_in() {
                                            RailStatus::SignIn
                                        } else {
                                            RailStatus::Failed
                                        };
                                        self.status[Rail::Coins as usize].set(next);
                                        self.status[Rail::Likes as usize].set(next);
                                        self.reveal.set_row_empty(reveal_row(Rail::Coins));
                                    }
                                }
                            }
                            done();
                        },
                    );
                }

                if opening.folders.refresh {
                    shell.load(
                        folders,
                        Priority::Background,
                        move |app| mobile_client::mine::folders(app, mid),
                        move |result| {
                            if current()
                                && let Ok(items) = result
                            {
                                self.preview.update(|preview| preview.folders = items);
                            }
                        },
                    );
                }

                if opening.following.refresh {
                    shell.load(
                        following,
                        Priority::Background,
                        move |app| mobile_client::mine::following(app, mid),
                        move |result| {
                            if current()
                                && let Ok(items) = result
                            {
                                self.preview.update(|preview| preview.following = items);
                            }
                        },
                    );
                }
                let _ = history_cached;
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::links::{VideoId, VideoLink};
    use app_core::list::Progress;
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use std::time::Duration;

    #[component]
    fn Profile() -> impl IntoElement {
        let state = State::new();
        state.user.set(User {
            id: Some(NonZeroU64::MIN),
            name: "特别长的名字".repeat(30),
            avatar: None,
            level: crate::kit::user_level(app_core::space::UserLevel::Senior),
            ..Default::default()
        });
        view().size_full().child(header(
            state.user,
            computed(|| 1),
            true,
            move |entry, base, _| base.test_id(&entry.id()).on_press(move || state.reset(1)),
        ))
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
        assert!(ui.shows("切换账号"));
        let badge = ui
            .screen()
            .layout("label:LV6 硬核会员")?
            .ok_or("硬核会员")?;
        assert!(!badge.clipped && !badge.hidden);
        for id in [
            "id:mine-account",
            "id:mine-space",
            "id:mine-favorites",
            "id:mine-messages",
            "id:mine-settings",
        ] {
            let cell = ui.screen().layout(id)?.ok_or(id)?;
            assert!(!cell.clipped && !cell.hidden, "{id}");
            assert!(cell.bounds.size.width.0 >= 42.);
        }
        ui.press("id:mine-account")?;
        assert!(!ui.shows("切换账号"));
        assert!(ui.screen().id("label:LV6 硬核会员").is_err());
        assert!(ui.screen().id("id:mine-space").is_err());
        Ok(())
    }

    fn make(part: u32, seconds: u64) -> Card {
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
            viewed_at: None,
            history_key: None,
            duration: Some(Duration::from_secs(600)),
            progress: Some(Progress::Elapsed(at)),
        }
    }

    #[component]
    fn ShelfActions() -> impl IntoElement {
        let state = State::new();
        state.user.update(|user| user.id = Some(NonZeroU64::MIN));
        state.rows[Rail::Later as usize].set(Rc::new(vec![make(1, 1), make(2, 1)]));
        view().size_full().children([false, true].map(|tv| {
            view().children([Rail::History, Rail::Later].into_iter().filter_map(|rail| {
                state.shelf_action(tv, rail).map(|entry| {
                    view()
                        .size(px(36.))
                        .test_id(&format!("{tv}-{}", entry.id()))
                })
            }))
        }))
    }

    #[test]
    fn signed_in_previews_only_offer_cloud_and_play_all_on_tv() -> Result<(), String> {
        let mut ui = Headless::start(EngineConfig::new(windowed_root::<ShelfActions>()))
            .map_err(|e| e.to_string())?;
        ui.first_render()?;
        for id in ["mine-cloud", "mine-play-later"] {
            assert!(ui.screen().id(&format!("id:false-{id}")).is_err());
            ui.screen().id(&format!("id:true-{id}"))?;
        }
        Ok(())
    }

    #[test]
    fn return_updates_timestamps_without_moving_a_scrolled_part() {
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
