use super::*;
use crate::picker::{Choice, Picker};
use app_core::danmaku::{Draft, SendColor, SendMode, SendSize};
use app_core::pgc_reviews::{ReviewCursor, ReviewKind, ReviewSort};
use app_core::{pgc::FollowStatus, video::CoinAmount};
use mobile_client::catalog::engagement::{self, Edit, Follow, Status};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Button {
    Follow,
    Like,
    Coin,
    Favorite,
    Download,
    Share,
    More,
    Subscribe,
    Reviews,
}

impl Button {
    pub(super) fn info(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Follow => ("detail-follow", "关注", PLUS),
            Self::Like => ("detail-like", "点赞", THUMB),
            Self::Coin => ("detail-coin", "投币", COINS),
            Self::Favorite => ("detail-favorite", "收藏", STAR),
            Self::Download => ("download-open", "下载", DOWNLOAD),
            Self::More => ("detail-more", "更多操作", MORE_HORIZ),
            Self::Subscribe => ("detail-subscribe", "追番或追剧", PLUS),
            Self::Reviews => ("detail-reviews", "作品评价", STAR),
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
            .map_or_else(
                || self.info().1.to_owned(),
                ui_model::format::reaction_count,
            )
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

#[derive(Clone, Copy, PartialEq, Eq)]
struct DanmakuKey {
    cid: std::num::NonZeroU64,
    id: std::num::NonZeroU64,
}

#[derive(Clone)]
enum Action {
    CopyRow(String),
    RowVote(DanmakuKey, bool),
    Report(DanmakuKey),
    Reason(DanmakuKey, i32),
    ConfirmReport(DanmakuKey, i32, String),
    Cancel,
    React(Button),
    Send(Draft, std::num::NonZeroU64, std::num::NonZeroU64),
    Style(Draft, std::num::NonZeroU64, std::num::NonZeroU64),
    Copy(String),
    Qr,
    Compose,
    Login,
    Local,
    Unfollow(Follow),
    Watch,
    Triple(Status),
    Folders,
    Dislike,
    Notes,
    Web(String),
    Subscribe(engagement::Subscription, FollowStatus),
    Reviews(ReviewKind, ReviewSort, Option<ReviewCursor>),
    ReadReview(String),
    Edit(Status, Edit),
    Author(std::num::NonZeroU64),
    Save(app_core::VideoCard),
    Play(Target),
}

#[derive(Clone, Copy)]
pub(in crate::features::detail) struct Panel {
    status: Signal<State<Status>>,
    follow: Signal<State<Follow>>,
    subscription: Signal<State<engagement::Subscription>>,
    pub(super) counts: Signal<[i64; 3]>,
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
    review: Signal<Option<String>>,
    report: Signal<Option<DanmakuKey>>,
    reason: Signal<String>,
    pub(super) composing: Signal<bool>,
    styling: Signal<bool>,
    text: Signal<String>,
    field: ElementRef,
    login: Signal<bool>,
}

impl Panel {
    pub(in crate::features::detail) fn new(shell: Shell) -> Self {
        Self {
            status: signal(State::Loading),
            follow: signal(State::Loading),
            subscription: signal(State::Loading),
            counts: signal([0; 3]),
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
            review: signal(None),
            report: signal(None),
            reason: signal(String::new()),
            composing: signal(false),
            styling: signal(false),
            text: signal(String::new()),
            field: element_ref(),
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
                self.review.set(None);
                self.report.set(None);
                self.reason.set(String::new());
                self.composing.set(false);
                self.text.set(String::new());
                self.open.set(false);
                self.busy.set(false);
                self.counts.set([0; 3]);
                self.tags.set(Vec::new());
                self.followers.set(None);
                if (d.workspace.phone().is_some() || d.tablet_upload())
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
                if d.data.get().is_upload() || d.shell.policy_untracked().is_tablet() {
                    self.read_status(d);
                }
            });
        });
        effect(move || {
            let epoch = d.shell.identity_epoch.get();
            if (d.about_expanded.get() || d.tab.get() == Tab::About)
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

    pub(super) fn refresh(self, d: Details) {
        if !self.busy.get_untracked() {
            self.read_status(d);
        }
    }

    pub(super) fn adjusted_count(
        self,
        button: Button,
        stats: Option<&app_core::video::VideoStats>,
    ) -> String {
        let Some(stats) = stats else {
            return button.info().1.into();
        };
        let (base, index) = match button {
            Button::Like => (stats.likes, 0),
            Button::Coin => (stats.coins, 1),
            Button::Favorite => (stats.favorites, 2),
            _ => return button.info().1.into(),
        };
        base.map(|n| n.saturating_add_signed(self.counts.get()[index]))
            .filter(|n| *n > 0)
            .map_or_else(|| button.info().1.into(), ui_model::format::reaction_count)
    }

    fn record(self, new: Status) {
        if let State::Ready(old) = self.status.get_untracked()
            && old.actor == new.actor
        {
            self.counts.update(|v| {
                v[0] += i64::from(new.liked) - i64::from(old.liked);
                v[1] += i64::from(new.coins) - i64::from(old.coins);
                v[2] += i64::from(new.favorited) - i64::from(old.favorited);
            });
        }
        self.status.set(State::Ready(new))
    }

    fn read_status(self, d: Details) {
        let epoch = d.shell.identity_epoch.get_untracked();
        self.status.set(State::Loading);
        self.follow.set(State::Loading);
        let data = d.data.get();
        let episode = data.series().map(|s| s.selected);
        if let Some(series) = data.series() {
            let id = series.info.id;
            self.subscription.set(State::Loading);
            d.shell.load(
                self.owner_read,
                Priority::Interactive,
                move |app| engagement::subscription(app, id),
                move |answer| {
                    if d.shell.identity_epoch.get_untracked() == epoch {
                        self.subscription.set(State::from_result(answer));
                    }
                },
            );
        }
        if let Some(target) = data.video.target() {
            d.shell.load(
                self.read,
                Priority::Interactive,
                move |app| engagement::relation(app, &target, episode),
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
            (Button::Subscribe, _) => {
                matches!(self.subscription.get(),State::Ready(s) if s.status!=FollowStatus::Unfollowed)
            }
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

    pub(super) fn row_menu(self, d: Details, index: usize) {
        let rows = d.player.danmaku_rows();
        let Some(row) = rows.get(index) else { return };
        let mut items = Vec::new();
        if d.shell.clipboard {
            items.push((
                Choice::new("复制弹幕", row.text.clone(), false),
                Action::CopyRow(row.text.clone()),
            ));
            if let Some(address) = d.player.public_address(Some(row.time_ms)) {
                items.push((
                    Choice::new("复制时间点链接", clock(row.time_ms / 1000), false),
                    Action::Copy(address),
                ));
            }
        }
        if let Ok(cid) = d.player.active_clip().cid(&d.data.get()) {
            let key = DanmakuKey { cid, id: row.id };
            items.push((Choice::new("点赞", "", false), Action::RowVote(key, true)));
            items.push((
                Choice::new("取消点赞", "", false),
                Action::RowVote(key, false),
            ));
            items.push((Choice::new("举报", "", false), Action::Report(key)));
        }
        if !items.is_empty() {
            self.present("弹幕操作", items);
        }
    }

    fn row_action(
        self,
        d: Details,
        key: DanmakuKey,
        action: app_core::danmaku::Action,
        success: &'static str,
    ) {
        let Some(actor) = self.actor(d) else { return };
        let data = d.data.get();
        if d.player.active_clip().cid(&data).ok() != Some(key.cid) {
            return d.player.message("分集已切换，请重新选择弹幕");
        }
        self.commit(
            d,
            move |app| {
                engagement::react_to_danmaku(app, &data.video.bvid, key.cid, key.id, action, actor)
            },
            move |result| {
                d.player.message(
                    if result == app_core::danmaku::ActionResult::AlreadyApplied {
                        "已处理过这条弹幕"
                    } else {
                        success
                    },
                );
            },
        );
    }

    fn confirm_report(self, key: DanmakuKey, reason: i32, detail: String) {
        self.present(
            "确认举报这条弹幕？",
            vec![
                (Choice::new("取消", "", false), Action::Cancel),
                (
                    Choice::new("提交举报", detail.clone(), false),
                    Action::ConfirmReport(key, reason, detail),
                ),
            ],
        );
    }

    pub(super) fn shortcut(self, d: Details, action: ui_model::shortcuts::Shortcut) -> bool {
        use ui_model::shortcuts::Shortcut;
        if !d.shell.policy_untracked().is_tablet() || self.busy.get_untracked() {
            return false;
        }
        match action {
            Shortcut::Like => self.tap(d, Button::Like),
            Shortcut::Coin => self.tap(d, Button::Coin),
            Shortcut::Favorite => self.tap(d, Button::Favorite),
            Shortcut::ToggleOwnerFollow if d.data.get().series().is_some() => {
                self.tap(d, Button::Subscribe)
            }
            Shortcut::ToggleOwnerFollow if d.author().is_some() => self.tap(d, Button::Follow),
            Shortcut::WatchLater if d.data.get().is_upload() => {
                if let Some(actor) = self.actor(d)
                    && let Some(target) = d.data.get().video.target()
                {
                    self.commit(
                        d,
                        move |app| engagement::toggle_watch_later(app, &target, actor),
                        move |added| {
                            d.player.message(if added {
                                "已加入稍后再看"
                            } else {
                                "已移出稍后再看"
                            })
                        },
                    );
                }
            }
            Shortcut::ComposeDanmaku => self.compose(d),
            _ => return false,
        }
        true
    }

    pub(super) fn share(self, d: Details) {
        let Some(address) = d.player.public_address(None) else {
            return d.player.message("当前视频没有可分享的链接");
        };
        let mut rows = vec![];
        if d.shell.clipboard {
            rows.push((
                Choice::new("复制链接", "", false),
                Action::Copy(address.clone()),
            ));
            if let Some(ms) = d.player.confirmed()
                && let Some(at) = d.player.public_address(Some(ms))
            {
                rows.push((
                    Choice::new("复制当前时间点链接", clock(ms / 1000), false),
                    Action::Copy(at),
                ));
            }
        }
        rows.push((Choice::new("在浏览器打开", "", false), Action::Web(address)));
        rows.push((Choice::new("二维码分享", "", false), Action::Qr));
        self.present("分享", rows);
    }

    pub(super) fn reactions(self, d: Details) {
        let mut items = Vec::new();
        if d.data.get().video.target().is_some() {
            for b in [Button::Like, Button::Coin, Button::Favorite] {
                items.push((
                    Choice::new(b.info().1, "", self.active(b)),
                    Action::React(b),
                ));
            }
        }
        items.push((Choice::new("发送弹幕", "", false), Action::Compose));
        items.push((Choice::new("分享", "", false), Action::React(Button::Share)));
        self.present("视频互动", items);
    }

    fn actor(self, d: Details) -> Option<std::num::NonZeroU64> {
        match self.status.get_untracked() {
            State::Ready(s) => return Some(s.actor),
            State::Guest => self.account_needed(d, false),
            _ => {
                self.refresh(d);
                d.player.message("正在读取互动状态");
            }
        }
        None
    }

    pub(super) fn compose(self, d: Details) {
        if self.busy.get_untracked() || (d.shell.tv && self.actor(d).is_none()) {
            return;
        }
        if d.player.danmaku_unavailable() || (d.shell.tv && d.player.confirmed().is_none()) {
            return d.player.message("当前暂时无法发送弹幕");
        }
        d.player.key("pause");
        self.styling.set(false);
        self.composing.set(true);
    }

    fn composer(self, d: Details) -> View {
        use crate::kit::controls::{segmented, send_button};
        let ctx = d.shell.ui_ctx;
        let mode = signal(0usize);
        let size = signal(1usize);
        let color = signal(0xffffffu32);
        let focused = signal(false);
        let ready = move || !self.busy.get() && self.text.with(|s| !s.trim().is_empty());
        let close = move || {
            self.composing.set(false);
            dismiss_keyboard();
        };
        let send = move |value: &str| {
            let value = value.trim();
            if !self.composing.get_untracked()
                || self.busy.get_untracked()
                || value.is_empty()
                || value.chars().count() > 100
            {
                return;
            }
            let Some(actor) = self.actor(d) else {
                close();
                return;
            };
            let data = d.data.get();
            let (Some(ms), Ok(cid)) = (d.player.confirmed(), d.player.active_clip().cid(&data))
            else {
                return d.player.message("当前暂时无法发送弹幕");
            };
            let draft = Draft {
                position: std::time::Duration::from_millis(ms),
                text: value.to_owned(),
                color: SendColor::Rgb(color.get_untracked()),
                size: [SendSize::Small, SendSize::Standard][size.get_untracked()],
                mode: [SendMode::Scroll, SendMode::Top, SendMode::Bottom][mode.get_untracked()],
            };
            close();
            self.send_draft(d, draft, actor, cid);
        };
        let hairline = || px(1. / pixel_ratio().max(1.));
        let caption = |s: &'static str| text(s).text_size(px(13.)).text_color(tokens::MUTED);
        view()
            .absolute()
            .inset_0()
            .justify_end()
            .items_center()
            .pl(move || px(ctx.get().safe_area.left + 8.))
            .pr(move || px(ctx.get().safe_area.right + 8.))
            .pb(move || px(keyboard_height().0.max(ctx.get().safe_area.bottom) + 6.))
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .bg(rgb(0).opacity(0.22))
                    .on_press(close),
            )
            .child(
                view()
                    .w_full()
                    .max_w(px(640.))
                    .gap(px(6.))
                    .child(when(self.styling, move || {
                        view()
                            .w_full()
                            .max_w(px(314.))
                            .bg(tokens::POPOVER)
                            .rounded(px(10.))
                            .border(hairline)
                            .border_color(tokens::hairline_strong)
                            .p(px(10.))
                            .gap(px(6.))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(14.))
                                    .child(caption("位置"))
                                    .child(segmented(
                                        ctx,
                                        "danmaku-mode",
                                        vec!["滚动".into(), "顶部".into(), "底部".into()],
                                        computed(move || mode.get()),
                                        || true,
                                        move |i| mode.set(i),
                                    )),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(14.))
                                    .child(caption("字号"))
                                    .child(segmented(
                                        ctx,
                                        "danmaku-size",
                                        vec!["小".into(), "标准".into()],
                                        computed(move || size.get()),
                                        || true,
                                        move |i| size.set(i),
                                    )),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .child(caption("颜色"))
                                    .child(view().w(px(10.)))
                                    .children(
                                        [
                                            (0xffffff, "白色"),
                                            (0xff5252, "红色"),
                                            (0xffa646, "橙色"),
                                            (0xffe457, "黄色"),
                                            (0x66dc83, "绿色"),
                                            (0x44deed, "青色"),
                                            (0x629fff, "蓝色"),
                                            (0xd593ff, "紫色"),
                                        ]
                                        .into_iter()
                                        .map(
                                            move |(c, name)| {
                                                view()
                                                    .flex_1()
                                                    .h(px(32.))
                                                    .items_center()
                                                    .justify_center()
                                                    .role(AccessibilityRole::Button)
                                                    .label(name)
                                                    .on_press(move || color.set(c))
                                                    .child(
                                                        view()
                                                            .size(px(24.))
                                                            .rounded_full()
                                                            .border(px(1.))
                                                            .border_color(move || {
                                                                if color.get() == c {
                                                                    rgb(0xffffff)
                                                                } else {
                                                                    tokens::transparent()
                                                                }
                                                            })
                                                            .items_center()
                                                            .justify_center()
                                                            .child(
                                                                view()
                                                                    .size(px(18.))
                                                                    .rounded_full()
                                                                    .bg(rgb(c)),
                                                            ),
                                                    )
                                            },
                                        ),
                                    ),
                            )
                    }))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .bg(tokens::POPOVER)
                            .border(hairline)
                            .border_color(tokens::hairline_strong)
                            .rounded(px(10.))
                            .p(px(7.))
                            .child(
                                view()
                                    .test_id("danmaku-style")
                                    .role(AccessibilityRole::Button)
                                    .label("弹幕样式")
                                    .flex_row()
                                    .gap(px(5.))
                                    .h(px(36.))
                                    .px(px(6.))
                                    .items_center()
                                    .on_press(move || {
                                        let show = !self.styling.get_untracked();
                                        if show
                                            && ctx.get_untracked().viewport.height.0
                                                - keyboard_height().0
                                                < 240.
                                        {
                                            self.field.blur();
                                            dismiss_keyboard();
                                        }
                                        self.styling.set(show)
                                    })
                                    .child(text("Aa").text_size(px(16.)).text_color(tokens::INK))
                                    .child(
                                        view()
                                            .size(px(10.))
                                            .rounded_full()
                                            .bg(move || rgb(color.get()))
                                            .border(hairline)
                                            .border_color(tokens::hairline_strong),
                                    ),
                            )
                            .child(
                                nsh_core::element::input()
                                    .element_ref(&self.field)
                                    .test_id("danmaku-input")
                                    .auto_focus(true)
                                    .min_w_0()
                                    .flex_1()
                                    .h(px(36.))
                                    .px(px(10.))
                                    .rounded(px(7.))
                                    .bg(tokens::CHROME)
                                    .border(hairline)
                                    .border_color(move || {
                                        if focused.get() {
                                            tokens::ACCENT.rgba()
                                        } else {
                                            tokens::hairline_strong()
                                        }
                                    })
                                    .on_focus(move || {
                                        focused.set(true);
                                        self.styling.set(false);
                                    })
                                    .on_blur(move || focused.set(false))
                                    .text_color(tokens::INK)
                                    .text_size(px(14.))
                                    .max_length(100)
                                    .placeholder(move || {
                                        if matches!(self.status.get(), State::Guest) {
                                            "登录后发送弹幕".to_owned()
                                        } else {
                                            "发一条友善的弹幕…".to_owned()
                                        }
                                    })
                                    .placeholder_color(Hsla::from(tokens::MUTED.rgba()))
                                    .return_key_type(ReturnKeyType::Send)
                                    .value(move || self.text.get())
                                    .on_change(move |s: &str| self.text.set(s.to_owned()))
                                    .on_submit(send),
                            )
                            .child(send_button("danmaku-send", ready, move || {
                                send(&self.text.get_untracked())
                            })),
                    ),
            )
    }

    fn send_draft(
        self,
        d: Details,
        draft: Draft,
        actor: std::num::NonZeroU64,
        cid: std::num::NonZeroU64,
    ) {
        let data = d.data.get();
        if d.player.active_clip().cid(&data).ok() != Some(cid) {
            return d.player.message("分集已切换，请重新编辑");
        }
        self.commit(
            d,
            move |app| engagement::send(app, &data.video.bvid, cid, &draft, actor),
            move |()| {
                self.text.set(String::new());
                d.player.message("弹幕已发送");
            },
        );
    }
    fn preview(self, d: Details, text: &str) {
        if !self.composing.get_untracked() {
            return;
        }
        let text = text.trim();
        if text.is_empty() || text.chars().count() > 100 {
            return d.player.message("请输入 1 至 100 个字符");
        }
        let (Some(ms), Ok(cid), Some(actor)) = (
            d.player.confirmed(),
            d.player.active_clip().cid(&d.data.get()),
            self.actor(d),
        ) else {
            return;
        };
        self.composing.set(false);
        dismiss_keyboard();
        self.style(
            Draft {
                position: std::time::Duration::from_millis(ms),
                text: text.to_owned(),
                color: SendColor::Rgb(0xffffff),
                size: SendSize::Standard,
                mode: SendMode::Scroll,
            },
            actor,
            cid,
        );
    }

    fn style(self, draft: Draft, actor: std::num::NonZeroU64, cid: std::num::NonZeroU64) {
        let mut rows = vec![
            (
                Choice::new("确认发送", draft.text.clone(), false),
                Action::Send(draft.clone(), actor, cid),
            ),
            (Choice::new("修改内容", "", false), Action::Compose),
        ];
        for (mode, label) in [
            (SendMode::Scroll, "滚动"),
            (SendMode::Top, "顶部"),
            (SendMode::Bottom, "底部"),
        ] {
            rows.push((
                Choice::new(label, "", draft.mode == mode),
                Action::Style(
                    Draft {
                        mode,
                        ..draft.clone()
                    },
                    actor,
                    cid,
                ),
            ));
        }
        for (size, label) in [
            (SendSize::Standard, "标准字号"),
            (SendSize::Small, "小字号"),
        ] {
            rows.push((
                Choice::new(label, "", draft.size == size),
                Action::Style(
                    Draft {
                        size,
                        ..draft.clone()
                    },
                    actor,
                    cid,
                ),
            ));
        }
        for (rgb, label) in [
            (0xffffff, "白色"),
            (0xff0000, "红色"),
            (0xffff00, "黄色"),
            (0x00ffff, "青色"),
        ] {
            let color = SendColor::Rgb(rgb);
            rows.push((
                Choice::new(label, "", draft.color == color),
                Action::Style(
                    Draft {
                        color,
                        ..draft.clone()
                    },
                    actor,
                    cid,
                ),
            ));
        }
        self.present(&format!("弹幕 · {}", clock(draft.position.as_secs())), rows);
    }

    fn video_menu(self, d: Details) {
        let mut items = vec![
            (Choice::new("加入稍后再看", "", false), Action::Watch),
            (Choice::new("选择收藏夹", "", false), Action::Folders),
        ];
        items.push((Choice::new("发送弹幕", "", false), Action::Compose));
        if d.workspace.notes().is_some() {
            items.push((Choice::new("查看笔记", "", false), Action::Notes));
        }
        if let State::Ready(status) = self.status.get_untracked() {
            items.push((
                Choice::new(
                    if status.disliked {
                        "取消点踩"
                    } else {
                        "点踩"
                    },
                    "",
                    status.disliked,
                ),
                Action::Dislike,
            ));
        } else {
            items.push((Choice::new("点踩", "", false), Action::Dislike));
        }
        if let Some(target) = d.data.get().video.target() {
            items.push((
                Choice::new("举报视频", "在浏览器打开", false),
                Action::Web(target.report_url()),
            ));
        }
        self.present("更多操作", items);
    }

    pub(super) fn triple(self, d: Details) {
        match self.status.get_untracked() {
            State::Ready(s) if s.liked && s.coins > 0 && s.favorited => {
                d.player.message("已完成三连")
            }
            State::Ready(s) => self.present(
                "一键三连",
                vec![
                    (Choice::new("取消", "", false), Action::Cancel),
                    (
                        Choice::new("确认三连", "点赞、投币并收藏，投币不可撤回", false),
                        Action::Triple(s),
                    ),
                ],
            ),
            State::Guest => self.account_needed(d, false),
            _ => {
                self.refresh(d);
                d.player.message("正在读取互动状态");
            }
        }
    }

    fn review_page(
        self,
        d: Details,
        kind: ReviewKind,
        sort: ReviewSort,
        cursor: Option<ReviewCursor>,
    ) {
        let Some(media) = d.data.get().series().and_then(|s| s.info.media_id) else {
            return;
        };
        let epoch = d.shell.identity_epoch.get_untracked();
        self.busy.set(true);
        d.shell.load(
            self.folders,
            Priority::Interactive,
            move |app| mobile_client::series::reviews(app, media, kind, sort, cursor),
            move |result| {
                if epoch != d.shell.identity_epoch.get_untracked() {
                    return;
                }
                self.busy.set(false);
                match result {
                    Ok(page) => {
                        let (name, switch, other) = match kind {
                            ReviewKind::Long => ("长评", "查看短评", ReviewKind::Short),
                            ReviewKind::Short => ("短评", "查看长评", ReviewKind::Long),
                        };
                        let (order, sort_label, next_sort) = match sort {
                            ReviewSort::Default => ("默认", "按最新排序", ReviewSort::Newest),
                            ReviewSort::Newest => ("最新", "恢复默认排序", ReviewSort::Default),
                        };
                        let mut rows = vec![
                            (
                                Choice::new(switch, "", false),
                                Action::Reviews(other, sort, None),
                            ),
                            (
                                Choice::new(sort_label, "", false),
                                Action::Reviews(kind, next_sort, None),
                            ),
                        ];
                        let count = if page.items.is_empty() {
                            format!("暂无{name}")
                        } else {
                            page.total
                                .map_or_else(|| name.into(), |total| format!("{name} ({total})"))
                        };
                        for r in page.items {
                            let score = r
                                .score
                                .map_or_else(String::new, |s| format!(" · {} 星", s.stars()));
                            let author = format!("{}{score}", r.author);
                            let title = r.title.filter(|v| !v.is_empty());
                            let choice = if let Some(title) = title {
                                Choice::new(title, author, false)
                            } else {
                                Choice::new(
                                    author,
                                    r.content.chars().take(80).collect::<String>(),
                                    false,
                                )
                            };
                            let action = match r.article {
                                Some(source) if kind == ReviewKind::Long => {
                                    Action::Play(Target::Reading(source.into()))
                                }
                                _ => Action::ReadReview(r.content),
                            };
                            rows.push((choice, action));
                        }
                        if let Some(next) = page.next {
                            rows.push((
                                Choice::new("下一页", "", false),
                                Action::Reviews(kind, sort, Some(next)),
                            ));
                        }
                        self.present(&format!("{count} · {order}"), rows);
                    }
                    Err(error) => d.player.message(describe(&error)),
                }
            },
        );
    }

    pub(super) fn tap(self, d: Details, button: Button) {
        if self.busy.get_untracked() {
            return;
        }
        match button {
            Button::More => return self.video_menu(d),
            Button::Reviews => {
                return self.review_page(d, ReviewKind::Long, ReviewSort::Default, None);
            }
            Button::Subscribe => {
                return match self.subscription.get_untracked() {
                    State::Ready(s) => {
                        let mut choices: Vec<_> = FollowStatus::FOLLOWING
                            .into_iter()
                            .map(|next| {
                                (
                                    Choice::new(next.label(), "", s.status == next),
                                    Action::Subscribe(s, next),
                                )
                            })
                            .collect();
                        if s.status != FollowStatus::Unfollowed {
                            choices.push((
                                Choice::new("取消追更", "", false),
                                Action::Subscribe(s, FollowStatus::Unfollowed),
                            ));
                        }
                        self.present("追更状态", choices)
                    }
                    State::Guest => self.account_needed(d, false),
                    State::Loading => d.player.message("正在读取追更状态"),
                    State::Failed => {
                        self.refresh(d);
                        d.player.message("正在重试读取追更状态");
                    }
                };
            }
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
                        if !status.liked {
                            rows.push((
                                Choice::new(format!("投 {} 枚并点赞", amount.count()), "", false),
                                Action::Edit(status, Edit::CoinLike(amount)),
                            ));
                        }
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
                            self.record(updated);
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
        let episode = d.data.get().series().map(|s| s.selected);
        self.commit(
            d,
            move |app| engagement::change(app, &target, status, episode, edit),
            move |updated| {
                self.record(updated);
                d.player.message(match edit {
                    Edit::Dislike if updated.disliked => "已点踩",
                    Edit::Dislike => "已取消点踩",
                    Edit::CoinLike(_) if updated.liked => "已投币并点赞",
                    Edit::CoinLike(_) | Edit::Coin(_) => "投币成功",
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
        let chosen = self.actions.with(|rows| rows.get(i).cloned());
        match chosen {
            Some(Action::CopyRow(text)) => d.player.copy_text(text, false, "弹幕已复制"),
            Some(Action::RowVote(key, like)) => self.row_action(
                d,
                key,
                app_core::danmaku::Action::Like(like),
                if like {
                    "已点赞弹幕"
                } else {
                    "已取消点赞"
                },
            ),
            Some(Action::Report(key)) => self.present(
                "选择举报原因",
                app_core::danmaku::REPORT_REASONS
                    .into_iter()
                    .map(|(code, label)| (Choice::new(label, "", false), Action::Reason(key, code)))
                    .collect(),
            ),
            Some(Action::Reason(key, 11)) => {
                self.reason.set(String::new());
                self.report.set(Some(key));
            }
            Some(Action::Reason(key, reason)) => self.confirm_report(key, reason, String::new()),
            Some(Action::ConfirmReport(key, reason, detail)) => self.row_action(
                d,
                key,
                app_core::danmaku::Action::Report { reason, detail },
                "举报已提交",
            ),
            Some(Action::Copy(address)) => d.player.copy_address(address, false),
            Some(Action::Qr) => d.player.share_video(),
            Some(Action::React(Button::Share)) => self.share(d),
            Some(Action::React(button)) => self.tap(d, button),
            Some(Action::Compose) => self.compose(d),
            Some(Action::Style(draft, actor, cid)) => self.style(draft, actor, cid),
            Some(Action::Send(draft, actor, cid)) => self.send_draft(d, draft, actor, cid),
            Some(Action::Notes) => {
                if d.split_recommendations() {
                    d.toggle_notes()
                } else {
                    d.switch(Tab::Notes)
                }
            }
            Some(Action::Web(url)) => {
                spawn(async move {
                    if !open_url(url).await {
                        d.player.message("无法打开链接");
                    }
                });
            }
            Some(Action::Reviews(kind, sort, cursor)) => self.review_page(d, kind, sort, cursor),
            Some(Action::ReadReview(content)) => {
                self.open.set(true);
                self.review.set(Some(content));
            }
            Some(Action::Subscribe(old, next)) if old.status != next => self.commit(
                d,
                move |app| engagement::subscribe(app, old, next),
                move |updated| {
                    self.subscription.set(State::Ready(updated));
                    d.player.message(if next == FollowStatus::Unfollowed {
                        "已取消追更"
                    } else {
                        "已更新追更状态"
                    });
                },
            ),
            Some(Action::Folders) => self.manage_folders(d),
            Some(Action::Triple(s)) => {
                let data = d.data.get();
                let Some(target) = data.video.target() else {
                    return;
                };
                let episode = data.series().map(|s| s.selected);
                self.commit(
                    d,
                    move |app| engagement::triple(app, &target, episode, s),
                    move |(updated, confirmed)| {
                        self.record(updated);
                        d.player.message(if !confirmed {
                            self.read_status(d);
                            "已提交三连，正在核对投币状态"
                        } else if updated.liked && updated.coins > 0 && updated.favorited {
                            "三连成功"
                        } else {
                            "三连未全部完成，请检查互动状态"
                        });
                    },
                );
            }
            Some(action @ (Action::Watch | Action::Dislike)) => match self.status.get_untracked() {
                State::Ready(s) if matches!(action, Action::Watch) => {
                    let id = d.data.get().requested.id.clone();
                    self.commit(
                        d,
                        move |app| engagement::add_watch_later(app, &id, s.actor),
                        move |()| d.player.message("已加入稍后再看"),
                    );
                }
                State::Ready(s) => self.edit_video(d, s, Edit::Dislike),
                State::Guest => self.account_needed(d, false),
                _ => {
                    self.refresh(d);
                    d.player.message("正在读取互动状态");
                }
            },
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
        self.open.get() || self.report.get().is_some() || self.login.get() || self.composing.get()
    }
    pub(in crate::features::detail) fn key(self, d: Details, key: &str) -> bool {
        if self.report.get_untracked().is_some() {
            if key == "back" {
                self.report.set(None);
                dismiss_keyboard();
            }
            return true;
        }
        if self.review.get_untracked().is_some() {
            if key == "back" {
                self.review.set(None);
            }
            return true;
        }
        if self.composing.get_untracked() {
            if key == "back" && self.styling.get_untracked() {
                self.styling.set(false);
            } else if key == "back" {
                self.composing.set(false);
                dismiss_keyboard();
            }
            return true;
        }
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
            .child(when(
                move || self.review.get().is_some(),
                move || {
                    crate::kit::sheet::adaptive_sheet(
                        d.shell.ui_ctx,
                        crate::kit::sheet::SheetConfig::new("review-content", "作品评价")
                            .with_back(),
                        move || self.review.set(None),
                        scroll().flex_1().child(
                            text(move || self.review.get().unwrap_or_default())
                                .p(px(16.))
                                .text_size(px(16.))
                                .text_color(tokens::INK),
                        ),
                    )
                },
            ))
            .child(when(
                move || self.report.get().is_some(),
                move || {
                    crate::picker::filter_dialog(
                        d.shell,
                        self.reason,
                        "danmaku-reason",
                        crate::picker::Prompt::Save("补充举报原因", 100, self.field),
                        "请填写具体原因",
                        move || {
                            self.report.set(None);
                            dismiss_keyboard();
                        },
                        move |text| {
                            if let Some(key) = self.report.get_untracked()
                                && !text.trim().is_empty()
                            {
                                self.report.set(None);
                                dismiss_keyboard();
                                self.confirm_report(key, 11, text.trim().into());
                            }
                        },
                    )
                },
            ))
            .child(when(self.composing, move || {
                if !d.shell.tv {
                    return self.composer(d);
                }
                crate::picker::filter_dialog(
                    d.shell,
                    self.text,
                    "danmaku-input",
                    crate::picker::Prompt::Danmaku(self.field),
                    "输入内容后选择弹幕位置、字号与颜色",
                    move || {
                        self.composing.set(false);
                        dismiss_keyboard();
                    },
                    move |text| self.preview(d, text),
                )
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
