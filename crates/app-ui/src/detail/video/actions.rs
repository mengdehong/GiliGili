use gpui_kit::component::Disableable;
use std::{
    f32::consts::PI,
    num::NonZeroU64,
    time::{Duration, Instant},
};

use app_core::{
    Application, RequestError,
    accounts::{Purpose, Session},
    favorites::SubscriptionId,
    space::relations::{RelationEdit, RelationshipChange},
    video::{CoinAmount, Relation, VideoAccount, VideoStats, VideoTarget, Vote, VoteAction},
};
use gpui_kit::{
    AnyElement, Bounds, Context, DispatchPhase, Hsla, KeyDownEvent, KeyUpEvent, LineCap, LineJoin,
    MouseButton, MouseExitEvent, MouseMoveEvent, PathBuilder, PathStyle, Pixels, Stateful,
    StrokeOptions, Task, Window,
    base::FocusableExt,
    canvas,
    component::{
        ActiveTheme, Icon, WindowExt,
        button::{Button, ButtonCustomVariant, ButtonVariants},
    },
    div, point,
    prelude::*,
    px, rgb,
};
use http::HeaderValue;

use crate::{account_view::AccountChanges, ui::Load};

use super::{ActionSite, DetailView, Panel, PanelOrigin, button_row, fade_in};

const REACTION_RADIUS: f32 = 6.;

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
    coin_confirmation: Option<(CoinAmount, Instant)>,
    vote_confirmation: Option<(VoteAction, Instant)>,
    triple_hold: Option<TripleHold>,
    like_release: Option<Task<()>>,
    like_key: Option<String>,
    triple_finish: Option<TripleFinish>,
}

const TRIPLE_HOLD: Duration = Duration::from_millis(680);
const TRIPLE_CANCEL: Duration = Duration::from_millis(120);
const TRIPLE_SETTLE: Duration = Duration::from_millis(210);

#[derive(Clone, Copy, PartialEq, Eq)]
enum TripleInput {
    Pointer,
    Key,
    LikeShortcut,
}

struct TripleHold {
    input: TripleInput,
    started_at: Instant,
    _complete: Task<()>,
}

impl TripleHold {
    fn progress(&self) -> f32 {
        (self.started_at.elapsed().as_secs_f32() / TRIPLE_HOLD.as_secs_f32()).min(1.)
    }
}

enum TripleFinish {
    Cancelled { at: Instant, progress: f32 },
    Completed(Instant),
}

struct TripleFrame {
    progress: f32,
    opacity: f32,
    offset: f32,
}

impl TripleFrame {
    fn charging(progress: f32) -> Self {
        Self {
            progress,
            opacity: 1.,
            offset: 0.,
        }
    }
}

impl TripleFinish {
    fn frame(&self) -> Option<TripleFrame> {
        let (at, duration) = match self {
            Self::Cancelled { at, .. } => (at, TRIPLE_CANCEL),
            Self::Completed(at) => (at, TRIPLE_SETTLE),
        };
        let time = at.elapsed().as_secs_f32() / duration.as_secs_f32();
        if time >= 1. {
            return None;
        }
        Some(match self {
            Self::Cancelled { progress, .. } => TripleFrame {
                progress: *progress,
                opacity: 1. - time,
                offset: 0.,
            },
            Self::Completed(_) => TripleFrame {
                progress: 1.,
                opacity: 1. - time.powi(3),
                offset: 2. * (time * 4. * PI).sin() * (1. - time).powi(2),
            },
        })
    }
}

fn triple_key(key: &str) -> bool {
    matches!(key, "space" | "enter")
}

impl ActionState {
    pub(super) fn signed_in(&self) -> bool {
        matches!(self.viewer, Viewer::Signed { .. })
    }
}

pub(super) enum Change {
    ToggleLike,
    ToggleDislike,
    Coin {
        amount: CoinAmount,
        also_like: bool,
    },
    Triple,
    QuickFavorite(NonZeroU64),
    SeasonSubscription(NonZeroU64),
    Folders {
        mid: NonZeroU64,
        add: Vec<NonZeroU64>,
        remove: Vec<NonZeroU64>,
        favorited: bool,
        summary: String,
    },
    WatchLater,
}

impl Change {
    fn needs_relation(&self) -> bool {
        matches!(
            self,
            Self::ToggleLike
                | Self::ToggleDislike
                | Self::Coin { .. }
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
        let mut close_panel = false;
        let feedback = match self {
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
                Some(Feedback::Vote(action))
            }
            Self::Coin { amount, also_like } => {
                api.video_actions()
                    .coin_video(target, account, amount, also_like)?;
                relation.coins += amount.count();
                if also_like {
                    relation.vote = Vote::Like;
                }
                Some(Feedback::Coin(amount))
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
                    3 => Some(Feedback::Triple),
                    _ => Some(Feedback::Reaction(format!(
                        "三连已完成 {}",
                        completed.join("、")
                    ))),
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
                let message = if folder.contains_video {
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
                };
                Some(Feedback::Toast(message))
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
                None
            }
            Self::Folders {
                add,
                remove,
                favorited,
                summary,
                ..
            } => {
                api.video_actions()
                    .set_video_folders(target, account, &add, &remove)?;
                relation.favorited = favorited;
                close_panel = true;
                Some(Feedback::Toast(summary))
            }
            Self::WatchLater => {
                api.video_actions().watch_video_later(target, account)?;
                Some(Feedback::Toast("已加入稍后再看".into()))
            }
        };
        Ok(Receipt {
            relation: previous.map(|_| relation),
            feedback,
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
    feedback: Option<Feedback>,
    close_panel: bool,
}

enum Feedback {
    Coin(CoinAmount),
    Vote(VoteAction),
    Triple,
    Reaction(String),
    Toast(String),
}

struct ReactionConfirmation {
    id: usize,
    message: Option<String>,
}

impl DetailView {
    pub(crate) fn video_account_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh_season_follow(false, cx);
        if self.tools.actions.account_revision != AccountChanges::revision(cx, Purpose::Main) {
            self.cancel_triple_hold(cx);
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
            if matches!(
                self.tools.panel,
                Some(Panel::Folders(_) | Panel::Coins { .. })
            ) {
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

    pub(in crate::detail) fn video_shortcuts_available(&self) -> bool {
        self.video_target().is_some() && !self.video_busy()
    }

    pub(super) fn video_busy(&self) -> bool {
        self.tools.actions.change_request.is_some() || self.tools.folder_create_request.is_some()
    }

    pub(super) fn show_video_error(&mut self, error: impl ToString, cx: &mut Context<Self>) {
        self.tools.error = Some(error.to_string());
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
        self.tools.error = None;
        self.tools.actions.confirmation = None;
        self.tools.actions.confirmation_timer = None;
        let api = self.api.clone();
        let episode = self.bangumi_episode();
        let account_revision = AccountChanges::revision(cx, Purpose::Main);
        let panel_revision = self.tools.panel_revision;
        let coin = matches!(change, Change::Coin { .. });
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
                        if same_account && let Some(feedback) = receipt.feedback {
                            match feedback {
                                Feedback::Coin(amount) => {
                                    view.tools.actions.coin_confirmation =
                                        Some((amount, Instant::now()));
                                }
                                Feedback::Reaction(message) => {
                                    view.confirm_reaction(Some(message), cx)
                                }
                                Feedback::Toast(message) => window.push_notification(message, cx),
                                Feedback::Vote(action) => {
                                    view.tools.actions.vote_confirmation =
                                        Some((action, Instant::now()));
                                }
                                Feedback::Triple => {
                                    view.tools.actions.triple_finish =
                                        Some(TripleFinish::Completed(Instant::now()));
                                    if cx.reduce_motion()
                                        || (view.is_player_fullscreen(window)
                                            && (!view.options.show_interactions
                                                || !view.fullscreen.visible
                                                || view.controls_locked(window)))
                                    {
                                        view.confirm_reaction(None, cx);
                                    }
                                }
                            }
                        }
                    }
                    Err(error) => {
                        if same_account {
                            view.tools.error = Some(if coin {
                                "投币失败。".into()
                            } else {
                                error.to_string()
                            });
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
        compact: bool,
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
                        compact,
                    )
                    .toggled(liked)
                    .children(self.vote_confirmation(false, cx))
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.run_video_change(Change::ToggleLike, window, cx)
                    })),
                )
                .child(
                    self.coin_popover(
                        site,
                        self.reaction_button(
                            "video-coin",
                            "coins",
                            "投币",
                            stats.and_then(|s| s.coins),
                            relation.coins > 0,
                            compact,
                        )
                        .track_focus(&buttons.coin)
                        .when(relation.coins >= CoinAmount::LIMIT, |button| {
                            button.tooltip(format!("已投满 {} 枚", CoinAmount::LIMIT))
                        })
                        .children(self.coin_confirmation(cx)),
                        cx,
                    ),
                )
                .child(self.favorite_buttons(
                    site,
                    favorited,
                    stats.and_then(|s| s.favorites),
                    compact,
                    cx,
                ))
                .child(self.triple_button(tripled, compact, cx))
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

    fn favorite_buttons(
        &self,
        site: ActionSite,
        favorited: bool,
        count: Option<u64>,
        compact: bool,
        cx: &Context<Self>,
    ) -> Stateful<gpui_kit::Div> {
        const GROUP: &str = "video-favorite-split";

        let buttons = self.action_buttons(site, cx);
        let open = matches!(self.video_panel_at(site), Some(Panel::Folders(_)));
        let ink: Hsla = rgb(self.palette.ink).into();
        let tint = if cx.theme().is_dark() {
            rgb(0xffffff).into()
        } else {
            ink
        };
        let surface = tint.opacity(0.06);
        let divider = tint.opacity(0.12);
        let inner_radius = px(REACTION_RADIUS - 1.);
        let segment = ButtonCustomVariant::new(cx)
            .hover(tint.opacity(0.08))
            .active(tint.opacity(0.12));
        let favorite_color = if favorited {
            rgb(self.palette.accent).into()
        } else {
            ink
        };
        let arrow_color = if open {
            ink
        } else {
            rgb(self.palette.muted).into()
        };
        let favorite = self
            .reaction_button(
                "video-favorite",
                if favorited { "star-fill" } else { "star" },
                "收藏",
                count,
                false,
                compact,
            )
            .custom(segment.foreground(favorite_color))
            .rounded(px(0.))
            .rounded_tl(inner_radius)
            .rounded_bl(inner_radius)
            .pr_1p5()
            .toggled(favorited)
            .track_focus(&buttons.favorite)
            .on_click(cx.listener(move |view, _, window, cx| {
                let origin = PanelOrigin::new(site, &view.action_buttons(site, cx).favorite);
                view.favorite_video(origin, window, cx);
            }));
        let focus_ring = cx.theme().ring;
        let arrow = self
            .tool_button(
                "choose-folders",
                if open { "chevron-up" } else { "chevron-down" },
                "选择收藏夹",
                false,
            )
            .custom(segment.foreground(arrow_color))
            .rounded(px(0.))
            .rounded_tr(inner_radius)
            .rounded_br(inner_radius)
            .w(px(24.))
            .p_0()
            .when(open, |arrow| arrow.bg(tint.opacity(0.10)))
            .disabled(self.video_busy())
            .focus_ring(false)
            .focus_visible(move |style| style.border_1().border_color(focus_ring))
            .track_focus(&buttons.folders);

        div()
            .id(GROUP)
            .group(GROUP)
            .flex()
            .items_center()
            .flex_none()
            .rounded(px(REACTION_RADIUS))
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .hover(move |style| style.bg(surface))
            .when(open, |group| {
                group.bg(surface).border_color(tint.opacity(0.10))
            })
            .child(favorite)
            .child(
                div()
                    .id("divider")
                    .h(px(16.))
                    .w(px(1.))
                    .flex_none()
                    .group_hover(GROUP, move |style| style.bg(divider))
                    .when(open, |line| line.bg(divider)),
            )
            .child(self.folders_popover(site, arrow, cx))
    }

    fn triple_button(
        &self,
        tripled: bool,
        compact: bool,
        cx: &Context<Self>,
    ) -> Stateful<gpui_kit::Div> {
        let hold = self.tools.actions.triple_hold.as_ref();
        let reduce_motion = cx.reduce_motion();
        let frame = if let Some(hold) = hold {
            Some(TripleFrame::charging(if reduce_motion {
                1.
            } else {
                hold.progress()
            }))
        } else if reduce_motion {
            None
        } else {
            self.tools
                .actions
                .triple_finish
                .as_ref()
                .and_then(TripleFinish::frame)
        };
        let offset = frame.as_ref().map_or(0., |frame| frame.offset);
        let trace = frame.map(|frame| {
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    paint_triple_trace(bounds, &frame, window);
                    if !reduce_motion {
                        window.request_animation_frame();
                    }
                },
            )
            .absolute()
            .inset_0()
        });
        let accent: Hsla = rgb(self.palette.accent).into();
        let button = self
            .reaction_button("triple-video", "flash", "长按三连", None, false, compact)
            .tooltip("按住完成点赞、投币和收藏")
            .custom(
                ButtonCustomVariant::new(cx)
                    .foreground(accent)
                    .hover(accent.opacity(0.20))
                    .active(accent.opacity(0.24)),
            )
            .rounded(px(REACTION_RADIUS))
            .bg(accent.opacity(if tripled { 0.18 } else { 0.12 }))
            .border_1()
            .border_color(accent.opacity(0.16))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, _, window, cx| {
                    view.begin_triple_hold(TripleInput::Pointer, window, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|view, _, _, cx| {
                    view.release_triple_hold(TripleInput::Pointer, cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|view, _, _, cx| {
                    view.release_triple_hold(TripleInput::Pointer, cx);
                }),
            )
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if triple_key(&event.keystroke.key) {
                    if !event.is_held {
                        view.begin_triple_hold(TripleInput::Key, window, cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .on_key_up(cx.listener(|view, event: &KeyUpEvent, _, cx| {
                if triple_key(&event.keystroke.key) {
                    view.release_triple_hold(TripleInput::Key, cx);
                    cx.stop_propagation();
                }
            }));
        let pointer = hold
            .filter(|hold| hold.input == TripleInput::Pointer)
            .map(|_| {
                let view = cx.weak_entity();
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let on_move = view.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture && !bounds.contains(&event.position)
                            {
                                let _ = on_move.update(cx, |view, cx| {
                                    view.release_triple_hold(TripleInput::Pointer, cx)
                                });
                            }
                        });
                        window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture {
                                let _ = view.update(cx, |view, cx| {
                                    view.release_triple_hold(TripleInput::Pointer, cx)
                                });
                            }
                        });
                    },
                )
                .absolute()
                .inset_0()
            });
        div()
            .id("triple-hold")
            .relative()
            .left(px(offset))
            .child(button)
            .children(trace)
            .children(pointer)
    }

    fn begin_triple_hold(
        &mut self,
        input: TripleInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.video_busy() || self.tools.actions.triple_hold.is_some() {
            return;
        }
        let actions = &mut self.tools.actions;
        actions.triple_finish = None;
        actions.triple_hold = Some(TripleHold {
            input,
            started_at: Instant::now(),
            _complete: cx.spawn_in(window, async move |view, cx| {
                cx.background_executor().timer(TRIPLE_HOLD).await;
                let _ = view.update_in(cx, Self::finish_triple_hold);
            }),
        });
        cx.notify();
    }

    fn finish_triple_hold(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tools.actions.like_release.is_some() {
            return;
        }
        if window.is_window_active() || self.player_window.in_pip() {
            self.tools.actions.triple_hold.take();
            self.triple_video(window, cx);
            cx.notify();
        } else {
            self.cancel_triple_hold(cx);
        }
    }

    fn release_triple_hold(&mut self, input: TripleInput, cx: &mut Context<Self>) {
        if self
            .tools
            .actions
            .triple_hold
            .as_ref()
            .is_some_and(|hold| hold.input == input)
        {
            self.cancel_triple_hold(cx);
        }
    }

    pub(in crate::detail) fn begin_like_shortcut(
        &mut self,
        key: &str,
        is_held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tools.actions.like_key.as_deref() == Some(key) {
            if self.tools.actions.like_release.take().is_some()
                && self
                    .tools
                    .actions
                    .triple_hold
                    .as_ref()
                    .is_some_and(|hold| hold.started_at.elapsed() >= TRIPLE_HOLD)
            {
                self.finish_triple_hold(window, cx);
            }
            return;
        }
        if is_held || !self.video_shortcuts_available() {
            return;
        }
        self.begin_triple_hold(TripleInput::LikeShortcut, window, cx);
        if self
            .tools
            .actions
            .triple_hold
            .as_ref()
            .is_some_and(|hold| hold.input == TripleInput::LikeShortcut)
        {
            self.tools.actions.like_key = Some(key.to_owned());
        }
    }

    pub(in crate::detail) fn release_like_shortcut(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.tools.actions.like_key.as_deref() != Some(key) {
            return false;
        }
        if cx.compositor_name() == "X11" {
            self.tools.actions.like_release = Some(cx.spawn_in(window, async move |view, cx| {
                cx.background_executor()
                    .timer(crate::ui::player::input::X11_RELEASE_DELAY)
                    .await;
                let _ =
                    view.update_in(cx, |view, window, cx| view.finish_like_shortcut(window, cx));
            }));
        } else {
            self.finish_like_shortcut(window, cx);
        }
        true
    }

    fn finish_like_shortcut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tools.actions.like_key.take();
        self.tools.actions.like_release.take();
        if self
            .tools
            .actions
            .triple_hold
            .as_ref()
            .is_some_and(|hold| hold.input == TripleInput::LikeShortcut)
        {
            self.cancel_triple_hold(cx);
            self.run_video_change(Change::ToggleLike, window, cx);
        }
    }

    pub(in crate::detail) fn cancel_triple_hold(&mut self, cx: &mut Context<Self>) {
        self.tools.actions.like_key.take();
        self.tools.actions.like_release.take();
        if let Some(hold) = self.tools.actions.triple_hold.take() {
            if !cx.reduce_motion() {
                self.tools.actions.triple_finish = Some(TripleFinish::Cancelled {
                    at: Instant::now(),
                    progress: hold.progress(),
                });
            }
            cx.notify();
        }
    }

    fn reaction_button(
        &self,
        id: &'static str,
        icon: &'static str,
        label: &'static str,
        count: Option<u64>,
        selected: bool,
        compact: bool,
    ) -> Button {
        self.tool_button(id, icon, label, selected)
            .px_2p5()
            .text_sm()
            .when(!compact, |button| button.child(label))
            .when_some(count, |button, count| {
                let exact = crate::ui::grouped_count(count);
                let accessible_label = format!("{label} {exact}");
                button
                    .tooltip(accessible_label.clone())
                    .accessibility_label(accessible_label)
                    .when(!compact, |button| {
                        button.child(
                            div()
                                .font_features(crate::ui::tabular_numbers())
                                .text_color(rgb(self.palette.muted))
                                .child(crate::ui::reaction_count(count)),
                        )
                    })
            })
            .disabled(self.video_busy())
    }

    fn vote_confirmation(&self, dislike: bool, cx: &Context<Self>) -> Option<gpui_kit::Div> {
        const DURATION: Duration = Duration::from_millis(260);
        let (action, at) = self.tools.actions.vote_confirmation?;
        let applies = dislike == matches!(action, VoteAction::Dislike | VoteAction::Undislike);
        let elapsed = at.elapsed();
        if !applies || cx.reduce_motion() || elapsed >= DURATION {
            return None;
        }
        let opacity = 0.22 * (1. - elapsed.as_secs_f32() / DURATION.as_secs_f32());
        Some(
            div()
                .absolute()
                .inset_0()
                .rounded_full()
                .bg(rgb(self.palette.accent))
                .opacity(opacity)
                .child(canvas(
                    |_, _, _| {},
                    |_, _, window, _| window.request_animation_frame(),
                )),
        )
    }

    fn coin_confirmation(&self, cx: &Context<Self>) -> Option<gpui_kit::Div> {
        const DURATION: Duration = Duration::from_millis(680);
        let (amount, at) = self.tools.actions.coin_confirmation?;
        let progress = at.elapsed().as_secs_f32() / DURATION.as_secs_f32();
        if progress >= 1. {
            return None;
        }
        let motion = !cx.reduce_motion();
        Some(
            div()
                .absolute()
                .right_1()
                .bottom_full()
                .mb(px(if motion { 14. * progress } else { 0. }))
                .text_color(rgb(self.palette.accent))
                .opacity(if motion { 1. - progress.powi(3) } else { 1. })
                .font_features(crate::ui::tabular_numbers())
                .child(format!("+{}", amount.count()))
                .child(canvas(
                    |_, _, _| {},
                    |_, _, window, _| window.request_animation_frame(),
                )),
        )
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
            .children(self.vote_confirmation(true, cx))
            .on_click(cx.listener(|view, _, window, cx| {
                view.run_video_change(Change::ToggleDislike, window, cx);
            })),
        )
    }

    pub(super) fn collection_subscription_option(
        &self,
    ) -> Option<(NonZeroU64, bool, &'static str)> {
        let season = self.collection_id()?;
        let subscribed = self.relation().and_then(|relation| relation.season_favored);
        let label = match subscribed {
            Some(true) => "取消合集订阅",
            Some(false) => "订阅合集",
            None => "合集订阅",
        };
        Some((season, subscribed == Some(true), label))
    }

    pub(in crate::detail) fn collection_subscription(&self, cx: &Context<Self>) -> Option<Button> {
        let (season, subscribed, label) = self.collection_subscription_option()?;
        Some(
            self.video_button("subscribe-video-collection", label, subscribed)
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
        if self.video_target().is_none()
            || self.video_busy()
            || self
                .relation()
                .is_some_and(|relation| !CoinAmount::One.fits(relation.coins))
        {
            return;
        }
        match VideoIdentity::required(&self.api) {
            Ok(_) => {
                self.show_video_panel(Panel::Coins { also_like: true }, Some(origin), window, cx)
            }
            Err(error) => self.show_video_error(error, cx),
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

    pub(in crate::detail) fn toggle_owner_follow(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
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
        self.tools.error = None;
        let api = self.api.clone();
        let account_revision = AccountChanges::revision(cx, Purpose::Main);
        self.tools.actions.change_request = Some(cx.spawn_in(window, async move |view, cx| {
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
                    let change = if relationship.follows() {
                        RelationshipChange::Unfollow
                    } else {
                        RelationshipChange::Follow
                    };
                    client.edit_relations(uid, RelationEdit::Relationship(owner, change))?;
                    Ok(!relationship.follows())
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.tools.actions.change_request = None;
                if account_revision == AccountChanges::revision(cx, Purpose::Main) {
                    match result {
                        Ok(following) => {
                            view.tools.actions.owner_following = Some(following);
                            if view.is_player_fullscreen(window) {
                                let message = if following {
                                    "已关注。"
                                } else {
                                    "已取消关注。"
                                };
                                window.push_notification(message, cx);
                            }
                        }
                        Err(error) => view.tools.error = Some(error.to_string()),
                    }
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

    fn confirm_reaction(&mut self, message: Option<String>, cx: &mut Context<Self>) {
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
            .children(confirmation.message.clone());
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

fn paint_triple_trace(bounds: Bounds<Pixels>, frame: &TripleFrame, window: &mut Window) {
    const INSET: f32 = 1.5;
    let width = f32::from(bounds.size.width) - 2. * INSET;
    let height = f32::from(bounds.size.height) - 2. * INSET;
    let radius = (REACTION_RADIUS - INSET).min(width / 2.).min(height / 2.);
    if radius <= 0. || frame.progress <= 0. {
        return;
    }

    let horizontal = width - 2. * radius;
    let vertical = height - 2. * radius;
    let quarter = PI / 2. * radius;
    let perimeter = 4. * quarter + 2. * (horizontal + vertical);
    let end = perimeter * frame.progress;
    let origin = bounds.origin + point(px(INSET), px(INSET));
    let sides = [
        (point(0., radius), point(0., 1.), vertical),
        (point(radius, height), point(1., 0.), horizontal),
        (point(width, height - radius), point(0., -1.), vertical),
        (point(width - radius, 0.), point(-1., 0.), horizontal),
    ];
    let at = |distance: f32| {
        let mut distance = (distance + vertical / 2.).rem_euclid(perimeter);
        for (start, direction, length) in sides {
            if distance <= length + quarter {
                let angle = ((distance - length).max(0.)) / radius;
                let (sin, cos) = angle.sin_cos();
                let forward = distance.min(length) + radius * sin;
                let inward = radius * (1. - cos);
                let x = start.x + direction.x * forward + direction.y * inward;
                let y = start.y + direction.y * forward - direction.x * inward;
                return origin + point(px(x), px(y));
            }
            distance -= length + quarter;
        }
        origin + point(px(0.), px(radius))
    };
    let mut stroke = |start: f32, width: f32, color: Hsla| {
        let mut path = PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
            line_width: width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..StrokeOptions::default()
        }));
        path.move_to(at(start));
        let steps = ((end - start) / 1.5).ceil() as usize;
        for step in 1..=steps {
            path.line_to(at(start + (end - start) * step as f32 / steps as f32));
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, color.opacity(frame.opacity));
        }
    };
    let cyan: Hsla = rgb(0x60baff).into();
    let brightness = ((frame.progress - 0.72) / 0.28).max(0.);
    let tail = (end - 16.).max(0.);
    if brightness > 0. {
        stroke(tail, 6., cyan.opacity(0.12 * brightness));
        stroke(tail, 3.5, cyan.opacity(0.25 * brightness));
    }
    stroke(0., 2., cyan);
    if brightness > 0. {
        let highlight: Hsla = rgb(0xc5eeff).into();
        stroke(tail, 2., highlight.opacity(0.46 * brightness));
    }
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
