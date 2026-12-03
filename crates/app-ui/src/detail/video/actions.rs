use gpui_kit::component::Disableable;
use std::{
    num::NonZeroU64,
    sync::{Arc, LazyLock},
    time::Duration,
};

use app_core::{
    Application, RequestError,
    accounts::{Purpose, Session},
    favorites::SubscriptionId,
    space::relations::{RelationEdit, RelationshipChange},
    video::{CoinAmount, Relation, VideoAccount, VideoStats, VideoTarget, Vote, VoteAction},
};
use gpui_kit::{
    AnyElement, Context, FontFeatures, Stateful, Task, Window,
    component::{ActiveTheme, Icon, button::Button},
    div,
    prelude::*,
    px, rgb,
};
use http::HeaderValue;

use crate::{account_view::AccountChanges, ui::Load};

use super::{ActionSite, DetailView, Panel, PanelOrigin, button_row, fade_in};

pub(crate) struct VideoIdentity {
    session: Session,
    cookie: HeaderValue,
}

impl VideoIdentity {
    pub(crate) fn selected(api: &Application) -> Result<Option<Self>, RequestError> {
        let (session, buvid) = api
            .read_account(Purpose::Main, app_core::accounts::AccountScope::SavedOnly)
            .and_then(|account| account.require_saved("请选择主账号。"))
            .map_err(|error| RequestError::Retryable(format!("无法读取互动账号。{error}")))?;
        Ok(session.map(|session| Self {
            cookie: session.cookie_header(buvid.as_ref()),
            session,
        }))
    }

    pub(crate) fn mid(&self) -> NonZeroU64 {
        self.session.account().mid
    }

    pub(crate) fn account(&self) -> VideoAccount<'_> {
        VideoAccount {
            mid: self.mid(),
            cookie: &self.cookie,
            csrf: self.session.csrf(),
            access_key: self.session.access_key(),
        }
    }

    pub(crate) fn required(api: &Application) -> Result<Self, RequestError> {
        Self::selected(api)?
            .ok_or_else(|| RequestError::SignIn("请先登录并选择互动使用的主账号。".into()))
    }
}

#[derive(Default)]
enum Viewer {
    #[default]
    Guest,
    Signed {
        mid: NonZeroU64,
        state: Load<Relation>,
    },
    Failed(RequestError),
}

#[derive(Default)]
pub(super) struct ActionState {
    viewer: Viewer,
    account_revision: u64,
    owner_following: Option<bool>,
    owner_follow_request: Option<Task<()>>,
    relation_request: Option<Task<()>>,
    change_request: Option<Task<()>>,
    confirmation: Option<ReactionConfirmation>,
    confirmation_id: usize,
    confirmation_timer: Option<Task<()>>,
}

impl ActionState {
    pub(super) fn signed_in(&self) -> bool {
        matches!(self.viewer, Viewer::Signed { .. })
    }
}

pub(super) enum Change {
    ToggleLike,
    ToggleDislike,
    Coin(CoinAmount),
    Triple,
    QuickFavorite(NonZeroU64),
    SeasonSubscription(NonZeroU64),
    Folders {
        mid: NonZeroU64,
        add: Vec<NonZeroU64>,
        remove: Vec<NonZeroU64>,
        favorited: bool,
    },
    WatchLater,
}

impl Change {
    fn needs_relation(&self) -> bool {
        matches!(
            self,
            Self::ToggleLike
                | Self::ToggleDislike
                | Self::Coin(_)
                | Self::Triple
                | Self::SeasonSubscription(_)
        )
    }

    fn from_account(&self, mid: NonZeroU64) -> bool {
        match self {
            Self::Folders { mid: expected, .. } => *expected == mid,
            _ => true,
        }
    }

    fn apply(
        self,
        api: &Application,
        target: &VideoTarget,
        account: &VideoAccount<'_>,
        previous: Option<Relation>,
        episode: Option<NonZeroU64>,
    ) -> Result<Receipt, RequestError> {
        let mut relation = previous.unwrap_or_default();
        let confirm_reaction = matches!(self, Self::Coin(_) | Self::Triple);
        let mut close_panel = false;
        let notice = match self {
            Self::ToggleLike | Self::ToggleDislike => {
                let action = match (matches!(self, Self::ToggleLike), relation.vote) {
                    (true, Vote::Like) => VoteAction::Unlike,
                    (true, _) => VoteAction::Like,
                    (false, Vote::Dislike) => VoteAction::Undislike,
                    (false, _) => VoteAction::Dislike,
                };
                api.video_actions()
                    .set_video_vote(target, account, action)?;
                relation.vote = match action {
                    VoteAction::Like => Vote::Like,
                    VoteAction::Dislike => Vote::Dislike,
                    VoteAction::Unlike | VoteAction::Undislike => Vote::None,
                };
                match action {
                    VoteAction::Like => "已点赞",
                    VoteAction::Unlike => "已取消点赞",
                    VoteAction::Dislike => "已点踩",
                    VoteAction::Undislike => "已取消点踩",
                }
                .to_owned()
            }
            Self::Coin(amount) => {
                api.video_actions().coin_video(target, account, amount)?;
                let coins = match amount {
                    CoinAmount::One => 1,
                    CoinAmount::Two => 2,
                };
                relation.coins = relation.coins.saturating_add(coins);
                close_panel = true;
                format!("已投 {coins} 枚硬币")
            }
            Self::Triple => {
                let result = match episode {
                    Some(episode) => api.seasons().triple_season_episode(episode, account)?,
                    None => api.video_actions().triple_video(target, account)?,
                };
                if result.liked {
                    relation.vote = Vote::Like;
                }
                if result.coined {
                    if let Some(added) = result.coins_added {
                        relation.coins = relation.coins.saturating_add(added);
                    } else if let Ok(current) = episode_relation(api, target, account, episode) {
                        relation.coins = current.coins;
                    }
                }
                relation.favorited |= result.favorited;
                let completed: Vec<_> = [
                    (result.liked, "点赞"),
                    (result.coined, "投币"),
                    (result.favorited, "收藏"),
                ]
                .into_iter()
                .filter_map(|(done, label)| done.then_some(label))
                .collect();
                match completed.len() {
                    0 => return Err(RequestError::Unavailable("平台未完成三连中的操作。".into())),
                    3 => "已完成一键三连".into(),
                    _ => format!("三连已完成 {}", completed.join("、")),
                }
            }
            Self::QuickFavorite(default) => {
                let folders = api.video_actions().video_folders(target, account)?;
                let folder = folders
                    .iter()
                    .find(|folder| folder.id == default)
                    .ok_or_else(|| {
                        RequestError::Unavailable("默认收藏夹已移除，请重新选择。".into())
                    })?;
                if folder.contains_video {
                    api.video_actions()
                        .set_video_folders(target, account, &[], &[default])?;
                    relation.favorited = folders
                        .iter()
                        .any(|folder| folder.id != default && folder.contains_video);
                    format!("已从 {} 取消收藏", folder.title)
                } else {
                    if folder.is_full() {
                        return Err(RequestError::Unavailable(format!(
                            "收藏夹「{}」已满。",
                            folder.title
                        )));
                    }
                    api.video_actions()
                        .set_video_folders(target, account, &[default], &[])?;
                    relation.favorited = true;
                    format!("已收藏到 {}", folder.title)
                }
            }
            Self::SeasonSubscription(season) => {
                let id = SubscriptionId::Season(season);
                let subscribed = match relation.season_favored {
                    Some(status) => !status,
                    None => !api.favorites().is_favorite_subscription(account, id)?,
                };
                api.favorites()
                    .set_favorite_subscription(account, id, subscribed)?;
                relation.season_favored = Some(subscribed);
                if subscribed {
                    "已订阅合集".into()
                } else {
                    "已取消合集订阅".into()
                }
            }
            Self::Folders {
                add,
                remove,
                favorited,
                ..
            } => {
                api.video_actions()
                    .set_video_folders(target, account, &add, &remove)?;
                relation.favorited = favorited;
                close_panel = true;
                "已更新收藏夹".into()
            }
            Self::WatchLater => {
                api.video_actions().watch_video_later(target, account)?;
                "已加入稍后再看".into()
            }
        };
        Ok(Receipt {
            relation: previous.map(|_| relation),
            feedback: if confirm_reaction {
                Feedback::Reaction(notice)
            } else {
                Feedback::Inline(notice)
            },
            close_panel,
        })
    }
}

fn episode_relation(
    api: &Application,
    target: &VideoTarget,
    account: &VideoAccount<'_>,
    episode: Option<NonZeroU64>,
) -> Result<Relation, RequestError> {
    match episode {
        Some(episode) => api.seasons().season_episode_relation(episode, account),
        None => api.video_actions().video_relation(target, account),
    }
}

struct Receipt {
    relation: Option<Relation>,
    feedback: Feedback,
    close_panel: bool,
}

enum Feedback {
    Inline(String),
    Reaction(String),
}

struct ReactionConfirmation {
    id: usize,
    message: String,
}

impl DetailView {
    pub(crate) fn video_account_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh_season_follow(false, cx);
        if self.tools.actions.account_revision != AccountChanges::revision(cx, Purpose::Main) {
            self.refresh_video_relation(cx);
            if let Some(comments) = &self.comments {
                comments.update(cx, |comments, cx| comments.activate(cx));
            }
        }
    }

    pub(in crate::detail) fn refresh_video_relation(&mut self, cx: &mut Context<Self>) {
        let revision = AccountChanges::revision(cx, Purpose::Main);
        if self.tools.actions.account_revision != revision {
            self.tools.actions.account_revision = revision;
            self.tools.actions.relation_request = None;
            self.tools.actions.viewer = Viewer::Guest;
            self.tools.actions.owner_following = None;
            self.tools.actions.owner_follow_request = None;
            if matches!(self.tools.panel, Some(Panel::Folders(_) | Panel::Coins)) {
                self.tools.close_panel();
            }
            cx.notify();
        }
        if self.video_target().is_none() || self.tools.actions.change_request.is_some() {
            return;
        }
        self.tools.actions.relation_request = None;
        match VideoIdentity::selected(&self.api) {
            Ok(Some(identity)) => self.load_video_relation(identity, cx),
            Ok(None) => self.tools.actions.viewer = Viewer::Guest,
            Err(error) => self.tools.actions.viewer = Viewer::Failed(error),
        }
        cx.notify();
    }

    fn load_video_relation(&mut self, identity: VideoIdentity, cx: &mut Context<Self>) {
        let Some(target) = self.video_target() else {
            return;
        };
        let mid = identity.mid();
        self.tools.actions.viewer = Viewer::Signed {
            mid,
            state: Load::Loading,
        };
        let api = self.api.clone();
        let episode = self.bangumi_episode();
        let collection = self.collection_id();
        self.load_owner_following(mid, cx);
        self.tools.actions.relation_request = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let account = identity.account();
                    let mut relation = episode_relation(&api, &target, &account, episode)?;
                    if let Some(season) = collection
                        && relation.season_favored.is_none()
                    {
                        relation.season_favored = api
                            .favorites()
                            .is_favorite_subscription(&account, SubscriptionId::Season(season))
                            .ok();
                    }
                    Ok::<_, RequestError>(relation)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.tools.actions.relation_request = None;
                view.tools.actions.viewer = Viewer::Signed {
                    mid,
                    state: result.into(),
                };
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn relation(&self) -> Option<Relation> {
        match self.tools.actions.viewer {
            Viewer::Signed {
                state: Load::Ready(relation),
                ..
            } => Some(relation),
            _ => None,
        }
    }

    pub(super) fn video_busy(&self) -> bool {
        self.tools.actions.change_request.is_some()
    }

    pub(super) fn show_video_error(&mut self, error: impl ToString, cx: &mut Context<Self>) {
        self.tools.notice = Some(Err(error.to_string()));
        cx.notify();
    }

    pub(super) fn run_video_change(
        &mut self,
        change: Change,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.video_busy() {
            return;
        }
        let Some(target) = self.video_target() else {
            return;
        };
        let identity = match VideoIdentity::required(&self.api) {
            Ok(identity) => identity,
            Err(error) => return self.show_video_error(error, cx),
        };
        let mid = identity.mid();
        if !change.from_account(mid) {
            self.dismiss_video_panel(window, cx);
            return self.show_video_error("主账号已切换，请重新选择。", cx);
        }
        let previous = match &self.tools.actions.viewer {
            Viewer::Signed {
                mid: loaded,
                state: Load::Ready(relation),
            } if *loaded == mid => Some(*relation),
            _ => None,
        };
        if previous.is_none() && change.needs_relation() {
            if !matches!(self.tools.actions.viewer, Viewer::Signed { mid: loaded, state: Load::Loading } if loaded == mid)
            {
                self.load_video_relation(identity, cx);
            }
            return self.show_video_error("正在确认互动状态，请稍后重试。", cx);
        }
        self.tools.notice = None;
        let api = self.api.clone();
        let episode = self.bangumi_episode();
        let account_revision = AccountChanges::revision(cx, Purpose::Main);
        let panel_revision = self.tools.panel_revision;
        self.tools.actions.change_request = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    change.apply(&api, &target, &identity.account(), previous, episode)
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.tools.actions.change_request = None;
                let same_account = account_revision == AccountChanges::revision(cx, Purpose::Main);
                match result {
                    Ok(receipt) => {
                        if let Some(after) = receipt.relation {
                            if let Some(before) = previous
                                && let Load::Ready(video) = &mut view.detail
                                && let Some(stats) = video.detail.stats.as_mut()
                            {
                                apply_stats(stats, before, after);
                            }
                            if same_account {
                                view.tools.actions.viewer = Viewer::Signed {
                                    mid,
                                    state: Load::Ready(after),
                                };
                            }
                        }
                        if receipt.relation.is_none() || !same_account {
                            view.refresh_video_relation(cx);
                        }
                        if receipt.close_panel && view.tools.panel_revision == panel_revision {
                            view.close_video_panel_after_change(window, cx);
                        }
                        if same_account {
                            match receipt.feedback {
                                Feedback::Reaction(message) => view.confirm_reaction(message, cx),
                                Feedback::Inline(message) => {
                                    view.tools.notice = Some(Ok(message));
                                }
                            }
                        }
                    }
                    Err(error) => {
                        if same_account {
                            view.tools.notice = Some(Err(error.to_string()));
                        } else {
                            view.refresh_video_relation(cx);
                        }
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(in crate::detail) fn reaction_buttons(
        &self,
        site: ActionSite,
        cx: &Context<Self>,
    ) -> Option<Stateful<gpui_kit::Div>> {
        let video = self.video()?;
        video.aid()?;
        let relation = self.relation().unwrap_or_default();
        let buttons = self.action_buttons(site, cx);
        let stats = video.stats.as_ref();
        let error = match &self.tools.actions.viewer {
            Viewer::Failed(error)
            | Viewer::Signed {
                state: Load::Failed(error),
                ..
            } => Some(error),
            _ => None,
        };
        let liked = relation.vote == Vote::Like;
        let favorited = relation.favorited;
        let folders_open = matches!(self.video_panel_at(site), Some(Panel::Folders(_)));
        let tripled = liked && relation.coins > 0 && favorited;

        Some(
            button_row()
                .id("video-reactions")
                .gap_1()
                .child(
                    self.reaction_button(
                        "video-like",
                        "thumbs-up",
                        "点赞",
                        stats.and_then(|s| s.likes),
                        liked,
                    )
                    .toggled(liked)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.run_video_change(Change::ToggleLike, window, cx)
                    })),
                )
                .child(
                    self.reaction_button(
                        "video-coin",
                        "coins",
                        "投币",
                        stats.and_then(|s| s.coins),
                        relation.coins > 0,
                    )
                    .track_focus(&buttons.coin)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        let origin = PanelOrigin::new(site, &view.action_buttons(site, cx).coin);
                        view.open_coins(origin, window, cx);
                    })),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_none()
                        .rounded_full()
                        .when(favorited || folders_open, |button| {
                            button.bg(rgb(self.palette.selection))
                        })
                        .child(
                            self.reaction_button(
                                "video-favorite",
                                if favorited { "star-fill" } else { "star" },
                                "收藏",
                                stats.and_then(|s| s.favorites),
                                favorited,
                            )
                            .toggled(favorited)
                            .pr_1()
                            .track_focus(&buttons.favorite)
                            .on_click(cx.listener(
                                move |view, _, window, cx| {
                                    let origin = PanelOrigin::new(
                                        site,
                                        &view.action_buttons(site, cx).favorite,
                                    );
                                    view.favorite_video(origin, window, cx);
                                },
                            )),
                        )
                        .child(
                            self.tool_button(
                                "choose-folders",
                                "chevron-down",
                                "选择收藏夹",
                                folders_open,
                            )
                            .w(px(26.))
                            .aria_expanded(folders_open)
                            .disabled(self.video_busy())
                            .track_focus(&buttons.folders)
                            .on_click(cx.listener(
                                move |view, _, window, cx| {
                                    if matches!(view.video_panel_at(site), Some(Panel::Folders(_)))
                                    {
                                        view.dismiss_video_panel(window, cx);
                                    } else {
                                        let origin = PanelOrigin::new(
                                            site,
                                            &view.action_buttons(site, cx).folders,
                                        );
                                        view.open_video_folders(origin, window, cx);
                                    }
                                },
                            )),
                        ),
                )
                .child(
                    self.reaction_button("triple-video", "flash", "一键三连", None, tripled)
                        .when(!tripled, |button| {
                            button.text_color(rgb(self.palette.accent))
                        })
                        .on_click(cx.listener(|view, _, window, cx| view.triple_video(window, cx))),
                )
                .children(error.map(|error| {
                    button_row()
                        .child(self.video_caption(&error.to_string()))
                        .child(
                            self.video_button("retry-video-relation", "重试互动状态", false)
                                .on_click(
                                    cx.listener(|view, _, _, cx| view.refresh_video_relation(cx)),
                                ),
                        )
                })),
        )
    }

    fn reaction_button(
        &self,
        id: &'static str,
        icon: &'static str,
        label: &'static str,
        count: Option<u64>,
        selected: bool,
    ) -> Button {
        static TABULAR_NUMBERS: LazyLock<FontFeatures> =
            LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".into(), 1)])));

        self.tool_button(id, icon, label, selected)
            .px_2p5()
            .text_sm()
            .child(label)
            .when_some(count, |button, count| {
                let exact = grouped_count(count);
                let accessible_label = format!("{label} {exact}");
                button
                    .tooltip(exact)
                    .accessibility_label(accessible_label)
                    .child(
                        div()
                            .font_features(TABULAR_NUMBERS.clone())
                            .child(compact_count(count)),
                    )
            })
            .disabled(self.video_busy())
    }

    pub(in crate::detail) fn dislike_button(&self, cx: &Context<Self>) -> Option<Button> {
        self.video_target()?;
        if self.season.is_some() {
            return None;
        }
        let disliked = self
            .relation()
            .is_some_and(|relation| relation.vote == Vote::Dislike);
        Some(
            self.tool_button(
                "video-dislike",
                "thumbs-down",
                if disliked { "取消点踩" } else { "点踩" },
                disliked,
            )
            .disabled(self.video_busy())
            .toggled(disliked)
            .on_click(cx.listener(|view, _, window, cx| {
                view.run_video_change(Change::ToggleDislike, window, cx);
            })),
        )
    }

    pub(in crate::detail) fn collection_subscription(&self, cx: &Context<Self>) -> Option<Button> {
        let season = self.collection_id()?;
        let subscribed = self.relation().and_then(|relation| relation.season_favored);
        let label = match subscribed {
            Some(true) => "取消合集订阅",
            Some(false) => "订阅合集",
            None => "合集订阅",
        };
        Some(
            self.video_button(
                "subscribe-video-collection",
                label,
                subscribed == Some(true),
            )
            .disabled(self.video_busy())
            .on_click(cx.listener(move |view, _, window, cx| {
                view.run_video_change(Change::SeasonSubscription(season), window, cx);
            })),
        )
    }

    pub(in crate::detail) fn open_coins(
        &mut self,
        origin: PanelOrigin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.video_target().is_some() && !self.video_busy() {
            match VideoIdentity::required(&self.api) {
                Ok(_) => self.show_video_panel(Panel::Coins, Some(origin), window, cx),
                Err(error) => self.show_video_error(error, cx),
            }
        }
    }

    pub(in crate::detail) fn triple_video(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_video_change(Change::Triple, window, cx);
    }

    pub(in crate::detail) fn add_to_watch_later(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_video_change(Change::WatchLater, window, cx);
    }

    fn load_owner_following(&mut self, mid: NonZeroU64, cx: &mut Context<Self>) {
        let Some(owner) = self.video().and_then(|video| video.owner_id) else {
            return;
        };
        let actions = &mut self.tools.actions;
        if self.season.is_some() || owner == mid || actions.owner_follow_request.is_some() {
            return;
        }
        let api = self.api.clone();
        actions.owner_follow_request = Some(cx.spawn(async move |view, cx| {
            let following = cx
                .background_executor()
                .spawn(async move {
                    let client = api.space_client().ok()?;
                    if client.uid() != Some(mid) {
                        return None;
                    }
                    client
                        .relationship(mid, owner)
                        .ok()
                        .map(|relation| relation.follows())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.tools.actions.owner_follow_request = None;
                if following.is_some() {
                    view.tools.actions.owner_following = following;
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn can_follow_owner(&self, owner: NonZeroU64) -> bool {
        self.season.is_none()
            && !matches!(self.tools.actions.viewer, Viewer::Signed { mid, .. } if mid == owner)
    }

    pub(super) fn owner_following(&self) -> bool {
        self.tools.actions.owner_following == Some(true)
    }

    pub(in crate::detail) fn toggle_owner_follow(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.video().and_then(|video| video.owner_id) else {
            return;
        };
        if self.season.is_some() || self.video_busy() {
            return;
        }
        let uid = match VideoIdentity::required(&self.api) {
            Ok(identity) => identity.mid(),
            Err(error) => return self.show_video_error(error, cx),
        };
        self.tools.actions.owner_follow_request = None;
        let api = self.api.clone();
        let account_revision = AccountChanges::revision(cx, Purpose::Main);
        self.tools.actions.change_request = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let client = api.space_client()?;
                    if client.uid() != Some(uid) {
                        return Err(RequestError::Unavailable("主账号已切换，请重试。".into()));
                    }
                    if uid == owner {
                        return Err(RequestError::Unavailable("无法关注自己。".into()));
                    }
                    let relationship = client.relationship(uid, owner)?;
                    if relationship.blocked() {
                        return Err(RequestError::Unavailable("请先在用户主页解除拉黑。".into()));
                    }
                    let (change, notice) = if relationship.follows() {
                        (RelationshipChange::Unfollow, "已取消关注。")
                    } else {
                        (RelationshipChange::Follow, "已关注。")
                    };
                    client.edit_relations(uid, RelationEdit::Relationship(owner, change))?;
                    Ok((!relationship.follows(), notice))
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.tools.actions.change_request = None;
                if account_revision == AccountChanges::revision(cx, Purpose::Main) {
                    view.tools.notice = Some(match result {
                        Ok((following, notice)) => {
                            view.tools.actions.owner_following = Some(following);
                            Ok(notice.to_owned())
                        }
                        Err(error) => Err(error.to_string()),
                    });
                } else {
                    view.refresh_video_relation(cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(in crate::detail) fn favorite_video(
        &mut self,
        origin: PanelOrigin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.video_busy() {
            return;
        }
        if self.video_prefs.quick_favorite {
            match VideoIdentity::required(&self.api) {
                Ok(identity) => {
                    if let Some(&folder) = self.video_prefs.default_folders.get(&identity.mid()) {
                        self.run_video_change(Change::QuickFavorite(folder), window, cx);
                        return;
                    }
                }
                Err(error) => return self.show_video_error(error, cx),
            }
        }
        self.open_video_folders(origin, window, cx);
    }

    fn confirm_reaction(&mut self, message: String, cx: &mut Context<Self>) {
        const HOLD: Duration = Duration::from_millis(1100);
        let action = &mut self.tools.actions;
        action.confirmation_id = action.confirmation_id.wrapping_add(1);
        action.confirmation = Some(ReactionConfirmation {
            id: action.confirmation_id,
            message,
        });
        action.confirmation_timer = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(HOLD).await;
            let _ = view.update(cx, |view, cx| {
                view.tools.actions.confirmation = None;
                view.tools.actions.confirmation_timer = None;
                cx.notify();
            });
        }));
    }

    pub(in crate::detail) fn reaction_confirmation(
        &self,
        site: ActionSite,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let confirmation = self.tools.actions.confirmation.as_ref()?;
        let duration = cx.theme().motion_tokens().duration_normal;
        let badge = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(self.palette.border))
            .bg(rgb(self.palette.surface))
            .text_color(rgb(self.palette.accent))
            .text_sm()
            .child(Icon::empty().path("iconoir/check-circle.svg").size(px(16.)))
            .child(confirmation.message.clone());
        let badge = badge.absolute();
        let strip = crate::ui::player::VOD_STRIP;
        let badge = if site == ActionSite::Fullscreen {
            badge
                .right_3()
                .bottom(px(strip + crate::ui::player::CONTROL_SIZE + 8.))
        } else {
            badge.right_0().bottom_full().mb(px(strip + 8.))
        };
        Some(fade_in(
            badge,
            ("video-reaction-confirmation", confirmation.id),
            duration,
        ))
    }
}

fn compact_count(count: u64) -> String {
    const WAN: u64 = 10_000;
    const YI: u64 = WAN * WAN;
    const TENTHS: u64 = 10;

    if count < WAN {
        return count.to_string();
    }

    let wan_tenths = count.div_ceil(WAN / TENTHS);
    let (tenths, unit) = if wan_tenths < YI / WAN * TENTHS {
        (wan_tenths, "万")
    } else {
        (count.div_ceil(YI / TENTHS), "亿")
    };
    format!("{}.{}{unit}", tenths / TENTHS, tenths % TENTHS)
}

fn grouped_count(count: u64) -> String {
    let digits = count.to_string();
    let mut grouped = String::with_capacity(digits.len() + (digits.len() - 1) / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

fn apply_stats(stats: &mut VideoStats, from: Relation, to: Relation) {
    fn adjust(value: &mut Option<u64>, from: u8, to: u8) {
        if let Some(value) = value {
            *value = value
                .saturating_sub(u64::from(from.saturating_sub(to)))
                .saturating_add(u64::from(to.saturating_sub(from)));
        }
    }
    adjust(
        &mut stats.likes,
        u8::from(from.vote == Vote::Like),
        u8::from(to.vote == Vote::Like),
    );
    adjust(&mut stats.coins, from.coins, to.coins);
    adjust(
        &mut stats.favorites,
        u8::from(from.favorited),
        u8::from(to.favorited),
    );
}
