use std::num::NonZeroU64;

use app_core::{
    Application, RequestError,
    accounts::{Identity, Purpose},
    links::Bvid,
    pgc::FollowStatus,
    space::relations::{RelationEdit, RelationshipChange},
    video::{CoinAmount, VideoIdentity, VideoTarget, Vote, VoteAction},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub actor: NonZeroU64,
    pub liked: bool,
    pub disliked: bool,
    pub coins: u8,
    pub favorited: bool,
}

pub fn relation(
    app: &Application,
    target: &VideoTarget,
    episode: Option<NonZeroU64>,
) -> Result<Status, RequestError> {
    let user = VideoIdentity::required(app)?;
    let relation = match episode {
        Some(id) => app.seasons().season_episode_relation(id, &user.account())?,
        None => app
            .video_actions()
            .video_relation(target, &user.account())?,
    };
    app.verify_reader(Purpose::Main, Identity::Saved(user.mid()))?;
    Ok(Status {
        actor: user.mid(),
        liked: relation.vote == Vote::Like,
        disliked: relation.vote == Vote::Dislike,
        coins: relation.coins,
        favorited: relation.favorited,
    })
}

pub fn coin_balance(
    app: &Application,
    expected: NonZeroU64,
) -> Result<Option<app_core::space::account::CoinBalance>, RequestError> {
    let summary = app.own_space_client(expected)?.summary()?;
    app.verify_reader(Purpose::Main, Identity::Saved(expected))?;
    Ok(summary.coin_balance)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Subscription {
    pub actor: NonZeroU64,
    pub season: NonZeroU64,
    pub status: FollowStatus,
}

pub fn subscription(app: &Application, season: NonZeroU64) -> Result<Subscription, RequestError> {
    let user = VideoIdentity::required(app)?;
    let status = app.seasons().season_follow(season, &user.account())?;
    app.verify_reader(Purpose::Main, Identity::Saved(user.mid()))?;
    Ok(Subscription {
        actor: user.mid(),
        season,
        status,
    })
}

pub fn subscribe(
    app: &Application,
    old: Subscription,
    status: FollowStatus,
) -> Result<Subscription, RequestError> {
    let user = actor(app, old.actor)?;
    app.seasons()
        .set_season_follow(old.season, old.status, status, &user.account())?;
    app.verify_reader(Purpose::Main, Identity::Saved(old.actor))?;
    app_core::pgc_browse::FollowChange::new(old.actor, old.season, status, None)
        .write_through(app.snapshots(), app.snapshots().revision());
    Ok(Subscription { status, ..old })
}

pub fn triple(
    app: &Application,
    target: &VideoTarget,
    episode: Option<NonZeroU64>,
    mut current: Status,
) -> Result<(Status, bool), RequestError> {
    let user = actor(app, current.actor)?;
    let result = match episode {
        Some(id) => app.seasons().triple_season_episode(id, &user.account())?,
        None => app.video_actions().triple_video(target, &user.account())?,
    };
    if result.liked {
        current.liked = true;
        current.disliked = false;
    }
    current.favorited |= result.favorited;
    let mut confirmed = true;
    if result.coined {
        if let Some(added) = result.coins_added {
            current.coins = current.coins.saturating_add(added);
        } else if let Ok(updated) = relation(app, target, episode)
            && updated.actor == current.actor
        {
            current.coins = updated.coins;
        } else {
            confirmed = false;
        }
    }
    if result.liked || result.coined {
        app_core::snapshots::mine_profile(current.actor).remove(app.snapshots());
    }
    app.verify_reader(Purpose::Main, Identity::Saved(current.actor))?;
    Ok((current, confirmed))
}

pub fn react_to_danmaku(
    app: &Application,
    bvid: &Bvid,
    cid: NonZeroU64,
    id: NonZeroU64,
    action: app_core::danmaku::Action,
    expected: NonZeroU64,
) -> Result<app_core::danmaku::ActionResult, RequestError> {
    let (session, buvid) = app.selected_session(Purpose::Main)?;
    let session = session
        .filter(|s| s.account().mid == expected && s.csrf().is_some())
        .ok_or_else(|| RequestError::SignIn("请重新登录主账号".into()))?;
    let result = app
        .danmaku()
        .danmaku_action(bvid, cid, id, action, &session, buvid.as_ref())?;
    app.verify_reader(Purpose::Main, Identity::Saved(expected))?;
    Ok(result)
}

pub fn send(
    app: &Application,
    bvid: &Bvid,
    cid: NonZeroU64,
    draft: &app_core::danmaku::Draft,
    expected: NonZeroU64,
) -> Result<app_core::danmaku::SentDanmaku, RequestError> {
    if draft.text.trim().is_empty() || draft.text.chars().count() > 100 {
        return Err(RequestError::Unavailable("请输入 1 至 100 个字符".into()));
    }
    let (session, buvid) = app.selected_session(Purpose::Main)?;
    let session = session
        .filter(|s| s.account().mid == expected && s.csrf().is_some())
        .ok_or_else(|| RequestError::SignIn("请重新登录主账号".into()))?;
    let sent = app
        .danmaku()
        .send_danmaku(bvid, cid, draft, &session, buvid.as_ref())?;
    app.verify_reader(Purpose::Main, Identity::Saved(expected))?;
    Ok(sent)
}

pub fn tags(app: &Application, bvid: &Bvid) -> Result<Vec<String>, RequestError> {
    let user = app.playback_account_for(Purpose::Main)?;
    let tags = app.video_actions().video_tags(bvid, user.cookie.as_ref())?;
    app.verify_reader(
        Purpose::Main,
        user.uid.map_or(Identity::Guest, Identity::Saved),
    )?;
    Ok(tags
        .into_iter()
        .filter(|tag| !tag.name.trim().is_empty())
        .map(|tag| tag.name)
        .collect())
}

pub fn followers(app: &Application, owner: NonZeroU64) -> Result<u64, RequestError> {
    let space = app.space_client()?;
    let (_, count) = space.relationship_counts(owner)?;
    app.verify_reader(
        Purpose::Main,
        space.uid().map_or(Identity::Guest, Identity::Saved),
    )?;
    Ok(count)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Follow {
    pub actor: NonZeroU64,
    pub owner: NonZeroU64,
    pub following: bool,
    pub blocked: bool,
}

pub fn follow_status(app: &Application, owner: NonZeroU64) -> Result<Follow, RequestError> {
    let space = app.space_client()?;
    let actor = space
        .uid()
        .ok_or_else(|| RequestError::SignIn("登录后可关注".into()))?;
    let relation = if actor == owner {
        Default::default()
    } else {
        space.relationship(actor, owner)?
    };
    app.verify_reader(Purpose::Main, Identity::Saved(actor))?;
    Ok(Follow {
        actor,
        owner,
        following: relation.follows(),
        blocked: relation.blocked(),
    })
}

pub fn set_follow(
    app: &Application,
    actor: NonZeroU64,
    owner: NonZeroU64,
    following: bool,
) -> Result<Follow, RequestError> {
    let status = follow_status(app, owner)?;
    if status.actor != actor || status.blocked || actor == owner {
        return Err(RequestError::PermissionDenied);
    }
    if status.following == following {
        Ok(status)
    } else {
        toggle_follow(app, status)
    }
}

pub fn toggle_follow(app: &Application, current: Follow) -> Result<Follow, RequestError> {
    let space = app.space_client()?;
    if space.uid() != Some(current.actor) || current.actor == current.owner || current.blocked {
        return Err(RequestError::PermissionDenied);
    }
    let change = if current.following {
        RelationshipChange::Unfollow
    } else {
        RelationshipChange::Follow
    };
    space.edit_relations(
        current.actor,
        RelationEdit::Relationship(current.owner, change),
    )?;
    app_core::snapshots::mine_following(current.actor).remove(app.snapshots());
    app.verify_reader(Purpose::Main, Identity::Saved(current.actor))?;
    Ok(Follow {
        following: !current.following,
        ..current
    })
}

#[derive(Clone)]
pub struct Folder {
    pub id: NonZeroU64,
    pub name: String,
    pub selected: bool,
    pub full: bool,
}

fn actor(app: &Application, expected: NonZeroU64) -> Result<VideoIdentity, RequestError> {
    let user = VideoIdentity::required(app)?;
    if user.mid() != expected {
        return Err(RequestError::Unavailable("账号已切换，请重试".into()));
    }
    Ok(user)
}

pub fn quick_favorite(
    app: &Application,
    target: &VideoTarget,
    mut status: Status,
    folder: NonZeroU64,
) -> Result<(Status, String), RequestError> {
    let user = actor(app, status.actor)?;
    let change = app.toggle_favorite(target, &user.account(), folder)?;
    app.verify_reader(Purpose::Main, Identity::Saved(status.actor))?;
    status.favorited = change.favorited;
    Ok((status, change.message))
}

pub fn folders(
    app: &Application,
    target: &VideoTarget,
    expected: NonZeroU64,
) -> Result<Vec<Folder>, RequestError> {
    let user = actor(app, expected)?;
    let folders = app.video_actions().video_folders(target, &user.account())?;
    app.verify_reader(Purpose::Main, Identity::Saved(expected))?;
    Ok(folders
        .into_iter()
        .map(|f| {
            let full = f.is_full();
            Folder {
                id: f.id,
                name: f.title,
                selected: f.contains_video,
                full,
            }
        })
        .collect())
}

pub fn card_folders(
    app: &Application,
    id: &app_core::links::VideoId,
    expected: NonZeroU64,
) -> Result<(VideoTarget, Vec<Folder>), RequestError> {
    let user = actor(app, expected)?;
    let account = user.account();
    let target = app
        .catalog()
        .detail_for_playback(id, Some(account.cookie), true)?
        .target()
        .ok_or_else(|| RequestError::Unavailable("无法识别要收藏的视频。".into()))?;
    let folders = app.video_actions().video_folders(&target, &account)?;
    app.verify_reader(Purpose::Main, Identity::Saved(expected))?;
    Ok((
        target,
        folders
            .into_iter()
            .map(|f| {
                let full = f.is_full();
                Folder {
                    id: f.id,
                    name: f.title,
                    selected: f.contains_video,
                    full,
                }
            })
            .collect(),
    ))
}

pub fn toggle_card_folder(
    app: &Application,
    target: &VideoTarget,
    folder: NonZeroU64,
    selected: bool,
    expected: NonZeroU64,
) -> Result<bool, RequestError> {
    let user = actor(app, expected)?;
    let account = user.account();
    if selected {
        app.set_video_folders(target, &account, &[], &[folder])?;
    } else {
        app.set_video_folders(target, &account, &[folder], &[])?;
    }
    app.verify_reader(Purpose::Main, Identity::Saved(expected))?;
    Ok(!selected)
}

#[derive(Clone, Copy)]
pub enum Edit {
    Like,
    Dislike,
    Coin(CoinAmount),
    CoinLike(CoinAmount),
    Folder {
        id: NonZeroU64,
        selected: bool,
        any_selected: bool,
    },
}

pub fn change(
    app: &Application,
    target: &VideoTarget,
    mut current: Status,
    episode: Option<NonZeroU64>,
    edit: Edit,
) -> Result<Status, RequestError> {
    let user = actor(app, current.actor)?;
    let account = user.account();
    let api = app.video_actions();
    match edit {
        Edit::Like => {
            let action = if current.liked {
                VoteAction::Unlike
            } else {
                VoteAction::Like
            };
            api.set_video_vote(target, &account, action)?;
            current.liked = !current.liked;
            current.disliked = false;
        }
        Edit::Dislike => {
            let action = if current.disliked {
                VoteAction::Undislike
            } else {
                VoteAction::Dislike
            };
            api.set_video_vote(target, &account, action)?;
            current.disliked = !current.disliked;
            current.liked = false;
        }
        Edit::Coin(amount) | Edit::CoinLike(amount) => {
            if !amount.fits(current.coins) {
                return Err(RequestError::Unavailable("已达投币上限".into()));
            }
            let also_like = matches!(edit, Edit::CoinLike(_));
            let liked = api.coin_video(target, &account, amount, also_like)?;
            if also_like {
                if liked == Some(true) {
                    current.liked = true;
                    current.disliked = false;
                } else if let Ok(updated) = relation(app, target, episode)
                    && updated.actor == current.actor
                {
                    current.liked = updated.liked;
                    current.disliked = updated.disliked;
                }
            }
            current.coins += amount.count();
        }
        Edit::Folder {
            id,
            selected,
            any_selected,
        } => {
            if selected {
                app.set_video_folders(target, &account, &[], &[id])?;
            } else {
                app.set_video_folders(target, &account, &[id], &[])?;
            }
            current.favorited = any_selected;
        }
    }
    if matches!(edit, Edit::Like | Edit::Coin(_) | Edit::CoinLike(_)) {
        app_core::snapshots::mine_profile(current.actor).remove(app.snapshots());
    } else if matches!(edit, Edit::Folder { .. }) {
        app_core::snapshots::favorite_folders(current.actor).remove(app.snapshots());
    }
    app.verify_reader(Purpose::Main, Identity::Saved(current.actor))?;
    Ok(current)
}

pub fn interaction_account(app: &Application) -> Result<NonZeroU64, RequestError> {
    Ok(VideoIdentity::required(app)?.mid())
}

pub fn toggle_watch_later(
    app: &Application,
    target: &VideoTarget,
    expected: NonZeroU64,
) -> Result<bool, RequestError> {
    let user = actor(app, expected)?;
    let outcome = app.toggle_watch_later(target, &user.account())?;
    app.verify_reader(Purpose::Main, Identity::Saved(expected))?;
    Ok(matches!(outcome, app_core::list::WatchLaterChange::Added))
}

pub fn add_watch_later(
    app: &Application,
    id: &app_core::links::VideoId,
    expected: NonZeroU64,
) -> Result<(), RequestError> {
    let user = actor(app, expected)?;
    app.set_watch_later(id, None, &user.account(), true)?;
    app.verify_reader(Purpose::Main, Identity::Saved(expected))
}

pub fn remove_watch_later(
    app: &Application,
    id: &app_core::links::VideoId,
    expected: NonZeroU64,
) -> Result<(), RequestError> {
    let user = actor(app, expected)?;
    app.set_watch_later(id, None, &user.account(), false)?;
    app.verify_reader(Purpose::Main, Identity::Saved(expected))
}

pub fn delete_watch_later_batch(
    app: &Application,
    uid: NonZeroU64,
    aids: &[NonZeroU64],
) -> Result<(), RequestError> {
    if aids.is_empty() {
        return Err(RequestError::Unavailable("请先选择要移除的视频。".into()));
    }
    let user = actor(app, uid)?;
    let account = user.account();
    let csrf = account.csrf()?;
    app.library()
        .delete_watch_later(account.cookie, csrf, aids)?;
    app.invalidate_watch_later(uid);
    app.verify_reader(Purpose::Main, Identity::Saved(uid))
}

pub fn clear_watch_later(
    app: &Application,
    uid: NonZeroU64,
    cleanup: app_core::list::WatchLaterCleanup,
) -> Result<(), RequestError> {
    let user = actor(app, uid)?;
    let account = user.account();
    let csrf = account.csrf()?;
    app.library()
        .clear_watch_later(account.cookie, csrf, cleanup)?;
    app.invalidate_watch_later(uid);
    app.verify_reader(Purpose::Main, Identity::Saved(uid))
}

pub fn transfer_watch_later(
    app: &Application,
    uid: NonZeroU64,
    aids: &[NonZeroU64],
    destination: NonZeroU64,
    transfer: app_core::list::WatchLaterTransfer,
) -> Result<(), RequestError> {
    if aids.is_empty() {
        return Err(RequestError::Unavailable("请先选择要整理的视频。".into()));
    }
    let user = actor(app, uid)?;
    let account = user.account();
    let csrf = account.csrf()?;
    let owned = app
        .favorites()
        .owned_favorite_folders(uid, account.cookie)?;
    if !owned.iter().any(|f| f.id == destination) {
        return Err(RequestError::Unavailable(
            "目标收藏夹不属于当前账号。".into(),
        ));
    }
    app.library()
        .transfer_watch_later(account.cookie, csrf, aids, destination, transfer, uid)?;
    app.invalidate_folders(uid, &[destination]);
    app_core::snapshots::favorite_folders(uid).remove(app.snapshots());
    if matches!(transfer, app_core::list::WatchLaterTransfer::Move) {
        app.invalidate_watch_later(uid);
    }
    app.verify_reader(Purpose::Main, Identity::Saved(uid))
}

pub fn save_folder(
    app: &Application,
    uid: NonZeroU64,
    folder: Option<&app_core::favorites::Folder>,
    draft: app_core::favorites::FolderDraft,
) -> Result<app_core::favorites::Folder, RequestError> {
    let user = actor(app, uid)?;
    if folder.is_some_and(|f| f.owner != Some(uid)) {
        return Err(RequestError::Unavailable("收藏夹不属于当前账号".into()));
    }
    let saved = app
        .favorites()
        .save_favorite_folder(&user.account(), folder, draft)?;
    app.invalidate_folders(uid, &[saved.id]);
    app_core::snapshots::favorite_folders(uid).remove(app.snapshots());
    app.verify_reader(Purpose::Main, Identity::Saved(uid))?;
    Ok(saved)
}

pub fn delete_folder(
    app: &Application,
    uid: NonZeroU64,
    folder: NonZeroU64,
) -> Result<(), RequestError> {
    let user = actor(app, uid)?;
    let account = user.account();
    let owned = app
        .favorites()
        .owned_favorite_folders(uid, account.cookie)?;
    let Some(target) = owned.iter().find(|f| f.id == folder) else {
        return Err(RequestError::Unavailable("收藏夹不属于当前账号".into()));
    };
    if target.default_folder {
        return Err(RequestError::Unavailable("默认收藏夹无法删除".into()));
    }
    app.favorites().delete_favorite_folder(&account, folder)?;
    app.invalidate_folders(uid, &[folder]);
    app_core::snapshots::favorite_folders(uid).remove(app.snapshots());
    app.verify_reader(Purpose::Main, Identity::Saved(uid))
}

pub fn clean_folder(
    app: &Application,
    uid: NonZeroU64,
    folder: NonZeroU64,
) -> Result<(), RequestError> {
    let user = actor(app, uid)?;
    let account = user.account();
    let owned = app
        .favorites()
        .owned_favorite_folders(uid, account.cookie)?;
    if !owned.iter().any(|f| f.id == folder) {
        return Err(RequestError::Unavailable("收藏夹不属于当前账号".into()));
    }
    app.favorites().clean_favorite_folder(&account, folder)?;
    app.invalidate_folders(uid, &[folder]);
    app_core::snapshots::favorite_folders(uid).remove(app.snapshots());
    app.verify_reader(Purpose::Main, Identity::Saved(uid))
}

pub fn share_folder(
    app: &Application,
    uid: NonZeroU64,
    folder: NonZeroU64,
    text: &str,
) -> Result<(), RequestError> {
    let trimmed = text.trim();
    if trimmed.chars().count() > 500 {
        return Err(RequestError::Unavailable(
            "分享内容不能超过 500 个字符。".into(),
        ));
    }
    let user = actor(app, uid)?;
    app.favorites()
        .share_favorite_folder(&user.account(), folder, trimmed)?;
    app.verify_reader(Purpose::Main, Identity::Saved(uid))
}

pub fn is_favorite_subscribed(
    app: &Application,
    uid: NonZeroU64,
    id: app_core::favorites::SubscriptionId,
) -> Result<bool, RequestError> {
    let user = actor(app, uid)?;
    let subscribed = app
        .favorites()
        .is_favorite_subscription(&user.account(), id)?;
    app.verify_reader(Purpose::Main, Identity::Saved(uid))?;
    Ok(subscribed)
}

pub fn set_favorite_subscription(
    app: &Application,
    uid: NonZeroU64,
    id: app_core::favorites::SubscriptionId,
    subscribed: bool,
) -> Result<(), RequestError> {
    let user = actor(app, uid)?;
    app.favorites()
        .set_favorite_subscription(&user.account(), id, subscribed)?;
    app.verify_reader(Purpose::Main, Identity::Saved(uid))
}

#[derive(Clone, Copy)]
pub enum Batch {
    Copy(NonZeroU64),
    Move(NonZeroU64),
    Remove,
}

pub fn change_favorites(
    app: &Application,
    uid: NonZeroU64,
    folder: NonZeroU64,
    operation: Batch,
    resources: &[app_core::favorites::ResourceId],
) -> Result<(), RequestError> {
    use app_core::favorites::Transfer;
    let user = actor(app, uid)?;
    let account = user.account();
    let owned = app.favorites().favorite_folders(uid, account.cookie)?;
    let owns = |id| owned.iter().any(|f| f.id == id);
    if resources.is_empty() || (!matches!(operation, Batch::Copy(_)) && !owns(folder)) {
        return Err(RequestError::Unavailable("收藏夹已变更，请重新选择".into()));
    }
    match operation {
        Batch::Copy(target) | Batch::Move(target) => {
            if target == folder || !owns(target) {
                return Err(RequestError::Unavailable("请选择其他收藏夹".into()));
            }
            let transfer = if matches!(operation, Batch::Copy(_)) {
                Transfer::Copy
            } else {
                Transfer::Move
            };
            app.favorites()
                .transfer_favorite_resources(&account, transfer, folder, target, resources)?;
            app.invalidate_folders(uid, &[folder, target]);
            app_core::snapshots::favorite_folders(uid).remove(app.snapshots());
        }
        Batch::Remove => {
            app.favorites()
                .set_favorite_resources(&account, resources, &[], &[folder])?;
            app.invalidate_folders(uid, &[folder]);
            app_core::snapshots::favorite_folders(uid).remove(app.snapshots());
        }
    }
    app.verify_reader(Purpose::Main, Identity::Saved(uid))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SortableResource {
    pub id: app_core::favorites::ResourceId,
    pub title: String,
    pub subtitle: String,
}

pub fn folder_resources_for_sort(
    app: &Application,
    uid: NonZeroU64,
    folder: NonZeroU64,
) -> Result<Vec<SortableResource>, RequestError> {
    use app_core::favorites::{FavoriteOrder, FavoriteScope, MANUAL_SORT_LIMIT};
    let user = actor(app, uid)?;
    let account = user.account();
    let owned = app
        .favorites()
        .owned_favorite_folders(uid, account.cookie)?;
    if !owned.iter().any(|f| f.id == folder) {
        return Err(RequestError::Unavailable("收藏夹不属于当前账号".into()));
    }
    let limit = usize::try_from(MANUAL_SORT_LIMIT).unwrap_or(1_000);
    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut page = 1u64;
    loop {
        let fetched = app.favorites().favorite_page(
            FavoriteScope::Folder(folder),
            "",
            FavoriteOrder::Added,
            page,
            Some(account.cookie),
        )?;
        let complete = fetched.complete;
        let has_more = fetched.has_more;
        let before = items.len();
        for entry in fetched.items {
            if let Some(id) = entry.id
                && seen.insert(id)
            {
                items.push(SortableResource {
                    id,
                    title: entry.title,
                    subtitle: entry.subtitle,
                });
                if items.len() >= limit {
                    break;
                }
            }
        }
        if items.len() >= limit || complete || !has_more || items.len() == before {
            break;
        }
        page += 1;
    }
    app.verify_reader(Purpose::Main, Identity::Saved(uid))?;
    Ok(items)
}

pub fn sort_folders(
    app: &Application,
    uid: NonZeroU64,
    order: &[NonZeroU64],
) -> Result<(), RequestError> {
    if order.len() < 2 {
        return Err(RequestError::Unavailable(
            "至少需要两个收藏夹才能排序。".into(),
        ));
    }
    let mut seen = std::collections::HashSet::with_capacity(order.len());
    if !order.iter().all(|id| seen.insert(*id)) {
        return Err(RequestError::Unavailable("收藏夹排序包含重复项。".into()));
    }
    let user = actor(app, uid)?;
    let account = user.account();
    let owned = app
        .favorites()
        .owned_favorite_folders(uid, account.cookie)?;
    if !order.iter().all(|id| owned.iter().any(|f| f.id == *id)) {
        return Err(RequestError::Unavailable(
            "收藏夹已变更，请刷新后重试。".into(),
        ));
    }
    app.favorites().sort_favorite_folders(&account, order)?;
    app.invalidate_folders(uid, order);
    app_core::snapshots::favorite_folders(uid).remove(app.snapshots());
    app.verify_reader(Purpose::Main, Identity::Saved(uid))
}

pub fn sort_folder_resources(
    app: &Application,
    uid: NonZeroU64,
    folder: NonZeroU64,
    order: &[app_core::favorites::ResourceId],
) -> Result<(), RequestError> {
    if order.len() < 2 {
        return Err(RequestError::Unavailable("至少需要两项可排序内容。".into()));
    }
    let mut seen = std::collections::HashSet::with_capacity(order.len());
    if !order.iter().all(|id| seen.insert(*id)) {
        return Err(RequestError::Unavailable("收藏内容排序包含重复项。".into()));
    }
    let user = actor(app, uid)?;
    let account = user.account();
    let owned = app
        .favorites()
        .owned_favorite_folders(uid, account.cookie)?;
    if !owned.iter().any(|f| f.id == folder) {
        return Err(RequestError::Unavailable("收藏夹不属于当前账号".into()));
    }
    app.favorites()
        .sort_favorite_resources(&account, folder, order)?;
    app.invalidate_folders(uid, &[folder]);
    app.verify_reader(Purpose::Main, Identity::Saved(uid))
}

#[cfg(test)]
pub(crate) fn test_client() -> crate::Client {
    static ROOT: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let root = ROOT.get_or_init(|| tempfile::tempdir().unwrap());
    futures_executor::block_on(crate::Client::open(
        root.path().join("files"),
        root.path().join("cache"),
        false,
    ))
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::links::VideoId;
    use futures_executor::block_on;

    #[test]
    fn watch_later_mutations_require_an_authenticated_account() {
        let client = test_client();
        let id = VideoId::Av(NonZeroU64::MIN);
        let target = VideoTarget {
            bvid: Bvid::parse("BV17x411w7KC").unwrap(),
            aid: NonZeroU64::MIN,
        };
        let uid = NonZeroU64::MIN;

        let remove = block_on(client.write({
            let id = id.clone();
            move |app| remove_watch_later(app, &id, uid)
        }));
        assert!(matches!(remove, Err(RequestError::SignIn(_))));

        let add = block_on(client.write(move |app| add_watch_later(app, &id, uid)));
        assert!(matches!(add, Err(RequestError::SignIn(_))));

        let toggle = block_on(client.write(move |app| toggle_watch_later(app, &target, uid)));
        assert!(matches!(toggle, Err(RequestError::SignIn(_))));
    }

    #[test]
    fn favorite_sort_validates_inputs_and_requires_authentication() {
        let client = test_client();
        let uid = NonZeroU64::MIN;
        let f1 = NonZeroU64::new(11).unwrap();
        let f2 = NonZeroU64::new(22).unwrap();
        let r1 = app_core::favorites::ResourceId::video(NonZeroU64::new(101).unwrap());
        let r2 = app_core::favorites::ResourceId::video(NonZeroU64::new(102).unwrap());

        assert!(matches!(
            block_on(client.write(move |app| sort_folders(app, uid, &[f1]))),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(client.write(move |app| sort_folders(app, uid, &[f1, f1]))),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(client.write(move |app| sort_folders(app, uid, &[f1, f2]))),
            Err(RequestError::SignIn(_))
        ));

        assert!(matches!(
            block_on(client.write(move |app| sort_folder_resources(app, uid, f1, &[r1]))),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(client.write(move |app| sort_folder_resources(app, uid, f1, &[r1, r1]))),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(client.write(move |app| sort_folder_resources(app, uid, f1, &[r1, r2]))),
            Err(RequestError::SignIn(_))
        ));
        assert!(matches!(
            block_on(client.read(crate::Priority::Interactive, move |app| {
                folder_resources_for_sort(app, uid, f1)
            })),
            Err(RequestError::SignIn(_))
        ));
    }

    #[test]
    fn favorite_management_and_watch_later_batch_validate_inputs_and_auth() {
        let client = test_client();
        let uid = NonZeroU64::MIN;
        let folder = NonZeroU64::new(11).unwrap();
        let aid = NonZeroU64::new(42).unwrap();
        let long_text = "a".repeat(501);

        assert!(matches!(
            block_on(client.write(move |app| delete_watch_later_batch(app, uid, &[]))),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(client.write(move |app| delete_watch_later_batch(app, uid, &[aid]))),
            Err(RequestError::SignIn(_))
        ));
        assert!(matches!(
            block_on(client.write(move |app| {
                clear_watch_later(app, uid, app_core::list::WatchLaterCleanup::Completed)
            })),
            Err(RequestError::SignIn(_))
        ));
        assert!(matches!(
            block_on(client.write(move |app| {
                transfer_watch_later(
                    app,
                    uid,
                    &[],
                    folder,
                    app_core::list::WatchLaterTransfer::Copy,
                )
            })),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(client.write(move |app| {
                transfer_watch_later(
                    app,
                    uid,
                    &[aid],
                    folder,
                    app_core::list::WatchLaterTransfer::Move,
                )
            })),
            Err(RequestError::SignIn(_))
        ));

        assert!(matches!(
            block_on(client.write(move |app| delete_folder(app, uid, folder))),
            Err(RequestError::SignIn(_))
        ));
        assert!(matches!(
            block_on(client.write(move |app| clean_folder(app, uid, folder))),
            Err(RequestError::SignIn(_))
        ));
        assert!(matches!(
            block_on(client.write(move |app| share_folder(app, uid, folder, &long_text))),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(client.write(move |app| share_folder(app, uid, folder, "推荐收藏"))),
            Err(RequestError::SignIn(_))
        ));
        assert!(matches!(
            block_on(client.write(move |app| {
                set_favorite_subscription(
                    app,
                    uid,
                    app_core::favorites::SubscriptionId::Folder(folder),
                    false,
                )
            })),
            Err(RequestError::SignIn(_))
        ));
        assert!(matches!(
            block_on(client.read(crate::Priority::Interactive, move |app| {
                is_favorite_subscribed(
                    app,
                    uid,
                    app_core::favorites::SubscriptionId::Season(folder),
                )
            })),
            Err(RequestError::SignIn(_))
        ));
    }
}
