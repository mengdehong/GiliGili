use super::*;
use crate::picker::{Choice, Picker};
use app_core::video::CoinAmount;
use mobile_client::catalog::engagement::{self, Edit, Follow, Status};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Button {
    Follow,
    Like,
    Coin,
    Favorite,
    Download,
    Share,
}

impl Button {
    pub(super) fn info(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Follow => ("detail-follow", "关注", PLUS),
            Self::Like => ("detail-like", "点赞", THUMB),
            Self::Coin => ("detail-coin", "投币", COINS),
            Self::Favorite => ("detail-favorite", "收藏", STAR),
            Self::Download => ("download-open", "下载", DOWNLOAD),
            Self::Share => ("detail-share", "分享", SHARE),
        }
    }

    pub(super) fn caption(self, stats: Option<&app_core::video::VideoStats>) -> String {
        stats
            .and_then(|s| match self {
                Self::Like => s.likes,
                Self::Coin => s.coins,
                Self::Favorite => s.favorites,
                _ => None,
            })
            .filter(|&v| v > 0)
            .map_or_else(|| self.info().1.to_owned(), number)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State<T> {
    Loading,
    Guest,
    Ready(T),
    Failed,
}

impl<T> State<T> {
    fn from_result(result: Result<T, RequestError>) -> Self {
        match result {
            Ok(value) => Self::Ready(value),
            Err(RequestError::SignIn(_)) => Self::Guest,
            Err(_) => Self::Failed,
        }
    }
}

#[derive(Clone)]
enum Action {
    Cancel,
    Login,
    Local,
    Unfollow(Follow),
    Edit(Status, Edit),
    Author(std::num::NonZeroU64),
    Save(app_core::VideoCard),
    Play(Target),
}

#[derive(Clone, Copy)]
pub(in crate::features::detail) struct Panel {
    status: Signal<State<Status>>,
    follow: Signal<State<Follow>>,
    pub(super) header_height: Stored<f32>,
    pub(super) followers: Signal<Option<u64>>,
    pub(super) tags: Signal<Vec<String>>,
    read: Task,
    owner_read: Task,
    folders: Task,
    write: Task,
    busy: Signal<bool>,
    menu: Picker,
    actions: Stored<Vec<Action>>,
    open: Signal<bool>,
    login: Signal<bool>,
}

impl Panel {
    pub(in crate::features::detail) fn new(shell: Shell) -> Self {
        Self {
            status: signal(State::Loading),
            follow: signal(State::Loading),
            header_height: stored(0.),
            followers: signal(None),
            tags: signal(Vec::new()),
            read: Task::new(),
            owner_read: Task::new(),
            folders: Task::new(),
            write: Task::new(),
            busy: signal(false),
            menu: Picker::for_shell(shell),
            actions: stored(Vec::new()),
            open: signal(false),
            login: signal(false),
        }
    }

    pub(in crate::features::detail) fn bind(self, d: Details) {
        let tags = Task::new();
        let fans = Task::new();
        effect(move || {
            let epoch = d.shell.identity_epoch.get();
            untracked(|| {
                self.folders.cancel();
                self.open.set(false);
                self.busy.set(false);
                self.tags.set(Vec::new());
                self.followers.set(None);
                if d.workspace.phone().is_some()
                    && let Some(owner) = d.author()
                {
                    d.shell.load(
                        fans,
                        Priority::Background,
                        move |app| engagement::followers(app, owner),
                        move |answer| {
                            if d.shell.identity_epoch.get_untracked() == epoch {
                                self.followers.set(answer.ok())
                            }
                        },
                    );
                }
                if d.data.get().is_upload() {
                    self.read_status(d);
                }
            });
        });
        effect(move || {
            let epoch = d.shell.identity_epoch.get();
            if d.workspace.phone().is_some()
                && d.about_expanded.get()
                && d.data.get().is_upload()
                && self.tags.with_untracked(Vec::is_empty)
            {
                let id = d.data.get().video.bvid.clone();
                d.shell.load(
                    tags,
                    Priority::Interactive,
                    move |app| engagement::tags(app, &id),
                    move |result| {
                        if let Ok(names) = result
                            && d.shell.identity_epoch.get_untracked() == epoch
                        {
                            self.tags.set(names);
                        }
                    },
                );
            }
        });
    }

    fn read_status(self, d: Details) {
        let epoch = d.shell.identity_epoch.get_untracked();
        self.status.set(State::Loading);
        self.follow.set(State::Loading);
        if let Some(target) = d.data.get().video.target() {
            d.shell.load(
                self.read,
                Priority::Interactive,
                move |app| engagement::status(app, &target),
                move |result| {
                    if epoch == d.shell.identity_epoch.get_untracked() {
                        self.status.set(State::from_result(result))
                    }
                },
            );
        } else {
            self.status.set(State::Failed);
        }
        if let Some(owner) = d.author() {
            d.shell.load(
                self.owner_read,
                Priority::Interactive,
                move |app| engagement::follow_status(app, owner),
                move |result| {
                    if epoch == d.shell.identity_epoch.get_untracked() {
                        self.follow.set(State::from_result(result))
                    }
                },
            );
        }
    }

    pub(super) fn active(self, button: Button) -> bool {
        match (button, self.status.get()) {
            (Button::Like, State::Ready(s)) => s.liked,
            (Button::Coin, State::Ready(s)) => s.coins > 0,
            (Button::Favorite, State::Ready(s)) => s.favorited,
            _ => false,
        }
    }

    pub(super) fn following(self) -> Option<bool> {
        match self.follow.get() {
            State::Ready(s) if s.actor == s.owner || s.blocked => None,
            State::Ready(s) => Some(s.following),
            _ => Some(false),
        }
    }

    fn present(self, title: &str, rows: Vec<(Choice, Action)>) {
        let (entries, actions) = rows.into_iter().unzip();
        self.actions.replace(actions);
        self.menu.set(title, entries, Some(0));
        self.open.set(true);
    }

    fn account_needed(self, d: Details, local: bool) {
        let mut rows = vec![];
        if d.shell.secure_storage {
            rows.push((Choice::new("登录主账号", "", false), Action::Login));
        }
        if local {
            rows.push((Choice::new("本机片单", "仅此设备", false), Action::Local));
        }
        if rows.is_empty() {
            d.player.message("当前设备不支持账号登录");
            return;
        }
        self.present("需要登录主账号", rows);
    }

    pub(super) fn tap(self, d: Details, button: Button) {
        if self.busy.get_untracked() {
            return;
        }
        match button {
            Button::Download => return d.player.request_download(),
            Button::Share => return d.player.share_video(),
            Button::Follow => match self.follow.get_untracked() {
                State::Ready(s) if s.following => {
                    return self.present(
                        "取消关注这位 UP 主？",
                        vec![
                            (Choice::new("取消", "", false), Action::Cancel),
                            (Choice::new("取消关注", "", false), Action::Unfollow(s)),
                        ],
                    );
                }
                State::Ready(s) => return self.edit_follow(d, s),
                State::Guest => return self.account_needed(d, false),
                State::Loading => return d.player.message("正在读取关注状态"),
                State::Failed => {
                    self.read_status(d);
                    return d.player.message("正在重试读取关注状态");
                }
            },
            _ => {}
        }
        let status = match self.status.get_untracked() {
            State::Ready(s) => s,
            State::Guest => return self.account_needed(d, button == Button::Favorite),
            State::Loading => return d.player.message("正在读取互动状态"),
            State::Failed => {
                self.read_status(d);
                if button == Button::Favorite {
                    self.present(
                        "暂时无法读取账号收藏",
                        vec![(Choice::new("本机片单", "仅此设备", false), Action::Local)],
                    );
                }
                return d.player.message("互动状态读取失败，正在重试");
            }
        };
        match button {
            Button::Like => self.edit_video(d, status, Edit::Like),
            Button::Coin => {
                let mut rows = vec![(Choice::new("取消", "", false), Action::Cancel)];
                for amount in [CoinAmount::One, CoinAmount::Two] {
                    if amount.fits(status.coins) {
                        rows.push((
                            Choice::new(format!("确认投 {} 枚硬币", amount.count()), "", false),
                            Action::Edit(status, Edit::Coin(amount)),
                        ));
                    }
                }
                if rows.len() == 1 {
                    d.player.message("已达投币上限");
                } else {
                    self.present("投币后不可撤回", rows);
                }
            }
            Button::Favorite => {
                if let Some(folder) = d
                    .shell
                    .preferences
                    .with_untracked(|p| p.video.target(status.actor))
                    && let Some(target) = d.data.get().video.target()
                {
                    self.commit(
                        d,
                        move |app| engagement::quick_favorite(app, &target, status, folder),
                        move |(updated, message)| {
                            self.status.set(State::Ready(updated));
                            d.player.message(message);
                        },
                    );
                } else {
                    self.choose_folder(d, status);
                }
            }
            _ => {}
        }
    }

    pub(super) fn manage_folders(self, d: Details) {
        if self.busy.get_untracked() {
            return;
        }
        if let State::Ready(status) = self.status.get_untracked() {
            self.choose_folder(d, status)
        } else {
            self.tap(d, Button::Favorite)
        }
    }

    fn choose_folder(self, d: Details, status: Status) {
        let Some(target) = d.data.get().video.target() else {
            return;
        };
        let epoch = d.shell.identity_epoch.get_untracked();
        self.busy.set(true);
        d.shell.load(
            self.folders,
            Priority::Interactive,
            move |app| engagement::folders(app, &target, status.actor),
            move |result| {
                if epoch != d.shell.identity_epoch.get_untracked() {
                    return;
                }
                self.busy.set(false);
                let mut rows = Vec::new();
                let title = match result {
                    Ok(folders) => {
                        let count = folders.iter().filter(|f| f.selected).count();
                        for f in folders {
                            rows.push((
                                Choice::new(
                                    f.name,
                                    if f.selected { "移出" } else { "加入" },
                                    f.selected,
                                ),
                                Action::Edit(
                                    status,
                                    Edit::Folder {
                                        id: f.id,
                                        selected: f.selected,
                                        any_selected: !f.selected || count > 1,
                                    },
                                ),
                            ));
                        }
                        if rows.is_empty() {
                            "账号暂无收藏夹"
                        } else {
                            "收藏夹"
                        }
                    }
                    Err(_) => "账号收藏夹加载失败",
                };
                rows.push((Choice::new("本机片单", "仅此设备", false), Action::Local));
                self.present(title, rows);
            },
        );
    }

    fn edit_video(self, d: Details, status: Status, edit: Edit) {
        let Some(target) = d.data.get().video.target() else {
            return;
        };
        self.commit(
            d,
            move |app| engagement::change(app, &target, status, edit),
            move |updated| {
                self.status.set(State::Ready(updated));
                d.player.message(match edit {
                    Edit::Coin(_) => "投币成功",
                    Edit::Like if updated.liked => "已点赞",
                    Edit::Like => "已取消点赞",
                    Edit::Folder { selected: true, .. } => "已移出收藏夹",
                    Edit::Folder { .. } => "已加入收藏夹",
                });
            },
        );
    }

    fn edit_follow(self, d: Details, s: Follow) {
        self.commit(
            d,
            move |app| engagement::toggle_follow(app, s),
            move |next| {
                self.follow.set(State::Ready(next));
                d.player.message(if next.following {
                    "已关注"
                } else {
                    "已取消关注"
                });
            },
        );
    }

    fn commit<T: Send + 'static>(
        self,
        d: Details,
        job: impl FnOnce(&app_core::Application) -> Result<T, RequestError> + Send + 'static,
        done: impl FnOnce(T) + 'static,
    ) {
        if self.busy.get_untracked() {
            return;
        }
        let epoch = d.shell.identity_epoch.get_untracked();
        let client = d.shell.client.get();
        self.busy.set(true);
        self.write.start(async move {
            let result = client.write(job).await;
            if epoch != d.shell.identity_epoch.get_untracked() {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(value) => done(value),
                Err(RequestError::SignIn(_)) => self.account_needed(d, false),
                Err(error) => {
                    self.read_status(d);
                    d.player.message(describe(&error));
                }
            }
        });
    }

    pub(super) fn more(self, card: &Card) {
        let mut rows = vec![(
            Choice::new("播放", "", false),
            Action::Play(card.target.clone()),
        )];
        if let Some(owner) = card.owner_id {
            rows.push((
                Choice::new("UP 主空间", card.owner.clone(), false),
                Action::Author(owner),
            ));
        }
        if let Some(video) = card.preview() {
            rows.push((Choice::new("本机片单", "", false), Action::Save(video)));
        }
        self.present("更多操作", rows);
    }

    fn choose(self, d: Details, i: usize) {
        if !self.open.get_untracked() {
            return;
        }
        self.open.set(false);
        match self.actions.with(|rows| rows.get(i).cloned()) {
            Some(Action::Login) => d.action_login(),
            Some(Action::Local) => d.saved.activate(d),
            Some(Action::Edit(status, edit)) => self.edit_video(d, status, edit),
            Some(Action::Unfollow(s)) => self.edit_follow(d, s),
            Some(Action::Play(target)) => d.text_action(mobile_client::rich::Action::Open(target)),
            Some(Action::Author(id)) => d.text_action(mobile_client::rich::Action::Open(
                Target::Creator(id.into()),
            )),
            Some(Action::Save(card)) => {
                let id = card.bvid.clone();
                let shell = d.shell;
                let epoch = shell.identity_epoch.get_untracked();
                shell.load(
                    self.folders,
                    Priority::Interactive,
                    move |_| mobile_client::saved::state(&id),
                    move |result| {
                        if epoch != shell.identity_epoch.get_untracked() {
                            return;
                        }
                        match result {
                            Ok(state) if state.present => d.player.message("已在本机片单中"),
                            Ok(state) => {
                                shell.toggle_saved(self.write.owner, card, state, move |answer| {
                                    match answer {
                                        Ok(state) => d.player.message(state.message()),
                                        Err(e) => d.player.message(e.to_string()),
                                    }
                                })
                            }
                            Err(e) => d.player.message(describe(&e)),
                        }
                    },
                );
            }
            _ => {}
        }
    }

    pub(in crate::features::detail) fn visible(self) -> bool {
        self.open.get() || self.login.get()
    }
    pub(in crate::features::detail) fn key(self, d: Details, key: &str) -> bool {
        if self.login.get_untracked() {
            return true;
        }
        if !self.open.get_untracked() {
            return false;
        }
        self.menu.key(
            key,
            move || self.open.set(false),
            move |i| self.choose(d, i),
        );
        true
    }
    pub(in crate::features::detail) fn layer(self, d: Details) -> impl IntoElement {
        view()
            .absolute()
            .inset_0()
            .pointer_events(PointerEvents::BoxNone)
            .child(when(self.open, move || {
                self.menu
                    .view(move || self.open.set(false), move |i| self.choose(d, i))
                    .test_id("detail-actions-menu")
            }))
            .child(when(self.login, move || {
                view()
                    .absolute()
                    .inset_0()
                    .child(account::page(d.shell, None, true, move || {
                        self.login.set(false)
                    }))
            }))
    }
}

impl Details {
    pub(in crate::features::detail) fn action_login(self) {
        if let Some(panel) = self.workspace.actions() {
            if !self.shell.secure_storage {
                return self.player.message("当前设备不支持账号登录");
            }
            self.player.key("pause");
            panel.login.set(true);
        }
    }
}
