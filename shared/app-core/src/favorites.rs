use std::{collections::BTreeMap, num::NonZeroU64, path::Path, time::Duration};

use chrono::{DateTime, Utc};
use http::HeaderValue;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    Episode, RequestError,
    links::{FavoriteFolderLink, LinkTarget},
    pgc::FollowStatus,
    pgc_browse::BrowseKind,
    video::{VideoAccount, VideoTarget},
};

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Preferences {
    pub quick_favorite: bool,
    pub default_folders: BTreeMap<NonZeroU64, NonZeroU64>,
}

impl Preferences {
    pub fn target(&self, account: NonZeroU64) -> Option<NonZeroU64> {
        self.default_folders
            .get(&account)
            .copied()
            .filter(|_| self.quick_favorite)
    }
}

pub struct FavoriteChange {
    pub favorited: bool,
    pub message: String,
}

impl crate::Application {
    pub fn toggle_favorite(
        &self,
        target: &VideoTarget,
        account: &VideoAccount<'_>,
        id: NonZeroU64,
    ) -> Result<FavoriteChange, RequestError> {
        let folders = self.video_actions().video_folders(target, account)?;
        let folder = folders
            .iter()
            .find(|f| f.id == id)
            .ok_or_else(|| RequestError::Unavailable("默认收藏夹已移除，请重新选择。".into()))?;
        if folder.contains_video {
            self.set_video_folders(target, account, &[], &[id])?;
            Ok(FavoriteChange {
                favorited: folders.iter().any(|f| f.id != id && f.contains_video),
                message: format!("已从 {} 取消收藏", folder.title),
            })
        } else {
            if folder.is_full() {
                return Err(RequestError::Unavailable(format!("收藏夹「{}」已满。", folder.title)));
            }
            self.set_video_folders(target, account, &[id], &[])?;
            Ok(FavoriteChange {
                favorited: true,
                message: format!("已收藏到 {}", folder.title),
            })
        }
    }
}

pub const PAGE_SIZE: u64 = 20;
pub const MANUAL_SORT_LIMIT: u64 = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FavoriteScope {
    All(NonZeroU64),
    Folder(NonZeroU64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FavoriteOrder {
    #[default]
    Added,
    Views,
    Published,
}

impl FavoriteOrder {
    pub const ALL: [Self; 3] = [Self::Added, Self::Views, Self::Published];

    pub fn label(self) -> &'static str {
        match self {
            Self::Added => "最近收藏",
            Self::Views => "最多播放",
            Self::Published => "最近投稿",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SubscriptionId {
    Folder(NonZeroU64),
    Season(NonZeroU64),
}

#[derive(Clone)]
pub struct Subscription {
    pub id: SubscriptionId,
    pub folder: Folder,
    pub available: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ResourceId {
    pub id: NonZeroU64,
    pub kind: ResourceKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ResourceKind {
    Video,
    Audio,
    Episode,
    Other(u32),
}

impl ResourceId {
    pub fn video(id: NonZeroU64) -> Self {
        Self { id, kind: ResourceKind::Video }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Folder {
    pub id: NonZeroU64,
    pub owner: Option<NonZeroU64>,
    pub title: String,
    pub intro: String,
    pub cover: Option<String>,
    pub media_count: u64,
    pub contains_video: bool,
    pub subscribed: Option<bool>,
    pub default_folder: bool,
    pub public: bool,
}

pub fn default_folder(folders: &[Folder]) -> Option<&Folder> {
    folders
        .iter()
        .find(|folder| folder.is_default())
        .or_else(|| folders.first())
}

impl Folder {
    pub fn is_default(&self) -> bool {
        self.default_folder
    }

    pub fn is_public(&self) -> bool {
        self.public
    }

    pub fn capacity(&self) -> u64 {
        if self.is_default() { 50_000 } else { 1_000 }
    }

    pub fn is_full(&self) -> bool {
        self.media_count >= self.capacity()
    }

    pub fn link(&self) -> Url {
        FavoriteFolderLink(self.id).to_url()
    }
}

pub enum FolderChange {
    Save(Folder),
    Delete(NonZeroU64),
    Sort(Vec<NonZeroU64>),
}

impl FolderChange {
    pub fn apply(&self, folders: &mut Vec<Folder>) {
        match self {
            Self::Save(saved) => match folders.iter_mut().find(|folder| folder.id == saved.id) {
                Some(folder) => {
                    folder.title.clone_from(&saved.title);
                    folder.intro.clone_from(&saved.intro);
                    folder.cover.clone_from(&saved.cover);
                    folder.public = saved.public;
                }
                None => folders.push(saved.clone()),
            },
            Self::Delete(id) => folders.retain(|folder| folder.id != *id),
            Self::Sort(order) => {
                folders.sort_by_cached_key(|folder| {
                    order.iter().position(|id| *id == folder.id).unwrap_or(order.len())
                });
            }
        }
    }
}

pub struct FolderDraft {
    pub title: String,
    pub intro: String,
    pub cover: Option<String>,
    pub public: bool,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct FavoriteResource {
    pub owner_id: Option<NonZeroU64>,
    pub id: Option<ResourceId>,
    pub title: String,
    pub subtitle: String,
    pub cover: Option<String>,
    pub target: Option<LinkTarget>,
    pub duration: Option<Duration>,
    pub added_at: Option<DateTime<Utc>>,
    pub views: Option<u64>,
}

impl FavoriteResource {
    pub fn episode(self) -> Option<Episode> {
        let LinkTarget::Video(link) = self.target? else {
            return None;
        };
        Some(Episode {
            cover: self.cover,
            cid: None,
            link,
            title: self.title,
            duration: self.duration,
        })
    }
}

#[derive(Serialize, Deserialize)]
pub struct FavoritePage {
    pub complete: bool,
    pub total: Option<u64>,
    pub items: Vec<FavoriteResource>,
    pub info: Option<Folder>,
    pub has_more: bool,
}

impl FavoritePage {
    pub fn fetch_end(
        filtered: bool,
        fetch: impl Fn(u64) -> Result<FavoritePage, RequestError>,
    ) -> Result<(u64, FavoritePage), RequestError> {
        let first = fetch(1)?;
        if !first.has_more {
            return Ok((1, first));
        }
        if first.complete() {
            return Ok(((first.items.len() as u64).div_ceil(PAGE_SIZE), first));
        }
        let mut low = 1;
        let mut high = if filtered {
            2
        } else {
            first.total.unwrap_or(0).div_ceil(PAGE_SIZE).max(2)
        };
        let mut end = fetch(high)?;
        while end.has_more {
            low = high;
            high = high
                .checked_mul(2)
                .ok_or_else(|| RequestError::Retryable("收藏页数超出范围。".into()))?;
            end = fetch(high)?;
        }
        while end.items.is_empty() && high - low > 1 {
            let middle = low + (high - low) / 2;
            let result = fetch(middle)?;
            if result.has_more {
                low = middle;
            } else {
                high = middle;
                end = result;
            }
        }
        if !end.items.is_empty() {
            return Ok((high, end));
        }
        for page in (2..=low).rev() {
            let result = fetch(page)?;
            if !result.items.is_empty() {
                return Ok((page, result));
            }
        }
        Ok((1, first))
    }

    pub fn complete(&self) -> bool {
        self.complete
    }

    pub fn page(mut self, page: u64) -> Self {
        if self.complete {
            let offset = page.saturating_sub(1).saturating_mul(PAGE_SIZE);
            self.has_more = offset.saturating_add(PAGE_SIZE) < self.items.len() as u64;
            self.items = self
                .items
                .into_iter()
                .skip(usize::try_from(offset).unwrap_or(usize::MAX))
                .take(PAGE_SIZE as usize)
                .collect();
            self.complete = false;
        }
        self
    }
}

pub struct SubscriptionPage {
    pub items: Vec<Subscription>,
    pub has_more: bool,
}

#[derive(Clone, Copy)]
pub enum Transfer {
    Copy,
    Move,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FavoriteCategory {
    Pgc(BrowseKind, FollowStatus),
    Articles,
    Notes(NoteKind),
    Topics,
    Courses,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoteKind {
    Private,
    Published,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FavoriteEntryTarget {
    Pgc { season: NonZeroU64, status: FollowStatus },
    Article(NonZeroU64),
    Note { kind: NoteKind, id: NonZeroU64 },
    Topic(NonZeroU64),
    Course(NonZeroU64),
}

pub struct FavoriteEntry {
    pub title: String,
    pub subtitle: String,
    pub cover: Option<String>,
    pub link: Option<LinkTarget>,
    pub action: Option<FavoriteEntryTarget>,
}

pub struct FavoriteEntryPage {
    pub items: Vec<FavoriteEntry>,
    pub has_more: bool,
}

pub trait Favorites {
    fn favorite_folders(
        &self,
        owner: NonZeroU64,
        cookie: &HeaderValue,
    ) -> Result<Vec<Folder>, RequestError>;

    fn owned_favorite_folders(
        &self,
        owner: NonZeroU64,
        cookie: &HeaderValue,
    ) -> Result<Vec<Folder>, RequestError>;

    fn is_favorite_subscription(
        &self,
        account: &VideoAccount<'_>,
        target: SubscriptionId,
    ) -> Result<bool, RequestError>;

    fn favorite_page(
        &self,
        scope: FavoriteScope,
        keyword: &str,
        order: FavoriteOrder,
        page: u64,
        cookie: Option<&HeaderValue>,
    ) -> Result<FavoritePage, RequestError>;

    fn favorite_subscriptions(
        &self,
        owner: NonZeroU64,
        page: u64,
        cookie: &HeaderValue,
    ) -> Result<SubscriptionPage, RequestError>;

    fn subscribed_season_page(
        &self,
        id: NonZeroU64,
        page: u64,
        cookie: Option<&HeaderValue>,
    ) -> Result<FavoritePage, RequestError>;

    fn save_favorite_folder(
        &self,
        account: &VideoAccount<'_>,
        folder: Option<&Folder>,
        draft: FolderDraft,
    ) -> Result<Folder, RequestError>;

    fn upload_favorite_cover(
        &self,
        account: &VideoAccount<'_>,
        path: &Path,
    ) -> Result<String, RequestError>;

    fn delete_favorite_folder(
        &self,
        account: &VideoAccount<'_>,
        folder: NonZeroU64,
    ) -> Result<(), RequestError>;

    fn clean_favorite_folder(
        &self,
        account: &VideoAccount<'_>,
        folder: NonZeroU64,
    ) -> Result<(), RequestError>;

    fn sort_favorite_folders(
        &self,
        account: &VideoAccount<'_>,
        folders: &[NonZeroU64],
    ) -> Result<(), RequestError>;

    fn sort_favorite_resources(
        &self,
        account: &VideoAccount<'_>,
        folder: NonZeroU64,
        order: &[ResourceId],
    ) -> Result<(), RequestError>;

    fn set_favorite_resources(
        &self,
        account: &VideoAccount<'_>,
        resources: &[ResourceId],
        add: &[NonZeroU64],
        remove: &[NonZeroU64],
    ) -> Result<(), RequestError>;

    fn transfer_favorite_resources(
        &self,
        account: &VideoAccount<'_>,
        operation: Transfer,
        source: NonZeroU64,
        destination: NonZeroU64,
        resources: &[ResourceId],
    ) -> Result<(), RequestError>;

    fn set_favorite_subscription(
        &self,
        account: &VideoAccount<'_>,
        id: SubscriptionId,
        subscribed: bool,
    ) -> Result<(), RequestError>;

    fn share_favorite_folder(
        &self,
        account: &VideoAccount<'_>,
        folder: NonZeroU64,
        text: &str,
    ) -> Result<(), RequestError>;
}

pub trait FavoriteCategories {
    fn favorite_entries(
        &self,
        category: FavoriteCategory,
        page: u64,
        owner: NonZeroU64,
        cookie: &HeaderValue,
        csrf: Option<&str>,
    ) -> Result<FavoriteEntryPage, RequestError>;

    fn remove_favorite_entry(
        &self,
        account: &VideoAccount<'_>,
        entry: FavoriteEntryTarget,
    ) -> Result<(), RequestError>;

    fn delete_notes(
        &self,
        account: &VideoAccount<'_>,
        kind: NoteKind,
        ids: &[NonZeroU64],
    ) -> Result<(), RequestError>;
}
