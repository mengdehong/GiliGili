use std::{
    collections::{BTreeMap, BTreeSet},
    num::{NonZeroU64},
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use app_core::{
    RequestError,
    accounts::{Account, Buvid, Session},
    comments::Emote,
    dynamics::{FeedItem, FeedPage, Source as DynamicSource},
    favorites::{FavoritePage, FavoriteResource, ResourceId},
    links::{LinkTarget, VideoId, VideoLink},
    live_events::{DanmakuMedal, DanmakuSender, LiveDanmaku, LiveEvent},
    live_interaction::{
        EmoteAction, FanMedal, LiveClient, LiveEmote, LiveInteraction, LiveLike, MedalDisplay,
        MedalDisplayOption, MedalPage, OutgoingDanmaku, PendingTrace, RankEntry, RankPeriod,
        ReportReason as LiveReportReason, ShieldEdit, ShieldUser, Shields, TraceSession,
    },
    messages::{
        AssistantCursor, AssistantPage, ChatSettings, Conversation, ConversationId, EmoteSource,
        History as ChatHistory, HistoryCursor, Inbox, InboxCursor, InboxEntry, InboxMenu, LikeActor,
        LikeCursor, LikePage, Message, MessageBody, MessageKeywords, MessagePreference, MessagesClient,
        MessagesSession, NoticeCursor, NoticeKind, NoticePage, Notification,
        Outgoing as OutgoingMessage, ReadReceipt, ReportReason as MessageReportReason, SessionGroup,
        UnreadCounts,
    },
    pgc::{FollowStatus, SeasonLink},
    pgc_browse::BrowseKind,
    sessions::Sessions,
    space::{
        SpaceClient, SpaceSession,
        account::{
            BalanceRecord, CoinBalance, LoginDevice, LoginRecord, Membership, MembershipTier, OwnSpace,
            OwnSpaceSession, PrivacySetting, Profile as AccountProfile, ProfileFields, ProfileSummary,
        },
        content::{
            CollectionId, ContentItem, ContentKind, ContentPage, Cursor as SpaceCursor, ItemTarget,
            Live as SpaceLive, Medal as SpaceMedal, Profile as SpaceProfile,
            Reservation as SpaceReservation, SpaceTab, Tab as SpaceTabDef, VideoMetadata,
        },
        relations::{
            ConnectionEdit, FollowGroup, FollowState, GroupId, RelationBatchResult, RelationEdit,
            RelationList, RelationPage, RelationUser, Relationship, RelationshipChange,
        },
    },
    streams::LiveArea,
};

use crate::{
    DEMO_USER_MID, DEMO_USER_NAME,
    fixtures::{DemoState, cover_path, now_unix_secs, nz64, utc_at},
    remote::DemoRemote,
};

impl Sessions for DemoRemote {
    fn messages(&self, session: Session, _buvid: Option<Buvid>) -> MessagesClient {
        Arc::new(DemoMessagesSession {
            state: self.state.clone(),
            account: session.account().clone(),
        })
    }

    fn space(&self, session: Option<Session>, _buvid: Option<Buvid>) -> SpaceClient {
        Arc::new(DemoSpaceSession {
            state: self.state.clone(),
            viewer: session.map(|s| s.account().mid),
        })
    }

    fn own_space(&self, session: Session, _buvid: Option<Buvid>) -> OwnSpace {
        Arc::new(DemoOwnSpaceSession {
            state: self.state.clone(),
            owner: session.account().mid,
        })
    }

    fn live(&self, session: Option<&Session>, _buvid: Option<&Buvid>) -> LiveClient {
        Arc::new(DemoLiveSession {
            state: self.state.clone(),
            viewer: session.map(|s| s.account().mid),
        })
    }
}

struct DemoSpaceSession {
    state: Arc<Mutex<DemoState>>,
    viewer: Option<NonZeroU64>,
}

impl DemoSpaceSession {
    fn build_space_profile(&self, s: &DemoState, uid: NonZeroU64) -> Result<SpaceProfile, RequestError> {
        let creator = s
            .creators
            .get(&uid)
            .ok_or_else(|| RequestError::Unavailable(String::from("未找到该用户空间。")))?;
        let video_items = Self::creator_video_items(s, uid, "");
        let collections: Vec<(String, CollectionId)> = s
            .videos
            .iter()
            .filter(|v| v.owner_id == uid)
            .filter_map(|v| Some((v.collection_title.clone()?, CollectionId::Season(v.collection_id?))))
            .fold(Vec::new(), |mut acc, item| {
                if !acc.iter().any(|(_, id)| *id == item.1) {
                    acc.push(item);
                }
                acc
            });

        let tabs = vec![
            SpaceTabDef {
                kind: SpaceTab::Home,
                sections: vec![ContentKind::Videos, ContentKind::Dynamics, ContentKind::Favorites],
                collections: collections.clone(),
            },
            SpaceTabDef {
                kind: SpaceTab::Dynamics,
                sections: vec![ContentKind::Dynamics],
                collections: Vec::new(),
            },
            SpaceTabDef {
                kind: SpaceTab::Uploads,
                sections: vec![ContentKind::Videos, ContentKind::Articles],
                collections,
            },
            SpaceTabDef {
                kind: SpaceTab::Favorites,
                sections: vec![ContentKind::Favorites],
                collections: Vec::new(),
            },
            SpaceTabDef {
                kind: SpaceTab::Bangumi,
                sections: vec![ContentKind::Bangumi, ContentKind::Cinema],
                collections: Vec::new(),
            },
        ];

        let live = creator.room_id.and_then(|room_id| {
            let room = s.live_rooms.iter().find(|r| r.room_id == room_id)?;
            Some(SpaceLive {
                room: room.room_id,
                title: room.title.clone(),
                online: room.live,
            })
        });

        let following_count = if uid.get() == DEMO_USER_MID {
            u64::try_from(s.relationships.values().filter(|rel| rel.follows()).count())
                .unwrap_or(creator.following_count)
        } else {
            creator.following_count
        };

        let name = if uid.get() == DEMO_USER_MID {
            s.profile_fields.uname.clone()
        } else {
            creator.name.clone()
        };
        let description = if uid.get() == DEMO_USER_MID {
            s.profile_fields.sign.clone().unwrap_or_default()
        } else {
            creator.bio.clone()
        };
        let avatar = if uid.get() == DEMO_USER_MID {
            s.profile_avatar.clone()
        } else {
            creator.avatar.clone()
        };

        Ok(SpaceProfile {
            uid,
            name,
            avatar: Some(avatar),
            banner: Some(creator.banner.clone()),
            description,
            level: Some(creator.level),
            following: Some(following_count),
            followers: Some(creator.followers_count),
            tabs,
            default_tab: Some(SpaceTab::Home),
            previews: vec![(ContentKind::Videos, ContentPage::done(video_items))],
            live,
            reservations: if uid == nz64(720101) {
                vec![SpaceReservation {
                    title: String::from("空间站夜间过境实时观测"),
                    time: Some(String::from("今晚 20:30 直播")),
                    url: None,
                }]
            } else {
                Vec::new()
            },
            medals_visible: true,
        })
    }

    fn creator_video_items(s: &DemoState, uid: NonZeroU64, keyword: &str) -> Vec<ContentItem> {
        let kw = keyword.trim().to_lowercase();
        s.videos
            .iter()
            .filter(|v| v.owner_id == uid)
            .filter(|v| kw.is_empty() || v.title.to_lowercase().contains(&kw))
            .map(|v| ContentItem {
                article_id: None,
                title: v.title.clone(),
                description: v.description.clone(),
                image: Some(v.cover.clone()),
                target: ItemTarget::Link(LinkTarget::Video(VideoLink {
                    id: VideoId::Bv(v.bvid.clone()),
                    part: None,
                    start: None,
                })),
                video_metadata: Some(VideoMetadata {
                    creator: Some(v.owner_name.clone()),
                    duration: Some(Duration::from_secs(v.total_duration_secs())),
                    views: Some(v.views),
                    published_at: Some(utc_at(i64::try_from(v.published_at).unwrap_or(1_766_800_000))),
                }),
            })
            .collect()
    }
}

impl SpaceSession for DemoSpaceSession {
    fn relationship(
        &self,
        _owner: NonZeroU64,
        target: NonZeroU64,
    ) -> Result<Relationship, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_blocked(target) {
            return Ok(Relationship {
                state: FollowState::Blocked,
                special: false,
                followed_at: None,
                groups: Vec::new(),
            });
        }
        Ok(guard.relationships.get(&target).cloned().unwrap_or_default())
    }

    fn followed_users(
        &self,
        _owner: NonZeroU64,
        targets: &[NonZeroU64],
    ) -> Result<BTreeSet<NonZeroU64>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(targets.iter().copied().filter(|&uid| guard.is_followed(uid)).collect())
    }

    fn followed_by(&self, _owner: NonZeroU64, target: NonZeroU64) -> Result<bool, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .relationships
            .get(&target)
            .is_some_and(|r| r.state == FollowState::Mutual))
    }

    fn relation_list(
        &self,
        target: &RelationList,
        _page: NonZeroU64,
    ) -> Result<RelationPage, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut users = Vec::new();
        for creator in guard.creators.values() {
            if creator.uid.get() == DEMO_USER_MID {
                continue;
            }
            let rel = if guard.is_blocked(creator.uid) {
                Relationship {
                    state: FollowState::Blocked,
                    special: false,
                    followed_at: None,
                    groups: Vec::new(),
                }
            } else {
                guard.relationships.get(&creator.uid).cloned().unwrap_or_default()
            };
            let include = match target {
                RelationList::Following { .. } => rel.follows(),
                RelationList::Fans(_) => true,
                RelationList::MutualFans(_) | RelationList::Mutual(_) => {
                    rel.state == FollowState::Mutual
                }
                RelationList::QuietFollowing(_) => rel.state == FollowState::Quiet,
                RelationList::Blacklist => rel.blocked(),
                RelationList::Group { group, .. } => {
                    rel.follows()
                        && (rel.groups.contains(group) || (*group == GroupId::SPECIAL && rel.special))
                }
                RelationList::SearchFollowing { name, .. } => {
                    rel.follows() && creator.name.to_lowercase().contains(&name.trim().to_lowercase())
                }
            };
            if include {
                users.push(RelationUser {
                    uid: creator.uid,
                    name: creator.name.clone(),
                    avatar: Some(creator.avatar.clone()),
                    signature: Some(creator.bio.clone()),
                    relationship: rel,
                    live: creator.room_id.is_some(),
                });
            }
        }
        Ok(RelationPage { users, has_more: false })
    }

    fn relationship_counts(&self, uid: NonZeroU64) -> Result<(u64, u64), RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if uid.get() == DEMO_USER_MID {
            let following =
                u64::try_from(guard.relationships.values().filter(|rel| rel.follows()).count())
                    .unwrap_or(0);
            let fans = guard.creators.get(&uid).map(|c| c.followers_count).unwrap_or(1_280);
            return Ok((following, fans));
        }
        let Some(creator) = guard.creators.get(&uid) else {
            return Ok((0, 0));
        };
        Ok((creator.following_count, creator.followers_count))
    }

    fn follow_groups(&self, _owner: NonZeroU64) -> Result<Vec<FollowGroup>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .follow_groups
            .iter()
            .map(|(id, name)| {
                let count = u64::try_from(
                    guard
                        .relationships
                        .values()
                        .filter(|r| {
                            r.follows()
                                && (r.groups.contains(id) || (*id == GroupId::SPECIAL && r.special))
                        })
                        .count(),
                )
                .unwrap_or(0);
                FollowGroup { id: *id, name: name.clone(), count }
            })
            .collect())
    }

    fn edit_relations(&self, _owner: NonZeroU64, edit: RelationEdit) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match edit {
            RelationEdit::Relationship(target, change) => match change {
                RelationshipChange::Follow => {
                    guard.blocked_authors.remove(&target);
                    let was_followed = guard.is_followed(target);
                    guard.relationships.insert(
                        target,
                        Relationship {
                            state: FollowState::Following,
                            special: false,
                            followed_at: i64::try_from(now_unix_secs()).ok(),
                            groups: vec![GroupId::DEFAULT],
                        },
                    );
                    if !was_followed && let Some(c) = guard.creators.get_mut(&target) {
                        c.followers_count = c.followers_count.saturating_add(1);
                    }
                }
                RelationshipChange::Unfollow | RelationshipChange::RemoveFan => {
                    let was_followed = guard.is_followed(target);
                    guard.relationships.remove(&target);
                    if was_followed && let Some(c) = guard.creators.get_mut(&target) {
                        c.followers_count = c.followers_count.saturating_sub(1);
                    }
                }
                RelationshipChange::Block => {
                    let label = guard.creators.get(&target).map(|c| c.name.clone()).unwrap_or_default();
                    guard.blocked_authors.insert(target, label);
                    guard.relationships.insert(
                        target,
                        Relationship {
                            state: FollowState::Blocked,
                            special: false,
                            followed_at: None,
                            groups: Vec::new(),
                        },
                    );
                }
                RelationshipChange::Unblock => {
                    guard.blocked_authors.remove(&target);
                    if guard.relationships.get(&target).is_some_and(Relationship::blocked) {
                        guard.relationships.remove(&target);
                    }
                }
            },
            RelationEdit::Special(target, special) => {
                let entry = guard.relationships.entry(target).or_insert_with(|| Relationship {
                    state: FollowState::Following,
                    special,
                    followed_at: i64::try_from(now_unix_secs()).ok(),
                    groups: vec![GroupId::DEFAULT],
                });
                entry.special = special;
            }
            RelationEdit::CreateGroup(name) => {
                let next_gid = guard.follow_groups.iter().map(|(g, _)| g.0).max().unwrap_or(100) + 1;
                guard.follow_groups.push((GroupId(next_gid), name));
            }
            RelationEdit::RenameGroup(gid, name) => {
                if let Some(slot) = guard.follow_groups.iter_mut().find(|(id, _)| *id == gid) {
                    slot.1 = name;
                }
            }
            RelationEdit::DeleteGroup(gid) => {
                guard.follow_groups.retain(|(id, _)| *id != gid);
                for rel in guard.relationships.values_mut() {
                    rel.groups.retain(|g| *g != gid);
                }
            }
            RelationEdit::SortGroups(order) => {
                guard.follow_groups.sort_by_key(|(id, _)| {
                    order.iter().position(|item| item == id).unwrap_or(order.len())
                });
            }
            RelationEdit::AssignGroups(target, groups) => {
                if let Some(rel) = guard.relationships.get_mut(&target) {
                    rel.groups = groups.into_iter().collect();
                }
            }
            RelationEdit::Report { .. } => {}
        }
        Ok(())
    }

    fn edit_connections(
        &self,
        owner: NonZeroU64,
        edit: ConnectionEdit,
        targets: BTreeSet<NonZeroU64>,
    ) -> Result<RelationBatchResult, RequestError> {
        let mut completed = Vec::new();
        for target in targets {
            let res = self.edit_relations(owner, edit.for_target(target));
            completed.push((target, res));
        }
        Ok(RelationBatchResult { completed, paused: None })
    }

    fn dynamic_posts(
        &self,
        uid: NonZeroU64,
        keyword: &str,
        _page: u64,
        offset: Option<&str>,
        _filter: DynamicSource,
    ) -> Result<FeedPage, RequestError> {
        if offset.is_some() {
            return Ok(FeedPage {
                items: Vec::new(),
                next: None,
                update_baseline: None,
                sorts: Vec::new(),
                default_sort: None,
            });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let kw = keyword.trim().to_lowercase();
        let items: Vec<FeedItem> = guard
            .dynamics
            .iter()
            .filter(|p| p.author.as_ref().is_some_and(|a| a.id == uid))
            .filter(|p| {
                kw.is_empty()
                    || p.title.to_lowercase().contains(&kw)
                    || app_core::dynamics::plain_text(p).to_lowercase().contains(&kw)
            })
            .cloned()
            .map(|p| FeedItem::Post(Box::new(p)))
            .collect();
        Ok(FeedPage {
            items,
            next: None,
            update_baseline: Some(String::from("demo-baseline-1")),
            sorts: Vec::new(),
            default_sort: None,
        })
    }

    fn content(
        &self,
        uid: NonZeroU64,
        kind: ContentKind,
        keyword: &str,
        cursor: Option<&SpaceCursor>,
    ) -> Result<ContentPage, RequestError> {
        if cursor.is_some_and(|c| c.page > 1) {
            return Ok(ContentPage::done(Vec::new()));
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let items = match kind {
            ContentKind::Videos | ContentKind::AllUploads => {
                Self::creator_video_items(&guard, uid, keyword)
            }
            ContentKind::Articles => guard
                .articles
                .values()
                .filter(|a| a.author.as_ref().is_some_and(|p| p.id == uid))
                .map(|a| ContentItem {
                    article_id: a.column_id(),
                    title: a.display_title(),
                    description: a.summary.clone(),
                    image: a.cover.clone(),
                    target: ItemTarget::Link(LinkTarget::Page(a.source.url())),
                    video_metadata: None,
                })
                .collect(),
            ContentKind::Favorites => guard
                .folders
                .iter()
                .filter(|f| f.owner == Some(uid) || uid.get() == DEMO_USER_MID)
                .map(|f| ContentItem {
                    article_id: None,
                    title: f.title.clone(),
                    description: f.intro.clone(),
                    image: f.cover.clone(),
                    target: ItemTarget::Collection(CollectionId::Favorite(f.id)),
                    video_metadata: None,
                })
                .collect(),
            ContentKind::Collections => guard
                .videos
                .iter()
                .filter(|v| v.owner_id == uid)
                .filter_map(|v| {
                    let cid = v.collection_id?;
                    let title = v.collection_title.clone()?;
                    Some((
                        cid,
                        ContentItem {
                            article_id: None,
                            title,
                            description: String::from("精选视频合集"),
                            image: Some(v.cover.clone()),
                            target: ItemTarget::Collection(CollectionId::Season(cid)),
                            video_metadata: None,
                        },
                    ))
                })
                .fold(Vec::new(), |mut acc, (cid, item)| {
                    if !acc.iter().any(|(id, _)| *id == cid) {
                        acc.push((cid, item));
                    }
                    acc
                })
                .into_iter()
                .map(|(_, item)| item)
                .collect(),
            ContentKind::Bangumi | ContentKind::Cinema => {
                let want = if kind == ContentKind::Bangumi {
                    BrowseKind::Anime
                } else {
                    BrowseKind::Film
                };
                guard
                    .seasons
                    .iter()
                    .filter(|s| {
                        s.browse_kind == want
                            && guard
                                .season_follows
                                .get(&s.id)
                                .is_some_and(|st| *st != FollowStatus::Unfollowed)
                    })
                    .map(|s| ContentItem {
                        article_id: None,
                        title: s.title.clone(),
                        description: s.subtitle.clone(),
                        image: Some(s.cover.clone()),
                        target: ItemTarget::Link(LinkTarget::Page(crate::fixtures::fixed_https_url(
                            &SeasonLink::Season(s.id).address(),
                        ))),
                        video_metadata: None,
                    })
                    .collect()
            }
            ContentKind::RecentLikes => guard
                .videos
                .iter()
                .filter(|v| {
                    guard
                        .video_relations
                        .get(&v.aid)
                        .is_some_and(|r| r.vote == app_core::video::Vote::Like)
                })
                .map(|v| ContentItem {
                    article_id: None,
                    title: v.title.clone(),
                    description: v.description.clone(),
                    image: Some(v.cover.clone()),
                    target: ItemTarget::Link(LinkTarget::Video(VideoLink {
                        id: VideoId::Bv(v.bvid.clone()),
                        part: None,
                        start: None,
                    })),
                    video_metadata: None,
                })
                .collect(),
            ContentKind::RecentCoins => guard
                .videos
                .iter()
                .filter(|v| guard.video_relations.get(&v.aid).is_some_and(|r| r.coins > 0))
                .map(|v| ContentItem {
                    article_id: None,
                    title: v.title.clone(),
                    description: v.description.clone(),
                    image: Some(v.cover.clone()),
                    target: ItemTarget::Link(LinkTarget::Video(VideoLink {
                        id: VideoId::Bv(v.bvid.clone()),
                        part: None,
                        start: None,
                    })),
                    video_metadata: None,
                })
                .collect(),
            _ => Vec::new(),
        };
        Ok(ContentPage::done(items))
    }

    fn collection(
        &self,
        _uid: NonZeroU64,
        id: CollectionId,
        cursor: Option<&SpaceCursor>,
    ) -> Result<ContentPage, RequestError> {
        if cursor.is_some_and(|c| c.page > 1) {
            return Ok(ContentPage::done(Vec::new()));
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let items = match id {
            CollectionId::Season(cid)
            | CollectionId::SubscribedSeason(cid)
            | CollectionId::Series(cid) => guard
                .videos
                .iter()
                .filter(|v| v.collection_id == Some(cid))
                .map(|v| ContentItem {
                    article_id: None,
                    title: v.title.clone(),
                    description: v.description.clone(),
                    image: Some(v.cover.clone()),
                    target: ItemTarget::Link(LinkTarget::Video(VideoLink {
                        id: VideoId::Bv(v.bvid.clone()),
                        part: None,
                        start: None,
                    })),
                    video_metadata: Some(VideoMetadata {
                        creator: Some(v.owner_name.clone()),
                        duration: Some(Duration::from_secs(v.total_duration_secs())),
                        views: Some(v.views),
                        published_at: None,
                    }),
                })
                .collect(),
            CollectionId::Favorite(fid) => guard
                .folder_resources
                .get(&fid)
                .into_iter()
                .flatten()
                .map(|r| ContentItem {
                    article_id: None,
                    title: r.title.clone(),
                    description: r.subtitle.clone(),
                    image: r.cover.clone(),
                    target: r.target.clone().map_or(ItemTarget::None, ItemTarget::Link),
                    video_metadata: Some(VideoMetadata {
                        creator: Some(r.subtitle.clone()),
                        duration: r.duration,
                        views: r.views,
                        published_at: r.added_at,
                    }),
                })
                .collect(),
            CollectionId::Article(_) => Vec::new(),
        };
        Ok(ContentPage::done(items))
    }

    fn favorite_season(
        &self,
        _owner: NonZeroU64,
        id: NonZeroU64,
        page: u64,
    ) -> Result<FavoritePage, RequestError> {
        if page > 1 {
            return Ok(FavoritePage {
                complete: false,
                total: Some(0),
                items: Vec::new(),
                info: None,
                has_more: false,
            });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let items: Vec<FavoriteResource> = guard
            .videos
            .iter()
            .filter(|v| v.collection_id == Some(id))
            .map(|v| FavoriteResource {
                owner_id: Some(v.owner_id),
                id: Some(ResourceId::video(v.aid)),
                title: v.title.clone(),
                subtitle: v.owner_name.clone(),
                cover: Some(v.cover.clone()),
                target: Some(LinkTarget::Video(VideoLink {
                    id: VideoId::Bv(v.bvid.clone()),
                    part: None,
                    start: None,
                })),
                duration: Some(Duration::from_secs(v.total_duration_secs())),
                added_at: None,
                views: Some(v.views),
            })
            .collect();
        Ok(FavoritePage {
            complete: true,
            total: u64::try_from(items.len()).ok(),
            items,
            info: None,
            has_more: false,
        })
    }

    fn profile(&self, uid: NonZeroU64) -> Result<SpaceProfile, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.build_space_profile(&guard, uid)
    }

    fn mine_profile(&self) -> Result<SpaceProfile, RequestError> {
        let uid = self.viewer.unwrap_or_else(|| nz64(DEMO_USER_MID));
        self.profile(uid)
    }

    fn mine_banner(&self) -> Result<Option<String>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(Some(cover_path(&guard.media_base_url, 0)))
    }

    fn mine_dynamic_count(&self) -> Result<u64, RequestError> {
        let uid = self.viewer.unwrap_or_else(|| nz64(DEMO_USER_MID));
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let count = guard
            .dynamics
            .iter()
            .filter(|p| p.author.as_ref().is_some_and(|a| a.id == uid))
            .count();
        Ok(u64::try_from(count).unwrap_or(0))
    }

    fn medals(&self, _uid: NonZeroU64) -> Result<Vec<SpaceMedal>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .live_medals
            .iter()
            .map(|m| SpaceMedal {
                creator: Some(m.anchor_name.clone()),
                avatar: m
                    .anchor
                    .and_then(|id| guard.creators.get(&id))
                    .map(|c| c.avatar.clone()),
                name: m.name.clone(),
                level: m.level,
                user: m.anchor,
            })
            .collect())
    }

    fn uid(&self) -> Option<NonZeroU64> {
        self.viewer
    }
}

struct DemoOwnSpaceSession {
    state: Arc<Mutex<DemoState>>,
    owner: NonZeroU64,
}

impl OwnSpaceSession for DemoOwnSpaceSession {
    fn summary(&self) -> Result<ProfileSummary, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let creator = guard.creators.get(&self.owner);
        Ok(ProfileSummary {
            membership: Membership::Active {
                tier: MembershipTier::Annual,
                expires_at: Some(utc_at(1_830_000_000)),
            },
            avatar: Some(guard.profile_avatar.clone()),
            level: Some(
                creator
                    .map(|c| c.level)
                    .unwrap_or_else(|| app_core::space::UserLevel::new(6, false)),
            ),
            coin_balance: CoinBalance::new(guard.coin_balance),
            bcoin_balance: CoinBalance::new(5.0),
        })
    }

    fn profile(&self) -> Result<AccountProfile, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(AccountProfile {
            fields: guard.profile_fields.clone(),
            face: Some(guard.profile_avatar.clone()),
        })
    }

    fn save_profile(&self, fields: &ProfileFields) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.profile_fields = fields.clone();
        if let Some(c) = guard.creators.get_mut(&self.owner) {
            c.name.clone_from(&fields.uname);
            if let Some(sign) = &fields.sign {
                c.bio.clone_from(sign);
            }
        }
        Ok(())
    }

    fn upload_avatar(&self, _path: &Path) -> Result<(), RequestError> {
        Ok(())
    }

    fn upload_avatar_bytes(&self, _bytes: &[u8]) -> Result<(), RequestError> {
        Ok(())
    }

    fn privacy(&self) -> Result<Vec<PrivacySetting>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.privacy_settings.clone())
    }

    fn save_privacy(&self, settings: &[PrivacySetting]) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        for update in settings {
            if let Some(slot) = guard.privacy_settings.iter_mut().find(|s| s.key == update.key) {
                slot.enabled = update.enabled;
            } else {
                guard.privacy_settings.push(*update);
            }
        }
        Ok(())
    }

    fn devices(&self) -> Result<Vec<LoginDevice>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .login_devices
            .iter()
            .map(|(name, current, time, src)| LoginDevice {
                device_name: Some(name.clone()),
                is_current_device: Some(*current),
                latest_login_at: Some(time.clone()),
                source: Some(src.clone()),
            })
            .collect())
    }

    fn login_history(&self) -> Result<Vec<LoginRecord>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .login_records
            .iter()
            .map(|(ip, time, geo)| LoginRecord {
                ip: Some(ip.clone()),
                time_at: Some(time.clone()),
                geo: Some(geo.clone()),
            })
            .collect())
    }

    fn coin_history(&self) -> Result<Vec<BalanceRecord>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .coin_records
            .iter()
            .map(|(time, delta, reason)| BalanceRecord {
                time: time.clone(),
                delta: delta.clone(),
                reason: reason.clone(),
            })
            .collect())
    }

    fn experience_history(&self) -> Result<Vec<BalanceRecord>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .exp_records
            .iter()
            .map(|(time, delta, reason)| BalanceRecord {
                time: time.clone(),
                delta: delta.clone(),
                reason: reason.clone(),
            })
            .collect())
    }
}

struct DemoMessagesSession {
    state: Arc<Mutex<DemoState>>,
    account: Account,
}

impl MessagesSession for DemoMessagesSession {
    fn emotes(&self, _source: EmoteSource) -> Result<Vec<Emote>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .emote_packages
            .iter()
            .flat_map(|p| &p.items)
            .filter_map(|choice| match choice {
                app_core::comments::EmoteChoice::Image(e) => Some(e.clone()),
                app_core::comments::EmoteChoice::Text(_) => None,
            })
            .collect())
    }

    fn owner(&self) -> NonZeroU64 {
        self.account.mid
    }

    fn account(&self) -> &Account {
        &self.account
    }

    fn history(
        &self,
        id: ConversationId,
        before: Option<&HistoryCursor>,
    ) -> Result<ChatHistory, RequestError> {
        if before.is_some() {
            return Ok(ChatHistory {
                messages: Vec::new(),
                emotes: BTreeMap::new(),
                next: None,
                receipt: None,
            });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let messages = guard.chat_messages.get(&id).cloned().unwrap_or_default();
        let mut emotes = BTreeMap::new();
        for pkg in &guard.emote_packages {
            for item in &pkg.items {
                if let app_core::comments::EmoteChoice::Image(e) = item {
                    emotes.insert(e.token.clone(), e.clone());
                }
            }
        }
        Ok(ChatHistory { messages, emotes, next: None, receipt: None })
    }

    fn send(&self, id: ConversationId, message: OutgoingMessage) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let key = guard.alloc_id();
        let ts = now_unix_secs();
        let body = match message {
            OutgoingMessage::Text(text) => MessageBody::Text(text),
            OutgoingMessage::Image(_) | OutgoingMessage::ImageBytes(_) => MessageBody::Image {
                url: cover_path(&guard.media_base_url, 0),
                width: 960,
                height: 540,
            },
            OutgoingMessage::Share(card) => MessageBody::Card {
                title: card.title,
                description: card.description,
                cover: card.cover,
                target: None,
                expired: false,
            },
        };
        let preview = body.clone().preview();
        let msg = Message {
            sender: Some(self.account.mid),
            timestamp: ts,
            body,
            conversation: id,
            owner: self.account.mid,
            key: Some(key),
        };
        guard.chat_messages.entry(id).or_default().push(msg);
        if let Some(conv) = guard.conversations.iter_mut().find(|c| c.id == id) {
            conv.preview = preview;
            conv.timestamp = ts;
        } else {
            let peer_uid = id.uid();
            let (name, avatar) = guard
                .creators
                .get(&peer_uid)
                .map(|c| (c.name.clone(), Some(c.avatar.clone())))
                .unwrap_or_else(|| (format!("用户 {peer_uid}"), None));
            guard.conversations.insert(
                0,
                Conversation {
                    id,
                    name,
                    avatar,
                    preview,
                    unread: 0,
                    pinned: false,
                    muted: false,
                    timestamp: ts,
                },
            );
        }
        Ok(())
    }

    fn recall(&self, id: ConversationId, message: &Message) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(list) = guard.chat_messages.get_mut(&id)
            && let Some(slot) = list.iter_mut().find(|m| m.key == message.key && m.key.is_some())
        {
            slot.body = MessageBody::Recalled;
        }
        Ok(())
    }

    fn assistant_messages(
        &self,
        _cursor: Option<&AssistantCursor>,
    ) -> Result<AssistantPage, RequestError> {
        Ok(AssistantPage { messages: Vec::new(), next: None })
    }

    fn unread(&self) -> Result<UnreadCounts, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let conversations = guard.conversations.iter().map(|c| c.unread).sum();
        Ok(UnreadCounts {
            conversations,
            reply: 1,
            mention: 0,
            like: 1,
            system: 0,
        })
    }

    fn notifications(
        &self,
        kind: NoticeKind,
        cursor: Option<&NoticeCursor>,
    ) -> Result<NoticePage, RequestError> {
        if cursor.is_some() {
            return Ok(NoticePage { items: Vec::new(), next: None });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let items = guard.notifications.iter().filter(|n| n.kind == kind).cloned().collect();
        Ok(NoticePage { items, next: None })
    }

    fn mark_notice_read(&self, _notice: &Notification) -> Result<(), RequestError> {
        Ok(())
    }

    fn delete_notification(&self, notice: &Notification) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(nid) = notice.id() {
            guard.notifications.retain(|n| n.id() != Some(nid));
        }
        Ok(())
    }

    fn set_like_muted(&self, notice: &Notification, muted: bool) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(nid) = notice.id() {
            for item in &mut guard.notifications {
                if item.id() == Some(nid) {
                    item.muted = muted;
                }
            }
        }
        Ok(())
    }

    fn like_details(
        &self,
        _notice: &Notification,
        cursor: Option<&LikeCursor>,
    ) -> Result<LikePage, RequestError> {
        if cursor.is_some() {
            return Ok(LikePage { items: Vec::new(), next: None });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let items = [720102_u64, 720103]
            .into_iter()
            .filter_map(|uid| guard.creators.get(&nz64(uid)))
            .map(|c| LikeActor {
                uid: Some(c.uid),
                name: c.name.clone(),
                avatar: Some(c.avatar.clone()),
                timestamp: now_unix_secs().saturating_sub(1800),
            })
            .collect();
        Ok(LikePage { items, next: None })
    }

    fn chat_settings(&self, id: ConversationId) -> Result<ChatSettings, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.chat_settings.get(&id).copied().unwrap_or(ChatSettings {
            push: Some(true),
            muted: false,
            pinned: false,
            blocked: false,
        }))
    }

    fn set_muted(&self, id: ConversationId, muted: bool) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.chat_settings.entry(id).or_insert(ChatSettings {
            push: Some(true),
            muted,
            pinned: false,
            blocked: false,
        });
        entry.muted = muted;
        if let Some(conv) = guard.conversations.iter_mut().find(|c| c.id == id) {
            conv.muted = muted;
        }
        Ok(())
    }

    fn set_push(&self, id: ConversationId, enabled: bool) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.chat_settings.entry(id).or_insert(ChatSettings {
            push: Some(enabled),
            muted: false,
            pinned: false,
            blocked: false,
        });
        entry.push = Some(enabled);
        Ok(())
    }

    fn set_blocked(&self, id: ConversationId, blocked: bool) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.chat_settings.entry(id).or_insert(ChatSettings {
            push: Some(true),
            muted: false,
            pinned: false,
            blocked,
        });
        entry.blocked = blocked;
        Ok(())
    }

    fn report(
        &self,
        _id: ConversationId,
        _message: Option<&Message>,
        _reason: MessageReportReason,
        _description: &str,
    ) -> Result<(), RequestError> {
        Ok(())
    }

    fn settings(&self) -> Result<Vec<MessagePreference>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.message_preferences.clone())
    }

    fn set_setting(&self, preference: MessagePreference) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match preference {
            MessagePreference::Toggle(toggle, value) => {
                if let Some(slot) = guard
                    .message_preferences
                    .iter_mut()
                    .find(|p| matches!(p, MessagePreference::Toggle(t, _) if *t == toggle))
                {
                    *slot = MessagePreference::Toggle(toggle, value);
                } else {
                    guard.message_preferences.push(preference);
                }
            }
            MessagePreference::Audience(kind, audience) => {
                if let Some(slot) = guard
                    .message_preferences
                    .iter_mut()
                    .find(|p| matches!(p, MessagePreference::Audience(k, _) if *k == kind))
                {
                    *slot = MessagePreference::Audience(kind, audience);
                } else {
                    guard.message_preferences.push(preference);
                }
            }
        }
        Ok(())
    }

    fn keywords(&self) -> Result<MessageKeywords, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(MessageKeywords {
            words: guard.message_keywords.clone(),
            max_length: 20,
            max_count: 50,
        })
    }

    fn add_keyword(&self, keyword: &str) -> Result<(), RequestError> {
        let trimmed = keyword.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.message_keywords.iter().any(|w| w == trimmed) {
            guard.message_keywords.push(trimmed.to_owned());
        }
        Ok(())
    }

    fn delete_keyword(&self, keyword: &str) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.message_keywords.retain(|w| w != keyword);
        Ok(())
    }

    fn inbox(&self, group: SessionGroup, cursor: Option<&InboxCursor>) -> Result<Inbox, RequestError> {
        if cursor.is_some() || group != SessionGroup::MAIN {
            return Ok(Inbox {
                entries: Vec::new(),
                next: None,
                menu: InboxMenu {
                    read_all: true,
                    clear: true,
                    settings: true,
                    contacts: true,
                },
            });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut list = guard.conversations.clone();
        list.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.timestamp.cmp(&a.timestamp)));
        let entries = list.into_iter().map(InboxEntry::Conversation).collect();
        Ok(Inbox {
            entries,
            next: None,
            menu: InboxMenu {
                read_all: true,
                clear: true,
                settings: true,
                contacts: true,
            },
        })
    }

    fn mark_read(&self, id: ConversationId) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(conv) = guard.conversations.iter_mut().find(|c| c.id == id) {
            conv.unread = 0;
        }
        Ok(())
    }

    fn mark_history_read(&self, receipt: ReadReceipt) -> Result<(), RequestError> {
        self.mark_read(receipt.id)
    }

    fn conversation_unread(&self, id: ConversationId) -> Result<u64, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.conversations.iter().find(|c| c.id == id).map_or(0, |c| c.unread))
    }

    fn mark_all_read(&self, _group: SessionGroup) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        for conv in &mut guard.conversations {
            conv.unread = 0;
        }
        Ok(())
    }

    fn clear_inbox(&self, _group: SessionGroup) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.conversations.clear();
        Ok(())
    }

    fn set_pinned(&self, id: ConversationId, pinned: bool) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(conv) = guard.conversations.iter_mut().find(|c| c.id == id) {
            conv.pinned = pinned;
        }
        let entry = guard.chat_settings.entry(id).or_insert(ChatSettings {
            push: Some(true),
            muted: false,
            pinned,
            blocked: false,
        });
        entry.pinned = pinned;
        Ok(())
    }

    fn delete_conversation(&self, id: ConversationId) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.conversations.retain(|c| c.id != id);
        Ok(())
    }
}

struct DemoTraceSession;

impl TraceSession for DemoTraceSession {
    fn prepare(self: Box<Self>) -> Result<PendingTrace, RequestError> {
        Ok(Box::new(|| {
            Ok((Box::new(DemoTraceSession) as Box<dyn TraceSession>, Duration::from_secs(60)))
        }))
    }
}

struct DemoLiveSession {
    state: Arc<Mutex<DemoState>>,
    viewer: Option<NonZeroU64>,
}

impl LiveInteraction for DemoLiveSession {
    fn uid(&self) -> Option<NonZeroU64> {
        self.viewer
    }

    fn emotes(&self, _room: NonZeroU64) -> Result<Vec<LiveEmote>, RequestError> {
        Ok(vec![
            LiveEmote {
                label: String::from("[打call]"),
                image: None,
                action: EmoteAction::Insert,
            },
            LiveEmote {
                label: String::from("[干杯]"),
                image: None,
                action: EmoteAction::Insert,
            },
        ])
    }

    fn send(&self, room: NonZeroU64, outgoing: OutgoingDanmaku<'_>) -> Result<(), RequestError> {
        let uid = self
            .viewer
            .ok_or_else(|| RequestError::SignIn(String::from("请先登录后再发送直播弹幕。")))?;
        let text = match outgoing {
            OutgoingDanmaku::Text { message, .. } => message.trim().to_owned(),
            OutgoingDanmaku::Emote(code) => code.to_owned(),
        };
        if text.is_empty() {
            return Err(RequestError::Unavailable(String::from("请输入弹幕内容。")));
        }
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let id = guard.alloc_id();
        let sender_name = if uid.get() == DEMO_USER_MID {
            guard.profile_fields.uname.clone()
        } else {
            String::from(DEMO_USER_NAME)
        };
        let medal = guard.live_medals.iter().find(|m| m.wearing).map(|m| DanmakuMedal {
            name: m.name.clone(),
            level: u64::from(m.level),
            lit: true,
        });
        let item = LiveDanmaku {
            text,
            sender: Some(DanmakuSender { uid, name: sender_name }),
            medal,
            image: None,
            emotes: Vec::new(),
            id: Some(format!("demo-live-{id}")),
            reply_to: None,
            report: None,
        };
        if let Some(room_rec) = guard.live_rooms.iter_mut().find(|r| r.room_id == room) {
            room_rec.initial_messages.push(item.clone());
        }
        if let Some(subs) = guard.live_subscribers.get_mut(&room) {
            subs.retain(|tx| tx.try_send(Ok(LiveEvent::Danmaku(Box::new(item.clone())))).is_ok());
        }
        Ok(())
    }

    fn shields(&self, _room: NonZeroU64) -> Result<Shields, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(Shields {
            keywords: guard.live_shield_keywords.clone(),
            users: guard.live_shield_users.clone(),
        })
    }

    fn edit_shield(
        &self,
        _room: NonZeroU64,
        edit: &ShieldEdit,
    ) -> Result<Option<ShieldUser>, RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match edit {
            ShieldEdit::AddKeyword(kw) => {
                if !guard.live_shield_keywords.contains(kw) {
                    guard.live_shield_keywords.push(kw.clone());
                }
                Ok(None)
            }
            ShieldEdit::RemoveKeyword(kw) => {
                guard.live_shield_keywords.retain(|item| item != kw);
                Ok(None)
            }
            ShieldEdit::AddUser(user) => {
                if !guard.live_shield_users.iter().any(|u| u.uid == user.uid) {
                    guard.live_shield_users.push(user.clone());
                }
                Ok(Some(user.clone()))
            }
            ShieldEdit::RemoveUser(user) => {
                guard.live_shield_users.retain(|u| u.uid != user.uid);
                Ok(None)
            }
        }
    }

    fn report(
        &self,
        _room: NonZeroU64,
        _message: &LiveDanmaku,
        _reason: LiveReportReason,
    ) -> Result<(), RequestError> {
        Ok(())
    }

    fn medals(
        &self,
        _room: NonZeroU64,
        _anchor: Option<NonZeroU64>,
        page: u32,
    ) -> Result<MedalPage, RequestError> {
        if page > 1 {
            return Ok(MedalPage { items: Vec::new(), has_more: false });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let items = guard
            .live_medals
            .iter()
            .map(|m| FanMedal {
                id: m.id,
                anchor: m.anchor,
                anchor_name: m.anchor_name.clone(),
                name: m.name.clone(),
                level: m.level,
                wearing: m.wearing,
            })
            .collect();
        Ok(MedalPage { items, has_more: false })
    }

    fn wear(&self, _room: NonZeroU64, medal: Option<NonZeroU64>) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        for m in &mut guard.live_medals {
            m.wearing = Some(m.id) == medal;
        }
        Ok(())
    }

    fn medal_display(&self, _room: NonZeroU64) -> Result<MedalDisplay, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(MedalDisplay {
            hide_profile: Some(guard.live_medal_hide_profile),
            only_wearing: Some(guard.live_medal_only_wearing),
        })
    }

    fn set_medal_display(
        &self,
        _room: NonZeroU64,
        option: MedalDisplayOption,
        value: bool,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match option {
            MedalDisplayOption::HideProfile => guard.live_medal_hide_profile = value,
            MedalDisplayOption::OnlyWearing => guard.live_medal_only_wearing = value,
        }
        Ok(())
    }

    fn ranking(
        &self,
        _room: NonZeroU64,
        _anchor: NonZeroU64,
        _period: RankPeriod,
    ) -> Result<Vec<RankEntry>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok([720103_u64, 720102, 720105, DEMO_USER_MID]
            .into_iter()
            .enumerate()
            .filter_map(|(i, uid)| {
                let c = guard.creators.get(&nz64(uid))?;
                Some(RankEntry {
                    uid: Some(c.uid),
                    name: Some(c.name.clone()),
                    score: Some(5_200_u64.saturating_sub(u64::try_from(i * 980).unwrap_or(0))),
                })
            })
            .collect())
    }

    fn prepare_like(
        &self,
        _room: NonZeroU64,
        _anchor: Option<NonZeroU64>,
        _count: u32,
    ) -> Result<LiveLike, RequestError> {
        Ok(Box::new(|| Ok(())))
    }

    fn begin_trace(
        &self,
        _room: NonZeroU64,
        _anchor: NonZeroU64,
        _area: LiveArea,
    ) -> Result<Box<dyn TraceSession>, RequestError> {
        Ok(Box::new(DemoTraceSession))
    }
}
