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

pub fn status(app: &Application, target: &VideoTarget) -> Result<Status, RequestError> {
    relation(app, target, None)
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
) -> Result<(), RequestError> {
    if draft.text.trim().is_empty() || draft.text.chars().count() > 100 {
        return Err(RequestError::Unavailable("请输入 1 至 100 个字符".into()));
    }
    let (session, buvid) = app.selected_session(Purpose::Main)?;
    let session = session
        .filter(|s| s.account().mid == expected && s.csrf().is_some())
        .ok_or_else(|| RequestError::SignIn("请重新登录主账号".into()))?;
    app.danmaku()
        .send_danmaku(bvid, cid, draft, &session, buvid.as_ref())?;
    app.verify_reader(Purpose::Main, Identity::Saved(expected))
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
        .map(|f| Folder {
            id: f.id,
            name: f.title,
            selected: f.contains_video,
        })
        .collect())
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
    app.verify_reader(Purpose::Main, Identity::Saved(uid))?;
    Ok(saved)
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
        }
        Batch::Remove => {
            app.favorites()
                .set_favorite_resources(&account, resources, &[], &[folder])?;
            app.invalidate_folders(uid, &[folder]);
        }
    }
    app.verify_reader(Purpose::Main, Identity::Saved(uid))
}
