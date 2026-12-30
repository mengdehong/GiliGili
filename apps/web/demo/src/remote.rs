use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::File,
    io::{Read, Write},
    num::{NonZeroU16, NonZeroU32, NonZeroU64},
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use app_core::{
    Assets, Catalog, CoverSize, NetworkPrefs, Remote, Repositories, RequestError, VideoDetail,
    accounts::{
        Buvid, Cookies, Session,
        auth::{AuthError, Authentication, QrChallenge, QrPoll},
    },
    article::{Article, ArticleSource, Articles},
    cache::CacheStats,
    cast::{Casting, Device, Protocol},
    comments::{
        Action as CommentAction, Author as CommentAuthor, Comment, CommentAccount, Comments,
        Content as CommentContent, EmotePackage, FanMedal as CommentMedal, NewComment,
        Page as CommentPage, Picture, Pin, Replies, ReplyPreview, Sort as CommentSort,
        Source as CommentSource, Subject, SubjectKind, Vote as CommentVote,
    },
    danmaku::{
        AccountRule, Action as DanmakuAction, ActionResult, BlockRule, BlockRules, Danmaku,
        DanmakuService, Draft as DanmakuDraft, Index as DanmakuIndex, Mode as DanmakuMode, RuleChange,
        Segment as DanmakuSegment, SendColor, SendMode, SendSize, SentDanmaku, UserHash, mask,
    },
    download::{
        Catalog as DownloadCatalog, Downloads, Episode as DownloadEpisode, Group, Marker,
        OfflineDownloads, PlayInfo, Quality as DownloadQuality, Source as DownloadSource,
        Streams as DownloadStreams, Subtitle as DownloadSubtitle, Track as DownloadTrack,
    },
    dynamics::{
        Access as DynamicAccess, DetailTarget, Draft as DynamicDraft, DynamicAction, DynamicAttachments,
        DynamicId, DynamicReactions, DynamicRead, DynamicWrite, FeedItem, FeedPage, FollowedAuthor,
        Page as DynamicPage, Person, Post, Reaction, Reservation, ReservationControl, ReservationDraft,
        ReservationToggle, ReservationUpdate, Segment as DynamicSegment, Source as DynamicSource,
        Stats as DynamicStats, Topic, TopicAction, TopicDetail, Vote as DynamicVote, VoteChoice,
        VoteDraft,
    },
    favorites::{
        FavoriteCategories, FavoriteCategory, FavoriteEntry, FavoriteEntryPage, FavoriteEntryTarget,
        FavoriteOrder, FavoritePage, FavoriteResource, FavoriteScope, Favorites, Folder, FolderDraft,
        NoteKind, ResourceId, Subscription, SubscriptionId, SubscriptionPage, Transfer,
    },
    feed::{
        AppFeedback, Card, FeedActions, FeedbackReason, Feeds, Page as FeedCardsPage, PageRequest,
        RankCategory, Source as FeedSource, WeeklyIssue, WeeklyIssueDates,
    },
    history::{RemotePlaybackActivity, WatchPoint, WatchProgress},
    interactive::{Graph, InteractiveVideo, Node},
    links::{Bvid, LinkResolver, LinkTarget, VideoId, VideoLink, WebPreview},
    list::{
        AddedOrder, Cursor as ListCursor, HistoryCategory, HistoryKey, List, ListItem, ListKey,
        ListPage, Library, Progress, WatchLaterCleanup, WatchLaterFilter, WatchLaterTransfer,
    },
    live_browse::{LiveArea, LiveDirectory, LiveRoomPage, LiveSort},
    live_events::{Events, LiveEvent, LiveEvents},
    offline::{MediaContent, MediaResponse, MediaTransport},
    pgc::{
        EpisodeSection, FollowStatus, PlaybackEpisode, Rating, RelatedSeason, RelatedSeasonStat, Season,
        SeasonCatalog, SeasonChoice, SeasonLink, SeasonOwner, SeasonStats, SeasonViewing, Seasons,
    },
    pgc_browse::{
        BrowseKind, CardPage, FilmCategory, FollowPage, FollowedSeason, IndexCategory, IndexField,
        IndexFilters, IndexGroup, IndexOption, PgcWatch, PgcWatchPage, SeasonDirectory,
    },
    pgc_reviews::{
        OwnShortReview, Review, ReviewCursor, ReviewId, ReviewKind, ReviewPage, ReviewScore, ReviewSort,
        Reviews, ShortReviewAction,
    },
    search::{
        Category as SearchCategory, ContentSort, Filters as SearchFilters, Search, SearchDefault,
        SearchDefaultAction, SearchItem, SearchKind, SearchLive, SearchPage, SearchSeason, SearchUser,
        SearchVideo, VideoDuration,
    },
    segments::{CommunitySegment, ConnectionError, SegmentSpec, Segments, Vote as SegmentVote},
    streams::{
        AudioQuality, AudioTrack, AudioTranslation, CdnEndpoint, CdnMeasurement, Codec, LiveContainer,
        LiveQuality, LiveRoom, LiveRoomInfo, LiveSourceMetadata, LiveStream, PlaybackAccess,
        QualityAvailability, StreamCatalog, StreamOptions, StreamsPort, VideoFormat, VideoManifest,
        VideoQuality, VideoSource,
    },
    subtitles::{OnlineTrack, SubtitleFormat, Subtitles},
    timeline::{Chapter, Heatmap, Storyboard, Timeline},
    updates::{
        DownloadOutcome, DownloadProgress, Package, PackageKind, Release, UpdateChannel, UpdatePlatform,
        Updates,
    },
    video::{
        CoinAmount, Note, NotePage, Relation, Tag, TripleOutcome, VideoAccount, VideoActions,
        VideoInsights, VideoTarget, Vote as VideoVote, VoteAction,
    },
    watch_sync::{RecentWatchPage, RecentWatches, SeasonWatch, WatchRemote, WatchReport},
};
use chrono::NaiveDate;
use http::HeaderValue;
use media_core::{
    source::{Media, MediaCandidate},
    subtitles::{Cue, TextFormat},
    time::Instant,
};
use url::Url;

use crate::{
    CoverLoader, DEMO_USER_MID, DEMO_USER_NAME,
    fixtures::{
        CommentThread, DemoState, RemoteHistoryEntry, cover_dimensions, cover_path, fixed_https_url,
        now_system, now_unix_secs, nz32, nz64, utc_at, video_path,
    },
    repositories::build_history_list_page,
};

#[derive(Default)]
pub(crate) struct CoverRegistry {
    pub by_key: HashMap<String, Arc<[u8]>>,
    pub by_index: [Option<Arc<[u8]>>; 16],
    pub fallback_loader: Option<CoverLoader>,
}

impl CoverRegistry {
    pub fn register(&mut self, key: String, bytes: Arc<[u8]>) {
        if let Some(idx) = parse_cover_index(&key) {
            self.by_index[idx] = Some(bytes.clone());
        }
        let normalized = strip_image_suffix(&key);
        self.by_key.insert(normalized.to_owned(), bytes.clone());
        self.by_key.insert(key, bytes);
    }

    pub fn lookup(&self, url: &str) -> Option<Arc<[u8]>> {
        if let Some(bytes) = self.by_key.get(url) {
            return Some(bytes.clone());
        }
        let stripped = strip_image_suffix(url);
        if let Some(bytes) = self.by_key.get(stripped) {
            return Some(bytes.clone());
        }
        if let Some(idx) = parse_cover_index(stripped) {
            if let Some(bytes) = &self.by_index[idx] {
                return Some(bytes.clone());
            }
            #[cfg(feature = "embedded-covers")]
            if let Some(raw) = embedded_cover_bytes(idx) {
                return Some(Arc::from(raw));
            }
        }
        if let Some(loader) = &self.fallback_loader {
            return loader(url).or_else(|| loader(stripped));
        }
        None
    }
}

pub(crate) fn strip_image_suffix(url: &str) -> &str {
    let without_query = url.split(['?', '#']).next().unwrap_or(url);
    match without_query.split_once('@') {
        Some((head, _)) => head,
        None => without_query,
    }
}

pub(crate) fn parse_cover_index(url: &str) -> Option<usize> {
    let base = strip_image_suffix(url);
    let filename = base.rsplit('/').next().unwrap_or(base);
    let stem = filename.strip_suffix(".webp")?;
    let idx: usize = stem.parse().ok()?;
    (idx < 16).then_some(idx)
}

#[cfg(feature = "embedded-covers")]
fn embedded_cover_bytes(index: usize) -> Option<&'static [u8]> {
    match index {
        0 => Some(include_bytes!("../../../../website/media/covers/0.webp")),
        1 => Some(include_bytes!("../../../../website/media/covers/1.webp")),
        2 => Some(include_bytes!("../../../../website/media/covers/2.webp")),
        3 => Some(include_bytes!("../../../../website/media/covers/3.webp")),
        4 => Some(include_bytes!("../../../../website/media/covers/4.webp")),
        5 => Some(include_bytes!("../../../../website/media/covers/5.webp")),
        6 => Some(include_bytes!("../../../../website/media/covers/6.webp")),
        7 => Some(include_bytes!("../../../../website/media/covers/7.webp")),
        8 => Some(include_bytes!("../../../../website/media/covers/8.webp")),
        9 => Some(include_bytes!("../../../../website/media/covers/9.webp")),
        10 => Some(include_bytes!("../../../../website/media/covers/10.webp")),
        11 => Some(include_bytes!("../../../../website/media/covers/11.webp")),
        12 => Some(include_bytes!("../../../../website/media/covers/12.webp")),
        13 => Some(include_bytes!("../../../../website/media/covers/13.webp")),
        14 => Some(include_bytes!("../../../../website/media/covers/14.webp")),
        15 => Some(include_bytes!("../../../../website/media/covers/15.webp")),
        _ => None,
    }
}

#[derive(Clone)]
pub(crate) struct DemoRemote {
    pub state: Arc<Mutex<DemoState>>,
    pub covers: Arc<Mutex<CoverRegistry>>,
}

impl DemoRemote {
    fn resolve_cover(&self, url: &str) -> Result<Arc<[u8]>, RequestError> {
        let guard = self.covers.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .lookup(url)
            .ok_or_else(|| RequestError::Unavailable(format!("演示封面尚未预加载：{url}")))
    }
}

impl Remote for DemoRemote {
    fn set_network(&self, prefs: &NetworkPrefs) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.network_prefs = prefs.clone();
    }

    fn configure_guest(&mut self, _repositories: Arc<dyn Repositories>) {}
}

impl Assets for DemoRemote {
    fn cover(&self, url: &str) -> Result<Arc<[u8]>, RequestError> {
        self.resolve_cover(url)
    }

    fn sized_cover(&self, url: &str, _size: CoverSize) -> Result<Arc<[u8]>, RequestError> {
        self.resolve_cover(url)
    }

    fn width_cover(&self, url: &str, _width: NonZeroU16) -> Result<Arc<[u8]>, RequestError> {
        self.resolve_cover(url)
    }

    fn original_cover(&self, url: &str) -> Result<Arc<[u8]>, RequestError> {
        self.resolve_cover(url)
    }

    fn write_live_photo(&self, url: &Url, output: &mut dyn Write) -> Result<(), RequestError> {
        let bytes = self.resolve_cover(url.as_str())?;
        output
            .write_all(&bytes)
            .map_err(|e| RequestError::Unavailable(e.to_string()))
    }
}

impl Catalog for DemoRemote {
    fn detail_for_playback(
        &self,
        id: &VideoId,
        _cookie: Option<&HeaderValue>,
        _authenticated: bool,
    ) -> Result<VideoDetail, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let video = guard
            .find_video_by_id(id)
            .or_else(|| guard.videos.first())
            .ok_or_else(|| RequestError::Unavailable(String::from("演示视频不存在。")))?;
        let collection = guard.collection_for(video);
        Ok(video.to_detail(collection))
    }

    fn cache_stats(&self) -> CacheStats {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        CacheStats {
            image_bytes: 0,
            network_bytes: 0,
            memory_bytes: 0,
            disk_bytes: 0,
            max_bytes: guard.cache_max_bytes,
        }
    }

    fn cache_generation(&self) -> u64 {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.cache_generation
    }

    fn clear_cache(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.cache_generation = guard.cache_generation.saturating_add(1);
    }

    fn release_disk_backed_cache(&self) {}

    fn set_cache_max_bytes(&self, max_bytes: u64) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.cache_max_bytes = max_bytes;
    }

    fn set_persist_enabled(&self, enabled: bool) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.persist_enabled = enabled;
    }

    fn user_agent(&self) -> &'static str {
        "GiliGili-Demo/0.2"
    }
}

impl Feeds for DemoRemote {
    fn recommendations(
        &self,
        _source: FeedSource,
        request: PageRequest,
        _cookie: Option<&HeaderValue>,
        _access_key: Option<&str>,
        _buvid: Option<&Buvid>,
    ) -> Result<FeedCardsPage, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let page_idx = match request {
            PageRequest::Initial => 0,
            PageRequest::Refresh(step) | PageRequest::More(step) => usize::try_from(step).unwrap_or(0),
        };
        if matches!(request, PageRequest::More(step) if step >= 2) {
            return Ok(FeedCardsPage { cards: Vec::new(), next: None });
        }
        let mut cards: Vec<Card> = guard
            .videos
            .iter()
            .filter(|v| !guard.disliked_aids.contains(&v.aid) && !guard.is_blocked(v.owner_id))
            .map(|v| v.to_feed_card(false))
            .collect();
        if !cards.is_empty() && page_idx > 0 {
            let shift = (page_idx * 4) % cards.len();
            cards.rotate_left(shift);
        }
        let next = match request {
            PageRequest::Initial => Some(1),
            PageRequest::Refresh(step) => Some(step.saturating_add(1)),
            PageRequest::More(_) => None,
        };
        Ok(FeedCardsPage { cards, next })
    }

    fn popular_page(
        &self,
        page: u32,
        _cookie: Option<&HeaderValue>,
    ) -> Result<FeedCardsPage, RequestError> {
        if page > 1 {
            return Ok(FeedCardsPage { cards: Vec::new(), next: None });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut vids = guard.videos.clone();
        vids.sort_by_key(|a| std::cmp::Reverse(a.views));
        let cards = vids
            .iter()
            .filter(|v| !guard.is_blocked(v.owner_id))
            .map(|v| v.to_feed_card(false))
            .collect();
        Ok(FeedCardsPage { cards, next: None })
    }

    fn classics(&self, page: u32, cookie: Option<&HeaderValue>) -> Result<FeedCardsPage, RequestError> {
        self.popular_page(page, cookie)
    }

    fn ranking_cards(
        &self,
        category: RankCategory,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Vec<Card>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut vids: Vec<_> = guard
            .videos
            .iter()
            .filter(|v| category == RankCategory::All || v.rank_category == category)
            .collect();
        if vids.is_empty() {
            vids = guard.videos.iter().collect();
        }
        vids.sort_by_key(|a| std::cmp::Reverse(a.likes_count));
        Ok(vids.into_iter().map(|v| v.to_feed_card(false)).collect())
    }

    fn weekly_issues(&self, _cookie: Option<&HeaderValue>) -> Result<Vec<WeeklyIssue>, RequestError> {
        let dates = NaiveDate::from_ymd_opt(2026, 12, 21)
            .zip(NaiveDate::from_ymd_opt(2026, 12, 28))
            .map(|(start, end)| WeeklyIssueDates { start, end });
        Ok(vec![
            WeeklyIssue {
                number: 298,
                name: String::from("第 298 期 · 从近地轨道看万家灯火"),
                subject: String::from("每周必看精选"),
                dates,
            },
            WeeklyIssue {
                number: 297,
                name: String::from("第 297 期 · 冬日热汤拉面与山野雪狐"),
                subject: String::from("自然与生活特辑"),
                dates: None,
            },
        ])
    }

    fn weekly(&self, number: u32, _cookie: Option<&HeaderValue>) -> Result<Vec<Card>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut cards: Vec<Card> = guard.videos.iter().map(|v| v.to_feed_card(false)).collect();
        if number % 2 == 1 && cards.len() > 4 {
            cards.rotate_left(3);
        }
        Ok(cards)
    }

    fn related_cards(
        &self,
        bvid: &Bvid,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Vec<Card>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .videos
            .iter()
            .filter(|v| &v.bvid != bvid && !guard.is_blocked(v.owner_id))
            .map(|v| v.to_feed_card(false))
            .collect())
    }
}

impl FeedActions for DemoRemote {
    fn app_feedback(
        &self,
        _access_key: &str,
        feedback: &AppFeedback,
        _reason: &FeedbackReason,
        undo: bool,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if undo {
            guard.disliked_aids.remove(&feedback.id);
        } else {
            guard.disliked_aids.insert(feedback.id);
        }
        Ok(())
    }

    fn web_dislike(&self, _access_key: &str, aid: NonZeroU64, undo: bool) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if undo {
            guard.disliked_aids.remove(&aid);
        } else {
            guard.disliked_aids.insert(aid);
        }
        Ok(())
    }

    fn watch_later(&self, _cookie: &HeaderValue, _csrf: &str, id: &VideoId) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(aid) = guard.find_video_by_id(id).map(|v| v.aid) else {
            return Err(RequestError::Unavailable(String::from("视频不存在。")));
        };
        if !guard.watch_later.contains(&aid) {
            guard.watch_later.insert(0, aid);
        }
        Ok(())
    }

    fn block_creator(
        &self,
        _cookie: &HeaderValue,
        _csrf: &str,
        uid: NonZeroU64,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let label = guard.creators.get(&uid).map(|c| c.name.clone()).unwrap_or_default();
        guard.blocked_authors.insert(uid, label);
        Ok(())
    }

    fn blocked_creators(&self, _cookie: &HeaderValue) -> Result<HashSet<NonZeroU64>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.blocked_authors.keys().copied().collect())
    }
}

impl Search for DemoRemote {
    fn search(
        &self,
        keyword: &str,
        category: SearchCategory,
        filters: SearchFilters,
        page: NonZeroU32,
        _cookie: Option<&HeaderValue>,
    ) -> Result<SearchPage, RequestError> {
        if page.get() > 1 {
            return Ok(SearchPage { items: Vec::new(), has_next: false });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let kw = keyword.trim().to_lowercase();
        let matches_kw = |texts: &[&str]| -> bool {
            kw.is_empty() || texts.iter().any(|t| t.to_lowercase().contains(&kw))
        };

        let mut items = Vec::new();
        match category {
            SearchCategory::All => {
                let mut matched_videos: Vec<_> = guard
                    .videos
                    .iter()
                    .filter(|v| {
                        let tag_match = v.tags.iter().any(|(_, t)| t.to_lowercase().contains(&kw));
                        tag_match || matches_kw(&[&v.title, &v.description, &v.owner_name, &v.category])
                    })
                    .filter(|_v| matches!(filters.duration, None | Some(VideoDuration::UnderTenMinutes)))
                    .collect();
                match filters.order {
                    Some(ContentSort::Published) => {
                        matched_videos.sort_by_key(|a| std::cmp::Reverse(a.published_at));
                    }
                    Some(ContentSort::Danmaku) => {
                        matched_videos.sort_by_key(|a| std::cmp::Reverse(a.danmaku_count));
                    }
                    Some(ContentSort::Favorites) => {
                        matched_videos.sort_by_key(|a| std::cmp::Reverse(a.favorites_count));
                    }
                    Some(ContentSort::Likes) => {
                        matched_videos.sort_by_key(|a| std::cmp::Reverse(a.likes_count));
                    }
                    Some(ContentSort::Comments) => {
                        matched_videos.sort_by_key(|a| std::cmp::Reverse(a.replies_count));
                    }
                    None | Some(ContentSort::Views) => {
                        matched_videos.sort_by_key(|a| std::cmp::Reverse(a.views));
                    }
                }
                for s in &guard.seasons {
                    if matches_kw(&[&s.title, &s.subtitle, &s.description]) {
                        items.push(SearchItem {
                            target: LinkTarget::Page(fixed_https_url(
                                &SeasonLink::Season(s.id).address(),
                            )),
                            title: s.title.clone(),
                            kind: SearchKind::Season(SearchSeason {
                                category: s.browse_kind,
                                kind: Some(s.styles.join(" · ")),
                                episodes: Some(s.update_text.clone()),
                                synopsis: Some(s.description.clone()),
                                score: Some(f64::from(s.rating_score)),
                                year: Some(s.year),
                            }),
                            cover: Some(s.cover.clone()),
                            uid: Some(s.owner_id),
                        });
                    }
                }
                for v in matched_videos {
                    items.push(SearchItem {
                        target: LinkTarget::Video(VideoLink {
                            id: VideoId::Bv(v.bvid.clone()),
                            part: None,
                            start: None,
                        }),
                        title: v.title.clone(),
                        kind: SearchKind::Video(SearchVideo {
                            author: Some(v.owner_name.clone()),
                            duration: Some(Duration::from_secs(v.total_duration_secs())),
                            views: Some(v.views),
                            published: Some(utc_at(
                                i64::try_from(v.published_at).unwrap_or(1_766_800_000),
                            )),
                        }),
                        cover: Some(v.cover.clone()),
                        uid: Some(v.owner_id),
                    });
                }
            }
            SearchCategory::Bangumi | SearchCategory::Film => {
                let want = if category == SearchCategory::Bangumi {
                    BrowseKind::Anime
                } else {
                    BrowseKind::Film
                };
                for s in &guard.seasons {
                    if s.browse_kind == want && matches_kw(&[&s.title, &s.subtitle, &s.description]) {
                        items.push(SearchItem {
                            target: LinkTarget::Page(fixed_https_url(
                                &SeasonLink::Season(s.id).address(),
                            )),
                            title: s.title.clone(),
                            kind: SearchKind::Season(SearchSeason {
                                category: s.browse_kind,
                                kind: Some(s.styles.join(" · ")),
                                episodes: Some(s.update_text.clone()),
                                synopsis: Some(s.description.clone()),
                                score: Some(f64::from(s.rating_score)),
                                year: Some(s.year),
                            }),
                            cover: Some(s.cover.clone()),
                            uid: Some(s.owner_id),
                        });
                    }
                }
            }
            SearchCategory::Live => {
                for r in &guard.live_rooms {
                    if matches_kw(&[&r.title, &r.streamer_name, &r.area_name]) {
                        items.push(SearchItem {
                            target: LinkTarget::Page(fixed_https_url(&format!(
                                "https://live.bilibili.com/{}",
                                r.room_id
                            ))),
                            title: r.title.clone(),
                            kind: SearchKind::Live(SearchLive {
                                room: r.room_id,
                                is_live: Some(r.live),
                                viewers: Some(r.online),
                                author: Some(r.streamer_name.clone()),
                                category: Some(r.area_name.clone()),
                            }),
                            cover: Some(r.cover.clone()),
                            uid: Some(r.streamer_id),
                        });
                    }
                }
            }
            SearchCategory::User => {
                for c in guard.creators.values() {
                    if matches_kw(&[&c.name, &c.bio]) {
                        let video_cnt =
                            u64::try_from(guard.videos.iter().filter(|v| v.owner_id == c.uid).count())
                                .unwrap_or(0);
                        items.push(SearchItem {
                            target: LinkTarget::Page(fixed_https_url(&format!(
                                "https://space.bilibili.com/{}",
                                c.uid
                            ))),
                            title: c.name.clone(),
                            kind: SearchKind::User(SearchUser {
                                followers: Some(c.followers_count),
                                videos: Some(video_cnt),
                                bio: Some(c.bio.clone()),
                            }),
                            cover: Some(c.avatar.clone()),
                            uid: Some(c.uid),
                        });
                    }
                }
            }
            SearchCategory::Article => {
                for art in guard.articles.values() {
                    let title = art.display_title();
                    if matches_kw(&[&title, &art.summary]) {
                        items.push(SearchItem {
                            target: LinkTarget::Page(art.source.url()),
                            title,
                            kind: SearchKind::Article { subtitle: art.summary.clone() },
                            cover: art.cover.clone(),
                            uid: art.author.as_ref().map(|a| a.id),
                        });
                    }
                }
            }
        }
        Ok(SearchPage { items, has_next: false })
    }

    fn search_suggestions(
        &self,
        keyword: &str,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Vec<String>, RequestError> {
        let kw = keyword.trim().to_lowercase();
        if kw.is_empty() {
            return Ok(Vec::new());
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        for v in &guard.videos {
            if v.title.to_lowercase().contains(&kw) && !out.contains(&v.title) {
                out.push(v.title.clone());
            }
            for (_, tag) in &v.tags {
                if tag.to_lowercase().contains(&kw) && !out.contains(tag) {
                    out.push(tag.clone());
                }
            }
        }
        out.truncate(8);
        Ok(out)
    }

    fn search_hot(&self, _cookie: Option<&HeaderValue>) -> Result<Vec<String>, RequestError> {
        Ok(vec![
            String::from("国际空间站看地球"),
            String::from("札幌味噌拉面与溏心蛋"),
            String::from("冰岛高地瀑布徒步"),
            String::from("乡间铁轨一点透视"),
            String::from("赤狐的耳朵为什么总在转"),
            String::from("雪山上的第一束光"),
            String::from("拿铁树叶拉花教程"),
            String::from("海边日落与浪声"),
        ])
    }

    fn search_discovery(&self, _cookie: Option<&HeaderValue>) -> Result<Vec<String>, RequestError> {
        Ok(vec![
            String::from("极光延时"),
            String::from("微距摄影"),
            String::from("蒙马特蓝调时刻"),
            String::from("京都嵯峨野小火车"),
            String::from("清晨湿地鸟鸣"),
            String::from("慢门车流光轨"),
        ])
    }

    fn search_default(
        &self,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Option<SearchDefault>, RequestError> {
        Ok(Some(SearchDefault {
            label: String::from("从国际空间站看地球，24 秒飞过昼夜"),
            action: SearchDefaultAction::Search(String::from("空间站")),
        }))
    }
}

impl VideoActions for DemoRemote {
    fn video_tags(&self, bvid: &Bvid, _cookie: Option<&HeaderValue>) -> Result<Vec<Tag>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(video) = guard.find_video_by_bvid(bvid) else {
            return Ok(Vec::new());
        };
        Ok(video
            .tags
            .iter()
            .map(|(id, name)| Tag { id: *id, name: name.clone() })
            .collect())
    }

    fn video_online_total(
        &self,
        bvid: &Bvid,
        _cid: NonZeroU64,
        _cookie: Option<&HeaderValue>,
    ) -> Result<String, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let count = guard
            .find_video_by_bvid(bvid)
            .map(|v| (v.views / 1_200).max(42))
            .unwrap_or(128);
        Ok(count.to_string())
    }

    fn video_relation(
        &self,
        target: &VideoTarget,
        _account: &VideoAccount<'_>,
    ) -> Result<Relation, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut rel = guard.video_relations.get(&target.aid).copied().unwrap_or_default();
        let in_any_folder = guard
            .folder_resources
            .values()
            .any(|items| items.iter().any(|item| item.id == Some(ResourceId::video(target.aid))));
        rel.favorited = rel.favorited || in_any_folder;
        Ok(rel)
    }

    fn set_video_vote(
        &self,
        target: &VideoTarget,
        _account: &VideoAccount<'_>,
        action: VoteAction,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let next_vote = action.vote();
        let prev_vote = guard
            .video_relations
            .get(&target.aid)
            .map(|r| r.vote)
            .unwrap_or(VideoVote::None);
        let entry = guard.video_relations.entry(target.aid).or_default();
        entry.vote = next_vote;
        if let Some(video) = guard.find_video_mut(target.aid) {
            if prev_vote != VideoVote::Like && next_vote == VideoVote::Like {
                video.likes_count = video.likes_count.saturating_add(1);
            } else if prev_vote == VideoVote::Like && next_vote != VideoVote::Like {
                video.likes_count = video.likes_count.saturating_sub(1);
            }
        }
        Ok(())
    }

    fn coin_video(
        &self,
        target: &VideoTarget,
        _account: &VideoAccount<'_>,
        amount: CoinAmount,
        also_like: bool,
    ) -> Result<Option<bool>, RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let current = guard.video_relations.get(&target.aid).copied().unwrap_or_default();
        let add = amount.count().min(CoinAmount::LIMIT.saturating_sub(current.coins));
        if add == 0 {
            return Err(RequestError::Unavailable(String::from("该视频投币已达上限。")));
        }
        if guard.coin_balance < f64::from(add) {
            return Err(RequestError::Unavailable(String::from("硬币余额不足。")));
        }
        guard.coin_balance -= f64::from(add);
        let was_liked = current.vote == VideoVote::Like;
        let entry = guard.video_relations.entry(target.aid).or_default();
        entry.coins = entry.coins.saturating_add(add);
        if also_like {
            entry.vote = VideoVote::Like;
        }
        if let Some(video) = guard.find_video_mut(target.aid) {
            video.coins_count = video.coins_count.saturating_add(u64::from(add));
            if also_like && !was_liked {
                video.likes_count = video.likes_count.saturating_add(1);
            }
        }
        Ok(also_like.then_some(true))
    }

    fn triple_video(
        &self,
        target: &VideoTarget,
        _account: &VideoAccount<'_>,
    ) -> Result<TripleOutcome, RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let prev = guard.video_relations.get(&target.aid).copied().unwrap_or_default();
        let coins_to_add = if prev.coins < 2 && guard.coin_balance >= 1.0 {
            let max_can = if guard.coin_balance >= 2.0 { 2 } else { 1 };
            max_can.min(2 - prev.coins)
        } else {
            0
        };
        guard.coin_balance = (guard.coin_balance - f64::from(coins_to_add)).max(0.0);

        let default_fid = guard
            .folders
            .iter()
            .find(|f| f.default_folder)
            .or_else(|| guard.folders.first())
            .map(|f| f.id);
        let mut newly_fav = false;
        if let Some(fid) = default_fid
            && let Some(video_clone) = guard.videos.iter().find(|v| v.aid == target.aid).cloned()
        {
            let new_len = {
                let items = guard.folder_resources.entry(fid).or_default();
                if !items.iter().any(|item| item.id == Some(ResourceId::video(target.aid))) {
                    items.insert(0, video_to_favorite_resource(&video_clone));
                    newly_fav = true;
                    Some(items.len())
                } else {
                    None
                }
            };
            if let Some(len) = new_len
                && let Some(folder) = guard.folders.iter_mut().find(|f| f.id == fid)
            {
                folder.media_count = u64::try_from(len).unwrap_or(folder.media_count + 1);
            }
        }

        let coined = {
            let entry = guard.video_relations.entry(target.aid).or_default();
            entry.vote = VideoVote::Like;
            entry.coins = entry.coins.saturating_add(coins_to_add);
            entry.favorited = true;
            entry.coins > 0
        };

        if let Some(video) = guard.find_video_mut(target.aid) {
            if prev.vote != VideoVote::Like {
                video.likes_count = video.likes_count.saturating_add(1);
            }
            video.coins_count = video.coins_count.saturating_add(u64::from(coins_to_add));
            if newly_fav {
                video.favorites_count = video.favorites_count.saturating_add(1);
            }
        }

        Ok(TripleOutcome {
            liked: true,
            coined,
            favorited: true,
            coins_added: (coins_to_add > 0).then_some(coins_to_add),
        })
    }

    fn video_folders(
        &self,
        target: &VideoTarget,
        _account: &VideoAccount<'_>,
    ) -> Result<Vec<Folder>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .folders
            .iter()
            .map(|f| {
                let mut copy = f.clone();
                copy.contains_video = guard.folder_resources.get(&f.id).is_some_and(|items| {
                    items.iter().any(|item| item.id == Some(ResourceId::video(target.aid)))
                });
                copy
            })
            .collect())
    }

    fn set_video_folders(
        &self,
        target: &VideoTarget,
        _account: &VideoAccount<'_>,
        add: &[NonZeroU64],
        remove: &[NonZeroU64],
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(video_clone) = guard.videos.iter().find(|v| v.aid == target.aid).cloned() else {
            return Err(RequestError::Unavailable(String::from("视频不存在。")));
        };
        let was_fav = guard
            .folder_resources
            .values()
            .any(|items| items.iter().any(|item| item.id == Some(ResourceId::video(target.aid))));

        for &fid in remove {
            let new_len = guard.folder_resources.get_mut(&fid).map(|items| {
                items.retain(|item| item.id != Some(ResourceId::video(target.aid)));
                u64::try_from(items.len()).unwrap_or(0)
            });
            if let Some(len) = new_len
                && let Some(folder) = guard.folders.iter_mut().find(|f| f.id == fid)
            {
                folder.media_count = len;
            }
        }
        for &fid in add {
            let new_len = {
                let items = guard.folder_resources.entry(fid).or_default();
                if !items.iter().any(|item| item.id == Some(ResourceId::video(target.aid))) {
                    items.insert(0, video_to_favorite_resource(&video_clone));
                    Some(u64::try_from(items.len()).unwrap_or(0))
                } else {
                    None
                }
            };
            if let Some(len) = new_len
                && let Some(folder) = guard.folders.iter_mut().find(|f| f.id == fid)
            {
                folder.media_count = len;
            }
        }

        let now_fav = guard
            .folder_resources
            .values()
            .any(|items| items.iter().any(|item| item.id == Some(ResourceId::video(target.aid))));
        guard.video_relations.entry(target.aid).or_default().favorited = now_fav;
        if let Some(video) = guard.find_video_mut(target.aid) {
            if !was_fav && now_fav {
                video.favorites_count = video.favorites_count.saturating_add(1);
            } else if was_fav && !now_fav {
                video.favorites_count = video.favorites_count.saturating_sub(1);
            }
        }
        Ok(())
    }
}

fn video_to_favorite_resource(v: &crate::fixtures::VideoRecord) -> FavoriteResource {
    FavoriteResource {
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
        added_at: Some(crate::fixtures::now_utc()),
        views: Some(v.views),
    }
}

impl VideoInsights for DemoRemote {
    fn video_notes(
        &self,
        target: &VideoTarget,
        _owner: Option<NonZeroU64>,
        page: NonZeroU32,
        _account: Option<&VideoAccount<'_>>,
    ) -> Result<NotePage, RequestError> {
        if page.get() > 1 {
            return Ok(NotePage { notes: Vec::new(), has_more: false });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let notes = guard
            .videos
            .iter()
            .find(|v| v.aid == target.aid)
            .map(|v| {
                v.notes
                    .iter()
                    .map(|(id, author, summary, pub_at)| Note {
                        id: *id,
                        author: author.clone(),
                        summary: summary.clone(),
                        published_at: pub_at.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(NotePage { notes, has_more: false })
    }
}

impl DanmakuService for DemoRemote {
    fn change_block_rule(
        &self,
        _session: &Session,
        _buvid: Option<&Buvid>,
        change: &RuleChange,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match change {
            RuleChange::Remove(id) => {
                guard.danmaku_rules.retain(|r| r.id != Some(*id));
            }
            RuleChange::AddKeyword(text) => {
                let id = guard.alloc_id();
                guard.danmaku_rules.push(AccountRule {
                    id: Some(id),
                    value: BlockRule::Keyword(text.clone()),
                });
            }
            RuleChange::AddRegex(pattern) => {
                let id = guard.alloc_id();
                guard.danmaku_rules.push(AccountRule {
                    id: Some(id),
                    value: BlockRule::Regex(pattern.clone()),
                });
            }
        }
        Ok(())
    }

    fn block_rules(
        &self,
        session: &Session,
        _buvid: Option<&Buvid>,
    ) -> Result<BlockRules, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(BlockRules {
            owner: session.account().mid,
            rules: guard.danmaku_rules.clone(),
            synced_at: now_system(),
            valid_for: Duration::from_secs(3600),
        })
    }

    fn danmaku_index(
        &self,
        _bvid: &Bvid,
        _aid: NonZeroU64,
        _cid: NonZeroU64,
        _cookie: Option<&HeaderValue>,
    ) -> Result<DanmakuIndex, RequestError> {
        Ok(DanmakuIndex {
            segments: 1,
            closed: false,
            expressions: Vec::new(),
        })
    }

    fn danmaku_segment(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        index: u64,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Option<DanmakuSegment>, RequestError> {
        if index > 1 {
            return Ok(None);
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut comments = guard
            .find_video_by_bvid(bvid)
            .or_else(|| guard.videos.first())
            .map(|v| v.base_danmaku.clone())
            .unwrap_or_default();
        if let Some(extra) = guard.extra_danmaku.get(&cid) {
            comments.extend(extra.iter().cloned());
        }
        comments.retain(|d| !guard.recalled_danmaku.contains(&d.id));
        for d in &mut comments {
            if guard.liked_danmaku.contains(&d.id) {
                d.likes = d.likes.saturating_add(1);
            }
        }
        comments.sort_by_key(|d| d.position);
        Ok(Some(DanmakuSegment { closed: false, comments }))
    }

    fn send_danmaku(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        draft: &DanmakuDraft,
        session: &Session,
        _buvid: Option<&Buvid>,
    ) -> Result<SentDanmaku, RequestError> {
        let text = draft.text.trim();
        if text.is_empty() {
            return Err(RequestError::Unavailable(String::from("弹幕内容不能为空。")));
        }
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let id = guard.alloc_id();
        let mode = match draft.mode {
            SendMode::Scroll => DanmakuMode::Scroll,
            SendMode::Top => DanmakuMode::Top,
            SendMode::Bottom => DanmakuMode::Bottom,
        };
        let font_size = match draft.size {
            SendSize::Small => Some(nz32(18)),
            SendSize::Standard => Some(nz32(25)),
        };
        let (color, colorful) = match draft.color {
            SendColor::Rgb(rgb) => (rgb, false),
            SendColor::Vip => (0x7FE7FF, true),
        };
        let dm = Danmaku {
            id,
            position: draft.position,
            mode,
            font_size,
            color,
            colorful,
            likes: 0,
            user_hash: Some(UserHash::from_uid(session.account().mid)),
            text: text.to_owned(),
            advanced: None,
            picture: None,
            weight: 10,
        };
        guard.extra_danmaku.entry(cid).or_default().push(dm);
        if let Some(aid) = guard.find_video_by_bvid(bvid).map(|v| v.aid)
            && let Some(video) = guard.find_video_mut(aid)
        {
            video.danmaku_count = video.danmaku_count.saturating_add(1);
        }
        Ok(SentDanmaku { id, picture: None })
    }

    fn danmaku_action(
        &self,
        _bvid: &Bvid,
        _cid: NonZeroU64,
        id: NonZeroU64,
        action: DanmakuAction,
        _session: &Session,
        _buvid: Option<&Buvid>,
    ) -> Result<ActionResult, RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match action {
            DanmakuAction::Like(true) => {
                if guard.liked_danmaku.insert(id) {
                    Ok(ActionResult::Applied)
                } else {
                    Ok(ActionResult::AlreadyApplied)
                }
            }
            DanmakuAction::Like(false) => {
                guard.liked_danmaku.remove(&id);
                Ok(ActionResult::Applied)
            }
            DanmakuAction::Recall => {
                guard.recalled_danmaku.insert(id);
                Ok(ActionResult::Applied)
            }
            DanmakuAction::Report { .. } => Ok(ActionResult::Applied),
        }
    }

    fn danmaku_vip(&self, _session: &Session, _buvid: Option<&Buvid>) -> Result<bool, RequestError> {
        Ok(true)
    }

    fn danmaku_mask(
        &self,
        _bvid: &Bvid,
        _cid: NonZeroU64,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Option<mask::Track>, RequestError> {
        Ok(None)
    }

    fn decode_danmaku_segment(&self, _bytes: &[u8]) -> Result<DanmakuSegment, RequestError> {
        Ok(DanmakuSegment { closed: false, comments: Vec::new() })
    }
}

impl Subtitles for DemoRemote {
    fn subtitle_tracks(
        &self,
        bvid: &Bvid,
        _aid: Option<NonZeroU64>,
        cid: NonZeroU64,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Vec<OnlineTrack>, RequestError> {
        let zh_url =
            fixed_https_url(&format!("https://subtitle.bilibili.com/demo/{bvid}/{cid}/zh-CN.json"));
        let en_url =
            fixed_https_url(&format!("https://subtitle.bilibili.com/demo/{bvid}/{cid}/en-US.json"));
        Ok(vec![
            OnlineTrack::new(String::from("中文（简体）"), false, zh_url),
            OnlineTrack::new(String::from("English"), false, en_url),
        ])
    }

    fn last_watched_part(
        &self,
        _bvid: &Bvid,
        _cid: NonZeroU64,
        _cookie: &HeaderValue,
    ) -> Result<Option<NonZeroU64>, RequestError> {
        Ok(None)
    }

    fn subtitle_cues(
        &self,
        bvid: &Bvid,
        track: &OnlineTrack,
        max_cues: usize,
    ) -> Result<Vec<Cue>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let video = guard
            .find_video_by_bvid(bvid)
            .or_else(|| guard.videos.first())
            .ok_or_else(|| RequestError::Unavailable(String::from("未找到字幕轨道。")))?;
        let raw = if track.url().path().ends_with("en-US.json") {
            &video.subtitles_en
        } else {
            &video.subtitles_zh
        };
        let cues = raw
            .iter()
            .take(max_cues)
            .filter_map(|(start_ms, end_ms, text)| {
                Cue::new((*start_ms as f64) / 1000.0, (*end_ms as f64) / 1000.0, text.clone()).ok()
            })
            .collect();
        Ok(cues)
    }

    fn subtitle_text(
        &self,
        bvid: &Bvid,
        track: &OnlineTrack,
        format: SubtitleFormat,
    ) -> Result<String, RequestError> {
        let cues = self.subtitle_cues(bvid, track, 256)?;
        Ok(match format {
            SubtitleFormat::WebVtt => media_core::subtitles::render(cues, TextFormat::WebVtt),
            SubtitleFormat::Srt => media_core::subtitles::render(cues, TextFormat::Srt),
            SubtitleFormat::Json => {
                let body: Vec<serde_json::Value> = cues
                    .into_iter()
                    .map(|c| {
                        let (s, e, content) = c.into_parts();
                        serde_json::json!({
                            "from": (s as f64) / 1000.0,
                            "to": (e as f64) / 1000.0,
                            "content": content,
                        })
                    })
                    .collect();
                serde_json::json!({ "body": body }).to_string()
            }
        })
    }

    fn import_bcc(&self, source: &str) -> Result<String, String> {
        Ok(source.to_owned())
    }
}

impl Timeline for DemoRemote {
    fn video_heat(
        &self,
        _bvid: &Bvid,
        _cid: NonZeroU64,
        _aid: NonZeroU64,
    ) -> Result<Option<Heatmap>, RequestError> {
        let samples = vec![42.0, 68.0, 85.0, 54.0, 63.0, 91.0, 74.0, 59.0, 88.0, 112.0, 96.0, 140.0];
        Ok(Heatmap::normalize(2.0, samples).ok().flatten())
    }

    fn video_chapters(
        &self,
        bvid: &Bvid,
        _cid: NonZeroU64,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Vec<Chapter>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(video) = guard.find_video_by_bvid(bvid).or_else(|| guard.videos.first()) else {
            return Ok(Vec::new());
        };
        Ok(video
            .chapters
            .iter()
            .map(|(start, end, title)| Chapter { start: *start, end: *end, title: title.clone() })
            .collect())
    }

    fn video_storyboard(
        &self,
        _bvid: &Bvid,
        _cid: NonZeroU64,
        _cookie: Option<&HeaderValue>,
    ) -> Option<Storyboard> {
        None
    }

    fn sprite_image(&self, sheet: &Url) -> Result<Arc<[u8]>, RequestError> {
        self.resolve_cover(sheet.as_str())
    }
}

impl StreamsPort for DemoRemote {
    fn stream_catalog(
        &self,
        _bvid: &Bvid,
        _cid: NonZeroU64,
        episode: Option<PlaybackEpisode>,
        _options: StreamOptions<'_>,
    ) -> Result<StreamCatalog, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mp4 = video_path(&guard.media_base_url);
        let pgc_segments = episode
            .and_then(|ep| match ep {
                PlaybackEpisode::Bangumi(ep_id) | PlaybackEpisode::Course { id: ep_id, .. } => guard
                    .seasons
                    .iter()
                    .find(|s| s.episodes.iter().any(|e| e.id == ep_id))
                    .map(|s| s.pgc_segments.clone()),
            })
            .unwrap_or_default();

        let mut catalog = StreamCatalog {
            volume: None,
            video: Vec::new(),
            audio: vec![AudioTrack {
                key: None,
                quality: AudioQuality::Kbps192.code(),
                label: String::from(AudioQuality::Kbps192.label()),
                bitrate_bps: Some(nz64(192_000)),
                urls: vec![mp4.clone()],
            }],
            translations: Vec::new(),
            translation: AudioTranslation::Off,
            access: PlaybackAccess::Full,
            advertised_formats: vec![
                VideoFormat {
                    quality: VideoQuality::P1080p60.code(),
                    label: String::from(VideoQuality::P1080p60.label()),
                    availability: QualityAvailability::Playable,
                },
                VideoFormat {
                    quality: VideoQuality::P1080.code(),
                    label: String::from(VideoQuality::P1080.label()),
                    availability: QualityAvailability::Playable,
                },
                VideoFormat {
                    quality: VideoQuality::P720.code(),
                    label: String::from(VideoQuality::P720.label()),
                    availability: QualityAvailability::Playable,
                },
                VideoFormat {
                    quality: VideoQuality::P480.code(),
                    label: String::from(VideoQuality::P480.label()),
                    availability: QualityAvailability::Playable,
                },
            ],
            account_uid: None,
            pgc_segments,
            resume_position: None,
            referer: String::new(),
        };

        for (quality, fps, bitrate) in [
            (VideoQuality::P1080p60, 60.0, 2_400_000_u64),
            (VideoQuality::P1080, 30.0, 1_800_000),
            (VideoQuality::P720, 30.0, 1_100_000),
            (VideoQuality::P480, 30.0, 650_000),
        ] {
            catalog.add_video(
                quality.code(),
                String::from(quality.label()),
                Some(Codec::Avc),
                VideoSource {
                    manifest: VideoManifest {
                        frame_rate: Some(fps),
                        bitrate_bps: Some(nz64(bitrate)),
                    },
                    segments: vec![vec![mp4.clone()]],
                    separate_audio: false,
                },
            );
        }

        Ok(catalog)
    }

    fn probe_cdn(&self, _endpoint: &CdnEndpoint) -> Result<CdnMeasurement, RequestError> {
        Ok(CdnMeasurement {
            latency: Duration::from_millis(2),
            bytes_per_second: 50 * 1024 * 1024,
        })
    }

    fn cdn_latency(&self, _endpoint: &CdnEndpoint) -> Result<Duration, RequestError> {
        Ok(Duration::from_millis(2))
    }

    fn live_room(
        &self,
        room: NonZeroU64,
        quality: Option<u32>,
        _audio_only: bool,
        _cookie: Option<&HeaderValue>,
    ) -> Result<LiveRoom, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let rec = guard
            .live_rooms
            .iter()
            .find(|r| r.room_id == room)
            .or_else(|| guard.live_rooms.first())
            .ok_or_else(|| RequestError::Unavailable(String::from("未找到直播间。")))?;
        let mp4 = video_path(&guard.media_base_url);
        let selected_q = quality.unwrap_or(LiveQuality::Original.code());
        let qualities = vec![
            (LiveQuality::Original.code(), String::from(LiveQuality::Original.label())),
            (LiveQuality::BluRay.code(), String::from(LiveQuality::BluRay.label())),
            (LiveQuality::UltraHd.code(), String::from(LiveQuality::UltraHd.label())),
            (LiveQuality::Fluent.code(), String::from(LiveQuality::Fluent.label())),
        ];
        let media = Media {
            audio_key: None,
            volume: None,
            referer: String::new(),
            candidates: vec![MediaCandidate { url: mp4, audio: None }],
        };
        let stream =
            LiveStream::new(selected_q, qualities, media).with_metadata(vec![LiveSourceMetadata {
                container: Some(LiveContainer::Fmp4),
                codec: Some(Codec::Avc),
            }]);
        Ok(LiveRoom {
            info: LiveRoomInfo {
                id: rec.room_id,
                title: rec.title.clone(),
                anchor: Some(rec.streamer_id),
                area: Some(app_core::streams::LiveArea {
                    parent_id: nz64(u64::from(rec.parent_area_id.get())),
                    id: nz64(u64::from(rec.area_id.get())),
                }),
                area_name: Some(rec.area_name.clone()),
                popularity: Some(rec.online),
                cover: Some(rec.cover.clone()),
            },
            stream: rec.live.then_some(stream),
        })
    }
}

impl Comments for DemoRemote {
    fn comment_content(
        &self,
        source: CommentSource,
        _cookie: Option<&HeaderValue>,
    ) -> Result<CommentContent, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut emotes = BTreeMap::new();
        for pkg in &guard.emote_packages {
            for item in &pkg.items {
                if let app_core::comments::EmoteChoice::Image(e) = item {
                    emotes.insert(e.token.clone(), e.clone());
                }
            }
        }
        match source {
            CommentSource::Episode(ep_id) => {
                if let Some(season) =
                    guard.seasons.iter().find(|s| s.episodes.iter().any(|e| e.id == ep_id))
                {
                    let ep = season
                        .episodes
                        .iter()
                        .find(|e| e.id == ep_id)
                        .or_else(|| season.episodes.first());
                    let oid = ep.and_then(|e| e.aid).unwrap_or_else(|| nz64(10001));
                    let episodes = season.episodes.iter().map(|e| (e.id, e.title.clone())).collect();
                    return Ok(CommentContent {
                        subject: Subject { kind: SubjectKind::Video, oid },
                        title: season.title.clone(),
                        owner: Some(season.owner_id),
                        description: season.description.clone(),
                        episodes,
                        emotes,
                    });
                }
            }
            CommentSource::Season(sid) => {
                if let Some(season) = guard.seasons.iter().find(|s| s.id == sid) {
                    let oid = season
                        .episodes
                        .first()
                        .and_then(|e| e.aid)
                        .unwrap_or_else(|| nz64(10001));
                    return Ok(CommentContent {
                        subject: Subject { kind: SubjectKind::Video, oid },
                        title: season.title.clone(),
                        owner: Some(season.owner_id),
                        description: season.description.clone(),
                        episodes: Vec::new(),
                        emotes,
                    });
                }
            }
            CommentSource::Media(mid) => {
                if let Some(season) = guard.seasons.iter().find(|s| s.media_id == mid) {
                    let oid = season
                        .episodes
                        .first()
                        .and_then(|e| e.aid)
                        .unwrap_or_else(|| nz64(10001));
                    return Ok(CommentContent {
                        subject: Subject { kind: SubjectKind::Video, oid },
                        title: season.title.clone(),
                        owner: Some(season.owner_id),
                        description: season.description.clone(),
                        episodes: Vec::new(),
                        emotes,
                    });
                }
            }
            CommentSource::Dynamic(did) => {
                if let Some(post) = guard.dynamics.iter().find(|p| p.id.0 == did) {
                    let subject = post
                        .comment_subject
                        .unwrap_or(Subject { kind: SubjectKind::Other(17), oid: did });
                    return Ok(CommentContent {
                        subject,
                        title: if post.title.is_empty() {
                            String::from("动态详情")
                        } else {
                            post.title.clone()
                        },
                        owner: post.author.as_ref().map(|a| a.id),
                        description: app_core::dynamics::plain_text(post),
                        episodes: Vec::new(),
                        emotes,
                    });
                }
            }
            CommentSource::Article(aid) => {
                if let Some(art) = guard.articles.get(&(false, aid)) {
                    let subject =
                        art.subject.unwrap_or(Subject { kind: SubjectKind::Article, oid: aid });
                    return Ok(CommentContent {
                        subject,
                        title: art.display_title(),
                        owner: art.author.as_ref().map(|a| a.id),
                        description: art.summary.clone(),
                        episodes: Vec::new(),
                        emotes,
                    });
                }
            }
        }
        let v = guard
            .videos
            .first()
            .ok_or_else(|| RequestError::Unavailable(String::from("未找到评论对象。")))?;
        Ok(CommentContent {
            subject: Subject { kind: SubjectKind::Video, oid: v.aid },
            title: v.title.clone(),
            owner: Some(v.owner_id),
            description: v.description.clone(),
            episodes: Vec::new(),
            emotes,
        })
    }

    fn comments(
        &self,
        subject: Subject,
        sort: CommentSort,
        offset: Option<&str>,
        _cookie: Option<&HeaderValue>,
    ) -> Result<CommentPage, RequestError> {
        if offset.is_some() {
            return Ok(CommentPage { items: Vec::new(), next: None, total: Some(0) });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut items: Vec<Comment> = guard
            .comments
            .get(&subject)
            .into_iter()
            .flatten()
            .map(|t| t.root.clone())
            .collect();
        items.sort_by(|a, b| {
            b.pin.is_some().cmp(&a.pin.is_some()).then_with(|| match sort {
                CommentSort::Hot => b.likes.cmp(&a.likes).then_with(|| b.posted_at.cmp(&a.posted_at)),
                CommentSort::New => b.posted_at.cmp(&a.posted_at),
            })
        });
        let total = guard
            .comments
            .get(&subject)
            .map(|threads| {
                threads
                    .iter()
                    .map(|t| 1 + u64::try_from(t.replies.len()).unwrap_or(0))
                    .sum()
            })
            .unwrap_or(0);
        Ok(CommentPage { items, next: None, total: Some(total) })
    }

    fn comment_at(
        &self,
        subject: Subject,
        id: NonZeroU64,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Comment, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(threads) = guard.comments.get(&subject) {
            for t in threads {
                if t.root.id == id {
                    return Ok(t.root.clone());
                }
                if let Some(reply) = t.replies.iter().find(|r| r.id == id) {
                    return Ok(reply.clone());
                }
            }
        }
        Err(RequestError::Unavailable(String::from("未找到该评论。")))
    }

    fn replies(
        &self,
        subject: Subject,
        root: NonZeroU64,
        page: NonZeroU32,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Replies, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let thread = guard
            .comments
            .get(&subject)
            .and_then(|list| list.iter().find(|t| t.root.id == root))
            .ok_or_else(|| RequestError::Unavailable(String::from("未找到该楼层回复。")))?;
        let items = if page.get() == 1 {
            thread.replies.clone()
        } else {
            Vec::new()
        };
        Ok(Replies { root: thread.root.clone(), items, next: None })
    }

    fn comment_emote_packages(
        &self,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Vec<EmotePackage>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .emote_packages
            .iter()
            .map(|p| EmotePackage {
                name: p.name.clone(),
                cover: p.cover.clone(),
                items: p.items.clone(),
            })
            .collect())
    }

    fn post_comment(
        &self,
        subject: Subject,
        draft: NewComment,
        _account: &CommentAccount,
    ) -> Result<Option<Comment>, RequestError> {
        let text = draft.message.trim();
        if text.is_empty() && draft.pictures.is_empty() {
            return Err(RequestError::Unavailable(String::from("评论内容不能为空。")));
        }
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let id = guard.alloc_id();
        let demo_mid = nz64(DEMO_USER_MID);
        let author = CommentAuthor {
            id: Some(demo_mid),
            name: guard.profile_fields.uname.clone(),
            avatar: Some(guard.profile_avatar.clone()),
            level: Some(app_core::space::UserLevel::new(6, false)),
            vip: true,
            verified: false,
            medal: Some(CommentMedal { name: String::from("观测员"), level: 12 }),
        };
        let mut emotes = BTreeMap::new();
        for pkg in &guard.emote_packages {
            for item in &pkg.items {
                if let app_core::comments::EmoteChoice::Image(e) = item
                    && text.contains(&e.token)
                {
                    emotes.insert(e.token.clone(), e.clone());
                }
            }
        }
        let posted_at = now_unix_secs();
        let comment = Comment {
            id,
            root: draft.reply_to.map(|(r, _)| r),
            parent: draft.reply_to.map(|(_, p)| p),
            author,
            message: text.to_owned(),
            posted_at,
            ip_location: Some(String::from("本地演示")),
            likes: 0,
            vote: CommentVote::None,
            reply_count: 0,
            previews: Vec::new(),
            pictures: draft.pictures,
            emotes,
            mentions: draft.mentions,
            links: BTreeMap::new(),
            folded: false,
            pin: None,
            author_liked: false,
            author_replied: false,
            commercial: false,
        };

        let threads = guard.comments.entry(subject).or_default();
        if let Some((root_id, _)) = draft.reply_to
            && let Some(thread) = threads.iter_mut().find(|t| t.root.id == root_id)
        {
            thread.replies.push(comment.clone());
            thread.root.reply_count = thread.root.reply_count.saturating_add(1);
            if thread.root.previews.len() < 3 {
                thread.root.previews.push(ReplyPreview {
                    id: comment.id,
                    author_id: comment.author.id,
                    author: comment.author.name.clone(),
                    message: comment.message.clone(),
                    likes: 0,
                    emotes: comment.emotes.clone(),
                });
            }
        } else {
            threads.insert(0, CommentThread { root: comment.clone(), replies: Vec::new() });
        }

        if subject.kind == SubjectKind::Video
            && let Some(video) = guard.find_video_mut(subject.oid)
        {
            video.replies_count = video.replies_count.saturating_add(1);
        }
        for post in &mut guard.dynamics {
            if post.comment_subject == Some(subject) {
                post.stats.comments = post.stats.comments.saturating_add(1);
            }
        }
        Ok(Some(comment))
    }

    fn upload_comment_picture(
        &self,
        _path: &Path,
        _account: &CommentAccount,
    ) -> Result<Picture, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let (width, height) = cover_dimensions(0);
        Ok(Picture {
            url: cover_path(&guard.media_base_url, 0),
            width,
            height,
            motion: None,
        })
    }

    fn upload_comment_picture_bytes(
        &self,
        _filename: &str,
        _bytes: &[u8],
        _account: &CommentAccount,
    ) -> Result<Picture, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let (width, height) = cover_dimensions(0);
        Ok(Picture {
            url: cover_path(&guard.media_base_url, 0),
            width,
            height,
            motion: None,
        })
    }

    fn comment_action(
        &self,
        subject: Subject,
        id: NonZeroU64,
        action: CommentAction,
        _account: &CommentAccount,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(threads) = guard.comments.get_mut(&subject) else {
            return Ok(());
        };
        match action {
            CommentAction::Delete => {
                let before = threads.len();
                threads.retain(|t| t.root.id != id);
                if threads.len() == before {
                    for t in threads.iter_mut() {
                        let r_before = t.replies.len();
                        t.replies.retain(|r| r.id != id);
                        if t.replies.len() < r_before {
                            t.root.reply_count = t.root.reply_count.saturating_sub(1);
                            t.root.previews.retain(|p| p.id != id);
                        }
                    }
                }
            }
            CommentAction::Pin(pinned) => {
                for t in threads.iter_mut() {
                    if t.root.id == id {
                        t.root.pin = pinned.then_some(Pin::Owner);
                    } else if pinned {
                        t.root.pin = None;
                    }
                }
            }
            CommentAction::Vote { next, .. } => {
                let apply = |c: &mut Comment| {
                    let was_like = c.vote == CommentVote::Like;
                    let now_like = next == CommentVote::Like;
                    c.vote = next;
                    if !was_like && now_like {
                        c.likes = c.likes.saturating_add(1);
                    } else if was_like && !now_like {
                        c.likes = c.likes.saturating_sub(1);
                    }
                };
                for t in threads.iter_mut() {
                    if t.root.id == id {
                        apply(&mut t.root);
                    }
                    for r in &mut t.replies {
                        if r.id == id {
                            apply(r);
                        }
                    }
                }
            }
            CommentAction::Report { .. } => {}
        }
        Ok(())
    }
}

impl DynamicRead for DemoRemote {
    fn dynamic_feed(
        &self,
        source: DynamicSource,
        offset: Option<&str>,
        _cookie: Option<&HeaderValue>,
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
        let items: Vec<FeedItem> = guard
            .dynamics
            .iter()
            .filter(|post| {
                if post.author.as_ref().is_some_and(|a| guard.is_blocked(a.id)) {
                    return false;
                }
                match source {
                    DynamicSource::All | DynamicSource::Pgc => true,
                    DynamicSource::Video => post.media.is_some(),
                    DynamicSource::TextAndImage => !post.pictures.is_empty() || post.media.is_none(),
                    DynamicSource::Forward => post.original.is_some(),
                    DynamicSource::Followed(uid) | DynamicSource::User(uid) => {
                        post.author.as_ref().is_some_and(|a| a.id == uid)
                    }
                    DynamicSource::Topic { id, .. } | DynamicSource::FoldedTopic { id, .. } => {
                        post.topic.as_ref().is_some_and(|t| t.id == id)
                    }
                }
            })
            .cloned()
            .map(|p| FeedItem::Post(Box::new(p)))
            .collect();
        Ok(FeedPage {
            items,
            next: None,
            update_baseline: Some(String::from("demo-dyn-1")),
            sorts: Vec::new(),
            default_sort: None,
        })
    }

    fn has_dynamic_feed_updates(
        &self,
        _source: DynamicSource,
        _baseline: &str,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Option<bool>, RequestError> {
        Ok(Some(false))
    }

    fn dynamic_detail(
        &self,
        target: DetailTarget,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Post, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let id = match target {
            DetailTarget::Dynamic(did) => did.0,
            DetailTarget::Album(aid) => aid.0,
        };
        guard
            .dynamics
            .iter()
            .find(|p| p.id.0 == id)
            .or_else(|| guard.dynamics.first())
            .cloned()
            .ok_or_else(|| RequestError::Unavailable(String::from("动态不存在。")))
    }

    fn check_dynamic_visibility(&self, id: DynamicId) -> Result<bool, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.dynamics.iter().any(|p| p.id == id))
    }

    fn dynamic_followed(
        &self,
        offset: Option<&str>,
        _cookie: Option<&HeaderValue>,
    ) -> Result<DynamicPage<FollowedAuthor>, RequestError> {
        if offset.is_some() {
            return Ok(DynamicPage { items: Vec::new(), next: None });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let items = guard
            .creators
            .values()
            .filter(|c| c.uid.get() != DEMO_USER_MID && guard.is_followed(c.uid))
            .map(|c| FollowedAuthor {
                person: Person {
                    id: c.uid,
                    name: c.name.clone(),
                    avatar: Some(c.avatar.clone()),
                },
                has_update: c.uid == nz64(720101),
                room: c.room_id,
            })
            .collect();
        Ok(DynamicPage { items, next: None })
    }

    fn dynamic_topics(
        &self,
        keyword: Option<&str>,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Vec<Topic>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let kw = keyword.unwrap_or("").trim().to_lowercase();
        Ok(guard
            .topics
            .iter()
            .filter(|(t, _, _, _, _)| kw.is_empty() || t.name.to_lowercase().contains(&kw))
            .map(|(t, _, _, _, _)| t.clone())
            .collect())
    }

    fn dynamic_topic(
        &self,
        id: NonZeroU64,
        _cookie: Option<&HeaderValue>,
    ) -> Result<TopicDetail, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let (topic, desc, likes, liked, favorite) = guard
            .topics
            .iter()
            .find(|(t, _, _, _, _)| t.id == id)
            .or_else(|| guard.topics.first())
            .cloned()
            .ok_or_else(|| RequestError::Unavailable(String::from("话题不存在。")))?;
        Ok(TopicDetail { topic, description: desc, likes, liked, favorite })
    }

    fn dynamic_reactions(
        &self,
        _id: DynamicId,
        offset: Option<&str>,
        _cookie: Option<&HeaderValue>,
    ) -> Result<DynamicPage<Reaction>, RequestError> {
        if offset.is_some() {
            return Ok(DynamicPage { items: Vec::new(), next: None });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let items = [720102_u64, 720103, 720105]
            .into_iter()
            .filter_map(|uid| guard.creators.get(&nz64(uid)))
            .map(|c| Reaction {
                person: Person {
                    id: c.uid,
                    name: c.name.clone(),
                    avatar: Some(c.avatar.clone()),
                },
                action: String::from("赞了"),
                post: None,
                text: None,
            })
            .collect();
        Ok(DynamicPage { items, next: None })
    }

    fn dynamic_mentions(
        &self,
        keyword: Option<&str>,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Vec<Person>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let kw = keyword.unwrap_or("").trim().to_lowercase();
        Ok(guard
            .creators
            .values()
            .filter(|c| c.uid.get() != DEMO_USER_MID)
            .filter(|c| kw.is_empty() || c.name.to_lowercase().contains(&kw))
            .map(|c| Person {
                id: c.uid,
                name: c.name.clone(),
                avatar: Some(c.avatar.clone()),
            })
            .collect())
    }

    fn dynamic_vote(
        &self,
        id: NonZeroU64,
        _cookie: Option<&HeaderValue>,
    ) -> Result<DynamicVote, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .dynamic_votes
            .get(&id)
            .cloned()
            .ok_or_else(|| RequestError::Unavailable(String::from("投票不存在。")))
    }
}

impl DynamicReactions for DemoRemote {
    fn dynamic_likes(
        &self,
        id: DynamicId,
        offset: Option<&str>,
        _access_key: Option<&str>,
    ) -> Result<DynamicPage<Reaction>, RequestError> {
        self.dynamic_reactions(id, offset, None)
    }

    fn dynamic_reposts(
        &self,
        _id: DynamicId,
        _offset: Option<&str>,
        _access_key: Option<&str>,
    ) -> Result<DynamicPage<Reaction>, RequestError> {
        Ok(DynamicPage { items: Vec::new(), next: None })
    }
}

impl DynamicWrite for DemoRemote {
    fn publish_dynamic(
        &self,
        account: &Session,
        _cookie: &HeaderValue,
        draft: DynamicDraft,
    ) -> Result<Option<DynamicId>, RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let raw_id = guard.alloc_id();
        let dyn_id = DynamicId(raw_id);
        let original = draft
            .repost
            .and_then(|orig_id| guard.dynamics.iter().find(|p| p.id == orig_id).cloned())
            .map(Box::new);
        if let Some(orig_id) = draft.repost
            && let Some(orig_post) = guard.dynamics.iter_mut().find(|p| p.id == orig_id)
        {
            orig_post.stats.forwards = orig_post.stats.forwards.saturating_add(1);
        }
        let author = Person {
            id: account.account().mid,
            name: guard.profile_fields.uname.clone(),
            avatar: Some(guard.profile_avatar.clone()),
        };
        let post = Post {
            id: dyn_id,
            author: Some(author),
            published: String::from("刚刚"),
            published_action: Some(if original.is_some() {
                String::from("转发了动态")
            } else {
                String::from("发布了动态")
            }),
            title: draft.title,
            body: if draft.body.is_empty() && original.is_some() {
                vec![DynamicSegment::Text(String::from("转发动态"))]
            } else {
                draft.body
            },
            caption: None,
            commercial: false,
            pictures: draft.pictures,
            topic: draft.topic,
            original,
            media: None,
            stats: DynamicStats::default(),
            pinned: false,
            private: draft.access == DynamicAccess::Private,
            vote: draft.vote.as_ref().map(|(id, _)| *id),
            vote_title: draft.vote.map(|(_, t)| t),
            reservation: None,
            comment_subject: Some(Subject { kind: SubjectKind::Other(17), oid: raw_id }),
            folded: None,
            folded_ids: Vec::new(),
            full_text_in_opus: false,
            comments_closed: draft.comments == app_core::dynamics::CommentMode::Closed,
            comments_selected: draft.comments == app_core::dynamics::CommentMode::Selected,
        };
        guard.dynamics.insert(0, post);
        Ok(Some(dyn_id))
    }

    fn edit_dynamic(
        &self,
        _account: &Session,
        _cookie: &HeaderValue,
        id: DynamicId,
        draft: DynamicDraft,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(post) = guard.dynamics.iter_mut().find(|p| p.id == id) {
            post.title = draft.title;
            post.body = draft.body;
            post.pictures = draft.pictures;
            post.topic = draft.topic;
            post.private = draft.access == DynamicAccess::Private;
        }
        Ok(())
    }

    fn upload_dynamic_picture(
        &self,
        _account: &Session,
        _cookie: &HeaderValue,
        _path: &Path,
    ) -> Result<Picture, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let (width, height) = cover_dimensions(2);
        Ok(Picture {
            url: cover_path(&guard.media_base_url, 2),
            width,
            height,
            motion: None,
        })
    }

    fn upload_dynamic_picture_bytes(
        &self,
        _account: &Session,
        _cookie: &HeaderValue,
        _filename: &str,
        _bytes: &[u8],
    ) -> Result<Picture, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let (width, height) = cover_dimensions(2);
        Ok(Picture {
            url: cover_path(&guard.media_base_url, 2),
            width,
            height,
            motion: None,
        })
    }

    fn dynamic_action(
        &self,
        _account: &Session,
        _cookie: &HeaderValue,
        id: DynamicId,
        action: DynamicAction,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match action {
            DynamicAction::Like(liked) => {
                if let Some(post) = guard.dynamics.iter_mut().find(|p| p.id == id) {
                    if !post.stats.liked && liked {
                        post.stats.likes = post.stats.likes.saturating_add(1);
                    } else if post.stats.liked && !liked {
                        post.stats.likes = post.stats.likes.saturating_sub(1);
                    }
                    post.stats.liked = liked;
                }
                for art in guard.articles.values_mut() {
                    if art.dynamic == Some(id)
                        && let Some(likes) = &mut art.likes
                        && likes.active != liked
                    {
                        likes.toggle();
                    }
                }
            }
            DynamicAction::Delete => {
                guard.dynamics.retain(|p| p.id != id);
            }
            DynamicAction::Pin(pinned) => {
                if let Some(post) = guard.dynamics.iter_mut().find(|p| p.id == id) {
                    post.pinned = pinned;
                }
            }
            DynamicAction::Access(access) => {
                if let Some(post) = guard.dynamics.iter_mut().find(|p| p.id == id) {
                    post.private = access == DynamicAccess::Private;
                }
            }
            DynamicAction::Report { .. } => {}
        }
        Ok(())
    }

    fn dynamic_topic_action(
        &self,
        _account: &Session,
        _cookie: &HeaderValue,
        id: NonZeroU64,
        action: TopicAction,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, likes, liked, fav)) =
            guard.topics.iter_mut().find(|(t, _, _, _, _)| t.id == id)
        {
            match action {
                TopicAction::Like(next) => {
                    if !*liked && next {
                        *likes = likes.saturating_add(1);
                    } else if *liked && !next {
                        *likes = likes.saturating_sub(1);
                    }
                    *liked = next;
                }
                TopicAction::Favorite(next) => *fav = next,
            }
        }
        Ok(())
    }
}

impl DynamicAttachments for DemoRemote {
    fn create_dynamic_vote(
        &self,
        _account: &Session,
        _cookie: &HeaderValue,
        draft: VoteDraft,
    ) -> Result<NonZeroU64, RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let id = guard.alloc_id();
        let options = draft
            .options
            .into_iter()
            .enumerate()
            .map(|(i, opt)| VoteChoice {
                id: nz64(u64::try_from(i + 1).unwrap_or(1)),
                text: opt.text,
                image: opt.picture.map(|p| p.url),
                count: Some(0),
            })
            .collect();
        guard.dynamic_votes.insert(
            id,
            DynamicVote {
                title: draft.title,
                options,
                max_choices: draft.max_choices,
                ends_at: Some(draft.ends_at),
                selected: Vec::new(),
            },
        );
        Ok(id)
    }

    fn upload_dynamic_vote_picture(
        &self,
        _account: &Session,
        _cookie: &HeaderValue,
        _path: &Path,
    ) -> Result<Picture, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let (width, height) = cover_dimensions(4);
        Ok(Picture {
            url: cover_path(&guard.media_base_url, 4),
            width,
            height,
            motion: None,
        })
    }

    fn create_dynamic_reservation(
        &self,
        _account: &Session,
        _cookie: &HeaderValue,
        _draft: ReservationDraft,
    ) -> Result<NonZeroU64, RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.alloc_id())
    }

    fn click_dynamic_reservation(
        &self,
        _account: &Session,
        _cookie: &HeaderValue,
        post_id: DynamicId,
        reservation: &Reservation,
    ) -> Result<ReservationUpdate, RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut next_status = 1_u32;
        let mut total = reservation.total.unwrap_or(100);
        if let ReservationControl::Toggle(toggle) = &reservation.control {
            if toggle.reserved() {
                next_status = 0;
                total = total.saturating_sub(1);
            } else {
                next_status = toggle.checked_status;
                total = total.saturating_add(1);
            }
        }
        let participation = Some(format!("{total} 人已预约"));
        if let Some(post) = guard.dynamics.iter_mut().find(|p| p.id == post_id)
            && let Some(res) = &mut post.reservation
        {
            res.total = Some(total);
            res.participation.clone_from(&participation);
            res.control = ReservationControl::Toggle(ReservationToggle {
                status: next_status,
                checked_status: 1,
                check_label: String::from("预约"),
                uncheck_label: String::from("已预约"),
            });
        }
        Ok(ReservationUpdate {
            status: next_status,
            total: Some(total),
            participation,
        })
    }

    fn cast_dynamic_vote(
        &self,
        _account: &Session,
        _cookie: &HeaderValue,
        _post: DynamicId,
        vote_id: NonZeroU64,
        choices: Vec<NonZeroU64>,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let vote = guard
            .dynamic_votes
            .get_mut(&vote_id)
            .ok_or_else(|| RequestError::Unavailable(String::from("投票不存在。")))?;
        for opt in &mut vote.options {
            if choices.contains(&opt.id) && !vote.selected.contains(&opt.id) {
                opt.count = Some(opt.count.unwrap_or(0).saturating_add(1));
            }
        }
        vote.selected = choices;
        Ok(())
    }
}

impl Articles for DemoRemote {
    fn article(
        &self,
        source: ArticleSource,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Article, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let key = match source {
            ArticleSource::Read(id) => (false, id),
            ArticleSource::Opus(id) => (true, id),
        };
        if let Some(art) = guard.articles.get(&key) {
            return Ok(art.clone());
        }
        guard
            .articles
            .values()
            .next()
            .cloned()
            .ok_or_else(|| RequestError::Unavailable(String::from("未找到专栏文章。")))
    }

    fn set_article_favorite(
        &self,
        source: ArticleSource,
        favorite: bool,
        _account: &VideoAccount<'_>,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let key = match source {
            ArticleSource::Read(id) => (false, id),
            ArticleSource::Opus(id) => (true, id),
        };
        if let Some(art) = guard.articles.get_mut(&key)
            && let Some(fav) = &mut art.favorites
            && fav.active != favorite
        {
            fav.toggle();
        }
        Ok(())
    }
}

impl Favorites for DemoRemote {
    fn favorite_folders(
        &self,
        _owner: NonZeroU64,
        _cookie: &HeaderValue,
    ) -> Result<Vec<Folder>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.folders.clone())
    }

    fn owned_favorite_folders(
        &self,
        owner: NonZeroU64,
        cookie: &HeaderValue,
    ) -> Result<Vec<Folder>, RequestError> {
        self.favorite_folders(owner, cookie)
    }

    fn is_favorite_subscription(
        &self,
        _account: &VideoAccount<'_>,
        target: SubscriptionId,
    ) -> Result<bool, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(match target {
            SubscriptionId::Folder(id) => guard.subscribed_folders.contains(&id),
            SubscriptionId::Season(id) => guard.subscribed_seasons.contains(&id),
        })
    }

    fn favorite_page(
        &self,
        scope: FavoriteScope,
        keyword: &str,
        order: FavoriteOrder,
        page: u64,
        _cookie: Option<&HeaderValue>,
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
        let kw = keyword.trim().to_lowercase();
        let (mut items, info) = match scope {
            FavoriteScope::Folder(fid) => {
                let info = guard.folders.iter().find(|f| f.id == fid).cloned();
                let list = guard.folder_resources.get(&fid).cloned().unwrap_or_default();
                (list, info)
            }
            FavoriteScope::All(_) => {
                let mut seen = HashSet::new();
                let mut all = Vec::new();
                for list in guard.folder_resources.values() {
                    for item in list {
                        if item.id.is_none_or(|id| seen.insert(id)) {
                            all.push(item.clone());
                        }
                    }
                }
                (all, guard.folders.first().cloned())
            }
        };
        if !kw.is_empty() {
            items.retain(|r| {
                r.title.to_lowercase().contains(&kw) || r.subtitle.to_lowercase().contains(&kw)
            });
        }
        if order == FavoriteOrder::Views {
            items.sort_by_key(|a| std::cmp::Reverse(a.views));
        }
        let total = u64::try_from(items.len()).ok();
        Ok(FavoritePage {
            complete: true,
            total,
            items,
            info,
            has_more: false,
        })
    }

    fn favorite_subscriptions(
        &self,
        _owner: NonZeroU64,
        page: u64,
        _cookie: &HeaderValue,
    ) -> Result<SubscriptionPage, RequestError> {
        if page > 1 {
            return Ok(SubscriptionPage { items: Vec::new(), has_more: false });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut items = Vec::new();
        for &cid in &guard.subscribed_seasons {
            let vids: Vec<_> = guard.videos.iter().filter(|v| v.collection_id == Some(cid)).collect();
            if let Some(first) = vids.first() {
                items.push(Subscription {
                    id: SubscriptionId::Season(cid),
                    folder: Folder {
                        id: cid,
                        owner: Some(first.owner_id),
                        title: first
                            .collection_title
                            .clone()
                            .unwrap_or_else(|| String::from("订阅合集")),
                        intro: first.owner_name.clone(),
                        cover: Some(first.cover.clone()),
                        media_count: u64::try_from(vids.len()).unwrap_or(1),
                        contains_video: false,
                        subscribed: Some(true),
                        default_folder: false,
                        public: true,
                    },
                    available: true,
                });
            }
        }
        Ok(SubscriptionPage { items, has_more: false })
    }

    fn subscribed_season_page(
        &self,
        id: NonZeroU64,
        page: u64,
        _cookie: Option<&HeaderValue>,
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
            .map(video_to_favorite_resource)
            .collect();
        Ok(FavoritePage {
            complete: true,
            total: u64::try_from(items.len()).ok(),
            items,
            info: None,
            has_more: false,
        })
    }

    fn save_favorite_folder(
        &self,
        account: &VideoAccount<'_>,
        folder: Option<&Folder>,
        draft: FolderDraft,
    ) -> Result<Folder, RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = folder
            && let Some(slot) = guard.folders.iter_mut().find(|f| f.id == existing.id)
        {
            slot.title = draft.title;
            slot.intro = draft.intro;
            if draft.cover.is_some() {
                slot.cover = draft.cover;
            }
            slot.public = draft.public;
            return Ok(slot.clone());
        }
        let id = guard.alloc_id();
        let created = Folder {
            id,
            owner: Some(account.mid),
            title: draft.title,
            intro: draft.intro,
            cover: draft.cover.or_else(|| Some(cover_path(&guard.media_base_url, 0))),
            media_count: 0,
            contains_video: false,
            subscribed: None,
            default_folder: false,
            public: draft.public,
        };
        guard.folders.push(created.clone());
        guard.folder_resources.insert(id, Vec::new());
        Ok(created)
    }

    fn upload_favorite_cover(
        &self,
        _account: &VideoAccount<'_>,
        _path: &Path,
    ) -> Result<String, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(cover_path(&guard.media_base_url, 0))
    }

    fn delete_favorite_folder(
        &self,
        _account: &VideoAccount<'_>,
        folder: NonZeroU64,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if guard
            .folders
            .iter()
            .find(|f| f.id == folder)
            .is_some_and(|f| f.default_folder)
        {
            return Err(RequestError::Unavailable(String::from("默认收藏夹不可删除。")));
        }
        guard.folders.retain(|f| f.id != folder);
        guard.folder_resources.remove(&folder);
        Ok(())
    }

    fn clean_favorite_folder(
        &self,
        _account: &VideoAccount<'_>,
        _folder: NonZeroU64,
    ) -> Result<(), RequestError> {
        Ok(())
    }

    fn sort_favorite_folders(
        &self,
        _account: &VideoAccount<'_>,
        folders: &[NonZeroU64],
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .folders
            .sort_by_key(|f| folders.iter().position(|id| *id == f.id).unwrap_or(folders.len()));
        Ok(())
    }

    fn sort_favorite_resources(
        &self,
        _account: &VideoAccount<'_>,
        folder: NonZeroU64,
        order: &[ResourceId],
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(items) = guard.folder_resources.get_mut(&folder) {
            items.sort_by_key(|item| {
                item.id
                    .and_then(|rid| order.iter().position(|o| *o == rid))
                    .unwrap_or(order.len())
            });
        }
        Ok(())
    }

    fn set_favorite_resources(
        &self,
        _account: &VideoAccount<'_>,
        resources: &[ResourceId],
        add: &[NonZeroU64],
        remove: &[NonZeroU64],
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        for &fid in remove {
            let new_len = guard.folder_resources.get_mut(&fid).map(|items| {
                items.retain(|item| item.id.is_none_or(|id| !resources.contains(&id)));
                u64::try_from(items.len()).unwrap_or(0)
            });
            if let Some(len) = new_len
                && let Some(f) = guard.folders.iter_mut().find(|f| f.id == fid)
            {
                f.media_count = len;
            }
        }
        for &fid in add {
            for rid in resources {
                if let Some(video_clone) = guard.videos.iter().find(|v| v.aid == rid.id).cloned() {
                    let new_len = {
                        let items = guard.folder_resources.entry(fid).or_default();
                        if !items.iter().any(|item| item.id == Some(*rid)) {
                            items.insert(0, video_to_favorite_resource(&video_clone));
                            Some(u64::try_from(items.len()).unwrap_or(0))
                        } else {
                            None
                        }
                    };
                    if let Some(len) = new_len
                        && let Some(f) = guard.folders.iter_mut().find(|f| f.id == fid)
                    {
                        f.media_count = len;
                    }
                }
            }
        }
        Ok(())
    }

    fn transfer_favorite_resources(
        &self,
        account: &VideoAccount<'_>,
        operation: Transfer,
        source: NonZeroU64,
        destination: NonZeroU64,
        resources: &[ResourceId],
    ) -> Result<(), RequestError> {
        let remove = match operation {
            Transfer::Move => &[source][..],
            Transfer::Copy => &[][..],
        };
        self.set_favorite_resources(account, resources, &[destination], remove)
    }

    fn set_favorite_subscription(
        &self,
        _account: &VideoAccount<'_>,
        id: SubscriptionId,
        subscribed: bool,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match id {
            SubscriptionId::Folder(fid) => {
                if subscribed {
                    guard.subscribed_folders.insert(fid);
                } else {
                    guard.subscribed_folders.remove(&fid);
                }
            }
            SubscriptionId::Season(sid) => {
                if subscribed {
                    guard.subscribed_seasons.insert(sid);
                } else {
                    guard.subscribed_seasons.remove(&sid);
                }
            }
        }
        Ok(())
    }

    fn share_favorite_folder(
        &self,
        _account: &VideoAccount<'_>,
        _folder: NonZeroU64,
        _text: &str,
    ) -> Result<(), RequestError> {
        Ok(())
    }
}

impl FavoriteCategories for DemoRemote {
    fn favorite_entries(
        &self,
        category: FavoriteCategory,
        page: u64,
        _owner: NonZeroU64,
        _cookie: &HeaderValue,
        _csrf: Option<&str>,
    ) -> Result<FavoriteEntryPage, RequestError> {
        if page > 1 {
            return Ok(FavoriteEntryPage { items: Vec::new(), has_more: false });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let items = match category {
            FavoriteCategory::Pgc(kind, status) => guard
                .seasons
                .iter()
                .filter(|s| {
                    s.browse_kind == kind && guard.season_follows.get(&s.id).copied() == Some(status)
                })
                .map(|s| FavoriteEntry {
                    title: s.title.clone(),
                    subtitle: s.update_text.clone(),
                    cover: Some(s.cover.clone()),
                    link: Some(LinkTarget::Page(fixed_https_url(&SeasonLink::Season(s.id).address()))),
                    action: Some(FavoriteEntryTarget::Pgc { season: s.id, status }),
                })
                .collect(),
            FavoriteCategory::Articles => guard
                .articles
                .values()
                .filter(|a| a.favorites.is_some_and(|f| f.active))
                .map(|a| FavoriteEntry {
                    title: a.display_title(),
                    subtitle: a.summary.clone(),
                    cover: a.cover.clone(),
                    link: Some(LinkTarget::Page(a.source.url())),
                    action: a.column_id().map(FavoriteEntryTarget::Article),
                })
                .collect(),
            FavoriteCategory::Topics => guard
                .topics
                .iter()
                .filter(|(_, _, _, _, fav)| *fav)
                .map(|(t, desc, _, _, _)| FavoriteEntry {
                    title: format!("#{}#", t.name),
                    subtitle: desc.clone(),
                    cover: None,
                    link: Some(LinkTarget::Page(t.url())),
                    action: Some(FavoriteEntryTarget::Topic(t.id)),
                })
                .collect(),
            FavoriteCategory::Notes(_) | FavoriteCategory::Courses => Vec::new(),
        };
        Ok(FavoriteEntryPage { items, has_more: false })
    }

    fn remove_favorite_entry(
        &self,
        _account: &VideoAccount<'_>,
        entry: FavoriteEntryTarget,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match entry {
            FavoriteEntryTarget::Pgc { season, .. } => {
                guard.season_follows.insert(season, FollowStatus::Unfollowed);
            }
            FavoriteEntryTarget::Article(id) => {
                if let Some(art) = guard.articles.get_mut(&(false, id))
                    && let Some(fav) = &mut art.favorites
                {
                    fav.active = false;
                }
            }
            FavoriteEntryTarget::Topic(id) => {
                if let Some((_, _, _, _, fav)) =
                    guard.topics.iter_mut().find(|(t, _, _, _, _)| t.id == id)
                {
                    *fav = false;
                }
            }
            FavoriteEntryTarget::Note { .. } | FavoriteEntryTarget::Course(_) => {}
        }
        Ok(())
    }

    fn delete_notes(
        &self,
        _account: &VideoAccount<'_>,
        _kind: NoteKind,
        _ids: &[NonZeroU64],
    ) -> Result<(), RequestError> {
        Ok(())
    }
}

impl Library for DemoRemote {
    fn content_list(
        &self,
        list: List<'_>,
        keyword: &str,
        cursor: Option<&ListCursor>,
        _cookie: &HeaderValue,
    ) -> Result<ListPage, RequestError> {
        if cursor.is_some() {
            return Ok(ListPage { items: Vec::new(), next: None, categories: None });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match list {
            List::History(_) => Ok(build_history_list_page(&guard, keyword)),
            List::WatchLater(query) => {
                let kw = keyword.trim().to_lowercase();
                let mut aids = guard.watch_later.clone();
                if query.order == AddedOrder::Oldest {
                    aids.reverse();
                }
                let mut items = Vec::new();
                for aid in aids {
                    let Some(video) = guard.videos.iter().find(|v| v.aid == aid) else {
                        continue;
                    };
                    if !kw.is_empty()
                        && !video.title.to_lowercase().contains(&kw)
                        && !video.owner_name.to_lowercase().contains(&kw)
                    {
                        continue;
                    }
                    let progress =
                        guard.remote_history.iter().find(|h| h.aid == aid).map(|h| h.progress);
                    if query.filter == WatchLaterFilter::Unfinished
                        && progress == Some(Progress::Completed)
                    {
                        continue;
                    }
                    items.push(ListItem {
                        title: video.title.clone(),
                        subtitle: video.owner_name.clone(),
                        owner_id: Some(video.owner_id),
                        cover: Some(video.cover.clone()),
                        target: Some(LinkTarget::Video(VideoLink {
                            id: VideoId::Bv(video.bvid.clone()),
                            part: None,
                            start: None,
                        })),
                        key: Some(ListKey::WatchLater(aid)),
                        progress,
                        duration: Some(Duration::from_secs(video.total_duration_secs())),
                        viewed_at: None,
                        is_live: None,
                        queueable: true,
                    });
                }
                Ok(ListPage {
                    items,
                    next: None,
                    categories: Some(vec![HistoryCategory {
                        kind: String::from("watchlater"),
                        name: String::from("稍后再看"),
                    }]),
                })
            }
        }
    }

    fn history_paused(&self, _cookie: &HeaderValue) -> Result<bool, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.history_paused)
    }

    fn set_history_paused(
        &self,
        _cookie: &HeaderValue,
        _csrf: &str,
        paused: bool,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.history_paused = paused;
        Ok(())
    }

    fn delete_history(
        &self,
        _cookie: &HeaderValue,
        _csrf: &str,
        keys: &[HistoryKey],
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.remote_history.retain(|e| !keys.iter().any(|k| k.kid == e.aid));
        Ok(())
    }

    fn clear_history(&self, _cookie: &HeaderValue, _csrf: &str) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.remote_history.clear();
        Ok(())
    }

    fn watch_later_contains(
        &self,
        _cookie: &HeaderValue,
        aid: NonZeroU64,
    ) -> Result<bool, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.watch_later.contains(&aid))
    }

    fn delete_watch_later(
        &self,
        _cookie: &HeaderValue,
        _csrf: &str,
        aids: &[NonZeroU64],
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.watch_later.retain(|id| !aids.contains(id));
        Ok(())
    }

    fn clear_watch_later(
        &self,
        _cookie: &HeaderValue,
        _csrf: &str,
        cleanup: WatchLaterCleanup,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match cleanup {
            WatchLaterCleanup::All => guard.watch_later.clear(),
            WatchLaterCleanup::Invalid => {}
            WatchLaterCleanup::Completed => {
                let completed: HashSet<NonZeroU64> = guard
                    .remote_history
                    .iter()
                    .filter(|h| h.progress == Progress::Completed)
                    .map(|h| h.aid)
                    .collect();
                guard.watch_later.retain(|aid| !completed.contains(aid));
            }
        }
        Ok(())
    }

    fn transfer_watch_later(
        &self,
        _cookie: &HeaderValue,
        _csrf: &str,
        aids: &[NonZeroU64],
        destination: NonZeroU64,
        transfer: WatchLaterTransfer,
        _uid: NonZeroU64,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        for &aid in aids {
            if let Some(video_clone) = guard.videos.iter().find(|v| v.aid == aid).cloned() {
                let new_len = {
                    let items = guard.folder_resources.entry(destination).or_default();
                    if !items.iter().any(|item| item.id == Some(ResourceId::video(aid))) {
                        items.insert(0, video_to_favorite_resource(&video_clone));
                        Some(u64::try_from(items.len()).unwrap_or(0))
                    } else {
                        None
                    }
                };
                if let Some(len) = new_len
                    && let Some(f) = guard.folders.iter_mut().find(|f| f.id == destination)
                {
                    f.media_count = len;
                }
            }
        }
        if matches!(transfer, WatchLaterTransfer::Move) {
            guard.watch_later.retain(|id| !aids.contains(id));
        }
        Ok(())
    }
}

impl SeasonCatalog for DemoRemote {
    fn season(&self, link: SeasonLink, _cookie: Option<&HeaderValue>) -> Result<Season, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut selected = Some((0_usize, 0_usize));
        let rec = match link {
            SeasonLink::Season(sid) | SeasonLink::Course(sid) => guard
                .seasons
                .iter()
                .find(|s| s.id == sid)
                .or_else(|| guard.seasons.first()),
            SeasonLink::Media(mid) => guard
                .seasons
                .iter()
                .find(|s| s.media_id == mid)
                .or_else(|| guard.seasons.first()),
            SeasonLink::Episode(ep_id) | SeasonLink::Lesson(ep_id) => guard
                .seasons
                .iter()
                .find(|s| {
                    if let Some(pos) = s.episodes.iter().position(|e| e.id == ep_id) {
                        selected = Some((0, pos));
                        return true;
                    }
                    if let Some(pos) = s.extras.iter().position(|e| e.id == ep_id) {
                        selected = Some((1, pos));
                        return true;
                    }
                    false
                })
                .or_else(|| guard.seasons.first()),
        }
        .ok_or_else(|| RequestError::Unavailable(String::from("未找到该剧集。")))?;

        let clone_ep = |e: &app_core::pgc::SeasonEpisode| app_core::pgc::SeasonEpisode {
            id: e.id,
            title: e.title.clone(),
            cover: e.cover.clone(),
            badge: e.badge.clone(),
            restriction: e.restriction,
            preview: e.preview.clone(),
            aid: e.aid,
            bvid: e.bvid.clone(),
            cid: e.cid,
            duration_ms: e.duration_ms,
        };
        let mut sections = vec![EpisodeSection {
            title: String::from("正片"),
            episodes: rec.episodes.iter().map(clone_ep).collect(),
        }];
        if !rec.extras.is_empty() {
            sections.push(EpisodeSection {
                title: String::from("花絮"),
                episodes: rec.extras.iter().map(clone_ep).collect(),
            });
        }
        let seasons = if rec.sibling_seasons.is_empty() {
            vec![SeasonChoice {
                progress: None,
                id: rec.id,
                title: rec.title.clone(),
            }]
        } else {
            rec.sibling_seasons
                .iter()
                .map(|(id, title)| SeasonChoice { progress: None, id: *id, title: title.clone() })
                .collect()
        };

        Ok(Season {
            id: rec.id,
            kind: rec.kind,
            category: std::num::NonZeroU8::new(1),
            media_id: Some(rec.media_id),
            title: rec.title.clone(),
            subtitle: Some(rec.subtitle.clone()),
            description: rec.description.clone(),
            cover: Some(rec.cover.clone()),
            areas: rec.areas.clone(),
            styles: rec.styles.clone(),
            rating: Some(Rating {
                score: rec.rating_score,
                count: Some(rec.rating_count),
            }),
            stats: SeasonStats {
                views: Some(rec.views),
                danmakus: Some(rec.danmakus),
                follow_text: Some(rec.follow_text.clone()),
            },
            update: Some(rec.update_text.clone()),
            published: Some(rec.published_text.clone()),
            seasons,
            sections,
            selected,
            resume: None,
            viewing: SeasonViewing::default(),
            owner: Some(SeasonOwner {
                name: Some(rec.owner_name.clone()),
                id: Some(rec.owner_id),
            }),
        })
    }

    fn related_seasons(
        &self,
        season_id: NonZeroU64,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Vec<RelatedSeason>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .seasons
            .iter()
            .filter(|s| s.id != season_id)
            .map(|s| RelatedSeason {
                season_id: s.id,
                title: s.title.clone(),
                cover: Some(s.cover.clone()),
                rating_score: Some(s.rating_score),
                badge: s.badge.clone(),
                subtitle: Some(s.update_text.clone()),
                stat: Some(RelatedSeasonStat::Views(s.views)),
            })
            .collect())
    }
}

impl Seasons for DemoRemote {
    fn season_follow(
        &self,
        season: NonZeroU64,
        _account: &VideoAccount<'_>,
    ) -> Result<FollowStatus, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .season_follows
            .get(&season)
            .copied()
            .unwrap_or(FollowStatus::Unfollowed))
    }

    fn set_season_follow(
        &self,
        season: NonZeroU64,
        _previous: FollowStatus,
        next: FollowStatus,
        _account: &VideoAccount<'_>,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.season_follows.insert(season, next);
        Ok(())
    }

    fn season_episode_relation(
        &self,
        episode: NonZeroU64,
        account: &VideoAccount<'_>,
    ) -> Result<Relation, RequestError> {
        let (aid, favored) = {
            let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let mut found_aid = nz64(10001);
            let mut found_fav = false;
            for s in &guard.seasons {
                if let Some(ep) = s.episodes.iter().chain(&s.extras).find(|e| e.id == episode) {
                    if let Some(a) = ep.aid {
                        found_aid = a;
                    }
                    found_fav = guard
                        .season_follows
                        .get(&s.id)
                        .is_some_and(|st| *st != FollowStatus::Unfollowed);
                    break;
                }
            }
            (found_aid, found_fav)
        };
        let bvid = crate::fixtures::bvid_for_aid(aid);
        let mut rel = self.video_relation(&VideoTarget { bvid, aid }, account)?;
        rel.season_favored = Some(favored);
        Ok(rel)
    }

    fn triple_season_episode(
        &self,
        episode: NonZeroU64,
        account: &VideoAccount<'_>,
    ) -> Result<TripleOutcome, RequestError> {
        let (aid, sid) = {
            let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let mut found_aid = nz64(10001);
            let mut found_sid = None;
            for s in &guard.seasons {
                if let Some(ep) = s.episodes.iter().chain(&s.extras).find(|e| e.id == episode) {
                    if let Some(a) = ep.aid {
                        found_aid = a;
                    }
                    found_sid = Some(s.id);
                    break;
                }
            }
            (found_aid, found_sid)
        };
        if let Some(sid) = sid {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let entry = guard.season_follows.entry(sid).or_insert(FollowStatus::Unfollowed);
            if *entry == FollowStatus::Unfollowed {
                *entry = FollowStatus::Watching;
            }
        }
        let bvid = crate::fixtures::bvid_for_aid(aid);
        self.triple_video(&VideoTarget { bvid, aid }, account)
    }
}

impl SeasonDirectory for DemoRemote {
    fn pgc_recommendations(
        &self,
        kind: BrowseKind,
        page: NonZeroU32,
        _cookie: Option<&HeaderValue>,
    ) -> Result<CardPage, RequestError> {
        if page.get() > 1 {
            return Ok(CardPage { cards: Vec::new(), has_next: false });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let cards = guard
            .seasons
            .iter()
            .filter(|s| s.browse_kind == kind)
            .map(|s| s.to_pgc_card())
            .collect();
        Ok(CardPage { cards, has_next: false })
    }

    fn pgc_watch_page(
        &self,
        after: Option<app_core::list::HistoryPosition>,
        _cookie: &HeaderValue,
    ) -> Result<PgcWatchPage, RequestError> {
        if after.is_some() {
            return Ok(PgcWatchPage { scanned: 0, items: Vec::new(), next: None });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut items = Vec::new();
        if let Some(s1) = guard.seasons.first()
            && let Some(ep1) = s1.episodes.first()
        {
            items.push(PgcWatch {
                season: s1.id,
                episode: ep1.id,
                number: Some(nz32(1)),
                viewed_at: crate::fixtures::now_utc(),
                progress: Some(Progress::Elapsed(Duration::from_secs(12))),
                duration: Some(Duration::from_secs(24)),
            });
        }
        Ok(PgcWatchPage { scanned: items.len(), items, next: None })
    }

    fn pgc_index_filters(
        &self,
        _category: IndexCategory,
        _cookie: Option<&HeaderValue>,
    ) -> Result<IndexFilters, RequestError> {
        let opt = |name: &str, keyword: &str| IndexOption {
            name: String::from(name),
            keyword: String::from(keyword),
            sort: None,
        };
        let mut groups = Vec::new();
        if let Some(g) = IndexGroup::new(
            String::from("排序"),
            IndexField::Order,
            vec![
                opt("追番人数", "follow"),
                opt("最高评分", "score"),
                opt("播放数量", "views"),
            ],
        ) {
            groups.push(g);
        }
        if let Some(g) = IndexGroup::new(
            String::from("地区"),
            IndexField::Region,
            vec![
                opt("全部", "all"),
                opt("中国大陆", "中国大陆"),
                opt("日本", "日本"),
                opt("冰岛", "冰岛"),
            ],
        ) {
            groups.push(g);
        }
        if let Some(g) = IndexGroup::new(
            String::from("风格"),
            IndexField::Style,
            vec![
                opt("全部", "all"),
                opt("科幻", "科幻"),
                opt("自然", "自然"),
                opt("治愈", "治愈"),
                opt("美食", "美食"),
            ],
        ) {
            groups.push(g);
        }
        if let Some(g) = IndexGroup::new(
            String::from("状态"),
            IndexField::Status,
            vec![opt("全部", "all"), opt("完结", "done"), opt("连载", "ongoing")],
        ) {
            groups.push(g);
        }
        Ok(IndexFilters(groups))
    }

    fn pgc_index_page(
        &self,
        category: IndexCategory,
        filters: &IndexFilters,
        page: NonZeroU32,
        _cookie: Option<&HeaderValue>,
    ) -> Result<CardPage, RequestError> {
        if page.get() > 1 {
            return Ok(CardPage { cards: Vec::new(), has_next: false });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut list: Vec<_> = guard
            .seasons
            .iter()
            .filter(|s| match category {
                IndexCategory::Anime => s.browse_kind == BrowseKind::Anime,
                IndexCategory::Film(FilmCategory::All) => s.browse_kind == BrowseKind::Film,
                IndexCategory::Film(cat) => s.browse_kind == BrowseKind::Film && s.film_category == cat,
            })
            .collect();

        for group in filters.groups() {
            let Some(active) = group.active_option() else {
                continue;
            };
            match group.field() {
                IndexField::Region if active.keyword != "all" => {
                    list.retain(|s| s.areas.iter().any(|a| a == &active.keyword));
                }
                IndexField::Style if active.keyword != "all" => {
                    list.retain(|s| s.styles.iter().any(|st| st == &active.keyword));
                }
                IndexField::Status => match active.keyword.as_str() {
                    "done" => list.retain(|s| !s.ongoing),
                    "ongoing" => list.retain(|s| s.ongoing),
                    _ => {}
                },
                IndexField::Order => match active.keyword.as_str() {
                    "score" => list.sort_by(|a, b| b.rating_score.total_cmp(&a.rating_score)),
                    "views" => list.sort_by_key(|a| std::cmp::Reverse(a.views)),
                    _ => {}
                },
                _ => {}
            }
        }

        let cards = list.into_iter().map(|s| s.to_pgc_card()).collect();
        Ok(CardPage { cards, has_next: false })
    }

    fn pgc_follows(
        &self,
        kind: BrowseKind,
        page: u64,
        _uid: NonZeroU64,
        _cookie: &HeaderValue,
        status: Option<FollowStatus>,
    ) -> Result<FollowPage, RequestError> {
        if page > 1 {
            return Ok(FollowPage { items: Vec::new(), has_next: false, total: Some(0) });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let items: Vec<FollowedSeason> = guard
            .seasons
            .iter()
            .filter(|s| s.browse_kind == kind)
            .filter_map(|s| {
                let st = guard
                    .season_follows
                    .get(&s.id)
                    .copied()
                    .unwrap_or(FollowStatus::Unfollowed);
                if st == FollowStatus::Unfollowed {
                    return None;
                }
                if status.is_some_and(|want| want != st) {
                    return None;
                }
                let ep_count = nz32(u32::try_from(s.episodes.len()).unwrap_or(1));
                Some(FollowedSeason {
                    id: s.id,
                    card: s.to_pgc_card(),
                    status: st,
                    total: Some(ep_count),
                    latest: Some(ep_count),
                    ongoing: s.ongoing,
                    unread: false,
                    updated_at: Some(crate::fixtures::now_utc()),
                    position: None,
                    watch: None,
                    meta: Some(s.styles.join(" · ")),
                    progress_text: Some(s.update_text.clone()),
                })
            })
            .collect();
        let total = u64::try_from(items.len()).ok();
        Ok(FollowPage { items, has_next: false, total })
    }
}

impl Reviews for DemoRemote {
    fn pgc_reviews(
        &self,
        media_id: NonZeroU64,
        kind: ReviewKind,
        _sort: ReviewSort,
        cursor: Option<&ReviewCursor>,
        _cookie: Option<&HeaderValue>,
    ) -> Result<ReviewPage, RequestError> {
        if cursor.is_some() {
            return Ok(ReviewPage { items: Vec::new(), next: None, total: Some(0) });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(season) = guard
            .seasons
            .iter()
            .find(|s| s.media_id == media_id)
            .or_else(|| guard.seasons.first())
        else {
            return Ok(ReviewPage { items: Vec::new(), next: None, total: Some(0) });
        };
        let mut items = match kind {
            ReviewKind::Long => season.long_reviews.clone(),
            ReviewKind::Short => season.short_reviews.clone(),
        };
        if kind == ReviewKind::Short
            && let Some(own) = guard.own_short_reviews.get(&media_id)
        {
            items.insert(
                0,
                Review {
                    id: Some(own.id),
                    author_id: Some(nz64(DEMO_USER_MID)),
                    author: guard.profile_fields.uname.clone(),
                    avatar: Some(guard.profile_avatar.clone()),
                    likes: Some(12),
                    title: None,
                    content: own.content.clone(),
                    date: Some(String::from("刚刚")),
                    score: own.score,
                    article: None,
                },
            );
        }
        let total = u64::try_from(items.len()).ok();
        Ok(ReviewPage { items, next: None, total })
    }

    fn own_pgc_short_review(
        &self,
        media_id: NonZeroU64,
        _cookie: &HeaderValue,
    ) -> Result<Option<OwnShortReview>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.own_short_reviews.get(&media_id).cloned())
    }

    fn submit_pgc_short_review(
        &self,
        media_id: NonZeroU64,
        action: ShortReviewAction,
        score: ReviewScore,
        content: String,
        _cookie: &HeaderValue,
        _csrf: &str,
    ) -> Result<Option<OwnShortReview>, RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let id = match action {
            ShortReviewAction::Edit(existing) => existing,
            ShortReviewAction::Publish { .. } => ReviewId(guard.alloc_id()),
        };
        let review = OwnShortReview { id, score: Some(score), content };
        guard.own_short_reviews.insert(media_id, review.clone());
        Ok(Some(review))
    }
}

impl LiveDirectory for DemoRemote {
    fn live_hot(
        &self,
        page: NonZeroU32,
        _session: Option<&Session>,
        _buvid: Option<&Buvid>,
    ) -> Result<LiveRoomPage, RequestError> {
        if page.get() > 1 {
            return Ok(LiveRoomPage { rooms: Vec::new(), has_next: false });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let rooms = guard.live_rooms.iter().map(|r| r.to_card()).collect();
        Ok(LiveRoomPage { rooms, has_next: false })
    }

    fn live_following(
        &self,
        page: NonZeroU32,
        _cookie: &HeaderValue,
    ) -> Result<LiveRoomPage, RequestError> {
        if page.get() > 1 {
            return Ok(LiveRoomPage { rooms: Vec::new(), has_next: false });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let rooms = guard
            .live_rooms
            .iter()
            .filter(|r| guard.is_followed(r.streamer_id))
            .map(|r| r.to_card())
            .collect();
        Ok(LiveRoomPage { rooms, has_next: false })
    }

    fn live_areas(&self, _cookie: Option<&HeaderValue>) -> Result<Vec<LiveArea>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .live_areas
            .iter()
            .map(|a| LiveArea {
                id: a.id,
                name: a.name.clone(),
                children: a
                    .children
                    .iter()
                    .map(|c| app_core::live_browse::LiveSubarea { id: c.id, name: c.name.clone() })
                    .collect(),
            })
            .collect())
    }

    fn live_area_sorted(
        &self,
        parent: NonZeroU32,
        child: Option<NonZeroU32>,
        sort: LiveSort,
        page: NonZeroU32,
        _cookie: Option<&HeaderValue>,
    ) -> Result<LiveRoomPage, RequestError> {
        if page.get() > 1 {
            return Ok(LiveRoomPage { rooms: Vec::new(), has_next: false });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut list: Vec<_> = guard
            .live_rooms
            .iter()
            .filter(|r| r.parent_area_id == parent && child.is_none_or(|cid| r.area_id == cid))
            .collect();
        if sort == LiveSort::Popular {
            list.sort_by_key(|a| std::cmp::Reverse(a.online));
        }
        let rooms = list.into_iter().map(|r| r.to_card()).collect();
        Ok(LiveRoomPage { rooms, has_next: false })
    }
}

impl LiveEvents for DemoRemote {
    fn live_events(
        &self,
        room: NonZeroU64,
        _user: Option<NonZeroU64>,
        _cookie: Option<HeaderValue>,
    ) -> async_channel::Receiver<Events> {
        let (tx, rx) = async_channel::bounded(64);
        let _ = tx.try_send(Ok(LiveEvent::Connected));
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(rec) = guard
            .live_rooms
            .iter()
            .find(|r| r.room_id == room)
            .or_else(|| guard.live_rooms.first())
        {
            for msg in &rec.initial_messages {
                let _ = tx.try_send(Ok(LiveEvent::HistoryDanmaku(Box::new(msg.clone()))));
            }
            for sc in &rec.super_chats {
                let _ = tx.try_send(Ok(LiveEvent::SuperChat(sc.clone())));
            }
        }
        guard.live_subscribers.entry(room).or_default().push(tx);
        rx
    }
}

impl WatchRemote for DemoRemote {
    fn recent_watch_page(
        &self,
        after: Option<app_core::list::HistoryPosition>,
        _cookie: &HeaderValue,
    ) -> Result<RecentWatchPage, RequestError> {
        if after.is_some() {
            return Ok(RecentWatchPage { entries: RecentWatches::default(), next: None });
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let videos = guard
            .remote_history
            .iter()
            .map(|h| RemotePlaybackActivity {
                bvid: h.bvid.clone(),
                part: Some(h.part),
                cid: Some(h.cid),
                watched_at: utc_at(i64::try_from(h.viewed_at).unwrap_or(1_767_000_000)),
                progress: match h.progress {
                    Progress::Completed => WatchProgress::Completed,
                    Progress::Elapsed(d) => WatchProgress::At(d),
                },
            })
            .collect();
        Ok(RecentWatchPage {
            entries: RecentWatches { videos, seasons: Vec::new() },
            next: None,
        })
    }

    fn read_watch_point(
        &self,
        _uid: NonZeroU64,
        bvid: &Bvid,
        cid: NonZeroU64,
        _cookie: &HeaderValue,
    ) -> Result<Option<WatchPoint>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .remote_history
            .iter()
            .find(|h| &h.bvid == bvid && h.cid == cid)
            .map(|h| WatchPoint {
                cid: h.cid,
                progress: match h.progress {
                    Progress::Completed => WatchProgress::Completed,
                    Progress::Elapsed(d) => WatchProgress::At(d),
                },
            }))
    }

    fn read_season_progress(
        &self,
        target: SeasonWatch,
        _cookie: &HeaderValue,
    ) -> Result<Option<Progress>, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .remote_history
            .iter()
            .find(|h| h.season_id == Some(target.season) && h.episode_id == Some(target.episode))
            .map(|h| h.progress))
    }

    fn report_watch(
        &self,
        report: &WatchReport,
        _cookie: &HeaderValue,
        _csrf: &str,
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if guard.history_paused {
            return Ok(());
        }
        let part = guard
            .find_video_by_bvid(&report.bvid)
            .and_then(|v| v.parts.iter().find(|p| p.cid == report.point.cid))
            .map(|p| p.number)
            .unwrap_or_else(|| nz32(1));
        let progress = match report.point.progress {
            WatchProgress::Completed => Progress::Completed,
            WatchProgress::At(d) => Progress::Elapsed(d),
        };
        guard.remote_history.retain(|e| e.bvid != report.bvid);
        guard.remote_history.insert(
            0,
            RemoteHistoryEntry {
                bvid: report.bvid.clone(),
                aid: report.aid,
                cid: report.point.cid,
                part,
                viewed_at: now_unix_secs(),
                progress,
                season_id: report.season.map(|s| s.target.season),
                episode_id: report.season.map(|s| s.target.episode),
            },
        );
        Ok(())
    }
}

impl Segments for DemoRemote {
    fn community_segments(
        &self,
        _server: &Url,
        bvid: &Bvid,
        cid: NonZeroU64,
        _refresh: bool,
    ) -> Result<Vec<CommunitySegment>, ConnectionError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .community_segments
            .get(&(bvid.clone(), cid))
            .cloned()
            .unwrap_or_default())
    }

    fn probe_server(&self, _server: &Url) -> Result<(), ConnectionError> {
        Ok(())
    }

    fn vote_segment(
        &self,
        _server: &str,
        _user_id: &str,
        _uuid: &str,
        _vote: SegmentVote,
    ) -> Result<(), RequestError> {
        Ok(())
    }

    fn submit_segments(
        &self,
        _server: &str,
        _user_id: &str,
        bvid: &Bvid,
        cid: NonZeroU64,
        _duration: f64,
        segments: &[SegmentSpec],
    ) -> Result<(), RequestError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.community_segments.entry((bvid.clone(), cid)).or_default();
        for spec in segments {
            entry.push(CommunitySegment {
                spec: *spec,
                uuid: Some(String::from("demo-submitted-seg")),
                description: None,
            });
        }
        Ok(())
    }
}

impl LinkResolver for DemoRemote {
    fn web_preview(&self, _url: &Url) -> Option<WebPreview> {
        None
    }

    fn resolve_short_link(&self, _input: &Url) -> Result<LinkTarget, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let bvid = guard
            .videos
            .first()
            .map(|v| v.bvid.clone())
            .unwrap_or_else(|| crate::fixtures::bvid_for_aid(nz64(10001)));
        Ok(LinkTarget::Video(VideoLink {
            id: VideoId::Bv(bvid),
            part: None,
            start: None,
        }))
    }
}

struct DemoMediaTransport;

impl MediaTransport for DemoMediaTransport {
    fn request(
        &self,
        _url: &str,
        _referer: &str,
        _start: u64,
        _end: Option<u64>,
    ) -> Result<MediaResponse, String> {
        Ok(MediaResponse {
            content: MediaContent::Full(Some(0)),
            etag: None,
            body: Box::new(std::io::empty()),
        })
    }
}

impl Downloads for DemoRemote {
    fn download_catalog(
        &self,
        source: &DownloadSource,
        _cookie: Option<&HeaderValue>,
    ) -> Result<DownloadCatalog, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let video = match source {
            DownloadSource::Video(link) => guard.find_video_by_id(&link.id),
            _ => guard.videos.first(),
        }
        .or_else(|| guard.videos.first())
        .ok_or_else(|| RequestError::Unavailable(String::from("未找到下载信息。")))?;

        let parts: Vec<DownloadEpisode> = video
            .parts
            .iter()
            .map(|p| DownloadEpisode {
                bvid: video.bvid.clone(),
                aid: Some(video.aid),
                cid: p.cid,
                part: p.number,
                episode_id: None,
                video_title: video.title.clone(),
                title: p.title.clone(),
                cover: Some(video.cover.clone()),
                duration_ms: p
                    .duration
                    .map_or(24_000, |d| u64::try_from(d.as_millis()).unwrap_or(24_000)),
                group: None,
            })
            .collect();
        let selected = (&video.bvid, video.primary_cid());
        DownloadCatalog::new(parts, Vec::new(), selected)
            .ok_or_else(|| RequestError::Unavailable(String::from("未找到可下载分P。")))
    }

    fn download_streams(
        &self,
        episode: &DownloadEpisode,
        _quality: u32,
        _cookie: Option<&HeaderValue>,
    ) -> Result<DownloadStreams, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mp4 = video_path(&guard.media_base_url);
        Ok(DownloadStreams {
            video: vec![DownloadQuality {
                id: VideoQuality::P1080.code(),
                label: String::from(VideoQuality::P1080.label()),
                tracks: vec![DownloadTrack {
                    urls: vec![mp4],
                    size: Some(2_800_000),
                    duration_ms: episode.duration_ms,
                    identity: String::from("demo-1080p"),
                }],
            }],
            audio: Vec::new(),
            referer: String::new(),
            duration_ms: episode.duration_ms,
            volume: None,
            clips: Vec::new(),
        })
    }
}

impl OfflineDownloads for DemoRemote {
    fn download_danmaku(
        &self,
        _episode: &DownloadEpisode,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Vec<u8>, RequestError> {
        Ok(Vec::new())
    }

    fn download_play_info(
        &self,
        _episode: &DownloadEpisode,
        _cookie: Option<&HeaderValue>,
    ) -> Result<PlayInfo, RequestError> {
        Ok(PlayInfo {
            subtitles: Vec::<DownloadSubtitle>::new(),
            chapters: Vec::<Marker>::new(),
            subtitles_incomplete: false,
        })
    }

    fn download_sponsor(
        &self,
        _server: &Url,
        _episode: &DownloadEpisode,
    ) -> Result<Vec<Marker>, RequestError> {
        Ok(Vec::new())
    }

    fn download_group(
        &self,
        _episode: &DownloadEpisode,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Option<Group>, RequestError> {
        Ok(None)
    }

    fn media_transport(&self) -> Box<dyn MediaTransport> {
        Box::new(DemoMediaTransport)
    }
}

impl InteractiveVideo for DemoRemote {
    fn interaction(
        &self,
        bvid: Bvid,
        _cid: NonZeroU64,
        _cookie: Option<&HeaderValue>,
    ) -> Result<(Graph, Node), RequestError> {
        Ok((
            Graph { bvid, version: nz64(1) },
            Node::new(String::from("演示剧情起点"), Vec::new(), Vec::new()),
        ))
    }

    fn interaction_node(
        &self,
        _graph: &Graph,
        _edge: Option<NonZeroU64>,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Node, RequestError> {
        Ok(Node::new(String::from("演示剧情节点"), Vec::new(), Vec::new()))
    }
}

impl Casting for DemoRemote {
    fn cast_media(
        &self,
        _bvid: &Bvid,
        _cid: NonZeroU64,
        _episode: Option<PlaybackEpisode>,
        _quality: u32,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Media, RequestError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(Media {
            audio_key: None,
            volume: None,
            referer: String::new(),
            candidates: vec![MediaCandidate {
                url: video_path(&guard.media_base_url),
                audio: None,
            }],
        })
    }

    fn discover_cast_devices(&self, _protocol: Protocol) -> Result<Vec<Device>, String> {
        Ok(Vec::new())
    }
}

impl Updates for DemoRemote {
    fn download_component(&self, _tag: &str, _name: &str) -> Result<Box<dyn Read>, String> {
        Err(String::from("浏览器离线演示模式无需下载组件"))
    }

    fn releases(
        &self,
        _platform: UpdatePlatform,
        _channel: UpdateChannel,
        _package: Option<PackageKind>,
    ) -> Result<Vec<Release>, String> {
        Ok(Vec::new())
    }

    fn download_update(
        &self,
        _package: &Package,
        _output: &mut File,
        _cache: &Path,
        _cancelled: &dyn Fn() -> bool,
        _progress: &mut dyn FnMut(DownloadProgress),
    ) -> Result<DownloadOutcome, String> {
        Ok(DownloadOutcome::Cancelled)
    }
}

impl Authentication for DemoRemote {
    fn begin_qr(&self) -> Result<QrChallenge, AuthError> {
        let url = fixed_https_url("https://passport.bilibili.com/h5-app/passport/login/scan?navhide=1");
        Ok(QrChallenge::new(
            url,
            String::from("demo-qr-challenge"),
            Instant::now() + Duration::from_secs(180),
        ))
    }

    fn poll_qr(&self, _challenge: &QrChallenge) -> Result<QrPoll, AuthError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(QrPoll::Confirmed(guard.demo_session.clone()))
    }

    fn import_cookie(&self, cookie: &str) -> Result<Session, AuthError> {
        let parsed = Cookies::parse(cookie).ok_or(AuthError::InvalidCookie)?;
        let mid = parsed
            .get("DedeUserID")
            .and_then(|s| s.parse::<NonZeroU64>().ok())
            .unwrap_or_else(|| nz64(DEMO_USER_MID));
        Ok(Session::new(
            app_core::accounts::Account {
                mid,
                name: String::from(DEMO_USER_NAME),
                method: app_core::accounts::LoginMethod::Cookie,
            },
            parsed,
            Some(String::from("demo_access_key")),
        ))
    }

    fn recheck_session(&self, session: &Session, _buvid: Option<&Buvid>) -> Result<Session, AuthError> {
        Ok(session.clone())
    }

    fn logout_session(&self, _session: &Session, _buvid: Option<&Buvid>) -> Result<(), AuthError> {
        Ok(())
    }

    fn random_buvid(&self) -> Result<Buvid, AuthError> {
        Buvid::parse("DEMO-GILIGILI-WEB-BUVID3").ok_or(AuthError::InvalidResponse)
    }
}
