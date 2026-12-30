use super::*;
use crate::picker::{Choice, Picker};
use app_core::danmaku::{Draft, SendColor, SendMode, SendSize};
use app_core::pgc_reviews::{OwnShortReview, ReviewScore, SHORT_REVIEW_LIMIT, ShortReviewAction};
use app_core::{pgc::FollowStatus, video::CoinAmount};
use nsh_client::catalog::engagement::{self, Edit, Follow, Status};
use reviews::Reviews;

pub(super) fn season_verb(data: &Detail) -> &'static str {
    if data
        .series()
        .is_some_and(|s| s.info.kind == app_core::pgc::SeasonKind::Anime)
    {
        "追番"
    } else {
        "追剧"
    }
}

pub(super) use ui_nsh_widgets::detail::Action as Button;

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

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct DanmakuKey {
    cid: std::num::NonZeroU64,
    id: std::num::NonZeroU64,
}

#[derive(Clone)]
struct Triple {
    status: Status,
    target: app_core::video::VideoTarget,
    episode: Option<std::num::NonZeroU64>,
}

#[derive(Clone)]
enum Action {
    CopyRow(String),
    RowVote(DanmakuKey, bool),
    Recall(DanmakuKey, String),
    ConfirmRecall(DanmakuKey),
    Report(DanmakuKey),
    Reason(DanmakuKey, i32),
    Cancel,
    React(Button),
    Send(Draft, std::num::NonZeroU64, std::num::NonZeroU64),
    Style(Draft, std::num::NonZeroU64, std::num::NonZeroU64),
    Copy(String),
    ShareDm(app_core::messages::ShareCard),
    Qr,
    Compose,
    DanmakuList,
    Watch,
    Triple(Triple),
    Folders,
    Dislike,
    Notes,
    NoteEditor(String),
    ReportVideo(String),
    Web(String),
    Subscribe(engagement::Subscription, FollowStatus),
    Edit(Status, Edit),
    Author(std::num::NonZeroU64),
    Play(Target),
}

impl Action {
    fn icon(&self) -> &'static str {
        use crate::theme::icons::*;
        match self {
            Self::CopyRow(_) => COPY,
            Self::RowVote(..) | Self::Edit(_, Edit::Like) => THUMB,
            Self::Triple(_) => triple_icon(),
            Self::Recall(..) | Self::ConfirmRecall(_) => UNDO,
            Self::Report(_) | Self::ReportVideo(_) | Self::Reason(..) => FLAG,
            Self::Cancel => CLOSE,
            Self::React(button) => button.info().2,
            Self::Send(..) | Self::ShareDm(_) => SEND,
            Self::Style(..) => KEYWORD,
            Self::Copy(_) => LINK,
            Self::Qr => QR_CODE,
            Self::Compose => COMPOSE,
            Self::DanmakuList => DANMAKU_ON,
            Self::Watch => WATCH_LATER,
            Self::Folders => STAR,
            Self::Dislike | Self::Edit(_, Edit::Dislike) => DISLIKE,
            Self::Notes => NOTES,
            Self::NoteEditor(_) => EDIT,
            Self::Web(_) => EXTERNAL,
            Self::Subscribe(..) => HEART,
            Self::Edit(_, Edit::Coin(CoinAmount::Two) | Edit::CoinLike(CoinAmount::Two)) => {
                COINS_DOUBLE
            }
            Self::Edit(_, Edit::Coin(_) | Edit::CoinLike(_)) => COINS,
            Self::Edit(_, Edit::Folder { .. }) => FOLDER,
            Self::Author(_) => PROFILE,
            Self::Play(_) => PLAY,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum BalanceLoad {
    Loading,
    Ready(Option<app_core::space::account::CoinBalance>),
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CoinOrigin {
    Detail,
    Theater,
    Centered,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CoinSheet {
    status: Status,
    origin: CoinOrigin,
}

#[derive(Clone, Copy)]
pub(in crate::features::detail) struct Panel {
    status: Signal<State<Status>>,
    pub(super) triple_motion: widgets::TripleMotion,
    follow: Signal<State<Follow>>,
    subscription: Signal<State<engagement::Subscription>>,
    watch_later: Signal<Option<bool>>,
    pub(super) counts: Signal<[i64; 3]>,
    pub(super) header_height: Stored<f32>,
    pub(super) followers: Signal<Option<u64>>,
    pub(super) tags: Signal<Vec<String>>,
    read: Task,
    owner_read: Task,
    folders: Task,
    coin_balance_task: Task,
    write: Task,
    busy: Signal<bool>,
    menu: Picker,
    actions: Stored<Vec<Action>>,
    open: Signal<bool>,
    coin_anchor: ElementRef,
    theater_coin_anchor: ElementRef,
    coin_picker: Signal<Option<CoinSheet>>,
    coin_balance: Signal<BalanceLoad>,
    coin_also_like: Signal<bool>,
    coin_focus: Signal<usize>,
    reviews: Reviews,
    share_card: Signal<Option<app_core::messages::ShareCard>>,
    own_review: Signal<Option<OwnShortReview>>,
    review_editor: Signal<bool>,
    review_score: Signal<Option<ReviewScore>>,
    review_text: Signal<String>,
    review_share: Signal<bool>,
    review_notice: Signal<String>,
    review_field: ElementRef,
    report: Signal<Option<DanmakuKey>>,
    reason: Signal<String>,
    pub(super) composing: Signal<bool>,
    styling: Signal<bool>,
    text: Signal<String>,
    field: ElementRef,
    login: Signal<bool>,
    liked_danmaku: Signal<std::collections::HashSet<DanmakuKey>>,
}

impl Panel {
    pub(in crate::features::detail) fn new(shell: Shell) -> Self {
        Self {
            status: signal(State::Loading),
            triple_motion: widgets::TripleMotion::default(),
            follow: signal(State::Loading),
            subscription: signal(State::Loading),
            watch_later: signal(None),
            counts: signal([0; 3]),
            header_height: stored(0.),
            followers: signal(None),
            tags: signal(Vec::new()),
            read: Task::new(),
            owner_read: Task::new(),
            folders: Task::new(),
            coin_balance_task: Task::new(),
            write: Task::new(),
            busy: signal(false),
            menu: Picker::for_shell(shell),
            actions: stored(Vec::new()),
            open: signal(false),
            coin_anchor: element_ref(),
            theater_coin_anchor: element_ref(),
            coin_picker: signal(None),
            coin_balance: signal(BalanceLoad::Loading),
            coin_also_like: signal(true),
            coin_focus: signal(0),
            reviews: Reviews::new(),
            share_card: signal_with(None, SignalEquals::Never),
            own_review: signal_with(None, SignalEquals::Never),
            review_editor: signal(false),
            review_score: signal(None),
            review_text: signal(String::new()),
            review_share: signal(false),
            review_notice: signal(String::new()),
            review_field: element_ref(),
            report: signal(None),
            reason: signal(String::new()),
            composing: signal(false),
            styling: signal(false),
            text: signal(String::new()),
            field: element_ref(),
            login: signal(false),
            liked_danmaku: signal(std::collections::HashSet::new()),
        }
    }

    pub(super) fn coin_anchor(self) -> ElementRef {
        self.coin_anchor
    }

    pub(super) fn theater_coin_anchor(self) -> ElementRef {
        self.theater_coin_anchor
    }

    pub(in crate::features::detail) fn bind(self, d: Details) {
        let tags = Task::new();
        let fans = Task::new();
        effect(move || {
            let epoch = d.shell.identity_epoch.get();
            untracked(|| {
                self.triple_motion.reset();
                self.folders.cancel();
                self.coin_balance_task.cancel();
                self.coin_picker.set(None);
                self.coin_balance.set(BalanceLoad::Loading);
                self.reviews.reset();
                self.own_review.set(None);
                self.review_editor.set(false);
                self.review_score.set(None);
                self.review_text.set(String::new());
                self.review_share.set(false);
                self.review_notice.set(String::new());
                self.report.set(None);
                self.reason.set(String::new());
                self.composing.set(false);
                self.text.set(String::new());
                self.open.set(false);
                self.share_card.set(None);
                self.busy.set(false);
                self.counts.set([0; 3]);
                self.tags.set(Vec::new());
                self.followers.set(None);
                let in_watch_later = d
                    .browser
                    .is_some_and(|b| b.has_watch_later_video(&d.data.get().video.bvid));
                self.watch_later.set(in_watch_later.then_some(true));
                self.liked_danmaku.update(std::collections::HashSet::clear);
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
                if d.data.get().local().is_none() && !d.data.get().is_course() {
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

    #[cfg(test)]
    pub(super) fn set_guest_for_test(self) {
        self.read.cancel();
        self.status.set(State::Guest);
    }

    #[cfg(test)]
    pub(super) fn set_ready_for_test(self, status: Status) {
        self.read.cancel();
        self.status.set(State::Ready(status));
    }

    #[cfg(test)]
    pub(super) fn set_coin_balance_for_test(
        self,
        balance: Option<app_core::space::account::CoinBalance>,
    ) {
        self.coin_balance_task.cancel();
        self.coin_balance.set(BalanceLoad::Ready(balance));
    }

    #[cfg(test)]
    pub(super) fn set_danmaku_liked_for_test(
        self,
        cid: std::num::NonZeroU64,
        id: std::num::NonZeroU64,
        liked: bool,
    ) {
        let key = DanmakuKey { cid, id };
        self.liked_danmaku.update(|set| {
            if liked {
                set.insert(key);
            } else {
                set.remove(&key);
            }
        });
    }

    pub(super) fn adjusted_count(
        self,
        button: Button,
        stats: Option<&app_core::video::VideoStats>,
        tablet: bool,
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
            .map_or_else(
                || button.info().1.into(),
                |n| {
                    if tablet && n < 10_000 {
                        ui_model::format::grouped_count(n)
                    } else {
                        number(n)
                    }
                },
            )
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

    pub(super) fn follow_status(self) -> Option<FollowStatus> {
        match self.subscription.get() {
            State::Ready(s) => Some(s.status),
            _ => None,
        }
    }

    pub(super) fn subscription_loading(self) -> bool {
        matches!(self.subscription.get(), State::Loading)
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
        let (entries, actions) = rows
            .into_iter()
            .map(|(choice, action)| (choice.icon(action.icon()), action))
            .unzip();
        self.actions.replace(actions);
        self.menu.set(title, entries, Some(0));
        self.open.set(true);
    }

    fn account_needed(self, d: Details) {
        d.action_login();
    }

    pub(super) fn row_menu(self, d: Details, index: usize) {
        let rows = d.player.danmaku_rows();
        let Some(row) = rows.get(index) else { return };
        let mut items = Vec::new();
        if d.shell.caps.clipboard {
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
            if row.own {
                items.push((
                    Choice::new("撤回弹幕", "", false),
                    Action::Recall(key, row.text.clone()),
                ));
            }
            let liked = self.liked_danmaku.with_untracked(|set| set.contains(&key));
            items.push((
                Choice::new(if liked { "取消点赞" } else { "点赞" }, "", liked),
                Action::RowVote(key, !liked),
            ));
            items.push((Choice::new("举报", "", false), Action::Report(key)));
        }
        if !items.is_empty() {
            self.present("弹幕操作", items);
        }
    }

    pub(super) fn request_recall(self, d: Details, index: usize) {
        let rows = d.player.danmaku_rows();
        let Some(row) = rows.get(index) else { return };
        if !row.own {
            return;
        }
        let Ok(cid) = d.player.active_clip().cid(&d.data.get()) else {
            return;
        };
        self.confirm_recall(DanmakuKey { cid, id: row.id }, row.text.clone());
    }

    fn confirm_recall(self, key: DanmakuKey, text: String) {
        self.present(
            "撤回这条弹幕？",
            vec![
                (Choice::new("取消", "", false), Action::Cancel),
                (
                    Choice::new("确认撤回", text, false),
                    Action::ConfirmRecall(key),
                ),
            ],
        );
    }

    fn recall_row(self, d: Details, key: DanmakuKey) {
        let Some(actor) = self.actor(d) else { return };
        let data = d.data.get();
        if d.player.active_clip().cid(&data).ok() != Some(key.cid) {
            return d.player.message("分集已切换，请重新选择弹幕");
        }
        self.commit(
            d,
            move |app| {
                nsh_client::comments::recall_danmaku(app, &data.video.bvid, key.cid, key.id, actor)
            },
            move |_| {
                d.player.recall_danmaku_local(key.id);
                d.player.message("弹幕已撤回");
            },
        );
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
        let vote = match action {
            app_core::danmaku::Action::Like(like) => Some(like),
            app_core::danmaku::Action::Report { .. } | app_core::danmaku::Action::Recall => None,
        };
        self.commit(
            d,
            move |app| {
                engagement::react_to_danmaku(app, &data.video.bvid, key.cid, key.id, action, actor)
            },
            move |result| {
                if let Some(like) = vote {
                    self.liked_danmaku.update(|set| {
                        if like {
                            set.insert(key);
                        } else {
                            set.remove(&key);
                        }
                    });
                }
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

    fn submit_report(self, d: Details, key: DanmakuKey, reason: i32, detail: String) {
        self.row_action(
            d,
            key,
            app_core::danmaku::Action::Report { reason, detail },
            "举报已提交",
        );
    }

    pub(super) fn shortcut(self, d: Details, action: ui_model::shortcuts::Shortcut) -> bool {
        use ui_model::shortcuts::Shortcut;
        if !d.shell.policy_untracked().is_tablet() || self.busy.get_untracked() {
            return false;
        }
        match action {
            Shortcut::Like => self.tap(d, Button::Like),
            Shortcut::Coin => self.tap_coin(
                d,
                if d.theater_sidebar_visible() {
                    CoinOrigin::Theater
                } else {
                    CoinOrigin::Detail
                },
            ),
            Shortcut::Favorite => self.tap(d, Button::Favorite),
            Shortcut::ToggleOwnerFollow if d.data.get().series().is_some() => {
                self.tap(d, Button::Subscribe)
            }
            Shortcut::ToggleOwnerFollow if d.author().is_some() => self.tap(d, Button::Follow),
            Shortcut::WatchLater if d.data.get().is_upload() => {
                self.toggle_watch_later(d, true);
            }
            Shortcut::ComposeDanmaku => self.compose(d),
            _ => return false,
        }
        true
    }

    fn share_card_for_detail(d: Details, address: &str) -> Option<app_core::messages::ShareCard> {
        use app_core::messages::{ShareCard, ShareSource};
        let data = d.data.get();
        if let Some(series) = data.series()
            && series.info.kind != app_core::pgc::SeasonKind::Course
            && let Some(ep) = series.episode(series.active_index())
        {
            return Some(ShareCard {
                title: format!("{} · {}", series.info.title, ep.title),
                description: series.info.description.clone(),
                cover: ep.cover.clone().or_else(|| series.info.cover.clone()),
                url: app_core::pgc::SeasonLink::Episode(ep.id).address(),
                source: ShareSource::Season(ep.id),
            });
        }
        let aid = data.video.aid?;
        Some(ShareCard {
            title: data.video.title.clone(),
            description: data.video.description.clone(),
            cover: data.video.cover.clone(),
            url: address.to_owned(),
            source: ShareSource::Video(aid),
        })
    }

    pub(super) fn share(self, d: Details) {
        let Some(address) = d.player.public_address(None) else {
            return d.player.message("当前视频没有可分享的链接");
        };
        let mut rows = vec![];
        if !d.shell.tv
            && d.shell.caps.secure_storage
            && let Some(card) = Self::share_card_for_detail(d, &address)
        {
            rows.push((
                Choice::new("通过私信分享", "", false),
                Action::ShareDm(card),
            ));
        }
        if d.shell.caps.clipboard {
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
            State::Guest => self.account_needed(d),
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
                        crate::kit::transition::panel(ctx)
                            .w_full()
                            .max_w(px(314.))
                            .bg(tokens::POPOVER)
                            .rounded(px(tokens::radius::MD))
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
                            .rounded(px(tokens::radius::MD))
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
                                    .rounded(px(tokens::radius::SM))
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
        let sent_draft = draft.clone();
        self.commit(
            d,
            move |app| engagement::send(app, &data.video.bvid, cid, &draft, actor),
            move |sent| {
                self.text.set(String::new());
                let mode = match sent_draft.mode {
                    SendMode::Scroll => app_core::danmaku::Mode::Scroll,
                    SendMode::Top => app_core::danmaku::Mode::Top,
                    SendMode::Bottom => app_core::danmaku::Mode::Bottom,
                };
                let color = match sent_draft.color {
                    SendColor::Rgb(rgb) => rgb,
                    SendColor::Vip => 0xffffff,
                };
                d.player.record_sent_danmaku(app_core::danmaku::Danmaku {
                    id: sent.id,
                    position: sent_draft.position,
                    mode,
                    font_size: std::num::NonZeroU32::new(match sent_draft.size {
                        SendSize::Small => 18,
                        SendSize::Standard => 25,
                    }),
                    color,
                    colorful: matches!(sent_draft.color, SendColor::Vip),
                    likes: 0,
                    user_hash: Some(app_core::danmaku::UserHash::from_uid(actor)),
                    text: sent_draft.text,
                    advanced: None,
                    picture: sent.picture,
                    weight: 10,
                });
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

    fn watch_later_choice(state: Option<bool>) -> Choice {
        match state {
            Some(true) => Choice::new("移出稍后再看", "", true),
            Some(false) => Choice::new("加入稍后再看", "", false),
            None => Choice::new("稍后再看", "加入或移出", false),
        }
    }

    fn toggle_watch_later(self, d: Details, force_toggle: bool) {
        let Some(actor) = self.actor(d) else { return };
        let data = d.data.get();
        let bvid = data.video.bvid.clone();
        let known = if force_toggle {
            None
        } else {
            self.watch_later.get_untracked()
        };
        let finish = move |added: bool| {
            self.watch_later.set(Some(added));
            if let Some(browser) = d.browser {
                if added {
                    browser.watch_later_changed();
                } else {
                    browser.watch_later_removed_video(&bvid);
                }
            }
            d.player.message(if added {
                "已加入稍后再看"
            } else {
                "已移出稍后再看"
            });
        };
        if let Some(in_list) = known {
            let id = data.requested.id.clone();
            self.commit(
                d,
                move |app| {
                    if in_list {
                        engagement::remove_watch_later(app, &id, actor)
                    } else {
                        engagement::add_watch_later(app, &id, actor)
                    }
                },
                move |()| finish(!in_list),
            );
        } else if let Some(target) = data.video.target() {
            self.commit(
                d,
                move |app| engagement::toggle_watch_later(app, &target, actor),
                finish,
            );
        } else {
            let id = data.requested.id.clone();
            self.commit(
                d,
                move |app| engagement::add_watch_later(app, &id, actor),
                move |()| finish(true),
            );
        }
    }

    pub(super) fn note_editor_choice_for_video(
        supported: bool,
        is_upload: bool,
        video: &app_core::VideoDetail,
    ) -> Option<(Choice, String)> {
        notes::editor_url_for_video(supported, is_upload, video)
            .map(|url| (Choice::new("新建/编辑笔记", "", false), url))
    }

    fn note_editor_choice(supported: bool, detail: &Detail) -> Option<(Choice, String)> {
        Self::note_editor_choice_for_video(supported, detail.is_upload(), &detail.video)
    }

    fn video_menu(self, d: Details) {
        let mut items = vec![
            (
                Self::watch_later_choice(self.watch_later.get_untracked()),
                Action::Watch,
            ),
            (Choice::new("选择收藏夹", "", false), Action::Folders),
        ];
        items.push((Choice::new("发送弹幕", "", false), Action::Compose));
        if d.workspace.phone().is_some() && !d.player.audio_only() {
            items.push((Choice::new("弹幕列表", "", false), Action::DanmakuList));
        }
        if d.workspace.notes().is_some() {
            items.push((Choice::new("查看笔记", "", false), Action::Notes));
        }
        if let Some((choice, url)) =
            Self::note_editor_choice(!d.shell.policy_untracked().is_tv(), &d.data.get())
        {
            items.push((choice, Action::NoteEditor(url)));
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
                Choice::new("举报视频", "", false),
                Action::ReportVideo(target.report_url()),
            ));
        }
        self.present("更多操作", items);
    }

    pub(super) fn hold_to_triple(self, d: Details, target: View) -> View {
        self.triple_motion.hold(
            target,
            move || {
                d.shell.note_touch_input();
                let request = self.prepare_triple(d)?;
                crate::kit::trigger_haptic(
                    d.shell.policy_untracked(),
                    Haptic::Impact(HapticImpact::Light),
                );
                Some(request)
            },
            move |request| self.submit_triple(d, request),
        )
    }

    fn prepare_triple(self, d: Details) -> Option<Triple> {
        if self.busy.get_untracked() {
            return None;
        }
        match self.status.get_untracked() {
            State::Ready(s) if s.liked && s.coins > 0 && s.favorited => {
                d.player.message("已完成三连");
                None
            }
            State::Ready(status) => {
                let data = d.data.get();
                Some(Triple {
                    status,
                    target: data.video.target()?,
                    episode: data.series().map(|s| s.selected),
                })
            }
            State::Guest => {
                self.account_needed(d);
                None
            }
            _ => {
                self.refresh(d);
                d.player.message("正在读取互动状态");
                None
            }
        }
    }

    fn submit_triple(self, d: Details, request: Triple) {
        let Triple {
            status: s,
            target,
            episode,
        } = request;
        let data = d.data.get();
        if self.busy.get_untracked()
            || self.status.get_untracked() != State::Ready(s)
            || data.video.target().as_ref() != Some(&target)
            || data.series().map(|s| s.selected) != episode
        {
            self.triple_motion.reset();
            return;
        }
        self.triple_motion.pending();
        self.commit(
            d,
            move |app| engagement::triple(app, &target, episode, s),
            move |(updated, confirmed)| {
                self.triple_motion.finish(
                    updated.liked && !s.liked,
                    updated.coins.saturating_sub(s.coins),
                    updated.favorited && !s.favorited,
                );
                self.record(updated);
                if confirmed && updated.liked && updated.coins > 0 && updated.favorited {
                    crate::kit::trigger_haptic(
                        d.shell.policy_untracked(),
                        Haptic::Notification(HapticNotification::Success),
                    );
                }
                d.player.message(if !confirmed {
                    self.read_status(d);
                    "已提交三连，正在核对投币状态"
                } else if updated.liked && updated.coins > 0 && updated.favorited {
                    if s.liked || s.coins > 0 || s.favorited {
                        "已补齐三连"
                    } else {
                        "三连成功"
                    }
                } else {
                    "三连未全部完成，请检查互动状态"
                });
            },
        );
    }

    pub(super) fn triple(self, d: Details) {
        if let Some(s) = self.prepare_triple(d) {
            self.present(
                "一键三连",
                vec![
                    (Choice::new("取消", "", false), Action::Cancel),
                    (
                        Choice::new("确认三连", "点赞、投币并收藏，投币不可撤回", false),
                        Action::Triple(s),
                    ),
                ],
            );
        }
    }

    fn apply_subscription(self, d: Details, old: FollowStatus, updated: engagement::Subscription) {
        let verb = season_verb(&d.data.get());
        self.subscription.set(State::Ready(updated));
        if let Some(browser) = d.browser {
            browser.follows_changed();
        }
        d.player.message(match updated.status {
            FollowStatus::Unfollowed => "已取消追更".to_owned(),
            FollowStatus::Watching if old == FollowStatus::Unfollowed => {
                format!("已{verb} · {}", updated.status.label())
            }
            _ => "已更新追更状态".to_owned(),
        });
    }

    fn submit_subscribe(self, d: Details, old: engagement::Subscription, next: FollowStatus) {
        self.commit(
            d,
            move |app| engagement::subscribe(app, old, next),
            move |updated| self.apply_subscription(d, old.status, updated),
        );
    }

    pub(super) fn tap_theater_coin(self, d: Details) {
        self.tap_coin(d, CoinOrigin::Theater);
    }

    fn tap_coin(self, d: Details, origin: CoinOrigin) {
        if self.busy.get_untracked() {
            return;
        }
        let status = match self.status.get_untracked() {
            State::Ready(s) => s,
            State::Guest => return self.account_needed(d),
            State::Loading => return d.player.message("正在读取互动状态"),
            State::Failed => {
                self.read_status(d);
                return d.player.message("互动状态读取失败，正在重试");
            }
        };
        self.open_coin(d, status, origin);
    }

    fn open_coin(self, d: Details, status: Status, origin: CoinOrigin) {
        if !CoinAmount::One.fits(status.coins) {
            d.player.message("已达投币上限");
            return;
        }
        self.open.set(false);
        self.coin_also_like.set(true);
        self.coin_focus.set(0);
        self.coin_balance.set(BalanceLoad::Loading);
        self.coin_picker.set(Some(CoinSheet { status, origin }));
        let epoch = d.shell.identity_epoch.get_untracked();
        let actor = status.actor;
        d.shell.load(
            self.coin_balance_task,
            Priority::Interactive,
            move |app| engagement::coin_balance(app, actor),
            move |result| {
                if epoch != d.shell.identity_epoch.get_untracked()
                    || self.coin_picker.get_untracked().is_none()
                {
                    return;
                }
                self.coin_balance.set(match result {
                    Ok(balance) => BalanceLoad::Ready(balance),
                    Err(_) => BalanceLoad::Failed,
                });
            },
        );
    }

    fn close_coin(self) {
        self.coin_balance_task.cancel();
        self.coin_picker.set(None);
    }

    fn coin_choice(self, status: Status, amount: CoinAmount) -> ui_model::detail::CoinChoice {
        let balance = match self.coin_balance.get() {
            BalanceLoad::Ready(balance) => balance,
            _ => None,
        };
        ui_model::detail::CoinChoice::evaluate(Some(status.coins), balance, amount)
    }

    fn submit_coin(self, d: Details, amount: CoinAmount) {
        let Some(sheet) = self.coin_picker.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        let balance = match self.coin_balance.get_untracked() {
            BalanceLoad::Ready(balance) => balance,
            _ => None,
        };
        match ui_model::detail::CoinChoice::evaluate(Some(sheet.status.coins), balance, amount) {
            ui_model::detail::CoinChoice::Waiting => return,
            ui_model::detail::CoinChoice::Available => {}
            ui_model::detail::CoinChoice::Insufficient => {
                d.player.message("硬币余额不足。");
                return;
            }
            ui_model::detail::CoinChoice::Limit { remaining: 0 } => {
                self.close_coin();
                d.player.message("已达投币上限");
                return;
            }
            ui_model::detail::CoinChoice::Limit { .. } => return,
        }
        let also_like = !sheet.status.liked && self.coin_also_like.get_untracked();
        self.close_coin();
        let edit = if also_like {
            Edit::CoinLike(amount)
        } else {
            Edit::Coin(amount)
        };
        self.edit_video(d, sheet.status, edit);
    }

    pub(super) fn tap(self, d: Details, button: Button) {
        if self.busy.get_untracked() {
            return;
        }
        match button {
            Button::More => return self.video_menu(d),
            Button::Reviews => return self.reviews.open(d),
            Button::Subscribe => {
                return match self.subscription.get_untracked() {
                    State::Ready(s) if s.status == FollowStatus::Unfollowed => {
                        self.submit_subscribe(d, s, FollowStatus::Watching);
                    }
                    State::Ready(s) => {
                        let verb = season_verb(&d.data.get());
                        let mut choices: Vec<_> = FollowStatus::FOLLOWING
                            .into_iter()
                            .map(|next| {
                                (
                                    Choice::new(next.label(), "", s.status == next),
                                    Action::Subscribe(s, next),
                                )
                            })
                            .collect();
                        choices.push((
                            Choice::new(format!("取消{verb}"), "", false),
                            Action::Subscribe(s, FollowStatus::Unfollowed),
                        ));
                        self.present("追更状态", choices)
                    }
                    State::Guest => self.account_needed(d),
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
                State::Ready(s) => return self.edit_follow(d, s),
                State::Guest => return self.account_needed(d),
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
            State::Guest => return self.account_needed(d),
            State::Loading => return d.player.message("正在读取互动状态"),
            State::Failed => {
                self.read_status(d);
                return d.player.message("互动状态读取失败，正在重试");
            }
        };
        match button {
            Button::Like => self.edit_video(d, status, Edit::Like),
            Button::Coin => self.open_coin(d, status, CoinOrigin::Detail),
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
                if rows.is_empty() {
                    d.player.message(title);
                } else {
                    self.present(title, rows);
                }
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
                let positive = match edit {
                    Edit::Like => updated.liked,
                    Edit::CoinLike(_) | Edit::Coin(_) => true,
                    Edit::Folder { selected, .. } => !selected,
                    Edit::Dislike => false,
                };
                if positive {
                    crate::kit::trigger_haptic(
                        d.shell.policy_untracked(),
                        Haptic::Impact(HapticImpact::Light),
                    );
                }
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
            if result.is_err() {
                self.triple_motion.reset();
            }
            match result {
                Ok(value) => done(value),
                Err(RequestError::SignIn(_)) => self.account_needed(d),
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
            Some(Action::Recall(key, text)) => self.confirm_recall(key, text),
            Some(Action::ConfirmRecall(key)) => self.recall_row(d, key),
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
            Some(Action::Reason(key, reason)) => self.submit_report(d, key, reason, String::new()),
            Some(Action::Copy(address)) => d.player.copy_address(address, false),
            Some(Action::ShareDm(card)) => self.share_card.set(Some(card)),
            Some(Action::Qr) => d.player.share_video(),
            Some(Action::React(Button::Share)) => self.share(d),
            Some(Action::React(Button::Coin)) => self.tap_coin(d, CoinOrigin::Centered),
            Some(Action::React(button)) => self.tap(d, button),
            Some(Action::Compose) => self.compose(d),
            Some(Action::DanmakuList) => {
                d.switch(Tab::Danmaku);
                if d.workspace.phone().is_some() {
                    d.focus.set(Focus::Tab(0));
                }
            }
            Some(Action::Style(draft, actor, cid)) => self.style(draft, actor, cid),
            Some(Action::Send(draft, actor, cid)) => self.send_draft(d, draft, actor, cid),
            Some(Action::Notes) => {
                if d.split_recommendations() {
                    d.toggle_notes()
                } else {
                    d.switch(Tab::Notes);
                    if d.workspace.phone().is_some() {
                        d.focus.set(Focus::Tab(0));
                    }
                }
            }
            Some(Action::NoteEditor(url)) => {
                d.shell.open_web(
                    crate::features::web::WebRequest::bilibili(url)
                        .title("新建/编辑笔记")
                        .on_close(move || d.refresh_notes())
                        .on_error(move |msg| d.player.message(msg.to_owned())),
                );
            }
            Some(Action::ReportVideo(url)) => {
                d.shell.open_web(
                    crate::features::web::WebRequest::bilibili(url)
                        .title("举报视频")
                        .on_error(move |msg| d.player.message(msg.to_owned())),
                );
            }
            Some(Action::Web(url)) => {
                d.shell.open_external_url(
                    url,
                    Some(std::rc::Rc::new(move |msg| {
                        d.player.message(msg.to_owned())
                    })),
                );
            }
            Some(Action::Subscribe(old, next)) if old.status != next => {
                self.submit_subscribe(d, old, next);
            }
            Some(Action::Folders) => self.manage_folders(d),
            Some(Action::Triple(s)) => self.submit_triple(d, s),
            Some(Action::Watch) => self.toggle_watch_later(d, false),
            Some(Action::Dislike) => match self.status.get_untracked() {
                State::Ready(s) => self.edit_video(d, s, Edit::Dislike),
                State::Guest => self.account_needed(d),
                _ => {
                    self.refresh(d);
                    d.player.message("正在读取互动状态");
                }
            },
            Some(Action::Edit(status, edit)) => self.edit_video(d, status, edit),
            Some(Action::Play(target)) => d.text_action(nsh_client::rich::Action::Open(target)),
            Some(Action::Author(id)) => {
                d.text_action(nsh_client::rich::Action::Open(Target::Creator(id.into())))
            }
            _ => {}
        }
    }

    #[cfg(test)]
    pub(super) fn test_set_subscription(
        self,
        value: Option<engagement::Subscription>,
        guest: bool,
    ) {
        self.owner_read.cancel();
        self.subscription.set(match value {
            Some(v) => State::Ready(v),
            None if guest => State::Guest,
            None => State::Failed,
        });
    }

    #[cfg(test)]
    pub(super) fn test_set_status(self, value: Option<Status>, guest: bool) {
        self.read.cancel();
        self.status.set(match value {
            Some(v) => State::Ready(v),
            None if guest => State::Guest,
            None => State::Failed,
        });
    }

    #[cfg(test)]
    pub(super) fn test_apply_subscription(
        self,
        d: Details,
        old: FollowStatus,
        updated: engagement::Subscription,
    ) {
        self.owner_read.cancel();
        self.apply_subscription(d, old, updated);
    }

    #[cfg(test)]
    pub(super) fn test_reviews(self) -> Reviews {
        self.reviews
    }

    #[cfg(test)]
    pub(super) fn test_busy(self) -> bool {
        self.busy.get_untracked()
    }

    #[cfg(test)]
    pub(super) fn test_login_open(self) -> bool {
        self.login.get_untracked()
    }

    #[cfg(test)]
    pub(super) fn test_clear_busy(self) {
        self.write.cancel();
        self.coin_balance_task.cancel();
        self.busy.set(false);
        self.open.set(false);
        self.coin_picker.set(None);
        self.login.set(false);
    }

    pub(in crate::features::detail) fn visible(self) -> bool {
        self.open.get()
            || self.coin_picker.get().is_some()
            || self.reviews.visible()
            || self.share_card.get().is_some()
            || self.report.get().is_some()
            || self.login.get()
            || self.composing.get()
            || self.review_editor.get()
    }
    pub(in crate::features::detail) fn key(self, d: Details, key: &str) -> bool {
        if self.share_card.get_untracked().is_some() {
            if key == "back" {
                self.share_card.set(None);
                dismiss_keyboard();
            }
            return true;
        }
        if self.review_editor.get_untracked() {
            if key == "back" {
                self.review_editor.set(false);
                dismiss_keyboard();
            }
            return true;
        }
        if self.report.get_untracked().is_some() {
            if key == "back" {
                self.report.set(None);
                dismiss_keyboard();
            }
            return true;
        }
        if self.reviews.key(d, key) {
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
        if let Some(sheet) = self.coin_picker.get_untracked() {
            let has_like_toggle = !sheet.status.liked;
            let two_available = CoinAmount::Two.fits(sheet.status.coins);
            let at = self.coin_focus.get_untracked();
            match key {
                "back" => self.close_coin(),
                "left" => {
                    d.shell.note_key_event(key);
                    if at == 1 {
                        self.coin_focus.set(0);
                    }
                }
                "right" => {
                    d.shell.note_key_event(key);
                    if at == 0 && two_available {
                        self.coin_focus.set(1);
                    }
                }
                "down" => {
                    d.shell.note_key_event(key);
                    if has_like_toggle && at < 2 {
                        self.coin_focus.set(2);
                    }
                }
                "up" => {
                    d.shell.note_key_event(key);
                    if at == 2 {
                        self.coin_focus.set(0);
                    }
                }
                "tab" => {
                    d.shell.note_key_event(key);
                    let next = match at {
                        0 if two_available => 1,
                        0 | 1 if has_like_toggle => 2,
                        _ => 0,
                    };
                    self.coin_focus.set(next);
                }
                "shiftTab" => {
                    d.shell.note_key_event(key);
                    let next = match at {
                        2 if two_available => 1,
                        2 | 1 => 0,
                        0 if has_like_toggle => 2,
                        0 if two_available => 1,
                        _ => 0,
                    };
                    self.coin_focus.set(next);
                }
                "ok" => {
                    d.shell.note_key_event(key);
                    match at {
                        0 => self.submit_coin(d, CoinAmount::One),
                        1 => self.submit_coin(d, CoinAmount::Two),
                        2 if has_like_toggle => self.coin_also_like.update(|v| *v = !*v),
                        _ => {}
                    }
                }
                "1" => self.submit_coin(d, CoinAmount::One),
                "2" => self.submit_coin(d, CoinAmount::Two),
                _ => {}
            }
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
            .child(dynamic(move || {
                let sheet = self.coin_picker.get()?;
                Some(untracked(move || self.coin_popover(d, sheet)))
            }))
            .child(self.reviews.layer(d))
            .child(dynamic(move || {
                let card = self.share_card.get()?;
                Some(untracked(move || {
                    crate::features::feed::notifications::share_modal(
                        d.shell,
                        card,
                        move || self.share_card.set(None),
                        move |msg| d.player.message(msg.to_owned()),
                    )
                }))
            }))
            .child(when(self.review_editor, move || {
                self.review_editor_sheet(d)
            }))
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
                                self.submit_report(d, key, 11, text.trim().into());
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

    fn coin_popover(self, d: Details, sheet: CoinSheet) -> View {
        use ui_model::detail::CoinChoice;
        let ctx = d.shell.ui_ctx;
        let tv = d.shell.tv;
        let status = sheet.status;
        let dismiss = move || self.close_coin();
        let hairline = move || px(1. / pixel_ratio().max(1.));
        let pad = if tv { 18. } else { 14. };
        let gap = if tv { 14. } else { 12. };

        let anchor = if tv {
            None
        } else {
            match sheet.origin {
                CoinOrigin::Detail
                    if !d.player_fills_window() && self.coin_anchor.node().is_some() =>
                {
                    Some(self.coin_anchor)
                }
                CoinOrigin::Theater if self.theater_coin_anchor.node().is_some() => {
                    Some(self.theater_coin_anchor)
                }
                _ => None,
            }
        };

        let width = move || {
            let policy = ctx.get();
            let target: f32 = if policy.is_tv() { 360. } else { 264. };
            let margin = if policy.is_tv() { 48. } else { 24. };
            px(target.min((policy.safe_width() - margin).max(220.)))
        };

        let header = view()
            .w_full()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                text("投币支持 UP 主")
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).card_title))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens::INK)
                    .number_of_lines(1),
            )
            .child(
                text(move || match self.coin_balance.get() {
                    BalanceLoad::Ready(Some(balance)) => format!("余额 {balance}"),
                    BalanceLoad::Loading => "余额查询中…".to_owned(),
                    BalanceLoad::Ready(None) | BalanceLoad::Failed => "余额暂不可用".to_owned(),
                })
                .test_id("coin-balance")
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                .text_color(tokens::MUTED)
                .number_of_lines(1),
            );

        let options = view()
            .w_full()
            .flex_row()
            .gap(px(if tv { 12. } else { 10. }))
            .children(
                [(0usize, CoinAmount::One), (1usize, CoinAmount::Two)]
                    .into_iter()
                    .map(move |(slot, amount)| {
                        let count = amount.count();
                        let choice = move || self.coin_choice(status, amount);
                        let enabled = move || {
                            !self.busy.get()
                                && matches!(
                                    choice(),
                                    CoinChoice::Available | CoinChoice::Insufficient
                                )
                        };
                        let dimmed = move || !enabled() || choice() == CoinChoice::Insufficient;
                        let focused = move || self.coin_focus.get() == slot;
                        let ring = move || shows_focus(ctx.get(), focused());
                        let glyph = if count == 2 { COINS_DOUBLE } else { COINS };
                        let tint = move || {
                            if ring() {
                                tokens::ACCENT.rgba()
                            } else {
                                tokens::INK.rgba()
                            }
                        };
                        view()
                            .test_id(if count == 1 {
                                "coin-amount-1"
                            } else {
                                "coin-amount-2"
                            })
                            .flex_1()
                            .min_w_0()
                            .h(px(if tv { 96. } else { 78. }))
                            .px(px(8.))
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(if tv { 6. } else { 4. }))
                            .rounded(px(tokens::radius::MD))
                            .border(move || {
                                px(if ring() {
                                    focus_border_width(ctx.get())
                                } else {
                                    1.
                                })
                            })
                            .border_color(move || {
                                if ring() {
                                    tokens::FOCUS_RING.rgba()
                                } else {
                                    tokens::BORDER.rgba()
                                }
                            })
                            .bg(move || {
                                if ring() {
                                    tokens::FOCUS_SURFACE.rgba()
                                } else {
                                    tokens::SURFACE.rgba()
                                }
                            })
                            .hover(move |s| {
                                s.border_color(tokens::ACCENT.rgba())
                                    .bg(tokens::ACCENT.rgba().opacity(0.10))
                            })
                            .active(|s| s.bg(tokens::PRESSED))
                            .disabled(move || !enabled())
                            .opacity(move || if dimmed() { 0.5_f32 } else { 1. })
                            .role(AccessibilityRole::Button)
                            .label(move || {
                                format!("投 {count} 枚硬币，{}", choice().subtitle(count))
                            })
                            .accessibility_state(move || AccessibilityState {
                                disabled: !enabled(),
                                ..selection(ring())
                            })
                            .on_press(move || {
                                d.shell.note_touch_input();
                                self.submit_coin(d, amount);
                            })
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.))
                                    .child(icon(glyph, if tv { 22. } else { 18. }, tint))
                                    .child(
                                        text(format!("{count} 枚"))
                                            .text_size(move || {
                                                px(TypeScale::for_distance(ctx.get().distance).body)
                                            })
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(tint)
                                            .number_of_lines(1),
                                    ),
                            )
                            .child(
                                text(move || choice().subtitle(count))
                                    .text_size(move || {
                                        px(if tv {
                                            TypeScale::for_distance(ctx.get().distance).meta
                                        } else {
                                            11.5
                                        })
                                    })
                                    .text_color(tokens::MUTED)
                                    .number_of_lines(1),
                            )
                    }),
            );

        let also_like = (!status.liked).then(|| {
            let checked = move || self.coin_also_like.get();
            let focused = move || self.coin_focus.get() == 2;
            let ring = move || shows_focus(ctx.get(), focused());
            let box_size = if tv { 20. } else { 17. };
            view()
                .w_full()
                .border_t(hairline)
                .border_color(tokens::hairline)
                .pt(px(if tv { 12. } else { 10. }))
                .child(
                    view()
                        .test_id("coin-also-like")
                        .w_full()
                        .min_h(px(if tv { 44. } else { 32. }))
                        .px(px(6.))
                        .hit_slop(EdgeInsets {
                            top: px(6.),
                            bottom: px(6.),
                            ..Default::default()
                        })
                        .rounded(px(tokens::radius::SM))
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .border(move || {
                            px(if ring() {
                                focus_border_width(ctx.get())
                            } else {
                                0.
                            })
                        })
                        .border_color(move || {
                            if ring() {
                                tokens::FOCUS_RING.rgba()
                            } else {
                                tokens::transparent()
                            }
                        })
                        .bg(move || {
                            if ring() {
                                tokens::FOCUS_SURFACE.rgba()
                            } else {
                                tokens::transparent()
                            }
                        })
                        .hover(|s| s.bg(tokens::HOVER))
                        .active(|s| s.bg(tokens::PRESSED))
                        .role(AccessibilityRole::Switch)
                        .label("同时点赞视频")
                        .accessibility_state(move || {
                            crate::kit::controls::switch_state(checked(), ring(), true)
                        })
                        .on_press(move || {
                            d.shell.note_touch_input();
                            self.coin_also_like.update(|v| *v = !*v);
                        })
                        .child(
                            view()
                                .flex_none()
                                .size(px(box_size))
                                .rounded(px(4.))
                                .items_center()
                                .justify_center()
                                .border(px(1.5))
                                .border_color(move || {
                                    if checked() {
                                        tokens::ACCENT.rgba()
                                    } else {
                                        tokens::MUTED.rgba().opacity(0.6)
                                    }
                                })
                                .bg(move || {
                                    if checked() {
                                        tokens::ACCENT.rgba()
                                    } else {
                                        tokens::transparent()
                                    }
                                })
                                .child(when(checked, move || {
                                    icon(DONE, if tv { 14. } else { 12. }, || {
                                        tokens::ON_ACCENT.rgba()
                                    })
                                })),
                        )
                        .child(
                            text("同时点赞视频")
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).label)
                                })
                                .text_color(tokens::INK)
                                .number_of_lines(1),
                        ),
                )
        });

        let card = ui_nsh_widgets::sheet::popover_surface(
            view()
                .map(crate::kit::transition::dialog(ctx))
                .test_id("video-coin-popover")
                .w(width)
                .p(px(pad))
                .gap(px(gap))
                .child(header)
                .child(options)
                .children(also_like),
        );

        if let Some(anchor) = anchor {
            view()
                .absolute()
                .inset_0()
                .child(
                    overlay()
                        .inset_0()
                        .test_id("video-coin-backdrop")
                        .bg(rgb(tokens::player::SCRIM).opacity(0.16))
                        .focusable(false)
                        .accessibility_elements_hidden(true)
                        .on_wheel(|_: &WheelEvent| {})
                        .on_press(move || {
                            d.shell.note_touch_input();
                            dismiss();
                        }),
                )
                .child(
                    overlay()
                        .anchor(&anchor)
                        .placement(Placement::Bottom)
                        .align(Align::Center)
                        .offset(px(8.))
                        .margin(px(12.))
                        .on_cancel(dismiss)
                        .child(card),
                )
        } else {
            ui_nsh_widgets::sheet::modal_backdrop(
                rgb(tokens::player::SCRIM).opacity(0.52),
                move || {
                    d.shell.note_touch_input();
                    dismiss();
                },
            )
            .test_id("video-coin-backdrop")
            .pt(move || px(ctx.get().overscan_padding().top))
            .pb(move || px(ctx.get().overscan_padding().bottom))
            .pl(move || px(ctx.get().overscan_padding().left))
            .pr(move || px(ctx.get().overscan_padding().right))
            .items_center()
            .justify_center()
            .child(card)
        }
    }

    pub(super) fn open_review_editor(self, d: Details) {
        let Some(media) = d.data.get().series().and_then(|s| s.info.media_id) else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        let epoch = d.shell.identity_epoch.get_untracked();
        self.busy.set(true);
        d.shell.load(
            self.folders,
            Priority::Interactive,
            move |app| nsh_client::series::own_short_review(app, media),
            move |result| {
                if epoch != d.shell.identity_epoch.get_untracked() {
                    return;
                }
                self.busy.set(false);
                if !self.reviews.visible() {
                    return;
                }
                match result {
                    Ok(own) => self.edit_short_review(own),
                    Err(RequestError::SignIn(_)) => self.account_needed(d),
                    Err(error) => d.player.message(describe(&error)),
                }
            },
        );
    }

    fn edit_short_review(self, own: Option<OwnShortReview>) {
        self.own_review.set(own.clone());
        self.review_score
            .set(own.as_ref().and_then(|review| review.score));
        self.review_text
            .set(own.as_ref().map_or_else(String::new, |r| r.content.clone()));
        self.review_share.set(false);
        self.review_notice.set(String::new());
        self.review_editor.set(true);
    }

    fn submit_short_review(self, d: Details) {
        if self.busy.get_untracked() {
            return;
        }
        let Some(media) = d.data.get().series().and_then(|s| s.info.media_id) else {
            return;
        };
        let Some(score) = self.review_score.get_untracked() else {
            self.review_notice.set("请先选择 1-5 星评分。".into());
            return;
        };
        let content = self.review_text.get_untracked();
        if content.chars().count() > SHORT_REVIEW_LIMIT {
            self.review_notice
                .set(format!("短评不能超过 {SHORT_REVIEW_LIMIT} 个字。"));
            return;
        }
        let own = self.own_review.get_untracked();
        let edited = own.is_some();
        let action = match own {
            Some(existing) => ShortReviewAction::Edit(existing.id),
            None => ShortReviewAction::Publish {
                share_to_dynamics: self.review_share.get_untracked(),
            },
        };
        let epoch = d.shell.identity_epoch.get_untracked();
        let client = d.shell.client.get();
        self.review_notice.set(String::new());
        self.busy.set(true);
        self.write.start(async move {
            let result = client
                .write(move |app| {
                    nsh_client::series::submit_short_review(app, media, action, score, content)
                })
                .await;
            if epoch != d.shell.identity_epoch.get_untracked() {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(_) => {
                    self.review_editor.set(false);
                    dismiss_keyboard();
                    d.player.message(if edited {
                        "短评已更新"
                    } else {
                        "短评已发布"
                    });
                    self.reviews.refresh_short(d);
                }
                Err(RequestError::SignIn(_)) => {
                    self.review_editor.set(false);
                    dismiss_keyboard();
                    self.account_needed(d);
                }
                Err(error) => self.review_notice.set(describe(&error)),
            }
        });
    }

    fn review_editor_sheet(self, d: Details) -> impl IntoElement {
        let editing = self.own_review.with_untracked(Option::is_some);
        let title = if editing {
            "修改我的短评"
        } else {
            "写短评 / 评分"
        };
        let hairline = move || px(1. / pixel_ratio().max(1.));
        let focused = signal(false);
        let body = scroll().flex_1().child(
            view()
                .w_full()
                .flex_col()
                .p(px(16.))
                .gap(px(14.))
                .child(
                    view()
                        .w_full()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    label("评分", 14., tokens::INK).font_weight(FontWeight::MEDIUM),
                                )
                                .child(
                                    text(move || match self.review_score.get() {
                                        Some(score) => {
                                            format!(
                                                "{} 星 · {} 分",
                                                score.stars(),
                                                score.stars() * 2
                                            )
                                        }
                                        None => "请选择评分".to_owned(),
                                    })
                                    .test_id("review-score-label")
                                    .text_size(px(13.))
                                    .text_color(tokens::ACCENT),
                                ),
                        )
                        .child(view().flex_row().items_center().gap(px(8.)).children(
                            ReviewScore::ALL.into_iter().map(move |score| {
                                let active = move || {
                                    self.review_score
                                        .get()
                                        .is_some_and(|current| current >= score)
                                };
                                let tint = move || {
                                    if active() {
                                        tokens::ACCENT.rgba()
                                    } else {
                                        tokens::MUTED.rgba()
                                    }
                                };
                                view()
                                    .test_id(&format!("review-star-{}", score.stars()))
                                    .flex_1()
                                    .h(px(tokens::MIN_TOUCH_TARGET))
                                    .items_center()
                                    .justify_center()
                                    .flex_row()
                                    .gap(px(4.))
                                    .hover(|s| s.opacity(0.85))
                                    .active(|s| s.opacity(0.76))
                                    .role(AccessibilityRole::Button)
                                    .label(format!("{} 星", score.stars()))
                                    .accessibility_state(move || selection(active()))
                                    .on_press(move || {
                                        d.shell.note_touch_input();
                                        self.review_score.set(Some(score));
                                        self.review_notice.set(String::new());
                                    })
                                    .child(dynamic(move || {
                                        icon(if active() { STAR_SOLID } else { STAR }, 18., tint)
                                    }))
                                    .child(
                                        text(format!("{}", score.stars() * 2))
                                            .text_size(px(12.))
                                            .text_color(tint),
                                    )
                            }),
                        )),
                )
                .child(
                    view()
                        .w_full()
                        .flex_col()
                        .gap(px(6.))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    label("短评内容", 14., tokens::INK)
                                        .font_weight(FontWeight::MEDIUM),
                                )
                                .child(
                                    text(move || {
                                        format!(
                                            "{}/{SHORT_REVIEW_LIMIT}",
                                            self.review_text.with(|s| s.chars().count())
                                        )
                                    })
                                    .test_id("review-char-count")
                                    .text_size(px(12.))
                                    .text_color(move || {
                                        if self.review_text.with(|s| s.chars().count())
                                            > SHORT_REVIEW_LIMIT
                                        {
                                            tokens::status::DANGER.rgba()
                                        } else {
                                            tokens::MUTED.rgba()
                                        }
                                    }),
                                ),
                        )
                        .child(
                            nsh_core::element::input()
                                .element_ref(&self.review_field)
                                .test_id("review-text-input")
                                .w_full()
                                .h(px(44.))
                                .px(px(12.))
                                .rounded(px(tokens::radius::SM))
                                .bg(tokens::CHROME)
                                .border(hairline)
                                .border_color(move || {
                                    if focused.get() {
                                        tokens::ACCENT.rgba()
                                    } else {
                                        tokens::hairline_strong()
                                    }
                                })
                                .on_focus(move || focused.set(true))
                                .on_blur(move || focused.set(false))
                                .text_color(tokens::INK)
                                .text_size(px(14.))
                                .max_length(SHORT_REVIEW_LIMIT as u32)
                                .placeholder("写下你的短评（可选，最多 100 字）")
                                .placeholder_color(Hsla::from(tokens::MUTED.rgba()))
                                .return_key_type(ReturnKeyType::Done)
                                .value(move || self.review_text.get())
                                .on_change(move |s: &str| {
                                    self.review_text.set(s.to_owned());
                                    self.review_notice.set(String::new());
                                })
                                .on_submit(move |_: &str| self.submit_short_review(d)),
                        ),
                )
                .child((!editing).then(|| {
                    view()
                        .test_id("review-share-toggle")
                        .w_full()
                        .h(px(40.))
                        .px(px(10.))
                        .rounded(px(tokens::radius::SM))
                        .bg(tokens::SURFACE)
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .role(AccessibilityRole::Button)
                        .label("同步分享到动态")
                        .accessibility_state(move || selection(self.review_share.get()))
                        .on_press(move || {
                            d.shell.note_touch_input();
                            self.review_share.update(|v| *v = !*v);
                        })
                        .child(label("同步分享到动态", 13., tokens::INK))
                        .child(
                            text(move || {
                                if self.review_share.get() {
                                    "开启"
                                } else {
                                    "关闭"
                                }
                            })
                            .text_size(px(13.))
                            .text_color(move || {
                                if self.review_share.get() {
                                    tokens::ACCENT.rgba()
                                } else {
                                    tokens::MUTED.rgba()
                                }
                            }),
                        )
                }))
                .child(when(
                    move || !self.review_notice.with(String::is_empty),
                    move || {
                        text(move || self.review_notice.get())
                            .test_id("review-editor-notice")
                            .text_size(px(13.))
                            .text_color(tokens::status::DANGER)
                    },
                ))
                .child(
                    view()
                        .test_id("review-submit")
                        .w_full()
                        .h(px(44.))
                        .rounded(px(tokens::radius::SM))
                        .items_center()
                        .justify_center()
                        .bg(move || {
                            if self.review_score.get().is_some() && !self.busy.get() {
                                tokens::ACCENT_FILL.rgba()
                            } else {
                                tokens::RAISED.rgba()
                            }
                        })
                        .role(AccessibilityRole::Button)
                        .label(if editing {
                            "保存修改"
                        } else {
                            "发布短评"
                        })
                        .disabled(move || self.busy.get())
                        .on_press(move || {
                            d.shell.note_touch_input();
                            self.submit_short_review(d);
                        })
                        .child(
                            text(move || {
                                if self.busy.get() {
                                    "正在提交…".to_owned()
                                } else if editing {
                                    "保存修改".to_owned()
                                } else {
                                    "发布短评".to_owned()
                                }
                            })
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || {
                                if self.review_score.get().is_some() && !self.busy.get() {
                                    tokens::ON_ACCENT.rgba()
                                } else {
                                    tokens::MUTED.rgba()
                                }
                            }),
                        ),
                ),
        );
        crate::kit::sheet::adaptive_sheet(
            d.shell.ui_ctx,
            crate::kit::sheet::SheetConfig::new("review-editor", title).with_back(),
            move || {
                self.review_editor.set(false);
                dismiss_keyboard();
            },
            body,
        )
    }
}

impl Details {
    pub(in crate::features::detail) fn action_login(self) {
        if let Some(panel) = self.workspace.actions() {
            if !self.shell.caps.secure_storage {
                return self.player.message("当前设备不支持账号登录");
            }
            self.player.key("pause");
            panel.login.set(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detail_watch_later_menu_reflects_unknown_added_and_removed_states() {
        let unknown = Panel::watch_later_choice(None);
        assert_eq!(unknown.label, "稍后再看");
        assert_eq!(unknown.detail, "加入或移出");
        assert!(!unknown.selected);

        let added = Panel::watch_later_choice(Some(true));
        assert_eq!(added.label, "移出稍后再看");
        assert_eq!(added.detail, "");
        assert!(added.selected);

        let removed = Panel::watch_later_choice(Some(false));
        assert_eq!(removed.label, "加入稍后再看");
        assert_eq!(removed.detail, "");
        assert!(!removed.selected);
    }

    #[test]
    fn short_review_score_and_length_bounds_match_pgc_rules() {
        assert_eq!(ReviewScore::ALL.len(), 5);
        assert_eq!(ReviewScore::One.stars() * 2, 2);
        assert_eq!(ReviewScore::Five.stars() * 2, 10);
        assert_eq!(ReviewScore::from_points(Some(10)), Some(ReviewScore::Five));
        assert_eq!(ReviewScore::from_points(Some(2)), Some(ReviewScore::One));
        assert_eq!(ReviewScore::from_points(Some(1)), None);
        assert_eq!(SHORT_REVIEW_LIMIT, 100);
    }
}
