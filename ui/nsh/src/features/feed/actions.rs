//! Pin the selected upload for the life of its menu. Read local state once
//! and do not start video, author or playlist requests until an action is picked.
use super::*;
use crate::picker::{Choice, Picker};
use app_core::VideoCard;
use mobile_client::{catalog::engagement, saved};
use std::num::NonZeroU64;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Author,
    Save,
    Hide,
    Queue,
    WithoutProgress,
    Listen,
    Retry,
    Later(NonZeroU64),
    Login,
    Cancel,
    Confirm,
}

#[derive(Clone, Copy)]
struct Menu {
    owner: Owner,
    browser: Browser,
    picker: Picker,
    card: Stored<VideoCard>,
    source: Stored<Rc<Card>>,
    request: Task,
    options: Stored<Vec<Action>>,
    state: Stored<Option<saved::State>>,
    confirm: Stored<Option<(Action, usize)>>,
    busy: Stored<bool>,
    later: Stored<Option<Action>>,
    epoch: u64,
}

impl Browser {
    pub(super) fn options(self, i: usize) {
        if self.favorites.toggle(self, i) {
            return;
        }
        if self
            .route
            .with_untracked(|r| matches!(r, Browse::History(_)))
        {
            self.ask_remove(i);
        } else if self.rows.with(|r| {
            r.items
                .get(i)
                .is_some_and(|c| matches!(c.target, Target::Online(_)))
        }) {
            self.focus.set(Focus::Card(i));
            self.sheet.set(Some(Sheet::Card(i)));
        }
    }

    pub(super) fn notify(self, message: impl Into<String>) {
        self.banner.set(Some(message.into()));
        self.banner_timeout.start(async move {
            timer(std::time::Duration::from_secs(2)).await;
            self.banner.set(None);
        });
    }
}

pub(super) fn page(b: Browser, index: usize) -> View {
    let item = b.rows.with(|r| r.items.get(index).cloned());
    let Some((source, card)) = item.and_then(|c| Some((c.clone(), c.preview()?))) else {
        return playlist::page(b, Some(index));
    };
    card_menu(b, source, card)
}

pub(super) fn card_menu(b: Browser, source: Rc<Card>, card: VideoCard) -> View {
    let panel = Menu {
        owner: Owner::current(),
        browser: b,
        picker: Picker::for_shell(b.shell),
        card: stored(card),
        source: stored(source),
        options: stored(Vec::new()),
        state: stored(None),
        confirm: stored(None),
        request: Task::new(),
        busy: stored(false),
        later: stored(None),
        epoch: b.shell.identity_epoch.get_untracked(),
    };
    panel.load(0);
    on_back_press(move || {
        panel.back();
        true
    });
    on_host_event("giligili.key", move |e| {
        if let Some(key) = e.as_str() {
            b.shell.note_key_event(key);
            panel.picker.key(key, || panel.back(), |i| panel.select(i));
        }
    });
    panel
        .picker
        .view(move || panel.back(), move |i| panel.select(i))
        .test_id("card-actions")
}

impl Menu {
    fn set(self, title: impl Into<String>, rows: Vec<(Action, Choice)>, focus: usize) {
        let (actions, entries) = rows.into_iter().unzip();
        self.options.replace(actions);
        self.picker.set(title, entries, Some(focus));
    }

    fn load(self, focus: usize) {
        self.busy.replace(true);
        let id = self.card.with(|card| card.bvid.clone());
        self.picker.set(
            "视频操作",
            vec![Choice::new("正在读取本机片单…", "", false)],
            None,
        );
        let shell = self.browser.shell;
        let offer = shell.family == UiFamily::LargeScreen
            && shell.secure_storage
            && !self.browser.route.with_untracked(|r| {
                matches!(
                    r,
                    Browse::Library(mobile_client::library::Query::WatchLater { .. }, _)
                )
            });
        shell.load(
            self.request,
            Priority::Interactive,
            move |app| {
                Ok((
                    saved::state(&id).ok(),
                    offer.then(|| engagement::interaction_account(app)),
                ))
            },
            move |result| {
                let (saved, later) = result.unwrap_or_default();
                self.state.replace(saved);
                self.later.replace(later.map(|user| match user {
                    Ok(uid) => Action::Later(uid),
                    Err(RequestError::SignIn(_)) => Action::Login,
                    Err(_) => Action::Retry,
                }));
                self.busy.replace(false);
                self.show(focus);
            },
        );
    }

    fn show(self, focus: usize) {
        let mut rows = Vec::new();
        let present = self.state.get().map(|s| s.present);
        rows.push(match present {
            Some(true) => (Action::Save, Choice::new("从本机片单移除", "", true)),
            Some(false) => (Action::Save, Choice::new("加入本机片单", "", false)),
            None => (
                Action::Retry,
                Choice::new("重试读取片单", "读取失败", false),
            ),
        });
        let card = self.card.get();
        if card.owner_id.is_some() {
            rows.push((
                Action::Author,
                Choice::new("进入 UP 主空间", card.owner, false),
            ));
        }
        if !matches!(
            self.browser.sheet.get_untracked(),
            Some(Sheet::MineCard(..))
        ) {
            rows.push((Action::Queue, Choice::new("播放列表", "", false)));
        }
        if card.owner_id.is_some() && self.browser.route.with_untracked(Browse::filters_creators) {
            rows.push((Action::Hide, Choice::new("屏蔽这位 UP 主", "仅本机", false)));
        }
        if self
            .browser
            .shell
            .preferences
            .with_untracked(|p| p.remember())
        {
            rows.push((
                Action::WithoutProgress,
                Choice::new("不记进度播放", "本次不读写本机进度", false),
            ));
        }
        if self.browser.shell.online_audio {
            rows.push((Action::Listen, Choice::new("仅听音频", "", false)));
        }
        if let Some(action) = self.later.get() {
            let detail = match action {
                Action::Login => "请先登录主账号",
                Action::Retry => "重试读取账号",
                _ => "",
            };
            rows.push((action, Choice::new("加入稍后再看", detail, false)));
        }
        self.set(card.title, rows, focus);
    }

    fn back(self) {
        if let Some((_, i)) = self.confirm.replace(None)
            && !self.busy.get()
        {
            self.show(i);
        } else {
            self.browser.sheet.set(None);
        }
    }

    fn select(self, i: usize) {
        if self.busy.get() {
            return;
        }
        let Some(action) = self.options.with(|v| v.get(i).copied()) else {
            return;
        };
        let b = self.browser;
        let card = self.card.get();
        match action {
            Action::Cancel => self.back(),
            Action::Retry => self.load(i),
            Action::Confirm => {
                if let Some((action, _)) = self.confirm.replace(None) {
                    self.commit(action);
                }
            }
            Action::Save if self.state.get().is_some_and(|v| !v.present) => self.commit(action),
            Action::Save | Action::Hide => {
                let (title, caption, detail) = if action == Action::Hide {
                    (
                        format!("在本机屏蔽 {}？", card.owner),
                        "屏蔽",
                        "首页、搜索及相关视频",
                    )
                } else {
                    ("从本机片单移除？".into(), "移除", "仅本机")
                };
                self.confirm.replace(Some((action, i)));
                self.set(
                    title,
                    vec![
                        (Action::Cancel, Choice::new("取消", "", false)),
                        (Action::Confirm, Choice::new(caption, detail, false)),
                    ],
                    0,
                );
            }
            Action::Login => b.sheet.set(Some(Sheet::Account)),
            Action::Later(uid) => self.later(uid),
            Action::Listen => {
                let target = self.source.with(|c| c.target.clone());
                b.sheet.set(None);
                b.detail.listen(target);
            }
            Action::WithoutProgress => {
                let target = self.source.with(|c| c.target.clone());
                b.sheet.set(None);
                b.detail.without_progress(target);
            }
            Action::Author => {
                if let Some(uid) = card.owner_id {
                    b.sheet.set(None);
                    b.open(Target::Creator(uid.into()));
                }
            }
            Action::Queue => {
                let source = self.source.get();
                let index = b
                    .rows
                    .with(|rows| rows.items.iter().position(|item| Rc::ptr_eq(item, &source)));
                if let Some(index) = index {
                    b.offer_queue(Some(index));
                } else {
                    b.sheet.set(None);
                    b.notify("列表已更新，请重新选择");
                }
            }
        }
    }

    fn later(self, uid: NonZeroU64) {
        let shell = self.browser.shell;
        if shell.identity_epoch.get_untracked() != self.epoch {
            self.finish(Err(RequestError::Unavailable(
                "账号已切换，请重新选择".into(),
            )));
            return;
        }
        let Target::Online(link) = self.source.with(|card| card.target.clone()) else {
            return;
        };
        self.busy.replace(true);
        let client = shell.client.get();
        self.request.start(async move {
            let result = client
                .write(move |app| engagement::add_watch_later(app, &link.id, uid))
                .await;
            if shell.identity_epoch.get_untracked() != self.epoch {
                return;
            }
            self.finish(result.map(|()| "已加入稍后再看"));
        });
    }
    fn commit(self, action: Action) {
        let b = self.browser;
        let card = self.card.get();
        self.busy.replace(true);
        match (action, card.owner_id, self.state.get()) {
            (Action::Hide, Some(uid), _) => {
                b.shell
                    .set_hidden(self.owner, uid, Some(card.owner), move |result| {
                        let message = if b.shell.family == crate::UiFamily::LargeScreen {
                            "已屏蔽，可在设置的用户黑名单中恢复"
                        } else {
                            "已屏蔽，可在首页推荐与过滤中恢复"
                        };
                        self.finish(result.map(|()| message));
                    });
            }
            (Action::Save, _, Some(state)) => {
                b.shell
                    .toggle_saved(self.owner, card, state, move |result| {
                        self.finish(result.map(saved::State::message));
                    });
            }
            _ => self.finish(Err(RequestError::Unavailable("请重新选择".into()))),
        }
    }

    fn finish(self, result: Result<&'static str, RequestError>) {
        let b = self.browser;
        b.sheet.set(None);
        match result {
            Ok(message) => b.notify(message),
            Err(e) => b.notify(e.to_string()),
        }
    }
}
