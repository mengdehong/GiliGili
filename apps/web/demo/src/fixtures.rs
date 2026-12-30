use std::{
    collections::{BTreeMap, HashMap, HashSet},
    num::{NonZeroU32, NonZeroU64},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use app_core::{
    Collection, Episode, SupporterAccess, VideoDetail, VideoPart,
    accounts::{Buvid, Identity, Purpose, Session},
    article::Article,
    comments::{Comment, EmotePackage, Subject},
    danmaku::{AccountRule, Danmaku},
    dynamics::{Post, Topic, Vote as DynamicVote},
    favorites::{FavoriteResource, Folder},
    feed::{AppFeedback, Card, CardTarget, FeedbackKind, FeedbackReason, RankCategory},
    history::{PlaybackSettings, ResumePoint, SearchHint, WatchPoint, WatchProgress},
    links::{Bvid, VideoId, VideoLink},
    list::Progress,
    live_browse::{LiveArea, LiveRoomCard},
    live_events::{LiveDanmaku, SuperChat},
    live_interaction::{FanMedal as LiveFanMedal, ShieldUser},
    messages::{ChatSettings, Conversation, ConversationId, Message, MessagePreference, Notification},
    pgc::{FollowStatus, SeasonEpisode, SeasonKind, SeasonLink},
    pgc_browse::{BrowseKind, FilmCategory, PgcCard},
    pgc_reviews::{OwnShortReview, Review},
    segments::{CommunitySegment, PgcSegment},
    space::{
        UserLevel,
        account::{PrivacyKey, PrivacySetting, ProfileFields},
        relations::{GroupId, Relationship},
    },
    video::{Relation, Staff, VideoStats},
};
use chrono::{DateTime, Utc};
use media_core::playback::PlayerOptions;
use url::Url;

pub(crate) const fn nz64(value: u64) -> NonZeroU64 {
    match NonZeroU64::new(value) {
        Some(v) => v,
        None => NonZeroU64::MIN,
    }
}

pub(crate) const fn nz32(value: u32) -> NonZeroU32 {
    match NonZeroU32::new(value) {
        Some(v) => v,
        None => NonZeroU32::MIN,
    }
}

pub(crate) fn bvid_for_aid(aid: NonZeroU64) -> Bvid {
    if let Some(bvid) = Bvid::from_aid(aid) {
        return bvid;
    }
    #[expect(clippy::expect_used, reason = "NonZeroU64::MIN is always < 2^51")]
    Bvid::from_aid(NonZeroU64::MIN).expect("valid minimum aid")
}

pub(crate) fn fixed_https_url(raw: &str) -> Url {
    if let Ok(url) = Url::parse(raw) {
        return url;
    }
    #[expect(clippy::expect_used, reason = "fixed valid HTTPS constant")]
    Url::parse("https://www.bilibili.com/").expect("valid site origin")
}

pub(crate) fn now_system() -> SystemTime {
    let now = media_core::time::system_now();
    if now
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() > 1_700_000_000)
        .unwrap_or(false)
    {
        now
    } else {
        UNIX_EPOCH + Duration::from_secs(1_767_000_000)
    }
}

pub(crate) fn now_unix_secs() -> u64 {
    now_system()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(1_767_000_000)
}

pub(crate) fn now_utc() -> DateTime<Utc> {
    let secs = i64::try_from(now_unix_secs()).unwrap_or(1_767_000_000);
    DateTime::from_timestamp(secs, 0).unwrap_or(DateTime::UNIX_EPOCH)
}

pub(crate) fn utc_at(secs: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(secs, 0).unwrap_or(DateTime::UNIX_EPOCH)
}

pub(crate) fn cover_path(base: &str, index: usize) -> String {
    let trimmed = base.trim_end_matches('/');
    let idx = index % 16;
    if trimmed.is_empty() {
        format!("/covers/{idx}.webp")
    } else {
        format!("{trimmed}/covers/{idx}.webp")
    }
}

pub(crate) fn video_path(base: &str) -> String {
    let trimmed = base.trim_end_matches('/');
    if trimmed.is_empty() {
        String::from("/orbit/earth.mp4")
    } else {
        format!("{trimmed}/orbit/earth.mp4")
    }
}

pub(crate) const fn cover_dimensions(index: usize) -> (u32, u32) {
    match index % 16 {
        0 => (960, 540),
        1..=5 | 10 => (608, 342),
        _ => (434, 244),
    }
}

#[derive(Clone)]
pub(crate) struct CreatorRecord {
    pub uid: NonZeroU64,
    pub name: String,
    pub avatar: String,
    pub banner: String,
    pub bio: String,
    pub level: UserLevel,
    pub vip: bool,
    pub verified: bool,
    pub following_count: u64,
    pub followers_count: u64,
    pub room_id: Option<NonZeroU64>,
    pub medal_name: String,
    pub medal_level: u32,
}

#[derive(Clone)]
pub(crate) struct VideoRecord {
    pub aid: NonZeroU64,
    pub bvid: Bvid,
    pub title: String,
    pub description: String,
    pub cover: String,
    pub owner_id: NonZeroU64,
    pub owner_name: String,
    pub owner_avatar: String,
    pub published_at: u64,
    pub category: String,
    pub rank_category: RankCategory,
    pub reason: Option<String>,
    pub badge: Option<String>,
    pub tags: Vec<(NonZeroU64, String)>,
    pub parts: Vec<VideoPart>,
    pub collection_id: Option<NonZeroU64>,
    pub collection_title: Option<String>,
    pub views: u64,
    pub danmaku_count: u64,
    pub replies_count: u64,
    pub favorites_count: u64,
    pub coins_count: u64,
    pub shares_count: u64,
    pub likes_count: u64,
    pub chapters: Vec<(f64, f64, String)>,
    pub notes: Vec<(NonZeroU64, String, String, String)>,
    pub subtitles_zh: Vec<(u64, u64, String)>,
    pub subtitles_en: Vec<(u64, u64, String)>,
    pub base_danmaku: Vec<Danmaku>,
}

impl VideoRecord {
    pub fn primary_cid(&self) -> NonZeroU64 {
        self.parts
            .first()
            .map(|p| p.cid)
            .unwrap_or_else(|| nz64(self.aid.get().saturating_mul(10) + 1))
    }

    pub fn total_duration_secs(&self) -> u64 {
        self.parts
            .first()
            .and_then(|p| p.duration)
            .map(|d| d.as_secs())
            .unwrap_or(24)
    }

    pub fn to_feed_card(&self, followed: bool) -> Card {
        Card {
            target: CardTarget::Video(VideoId::Bv(self.bvid.clone())),
            title: self.title.clone(),
            cover: Some(self.cover.clone()),
            owner: self.owner_name.clone(),
            owner_id: Some(self.owner_id),
            aid: Some(self.aid),
            cid: Some(self.primary_cid()),
            duration: Some(self.total_duration_secs()),
            views: Some(self.views),
            danmaku: Some(self.danmaku_count),
            likes: Some(self.likes_count),
            published: i64::try_from(self.published_at).ok(),
            categories: vec![self.category.clone()],
            reason: self.reason.clone(),
            badge: self.badge.clone(),
            followed,
            app_feedback: Some(AppFeedback {
                goto: String::from("av"),
                id: self.aid,
                reasons: vec![
                    FeedbackReason {
                        label: String::from("对这类内容不感兴趣"),
                        kind: FeedbackKind::Dislike,
                        id: nz64(1),
                        extend: None,
                    },
                    FeedbackReason {
                        label: String::from("不想看此 UP 主"),
                        kind: FeedbackKind::Dislike,
                        id: nz64(2),
                        extend: None,
                    },
                ],
            }),
        }
    }

    pub fn to_detail(&self, collection: Option<Collection>) -> VideoDetail {
        VideoDetail {
            supporter: SupporterAccess::Unspecified,
            bvid: self.bvid.clone(),
            aid: Some(self.aid),
            title: self.title.clone(),
            owner: self.owner_name.clone(),
            owner_id: Some(self.owner_id),
            owner_avatar: Some(self.owner_avatar.clone()),
            published_at: Some(self.published_at),
            stats: Some(VideoStats {
                views: Some(self.views),
                danmaku: Some(self.danmaku_count),
                replies: Some(self.replies_count),
                favorites: Some(self.favorites_count),
                coins: Some(self.coins_count),
                shares: Some(self.shares_count),
                likes: Some(self.likes_count),
            }),
            staff: vec![Staff {
                mid: Some(self.owner_id),
                name: self.owner_name.clone(),
                role: String::from("UP主"),
            }],
            warning: None,
            description: self.description.clone(),
            cover: Some(self.cover.clone()),
            collection,
            interactive: false,
            redirected_episode: None,
            parts: self.parts.clone(),
            playback: Ok(()),
        }
    }

    pub fn to_episode(&self) -> Episode {
        Episode {
            cover: Some(self.cover.clone()),
            link: VideoLink {
                id: VideoId::Bv(self.bvid.clone()),
                part: None,
                start: None,
            },
            cid: None,
            title: self.title.clone(),
            duration: Some(Duration::from_secs(self.total_duration_secs())),
        }
    }
}

pub(crate) struct SeasonRecord {
    pub id: NonZeroU64,
    pub media_id: NonZeroU64,
    pub kind: SeasonKind,
    pub browse_kind: BrowseKind,
    pub film_category: FilmCategory,
    pub title: String,
    pub subtitle: String,
    pub description: String,
    pub cover: String,
    pub badge: Option<String>,
    pub areas: Vec<String>,
    pub styles: Vec<String>,
    pub year: i32,
    pub ongoing: bool,
    pub rating_score: f32,
    pub rating_count: u64,
    pub views: u64,
    pub danmakus: u64,
    pub follow_text: String,
    pub update_text: String,
    pub published_text: String,
    pub owner_id: NonZeroU64,
    pub owner_name: String,
    pub episodes: Vec<SeasonEpisode>,
    pub extras: Vec<SeasonEpisode>,
    pub sibling_seasons: Vec<(NonZeroU64, String)>,
    pub pgc_segments: Vec<PgcSegment>,
    pub long_reviews: Vec<Review>,
    pub short_reviews: Vec<Review>,
}

impl SeasonRecord {
    pub fn to_pgc_card(&self) -> PgcCard {
        let ep_count = self.episodes.len();
        let detail = if self.ongoing {
            format!("更新至第 {ep_count} 话")
        } else {
            format!("全 {ep_count} 话")
        };
        PgcCard {
            target: SeasonLink::Season(self.id),
            season_id: Some(self.id),
            title: self.title.clone(),
            cover: Some(self.cover.clone()),
            badge: self.badge.clone(),
            details: vec![detail, format!("{:.1} 分", self.rating_score)],
        }
    }
}

#[derive(Clone)]
pub(crate) struct LiveRoomRecord {
    pub room_id: NonZeroU64,
    pub streamer_id: NonZeroU64,
    pub streamer_name: String,
    pub title: String,
    pub parent_area_id: NonZeroU32,
    pub area_id: NonZeroU32,
    pub area_name: String,
    pub cover: String,
    pub online: u64,
    pub live: bool,
    pub initial_messages: Vec<LiveDanmaku>,
    pub super_chats: Vec<SuperChat>,
}

impl LiveRoomRecord {
    pub fn to_card(&self) -> LiveRoomCard {
        LiveRoomCard {
            room: self.room_id,
            title: self.title.clone(),
            streamer_id: Some(self.streamer_id),
            streamer: Some(self.streamer_name.clone()),
            area: Some(self.area_name.clone()),
            cover: Some(self.cover.clone()),
            first_frame: Some(self.cover.clone()),
            live: self.live,
            online: Some(self.online),
        }
    }
}

#[derive(Clone)]
pub(crate) struct RemoteHistoryEntry {
    pub bvid: Bvid,
    pub aid: NonZeroU64,
    pub cid: NonZeroU64,
    pub part: NonZeroU32,
    pub viewed_at: u64,
    pub progress: Progress,
    pub season_id: Option<NonZeroU64>,
    pub episode_id: Option<NonZeroU64>,
}

#[derive(Clone)]
pub(crate) struct CommentThread {
    pub root: Comment,
    pub replies: Vec<Comment>,
}

pub(crate) type StoredLocalWatch = (NonZeroU64, NonZeroU32, WatchProgress);
pub(crate) type StoredAccountResume = (Option<StoredLocalWatch>, Option<WatchPoint>);
pub(crate) type StoredReviewWatch = (NonZeroU64, NonZeroU32, WatchProgress, i64);

pub(crate) struct DemoState {
    pub media_base_url: String,
    pub network_prefs: app_core::NetworkPrefs,
    pub cache_max_bytes: u64,
    pub persist_enabled: bool,
    pub cache_generation: u64,
    pub next_id: u64,

    pub demo_session: Session,
    pub saved_accounts: Vec<Session>,
    pub selected_identities: HashMap<Purpose, Identity>,
    pub buvids: Vec<(Identity, Buvid)>,

    pub creators: BTreeMap<NonZeroU64, CreatorRecord>,
    pub relationships: BTreeMap<NonZeroU64, Relationship>,
    pub follow_groups: Vec<(GroupId, String)>,
    pub profile_fields: ProfileFields,
    pub profile_avatar: String,
    pub coin_balance: f64,
    pub privacy_settings: Vec<PrivacySetting>,
    pub login_devices: Vec<(String, bool, String, String)>,
    pub login_records: Vec<(String, String, String)>,
    pub coin_records: Vec<(String, String, String)>,
    pub exp_records: Vec<(String, String, String)>,

    pub videos: Vec<VideoRecord>,
    pub video_relations: HashMap<NonZeroU64, Relation>,
    pub disliked_aids: HashSet<NonZeroU64>,

    pub folders: Vec<Folder>,
    pub folder_resources: BTreeMap<NonZeroU64, Vec<FavoriteResource>>,
    pub subscribed_folders: HashSet<NonZeroU64>,
    pub subscribed_seasons: HashSet<NonZeroU64>,

    pub watch_later: Vec<NonZeroU64>,
    pub remote_history: Vec<RemoteHistoryEntry>,
    pub history_paused: bool,

    pub local_resumes: HashMap<Bvid, ResumePoint>,
    pub account_resumes: HashMap<(NonZeroU64, Bvid), StoredAccountResume>,
    pub review_watches: HashMap<(bool, u64, Bvid), StoredReviewWatch>,
    pub season_entries: HashMap<(Bvid, NonZeroU64), app_core::history::SeasonEntry>,
    pub watched_coverages: Vec<(app_core::history::WatchedKey, u64, Vec<app_core::timeline::TimeRange>)>,
    pub player_options: PlayerOptions,
    pub playback_settings: PlaybackSettings,
    pub search_history: Vec<String>,
    pub search_recording: bool,
    pub search_hints_visible: BTreeMap<SearchHint, bool>,
    pub search_blocked_uids: HashSet<NonZeroU64>,
    pub blocked_authors: BTreeMap<NonZeroU64, String>,
    pub sent_comments: HashMap<NonZeroU64, Vec<String>>,
    pub deleted_messages: HashMap<(NonZeroU64, ConversationId), HashSet<NonZeroU64>>,

    pub seasons: Vec<SeasonRecord>,
    pub season_follows: BTreeMap<NonZeroU64, FollowStatus>,
    pub own_short_reviews: BTreeMap<NonZeroU64, OwnShortReview>,

    pub dynamics: Vec<Post>,
    pub dynamic_votes: BTreeMap<NonZeroU64, DynamicVote>,
    pub topics: Vec<(Topic, String, u64, bool, bool)>,
    pub articles: BTreeMap<(bool, NonZeroU64), Article>,

    pub comments: HashMap<Subject, Vec<CommentThread>>,
    pub emote_packages: Vec<EmotePackage>,

    pub extra_danmaku: HashMap<NonZeroU64, Vec<Danmaku>>,
    pub liked_danmaku: HashSet<NonZeroU64>,
    pub recalled_danmaku: HashSet<NonZeroU64>,
    pub danmaku_rules: Vec<AccountRule>,

    pub community_segments: HashMap<(Bvid, NonZeroU64), Vec<CommunitySegment>>,

    pub live_areas: Vec<LiveArea>,
    pub live_rooms: Vec<LiveRoomRecord>,
    pub live_subscribers: HashMap<NonZeroU64, Vec<async_channel::Sender<app_core::live_events::Events>>>,
    pub live_medals: Vec<LiveFanMedal>,
    pub live_medal_hide_profile: bool,
    pub live_medal_only_wearing: bool,
    pub live_shield_keywords: Vec<String>,
    pub live_shield_users: Vec<ShieldUser>,

    pub conversations: Vec<Conversation>,
    pub chat_settings: HashMap<ConversationId, ChatSettings>,
    pub chat_messages: HashMap<ConversationId, Vec<Message>>,
    pub notifications: Vec<Notification>,
    pub message_preferences: Vec<MessagePreference>,
    pub message_keywords: Vec<String>,
}

impl DemoState {
    pub fn alloc_id(&mut self) -> NonZeroU64 {
        self.next_id = self.next_id.saturating_add(1);
        nz64(self.next_id)
    }

    pub fn is_followed(&self, uid: NonZeroU64) -> bool {
        self.relationships.get(&uid).map(Relationship::follows).unwrap_or(false)
    }

    pub fn is_blocked(&self, uid: NonZeroU64) -> bool {
        self.blocked_authors.contains_key(&uid)
            || self.relationships.get(&uid).map(Relationship::blocked).unwrap_or(false)
    }

    pub fn find_video_by_id(&self, id: &VideoId) -> Option<&VideoRecord> {
        match id {
            VideoId::Bv(bvid) => self.videos.iter().find(|v| &v.bvid == bvid),
            VideoId::Av(aid) => self.videos.iter().find(|v| v.aid == *aid),
        }
    }

    pub fn find_video_by_bvid(&self, bvid: &Bvid) -> Option<&VideoRecord> {
        self.videos.iter().find(|v| &v.bvid == bvid)
    }

    pub fn find_video_mut(&mut self, aid: NonZeroU64) -> Option<&mut VideoRecord> {
        self.videos.iter_mut().find(|v| v.aid == aid)
    }

    pub fn collection_for(&self, video: &VideoRecord) -> Option<Collection> {
        let col_id = video.collection_id?;
        let title = video.collection_title.clone()?;
        let episodes: Vec<Episode> = self
            .videos
            .iter()
            .filter(|v| v.collection_id == Some(col_id))
            .map(VideoRecord::to_episode)
            .collect();
        if episodes.len() < 2 {
            return None;
        }
        Some(Collection {
            id: Some(col_id),
            owner: Some(video.owner_id),
            title,
            episodes,
        })
    }

    pub fn build_privacy_defaults() -> Vec<PrivacySetting> {
        PrivacyKey::ALL
            .into_iter()
            .map(|key| PrivacySetting {
                key,
                enabled: !matches!(key, PrivacyKey::Coins | PrivacyKey::School),
            })
            .collect()
    }
}
