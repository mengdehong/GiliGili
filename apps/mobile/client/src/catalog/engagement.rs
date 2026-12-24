use std::num::NonZeroU64;

use app_core::{
    Application, RequestError,
    accounts::{Identity, Purpose},
    links::Bvid,
    space::relations::{RelationEdit, RelationshipChange},
    video::{CoinAmount, VideoIdentity, VideoTarget, Vote, VoteAction},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub actor: NonZeroU64,
    pub liked: bool,
    pub coins: u8,
    pub favorited: bool,
}

pub fn status(app: &Application, target: &VideoTarget) -> Result<Status, RequestError> {
    let user = VideoIdentity::required(app)?;
    let relation = app
        .video_actions()
        .video_relation(target, &user.account())?;
    app.verify_reader(Purpose::Main, Identity::Saved(user.mid()))?;
    Ok(Status {
        actor: user.mid(),
        liked: relation.vote == Vote::Like,
        coins: relation.coins,
        favorited: relation.favorited,
    })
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
    Coin(CoinAmount),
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
        }
        Edit::Coin(amount) => {
            if !amount.fits(current.coins) {
                return Err(RequestError::Unavailable("已达投币上限".into()));
            }
            api.coin_video(target, &account, amount, false)?;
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
