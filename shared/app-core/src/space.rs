use crate::{RequestError, favorites::FavoritePage};
use std::{collections::BTreeSet, num::NonZeroU64, sync::Arc};

pub mod account;
pub mod content;
pub mod relations;

use content::{CollectionId, ContentKind, ContentPage, Cursor, Medal, Profile};
use relations::{
    ConnectionEdit, FollowGroup, RelationBatchResult, RelationEdit, RelationList, RelationPage,
    Relationship,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum UserLevel {
    Senior,
    #[serde(untagged)]
    Regular(u8),
}

impl UserLevel {
    pub fn new(level: u8, senior: bool) -> Self {
        if level == 6 && senior {
            Self::Senior
        } else {
            Self::Regular(level)
        }
    }
}

pub type SpaceClient = Arc<dyn SpaceSession>;

pub trait SpaceSession: Send + Sync {
    fn relationship(&self, owner: NonZeroU64, target: NonZeroU64) -> Result<Relationship, RequestError>;
    fn followed_users(
        &self,
        owner: NonZeroU64,
        targets: &[NonZeroU64],
    ) -> Result<BTreeSet<NonZeroU64>, RequestError>;
    fn followed_by(&self, owner: NonZeroU64, target: NonZeroU64) -> Result<bool, RequestError>;
    fn relation_list(
        &self,
        target: &RelationList,
        page: NonZeroU64,
    ) -> Result<RelationPage, RequestError>;
    fn relationship_counts(&self, uid: NonZeroU64) -> Result<(u64, u64), RequestError>;
    fn follow_groups(&self, owner: NonZeroU64) -> Result<Vec<FollowGroup>, RequestError>;
    fn edit_relations(&self, owner: NonZeroU64, edit: RelationEdit) -> Result<(), RequestError>;
    fn edit_connections(
        &self,
        owner: NonZeroU64,
        edit: ConnectionEdit,
        targets: BTreeSet<NonZeroU64>,
    ) -> Result<RelationBatchResult, RequestError>;
    fn dynamic_posts(
        &self,
        uid: NonZeroU64,
        keyword: &str,
        page: u64,
        offset: Option<&str>,
        filter: crate::dynamics::Source,
    ) -> Result<crate::dynamics::FeedPage, RequestError>;
    fn content(
        &self,
        uid: NonZeroU64,
        kind: ContentKind,
        keyword: &str,
        cursor: Option<&Cursor>,
    ) -> Result<ContentPage, RequestError>;
    fn collection(
        &self,
        uid: NonZeroU64,
        id: CollectionId,
        cursor: Option<&Cursor>,
    ) -> Result<ContentPage, RequestError>;
    fn favorite_season(
        &self,
        owner: NonZeroU64,
        id: NonZeroU64,
        page: u64,
    ) -> Result<FavoritePage, RequestError>;
    fn profile(&self, uid: NonZeroU64) -> Result<Profile, RequestError>;
    fn mine_profile(&self) -> Result<Profile, RequestError>;
    fn mine_banner(&self) -> Result<Option<String>, RequestError>;
    fn mine_dynamic_count(&self) -> Result<u64, RequestError>;
    fn medals(&self, uid: NonZeroU64) -> Result<Vec<Medal>, RequestError>;
    fn uid(&self) -> Option<NonZeroU64>;
}

impl crate::Application {
    pub fn collection_playback(
        &self,
        owner: NonZeroU64,
        id: CollectionId,
        sync: bool,
        current: impl Fn() -> bool,
    ) -> Result<Option<(Vec<crate::Episode>, crate::list::Continuation)>, RequestError> {
        use crate::{accounts::Identity, links::LinkTarget, list::Continuation};
        if !matches!(
            id,
            CollectionId::Season(_) | CollectionId::SubscribedSeason(_) | CollectionId::Series(_)
        ) {
            return Ok(None);
        }
        let client = self.space_client()?;
        let uid = self.watch_sync_uid()?;
        let identity = uid.map_or(Identity::Guest, Identity::Saved);
        let context = crate::network::ReadContext::current();
        let current = || current() && !context.cancelled();
        let mut entries = Vec::new();
        let mut cursor: Option<Cursor> = None;
        loop {
            if !current() {
                return Ok(None);
            }
            let page = client.collection(owner, id, cursor.as_ref())?;
            entries.extend(page.items.into_iter().filter_map(|item| {
                let content::ItemTarget::Link(LinkTarget::Video(link)) = item.target else {
                    return None;
                };
                Some(crate::Episode {
                    link,
                    title: item.title,
                    cover: item.image,
                    cid: None,
                    duration: item.video_metadata.and_then(|data| data.duration),
                })
            }));
            let Some(next) = page.next else { break };
            if next.page <= cursor.as_ref().map_or(1, |at| at.page) || next.page > 100 {
                return Ok(None);
            }
            cursor = Some(next);
        }
        entries.reverse();
        if !current() {
            return Ok(None);
        }
        let history = self.episode_history(&entries, identity, sync)?;
        if !current() || self.watch_sync_uid()? != uid || self.space_client()?.uid() != client.uid() {
            return Ok(None);
        }
        let target = history.continuation();
        Ok(match target {
            Continuation::First | Continuation::Replay => None,
            _ => Some((entries, target)),
        })
    }
}
