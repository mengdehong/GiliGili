use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs::File,
    io::{Read, Write},
    num::{NonZeroU8, NonZeroU16, NonZeroU32, NonZeroU64},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, UNIX_EPOCH},
};

use app_core::{
    Application, Assets, Catalog, CoverSize, NetworkPrefs, Remote, Repositories, RequestError,
    VideoDetail, VideoPart,
    accounts::{
        Account, AccountReader, Accounts, Buvid, Cookies, Identity, LoginAssignment, LoginMethod,
        LoginOutcome, LoginRequest, Purpose, Session,
        auth::{AuthError, Authentication, QrChallenge, QrPoll},
    },
    article::{Article, ArticleBlock, ArticleImage, ArticleSource, ArticleSpan, Articles, TextKind, Toggle},
    backup::{BackupTransfer, WebDavPrefs},
    cache::CacheStats,
    cast::{Casting, Device, Protocol},
    comments::{
        Action as CommentAction, Author as CommentAuthor, Comment, CommentAccount, Comments,
        Content as CommentContent, Emote, EmoteChoice, EmotePackage, EmoteSize, NewComment,
        Page as CommentPage, Picture, Replies, ReplyPreview, Sort as CommentSort,
        Source as CommentSource, Subject, SubjectKind, Vote as CommentVote,
    },
    danmaku::{
        AccountRule, Action as DanmakuAction, ActionResult, BlockRule, BlockRules, Danmaku,
        DanmakuService, Draft as DanmakuDraft, Index as DanmakuIndex, Mode as DanmakuMode,
        RuleChange, Segment as DanmakuSegment, SentDanmaku, UserHash, mask,
    },
    download::{
        Catalog as DownloadCatalog, Downloads, Episode as DownloadEpisode, Group, Marker,
        OfflineDownloads, PlayInfo, Source as DownloadSource, Streams as DownloadStreams,
    },
    dynamics::{
        DetailTarget, Draft as DynamicDraft, DynamicAction, DynamicAttachments, DynamicId,
        DynamicReactions, DynamicRead, DynamicWrite, FeedItem, FeedPage, FollowedAuthor,
        Media as DynamicMedia, MediaKind as DynamicMediaKind, Page as DynamicPage, Person, Post,
        Reaction, Reservation, ReservationDraft, ReservationUpdate, Segment as DynamicSegment,
        Source as DynamicSource, Stats as DynamicStats, Topic, TopicAction, TopicDetail,
        Vote as DynamicVote, VoteChoice, VoteDraft,
    },
    favorites::{
        FavoriteCategories, FavoriteCategory, FavoriteEntry, FavoriteEntryPage,
        FavoriteEntryTarget, FavoriteOrder, FavoritePage, FavoriteResource, FavoriteScope,
        Favorites, Folder, FolderDraft, NoteKind, ResourceId, ResourceKind, Subscription,
        SubscriptionId, SubscriptionPage, Transfer,
    },
    feed::{
        AppFeedback, Card, CardTarget, FeedActions, FeedbackReason, Feeds, Page as FeedCardsPage,
        PageRequest, RankCategory, Source as FeedSource, WeeklyIssue, WeeklyIssueDates,
    },
    history::{
        AccountResume, BlockedAuthor, CommentHistory, History, HistoryResult, LocalWatch,
        MessageHistory, PlaybackActivity, PlaybackHistory, PlaybackSettings, PlayerPreferences,
        ResumePoint, SearchHint, SearchRecords, SeasonEntry, SentComment, WatchPoint, WatchProgress,
        WatchedCoverage, WatchedHistory, WatchedKey, WatchedRevision, WatchedSave,
    },
    interactive::{Graph, InteractiveVideo, Node},
    links::{Bvid, LinkResolver, LinkTarget, VideoId, VideoLink, WebPreview},
    list::{
        Cursor as ListCursor, EpisodeHistory, HistoryBusiness, HistoryCategory, HistoryKey,
        HistoryPosition, Library, List, ListItem, ListKey, ListPage, Progress, WatchLaterCleanup,
        WatchLaterTransfer,
    },
    live_browse::{LiveArea, LiveDirectory, LiveRoomCard, LiveRoomPage, LiveSort, LiveSubarea},
    live_events::{Events, LiveEvents},
    messages::ConversationId,
    offline::{
        DownloadBandwidth, Entry, FetchContext, MediaAvailability, MediaResponse,
        MediaTransport, Metadata, OfflineFiles, Progress as OfflineProgress, QueueStore,
        RefreshChange, UpdateKind,
    },
    pgc::{
        EpisodeSection, FollowStatus, PlaybackEpisode, Rating, RelatedSeason, Season,
        SeasonCatalog, SeasonChoice, SeasonEpisode, SeasonKind, SeasonLink, SeasonStats,
        SeasonViewing, Seasons,
    },
    pgc_browse::{
        BrowseKind, CardPage, FilmCategory, FollowPage, FollowedSeason, IndexCategory, IndexField,
        IndexFilters, IndexGroup, IndexOption, PgcCard, PgcWatch, PgcWatchPage, SeasonDirectory,
    },
    pgc_reviews::{
        OwnShortReview, Review, ReviewCursor, ReviewKind, ReviewPage, ReviewScore, ReviewSort,
        Reviews, ShortReviewAction,
    },
    search::{
        Category as SearchCategory, ContentSort, Filters as SearchFilters, Search, SearchDefault,
        SearchDefaultAction, SearchItem, SearchKind, SearchLive, SearchPage, SearchSeason,
        SearchUser, SearchVideo, VideoDuration,
    },
    segments::{CommunitySegment, ConnectionError, SegmentSpec, Segments, Vote as SegmentVote},
    sessions::Sessions,
    snapshots::{
        SnapshotLookup, SnapshotPolicy, SnapshotScope, SnapshotStats, SnapshotStore, SnapshotWrite,
    },
    space::UserLevel,
    streams::{
        AudioQuality, AudioTrack, AudioTranslation, CdnEndpoint, CdnMeasurement, Codec,
        LiveContainer, LiveQuality, LiveRoom, LiveRoomInfo, LiveSourceMetadata, LiveStream,
        PlaybackAccess, QualityAvailability, StreamCatalog, StreamOptions, StreamsPort,
        VideoFormat, VideoManifest, VideoQuality, VideoSource,
    },
    subtitles::{OnlineTrack, SubtitleFormat, Subtitles},
    timeline::{Chapter, Heatmap, SpriteGrid, Storyboard, Timeline, WatchedIntervals},
    updates::{
        DownloadOutcome, DownloadProgress, Package, PackageKind, Release, UpdateChannel,
        UpdatePlatform, Updates,
    },
    video::{
        CoinAmount, NotePage, Relation, Staff, Tag, TripleOutcome, VideoAccount, VideoActions,
        VideoInsights, VideoStats, VideoTarget, Vote as VideoVote, VoteAction,
    },
    watch_sync::{RecentWatchPage, RecentWatches, SeasonWatch, WatchRemote, WatchReport},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use chrono::{DateTime, NaiveDate, Utc};
use http::HeaderValue;
use media_core::{
    playback::PlayerOptions,
    source::{LocalMedia, Media, MediaCandidate},
    subtitles::{Cue, TextFormat},
    time::Instant,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use crate::{
    live_sessions::{
        LiveInteractionSession, LiveMessagesSession, LiveOwnSpaceSession, LiveSpaceSession,
    },
    store::BrowserLocalStore,
};

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "giligili_host")]
unsafe extern "C" {
    fn giligili_bili_request(ptr: *const u8, len: usize) -> usize;
    fn giligili_bili_read(out_ptr: *mut u8, out_len: usize);
}

#[derive(Deserialize)]
pub(crate) struct BridgeReply {
    ok: bool,
    status: u16,
    body: String,
    #[serde(default)]
    set_cookie: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

fn decode_bridge_reply(buf: &[u8]) -> Result<BridgeReply, RequestError> {
    let parsed: BridgeReply = serde_json::from_slice(buf)
        .map_err(|_| RequestError::InvalidResponse(String::from("代理响应解析失败。")))?;
    if !parsed.ok {
        return Err(RequestError::Retryable(
            parsed
                .error
                .unwrap_or_else(|| format!("代理请求失败（HTTP {}）", parsed.status)),
        ));
    }
    Ok(parsed)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn call_bili_proxy_opts(
    api_base: &str,
    target: &str,
    method: &str,
    path_and_query: &str,
    cookie: Option<&HeaderValue>,
    body: Option<&str>,
    wbi: bool,
    json_body: bool,
    binary: bool,
    referer: Option<&str>,
) -> Result<BridgeReply, RequestError> {
    let cookie_str = cookie.and_then(|h| h.to_str().ok()).unwrap_or("");
    let req = json!({
        "apiBase": api_base,
        "target": target,
        "method": method,
        "path": path_and_query,
        "cookie": cookie_str,
        "body": body,
        "wbi": wbi,
        "contentType": if json_body { "json" } else { "form" },
        "binary": binary,
        "referer": referer,
    });
    let payload = req.to_string();
    #[cfg(target_arch = "wasm32")]
    {
        let resp_len = unsafe { giligili_bili_request(payload.as_ptr(), payload.len()) };
        if resp_len == 0 || resp_len > 20 * 1024 * 1024 {
            return Err(RequestError::Retryable(String::from(
                "未能连接 B 站网页代理服务，请确认 companion server 已启动。",
            )));
        }
        let mut buf = vec![0_u8; resp_len];
        unsafe { giligili_bili_read(buf.as_mut_ptr(), resp_len) };
        decode_bridge_reply(&buf)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        if payload.is_empty() {
            return decode_bridge_reply(b"");
        }
        Err(RequestError::Unavailable(String::from(
            "浏览器实时代理仅在 Wasm 环境启用。",
        )))
    }
}

pub(crate) fn call_bili_proxy(
    api_base: &str,
    target: &str,
    method: &str,
    path_and_query: &str,
    cookie: Option<&HeaderValue>,
    form_body: Option<&str>,
    wbi: bool,
) -> Result<BridgeReply, RequestError> {
    call_bili_proxy_opts(
        api_base,
        target,
        method,
        path_and_query,
        cookie,
        form_body,
        wbi,
        false,
        false,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn call_bili_json_opts(
    api_base: &str,
    target: &str,
    method: &str,
    path_and_query: &str,
    cookie: Option<&HeaderValue>,
    body: Option<&str>,
    wbi: bool,
    json_body: bool,
    referer: Option<&str>,
) -> Result<(Value, Option<String>), RequestError> {
    let reply = call_bili_proxy_opts(
        api_base,
        target,
        method,
        path_and_query,
        cookie,
        body,
        wbi,
        json_body,
        false,
        referer,
    )?;
    let root: Value = serde_json::from_str(&reply.body)
        .map_err(|_| RequestError::InvalidResponse(String::from("B 站接口返回非 JSON 数据。")))?;
    let code = root.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code != 0 {
        let msg = root
            .get("message")
            .or_else(|| root.get("msg"))
            .and_then(Value::as_str)
            .unwrap_or("请求被拒绝");
        return match code {
            -101 => Err(RequestError::SignIn(String::from("请先登录 B 站账号。"))),
            -352 | -412 => Err(RequestError::RiskControl),
            -403 => Err(RequestError::PermissionDenied),
            _ => Err(RequestError::Unavailable(format!("{msg}（{code}）"))),
        };
    }
    let payload = root
        .get("data")
        .or_else(|| root.get("result"))
        .cloned()
        .unwrap_or(Value::Null);
    Ok((payload, reply.set_cookie))
}

fn call_bili_json(
    api_base: &str,
    target: &str,
    method: &str,
    path_and_query: &str,
    cookie: Option<&HeaderValue>,
    form_body: Option<&str>,
    wbi: bool,
) -> Result<(Value, Option<String>), RequestError> {
    call_bili_json_opts(
        api_base,
        target,
        method,
        path_and_query,
        cookie,
        form_body,
        wbi,
        false,
        None,
    )
}

fn normalize_https_url(raw_url: &str) -> Option<Url> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = if trimmed.starts_with("//") {
        format!("https:{trimmed}")
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("https://{rest}")
    } else {
        trimmed.to_owned()
    };
    Url::parse(&normalized).ok()
}

fn proxy_media_url(media_base: &str, raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('/') && !trimmed.starts_with("//") {
        return Some(trimmed.to_owned());
    }
    let parsed = normalize_https_url(trimmed)?;
    let host = parsed.host_str()?;
    let base = media_base.trim_end_matches('/');
    let mut out = format!("{base}/{host}{}", parsed.path());
    if let Some(q) = parsed.query()
        && !q.is_empty()
    {
        out.push('?');
        out.push_str(q);
    }
    Some(out)
}

pub(crate) fn proxy_image_url(media_base: &str, raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with(media_base) {
        return Some(trimmed.to_owned());
    }
    let parsed = normalize_https_url(trimmed)?;
    let host = parsed.host_str()?;
    let clean_path = parsed.path().split('@').next().unwrap_or(parsed.path());
    if clean_path.contains("..") || clean_path.contains('\\') {
        return None;
    }
    let base = media_base.trim_end_matches('/');
    Some(format!("{base}/{host}{clean_path}"))
}

pub(crate) fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

pub(crate) fn parse_duration_text(text: &str) -> Option<u64> {
    let mut parts = text.trim().split(':');
    let first: u64 = parts.next()?.parse().ok()?;
    let second: u64 = parts.next()?.parse().ok()?;
    if let Some(third) = parts.next() {
        let t: u64 = third.parse().ok()?;
        Some(first * 3600 + second * 60 + t)
    } else {
        Some(first * 60 + second)
    }
}

pub(crate) fn parse_u64_field(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|s| s.trim().parse().ok()))
}

const fn nz64(v: u64) -> NonZeroU64 {
    match NonZeroU64::new(v) {
        Some(x) => x,
        None => NonZeroU64::MIN,
    }
}

const fn nz32(v: u32) -> NonZeroU32 {
    match NonZeroU32::new(v) {
        Some(x) => x,
        None => NonZeroU32::MIN,
    }
}

fn unsupported(feature: &str) -> RequestError {
    RequestError::Unavailable(format!("浏览器实时模式暂不支持{feature}。"))
}

fn parse_danmaku_rows(body: &str) -> Vec<Danmaku> {
    let Ok(parsed) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let rows = parsed
        .as_array()
        .or_else(|| parsed.get("data").and_then(Value::as_array));
    let Some(arr) = rows else {
        return Vec::new();
    };
    arr.iter()
        .enumerate()
        .filter_map(|(i, row)| {
            let pos_secs = row.get("time")?.as_f64()?;
            let mode_num = row.get("mode").and_then(Value::as_i64).unwrap_or(1);
            let mode = match mode_num {
                4 => DanmakuMode::Bottom,
                5 => DanmakuMode::Top,
                6 => DanmakuMode::Reverse,
                7 => DanmakuMode::Advanced,
                _ => DanmakuMode::Scroll,
            };
            let color = u32::try_from(
                row.get("color")
                    .and_then(parse_u64_field)
                    .unwrap_or(0xFFFFFF),
            )
            .unwrap_or(0xFFFFFF);
            let id = row
                .get("id")
                .and_then(parse_u64_field)
                .and_then(NonZeroU64::new)
                .unwrap_or_else(|| nz64(u64::try_from(i + 1).unwrap_or(1)));
            let font_size = row
                .get("size")
                .and_then(parse_u64_field)
                .and_then(|n| u32::try_from(n).ok())
                .and_then(NonZeroU32::new)
                .or(Some(nz32(25)));
            let user_hash = row
                .get("senderHash")
                .and_then(Value::as_str)
                .and_then(|s| u32::from_str_radix(s.trim(), 16).ok().map(UserHash::new));
            Some(Danmaku {
                id,
                position: Duration::from_secs_f64(pos_secs.max(0.0)),
                mode,
                font_size,
                color,
                colorful: false,
                likes: 0,
                user_hash,
                text: row.get("text")?.as_str()?.to_owned(),
                advanced: None,
                picture: None,
                weight: 8,
            })
        })
        .collect()
}

fn parse_dynamic_post(media_base: &str, item: &Value) -> Option<Post> {
    let id = item
        .get("id_str")
        .and_then(parse_u64_field)
        .and_then(NonZeroU64::new)
        .map(DynamicId)?;
    let modules = item.get("modules")?;
    let m_author = modules.get("module_author");
    let author = m_author.and_then(|a| {
        let uid = a.get("mid").and_then(parse_u64_field).and_then(NonZeroU64::new)?;
        Some(Person {
            id: uid,
            name: a.get("name").and_then(Value::as_str).unwrap_or("UP主").to_owned(),
            avatar: a
                .get("face")
                .and_then(Value::as_str)
                .and_then(|u| proxy_image_url(media_base, u)),
        })
    });
    let published = m_author
        .and_then(|a| a.get("pub_time"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let published_action = m_author
        .and_then(|a| a.get("pub_action"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let m_dyn = modules.get("module_dynamic");
    let mut title = String::new();
    let mut body = Vec::new();
    if let Some(desc) = m_dyn.and_then(|d| d.get("desc")) {
        if let Some(nodes) = desc.get("rich_text_nodes").and_then(Value::as_array) {
            for node in nodes {
                let text = node.get("text").and_then(Value::as_str).unwrap_or("");
                if text.is_empty() {
                    continue;
                }
                match node.get("type").and_then(Value::as_str).unwrap_or("") {
                    "RICH_TEXT_NODE_TYPE_EMOJI" => {
                        let url = node
                            .get("emoji")
                            .and_then(|e| e.get("icon_url"))
                            .and_then(Value::as_str)
                            .and_then(|u| proxy_image_url(media_base, u));
                        body.push(DynamicSegment::Emoji {
                            token: text.to_owned(),
                            url,
                            size: EmoteSize::Small,
                        });
                    }
                    "RICH_TEXT_NODE_TYPE_AT" => {
                        if let Some(uid) = node
                            .get("rid")
                            .and_then(parse_u64_field)
                            .and_then(NonZeroU64::new)
                        {
                            body.push(DynamicSegment::Mention(Person {
                                id: uid,
                                name: text.trim_start_matches('@').to_owned(),
                                avatar: None,
                            }));
                        } else {
                            body.push(DynamicSegment::Text(text.to_owned()));
                        }
                    }
                    "RICH_TEXT_NODE_TYPE_WEB" => {
                        if let Some(url) = node
                            .get("jump_url")
                            .and_then(Value::as_str)
                            .and_then(normalize_https_url)
                        {
                            body.push(DynamicSegment::Link {
                                label: text.to_owned(),
                                url,
                            });
                        } else {
                            body.push(DynamicSegment::Text(text.to_owned()));
                        }
                    }
                    _ => body.push(DynamicSegment::Text(text.to_owned())),
                }
            }
        } else if let Some(text) = desc.get("text").and_then(Value::as_str)
            && !text.is_empty()
        {
            body.push(DynamicSegment::Text(text.to_owned()));
        }
    }

    let topic = m_dyn.and_then(|d| d.get("topic")).and_then(|t| {
        Some(Topic {
            id: t.get("id").and_then(parse_u64_field).and_then(NonZeroU64::new)?,
            name: t.get("name")?.as_str()?.to_owned(),
        })
    });

    let mut pictures = Vec::new();
    let mut media = None;
    if let Some(major) = m_dyn.and_then(|d| d.get("major")) {
        if let Some(opus) = major.get("opus") {
            if let Some(t) = opus.get("title").and_then(Value::as_str)
                && !t.is_empty()
            {
                title = t.to_owned();
            }
            if body.is_empty()
                && let Some(text) = opus
                    .get("summary")
                    .and_then(|s| s.get("text"))
                    .and_then(Value::as_str)
                && !text.is_empty()
            {
                body.push(DynamicSegment::Text(text.to_owned()));
            }
            if let Some(pics) = opus.get("pics").and_then(Value::as_array) {
                for pic in pics {
                    if let Some(url) = pic
                        .get("url")
                        .and_then(Value::as_str)
                        .and_then(|u| proxy_image_url(media_base, u))
                    {
                        let width = pic
                            .get("width")
                            .and_then(Value::as_u64)
                            .and_then(|n| u32::try_from(n).ok());
                        let height = pic
                            .get("height")
                            .and_then(Value::as_u64)
                            .and_then(|n| u32::try_from(n).ok());
                        pictures.push(Picture {
                            url,
                            width: width.unwrap_or(0),
                            height: height.unwrap_or(0),
                            motion: None,
                        });
                    }
                }
            }
        } else if let Some(draw) = major.get("draw") {
            if let Some(pics) = draw.get("items").and_then(Value::as_array) {
                for pic in pics {
                    if let Some(url) = pic
                        .get("src")
                        .and_then(Value::as_str)
                        .and_then(|u| proxy_image_url(media_base, u))
                    {
                        let width = pic
                            .get("width")
                            .and_then(Value::as_u64)
                            .and_then(|n| u32::try_from(n).ok());
                        let height = pic
                            .get("height")
                            .and_then(Value::as_u64)
                            .and_then(|n| u32::try_from(n).ok());
                        pictures.push(Picture {
                            url,
                            width: width.unwrap_or(0),
                            height: height.unwrap_or(0),
                            motion: None,
                        });
                    }
                }
            }
        } else if let Some(archive) = major.get("archive") {
            let label = archive
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("视频")
                .to_owned();
            let target = archive
                .get("jump_url")
                .and_then(Value::as_str)
                .and_then(normalize_https_url)
                .or_else(|| {
                    archive
                        .get("bvid")
                        .and_then(Value::as_str)
                        .and_then(|b| Url::parse(&format!("https://www.bilibili.com/video/{b}")).ok())
                });
            let duration = archive
                .get("duration_text")
                .and_then(Value::as_str)
                .and_then(parse_duration_text)
                .map(Duration::from_secs);
            media = Some(DynamicMedia {
                owner: author.clone(),
                label,
                target,
                cover: archive
                    .get("cover")
                    .and_then(Value::as_str)
                    .and_then(|u| proxy_image_url(media_base, u)),
                kind: DynamicMediaKind::Video {
                    duration,
                    views: archive
                        .get("stat")
                        .and_then(|s| s.get("play"))
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    danmaku: archive
                        .get("stat")
                        .and_then(|s| s.get("danmaku"))
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                },
            });
        } else if let Some(pgc) = major.get("pgc") {
            let label = pgc
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("番剧")
                .to_owned();
            let target = pgc
                .get("jump_url")
                .and_then(Value::as_str)
                .and_then(normalize_https_url);
            media = Some(DynamicMedia {
                owner: author.clone(),
                label,
                target,
                cover: pgc
                    .get("cover")
                    .and_then(Value::as_str)
                    .and_then(|u| proxy_image_url(media_base, u)),
                kind: DynamicMediaKind::Other,
            });
        } else if let Some(article) = major.get("article") {
            let label = article
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("专栏")
                .to_owned();
            let target = article
                .get("jump_url")
                .and_then(Value::as_str)
                .and_then(normalize_https_url);
            let cover = article
                .get("covers")
                .and_then(Value::as_array)
                .and_then(|c| c.first())
                .and_then(Value::as_str)
                .and_then(|u| proxy_image_url(media_base, u));
            media = Some(DynamicMedia {
                owner: author.clone(),
                label,
                target,
                cover,
                kind: DynamicMediaKind::Other,
            });
        }
    }

    let original = item
        .get("orig")
        .and_then(|orig| parse_dynamic_post(media_base, orig))
        .map(Box::new);

    let m_stat = modules.get("module_stat");
    let stats = DynamicStats {
        likes: m_stat
            .and_then(|s| s.get("like"))
            .and_then(|l| l.get("count"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
        liked: m_stat
            .and_then(|s| s.get("like"))
            .and_then(|l| l.get("status"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        comments: m_stat
            .and_then(|s| s.get("comment"))
            .and_then(|c| c.get("count"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
        forwards: m_stat
            .and_then(|s| s.get("forward"))
            .and_then(|f| f.get("count"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
    };

    let comment_subject = item.get("basic").and_then(|b| {
        let oid = b
            .get("comment_id_str")
            .and_then(parse_u64_field)
            .and_then(NonZeroU64::new)?;
        let kind_num = b.get("comment_type").and_then(Value::as_u64).unwrap_or(17);
        let kind = match kind_num {
            1 => SubjectKind::Video,
            11 => SubjectKind::Album,
            12 => SubjectKind::Article,
            other => SubjectKind::Other(u32::try_from(other).unwrap_or(17)),
        };
        Some(Subject { kind, oid })
    });

    Some(Post {
        id,
        author,
        published,
        published_action,
        title,
        body,
        caption: None,
        commercial: false,
        pictures,
        topic,
        original,
        media,
        stats,
        pinned: modules
            .get("module_tag")
            .and_then(|t| t.get("text"))
            .and_then(Value::as_str)
            == Some("置顶"),
        private: false,
        vote: None,
        vote_title: None,
        reservation: None,
        comment_subject,
        folded: None,
        folded_ids: Vec::new(),
        full_text_in_opus: false,
        comments_closed: false,
        comments_selected: false,
    })
}

pub(crate) fn parse_dynamic_feed_items(media_base: &str, data: &Value) -> FeedPage {
    let items: Vec<FeedItem> = data
        .get("items")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|row| parse_dynamic_post(media_base, row))
                .map(|p| FeedItem::Post(Box::new(p)))
                .collect()
        })
        .unwrap_or_default();
    let has_more = data
        .get("has_more")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let next = has_more
        .then(|| {
            data.get("offset")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
        .flatten();
    let update_baseline = data
        .get("update_baseline")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    FeedPage {
        items,
        next,
        update_baseline,
        sorts: Vec::new(),
        default_sort: None,
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct PersistedAccountEntry {
    mid: u64,
    name: String,
    method: LoginMethod,
    cookie: String,
    access_key: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct PersistedBlockedAuthor {
    uid: u64,
    name: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct PersistedLiveState {
    accounts: Vec<PersistedAccountEntry>,
    selected_mid: Option<u64>,
    buvid: Option<String>,
    search_history: Vec<String>,
    search_recording: Option<bool>,
    resumes: Vec<(String, u64, u32, u64)>,
    #[serde(default)]
    blocked_authors: Vec<PersistedBlockedAuthor>,
    #[serde(default)]
    sent_comments: HashMap<u64, Vec<String>>,
}

pub fn build_live_application(
    api_base_url: String,
    media_base_url: String,
    store: Arc<BrowserLocalStore>,
) -> Application {
    let persisted: PersistedLiveState = store.get_json("live_state").unwrap_or_default();
    let state = Arc::new(Mutex::new(LiveClientState::from_persisted(persisted, store)));
    let repos = LiveRepositories {
        state: state.clone(),
    };
    let remote = LiveRemote {
        api_base: api_base_url.trim_end_matches('/').to_owned(),
        media_base: media_base_url.trim_end_matches('/').to_owned(),
        image_cache: Arc::new(Mutex::new(ImageCache::default())),
        cache_generation: Arc::new(AtomicU64::new(1)),
    };
    Application::new(remote, repos, LiveBackup, LiveOfflineFiles)
        .with_snapshots(LiveSnapshots::default())
}

struct ImageCache {
    entries: HashMap<String, Arc<[u8]>>,
    total_bytes: u64,
    max_bytes: u64,
}

impl Default for ImageCache {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            total_bytes: 0,
            max_bytes: 24 * 1024 * 1024,
        }
    }
}

impl ImageCache {
    fn get(&self, key: &str) -> Option<Arc<[u8]>> {
        self.entries.get(key).cloned()
    }

    fn insert(&mut self, key: String, bytes: Arc<[u8]>) {
        let len = u64::try_from(bytes.len()).unwrap_or(0);
        if len == 0 || len > self.max_bytes {
            return;
        }
        if self.total_bytes.saturating_add(len) > self.max_bytes {
            self.entries.clear();
            self.total_bytes = 0;
        }
        if let Some(old) = self.entries.insert(key, bytes) {
            self.total_bytes = self
                .total_bytes
                .saturating_sub(u64::try_from(old.len()).unwrap_or(0));
        }
        self.total_bytes = self.total_bytes.saturating_add(len);
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
    }
}

struct LiveClientState {
    store: Arc<BrowserLocalStore>,
    saved_accounts: Vec<Session>,
    selected: HashMap<Purpose, Identity>,
    buvid: Option<Buvid>,
    search_history: Vec<String>,
    search_recording: bool,
    resumes: HashMap<Bvid, ResumePoint>,
    blocked_authors: Vec<BlockedAuthor>,
    sent_comments: HashMap<NonZeroU64, Vec<String>>,
    player_options: PlayerOptions,
    playback_settings: PlaybackSettings,
}

impl LiveClientState {
    fn from_persisted(p: PersistedLiveState, store: Arc<BrowserLocalStore>) -> Self {
        let mut saved_accounts = Vec::new();
        for entry in p.accounts {
            if let Some(mid) = NonZeroU64::new(entry.mid)
                && let Some(cookies) = Cookies::parse(&entry.cookie)
            {
                saved_accounts.push(Session::new(
                    Account {
                        mid,
                        name: entry.name,
                        method: entry.method,
                    },
                    cookies,
                    entry.access_key,
                ));
            }
        }
        let default_identity = p
            .selected_mid
            .and_then(NonZeroU64::new)
            .filter(|mid| saved_accounts.iter().any(|s| s.account().mid == *mid))
            .map_or(Identity::Guest, Identity::Saved);
        let mut selected = HashMap::new();
        for purpose in Purpose::ALL {
            selected.insert(purpose, default_identity);
        }
        let buvid = p
            .buvid
            .as_deref()
            .and_then(Buvid::from_stored)
            .or_else(|| Buvid::parse("WEB-LIVE-GILIGILI-BUVID3"));
        let mut resumes = HashMap::new();
        for (bvid_str, cid_num, part_num, secs) in p.resumes {
            if let Some(bvid) = Bvid::parse(&bvid_str)
                && let Some(cid) = NonZeroU64::new(cid_num)
                && let Some(part) = NonZeroU32::new(part_num)
            {
                resumes.insert(
                    bvid,
                    ResumePoint {
                        cid,
                        part,
                        position: Duration::from_secs(secs),
                    },
                );
            }
        }
        let blocked_authors = p
            .blocked_authors
            .into_iter()
            .filter_map(|b| Some(BlockedAuthor::new(NonZeroU64::new(b.uid)?, b.name)))
            .collect();
        let sent_comments = p
            .sent_comments
            .into_iter()
            .filter_map(|(uid, links)| Some((NonZeroU64::new(uid)?, links)))
            .collect();
        Self {
            store,
            saved_accounts,
            selected,
            buvid,
            search_history: p.search_history,
            search_recording: p.search_recording.unwrap_or(true),
            resumes,
            blocked_authors,
            sent_comments,
            player_options: PlayerOptions::default(),
            playback_settings: PlaybackSettings::default(),
        }
    }

    fn persist(&self) {
        let accounts = self
            .saved_accounts
            .iter()
            .map(|s| PersistedAccountEntry {
                mid: s.account().mid.get(),
                name: s.account().name.clone(),
                method: s.account().method,
                cookie: s.cookies().encoded(None),
                access_key: s.access_key().map(str::to_owned),
            })
            .collect();
        let selected_mid = match self.selected.get(&Purpose::Main).copied() {
            Some(Identity::Saved(uid)) => Some(uid.get()),
            _ => None,
        };
        let resumes = self
            .resumes
            .iter()
            .map(|(bvid, pt)| {
                (
                    bvid.as_str().to_owned(),
                    pt.cid.get(),
                    pt.part.get(),
                    pt.position.as_secs(),
                )
            })
            .collect();
        let blocked_authors = self
            .blocked_authors
            .iter()
            .map(|b| PersistedBlockedAuthor {
                uid: b.uid.get(),
                name: b.name().to_owned(),
            })
            .collect();
        let sent_comments = self
            .sent_comments
            .iter()
            .map(|(uid, links)| (uid.get(), links.clone()))
            .collect();
        let snapshot = PersistedLiveState {
            accounts,
            selected_mid,
            buvid: self.buvid.as_ref().map(Buvid::stored),
            search_history: self.search_history.clone(),
            search_recording: Some(self.search_recording),
            resumes,
            blocked_authors,
            sent_comments,
        };
        self.store.set_json("live_state", &snapshot);
    }
}

#[derive(Clone)]
struct LiveRepositories {
    state: Arc<Mutex<LiveClientState>>,
}

impl Repositories for LiveRepositories {
    fn accounts(&self) -> Result<Box<dyn Accounts>, String> {
        Ok(Box::new(LiveAccounts {
            state: self.state.clone(),
        }))
    }

    fn history(&self) -> Result<Box<dyn History>, String> {
        Ok(Box::new(LiveHistory {
            state: self.state.clone(),
        }))
    }
}

struct LiveAccounts {
    state: Arc<Mutex<LiveClientState>>,
}

impl AccountReader for LiveAccounts {
    fn selected(&self, purpose: Purpose) -> Result<Identity, String> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .selected
            .get(&purpose)
            .copied()
            .unwrap_or(Identity::Guest))
    }

    fn session(&self, mid: NonZeroU64) -> Result<Option<Session>, String> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .saved_accounts
            .iter()
            .find(|s| s.account().mid == mid)
            .cloned())
    }

    fn buvid(&self, _identity: Identity) -> Result<Option<Buvid>, String> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.buvid.clone())
    }
}

impl Accounts for LiveAccounts {
    fn accounts(&self) -> Result<Vec<Account>, String> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .saved_accounts
            .iter()
            .map(|s| s.account().clone())
            .collect())
    }

    fn assign(&self, purposes: &[Purpose], identity: Identity) -> Result<(), String> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        for &p in purposes {
            guard.selected.insert(p, identity);
        }
        guard.persist();
        Ok(())
    }

    fn preview_login(&self, request: LoginRequest) -> Result<LoginAssignment, String> {
        let first = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .saved_accounts
            .is_empty();
        request.assignment(self, || Ok(first))
    }

    fn login(&self, request: LoginRequest, session: &Session) -> Result<LoginOutcome, String> {
        request.validate_session(self, session)?;
        let assignment = self.preview_login(request)?;
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mid = session.account().mid;
        if let Some(slot) = guard
            .saved_accounts
            .iter_mut()
            .find(|s| s.account().mid == mid)
        {
            *slot = session.clone();
        } else {
            guard.saved_accounts.push(session.clone());
        }
        let saved_id = Identity::Saved(mid);
        match assignment {
            LoginAssignment::Preserve => {}
            LoginAssignment::All => {
                for p in Purpose::ALL {
                    guard.selected.insert(p, saved_id);
                }
            }
            LoginAssignment::GuestPurpose(p) => {
                guard.selected.insert(p, saved_id);
            }
        }
        guard.persist();
        Ok(LoginOutcome {
            bound_guest_history: assignment.binds_guest_history(),
        })
    }

    fn forget(&self, mid: NonZeroU64) -> Result<bool, String> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let before = guard.saved_accounts.len();
        guard.saved_accounts.retain(|s| s.account().mid != mid);
        let removed = guard.saved_accounts.len() < before;
        if removed {
            let next = guard
                .saved_accounts
                .first()
                .map(|s| Identity::Saved(s.account().mid))
                .unwrap_or(Identity::Guest);
            for val in guard.selected.values_mut() {
                if *val == Identity::Saved(mid) {
                    *val = next;
                }
            }
            guard.persist();
        }
        Ok(removed)
    }

    fn forget_session(&self, session: &Session) -> Result<bool, String> {
        self.forget(session.account().mid)
    }

    fn initialize_guest(&self, _previous: Option<&Buvid>, next: &Buvid) -> Result<bool, String> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.buvid = Some(next.clone());
        guard.persist();
        Ok(true)
    }

    fn set_buvid(&self, _identity: Identity, value: Option<&Buvid>) -> Result<(), String> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.buvid = value.cloned();
        guard.persist();
        Ok(())
    }
}

struct LiveHistory {
    state: Arc<Mutex<LiveClientState>>,
}

impl CommentHistory for LiveHistory {
    fn record_sent_comment(&self, account: NonZeroU64, entry: &SentComment) -> HistoryResult<()> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let links = guard.sent_comments.entry(account).or_default();
        if !links.contains(&entry.link) {
            links.insert(0, entry.link.clone());
            links.truncate(100);
            guard.persist();
        }
        Ok(())
    }
    fn sent_comment_links(&self, account: NonZeroU64) -> HistoryResult<Vec<String>> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .sent_comments
            .get(&account)
            .cloned()
            .unwrap_or_default())
    }
    fn blocked_authors(&self) -> HistoryResult<Vec<BlockedAuthor>> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .blocked_authors
            .iter()
            .map(|b| BlockedAuthor::new(b.uid, b.name().to_owned()))
            .collect())
    }
    fn block_author(&self, uid: NonZeroU64, name: &str) -> HistoryResult<()> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.blocked_authors.iter().any(|b| b.uid == uid) {
            guard
                .blocked_authors
                .push(BlockedAuthor::new(uid, name.to_owned()));
            guard.persist();
        }
        Ok(())
    }
    fn import_blocked_authors(&self, uids: &BTreeSet<NonZeroU64>) -> HistoryResult<usize> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut added = 0;
        for &uid in uids {
            if !guard.blocked_authors.iter().any(|b| b.uid == uid) {
                guard
                    .blocked_authors
                    .push(BlockedAuthor::new(uid, format!("UID {uid}")));
                added += 1;
            }
        }
        if added > 0 {
            guard.persist();
        }
        Ok(added)
    }
    fn unblock_author(&self, uid: NonZeroU64) -> HistoryResult<()> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let before = guard.blocked_authors.len();
        guard.blocked_authors.retain(|b| b.uid != uid);
        if guard.blocked_authors.len() != before {
            guard.persist();
        }
        Ok(())
    }
    fn unblock_authors(&self, uids: &BTreeSet<NonZeroU64>) -> HistoryResult<usize> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let before = guard.blocked_authors.len();
        guard.blocked_authors.retain(|b| !uids.contains(&b.uid));
        let removed = before.saturating_sub(guard.blocked_authors.len());
        if removed > 0 {
            guard.persist();
        }
        Ok(removed)
    }
}

impl PlayerPreferences for LiveHistory {
    fn player_options(&self) -> HistoryResult<PlayerOptions> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.player_options.clone())
    }
    fn set_player_options(&self, options: &PlayerOptions) -> HistoryResult<()> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.player_options = options.clone();
        Ok(())
    }
}

impl PlaybackHistory for LiveHistory {
    fn save_review(&self, _identity: Identity, bvid: &Bvid, watch: LocalWatch) -> HistoryResult<()> {
        if let WatchProgress::At(position) = watch.point.progress
            && !position.is_zero()
        {
            self.save_resume(
                bvid,
                ResumePoint {
                    cid: watch.point.cid,
                    part: watch.part,
                    position,
                },
            )?;
        }
        Ok(())
    }
    fn save_season_entry(
        &self,
        _bvid: &Bvid,
        _cid: NonZeroU64,
        _entry: SeasonEntry,
    ) -> HistoryResult<()> {
        Ok(())
    }
    fn season_activity(
        &self,
        _identity: Identity,
        _seasons: &[NonZeroU64],
    ) -> HistoryResult<Vec<(PgcWatch, NonZeroU32)>> {
        Ok(Vec::new())
    }
    fn save_metadata(&self, _detail: &VideoDetail, _part: NonZeroU32) -> HistoryResult<()> {
        Ok(())
    }
    fn guest_history(&self, _keyword: &str, _before: Option<NonZeroU64>) -> HistoryResult<ListPage> {
        Ok(ListPage {
            items: Vec::new(),
            next: None,
            categories: None,
        })
    }
    fn delete_guest_history(&self, _keys: Option<&[HistoryKey]>) -> HistoryResult<()> {
        Ok(())
    }
    fn local_history(
        &self,
        _identity: Identity,
        _keyword: &str,
        _before: Option<NonZeroU64>,
    ) -> HistoryResult<ListPage> {
        Ok(ListPage {
            items: Vec::new(),
            next: None,
            categories: None,
        })
    }
    fn delete_local_history(
        &self,
        _identity: Identity,
        _keys: Option<&[HistoryKey]>,
    ) -> HistoryResult<()> {
        Ok(())
    }
    fn playback_settings(&self) -> HistoryResult<PlaybackSettings> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.playback_settings)
    }
    fn set_playback_settings(&self, settings: PlaybackSettings) -> HistoryResult<()> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.playback_settings = settings;
        Ok(())
    }
    fn resume(&self, _identity: Identity, bvid: &Bvid) -> HistoryResult<Option<(i64, ResumePoint)>> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = (media_core::time::unix_ms() / 1000.0) as i64;
        Ok(guard.resumes.get(bvid).copied().map(|pt| (now, pt)))
    }
    fn playback_activity(
        &self,
        _identity: Identity,
        _bvids: &[Bvid],
    ) -> HistoryResult<HashMap<Bvid, Vec<PlaybackActivity>>> {
        Ok(HashMap::new())
    }
    fn save_resume(&self, bvid: &Bvid, point: ResumePoint) -> HistoryResult<()> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.resumes.insert(bvid.clone(), point);
        guard.persist();
        Ok(())
    }
    fn save_guest_completion(
        &self,
        bvid: &Bvid,
        _cid: NonZeroU64,
        _part: NonZeroU32,
    ) -> HistoryResult<()> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.resumes.remove(bvid);
        guard.persist();
        Ok(())
    }
    fn clear_resume(&self, bvid: &Bvid, _cid: NonZeroU64) -> HistoryResult<()> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.resumes.remove(bvid);
        guard.persist();
        Ok(())
    }
    fn account_resume(&self, _uid: NonZeroU64, bvid: &Bvid) -> HistoryResult<AccountResume> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let local = guard.resumes.get(bvid).map(|pt| LocalWatch {
            point: WatchPoint {
                cid: pt.cid,
                progress: WatchProgress::At(pt.position),
            },
            part: pt.part,
        });
        Ok(AccountResume {
            local,
            last_synced: None,
        })
    }
    fn save_account_resume(
        &self,
        _uid: NonZeroU64,
        bvid: &Bvid,
        watch: LocalWatch,
    ) -> HistoryResult<()> {
        if let Some(pt) = watch.resume_point() {
            self.save_resume(bvid, pt)?;
        }
        Ok(())
    }
    fn save_synced_resume(
        &self,
        _uid: NonZeroU64,
        _bvid: &Bvid,
        _point: WatchPoint,
    ) -> HistoryResult<()> {
        Ok(())
    }
}

impl WatchedHistory for LiveHistory {
    fn watched_coverage(&self, _key: &WatchedKey) -> HistoryResult<WatchedCoverage> {
        Ok(WatchedCoverage {
            revision: WatchedRevision(0),
            intervals: WatchedIntervals::default(),
        })
    }
    fn merge_watched_coverage(
        &self,
        _key: &WatchedKey,
        _revision: WatchedRevision,
        _intervals: &WatchedIntervals,
    ) -> HistoryResult<WatchedSave> {
        Ok(WatchedSave::Saved)
    }
    fn clear_watched_coverage(&self) -> HistoryResult<()> {
        Ok(())
    }
}

impl SearchRecords for LiveHistory {
    fn search_history(&self, limit: u32) -> HistoryResult<Vec<String>> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .search_history
            .iter()
            .take(usize::try_from(limit).unwrap_or(20))
            .cloned()
            .collect())
    }
    fn record_search(&self, term: &str) -> HistoryResult<()> {
        let t = term.trim();
        if t.is_empty() {
            return Ok(());
        }
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if guard.search_recording {
            guard.search_history.retain(|x| x != t);
            guard.search_history.insert(0, t.to_owned());
            guard.search_history.truncate(40);
            guard.persist();
        }
        Ok(())
    }
    fn remove_search(&self, term: &str) -> HistoryResult<()> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.search_history.retain(|x| x != term);
        guard.persist();
        Ok(())
    }
    fn clear_search_history(&self) -> HistoryResult<()> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.search_history.clear();
        guard.persist();
        Ok(())
    }
    fn search_recording_enabled(&self) -> HistoryResult<bool> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.search_recording)
    }
    fn set_search_recording_enabled(&self, enabled: bool) -> HistoryResult<()> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.search_recording = enabled;
        guard.persist();
        Ok(())
    }
    fn search_hint_visible(&self, _hint: SearchHint) -> HistoryResult<bool> {
        Ok(true)
    }
    fn set_search_hint_visible(&self, _hint: SearchHint, _visible: bool) -> HistoryResult<()> {
        Ok(())
    }
    fn search_blocked_users(&self) -> HistoryResult<Vec<NonZeroU64>> {
        Ok(Vec::new())
    }
    fn set_search_user_blocked(&self, _uid: NonZeroU64, _blocked: bool) -> HistoryResult<()> {
        Ok(())
    }
}

impl MessageHistory for LiveHistory {
    fn deleted_messages(
        &self,
        _account: NonZeroU64,
        _conversation: ConversationId,
    ) -> HistoryResult<HashSet<NonZeroU64>> {
        Ok(HashSet::new())
    }
    fn delete_message(
        &self,
        _account: NonZeroU64,
        _conversation: ConversationId,
        _key: NonZeroU64,
    ) -> HistoryResult<()> {
        Ok(())
    }
}

impl History for LiveHistory {}

struct LiveBackup;
impl BackupTransfer for LiveBackup {
    fn check(&self, prefs: &WebDavPrefs) -> Result<(), String> {
        prefs.directory_url().map(|_| ())
    }
    fn upload(&self, _prefs: &WebDavPrefs, _bytes: &[u8]) -> Result<(), String> {
        Err(String::from("浏览器实时模式请使用本地设置导出。"))
    }
    fn download(&self, _prefs: &WebDavPrefs) -> Result<Vec<u8>, String> {
        Err(String::from("浏览器实时模式请使用本地设置导入。"))
    }
}

#[derive(Default)]
struct EmptyQueue(Vec<Entry>);
impl QueueStore for EmptyQueue {
    fn entries(&self) -> &[Entry] {
        &self.0
    }
    fn enqueue(
        &mut self,
        _episodes: Vec<DownloadEpisode>,
        _options: app_core::offline::Options,
        _account: Identity,
        _root: &Path,
    ) -> Result<usize, String> {
        Ok(0)
    }
    fn replace(&mut self, _entry: Entry) -> Result<(), String> {
        Ok(())
    }
    fn update_entries(&mut self, _change: fn(&Entry) -> Option<Entry>) -> Result<(), String> {
        Ok(())
    }
    fn progress(&mut self, _key: &app_core::offline::Key, _progress: OfflineProgress) {}
    fn refresh_progress(&mut self, _key: &app_core::offline::Key) {}
    fn finish_removal(&mut self, _key: &app_core::offline::Key) -> Result<(), String> {
        Ok(())
    }
}

struct LiveOfflineFiles;
impl OfflineFiles for LiveOfflineFiles {
    fn open_queue(&self) -> Result<Box<dyn QueueStore>, String> {
        Ok(Box::new(EmptyQueue::default()))
    }
    fn default_path(&self) -> Result<std::path::PathBuf, String> {
        Ok(std::path::PathBuf::from("/web-offline"))
    }
    fn prepare_directory(&self, path: &Path) -> std::io::Result<std::path::PathBuf> {
        Ok(path.to_path_buf())
    }
    fn cover(&self, _entry: &Entry) -> Option<std::path::PathBuf> {
        None
    }
    fn metadata(&self, _entry: &Entry) -> std::io::Result<Metadata> {
        Ok(Metadata::default())
    }
    fn media(&self, _entry: &Entry) -> std::io::Result<LocalMedia> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "浏览器端不支持离线文件缓存",
        ))
    }
    fn danmaku(&self, _entry: &Entry) -> std::io::Result<Vec<u8>> {
        Ok(Vec::new())
    }
    fn media_availability(&self, _entry: &Entry) -> MediaAvailability {
        MediaAvailability::Incomplete
    }
    fn download(
        &self,
        _remote: &dyn OfflineDownloads,
        _entry: &Entry,
        _fetch: FetchContext<'_>,
        _bandwidth: &DownloadBandwidth,
        _cancelled: &std::sync::atomic::AtomicBool,
        _report: &mut dyn FnMut(OfflineProgress),
    ) -> Result<u64, String> {
        Err(String::from("浏览器端不支持离线下载"))
    }
    fn refresh(
        &self,
        _remote: &dyn OfflineDownloads,
        _entry: &Entry,
        _kind: UpdateKind,
        _fetch: FetchContext<'_>,
    ) -> Result<RefreshChange, String> {
        Ok(RefreshChange::Metadata)
    }
}

#[derive(Default)]
struct LiveSnapshots {
    rev: AtomicU64,
}
impl SnapshotStore for LiveSnapshots {
    fn read(
        &self,
        _scope: SnapshotScope,
        _key: &str,
        _schema_version: u32,
        _policy: SnapshotPolicy,
    ) -> SnapshotLookup<Vec<u8>> {
        SnapshotLookup::Miss
    }
    fn write(
        &self,
        _scope: SnapshotScope,
        _key: &str,
        _schema_version: u32,
        _bytes: &[u8],
        _max_stale: Duration,
    ) -> SnapshotWrite {
        SnapshotWrite::Skipped
    }
    fn remove_entry(&self, _scope: SnapshotScope, _key: &str) {}
    fn remove_account(&self, _uid: NonZeroU64) {}
    fn clear(&self) {
        self.rev.fetch_add(1, Ordering::Relaxed);
    }
    fn stats(&self) -> SnapshotStats {
        SnapshotStats::default()
    }
    fn set_persist_enabled(&self, _enabled: bool) {}
    fn revision(&self) -> u64 {
        self.rev.load(Ordering::Relaxed)
    }
}

struct LiveRemote {
    api_base: String,
    media_base: String,
    image_cache: Arc<Mutex<ImageCache>>,
    cache_generation: Arc<AtomicU64>,
}

impl LiveRemote {
    fn fetch_media_bytes(&self, raw_url: &str) -> Result<Arc<[u8]>, RequestError> {
        let key = raw_url.trim().to_owned();
        if key.is_empty() {
            return Err(RequestError::InvalidResponse(String::from("图片地址为空。")));
        }
        if let Some(hit) = self
            .image_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
        {
            return Ok(hit);
        }
        let proxy_path = if let Some(rest) = key.strip_prefix(&self.media_base) {
            rest.to_owned()
        } else if let Some(parsed) = normalize_https_url(&key)
            && let Some(host) = parsed.host_str()
        {
            let mut p = format!("/{host}{}", parsed.path());
            if let Some(q) = parsed.query() {
                p.push('?');
                p.push_str(q);
            }
            p
        } else {
            return Err(RequestError::InvalidResponse(String::from("无效的图片地址。")));
        };
        let reply = call_bili_proxy_opts(
            &self.api_base,
            "media",
            "GET",
            &proxy_path,
            None,
            None,
            false,
            false,
            true,
            None,
        )?;
        let raw = BASE64
            .decode(reply.body.trim())
            .map_err(|_| RequestError::InvalidResponse(String::from("图片数据解码失败。")))?;
        let arc: Arc<[u8]> = Arc::from(raw);
        self.image_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, arc.clone());
        Ok(arc)
    }

    fn parse_video_card(&self, item: &Value) -> Option<Card> {
        let bvid_str = item.get("bvid").and_then(Value::as_str).unwrap_or("");
        let aid_num = item
            .get("aid")
            .or_else(|| item.get("id"))
            .and_then(parse_u64_field);
        let bvid = Bvid::parse(bvid_str)
            .or_else(|| aid_num.and_then(NonZeroU64::new).and_then(Bvid::from_aid))?;
        let title = strip_html_tags(item.get("title").and_then(Value::as_str)?);
        let pic = item
            .get("pic")
            .or_else(|| item.get("cover"))
            .and_then(Value::as_str)
            .and_then(|u| proxy_image_url(&self.media_base, u));
        let owner_obj = item.get("owner").or_else(|| item.get("author"));
        let owner = owner_obj
            .and_then(|o| o.get("name").and_then(Value::as_str).or_else(|| o.as_str()))
            .unwrap_or("UP主")
            .to_owned();
        let owner_id = owner_obj
            .and_then(|o| o.get("mid"))
            .or_else(|| item.get("mid"))
            .and_then(parse_u64_field)
            .and_then(NonZeroU64::new);
        let duration = item
            .get("duration")
            .and_then(|d| d.as_u64().or_else(|| d.as_str().and_then(parse_duration_text)));
        let stat = item.get("stat");
        let views = stat
            .and_then(|s| s.get("view"))
            .or_else(|| item.get("play"))
            .and_then(parse_u64_field);
        let danmaku = stat
            .and_then(|s| s.get("danmaku"))
            .or_else(|| item.get("video_review"))
            .and_then(parse_u64_field);
        let likes = stat.and_then(|s| s.get("like")).and_then(parse_u64_field);
        let published = item.get("pubdate").and_then(Value::as_i64);
        let reason = item
            .get("rcmd_reason")
            .and_then(|r| {
                r.get("content")
                    .and_then(Value::as_str)
                    .or_else(|| r.as_str())
            })
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        Some(Card {
            target: CardTarget::Video(VideoId::Bv(bvid)),
            title,
            cover: pic,
            owner,
            owner_id,
            aid: aid_num.and_then(NonZeroU64::new),
            cid: item
                .get("cid")
                .and_then(parse_u64_field)
                .and_then(NonZeroU64::new),
            duration,
            views,
            danmaku,
            likes,
            published,
            categories: Vec::new(),
            reason,
            badge: None,
            followed: false,
            app_feedback: None,
        })
    }

    fn parse_folder(&self, raw: &Value) -> Option<Folder> {
        let id = raw
            .get("id")
            .and_then(parse_u64_field)
            .and_then(NonZeroU64::new)?;
        let attr = raw.get("attr").and_then(Value::as_u64).unwrap_or(0);
        Some(Folder {
            id,
            owner: raw
                .get("mid")
                .and_then(parse_u64_field)
                .and_then(NonZeroU64::new),
            title: raw
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("收藏夹")
                .to_owned(),
            intro: raw
                .get("intro")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            cover: raw
                .get("cover")
                .and_then(Value::as_str)
                .and_then(|u| proxy_image_url(&self.media_base, u)),
            media_count: raw.get("media_count").and_then(Value::as_u64).unwrap_or(0),
            contains_video: raw.get("fav_state").and_then(Value::as_u64) == Some(1),
            subscribed: None,
            default_folder: (attr & 2) == 0,
            public: (attr & 1) == 0,
        })
    }

    fn parse_favorite_resource(&self, raw: &Value) -> Option<FavoriteResource> {
        let id_num = raw.get("id").and_then(parse_u64_field).and_then(NonZeroU64::new);
        let type_code = raw.get("type").and_then(Value::as_u64).unwrap_or(2);
        let kind = match type_code {
            2 => ResourceKind::Video,
            12 => ResourceKind::Audio,
            24 => ResourceKind::Episode,
            other => ResourceKind::Other(u32::try_from(other).unwrap_or(2)),
        };
        let bvid = raw
            .get("bvid")
            .or_else(|| raw.get("bv_id"))
            .and_then(Value::as_str)
            .and_then(Bvid::parse);
        let target = bvid.map(|b| {
            LinkTarget::Video(VideoLink {
                id: VideoId::Bv(b),
                part: None,
                start: None,
            })
        });
        Some(FavoriteResource {
            owner_id: raw
                .get("upper")
                .and_then(|u| u.get("mid"))
                .and_then(parse_u64_field)
                .and_then(NonZeroU64::new),
            id: id_num.map(|id| ResourceId { id, kind }),
            title: raw
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("已失效视频")
                .to_owned(),
            subtitle: raw
                .get("upper")
                .and_then(|u| u.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            cover: raw
                .get("cover")
                .and_then(Value::as_str)
                .and_then(|u| proxy_image_url(&self.media_base, u)),
            target,
            duration: raw
                .get("duration")
                .and_then(Value::as_u64)
                .map(Duration::from_secs),
            added_at: raw
                .get("fav_time")
                .or_else(|| raw.get("pubtime"))
                .and_then(Value::as_i64)
                .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0)),
            views: raw
                .get("cnt_info")
                .and_then(|c| c.get("play"))
                .and_then(Value::as_u64),
        })
    }

    fn parse_pgc_card(&self, raw: &Value) -> Option<PgcCard> {
        let sid = raw
            .get("season_id")
            .and_then(parse_u64_field)
            .and_then(NonZeroU64::new)?;
        Some(PgcCard {
            target: SeasonLink::Season(sid),
            season_id: Some(sid),
            title: raw.get("title")?.as_str()?.to_owned(),
            cover: raw
                .get("cover")
                .and_then(Value::as_str)
                .and_then(|u| proxy_image_url(&self.media_base, u)),
            badge: raw
                .get("badge")
                .and_then(Value::as_str)
                .filter(|b| !b.is_empty())
                .map(str::to_owned),
            details: raw
                .get("index_show")
                .or_else(|| raw.get("new_ep").and_then(|n| n.get("index_show")))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .into_iter()
                .map(str::to_owned)
                .collect(),
        })
    }

    fn parse_comment_item(&self, item: &Value) -> Option<Comment> {
        let id = NonZeroU64::new(item.get("rpid")?.as_u64()?)?;
        let root = item
            .get("root")
            .and_then(Value::as_u64)
            .and_then(NonZeroU64::new);
        let parent = item
            .get("parent")
            .and_then(Value::as_u64)
            .and_then(NonZeroU64::new);
        let member = item.get("member");
        let author = CommentAuthor {
            id: member
                .and_then(|m| m.get("mid"))
                .and_then(parse_u64_field)
                .and_then(NonZeroU64::new),
            name: member
                .and_then(|m| m.get("uname"))
                .and_then(Value::as_str)
                .unwrap_or("用户")
                .to_owned(),
            avatar: member
                .and_then(|m| m.get("avatar"))
                .and_then(Value::as_str)
                .and_then(|u| proxy_image_url(&self.media_base, u)),
            level: member
                .and_then(|m| m.get("level_info"))
                .and_then(|l| l.get("current_level"))
                .and_then(Value::as_u64)
                .map(|lvl| UserLevel::new(u8::try_from(lvl).unwrap_or(1), false)),
            vip: member
                .and_then(|m| m.get("vip"))
                .and_then(|v| v.get("vipStatus"))
                .and_then(Value::as_u64)
                == Some(1),
            verified: false,
            medal: None,
        };
        let content = item.get("content");
        let message = content
            .and_then(|c| c.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let mut emotes = BTreeMap::new();
        if let Some(map) = content
            .and_then(|c| c.get("emote"))
            .and_then(Value::as_object)
        {
            for (token, info) in map {
                if let Some(url) = info
                    .get("url")
                    .and_then(Value::as_str)
                    .and_then(|u| proxy_image_url(&self.media_base, u))
                {
                    let size = if info.get("meta").and_then(|m| m.get("size")).and_then(Value::as_u64)
                        == Some(2)
                    {
                        EmoteSize::Large
                    } else {
                        EmoteSize::Small
                    };
                    emotes.insert(
                        token.clone(),
                        Emote {
                            token: token.clone(),
                            url,
                            label: token.clone(),
                            size,
                        },
                    );
                }
            }
        }
        let pictures = content
            .and_then(|c| c.get("pictures"))
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|p| {
                        let url = p
                            .get("img_src")
                            .and_then(Value::as_str)
                            .and_then(|u| proxy_image_url(&self.media_base, u))?;
                        let w = p
                            .get("img_width")
                            .and_then(Value::as_u64)
                            .and_then(|n| u32::try_from(n).ok());
                        let h = p
                            .get("img_height")
                            .and_then(Value::as_u64)
                            .and_then(|n| u32::try_from(n).ok());
                        Some(Picture {
                            url,
                            width: w.unwrap_or(0),
                            height: h.unwrap_or(0),
                            motion: None,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let previews = item
            .get("replies")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|r| {
                        let rid = NonZeroU64::new(r.get("rpid")?.as_u64()?)?;
                        let rmem = r.get("member");
                        Some(ReplyPreview {
                            id: rid,
                            author_id: rmem
                                .and_then(|m| m.get("mid"))
                                .and_then(parse_u64_field)
                                .and_then(NonZeroU64::new),
                            author: rmem
                                .and_then(|m| m.get("uname"))
                                .and_then(Value::as_str)
                                .unwrap_or("用户")
                                .to_owned(),
                            message: r
                                .get("content")
                                .and_then(|c| c.get("message"))
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            likes: r.get("like").and_then(Value::as_u64).unwrap_or(0),
                            emotes: BTreeMap::new(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Some(Comment {
            id,
            root,
            parent,
            author,
            message,
            posted_at: item.get("ctime").and_then(Value::as_u64).unwrap_or(0),
            ip_location: item
                .get("reply_control")
                .and_then(|rc| rc.get("location"))
                .and_then(Value::as_str)
                .map(|s| s.trim_start_matches("IP属地：").to_owned()),
            likes: item.get("like").and_then(Value::as_u64).unwrap_or(0),
            vote: if item.get("action").and_then(Value::as_u64) == Some(1) {
                CommentVote::Like
            } else {
                CommentVote::None
            },
            reply_count: item.get("rcount").and_then(Value::as_u64).unwrap_or(0),
            previews,
            pictures,
            emotes,
            mentions: BTreeMap::new(),
            links: BTreeMap::new(),
            folded: false,
            pin: None,
            author_liked: item
                .get("up_action")
                .and_then(|u| u.get("like"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            author_replied: item
                .get("up_action")
                .and_then(|u| u.get("reply"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            commercial: false,
        })
    }
}

impl Remote for LiveRemote {
    fn set_network(&self, _prefs: &NetworkPrefs) {}
    fn configure_guest(&mut self, _repositories: Arc<dyn Repositories>) {}
}

impl Assets for LiveRemote {
    fn cover(&self, url: &str) -> Result<Arc<[u8]>, RequestError> {
        self.fetch_media_bytes(url)
    }
    fn sized_cover(&self, url: &str, _size: CoverSize) -> Result<Arc<[u8]>, RequestError> {
        self.fetch_media_bytes(url)
    }
    fn width_cover(&self, url: &str, _width: NonZeroU16) -> Result<Arc<[u8]>, RequestError> {
        self.fetch_media_bytes(url)
    }
    fn original_cover(&self, url: &str) -> Result<Arc<[u8]>, RequestError> {
        self.fetch_media_bytes(url)
    }
    fn write_live_photo(&self, _url: &Url, _output: &mut dyn Write) -> Result<(), RequestError> {
        Err(unsupported("导出实况照片"))
    }
}

impl Catalog for LiveRemote {
    fn detail_for_playback(
        &self,
        id: &VideoId,
        cookie: Option<&HeaderValue>,
        _authenticated: bool,
    ) -> Result<VideoDetail, RequestError> {
        let query = match id {
            VideoId::Bv(bvid) => format!("/x/web-interface/view?bvid={bvid}"),
            VideoId::Av(aid) => format!("/x/web-interface/view?aid={aid}"),
        };
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &query, cookie, None, false)?;
        let bvid = data
            .get("bvid")
            .and_then(Value::as_str)
            .and_then(Bvid::parse)
            .or_else(|| id.bvid().map(|b| b.into_owned()))
            .ok_or_else(|| RequestError::InvalidResponse(String::from("缺少视频 BVID。")))?;
        let aid = data
            .get("aid")
            .and_then(Value::as_u64)
            .and_then(NonZeroU64::new);
        let owner_obj = data.get("owner");
        let owner = owner_obj
            .and_then(|o| o.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("UP主")
            .to_owned();
        let owner_id = owner_obj
            .and_then(|o| o.get("mid"))
            .and_then(Value::as_u64)
            .and_then(NonZeroU64::new);
        let owner_avatar = owner_obj
            .and_then(|o| o.get("face"))
            .and_then(Value::as_str)
            .and_then(|u| proxy_image_url(&self.media_base, u));
        let stat = data.get("stat");
        let stats = stat.map(|s| VideoStats {
            views: s.get("view").and_then(Value::as_u64),
            danmaku: s.get("danmaku").and_then(Value::as_u64),
            replies: s.get("reply").and_then(Value::as_u64),
            favorites: s.get("favorite").and_then(Value::as_u64),
            coins: s.get("coin").and_then(Value::as_u64),
            shares: s.get("share").and_then(Value::as_u64),
            likes: s.get("like").and_then(Value::as_u64),
        });
        let staff = data
            .get("staff")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|s| {
                        Some(Staff {
                            mid: s
                                .get("mid")
                                .and_then(Value::as_u64)
                                .and_then(NonZeroU64::new),
                            name: s.get("name")?.as_str()?.to_owned(),
                            role: s
                                .get("title")
                                .and_then(Value::as_str)
                                .unwrap_or("成员")
                                .to_owned(),
                        })
                    })
                    .collect()
            })
            .filter(|v: &Vec<Staff>| !v.is_empty())
            .unwrap_or_else(|| {
                vec![Staff {
                    mid: owner_id,
                    name: owner.clone(),
                    role: String::from("UP主"),
                }]
            });
        let mut parts: Vec<VideoPart> = data
            .get("pages")
            .and_then(Value::as_array)
            .map(|pages| {
                pages
                    .iter()
                    .filter_map(|p| {
                        Some(VideoPart {
                            number: NonZeroU32::new(u32::try_from(p.get("page")?.as_u64()?).ok()?)?,
                            cid: NonZeroU64::new(p.get("cid")?.as_u64()?)?,
                            title: p
                                .get("part")
                                .and_then(Value::as_str)
                                .unwrap_or("正片")
                                .to_owned(),
                            duration: p
                                .get("duration")
                                .and_then(Value::as_u64)
                                .map(Duration::from_secs),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        if parts.is_empty()
            && let Some(cid) = data
                .get("cid")
                .and_then(Value::as_u64)
                .and_then(NonZeroU64::new)
        {
            parts.push(VideoPart {
                number: nz32(1),
                cid,
                title: String::from("正片"),
                duration: data
                    .get("duration")
                    .and_then(Value::as_u64)
                    .map(Duration::from_secs),
            });
        }
        Ok(VideoDetail {
            supporter: Default::default(),
            bvid,
            aid,
            title: data
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("视频详情")
                .to_owned(),
            owner,
            owner_id,
            owner_avatar,
            published_at: data.get("pubdate").and_then(Value::as_u64),
            stats,
            staff,
            warning: None,
            description: data
                .get("desc")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            cover: data
                .get("pic")
                .and_then(Value::as_str)
                .and_then(|u| proxy_image_url(&self.media_base, u)),
            collection: None,
            interactive: data
                .get("rights")
                .and_then(|r| r.get("is_stein_gate"))
                .and_then(Value::as_u64)
                == Some(1),
            redirected_episode: data
                .get("redirect_url")
                .and_then(Value::as_str)
                .and_then(|u| u.split("/ep").nth(1))
                .and_then(|rest| rest.split(['/', '?', '#']).next())
                .and_then(|num| num.parse::<u64>().ok())
                .and_then(NonZeroU64::new),
            parts,
            playback: Ok(()),
        })
    }

    fn cache_stats(&self) -> CacheStats {
        let guard = self.image_cache.lock().unwrap_or_else(|e| e.into_inner());
        CacheStats {
            image_bytes: guard.total_bytes,
            network_bytes: 0,
            memory_bytes: guard.total_bytes,
            disk_bytes: 0,
            max_bytes: guard.max_bytes,
        }
    }
    fn cache_generation(&self) -> u64 {
        self.cache_generation.load(Ordering::Relaxed)
    }
    fn clear_cache(&self) {
        self.image_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.cache_generation.fetch_add(1, Ordering::Relaxed);
    }
    fn release_disk_backed_cache(&self) {}
    fn set_cache_max_bytes(&self, max_bytes: u64) {
        self.image_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .max_bytes = max_bytes.max(1024 * 1024);
    }
    fn set_persist_enabled(&self, _enabled: bool) {}
    fn user_agent(&self) -> &'static str {
        "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/136.0.0.0 Safari/537.36"
    }
}

impl Feeds for LiveRemote {
    fn recommendations(
        &self,
        _source: FeedSource,
        request: PageRequest,
        cookie: Option<&HeaderValue>,
        _access_key: Option<&str>,
        _buvid: Option<&Buvid>,
    ) -> Result<FeedCardsPage, RequestError> {
        let fresh_idx = match request {
            PageRequest::Initial => 1,
            PageRequest::Refresh(n) | PageRequest::More(n) => n.saturating_add(1),
        };
        let path = format!(
            "/x/web-interface/wbi/index/top/feed/rcmd?ps=20&fresh_type=4&fresh_idx={fresh_idx}&fresh_idx_1h={fresh_idx}"
        );
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, true)?;
        let cards = data
            .get("item")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| self.parse_video_card(v))
                    .collect()
            })
            .unwrap_or_default();
        Ok(FeedCardsPage {
            cards,
            next: Some(fresh_idx),
        })
    }

    fn popular_page(
        &self,
        page: u32,
        cookie: Option<&HeaderValue>,
    ) -> Result<FeedCardsPage, RequestError> {
        let pn = page.max(1);
        let path = format!("/x/web-interface/popular?ps=20&pn={pn}");
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        let cards = data
            .get("list")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| self.parse_video_card(v))
                    .collect()
            })
            .unwrap_or_default();
        let no_more = data
            .get("no_more")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(FeedCardsPage {
            cards,
            next: (!no_more).then_some(pn + 1),
        })
    }

    fn classics(
        &self,
        page: u32,
        cookie: Option<&HeaderValue>,
    ) -> Result<FeedCardsPage, RequestError> {
        let pn = page.max(1);
        let path = format!("/x/web-interface/popular/precious?page_size=20&page={pn}");
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        let cards: Vec<Card> = data
            .get("list")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| self.parse_video_card(v))
                    .collect()
            })
            .unwrap_or_default();
        let has_next = !cards.is_empty() && pn < 5;
        Ok(FeedCardsPage {
            cards,
            next: has_next.then_some(pn + 1),
        })
    }

    fn ranking_cards(
        &self,
        category: RankCategory,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<Card>, RequestError> {
        let (rid, kind) = match category {
            RankCategory::All => (0, "all"),
            RankCategory::Douga => (1, "all"),
            RankCategory::Music => (3, "all"),
            RankCategory::Dance => (129, "all"),
            RankCategory::Game => (4, "all"),
            RankCategory::Knowledge => (36, "all"),
            RankCategory::Tech => (188, "all"),
            RankCategory::Sports => (234, "all"),
            RankCategory::Car => (223, "all"),
            RankCategory::Food => (211, "all"),
            RankCategory::Animal => (217, "all"),
            RankCategory::Kichiku => (119, "all"),
            RankCategory::Fashion => (155, "all"),
            RankCategory::Ent => (5, "all"),
            RankCategory::Cinephile => (181, "all"),
            RankCategory::Guochuang => (168, "all"),
            RankCategory::Anime => (1, "rookie"),
            RankCategory::Documentary => (177, "all"),
            RankCategory::Movie => (23, "all"),
            RankCategory::Tv => (11, "all"),
            RankCategory::Variety => (155, "all"),
        };
        let path = format!("/x/web-interface/ranking/v2?rid={rid}&type={kind}");
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, true)?;
        Ok(data
            .get("list")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| self.parse_video_card(v))
                    .collect()
            })
            .unwrap_or_default())
    }

    fn weekly_issues(&self, cookie: Option<&HeaderValue>) -> Result<Vec<WeeklyIssue>, RequestError> {
        let (data, _) = call_bili_json(
            &self.api_base,
            "api",
            "GET",
            "/x/web-interface/popular/series/list",
            cookie,
            None,
            false,
        )?;
        Ok(data
            .get("list")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|row| {
                        let number = u32::try_from(row.get("number")?.as_u64()?).ok()?;
                        let name = row.get("name")?.as_str()?.to_owned();
                        let subject = row
                            .get("subject")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        let dates = row
                            .get("name")
                            .and_then(Value::as_str)
                            .and_then(|_| {
                                let start = NaiveDate::from_ymd_opt(2024, 1, 1)?;
                                Some(WeeklyIssueDates { start, end: start })
                            });
                        Some(WeeklyIssue {
                            number,
                            name,
                            subject,
                            dates,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    fn weekly(&self, number: u32, cookie: Option<&HeaderValue>) -> Result<Vec<Card>, RequestError> {
        let path = format!("/x/web-interface/popular/series/one?number={number}");
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        Ok(data
            .get("list")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| self.parse_video_card(v))
                    .collect()
            })
            .unwrap_or_default())
    }

    fn related_cards(
        &self,
        bvid: &Bvid,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<Card>, RequestError> {
        let path = format!("/x/web-interface/archive/related?bvid={bvid}");
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        Ok(data
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| self.parse_video_card(v))
                    .collect()
            })
            .unwrap_or_default())
    }
}

impl FeedActions for LiveRemote {
    fn app_feedback(
        &self,
        _access_key: &str,
        _feedback: &AppFeedback,
        _reason: &FeedbackReason,
        _undo: bool,
    ) -> Result<(), RequestError> {
        Err(unsupported("推荐反馈上报"))
    }
    fn web_dislike(
        &self,
        _access_key: &str,
        _aid: NonZeroU64,
        _undo: bool,
    ) -> Result<(), RequestError> {
        Err(unsupported("点踩推荐反馈"))
    }
    fn watch_later(
        &self,
        cookie: &HeaderValue,
        csrf: &str,
        id: &VideoId,
    ) -> Result<(), RequestError> {
        let body = match id {
            VideoId::Bv(bvid) => format!("bvid={bvid}&csrf={csrf}"),
            VideoId::Av(aid) => format!("aid={aid}&csrf={csrf}"),
        };
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            "/x/v2/history/toview/add",
            Some(cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }
    fn block_creator(
        &self,
        cookie: &HeaderValue,
        csrf: &str,
        uid: NonZeroU64,
    ) -> Result<(), RequestError> {
        let body = format!("fid={uid}&act=5&re_src=11&csrf={csrf}");
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            "/x/relation/modify",
            Some(cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }
    fn blocked_creators(&self, cookie: &HeaderValue) -> Result<HashSet<NonZeroU64>, RequestError> {
        let (data, _) = call_bili_json(
            &self.api_base,
            "api",
            "GET",
            "/x/relation/blacks?pn=1&ps=50",
            Some(cookie),
            None,
            false,
        )?;
        Ok(data
            .get("list")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|u| {
                        u.get("mid")
                            .and_then(parse_u64_field)
                            .and_then(NonZeroU64::new)
                    })
                    .collect()
            })
            .unwrap_or_default())
    }
}

impl Search for LiveRemote {
    fn search(
        &self,
        keyword: &str,
        category: SearchCategory,
        filters: SearchFilters,
        page: NonZeroU32,
        cookie: Option<&HeaderValue>,
    ) -> Result<SearchPage, RequestError> {
        let encoded_kw: String =
            url::form_urlencoded::byte_serialize(keyword.trim().as_bytes()).collect();
        let search_type = match category {
            SearchCategory::All => "video",
            SearchCategory::Bangumi => "media_bangumi",
            SearchCategory::Film => "media_ft",
            SearchCategory::Live => "live_room",
            SearchCategory::User => "bili_user",
            SearchCategory::Article => "article",
        };
        let mut path = format!(
            "/x/web-interface/wbi/search/type?search_type={search_type}&keyword={encoded_kw}&page={page}"
        );
        if let Some(order) = filters.order {
            let ord = match order {
                ContentSort::Views => "click",
                ContentSort::Published => "pubdate",
                ContentSort::Danmaku => "dm",
                ContentSort::Favorites => "stow",
                ContentSort::Comments => "scores",
                ContentSort::Likes => "click",
            };
            path.push_str(&format!("&order={ord}"));
        }
        if let Some(dur) = filters.duration {
            let code = match dur {
                VideoDuration::UnderTenMinutes => 1,
                VideoDuration::TenToThirtyMinutes => 2,
                VideoDuration::ThirtyToSixtyMinutes => 3,
                VideoDuration::OverSixtyMinutes => 4,
            };
            path.push_str(&format!("&duration={code}"));
        }
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, true)?;
        let rows = data.get("result").and_then(Value::as_array);
        let items: Vec<SearchItem> = rows
            .map(|arr| {
                arr.iter()
                    .filter_map(|row| match category {
                        SearchCategory::All => {
                            let card = self.parse_video_card(row)?;
                            let bvid = card.bvid()?;
                            Some(SearchItem {
                                target: LinkTarget::Video(VideoLink {
                                    id: VideoId::Bv(bvid),
                                    part: None,
                                    start: None,
                                }),
                                title: card.title,
                                kind: SearchKind::Video(SearchVideo {
                                    author: Some(card.owner),
                                    duration: card.duration.map(Duration::from_secs),
                                    views: card.views,
                                    published: card
                                        .published
                                        .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0)),
                                }),
                                cover: card.cover,
                                uid: card.owner_id,
                            })
                        }
                        SearchCategory::Bangumi | SearchCategory::Film => {
                            let sid = row
                                .get("season_id")
                                .and_then(parse_u64_field)
                                .and_then(NonZeroU64::new)?;
                            let kind_cat = if category == SearchCategory::Bangumi {
                                BrowseKind::Anime
                            } else {
                                BrowseKind::Film
                            };
                            Some(SearchItem {
                                target: LinkTarget::Page(
                                    Url::parse(&SeasonLink::Season(sid).address()).ok()?,
                                ),
                                title: strip_html_tags(row.get("title")?.as_str()?),
                                kind: SearchKind::Season(SearchSeason {
                                    category: kind_cat,
                                    kind: row
                                        .get("season_type_name")
                                        .and_then(Value::as_str)
                                        .map(str::to_owned),
                                    episodes: row
                                        .get("index_show")
                                        .and_then(Value::as_str)
                                        .map(str::to_owned),
                                    synopsis: row
                                        .get("desc")
                                        .and_then(Value::as_str)
                                        .map(str::to_owned),
                                    score: row
                                        .get("media_score")
                                        .and_then(|s| s.get("score"))
                                        .and_then(Value::as_f64),
                                    year: None,
                                }),
                                cover: row
                                    .get("cover")
                                    .and_then(Value::as_str)
                                    .and_then(|u| proxy_image_url(&self.media_base, u)),
                                uid: None,
                            })
                        }
                        SearchCategory::Live => {
                            let room = row
                                .get("roomid")
                                .and_then(parse_u64_field)
                                .and_then(NonZeroU64::new)?;
                            Some(SearchItem {
                                target: LinkTarget::Page(
                                    Url::parse(&format!("https://live.bilibili.com/{room}")).ok()?,
                                ),
                                title: strip_html_tags(row.get("title")?.as_str()?),
                                kind: SearchKind::Live(SearchLive {
                                    room,
                                    is_live: Some(
                                        row.get("live_status").and_then(Value::as_u64) == Some(1),
                                    ),
                                    viewers: row.get("online").and_then(Value::as_u64),
                                    author: row
                                        .get("uname")
                                        .and_then(Value::as_str)
                                        .map(str::to_owned),
                                    category: row
                                        .get("cate_name")
                                        .and_then(Value::as_str)
                                        .map(str::to_owned),
                                }),
                                cover: row
                                    .get("user_cover")
                                    .or_else(|| row.get("uface"))
                                    .and_then(Value::as_str)
                                    .and_then(|u| proxy_image_url(&self.media_base, u)),
                                uid: row
                                    .get("uid")
                                    .and_then(parse_u64_field)
                                    .and_then(NonZeroU64::new),
                            })
                        }
                        SearchCategory::User => {
                            let uid = row
                                .get("mid")
                                .and_then(parse_u64_field)
                                .and_then(NonZeroU64::new)?;
                            Some(SearchItem {
                                target: LinkTarget::Page(
                                    Url::parse(&format!("https://space.bilibili.com/{uid}")).ok()?,
                                ),
                                title: row.get("uname")?.as_str()?.to_owned(),
                                kind: SearchKind::User(SearchUser {
                                    followers: row.get("fans").and_then(Value::as_u64),
                                    videos: row.get("videos").and_then(Value::as_u64),
                                    bio: row
                                        .get("usign")
                                        .and_then(Value::as_str)
                                        .map(str::to_owned),
                                }),
                                cover: row
                                    .get("upic")
                                    .and_then(Value::as_str)
                                    .and_then(|u| proxy_image_url(&self.media_base, u)),
                                uid: Some(uid),
                            })
                        }
                        SearchCategory::Article => {
                            let id = row
                                .get("id")
                                .and_then(parse_u64_field)
                                .and_then(NonZeroU64::new)?;
                            Some(SearchItem {
                                target: LinkTarget::Page(ArticleSource::Read(id).url()),
                                title: strip_html_tags(row.get("title")?.as_str()?),
                                kind: SearchKind::Article {
                                    subtitle: row
                                        .get("desc")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_owned(),
                                },
                                cover: row
                                    .get("image_urls")
                                    .and_then(Value::as_array)
                                    .and_then(|a| a.first())
                                    .and_then(Value::as_str)
                                    .and_then(|u| proxy_image_url(&self.media_base, u)),
                                uid: row
                                    .get("mid")
                                    .and_then(parse_u64_field)
                                    .and_then(NonZeroU64::new),
                            })
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let num_pages = data.get("numPages").and_then(Value::as_u64).unwrap_or(1);
        Ok(SearchPage {
            items,
            has_next: u64::from(page.get()) < num_pages,
        })
    }

    fn search_suggestions(
        &self,
        keyword: &str,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<String>, RequestError> {
        let encoded_kw: String =
            url::form_urlencoded::byte_serialize(keyword.trim().as_bytes()).collect();
        let path = format!("/main/suggest?term={encoded_kw}");
        let reply = call_bili_proxy(&self.api_base, "search", "GET", &path, cookie, None, false)?;
        let Ok(root) = serde_json::from_str::<Value>(&reply.body) else {
            return Ok(Vec::new());
        };
        Ok(root
            .get("result")
            .and_then(|r| r.get("tag"))
            .and_then(Value::as_array)
            .map(|tags| {
                tags.iter()
                    .filter_map(|t| t.get("value").and_then(Value::as_str).map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default())
    }

    fn search_hot(&self, cookie: Option<&HeaderValue>) -> Result<Vec<String>, RequestError> {
        let (data, _) = call_bili_json(
            &self.api_base,
            "api",
            "GET",
            "/x/web-interface/wbi/search/square?limit=10",
            cookie,
            None,
            true,
        )?;
        Ok(data
            .get("trending")
            .and_then(|t| t.get("list"))
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        item.get("keyword")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    fn search_discovery(&self, cookie: Option<&HeaderValue>) -> Result<Vec<String>, RequestError> {
        self.search_hot(cookie)
    }

    fn search_default(
        &self,
        cookie: Option<&HeaderValue>,
    ) -> Result<Option<SearchDefault>, RequestError> {
        if let Ok((data, _)) = call_bili_json(
            &self.api_base,
            "api",
            "GET",
            "/x/web-interface/wbi/search/default",
            cookie,
            None,
            true,
        ) && let Some(label) = data
            .get("show_name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            let name = data
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(label);
            return Ok(Some(SearchDefault {
                label: label.to_owned(),
                action: SearchDefaultAction::Search(name.to_owned()),
            }));
        }
        Ok(None)
    }
}

impl StreamsPort for LiveRemote {
    fn stream_catalog(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        episode: Option<PlaybackEpisode>,
        options: StreamOptions<'_>,
    ) -> Result<StreamCatalog, RequestError> {
        let (path, use_wbi) = match episode {
            Some(PlaybackEpisode::Bangumi(ep_id)) => (
                format!("/pgc/player/web/v2/playurl?ep_id={ep_id}&cid={cid}&qn=80&fnval=16&fourk=1"),
                false,
            ),
            _ => (
                format!("/x/player/wbi/playurl?bvid={bvid}&cid={cid}&qn=80&fnval=16&fourk=1"),
                true,
            ),
        };
        let (raw_data, _) =
            call_bili_json(&self.api_base, "api", "GET", &path, options.cookie, None, use_wbi)?;
        let data = raw_data.get("video_info").unwrap_or(&raw_data);
        let mut catalog = StreamCatalog {
            volume: None,
            video: Vec::new(),
            audio: Vec::new(),
            translations: Vec::new(),
            translation: AudioTranslation::Off,
            access: PlaybackAccess::Full,
            advertised_formats: Vec::new(),
            account_uid: None,
            pgc_segments: Vec::new(),
            resume_position: None,
            referer: String::from("https://www.bilibili.com/"),
        };

        if let Some(formats) = data.get("support_formats").and_then(Value::as_array) {
            for fmt in formats {
                if let Some(q) = fmt.get("quality").and_then(Value::as_u64)
                    && let Ok(q32) = u32::try_from(q)
                {
                    let label = fmt
                        .get("new_description")
                        .or_else(|| fmt.get("display_desc"))
                        .and_then(Value::as_str)
                        .unwrap_or("高清")
                        .to_owned();
                    catalog.advertised_formats.push(VideoFormat {
                        quality: q32,
                        label,
                        availability: QualityAvailability::Playable,
                    });
                }
            }
        }

        if let Some(dash) = data.get("dash") {
            if let Some(audios) = dash.get("audio").and_then(Value::as_array) {
                for a in audios {
                    let q = a
                        .get("id")
                        .and_then(Value::as_u64)
                        .and_then(|v| u32::try_from(v).ok())
                        .unwrap_or(AudioQuality::Kbps132.code());
                    let url_str = a
                        .get("baseUrl")
                        .or_else(|| a.get("base_url"))
                        .and_then(Value::as_str)
                        .and_then(|u| proxy_media_url(&self.media_base, u));
                    if let Some(proxied) = url_str {
                        catalog.audio.push(AudioTrack {
                            key: None,
                            quality: q,
                            label: AudioQuality::from_code(q).map_or_else(
                                || String::from("标准音质"),
                                |aq| String::from(aq.label()),
                            ),
                            bitrate_bps: a
                                .get("bandwidth")
                                .and_then(Value::as_u64)
                                .and_then(NonZeroU64::new),
                            urls: vec![proxied],
                        });
                    }
                }
            }
            if let Some(videos) = dash.get("video").and_then(Value::as_array) {
                for v in videos {
                    let q = v
                        .get("id")
                        .and_then(Value::as_u64)
                        .and_then(|val| u32::try_from(val).ok())
                        .unwrap_or(VideoQuality::P720.code());
                    let codec_id = v.get("codecid").and_then(Value::as_u64).unwrap_or(7);
                    let codec = match codec_id {
                        12 => Some(Codec::Hevc),
                        13 => Some(Codec::Av1),
                        _ => Some(Codec::Avc),
                    };
                    let url_str = v
                        .get("baseUrl")
                        .or_else(|| v.get("base_url"))
                        .and_then(Value::as_str)
                        .and_then(|u| proxy_media_url(&self.media_base, u));
                    if let Some(proxied) = url_str {
                        let label = VideoQuality::from_code(q)
                            .map_or_else(|| format!("{q}P"), |vq| String::from(vq.label()));
                        catalog.add_video(
                            q,
                            label,
                            codec,
                            VideoSource {
                                manifest: VideoManifest {
                                    frame_rate: v
                                        .get("frameRate")
                                        .or_else(|| v.get("frame_rate"))
                                        .and_then(Value::as_str)
                                        .and_then(|s| s.parse().ok()),
                                    bitrate_bps: v
                                        .get("bandwidth")
                                        .and_then(Value::as_u64)
                                        .and_then(NonZeroU64::new),
                                },
                                segments: vec![vec![proxied]],
                                separate_audio: !catalog.audio.is_empty(),
                            },
                        );
                    }
                }
            }
        }

        if catalog.video.is_empty()
            && let Some(durl) = data.get("durl").and_then(Value::as_array)
            && let Some(first) = durl.first()
            && let Some(raw_url) = first.get("url").and_then(Value::as_str)
            && let Some(proxied) = proxy_media_url(&self.media_base, raw_url)
        {
            let q = data
                .get("quality")
                .and_then(Value::as_u64)
                .and_then(|val| u32::try_from(val).ok())
                .unwrap_or(VideoQuality::P720.code());
            catalog.add_video(
                q,
                VideoQuality::from_code(q)
                    .map_or_else(|| String::from("720P"), |vq| String::from(vq.label())),
                Some(Codec::Avc),
                VideoSource {
                    manifest: VideoManifest::default(),
                    segments: vec![vec![proxied]],
                    separate_audio: false,
                },
            );
        }

        if catalog.video.is_empty() {
            return Err(RequestError::Unavailable(String::from(
                "B 站未返回浏览器可直接播放的视频流。",
            )));
        }
        Ok(catalog)
    }

    fn probe_cdn(&self, _endpoint: &CdnEndpoint) -> Result<CdnMeasurement, RequestError> {
        Err(unsupported("浏览器内 CDN 节点直连测速"))
    }

    fn cdn_latency(&self, _endpoint: &CdnEndpoint) -> Result<Duration, RequestError> {
        Err(unsupported("浏览器内 CDN 延迟探测"))
    }

    fn live_room(
        &self,
        room: NonZeroU64,
        quality: Option<u32>,
        _audio_only: bool,
        cookie: Option<&HeaderValue>,
    ) -> Result<LiveRoom, RequestError> {
        let info_path = format!("/room/v1/Room/get_info?room_id={room}");
        let (info_data, _) =
            call_bili_json(&self.api_base, "live", "GET", &info_path, cookie, None, false)?;
        let real_room_id = info_data
            .get("room_id")
            .and_then(Value::as_u64)
            .and_then(NonZeroU64::new)
            .unwrap_or(room);
        let is_live = info_data.get("live_status").and_then(Value::as_u64) == Some(1);
        let qn = quality.unwrap_or(LiveQuality::Original.code());
        let stream = if is_live {
            let play_path = format!(
                "/xlive/web-room/v2/index/getRoomPlayInfo?room_id={real_room_id}&protocol=1&format=2&codec=0&qn={qn}&platform=h5"
            );
            call_bili_json(&self.api_base, "live", "GET", &play_path, cookie, None, false)
                .ok()
                .and_then(|(pdata, _)| {
                    let streams = pdata
                        .get("playurl_info")?
                        .get("playurl")?
                        .get("stream")?
                        .as_array()?;
                    let fmt = streams.first()?.get("format")?.as_array()?.first()?;
                    let codec_obj = fmt.get("codec")?.as_array()?.first()?;
                    let base_url = codec_obj.get("base_url")?.as_str()?;
                    let url_info = codec_obj.get("url_info")?.as_array()?.first()?;
                    let host = url_info.get("host")?.as_str()?;
                    let extra = url_info.get("extra").and_then(Value::as_str).unwrap_or("");
                    let full = format!("{host}{base_url}{extra}");
                    let proxied = proxy_media_url(&self.media_base, &full)?;
                    let media = Media {
                        audio_key: None,
                        volume: None,
                        referer: String::from("https://live.bilibili.com/"),
                        candidates: vec![MediaCandidate {
                            url: proxied,
                            audio: None,
                        }],
                    };
                    Some(
                        LiveStream::new(
                            qn,
                            vec![(
                                LiveQuality::Original.code(),
                                String::from(LiveQuality::Original.label()),
                            )],
                            media,
                        )
                        .with_metadata(vec![LiveSourceMetadata {
                            container: Some(LiveContainer::Fmp4),
                            codec: Some(Codec::Avc),
                        }]),
                    )
                })
        } else {
            None
        };

        Ok(LiveRoom {
            info: LiveRoomInfo {
                id: real_room_id,
                title: info_data
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("直播间")
                    .to_owned(),
                anchor: info_data
                    .get("uid")
                    .and_then(Value::as_u64)
                    .and_then(NonZeroU64::new),
                area: None,
                area_name: info_data
                    .get("area_name")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                popularity: info_data.get("online").and_then(Value::as_u64),
                cover: info_data
                    .get("user_cover")
                    .and_then(Value::as_str)
                    .and_then(|u| proxy_image_url(&self.media_base, u)),
            },
            stream,
        })
    }
}

impl Comments for LiveRemote {
    fn comment_content(
        &self,
        source: CommentSource,
        cookie: Option<&HeaderValue>,
    ) -> Result<CommentContent, RequestError> {
        match source {
            CommentSource::Episode(ep_id) => {
                let season = self.season(SeasonLink::Episode(ep_id), cookie)?;
                let episodes: Vec<(NonZeroU64, String)> = season
                    .sections
                    .iter()
                    .flat_map(|s| s.episodes.iter())
                    .filter_map(|e| Some((e.aid?, e.title.clone())))
                    .collect();
                let oid = season
                    .sections
                    .iter()
                    .flat_map(|s| s.episodes.iter())
                    .find(|e| e.id == ep_id)
                    .and_then(|e| e.aid)
                    .or_else(|| episodes.first().map(|(aid, _)| *aid))
                    .ok_or_else(|| RequestError::Unavailable(String::from("无法获取剧集评论区。")))?;
                Ok(CommentContent {
                    subject: Subject {
                        kind: SubjectKind::Video,
                        oid,
                    },
                    title: season.title,
                    owner: None,
                    description: season.description,
                    episodes,
                    emotes: BTreeMap::new(),
                })
            }
            CommentSource::Season(sid) => {
                let season = self.season(SeasonLink::Season(sid), cookie)?;
                let episodes: Vec<(NonZeroU64, String)> = season
                    .sections
                    .iter()
                    .flat_map(|s| s.episodes.iter())
                    .filter_map(|e| Some((e.aid?, e.title.clone())))
                    .collect();
                let oid = episodes
                    .first()
                    .map(|(aid, _)| *aid)
                    .ok_or_else(|| RequestError::Unavailable(String::from("无法获取剧集评论区。")))?;
                Ok(CommentContent {
                    subject: Subject {
                        kind: SubjectKind::Video,
                        oid,
                    },
                    title: season.title,
                    owner: None,
                    description: season.description,
                    episodes,
                    emotes: BTreeMap::new(),
                })
            }
            CommentSource::Media(mid) => {
                let season = self.season(SeasonLink::Media(mid), cookie)?;
                let episodes: Vec<(NonZeroU64, String)> = season
                    .sections
                    .iter()
                    .flat_map(|s| s.episodes.iter())
                    .filter_map(|e| Some((e.aid?, e.title.clone())))
                    .collect();
                let oid = episodes
                    .first()
                    .map(|(aid, _)| *aid)
                    .ok_or_else(|| RequestError::Unavailable(String::from("无法获取剧集评论区。")))?;
                Ok(CommentContent {
                    subject: Subject {
                        kind: SubjectKind::Video,
                        oid,
                    },
                    title: season.title,
                    owner: None,
                    description: season.description,
                    episodes,
                    emotes: BTreeMap::new(),
                })
            }
            CommentSource::Article(id) => {
                let article = self.article(ArticleSource::Read(id), cookie)?;
                article
                    .comment_content()
                    .ok_or_else(|| RequestError::Unavailable(String::from("该内容未开放评论区。")))
            }
            CommentSource::Dynamic(id) => {
                let post = self.dynamic_detail(DetailTarget::Dynamic(DynamicId(id)), cookie)?;
                let subject = post.comment_subject.unwrap_or(Subject {
                    kind: SubjectKind::Other(17),
                    oid: id,
                });
                Ok(CommentContent {
                    subject,
                    title: if post.title.is_empty() {
                        String::from("动态评论")
                    } else {
                        post.title
                    },
                    owner: post.author.map(|a| a.id),
                    description: String::new(),
                    episodes: Vec::new(),
                    emotes: BTreeMap::new(),
                })
            }
        }
    }

    fn comments(
        &self,
        subject: Subject,
        sort: CommentSort,
        offset: Option<&str>,
        cookie: Option<&HeaderValue>,
    ) -> Result<CommentPage, RequestError> {
        let type_code = match subject.kind {
            SubjectKind::Video => 1,
            SubjectKind::Album => 11,
            SubjectKind::Article => 12,
            SubjectKind::Other(code) => code,
        };
        let sort_val = match sort {
            CommentSort::Hot => 2,
            CommentSort::New => 0,
        };
        let pn: u32 = offset.and_then(|s| s.parse().ok()).unwrap_or(1);
        let path = format!(
            "/x/v2/reply?type={type_code}&oid={}&sort={sort_val}&pn={pn}&ps=20",
            subject.oid
        );
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        let items: Vec<Comment> = data
            .get("replies")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| self.parse_comment_item(v))
                    .collect()
            })
            .unwrap_or_default();
        let total = data
            .get("page")
            .and_then(|p| p.get("acount").or_else(|| p.get("count")))
            .and_then(Value::as_u64);
        let next = (!items.is_empty() && items.len() >= 20).then(|| (pn + 1).to_string());
        Ok(CommentPage { items, next, total })
    }

    fn comment_at(
        &self,
        subject: Subject,
        id: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Comment, RequestError> {
        let type_code = match subject.kind {
            SubjectKind::Video => 1,
            SubjectKind::Album => 11,
            SubjectKind::Article => 12,
            SubjectKind::Other(code) => code,
        };
        let path = format!(
            "/x/v2/reply/reply?type={type_code}&oid={}&root={id}&pn=1&ps=1",
            subject.oid
        );
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        data.get("root")
            .and_then(|r| self.parse_comment_item(r))
            .ok_or_else(|| RequestError::Unavailable(String::from("未找到目标评论。")))
    }

    fn replies(
        &self,
        subject: Subject,
        root: NonZeroU64,
        page: NonZeroU32,
        cookie: Option<&HeaderValue>,
    ) -> Result<Replies, RequestError> {
        let type_code = match subject.kind {
            SubjectKind::Video => 1,
            SubjectKind::Album => 11,
            SubjectKind::Article => 12,
            SubjectKind::Other(code) => code,
        };
        let path = format!(
            "/x/v2/reply/reply?type={type_code}&oid={}&root={root}&pn={page}&ps=20",
            subject.oid
        );
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        let root_comment = data
            .get("root")
            .and_then(|r| self.parse_comment_item(r))
            .ok_or_else(|| RequestError::InvalidResponse(String::from("缺少根评论数据。")))?;
        let items: Vec<Comment> = data
            .get("replies")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| self.parse_comment_item(v))
                    .collect()
            })
            .unwrap_or_default();
        let next = (items.len() >= 20).then(|| page.checked_add(1)).flatten();
        Ok(Replies {
            root: root_comment,
            items,
            next,
        })
    }

    fn comment_emote_packages(
        &self,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<EmotePackage>, RequestError> {
        let (data, _) = call_bili_json(
            &self.api_base,
            "api",
            "GET",
            "/x/emote/user/panel/web?business=reply",
            cookie,
            None,
            false,
        )?;
        Ok(data
            .get("packages")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|pkg| {
                        let name = pkg.get("text")?.as_str()?.to_owned();
                        let cover = pkg
                            .get("url")
                            .and_then(Value::as_str)
                            .and_then(|u| proxy_image_url(&self.media_base, u));
                        let items = pkg
                            .get("emote")
                            .and_then(Value::as_array)
                            .map(|items| {
                                items
                                    .iter()
                                    .filter_map(|e| {
                                        let token = e.get("text")?.as_str()?.to_owned();
                                        let url = e
                                            .get("url")
                                            .and_then(Value::as_str)
                                            .and_then(|u| proxy_image_url(&self.media_base, u))?;
                                        let size = if e
                                            .get("meta")
                                            .and_then(|m| m.get("size"))
                                            .and_then(Value::as_u64)
                                            == Some(2)
                                        {
                                            EmoteSize::Large
                                        } else {
                                            EmoteSize::Small
                                        };
                                        Some(EmoteChoice::Image(Emote {
                                            token: token.clone(),
                                            url,
                                            label: token,
                                            size,
                                        }))
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default();
                        (!items.is_empty()).then_some(EmotePackage { name, cover, items })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    fn post_comment(
        &self,
        subject: Subject,
        draft: NewComment,
        account: &CommentAccount,
    ) -> Result<Option<Comment>, RequestError> {
        let type_code = match subject.kind {
            SubjectKind::Video => 1,
            SubjectKind::Album => 11,
            SubjectKind::Article => 12,
            SubjectKind::Other(code) => code,
        };
        let msg: String = url::form_urlencoded::byte_serialize(draft.message.as_bytes()).collect();
        let mut body = format!(
            "type={type_code}&oid={}&message={msg}&plat=1&csrf={}",
            subject.oid, account.csrf
        );
        if let Some((r, p)) = draft.reply_to {
            body.push_str(&format!("&root={r}&parent={p}"));
        }
        let (data, _) = call_bili_json(
            &self.api_base,
            "api",
            "POST",
            "/x/v2/reply/add",
            Some(&account.cookie),
            Some(&body),
            false,
        )?;
        Ok(data.get("reply").and_then(|r| self.parse_comment_item(r)))
    }

    fn upload_comment_picture(
        &self,
        _path: &Path,
        _account: &CommentAccount,
    ) -> Result<Picture, RequestError> {
        Err(unsupported("本地文件路径上传评论图片"))
    }

    fn upload_comment_picture_bytes(
        &self,
        _filename: &str,
        _bytes: &[u8],
        _account: &CommentAccount,
    ) -> Result<Picture, RequestError> {
        Err(unsupported("浏览器端上传评论图片"))
    }

    fn comment_action(
        &self,
        subject: Subject,
        id: NonZeroU64,
        action: CommentAction,
        account: &CommentAccount,
    ) -> Result<(), RequestError> {
        let type_code = match subject.kind {
            SubjectKind::Video => 1,
            SubjectKind::Album => 11,
            SubjectKind::Article => 12,
            SubjectKind::Other(code) => code,
        };
        match action {
            CommentAction::Vote { next, .. } => {
                let (path, act) = match next {
                    CommentVote::Like => ("/x/v2/reply/action", 1),
                    CommentVote::Dislike => ("/x/v2/reply/hate", 1),
                    CommentVote::None => ("/x/v2/reply/action", 0),
                };
                let body = format!(
                    "type={type_code}&oid={}&rpid={id}&action={act}&csrf={}",
                    subject.oid, account.csrf
                );
                call_bili_json(
                    &self.api_base,
                    "api",
                    "POST",
                    path,
                    Some(&account.cookie),
                    Some(&body),
                    false,
                )
                .map(|_| ())
            }
            CommentAction::Delete => {
                let body = format!(
                    "type={type_code}&oid={}&rpid={id}&csrf={}",
                    subject.oid, account.csrf
                );
                call_bili_json(
                    &self.api_base,
                    "api",
                    "POST",
                    "/x/v2/reply/del",
                    Some(&account.cookie),
                    Some(&body),
                    false,
                )
                .map(|_| ())
            }
            CommentAction::Pin(pinned) => {
                let act = u8::from(pinned);
                let body = format!(
                    "type={type_code}&oid={}&rpid={id}&action={act}&csrf={}",
                    subject.oid, account.csrf
                );
                call_bili_json(
                    &self.api_base,
                    "api",
                    "POST",
                    "/x/v2/reply/top",
                    Some(&account.cookie),
                    Some(&body),
                    false,
                )
                .map(|_| ())
            }
            CommentAction::Report { reason, detail } => {
                let content: String =
                    url::form_urlencoded::byte_serialize(detail.as_bytes()).collect();
                let body = format!(
                    "type={type_code}&oid={}&rpid={id}&reason={reason}&content={content}&csrf={}",
                    subject.oid, account.csrf
                );
                call_bili_json(
                    &self.api_base,
                    "api",
                    "POST",
                    "/x/v2/reply/report",
                    Some(&account.cookie),
                    Some(&body),
                    false,
                )
                .map(|_| ())
            }
        }
    }
}

impl DanmakuService for LiveRemote {
    fn change_block_rule(
        &self,
        session: &Session,
        buvid: Option<&Buvid>,
        change: &RuleChange,
    ) -> Result<(), RequestError> {
        let csrf = session
            .csrf()
            .ok_or_else(|| RequestError::SignIn(String::from("缺少 CSRF 凭据。")))?;
        let cookie = session.cookie_header(buvid);
        let (path, body) = match change {
            RuleChange::Remove(id) => (
                "/x/dm/filter/user/del",
                format!("ids={id}&csrf={csrf}"),
            ),
            RuleChange::AddKeyword(text) => {
                let enc: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect();
                (
                    "/x/dm/filter/user/add",
                    format!("type=0&filter={enc}&csrf={csrf}"),
                )
            }
            RuleChange::AddRegex(text) => {
                let enc: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect();
                (
                    "/x/dm/filter/user/add",
                    format!("type=1&filter={enc}&csrf={csrf}"),
                )
            }
        };
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            path,
            Some(&cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }

    fn block_rules(
        &self,
        session: &Session,
        buvid: Option<&Buvid>,
    ) -> Result<BlockRules, RequestError> {
        let cookie = session.cookie_header(buvid);
        let (data, _) = call_bili_json(
            &self.api_base,
            "api",
            "GET",
            "/x/dm/filter/user",
            Some(&cookie),
            None,
            false,
        )?;
        let rules = data
            .get("rule")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|r| {
                        let id = r.get("id").and_then(parse_u64_field).and_then(NonZeroU64::new);
                        let kind = r.get("type").and_then(Value::as_u64).unwrap_or(0);
                        let filter = r.get("filter")?.as_str()?.to_owned();
                        let value = match kind {
                            0 => BlockRule::Keyword(filter),
                            1 => BlockRule::Regex(filter),
                            2 => BlockRule::User(
                                u32::from_str_radix(filter.trim(), 16)
                                    .ok()
                                    .map(UserHash::new)?,
                            ),
                            _ => return None,
                        };
                        Some(AccountRule { id, value })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(BlockRules {
            owner: session.account().mid,
            rules,
            synced_at: media_core::time::system_now(),
            valid_for: Duration::from_secs(300),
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
        _bvid: &Bvid,
        cid: NonZeroU64,
        index: u64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Option<DanmakuSegment>, RequestError> {
        if index > 1 {
            return Ok(None);
        }
        let path = format!("/x/v1/dm/list.so?oid={cid}&format=json");
        let reply = call_bili_proxy(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        let comments = parse_danmaku_rows(&reply.body);
        Ok(Some(DanmakuSegment {
            closed: false,
            comments,
        }))
    }

    fn send_danmaku(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        draft: &DanmakuDraft,
        session: &Session,
        buvid: Option<&Buvid>,
    ) -> Result<SentDanmaku, RequestError> {
        let csrf = session
            .csrf()
            .ok_or_else(|| RequestError::SignIn(String::from("缺少 CSRF 凭据。")))?;
        let cookie = session.cookie_header(buvid);
        let msg: String = url::form_urlencoded::byte_serialize(draft.text.as_bytes()).collect();
        let mode = match draft.mode {
            app_core::danmaku::SendMode::Scroll => 1,
            app_core::danmaku::SendMode::Bottom => 4,
            app_core::danmaku::SendMode::Top => 5,
        };
        let color = match draft.color {
            app_core::danmaku::SendColor::Rgb(c) => c,
            app_core::danmaku::SendColor::Vip => 0xFFFFFF,
        };
        let progress_ms = draft.position.as_millis();
        let body = format!(
            "type=1&oid={cid}&msg={msg}&bvid={bvid}&progress={progress_ms}&color={color}&fontsize=25&pool=0&mode={mode}&plat=1&csrf={csrf}"
        );
        let (data, _) = call_bili_json(
            &self.api_base,
            "api",
            "POST",
            "/x/v2/dm/post",
            Some(&cookie),
            Some(&body),
            true,
        )?;
        let id = data
            .get("dmid")
            .and_then(parse_u64_field)
            .and_then(NonZeroU64::new)
            .unwrap_or_else(|| nz64(1));
        Ok(SentDanmaku { id, picture: None })
    }

    fn danmaku_action(
        &self,
        _bvid: &Bvid,
        cid: NonZeroU64,
        id: NonZeroU64,
        action: DanmakuAction,
        session: &Session,
        buvid: Option<&Buvid>,
    ) -> Result<ActionResult, RequestError> {
        let csrf = session
            .csrf()
            .ok_or_else(|| RequestError::SignIn(String::from("缺少 CSRF 凭据。")))?;
        let cookie = session.cookie_header(buvid);
        match action {
            DanmakuAction::Like(like) => {
                let op = if like { 1 } else { 2 };
                let body = format!("oid={cid}&dmid={id}&op={op}&platform=web_player&csrf={csrf}");
                call_bili_json(
                    &self.api_base,
                    "api",
                    "POST",
                    "/x/v2/dm/thumbup/add",
                    Some(&cookie),
                    Some(&body),
                    false,
                )?;
                Ok(ActionResult::Applied)
            }
            DanmakuAction::Report { reason, detail } => {
                let enc: String = url::form_urlencoded::byte_serialize(detail.as_bytes()).collect();
                let body = format!(
                    "cid={cid}&dmid={id}&reason={reason}&content={enc}&csrf={csrf}"
                );
                call_bili_json(
                    &self.api_base,
                    "api",
                    "POST",
                    "/x/dm/report/add",
                    Some(&cookie),
                    Some(&body),
                    false,
                )?;
                Ok(ActionResult::Applied)
            }
            DanmakuAction::Recall => {
                let body = format!("cid={cid}&dmid={id}&csrf={csrf}");
                call_bili_json(
                    &self.api_base,
                    "api",
                    "POST",
                    "/x/dm/recall",
                    Some(&cookie),
                    Some(&body),
                    false,
                )?;
                Ok(ActionResult::Applied)
            }
        }
    }

    fn danmaku_vip(&self, _session: &Session, _buvid: Option<&Buvid>) -> Result<bool, RequestError> {
        Ok(false)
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
        Ok(DanmakuSegment {
            closed: false,
            comments: Vec::new(),
        })
    }
}

impl VideoActions for LiveRemote {
    fn video_tags(
        &self,
        bvid: &Bvid,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<Tag>, RequestError> {
        let path = format!("/x/tag/archive/tags?bvid={bvid}");
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        Ok(data
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|t| {
                        Some(Tag {
                            id: NonZeroU64::new(t.get("tag_id")?.as_u64()?)?,
                            name: t.get("tag_name")?.as_str()?.to_owned(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    fn video_online_total(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<String, RequestError> {
        let path = format!("/x/player/online/total?bvid={bvid}&cid={cid}");
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        Ok(data
            .get("total")
            .and_then(Value::as_str)
            .unwrap_or("0")
            .to_owned())
    }

    fn video_relation(
        &self,
        target: &VideoTarget,
        account: &VideoAccount<'_>,
    ) -> Result<Relation, RequestError> {
        let path = format!("/x/web-interface/archive/relation?bvid={}", target.bvid);
        let (data, _) = call_bili_json(
            &self.api_base,
            "api",
            "GET",
            &path,
            Some(account.cookie),
            None,
            false,
        )?;
        let like = data.get("like").and_then(Value::as_bool).unwrap_or(false);
        let coins = u8::try_from(data.get("coin").and_then(Value::as_u64).unwrap_or(0)).unwrap_or(0);
        let favorited = data
            .get("favorite")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(Relation {
            vote: if like {
                VideoVote::Like
            } else {
                VideoVote::None
            },
            coins,
            favorited,
            season_favored: None,
        })
    }

    fn set_video_vote(
        &self,
        target: &VideoTarget,
        account: &VideoAccount<'_>,
        action: VoteAction,
    ) -> Result<(), RequestError> {
        let csrf = account.csrf()?;
        let like_code = match action {
            VoteAction::Like => 1,
            VoteAction::Unlike => 2,
            VoteAction::Dislike => 3,
            VoteAction::Undislike => 4,
        };
        let body = format!("bvid={}&like={like_code}&csrf={csrf}", target.bvid);
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            "/x/web-interface/archive/like",
            Some(account.cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }

    fn coin_video(
        &self,
        target: &VideoTarget,
        account: &VideoAccount<'_>,
        amount: CoinAmount,
        also_like: bool,
    ) -> Result<Option<bool>, RequestError> {
        let csrf = account.csrf()?;
        let body = format!(
            "bvid={}&multiply={}&select_like={}&csrf={csrf}",
            target.bvid,
            amount.count(),
            usize::from(also_like)
        );
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            "/x/web-interface/coin/add",
            Some(account.cookie),
            Some(&body),
            false,
        )
        .map(|(d, _)| d.get("like").and_then(Value::as_bool))
    }

    fn triple_video(
        &self,
        target: &VideoTarget,
        account: &VideoAccount<'_>,
    ) -> Result<TripleOutcome, RequestError> {
        let csrf = account.csrf()?;
        let body = format!("bvid={}&csrf={csrf}", target.bvid);
        let (data, _) = call_bili_json(
            &self.api_base,
            "api",
            "POST",
            "/x/web-interface/archive/like/triple",
            Some(account.cookie),
            Some(&body),
            false,
        )?;
        Ok(TripleOutcome {
            liked: data.get("like").and_then(Value::as_bool).unwrap_or(true),
            coined: data.get("coin").and_then(Value::as_bool).unwrap_or(false),
            favorited: data.get("fav").and_then(Value::as_bool).unwrap_or(false),
            coins_added: data
                .get("multiply")
                .and_then(Value::as_u64)
                .and_then(|v| u8::try_from(v).ok()),
        })
    }

    fn video_folders(
        &self,
        target: &VideoTarget,
        account: &VideoAccount<'_>,
    ) -> Result<Vec<Folder>, RequestError> {
        let path = format!(
            "/x/v3/fav/folder/created/list-all?type=2&rid={}&up_mid={}",
            target.aid, account.mid
        );
        let (data, _) = call_bili_json(
            &self.api_base,
            "api",
            "GET",
            &path,
            Some(account.cookie),
            None,
            false,
        )?;
        Ok(data
            .get("list")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(|f| self.parse_folder(f)).collect())
            .unwrap_or_default())
    }

    fn set_video_folders(
        &self,
        target: &VideoTarget,
        account: &VideoAccount<'_>,
        add: &[NonZeroU64],
        remove: &[NonZeroU64],
    ) -> Result<(), RequestError> {
        let csrf = account.csrf()?;
        let add_ids = add
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let del_ids = remove
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let body = format!(
            "rid={}&type=2&add_media_ids={add_ids}&del_media_ids={del_ids}&csrf={csrf}",
            target.aid
        );
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            "/x/v3/fav/resource/deal",
            Some(account.cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }
}

impl LiveDirectory for LiveRemote {
    fn live_hot(
        &self,
        page: NonZeroU32,
        session: Option<&Session>,
        buvid: Option<&Buvid>,
    ) -> Result<LiveRoomPage, RequestError> {
        let cookie = session.map(|s| s.cookie_header(buvid));
        let path = format!(
            "/xlive/web-interface/v1/second/getUserRecommend?page={page}&page_size=24&platform=web"
        );
        let (data, _) =
            call_bili_json(&self.api_base, "live", "GET", &path, cookie.as_ref(), None, true)?;
        let rooms: Vec<LiveRoomCard> = data
            .get("list")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|r| {
                        Some(LiveRoomCard {
                            room: NonZeroU64::new(r.get("roomid")?.as_u64()?)?,
                            title: r.get("title")?.as_str()?.to_owned(),
                            streamer_id: r
                                .get("uid")
                                .and_then(Value::as_u64)
                                .and_then(NonZeroU64::new),
                            streamer: r.get("uname").and_then(Value::as_str).map(str::to_owned),
                            area: r
                                .get("area_name")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                            cover: r
                                .get("cover")
                                .or_else(|| r.get("system_cover"))
                                .and_then(Value::as_str)
                                .and_then(|u| proxy_image_url(&self.media_base, u)),
                            first_frame: None,
                            live: true,
                            online: r.get("online").and_then(Value::as_u64),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let has_more = data.get("has_more").and_then(Value::as_u64) == Some(1);
        Ok(LiveRoomPage {
            rooms,
            has_next: has_more,
        })
    }

    fn live_following(
        &self,
        page: NonZeroU32,
        cookie: &HeaderValue,
    ) -> Result<LiveRoomPage, RequestError> {
        let path = format!("/xlive/web-ucenter/user/following?page={page}&page_size=24");
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "live",
            "GET",
            &path,
            Some(cookie),
            None,
            false,
            false,
            Some("https://live.bilibili.com/"),
        )?;
        let rooms: Vec<LiveRoomCard> = data
            .get("list")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|r| {
                        Some(LiveRoomCard {
                            room: NonZeroU64::new(r.get("roomid")?.as_u64()?)?,
                            title: r.get("title")?.as_str()?.to_owned(),
                            streamer_id: r
                                .get("uid")
                                .and_then(Value::as_u64)
                                .and_then(NonZeroU64::new),
                            streamer: r.get("uname").and_then(Value::as_str).map(str::to_owned),
                            area: r
                                .get("area_name_v2")
                                .or_else(|| r.get("area_name"))
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                            cover: r
                                .get("room_cover")
                                .or_else(|| r.get("face"))
                                .and_then(Value::as_str)
                                .and_then(|u| proxy_image_url(&self.media_base, u)),
                            first_frame: None,
                            live: r.get("live_status").and_then(Value::as_u64) == Some(1),
                            online: None,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let total = data.get("totalPage").and_then(Value::as_u64).unwrap_or(1);
        Ok(LiveRoomPage {
            rooms,
            has_next: u64::from(page.get()) < total,
        })
    }

    fn live_areas(&self, cookie: Option<&HeaderValue>) -> Result<Vec<LiveArea>, RequestError> {
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "live",
            "GET",
            "/room/v1/Area/getList",
            cookie,
            None,
            false,
            false,
            Some("https://live.bilibili.com/"),
        )?;
        Ok(data
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|p| {
                        let id = p
                            .get("id")
                            .and_then(parse_u64_field)
                            .and_then(|n| u32::try_from(n).ok())
                            .and_then(NonZeroU32::new)?;
                        let name = p.get("name")?.as_str()?.to_owned();
                        let children = p
                            .get("list")
                            .and_then(Value::as_array)
                            .map(|subs| {
                                subs.iter()
                                    .filter_map(|s| {
                                        let sid = s
                                            .get("id")
                                            .and_then(parse_u64_field)
                                            .and_then(|n| u32::try_from(n).ok())
                                            .and_then(NonZeroU32::new)?;
                                        Some(LiveSubarea {
                                            id: sid,
                                            name: s.get("name")?.as_str()?.to_owned(),
                                        })
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        Some(LiveArea { id, name, children })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    fn live_area_sorted(
        &self,
        parent: NonZeroU32,
        child: Option<NonZeroU32>,
        sort: LiveSort,
        page: NonZeroU32,
        cookie: Option<&HeaderValue>,
    ) -> Result<LiveRoomPage, RequestError> {
        let area_id = child.map_or(0, NonZeroU32::get);
        let sort_str = match sort {
            LiveSort::Popular => "online",
            LiveSort::Newest => "livetime",
        };
        let path = format!(
            "/xlive/web-interface/v1/second/getList?platform=web&parent_area_id={parent}&area_id={area_id}&sort_type={sort_str}&page={page}"
        );
        let (data, _) = call_bili_json(&self.api_base, "live", "GET", &path, cookie, None, true)?;
        let rooms = data
            .get("list")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|r| {
                        Some(LiveRoomCard {
                            room: NonZeroU64::new(r.get("roomid")?.as_u64()?)?,
                            title: r.get("title")?.as_str()?.to_owned(),
                            streamer_id: r
                                .get("uid")
                                .and_then(Value::as_u64)
                                .and_then(NonZeroU64::new),
                            streamer: r.get("uname").and_then(Value::as_str).map(str::to_owned),
                            area: r
                                .get("area_name")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                            cover: r
                                .get("cover")
                                .and_then(Value::as_str)
                                .and_then(|u| proxy_image_url(&self.media_base, u)),
                            first_frame: None,
                            live: true,
                            online: r.get("online").and_then(Value::as_u64),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(LiveRoomPage {
            rooms,
            has_next: data.get("has_more").and_then(Value::as_u64) == Some(1),
        })
    }
}

impl Authentication for LiveRemote {
    fn begin_qr(&self) -> Result<QrChallenge, AuthError> {
        let (data, _) = call_bili_json(
            &self.api_base,
            "passport",
            "GET",
            "/x/passport-login/web/qrcode/generate",
            None,
            None,
            false,
        )
        .map_err(|_| AuthError::InvalidResponse)?;
        let url_str = data
            .get("url")
            .and_then(Value::as_str)
            .ok_or(AuthError::InvalidResponse)?;
        let key = data
            .get("qrcode_key")
            .and_then(Value::as_str)
            .ok_or(AuthError::InvalidResponse)?;
        let parsed = Url::parse(url_str).map_err(|_| AuthError::InvalidResponse)?;
        Ok(QrChallenge::new(
            parsed,
            key.to_owned(),
            Instant::now() + Duration::from_secs(180),
        ))
    }

    fn poll_qr(&self, challenge: &QrChallenge) -> Result<QrPoll, AuthError> {
        let path = format!(
            "/x/passport-login/web/qrcode/poll?qrcode_key={}",
            challenge.key()
        );
        let (data, set_cookie) =
            call_bili_json(&self.api_base, "passport", "GET", &path, None, None, false)
                .map_err(|_| AuthError::InvalidResponse)?;
        let status_code = data.get("code").and_then(Value::as_i64).unwrap_or(86101);
        match status_code {
            86101 => Ok(QrPoll::WaitingForScan),
            86090 => Ok(QrPoll::WaitingForConfirmation),
            86038 => Ok(QrPoll::Expired),
            0 => {
                let raw_cookie = set_cookie
                    .or_else(|| {
                        data.get("url")
                            .and_then(Value::as_str)
                            .and_then(|u| Url::parse(u).ok())
                            .map(|u| {
                                u.query_pairs()
                                    .map(|(k, v)| format!("{k}={v}"))
                                    .collect::<Vec<_>>()
                                    .join("; ")
                            })
                    })
                    .ok_or(AuthError::InvalidResponse)?;
                self.import_cookie(&raw_cookie).map(QrPoll::Confirmed)
            }
            _ => Err(AuthError::InvalidResponse),
        }
    }

    fn import_cookie(&self, cookie: &str) -> Result<Session, AuthError> {
        let cookies = Cookies::parse(cookie).ok_or(AuthError::InvalidCookie)?;
        let header = cookies.header(None);
        let (nav, _) = call_bili_json(
            &self.api_base,
            "api",
            "GET",
            "/x/web-interface/nav",
            Some(&header),
            None,
            false,
        )
        .map_err(|_| AuthError::Expired)?;
        if nav.get("isLogin").and_then(Value::as_bool) != Some(true) {
            return Err(AuthError::Expired);
        }
        let mid = nav
            .get("mid")
            .and_then(Value::as_u64)
            .and_then(NonZeroU64::new)
            .ok_or(AuthError::InvalidResponse)?;
        let uname = nav
            .get("uname")
            .and_then(Value::as_str)
            .unwrap_or("B站用户")
            .to_owned();
        Ok(Session::new(
            Account {
                mid,
                name: uname,
                method: LoginMethod::Cookie,
            },
            cookies,
            None,
        ))
    }

    fn recheck_session(
        &self,
        session: &Session,
        buvid: Option<&Buvid>,
    ) -> Result<Session, AuthError> {
        let header = session.cookie_header(buvid);
        let (nav, _) = call_bili_json(
            &self.api_base,
            "api",
            "GET",
            "/x/web-interface/nav",
            Some(&header),
            None,
            false,
        )
        .map_err(|_| AuthError::InvalidResponse)?;
        if nav.get("isLogin").and_then(Value::as_bool) != Some(true) {
            return Err(AuthError::Expired);
        }
        Ok(session.clone())
    }

    fn logout_session(&self, _session: &Session, _buvid: Option<&Buvid>) -> Result<(), AuthError> {
        Ok(())
    }

    fn random_buvid(&self) -> Result<Buvid, AuthError> {
        if let Ok((data, _)) = call_bili_json(
            &self.api_base,
            "api",
            "GET",
            "/x/frontend/finger/spi",
            None,
            None,
            false,
        ) && let Some(b3) = data.get("b_3").and_then(Value::as_str)
            && let Some(parsed) = Buvid::parse(b3)
        {
            let now = media_core::time::system_now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(1_767_000_000);
            if let Some(b4) = data.get("b_4").and_then(Value::as_str)
                && let Some(full) = parsed.clone().with_guest(b4, Some(now), now)
            {
                return Ok(full);
            }
            return Ok(parsed);
        }
        Buvid::parse("WEB-LIVE-GILIGILI-BUVID3").ok_or(AuthError::InvalidResponse)
    }
}

impl Subtitles for LiveRemote {
    fn subtitle_tracks(
        &self,
        bvid: &Bvid,
        _aid: Option<NonZeroU64>,
        cid: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<OnlineTrack>, RequestError> {
        let path = format!("/x/player/wbi/v2?bvid={bvid}&cid={cid}");
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, true)?;
        let tracks = data
            .get("subtitle")
            .and_then(|s| s.get("subtitles"))
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|t| {
                        let label = t.get("lan_doc")?.as_str()?.to_owned();
                        let raw_url = t.get("subtitle_url")?.as_str()?;
                        let url = normalize_https_url(raw_url)?;
                        let auto = t.get("ai_type").and_then(Value::as_u64).unwrap_or(0) > 0;
                        Some(OnlineTrack::new(label, auto, url))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(tracks)
    }

    fn last_watched_part(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        cookie: &HeaderValue,
    ) -> Result<Option<NonZeroU64>, RequestError> {
        let path = format!("/x/player/wbi/v2?bvid={bvid}&cid={cid}");
        if let Ok((data, _)) =
            call_bili_json(&self.api_base, "api", "GET", &path, Some(cookie), None, true)
        {
            return Ok(data
                .get("last_play_cid")
                .and_then(parse_u64_field)
                .and_then(NonZeroU64::new));
        }
        Ok(None)
    }

    fn subtitle_cues(
        &self,
        _bvid: &Bvid,
        track: &OnlineTrack,
        max_cues: usize,
    ) -> Result<Vec<Cue>, RequestError> {
        let url = track.url();
        let Some(host) = url.host_str() else {
            return Ok(Vec::new());
        };
        let mut pq = format!("/{host}{}", url.path());
        if let Some(q) = url.query() {
            pq.push('?');
            pq.push_str(q);
        }
        let reply = call_bili_proxy(&self.api_base, "subtitle", "GET", &pq, None, None, false)?;
        let root: Value = serde_json::from_str(&reply.body)
            .map_err(|_| RequestError::InvalidResponse(String::from("字幕格式无效。")))?;
        Ok(root
            .get("body")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .take(max_cues)
                    .filter_map(|row| {
                        Cue::new(
                            row.get("from")?.as_f64()?,
                            row.get("to")?.as_f64()?,
                            row.get("content")?.as_str()?.to_owned(),
                        )
                        .ok()
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    fn subtitle_text(
        &self,
        bvid: &Bvid,
        track: &OnlineTrack,
        format: SubtitleFormat,
    ) -> Result<String, RequestError> {
        let cues = self.subtitle_cues(bvid, track, 2000)?;
        Ok(match format {
            SubtitleFormat::WebVtt => media_core::subtitles::render(cues, TextFormat::WebVtt),
            SubtitleFormat::Srt => media_core::subtitles::render(cues, TextFormat::Srt),
            SubtitleFormat::Json => String::from("{\"body\":[]}"),
        })
    }

    fn import_bcc(&self, source: &str) -> Result<String, String> {
        Ok(source.to_owned())
    }
}

impl Timeline for LiveRemote {
    fn video_heat(
        &self,
        _bvid: &Bvid,
        _cid: NonZeroU64,
        _aid: NonZeroU64,
    ) -> Result<Option<Heatmap>, RequestError> {
        Ok(None)
    }

    fn video_chapters(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<Chapter>, RequestError> {
        let path = format!("/x/player/wbi/v2?bvid={bvid}&cid={cid}");
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, true)?;
        Ok(data
            .get("view_points")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|vp| {
                        let start = vp.get("from")?.as_f64()?;
                        let end = vp.get("to")?.as_f64()?;
                        let title = vp.get("content")?.as_str()?.to_owned();
                        Some(Chapter { start, end, title })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    fn video_storyboard(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Option<Storyboard> {
        let path = format!("/x/player/videoshot?bvid={bvid}&cid={cid}&index=1");
        let (data, _) =
            call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false).ok()?;
        let sheets: Vec<Option<Url>> = data
            .get("image")
            .and_then(Value::as_array)?
            .iter()
            .map(|u| u.as_str().and_then(normalize_https_url))
            .collect();
        let times: Vec<u16> = data
            .get("index")
            .and_then(Value::as_array)?
            .iter()
            .filter_map(|t| t.as_u64().and_then(|n| u16::try_from(n).ok()))
            .collect();
        let grid = SpriteGrid {
            columns: u32::try_from(data.get("img_x_len")?.as_u64()?).ok()?,
            rows: u32::try_from(data.get("img_y_len")?.as_u64()?).ok()?,
            width: u32::try_from(data.get("img_x_size")?.as_u64()?).ok()?,
            height: u32::try_from(data.get("img_y_size")?.as_u64()?).ok()?,
        };
        Some(Storyboard::new(sheets, times, grid))
    }

    fn sprite_image(&self, sheet: &Url) -> Result<Arc<[u8]>, RequestError> {
        self.fetch_media_bytes(sheet.as_str())
    }
}

impl VideoInsights for LiveRemote {
    fn video_notes(
        &self,
        _target: &VideoTarget,
        _owner: Option<NonZeroU64>,
        _page: NonZeroU32,
        _account: Option<&VideoAccount<'_>>,
    ) -> Result<NotePage, RequestError> {
        Ok(NotePage {
            notes: Vec::new(),
            has_more: false,
        })
    }
}

impl Articles for LiveRemote {
    fn article(
        &self,
        source: ArticleSource,
        cookie: Option<&HeaderValue>,
    ) -> Result<Article, RequestError> {
        match source {
            ArticleSource::Opus(id) => {
                let path = format!("/x/polymer/web-dynamic/v1/opus/detail?id={id}");
                let (data, _) =
                    call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, true)?;
                let item = data.get("item").unwrap_or(&data);
                let modules = item.get("modules").and_then(Value::as_array);
                let mut title = None;
                let mut author = None;
                let mut published = None;
                let mut blocks = Vec::new();
                let mut cover = None;
                let mut summary = String::new();
                if let Some(mods) = modules {
                    for m in mods {
                        if let Some(t) = m.get("module_title").and_then(|v| v.get("text")).and_then(Value::as_str) {
                            title = Some(t.to_owned());
                        }
                        if let Some(a) = m.get("module_author")
                            && let Some(uid) = a.get("mid").and_then(parse_u64_field).and_then(NonZeroU64::new)
                        {
                            author = Some(Person {
                                id: uid,
                                name: a.get("name").and_then(Value::as_str).unwrap_or("UP主").to_owned(),
                                avatar: a.get("face").and_then(Value::as_str).and_then(|u| proxy_image_url(&self.media_base, u)),
                            });
                            published = a.get("pub_time").and_then(Value::as_str).map(str::to_owned);
                        }
                        if let Some(paras) = m.get("module_content").and_then(|c| c.get("paragraphs")).and_then(Value::as_array) {
                            for p in paras {
                                if let Some(nodes) = p.get("text").and_then(|t| t.get("nodes")).and_then(Value::as_array) {
                                    let mut spans = Vec::new();
                                    for n in nodes {
                                        if let Some(word) = n.get("word").and_then(|w| w.get("words")).and_then(Value::as_str) {
                                            if summary.len() < 120 {
                                                summary.push_str(word);
                                            }
                                            spans.push(ArticleSpan {
                                                text: word.to_owned(),
                                                ..ArticleSpan::default()
                                            });
                                        }
                                    }
                                    if !spans.is_empty() {
                                        blocks.push(ArticleBlock::Text {
                                            kind: TextKind::Paragraph,
                                            spans,
                                        });
                                    }
                                }
                                if let Some(pics) = p.get("pic").and_then(|x| x.get("pics")).and_then(Value::as_array) {
                                    for pic in pics {
                                        if let Some(url) = pic.get("url").and_then(Value::as_str).and_then(|u| proxy_image_url(&self.media_base, u)) {
                                            if cover.is_none() {
                                                cover = Some(url.clone());
                                            }
                                            blocks.push(ArticleBlock::Image(ArticleImage {
                                                still: url,
                                                motion: None,
                                                size: None,
                                            }));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                Ok(Article {
                    source,
                    title,
                    author,
                    published,
                    blocks,
                    dynamic: Some(DynamicId(id)),
                    subject: Some(Subject {
                        kind: SubjectKind::Other(17),
                        oid: id,
                    }),
                    album_id: None,
                    comments: None,
                    comments_closed: false,
                    likes: Some(Toggle {
                        active: false,
                        count: None,
                    }),
                    favorites: Some(Toggle {
                        active: false,
                        count: None,
                    }),
                    forwards: None,
                    cover,
                    summary,
                })
            }
            ArticleSource::Read(cvid) => {
                let path = format!("/x/article/viewinfo?id={cvid}");
                let (data, _) =
                    call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
                let title = data
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let author = data
                    .get("mid")
                    .and_then(parse_u64_field)
                    .and_then(NonZeroU64::new)
                    .map(|uid| Person {
                        id: uid,
                        name: data
                            .get("author_name")
                            .and_then(Value::as_str)
                            .unwrap_or("UP主")
                            .to_owned(),
                        avatar: None,
                    });
                let cover = data
                    .get("banner_url")
                    .and_then(Value::as_str)
                    .and_then(|u| proxy_image_url(&self.media_base, u));
                let dynamic = data
                    .get("dyn_id_str")
                    .and_then(parse_u64_field)
                    .and_then(NonZeroU64::new)
                    .map(DynamicId);
                Ok(Article {
                    source,
                    title,
                    author,
                    published: None,
                    blocks: vec![ArticleBlock::Text {
                        kind: TextKind::Paragraph,
                        spans: vec![ArticleSpan {
                            text: String::from("请点击外部链接查看完整 HTML 专栏正文，或浏览图文 Opus 专栏。"),
                            ..ArticleSpan::default()
                        }],
                    }],
                    dynamic,
                    subject: Some(Subject {
                        kind: SubjectKind::Article,
                        oid: cvid,
                    }),
                    album_id: None,
                    comments: data
                        .get("stats")
                        .and_then(|s| s.get("reply"))
                        .and_then(Value::as_u64),
                    comments_closed: false,
                    likes: Some(Toggle {
                        active: data.get("like").and_then(Value::as_u64) == Some(1),
                        count: data
                            .get("stats")
                            .and_then(|s| s.get("like"))
                            .and_then(Value::as_u64),
                    }),
                    favorites: Some(Toggle {
                        active: data.get("favorite").and_then(Value::as_bool).unwrap_or(false),
                        count: data
                            .get("stats")
                            .and_then(|s| s.get("favorite"))
                            .and_then(Value::as_u64),
                    }),
                    forwards: data
                        .get("stats")
                        .and_then(|s| s.get("share"))
                        .and_then(Value::as_u64),
                    cover,
                    summary: String::new(),
                })
            }
        }
    }

    fn set_article_favorite(
        &self,
        source: ArticleSource,
        favorite: bool,
        account: &VideoAccount<'_>,
    ) -> Result<(), RequestError> {
        let csrf = account.csrf()?;
        let id = match source {
            ArticleSource::Read(id) | ArticleSource::Opus(id) => id,
        };
        let path = if favorite {
            "/x/article/favorites/add"
        } else {
            "/x/article/favorites/del"
        };
        let body = format!("id={id}&csrf={csrf}");
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            path,
            Some(account.cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }
}

impl DynamicRead for LiveRemote {
    fn dynamic_feed(
        &self,
        source: DynamicSource,
        offset: Option<&str>,
        cookie: Option<&HeaderValue>,
    ) -> Result<FeedPage, RequestError> {
        let mut path = match source {
            DynamicSource::All => String::from("/x/polymer/web-dynamic/v1/feed/all?type=all"),
            DynamicSource::Video => String::from("/x/polymer/web-dynamic/v1/feed/all?type=video"),
            DynamicSource::TextAndImage => {
                String::from("/x/polymer/web-dynamic/v1/feed/all?type=article")
            }
            DynamicSource::Forward => String::from("/x/polymer/web-dynamic/v1/feed/all?type=all"),
            DynamicSource::Pgc => String::from("/x/polymer/web-dynamic/v1/feed/all?type=pgc"),
            DynamicSource::Followed(uid) => {
                format!("/x/polymer/web-dynamic/v1/feed/all?host_mid={uid}&type=all")
            }
            DynamicSource::User(uid) => {
                format!("/x/polymer/web-dynamic/v1/feed/space?host_mid={uid}")
            }
            DynamicSource::Topic { id, sort } | DynamicSource::FoldedTopic { id, sort } => {
                let s = sort.unwrap_or(2);
                format!("/x/polymer/web-dynamic/v1/feed/topic?topic_id={id}&sort_by={s}")
            }
        };
        if let Some(off) = offset.filter(|s| !s.is_empty()) {
            path.push_str("&offset=");
            path.push_str(off);
        }
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            &path,
            cookie,
            None,
            true,
            false,
            Some("https://t.bilibili.com/"),
        )?;
        Ok(parse_dynamic_feed_items(&self.media_base, &data))
    }

    fn has_dynamic_feed_updates(
        &self,
        _source: DynamicSource,
        baseline: &str,
        cookie: Option<&HeaderValue>,
    ) -> Result<Option<bool>, RequestError> {
        let path = format!(
            "/x/polymer/web-dynamic/v1/feed/all/update?type=all&update_baseline={baseline}"
        );
        if let Ok((data, _)) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            &path,
            cookie,
            None,
            false,
            false,
            Some("https://t.bilibili.com/"),
        ) {
            let count = data.get("update_num").and_then(Value::as_u64).unwrap_or(0);
            return Ok(Some(count > 0));
        }
        Ok(Some(false))
    }

    fn dynamic_detail(
        &self,
        target: DetailTarget,
        cookie: Option<&HeaderValue>,
    ) -> Result<Post, RequestError> {
        let id = match target {
            DetailTarget::Dynamic(id) => id.0,
            DetailTarget::Album(id) => id.0,
        };
        let path = format!("/x/polymer/web-dynamic/v1/detail?id={id}");
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            &path,
            cookie,
            None,
            true,
            false,
            Some("https://t.bilibili.com/"),
        )?;
        data.get("item")
            .and_then(|item| parse_dynamic_post(&self.media_base, item))
            .ok_or_else(|| RequestError::Unavailable(String::from("动态不存在或不可查看。")))
    }

    fn check_dynamic_visibility(&self, id: DynamicId) -> Result<bool, RequestError> {
        Ok(self.dynamic_detail(DetailTarget::Dynamic(id), None).is_ok())
    }

    fn dynamic_followed(
        &self,
        _offset: Option<&str>,
        cookie: Option<&HeaderValue>,
    ) -> Result<DynamicPage<FollowedAuthor>, RequestError> {
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            "/x/polymer/web-dynamic/v1/portal",
            cookie,
            None,
            false,
            false,
            Some("https://t.bilibili.com/"),
        )?;
        let items = data
            .get("up_list")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|u| {
                        let uid = u
                            .get("mid")
                            .and_then(parse_u64_field)
                            .and_then(NonZeroU64::new)?;
                        Some(FollowedAuthor {
                            person: Person {
                                id: uid,
                                name: u.get("uname")?.as_str()?.to_owned(),
                                avatar: u
                                    .get("face")
                                    .and_then(Value::as_str)
                                    .and_then(|s| proxy_image_url(&self.media_base, s)),
                            },
                            has_update: u
                                .get("has_update")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                            room: None,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(DynamicPage { items, next: None })
    }

    fn dynamic_topics(
        &self,
        keyword: Option<&str>,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<Topic>, RequestError> {
        let kw: String =
            url::form_urlencoded::byte_serialize(keyword.unwrap_or("").trim().as_bytes()).collect();
        let path = format!("/x/topic/pub/search?keywords={kw}&page_size=20");
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        Ok(data
            .get("topic_items")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|t| {
                        Some(Topic {
                            id: t
                                .get("id")
                                .and_then(parse_u64_field)
                                .and_then(NonZeroU64::new)?,
                            name: t.get("name")?.as_str()?.to_owned(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    fn dynamic_topic(
        &self,
        id: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<TopicDetail, RequestError> {
        let path = format!("/x/topic/web/details/top?topic_id={id}");
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        let item = data.get("top_details").and_then(|d| d.get("topic_item"));
        Ok(TopicDetail {
            topic: Topic {
                id,
                name: item
                    .and_then(|t| t.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("话题")
                    .to_owned(),
            },
            description: item
                .and_then(|t| t.get("description"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            likes: item
                .and_then(|t| t.get("like"))
                .and_then(Value::as_u64)
                .unwrap_or(0),
            liked: item
                .and_then(|t| t.get("is_like"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            favorite: item
                .and_then(|t| t.get("is_fav"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }

    fn dynamic_reactions(
        &self,
        id: DynamicId,
        offset: Option<&str>,
        cookie: Option<&HeaderValue>,
    ) -> Result<DynamicPage<Reaction>, RequestError> {
        let mut path = format!("/x/polymer/web-dynamic/v1/detail/reaction?id={}", id.0);
        if let Some(off) = offset.filter(|s| !s.is_empty()) {
            path.push_str("&offset=");
            path.push_str(off);
        }
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        let items = data
            .get("items")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|r| {
                        let uid = r
                            .get("mid")
                            .and_then(parse_u64_field)
                            .and_then(NonZeroU64::new)?;
                        Some(Reaction {
                            person: Person {
                                id: uid,
                                name: r.get("name")?.as_str()?.to_owned(),
                                avatar: r
                                    .get("face")
                                    .and_then(Value::as_str)
                                    .and_then(|u| proxy_image_url(&self.media_base, u)),
                            },
                            action: r
                                .get("action")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            post: None,
                            text: None,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let next = data
            .get("has_more")
            .and_then(Value::as_bool)
            .filter(|&m| m)
            .and_then(|_| {
                data.get("offset")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            });
        Ok(DynamicPage { items, next })
    }

    fn dynamic_mentions(
        &self,
        keyword: Option<&str>,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<Person>, RequestError> {
        let kw: String =
            url::form_urlencoded::byte_serialize(keyword.unwrap_or("").trim().as_bytes()).collect();
        let path = format!("/x/polymer/web-dynamic/v1/mention/search?keyword={kw}");
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        let mut out = Vec::new();
        if let Some(groups) = data.get("groups").and_then(Value::as_array) {
            for g in groups {
                if let Some(items) = g.get("items").and_then(Value::as_array) {
                    for u in items {
                        if let Some(uid) = u
                            .get("uid")
                            .and_then(parse_u64_field)
                            .and_then(NonZeroU64::new)
                            && let Some(name) = u.get("name").and_then(Value::as_str)
                        {
                            out.push(Person {
                                id: uid,
                                name: name.to_owned(),
                                avatar: u
                                    .get("face")
                                    .and_then(Value::as_str)
                                    .and_then(|s| proxy_image_url(&self.media_base, s)),
                            });
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    fn dynamic_vote(
        &self,
        id: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<DynamicVote, RequestError> {
        let path = format!("/x/vote/vote_info?vote_id={id}");
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        let info = data.get("info").unwrap_or(&data);
        let options = info
            .get("options")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|o| {
                        Some(VoteChoice {
                            id: o
                                .get("idx")
                                .and_then(parse_u64_field)
                                .and_then(NonZeroU64::new)?,
                            text: o
                                .get("desc")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            image: o
                                .get("img_url")
                                .and_then(Value::as_str)
                                .and_then(|u| proxy_image_url(&self.media_base, u)),
                            count: o.get("cnt").and_then(Value::as_u64),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(DynamicVote {
            title: info
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("投票")
                .to_owned(),
            options,
            max_choices: usize::try_from(
                info.get("choice_cnt").and_then(Value::as_u64).unwrap_or(1),
            )
            .unwrap_or(1),
            ends_at: info.get("end_time").and_then(Value::as_i64),
            selected: info
                .get("my_votes")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| parse_u64_field(v).and_then(NonZeroU64::new))
                        .collect()
                })
                .unwrap_or_default(),
        })
    }
}

impl DynamicReactions for LiveRemote {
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
        id: DynamicId,
        offset: Option<&str>,
        _access_key: Option<&str>,
    ) -> Result<DynamicPage<Reaction>, RequestError> {
        self.dynamic_reactions(id, offset, None)
    }
}

impl DynamicWrite for LiveRemote {
    fn publish_dynamic(
        &self,
        account: &Session,
        cookie: &HeaderValue,
        draft: DynamicDraft,
    ) -> Result<Option<DynamicId>, RequestError> {
        let csrf = account
            .csrf()
            .ok_or_else(|| RequestError::SignIn(String::from("缺少 CSRF 凭据。")))?;
        let text: String = draft
            .body
            .iter()
            .map(|seg| match seg {
                DynamicSegment::Text(t) => t.clone(),
                DynamicSegment::Mention(p) => format!("@{} ", p.name),
                DynamicSegment::Topic(t) => format!("#{}# ", t.name),
                DynamicSegment::Emoji { token, .. } => token.clone(),
                DynamicSegment::Link { label, .. } | DynamicSegment::Lottery { label, .. } => {
                    label.clone()
                }
            })
            .collect();
        let payload = json!({
            "dyn_req": {
                "content": {
                    "contents": [{ "raw_text": text, "type": 1, "biz_id": "" }]
                },
                "scene": 1
            }
        })
        .to_string();
        let path = format!("/x/dynamic/feed/create/dyn?csrf={csrf}");
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "POST",
            &path,
            Some(cookie),
            Some(&payload),
            false,
            true,
            Some("https://t.bilibili.com/"),
        )?;
        Ok(data
            .get("dyn_id_str")
            .and_then(parse_u64_field)
            .and_then(NonZeroU64::new)
            .map(DynamicId))
    }

    fn edit_dynamic(
        &self,
        _account: &Session,
        _cookie: &HeaderValue,
        _id: DynamicId,
        _draft: DynamicDraft,
    ) -> Result<(), RequestError> {
        Err(unsupported("编辑动态"))
    }

    fn upload_dynamic_picture(
        &self,
        _account: &Session,
        _cookie: &HeaderValue,
        _path: &Path,
    ) -> Result<Picture, RequestError> {
        Err(unsupported("从本地路径上传动态图片"))
    }

    fn upload_dynamic_picture_bytes(
        &self,
        _account: &Session,
        _cookie: &HeaderValue,
        _filename: &str,
        _bytes: &[u8],
    ) -> Result<Picture, RequestError> {
        Err(unsupported("浏览器端上传动态图片"))
    }

    fn dynamic_action(
        &self,
        account: &Session,
        cookie: &HeaderValue,
        id: DynamicId,
        action: DynamicAction,
    ) -> Result<(), RequestError> {
        let csrf = account
            .csrf()
            .ok_or_else(|| RequestError::SignIn(String::from("缺少 CSRF 凭据。")))?;
        match action {
            DynamicAction::Like(like) => {
                let up = if like { 1 } else { 2 };
                let payload = json!({
                    "dyn_id_str": id.0.to_string(),
                    "up": up
                })
                .to_string();
                let path = format!("/x/dynamic/feed/dyn/thumb?csrf={csrf}");
                call_bili_json_opts(
                    &self.api_base,
                    "api",
                    "POST",
                    &path,
                    Some(cookie),
                    Some(&payload),
                    false,
                    true,
                    Some("https://t.bilibili.com/"),
                )
                .map(|_| ())
            }
            DynamicAction::Delete => {
                let payload = json!({ "dyn_id_str": id.0.to_string() }).to_string();
                let path = format!("/x/dynamic/feed/operate/remove?csrf={csrf}");
                call_bili_json_opts(
                    &self.api_base,
                    "api",
                    "POST",
                    &path,
                    Some(cookie),
                    Some(&payload),
                    false,
                    true,
                    Some("https://t.bilibili.com/"),
                )
                .map(|_| ())
            }
            DynamicAction::Pin(pin) => {
                let endpoint = if pin {
                    "/x/dynamic/feed/space/set_top"
                } else {
                    "/x/dynamic/feed/space/rm_top"
                };
                let payload = json!({ "dyn_id_str": id.0.to_string() }).to_string();
                let path = format!("{endpoint}?csrf={csrf}");
                call_bili_json_opts(
                    &self.api_base,
                    "api",
                    "POST",
                    &path,
                    Some(cookie),
                    Some(&payload),
                    false,
                    true,
                    Some("https://t.bilibili.com/"),
                )
                .map(|_| ())
            }
            DynamicAction::Access(_) | DynamicAction::Report { .. } => {
                Err(unsupported("该动态操作"))
            }
        }
    }

    fn dynamic_topic_action(
        &self,
        account: &Session,
        cookie: &HeaderValue,
        id: NonZeroU64,
        action: TopicAction,
    ) -> Result<(), RequestError> {
        let csrf = account
            .csrf()
            .ok_or_else(|| RequestError::SignIn(String::from("缺少 CSRF 凭据。")))?;
        let (path, body) = match action {
            TopicAction::Like(like) => (
                "/x/topic/like",
                format!("topic_id={id}&action={}&csrf={csrf}", if like { 1 } else { 2 }),
            ),
            TopicAction::Favorite(true) => (
                "/x/topic/fav/sub/add",
                format!("topic_id={id}&csrf={csrf}"),
            ),
            TopicAction::Favorite(false) => (
                "/x/topic/fav/sub/cancel",
                format!("topic_id={id}&csrf={csrf}"),
            ),
        };
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            path,
            Some(cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }
}

impl DynamicAttachments for LiveRemote {
    fn create_dynamic_vote(
        &self,
        _account: &Session,
        _cookie: &HeaderValue,
        _draft: VoteDraft,
    ) -> Result<NonZeroU64, RequestError> {
        Err(unsupported("创建动态投票"))
    }
    fn upload_dynamic_vote_picture(
        &self,
        _account: &Session,
        _cookie: &HeaderValue,
        _path: &Path,
    ) -> Result<Picture, RequestError> {
        Err(unsupported("上传投票图片"))
    }
    fn create_dynamic_reservation(
        &self,
        _account: &Session,
        _cookie: &HeaderValue,
        _draft: ReservationDraft,
    ) -> Result<NonZeroU64, RequestError> {
        Err(unsupported("创建动态预约"))
    }
    fn click_dynamic_reservation(
        &self,
        _account: &Session,
        _cookie: &HeaderValue,
        _post: DynamicId,
        _reservation: &Reservation,
    ) -> Result<ReservationUpdate, RequestError> {
        Err(unsupported("操作动态预约"))
    }
    fn cast_dynamic_vote(
        &self,
        _account: &Session,
        _cookie: &HeaderValue,
        _post: DynamicId,
        _vote_id: NonZeroU64,
        _choices: Vec<NonZeroU64>,
    ) -> Result<(), RequestError> {
        Err(unsupported("参与动态投票"))
    }
}

impl Favorites for LiveRemote {
    fn favorite_folders(
        &self,
        owner: NonZeroU64,
        cookie: &HeaderValue,
    ) -> Result<Vec<Folder>, RequestError> {
        let path = format!("/x/v3/fav/folder/created/list-all?up_mid={owner}");
        let (data, _) =
            call_bili_json(&self.api_base, "api", "GET", &path, Some(cookie), None, false)?;
        Ok(data
            .get("list")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(|f| self.parse_folder(f)).collect())
            .unwrap_or_default())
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
        _target: SubscriptionId,
    ) -> Result<bool, RequestError> {
        Ok(false)
    }

    fn favorite_page(
        &self,
        scope: FavoriteScope,
        keyword: &str,
        order: FavoriteOrder,
        page: u64,
        cookie: Option<&HeaderValue>,
    ) -> Result<FavoritePage, RequestError> {
        let pn = page.max(1);
        let media_id = match scope {
            FavoriteScope::Folder(id) => id,
            FavoriteScope::All(owner) => {
                let c = cookie.ok_or_else(|| RequestError::SignIn(String::from("请先登录 B 站账号。")))?;
                let folders = self.favorite_folders(owner, c)?;
                let Some(first) = folders.first() else {
                    return Ok(FavoritePage {
                        complete: true,
                        total: Some(0),
                        items: Vec::new(),
                        info: None,
                        has_more: false,
                    });
                };
                first.id
            }
        };
        let order_str = match order {
            FavoriteOrder::Added => "mtime",
            FavoriteOrder::Views => "view",
            FavoriteOrder::Published => "pubtime",
        };
        let kw: String = url::form_urlencoded::byte_serialize(keyword.trim().as_bytes()).collect();
        let path = format!(
            "/x/v3/fav/resource/list?media_id={media_id}&pn={pn}&ps=20&keyword={kw}&order={order_str}&type=0&tid=0&platform=web"
        );
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        let info = data.get("info").and_then(|i| self.parse_folder(i));
        let items = data
            .get("medias")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| self.parse_favorite_resource(m))
                    .collect()
            })
            .unwrap_or_default();
        let has_more = data
            .get("has_more")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let total = info.as_ref().map(|i| i.media_count);
        Ok(FavoritePage {
            complete: !has_more,
            total,
            items,
            info,
            has_more,
        })
    }

    fn favorite_subscriptions(
        &self,
        owner: NonZeroU64,
        page: u64,
        cookie: &HeaderValue,
    ) -> Result<SubscriptionPage, RequestError> {
        let pn = page.max(1);
        let path = format!(
            "/x/v3/fav/folder/collected/list?pn={pn}&ps=20&up_mid={owner}&platform=web"
        );
        let (data, _) =
            call_bili_json(&self.api_base, "api", "GET", &path, Some(cookie), None, false)?;
        let items = data
            .get("list")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|row| {
                        let folder = self.parse_folder(row)?;
                        let kind = row.get("type").and_then(Value::as_u64).unwrap_or(11);
                        let id = if kind == 21 {
                            SubscriptionId::Season(folder.id)
                        } else {
                            SubscriptionId::Folder(folder.id)
                        };
                        Some(Subscription {
                            id,
                            folder,
                            available: row.get("state").and_then(Value::as_u64).unwrap_or(0) == 0,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let has_more = data
            .get("has_more")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(SubscriptionPage { items, has_more })
    }

    fn subscribed_season_page(
        &self,
        id: NonZeroU64,
        page: u64,
        cookie: Option<&HeaderValue>,
    ) -> Result<FavoritePage, RequestError> {
        let pn = page.max(1);
        let path = format!("/x/space/fav/season/list?season_id={id}&pn={pn}&ps=20");
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        let info = data.get("info").and_then(|i| self.parse_folder(i));
        let items = data
            .get("medias")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| self.parse_favorite_resource(m))
                    .collect()
            })
            .unwrap_or_default();
        let total = info.as_ref().map(|i| i.media_count);
        let has_more = total.is_some_and(|t| pn.saturating_mul(20) < t);
        Ok(FavoritePage {
            complete: !has_more,
            total,
            items,
            info,
            has_more,
        })
    }

    fn save_favorite_folder(
        &self,
        account: &VideoAccount<'_>,
        folder: Option<&Folder>,
        draft: FolderDraft,
    ) -> Result<Folder, RequestError> {
        let csrf = account.csrf()?;
        let title: String = url::form_urlencoded::byte_serialize(draft.title.as_bytes()).collect();
        let intro: String = url::form_urlencoded::byte_serialize(draft.intro.as_bytes()).collect();
        let privacy = if draft.public { 0 } else { 1 };
        let (path, body) = if let Some(existing) = folder {
            (
                "/x/v3/fav/folder/edit",
                format!(
                    "media_id={}&title={title}&intro={intro}&privacy={privacy}&csrf={csrf}",
                    existing.id
                ),
            )
        } else {
            (
                "/x/v3/fav/folder/add",
                format!("title={title}&intro={intro}&privacy={privacy}&csrf={csrf}"),
            )
        };
        let (data, _) = call_bili_json(
            &self.api_base,
            "api",
            "POST",
            path,
            Some(account.cookie),
            Some(&body),
            false,
        )?;
        self.parse_folder(&data).ok_or_else(|| {
            RequestError::InvalidResponse(String::from("保存收藏夹响应解析失败。"))
        })
    }

    fn upload_favorite_cover(
        &self,
        _account: &VideoAccount<'_>,
        _path: &Path,
    ) -> Result<String, RequestError> {
        Err(unsupported("上传收藏夹封面"))
    }

    fn delete_favorite_folder(
        &self,
        account: &VideoAccount<'_>,
        folder: NonZeroU64,
    ) -> Result<(), RequestError> {
        let csrf = account.csrf()?;
        let body = format!("media_ids={folder}&csrf={csrf}");
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            "/x/v3/fav/folder/del",
            Some(account.cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }

    fn clean_favorite_folder(
        &self,
        account: &VideoAccount<'_>,
        folder: NonZeroU64,
    ) -> Result<(), RequestError> {
        let csrf = account.csrf()?;
        let body = format!("media_id={folder}&csrf={csrf}");
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            "/x/v3/fav/resource/clean",
            Some(account.cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }

    fn sort_favorite_folders(
        &self,
        account: &VideoAccount<'_>,
        folders: &[NonZeroU64],
    ) -> Result<(), RequestError> {
        let csrf = account.csrf()?;
        let sort = folders
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let body = format!("sort={sort}&csrf={csrf}");
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            "/x/v3/fav/folder/sort",
            Some(account.cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }

    fn sort_favorite_resources(
        &self,
        account: &VideoAccount<'_>,
        folder: NonZeroU64,
        order: &[ResourceId],
    ) -> Result<(), RequestError> {
        let csrf = account.csrf()?;
        let sort = order
            .iter()
            .map(|r| {
                let kind = match r.kind {
                    ResourceKind::Video => 2,
                    ResourceKind::Audio => 12,
                    ResourceKind::Episode => 24,
                    ResourceKind::Other(k) => k,
                };
                format!("{}:{kind}", r.id)
            })
            .collect::<Vec<_>>()
            .join(",");
        let body = format!("media_id={folder}&sort={sort}&csrf={csrf}");
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            "/x/v3/fav/resource/sort",
            Some(account.cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }

    fn set_favorite_resources(
        &self,
        account: &VideoAccount<'_>,
        resources: &[ResourceId],
        add: &[NonZeroU64],
        remove: &[NonZeroU64],
    ) -> Result<(), RequestError> {
        let csrf = account.csrf()?;
        let res_str = resources
            .iter()
            .map(|r| {
                let kind = match r.kind {
                    ResourceKind::Video => 2,
                    ResourceKind::Audio => 12,
                    ResourceKind::Episode => 24,
                    ResourceKind::Other(k) => k,
                };
                format!("{}:{kind}", r.id)
            })
            .collect::<Vec<_>>()
            .join(",");
        let add_ids = add
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let del_ids = remove
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let body = format!(
            "resources={res_str}&add_media_ids={add_ids}&del_media_ids={del_ids}&csrf={csrf}"
        );
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            "/x/v3/fav/resource/batch-deal",
            Some(account.cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }

    fn transfer_favorite_resources(
        &self,
        account: &VideoAccount<'_>,
        operation: Transfer,
        source: NonZeroU64,
        destination: NonZeroU64,
        resources: &[ResourceId],
    ) -> Result<(), RequestError> {
        let csrf = account.csrf()?;
        let res_str = resources
            .iter()
            .map(|r| {
                let kind = match r.kind {
                    ResourceKind::Video => 2,
                    ResourceKind::Audio => 12,
                    ResourceKind::Episode => 24,
                    ResourceKind::Other(k) => k,
                };
                format!("{}:{kind}", r.id)
            })
            .collect::<Vec<_>>()
            .join(",");
        let path = match operation {
            Transfer::Copy => "/x/v3/fav/resource/copy",
            Transfer::Move => "/x/v3/fav/resource/move",
        };
        let body = format!(
            "src_media_id={source}&tar_media_id={destination}&mid={}&resources={res_str}&platform=web&csrf={csrf}",
            account.mid
        );
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            path,
            Some(account.cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }

    fn set_favorite_subscription(
        &self,
        account: &VideoAccount<'_>,
        id: SubscriptionId,
        subscribed: bool,
    ) -> Result<(), RequestError> {
        let csrf = account.csrf()?;
        let (path, param, raw_id) = match (id, subscribed) {
            (SubscriptionId::Folder(fid), true) => ("/x/v3/fav/folder/fav", "media_id", fid),
            (SubscriptionId::Folder(fid), false) => ("/x/v3/fav/folder/unfav", "media_id", fid),
            (SubscriptionId::Season(sid), true) => ("/x/v3/fav/season/fav", "season_id", sid),
            (SubscriptionId::Season(sid), false) => ("/x/v3/fav/season/unfav", "season_id", sid),
        };
        let body = format!("{param}={raw_id}&csrf={csrf}");
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            path,
            Some(account.cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }

    fn share_favorite_folder(
        &self,
        _account: &VideoAccount<'_>,
        _folder: NonZeroU64,
        _text: &str,
    ) -> Result<(), RequestError> {
        Err(unsupported("分享收藏夹到动态"))
    }
}

impl FavoriteCategories for LiveRemote {
    fn favorite_entries(
        &self,
        category: FavoriteCategory,
        page: u64,
        owner: NonZeroU64,
        cookie: &HeaderValue,
        _csrf: Option<&str>,
    ) -> Result<FavoriteEntryPage, RequestError> {
        match category {
            FavoriteCategory::Pgc(kind, status) => {
                let follows =
                    self.pgc_follows(kind, page, owner, cookie, Some(status))?;
                let items = follows
                    .items
                    .into_iter()
                    .map(|f| FavoriteEntry {
                        title: f.card.title,
                        subtitle: f.progress_text.unwrap_or_default(),
                        cover: f.card.cover,
                        link: Url::parse(&f.card.target.address())
                            .ok()
                            .map(LinkTarget::Page),
                        action: Some(FavoriteEntryTarget::Pgc {
                            season: f.id,
                            status: f.status,
                        }),
                    })
                    .collect();
                Ok(FavoriteEntryPage {
                    items,
                    has_more: follows.has_next,
                })
            }
            _ => Ok(FavoriteEntryPage {
                items: Vec::new(),
                has_more: false,
            }),
        }
    }

    fn remove_favorite_entry(
        &self,
        account: &VideoAccount<'_>,
        entry: FavoriteEntryTarget,
    ) -> Result<(), RequestError> {
        match entry {
            FavoriteEntryTarget::Pgc { season, status } => {
                self.set_season_follow(season, status, FollowStatus::Unfollowed, account)
            }
            _ => Err(unsupported("移除该类型收藏项")),
        }
    }

    fn delete_notes(
        &self,
        _account: &VideoAccount<'_>,
        _kind: NoteKind,
        _ids: &[NonZeroU64],
    ) -> Result<(), RequestError> {
        Err(unsupported("删除笔记"))
    }
}

impl Library for LiveRemote {
    fn content_list(
        &self,
        list: List<'_>,
        keyword: &str,
        cursor: Option<&ListCursor>,
        cookie: &HeaderValue,
    ) -> Result<ListPage, RequestError> {
        match list {
            List::WatchLater(query) => {
                let pn = match cursor {
                    Some(ListCursor::Page(p)) => p.get(),
                    _ => 1,
                };
                let kw: String =
                    url::form_urlencoded::byte_serialize(keyword.trim().as_bytes()).collect();
                let asc = matches!(query.order, app_core::list::AddedOrder::Oldest);
                let viewed = match query.filter {
                    app_core::list::WatchLaterFilter::All => 0,
                    app_core::list::WatchLaterFilter::Unfinished => 2,
                };
                let path = format!(
                    "/x/v2/history/toview/web?ps=20&pn={pn}&key={kw}&viewed={viewed}&asc={asc}"
                );
                let (data, _) =
                    call_bili_json(&self.api_base, "api", "GET", &path, Some(cookie), None, false)?;
                let items: Vec<ListItem> = data
                    .get("list")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| {
                                let aid = v
                                    .get("aid")
                                    .and_then(parse_u64_field)
                                    .and_then(NonZeroU64::new)?;
                                let bvid = v
                                    .get("bvid")
                                    .and_then(Value::as_str)
                                    .and_then(Bvid::parse)
                                    .or_else(|| Bvid::from_aid(aid))?;
                                let progress_sec =
                                    v.get("progress").and_then(Value::as_i64).unwrap_or(0);
                                let progress = if progress_sec < 0 {
                                    Some(Progress::Completed)
                                } else if progress_sec > 0 {
                                    Some(Progress::Elapsed(Duration::from_secs(
                                        u64::try_from(progress_sec).unwrap_or(0),
                                    )))
                                } else {
                                    None
                                };
                                Some(ListItem {
                                    title: v.get("title")?.as_str()?.to_owned(),
                                    subtitle: v
                                        .get("owner")
                                        .and_then(|o| o.get("name"))
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_owned(),
                                    owner_id: v
                                        .get("owner")
                                        .and_then(|o| o.get("mid"))
                                        .and_then(parse_u64_field)
                                        .and_then(NonZeroU64::new),
                                    cover: v
                                        .get("pic")
                                        .and_then(Value::as_str)
                                        .and_then(|u| proxy_image_url(&self.media_base, u)),
                                    target: Some(LinkTarget::Video(VideoLink {
                                        id: VideoId::Bv(bvid),
                                        part: None,
                                        start: None,
                                    })),
                                    key: Some(ListKey::WatchLater(aid)),
                                    progress,
                                    duration: v
                                        .get("duration")
                                        .and_then(Value::as_u64)
                                        .map(Duration::from_secs),
                                    viewed_at: v
                                        .get("add_at")
                                        .and_then(Value::as_i64)
                                        .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0)),
                                    is_live: None,
                                    queueable: true,
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let count = data.get("count").and_then(Value::as_u64).unwrap_or(0);
                let next = (u64::from(pn).saturating_mul(20) < count && !items.is_empty())
                    .then(|| NonZeroU32::new(pn + 1).map(ListCursor::Page))
                    .flatten();
                Ok(ListPage {
                    items,
                    next,
                    categories: None,
                })
            }
            List::History(category) => {
                let mut path = if !keyword.trim().is_empty() {
                    let pn = match cursor {
                        Some(ListCursor::Page(p)) => p.get(),
                        _ => 1,
                    };
                    let kw: String =
                        url::form_urlencoded::byte_serialize(keyword.trim().as_bytes()).collect();
                    format!("/x/web-interface/history/search?pn={pn}&keyword={kw}&business=all")
                } else {
                    let mut p = String::from("/x/web-interface/history/cursor?ps=20");
                    if let Some(cat) = category {
                        p.push_str("&type=");
                        p.push_str(&cat.kind);
                    }
                    if let Some(ListCursor::History(pos)) = cursor {
                        p.push_str(&format!(
                            "&max={}&view_at={}",
                            pos.item_id, pos.viewed_at
                        ));
                    }
                    p
                };
                let (data, _) =
                    call_bili_json(&self.api_base, "api", "GET", &path, Some(cookie), None, false)?;
                let categories = data.get("tab").and_then(Value::as_array).map(|tabs| {
                    tabs.iter()
                        .filter_map(|t| {
                            Some(HistoryCategory {
                                kind: t.get("type")?.as_str()?.to_owned(),
                                name: t.get("name")?.as_str()?.to_owned(),
                            })
                        })
                        .collect()
                });
                let items: Vec<ListItem> = data
                    .get("list")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|row| {
                                let hist = row.get("history")?;
                                let business = hist
                                    .get("business")
                                    .and_then(Value::as_str)
                                    .unwrap_or("archive")
                                    .to_owned();
                                let oid = hist
                                    .get("oid")
                                    .and_then(parse_u64_field)
                                    .and_then(NonZeroU64::new)?;
                                let target = match business.as_str() {
                                    "archive" => hist
                                        .get("bvid")
                                        .and_then(Value::as_str)
                                        .and_then(Bvid::parse)
                                        .or_else(|| Bvid::from_aid(oid))
                                        .map(|b| {
                                            LinkTarget::Video(VideoLink {
                                                id: VideoId::Bv(b),
                                                part: None,
                                                start: None,
                                            })
                                        }),
                                    "pgc" => hist
                                        .get("epid")
                                        .and_then(parse_u64_field)
                                        .and_then(NonZeroU64::new)
                                        .map(SeasonLink::Episode)
                                        .or(Some(SeasonLink::Season(oid)))
                                        .and_then(|link| Url::parse(&link.address()).ok())
                                        .map(LinkTarget::Page),
                                    "live" => Url::parse(&format!("https://live.bilibili.com/{oid}"))
                                        .ok()
                                        .map(LinkTarget::Page),
                                    "article" => Some(LinkTarget::Page(ArticleSource::Read(oid).url())),
                                    _ => None,
                                };
                                let progress_sec =
                                    row.get("progress").and_then(Value::as_i64).unwrap_or(0);
                                let progress = if progress_sec < 0 {
                                    Some(Progress::Completed)
                                } else if progress_sec > 0 {
                                    Some(Progress::Elapsed(Duration::from_secs(
                                        u64::try_from(progress_sec).unwrap_or(0),
                                    )))
                                } else {
                                    None
                                };
                                Some(ListItem {
                                    title: row.get("title")?.as_str()?.to_owned(),
                                    subtitle: row
                                        .get("author_name")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_owned(),
                                    owner_id: row
                                        .get("author_mid")
                                        .and_then(parse_u64_field)
                                        .and_then(NonZeroU64::new),
                                    cover: row
                                        .get("cover")
                                        .and_then(Value::as_str)
                                        .and_then(|u| proxy_image_url(&self.media_base, u)),
                                    target,
                                    key: Some(ListKey::History(HistoryKey {
                                        business: business.clone(),
                                        kid: oid,
                                    })),
                                    progress,
                                    duration: row
                                        .get("duration")
                                        .and_then(Value::as_u64)
                                        .map(Duration::from_secs),
                                    viewed_at: row
                                        .get("view_at")
                                        .and_then(Value::as_i64)
                                        .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0)),
                                    is_live: (business == "live")
                                        .then(|| row.get("live_status").and_then(Value::as_u64) == Some(1)),
                                    queueable: business == "archive",
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let next = if !keyword.trim().is_empty() {
                    let has_more = data.get("has_more").and_then(Value::as_bool).unwrap_or(false);
                    let pn = match cursor {
                        Some(ListCursor::Page(p)) => p.get(),
                        _ => 1,
                    };
                    has_more
                        .then(|| NonZeroU32::new(pn + 1).map(ListCursor::Page))
                        .flatten()
                } else {
                    data.get("cursor").and_then(|c| {
                        let view_at = c
                            .get("view_at")
                            .and_then(parse_u64_field)
                            .and_then(NonZeroU64::new)?;
                        let max = c.get("max").and_then(parse_u64_field).unwrap_or(0);
                        let biz = match c.get("business").and_then(Value::as_str) {
                            Some("archive") => Some(HistoryBusiness::Video),
                            Some("pgc") => Some(HistoryBusiness::Season),
                            Some("live") => Some(HistoryBusiness::Live),
                            Some("article") => Some(HistoryBusiness::Article),
                            Some("article-list") => Some(HistoryBusiness::ArticleSeries),
                            _ => None,
                        };
                        (!items.is_empty()).then_some(ListCursor::History(HistoryPosition {
                            item_id: max,
                            viewed_at: view_at,
                            business: biz,
                        }))
                    })
                };
                path.clear();
                Ok(ListPage {
                    items,
                    next,
                    categories,
                })
            }
        }
    }

    fn history_paused(&self, cookie: &HeaderValue) -> Result<bool, RequestError> {
        let (data, _) = call_bili_json(
            &self.api_base,
            "api",
            "GET",
            "/x/v2/history/shadow?jsonp=jsonp",
            Some(cookie),
            None,
            false,
        )?;
        Ok(data.as_bool().unwrap_or(false))
    }

    fn set_history_paused(
        &self,
        cookie: &HeaderValue,
        csrf: &str,
        paused: bool,
    ) -> Result<(), RequestError> {
        let body = format!("switch={paused}&jsonp=jsonp&csrf={csrf}");
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            "/x/v2/history/shadow/set",
            Some(cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }

    fn delete_history(
        &self,
        cookie: &HeaderValue,
        csrf: &str,
        keys: &[HistoryKey],
    ) -> Result<(), RequestError> {
        for key in keys {
            let kid = format!("{}_{}", key.business, key.kid);
            let body = format!("kid={kid}&jsonp=jsonp&csrf={csrf}");
            call_bili_json(
                &self.api_base,
                "api",
                "POST",
                "/x/v2/history/delete",
                Some(cookie),
                Some(&body),
                false,
            )?;
        }
        Ok(())
    }

    fn clear_history(&self, cookie: &HeaderValue, csrf: &str) -> Result<(), RequestError> {
        let body = format!("jsonp=jsonp&csrf={csrf}");
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            "/x/v2/history/clear",
            Some(cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }

    fn watch_later_contains(
        &self,
        cookie: &HeaderValue,
        aid: NonZeroU64,
    ) -> Result<bool, RequestError> {
        let page = self.content_list(
            List::WatchLater(Default::default()),
            "",
            None,
            cookie,
        )?;
        Ok(page
            .items
            .iter()
            .any(|item| item.key == Some(ListKey::WatchLater(aid))))
    }

    fn delete_watch_later(
        &self,
        cookie: &HeaderValue,
        csrf: &str,
        aids: &[NonZeroU64],
    ) -> Result<(), RequestError> {
        let joined = aids
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let body = format!("resources={joined}&csrf={csrf}");
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            "/x/v2/history/toview/v2/dels",
            Some(cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }

    fn clear_watch_later(
        &self,
        cookie: &HeaderValue,
        csrf: &str,
        cleanup: WatchLaterCleanup,
    ) -> Result<(), RequestError> {
        let clean_type = match cleanup {
            WatchLaterCleanup::Invalid => 1,
            WatchLaterCleanup::Completed => 2,
            WatchLaterCleanup::All => 0,
        };
        let body = format!("clean_type={clean_type}&csrf={csrf}");
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            "/x/v2/history/toview/clear",
            Some(cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }

    fn transfer_watch_later(
        &self,
        cookie: &HeaderValue,
        csrf: &str,
        aids: &[NonZeroU64],
        destination: NonZeroU64,
        transfer: WatchLaterTransfer,
        uid: NonZeroU64,
    ) -> Result<(), RequestError> {
        let res = aids
            .iter()
            .map(|a| format!("{a}:2"))
            .collect::<Vec<_>>()
            .join(",");
        let path = match transfer {
            WatchLaterTransfer::Copy => "/x/v2/history/toview/copy",
            WatchLaterTransfer::Move => "/x/v2/history/toview/move",
        };
        let body = format!(
            "tar_media_id={destination}&mid={uid}&resources={res}&platform=web&csrf={csrf}"
        );
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            path,
            Some(cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }
}

impl SeasonCatalog for LiveRemote {
    fn season(
        &self,
        link: SeasonLink,
        cookie: Option<&HeaderValue>,
    ) -> Result<Season, RequestError> {
        let path = match link {
            SeasonLink::Season(id) => format!("/pgc/view/web/season?season_id={id}"),
            SeasonLink::Episode(id) => format!("/pgc/view/web/season?ep_id={id}"),
            SeasonLink::Media(id) => {
                let (mdata, _) = call_bili_json(
                    &self.api_base,
                    "api",
                    "GET",
                    &format!("/pgc/review/user?media_id={id}"),
                    cookie,
                    None,
                    false,
                )?;
                let sid = mdata
                    .get("media")
                    .and_then(|m| m.get("season_id"))
                    .and_then(parse_u64_field)
                    .and_then(NonZeroU64::new)
                    .ok_or_else(|| RequestError::Unavailable(String::from("未找到对应番剧。")))?;
                format!("/pgc/view/web/season?season_id={sid}")
            }
            SeasonLink::Course(_) | SeasonLink::Lesson(_) => {
                return Err(unsupported("课堂课程详情"));
            }
        };
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        let id = data
            .get("season_id")
            .and_then(parse_u64_field)
            .and_then(NonZeroU64::new)
            .ok_or_else(|| RequestError::InvalidResponse(String::from("缺少剧集 season_id。")))?;
        let raw_type = data.get("type").and_then(Value::as_u64).unwrap_or(1);
        let kind = match raw_type {
            1 | 4 => SeasonKind::Anime,
            _ => SeasonKind::Film,
        };
        let parse_ep = |e: &Value| -> Option<SeasonEpisode> {
            let eid = e
                .get("id")
                .or_else(|| e.get("ep_id"))
                .and_then(parse_u64_field)
                .and_then(NonZeroU64::new)?;
            let short = e.get("title").and_then(Value::as_str).unwrap_or("");
            let long = e.get("long_title").and_then(Value::as_str).unwrap_or("");
            let title = if long.is_empty() {
                short.to_owned()
            } else if short.is_empty() {
                long.to_owned()
            } else {
                format!("{short} {long}")
            };
            Some(SeasonEpisode {
                id: eid,
                title,
                cover: e
                    .get("cover")
                    .and_then(Value::as_str)
                    .and_then(|u| proxy_image_url(&self.media_base, u)),
                badge: e
                    .get("badge")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
                restriction: None,
                preview: None,
                aid: e.get("aid").and_then(parse_u64_field).and_then(NonZeroU64::new),
                bvid: e.get("bvid").and_then(Value::as_str).and_then(Bvid::parse),
                cid: e.get("cid").and_then(parse_u64_field).and_then(NonZeroU64::new),
                duration_ms: e.get("duration").and_then(Value::as_u64).unwrap_or(0),
            })
        };

        let mut sections = Vec::new();
        if let Some(eps) = data.get("episodes").and_then(Value::as_array) {
            let episodes: Vec<SeasonEpisode> = eps.iter().filter_map(parse_ep).collect();
            if !episodes.is_empty() {
                sections.push(EpisodeSection {
                    title: String::from("正片"),
                    episodes,
                });
            }
        }
        if let Some(secs) = data.get("section").and_then(Value::as_array) {
            for sec in secs {
                let episodes: Vec<SeasonEpisode> = sec
                    .get("episodes")
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(parse_ep).collect())
                    .unwrap_or_default();
                if !episodes.is_empty() {
                    sections.push(EpisodeSection {
                        title: sec
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or("花絮")
                            .to_owned(),
                        episodes,
                    });
                }
            }
        }
        let selected = match link {
            SeasonLink::Episode(target_ep) => sections.iter().enumerate().find_map(|(si, sec)| {
                sec.episodes
                    .iter()
                    .position(|e| e.id == target_ep)
                    .map(|ei| (si, ei))
            }),
            _ => (!sections.is_empty()).then_some((0, 0)),
        };
        let rating = data.get("rating").and_then(|r| {
            Some(Rating {
                score: r.get("score")?.as_f64()? as f32,
                count: r.get("count").and_then(Value::as_u64),
            })
        });
        let seasons = data
            .get("seasons")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|s| {
                        Some(SeasonChoice {
                            progress: None,
                            id: s
                                .get("season_id")
                                .and_then(parse_u64_field)
                                .and_then(NonZeroU64::new)?,
                            title: s
                                .get("season_title")
                                .or_else(|| s.get("title"))
                                .and_then(Value::as_str)?
                                .to_owned(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        Ok(Season {
            id,
            kind,
            category: u8::try_from(raw_type).ok().and_then(NonZeroU8::new),
            media_id: data
                .get("media_id")
                .and_then(parse_u64_field)
                .and_then(NonZeroU64::new),
            title: data
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("番剧")
                .to_owned(),
            subtitle: data
                .get("subtitle")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            description: data
                .get("evaluate")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            cover: data
                .get("cover")
                .and_then(Value::as_str)
                .and_then(|u| proxy_image_url(&self.media_base, u)),
            areas: data
                .get("areas")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|a| a.get("name").and_then(Value::as_str).map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            styles: data
                .get("styles")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|s| s.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            rating,
            stats: SeasonStats {
                views: data
                    .get("stat")
                    .and_then(|s| s.get("views"))
                    .and_then(Value::as_u64),
                danmakus: data
                    .get("stat")
                    .and_then(|s| s.get("danmakus"))
                    .and_then(Value::as_u64),
                follow_text: data
                    .get("stat")
                    .and_then(|s| s.get("follow_text"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            },
            update: data
                .get("new_ep")
                .and_then(|n| n.get("desc"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            published: data
                .get("publish")
                .and_then(|p| p.get("pub_time_show"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            seasons,
            sections,
            selected,
            resume: None,
            viewing: SeasonViewing {
                history: EpisodeHistory::default(),
                earlier_season: false,
                start: None,
            },
            owner: None,
        })
    }

    fn related_seasons(
        &self,
        season_id: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<RelatedSeason>, RequestError> {
        let path = format!("/pgc/season/web/related/recommend?season_id={season_id}");
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        Ok(data
            .get("season")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|s| {
                        Some(RelatedSeason {
                            season_id: s
                                .get("season_id")
                                .and_then(parse_u64_field)
                                .and_then(NonZeroU64::new)?,
                            title: s.get("title")?.as_str()?.to_owned(),
                            cover: s
                                .get("cover")
                                .and_then(Value::as_str)
                                .and_then(|u| proxy_image_url(&self.media_base, u)),
                            rating_score: s
                                .get("rating")
                                .and_then(|r| r.get("score"))
                                .and_then(Value::as_f64)
                                .map(|v| v as f32),
                            badge: s
                                .get("badge")
                                .and_then(Value::as_str)
                                .filter(|b| !b.is_empty())
                                .map(str::to_owned),
                            subtitle: s
                                .get("new_ep")
                                .and_then(|n| n.get("index_show"))
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                            stat: None,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }
}

impl Seasons for LiveRemote {
    fn season_follow(
        &self,
        season: NonZeroU64,
        account: &VideoAccount<'_>,
    ) -> Result<FollowStatus, RequestError> {
        let path = format!("/pgc/view/web/season/user/status?season_id={season}");
        let (data, _) = call_bili_json(
            &self.api_base,
            "api",
            "GET",
            &path,
            Some(account.cookie),
            None,
            false,
        )?;
        if data.get("follow").and_then(Value::as_u64) != Some(1) {
            return Ok(FollowStatus::Unfollowed);
        }
        Ok(match data.get("follow_status").and_then(Value::as_u64) {
            Some(1) => FollowStatus::Plan,
            Some(3) => FollowStatus::Finished,
            _ => FollowStatus::Watching,
        })
    }

    fn set_season_follow(
        &self,
        season: NonZeroU64,
        previous: FollowStatus,
        next: FollowStatus,
        account: &VideoAccount<'_>,
    ) -> Result<(), RequestError> {
        let csrf = account.csrf()?;
        let (path, body) = match (previous, next) {
            (_, FollowStatus::Unfollowed) => (
                "/pgc/web/follow/del",
                format!("season_id={season}&csrf={csrf}"),
            ),
            (FollowStatus::Unfollowed, _) => (
                "/pgc/web/follow/add",
                format!("season_id={season}&csrf={csrf}"),
            ),
            (_, status) => {
                let code = match status {
                    FollowStatus::Plan => 1,
                    FollowStatus::Watching => 2,
                    FollowStatus::Finished => 3,
                    FollowStatus::Unfollowed => 0,
                };
                (
                    "/pgc/web/follow/status/update",
                    format!("season_id={season}&status={code}&csrf={csrf}"),
                )
            }
        };
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            path,
            Some(account.cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }

    fn season_episode_relation(
        &self,
        episode: NonZeroU64,
        account: &VideoAccount<'_>,
    ) -> Result<Relation, RequestError> {
        let path = format!("/pgc/season/episode/community?ep_id={episode}");
        let (data, _) = call_bili_json(
            &self.api_base,
            "api",
            "GET",
            &path,
            Some(account.cookie),
            None,
            false,
        )?;
        Ok(Relation {
            vote: if data.get("like").and_then(Value::as_u64) == Some(1) {
                VideoVote::Like
            } else {
                VideoVote::None
            },
            coins: u8::try_from(data.get("coin_number").and_then(Value::as_u64).unwrap_or(0))
                .unwrap_or(0),
            favorited: data.get("favorite").and_then(Value::as_u64) == Some(1),
            season_favored: None,
        })
    }

    fn triple_season_episode(
        &self,
        _episode: NonZeroU64,
        _account: &VideoAccount<'_>,
    ) -> Result<TripleOutcome, RequestError> {
        Err(unsupported("番剧分集一键三连"))
    }
}

impl SeasonDirectory for LiveRemote {
    fn pgc_recommendations(
        &self,
        kind: BrowseKind,
        page: NonZeroU32,
        cookie: Option<&HeaderValue>,
    ) -> Result<CardPage, RequestError> {
        let season_type = match kind {
            BrowseKind::Anime => 1,
            BrowseKind::Film => 2,
        };
        let path = format!(
            "/pgc/season/index/result?st={season_type}&order=3&season_version=-1&spoken_language_type=-1&area=-1&is_finish=-1&copyright=-1&season_status=-1&season_month=-1&year=-1&style_id=-1&sort=0&page={page}&season_type={season_type}&pagesize=20&type=1"
        );
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        let cards = data
            .get("list")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(|s| self.parse_pgc_card(s)).collect())
            .unwrap_or_default();
        Ok(CardPage {
            cards,
            has_next: data.get("has_next").and_then(Value::as_u64) == Some(1),
        })
    }

    fn pgc_watch_page(
        &self,
        _after: Option<HistoryPosition>,
        _cookie: &HeaderValue,
    ) -> Result<PgcWatchPage, RequestError> {
        Ok(PgcWatchPage {
            scanned: 0,
            items: Vec::new(),
            next: None,
        })
    }

    fn pgc_index_filters(
        &self,
        category: IndexCategory,
        cookie: Option<&HeaderValue>,
    ) -> Result<IndexFilters, RequestError> {
        let st = match category {
            IndexCategory::Anime => 1,
            IndexCategory::Film(FilmCategory::Movie) => 2,
            IndexCategory::Film(FilmCategory::Documentary) => 3,
            IndexCategory::Film(FilmCategory::Series) => 5,
            IndexCategory::Film(FilmCategory::Variety) => 7,
            IndexCategory::Film(FilmCategory::All) => 2,
        };
        let path = format!("/pgc/season/index/condition?season_type={st}&type=1");
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        let mut groups = Vec::new();
        if let Some(orders) = data.get("order").and_then(Value::as_array) {
            let opts: Vec<IndexOption> = orders
                .iter()
                .filter_map(|o| {
                    Some(IndexOption {
                        name: o.get("name")?.as_str()?.to_owned(),
                        keyword: o.get("field")?.as_str()?.to_owned(),
                        sort: o.get("sort").and_then(Value::as_str).map(str::to_owned),
                    })
                })
                .collect();
            if let Some(g) = IndexGroup::new(String::from("排序"), IndexField::Order, opts) {
                groups.push(g);
            }
        }
        if let Some(filters) = data.get("filter").and_then(Value::as_array) {
            for f in filters {
                let Some(name) = f.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let Some(field_str) = f.get("field").and_then(Value::as_str) else {
                    continue;
                };
                let field = match field_str {
                    "area" => IndexField::Region,
                    "style_id" => IndexField::Style,
                    "year" => IndexField::Year,
                    "release_date" => IndexField::ReleaseDate,
                    "season_status" | "is_finish" => IndexField::Status,
                    "season_version" => IndexField::Version,
                    other => IndexField::Filter(other.to_owned()),
                };
                let opts: Vec<IndexOption> = f
                    .get("values")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| {
                                Some(IndexOption {
                                    name: v.get("name")?.as_str()?.to_owned(),
                                    keyword: v.get("keyword")?.as_str()?.to_owned(),
                                    sort: None,
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(g) = IndexGroup::new(name.to_owned(), field, opts) {
                    groups.push(g);
                }
            }
        }
        Ok(IndexFilters(groups))
    }

    fn pgc_index_page(
        &self,
        category: IndexCategory,
        filters: &IndexFilters,
        page: NonZeroU32,
        cookie: Option<&HeaderValue>,
    ) -> Result<CardPage, RequestError> {
        let st = match category {
            IndexCategory::Anime => 1,
            IndexCategory::Film(FilmCategory::Movie) => 2,
            IndexCategory::Film(FilmCategory::Documentary) => 3,
            IndexCategory::Film(FilmCategory::Series) => 5,
            IndexCategory::Film(FilmCategory::Variety) => 7,
            IndexCategory::Film(FilmCategory::All) => 2,
        };
        let mut params = vec![
            (String::from("st"), st.to_string()),
            (String::from("season_type"), st.to_string()),
            (String::from("type"), String::from("1")),
            (String::from("page"), page.to_string()),
            (String::from("pagesize"), String::from("20")),
        ];
        for group in &filters.0 {
            let opt = group.selected_option();
            let key = match group.field() {
                IndexField::Order => "order",
                IndexField::Region => "area",
                IndexField::Style => "style_id",
                IndexField::Year => "year",
                IndexField::ReleaseDate => "release_date",
                IndexField::Status => "season_status",
                IndexField::Version => "season_version",
                IndexField::Filter(raw) => raw.as_str(),
            };
            params.push((key.to_owned(), opt.keyword.clone()));
            if let Some(sort) = &opt.sort {
                params.push((String::from("sort"), sort.clone()));
            }
        }
        let query = params
            .into_iter()
            .map(|(k, v)| {
                let enc: String = url::form_urlencoded::byte_serialize(v.as_bytes()).collect();
                format!("{k}={enc}")
            })
            .collect::<Vec<_>>()
            .join("&");
        let path = format!("/pgc/season/index/result?{query}");
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        let cards = data
            .get("list")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(|s| self.parse_pgc_card(s)).collect())
            .unwrap_or_default();
        Ok(CardPage {
            cards,
            has_next: data.get("has_next").and_then(Value::as_u64) == Some(1),
        })
    }

    fn pgc_follows(
        &self,
        kind: BrowseKind,
        page: u64,
        uid: NonZeroU64,
        cookie: &HeaderValue,
        status: Option<FollowStatus>,
    ) -> Result<FollowPage, RequestError> {
        let pn = page.max(1);
        let type_code = match kind {
            BrowseKind::Anime => 1,
            BrowseKind::Film => 2,
        };
        let status_code = match status {
            Some(FollowStatus::Plan) => 1,
            Some(FollowStatus::Watching) => 2,
            Some(FollowStatus::Finished) => 3,
            _ => 0,
        };
        let path = format!(
            "/x/space/bangumi/follow/list?type={type_code}&follow_status={status_code}&pn={pn}&ps=15&vmid={uid}"
        );
        let (data, _) =
            call_bili_json(&self.api_base, "api", "GET", &path, Some(cookie), None, false)?;
        let items: Vec<FollowedSeason> = data
            .get("list")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|s| {
                        let card = self.parse_pgc_card(s)?;
                        let id = card.season_id?;
                        let st = match s.get("follow_status").and_then(Value::as_u64) {
                            Some(1) => FollowStatus::Plan,
                            Some(3) => FollowStatus::Finished,
                            _ => FollowStatus::Watching,
                        };
                        Some(FollowedSeason {
                            id,
                            card,
                            status: st,
                            total: s
                                .get("total_count")
                                .and_then(Value::as_u64)
                                .and_then(|n| u32::try_from(n).ok())
                                .and_then(NonZeroU32::new),
                            latest: None,
                            ongoing: s.get("is_finish").and_then(Value::as_u64) == Some(0),
                            unread: false,
                            updated_at: None,
                            position: None,
                            watch: None,
                            meta: None,
                            progress_text: s
                                .get("progress")
                                .and_then(Value::as_str)
                                .filter(|p| !p.is_empty())
                                .map(str::to_owned),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let total = data.get("total").and_then(Value::as_u64);
        let has_next = total.is_some_and(|t| pn.saturating_mul(15) < t);
        Ok(FollowPage {
            items,
            has_next,
            total,
        })
    }
}

impl Reviews for LiveRemote {
    fn pgc_reviews(
        &self,
        media_id: NonZeroU64,
        kind: ReviewKind,
        sort: ReviewSort,
        _cursor: Option<&ReviewCursor>,
        cookie: Option<&HeaderValue>,
    ) -> Result<ReviewPage, RequestError> {
        let endpoint = match kind {
            ReviewKind::Short => "/pgc/review/short/list",
            ReviewKind::Long => "/pgc/review/long/list",
        };
        let sort_code = match sort {
            ReviewSort::Default => 0,
            ReviewSort::Newest => 1,
        };
        let path = format!("{endpoint}?media_id={media_id}&ps=20&sort={sort_code}");
        let (data, _) = call_bili_json(&self.api_base, "api", "GET", &path, cookie, None, false)?;
        let items: Vec<Review> = data
            .get("list")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|r| {
                        let author = r.get("author");
                        let score = r.get("score").and_then(Value::as_u64).and_then(|s| match s {
                            1..=2 => Some(ReviewScore::One),
                            3..=4 => Some(ReviewScore::Two),
                            5..=6 => Some(ReviewScore::Three),
                            7..=8 => Some(ReviewScore::Four),
                            9..=10 => Some(ReviewScore::Five),
                            _ => None,
                        });
                        Review {
                            id: None,
                            author_id: author
                                .and_then(|a| a.get("mid"))
                                .and_then(parse_u64_field)
                                .and_then(NonZeroU64::new),
                            author: author
                                .and_then(|a| a.get("uname"))
                                .and_then(Value::as_str)
                                .unwrap_or("用户")
                                .to_owned(),
                            avatar: author
                                .and_then(|a| a.get("avatar"))
                                .and_then(Value::as_str)
                                .and_then(|u| proxy_image_url(&self.media_base, u)),
                            likes: r
                                .get("stat")
                                .and_then(|s| s.get("likes"))
                                .and_then(Value::as_u64),
                            title: r
                                .get("title")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned),
                            content: r
                                .get("content")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            date: r
                                .get("ctime")
                                .and_then(Value::as_i64)
                                .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0))
                                .map(|dt| dt.format("%Y-%m-%d").to_string()),
                            score,
                            article: r
                                .get("article_id")
                                .and_then(parse_u64_field)
                                .and_then(NonZeroU64::new)
                                .map(ArticleSource::Read),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(ReviewPage {
            items,
            next: None,
            total: data.get("total").and_then(Value::as_u64),
        })
    }

    fn own_pgc_short_review(
        &self,
        _media_id: NonZeroU64,
        _cookie: &HeaderValue,
    ) -> Result<Option<OwnShortReview>, RequestError> {
        Ok(None)
    }

    fn submit_pgc_short_review(
        &self,
        _media_id: NonZeroU64,
        _action: ShortReviewAction,
        _score: ReviewScore,
        _content: String,
        _cookie: &HeaderValue,
        _csrf: &str,
    ) -> Result<Option<OwnShortReview>, RequestError> {
        Err(unsupported("发表番剧短评"))
    }
}

impl LiveEvents for LiveRemote {
    fn live_events(
        &self,
        _room: NonZeroU64,
        _user: Option<NonZeroU64>,
        _cookie: Option<HeaderValue>,
    ) -> async_channel::Receiver<Events> {
        let (_tx, rx) = async_channel::bounded(1);
        rx
    }
}

impl WatchRemote for LiveRemote {
    fn recent_watch_page(
        &self,
        _after: Option<HistoryPosition>,
        _cookie: &HeaderValue,
    ) -> Result<RecentWatchPage, RequestError> {
        Ok(RecentWatchPage {
            entries: RecentWatches::default(),
            next: None,
        })
    }

    fn read_watch_point(
        &self,
        _uid: NonZeroU64,
        _bvid: &Bvid,
        _cid: NonZeroU64,
        _cookie: &HeaderValue,
    ) -> Result<Option<WatchPoint>, RequestError> {
        Ok(None)
    }

    fn read_season_progress(
        &self,
        _target: SeasonWatch,
        _cookie: &HeaderValue,
    ) -> Result<Option<Progress>, RequestError> {
        Ok(None)
    }

    fn report_watch(
        &self,
        report: &WatchReport,
        cookie: &HeaderValue,
        csrf: &str,
    ) -> Result<(), RequestError> {
        let secs = match report.point.progress {
            WatchProgress::Completed => -1_i64,
            WatchProgress::At(d) => i64::try_from(d.as_secs()).unwrap_or(0),
        };
        let body = format!(
            "aid={}&cid={}&progress={secs}&platform=web&csrf={csrf}",
            report.aid, report.point.cid
        );
        call_bili_json(
            &self.api_base,
            "api",
            "POST",
            "/x/v2/history/report",
            Some(cookie),
            Some(&body),
            false,
        )
        .map(|_| ())
    }
}

impl Segments for LiveRemote {
    fn community_segments(
        &self,
        _server: &Url,
        _bvid: &Bvid,
        _cid: NonZeroU64,
        _refresh: bool,
    ) -> Result<Vec<CommunitySegment>, ConnectionError> {
        Ok(Vec::new())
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
        Err(unsupported("空降助手投票"))
    }
    fn submit_segments(
        &self,
        _server: &str,
        _user_id: &str,
        _bvid: &Bvid,
        _cid: NonZeroU64,
        _duration: f64,
        _segments: &[SegmentSpec],
    ) -> Result<(), RequestError> {
        Err(unsupported("提交空降片段"))
    }
}

impl LinkResolver for LiveRemote {
    fn web_preview(&self, _url: &Url) -> Option<WebPreview> {
        None
    }

    fn resolve_short_link(&self, input: &Url) -> Result<LinkTarget, RequestError> {
        let host = input
            .host_str()
            .ok_or_else(|| RequestError::InvalidResponse(String::from("无效的短链接。")))?;
        let mut path = format!("/{host}{}", input.path());
        if let Some(q) = input.query() {
            path.push('?');
            path.push_str(q);
        }
        let (data, _) =
            call_bili_json(&self.api_base, "shortlink", "GET", &path, None, None, false)?;
        let resolved = data
            .get("url")
            .and_then(Value::as_str)
            .ok_or_else(|| RequestError::InvalidResponse(String::from("无法解析短链接目标。")))?;
        LinkTarget::from_web(resolved)
            .ok_or_else(|| RequestError::Unavailable(String::from("短链接指向了不支持的页面。")))
    }
}

struct LiveTransport;
impl MediaTransport for LiveTransport {
    fn request(
        &self,
        _url: &str,
        _referer: &str,
        _start: u64,
        _end: Option<u64>,
    ) -> Result<MediaResponse, String> {
        Err(String::from("浏览器端不支持离线下载流传输"))
    }
}

impl Downloads for LiveRemote {
    fn download_catalog(
        &self,
        _source: &DownloadSource,
        _cookie: Option<&HeaderValue>,
    ) -> Result<DownloadCatalog, RequestError> {
        Err(unsupported("离线下载"))
    }
    fn download_streams(
        &self,
        _episode: &DownloadEpisode,
        _quality: u32,
        _cookie: Option<&HeaderValue>,
    ) -> Result<DownloadStreams, RequestError> {
        Err(unsupported("离线下载"))
    }
}

impl OfflineDownloads for LiveRemote {
    fn download_danmaku(
        &self,
        _episode: &DownloadEpisode,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Vec<u8>, RequestError> {
        Err(unsupported("离线下载"))
    }
    fn download_play_info(
        &self,
        _episode: &DownloadEpisode,
        _cookie: Option<&HeaderValue>,
    ) -> Result<PlayInfo, RequestError> {
        Err(unsupported("离线下载"))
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
        Box::new(LiveTransport)
    }
}

impl InteractiveVideo for LiveRemote {
    fn interaction(
        &self,
        _bvid: Bvid,
        _cid: NonZeroU64,
        _cookie: Option<&HeaderValue>,
    ) -> Result<(Graph, Node), RequestError> {
        Err(unsupported("互动视频分支"))
    }
    fn interaction_node(
        &self,
        _graph: &Graph,
        _edge: Option<NonZeroU64>,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Node, RequestError> {
        Err(unsupported("互动视频分支"))
    }
}

impl Casting for LiveRemote {
    fn cast_media(
        &self,
        _bvid: &Bvid,
        _cid: NonZeroU64,
        _episode: Option<PlaybackEpisode>,
        _quality: u32,
        _cookie: Option<&HeaderValue>,
    ) -> Result<Media, RequestError> {
        Err(unsupported("局域网投屏"))
    }
    fn discover_cast_devices(&self, _protocol: Protocol) -> Result<Vec<Device>, String> {
        Ok(Vec::new())
    }
}

impl Updates for LiveRemote {
    fn download_component(&self, _tag: &str, _name: &str) -> Result<Box<dyn Read>, String> {
        Err(String::from("浏览器端不支持组件下载"))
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

impl Sessions for LiveRemote {
    fn messages(
        &self,
        session: Session,
        buvid: Option<Buvid>,
    ) -> app_core::messages::MessagesClient {
        Arc::new(LiveMessagesSession {
            api_base: self.api_base.clone(),
            media_base: self.media_base.clone(),
            session,
            buvid,
        })
    }

    fn space(
        &self,
        session: Option<Session>,
        buvid: Option<Buvid>,
    ) -> app_core::space::SpaceClient {
        Arc::new(LiveSpaceSession {
            api_base: self.api_base.clone(),
            media_base: self.media_base.clone(),
            session,
            buvid,
        })
    }

    fn own_space(
        &self,
        session: Session,
        buvid: Option<Buvid>,
    ) -> app_core::space::account::OwnSpace {
        Arc::new(LiveOwnSpaceSession {
            api_base: self.api_base.clone(),
            media_base: self.media_base.clone(),
            session,
            buvid,
        })
    }

    fn live(
        &self,
        session: Option<&Session>,
        buvid: Option<&Buvid>,
    ) -> app_core::live_interaction::LiveClient {
        Arc::new(LiveInteractionSession {
            api_base: self.api_base.clone(),
            session: session.cloned(),
            buvid: buvid.cloned(),
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn parse_danmaku_rows_accepts_proxy_envelope_and_string_ids() {
        let body = r#"{"code":0,"message":"0","data":[{"time":3.5,"mode":5,"size":25,"color":16711680,"sentAt":1700000000,"pool":0,"senderHash":"12ab34cd","id":"9876543210123","text":"前方高能"}]}"#;
        let parsed = parse_danmaku_rows(body);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id.get(), 9876543210123);
        assert_eq!(parsed[0].mode, DanmakuMode::Top);
        assert_eq!(parsed[0].color, 0xFF0000);
        assert_eq!(parsed[0].text, "前方高能");
    }

    #[test]
    fn parse_danmaku_rows_still_accepts_bare_array() {
        let body = r#"[{"time":1.2,"mode":1,"size":25,"color":16777215,"id":42,"text":"hello"}]"#;
        let parsed = parse_danmaku_rows(body);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id.get(), 42);
        assert_eq!(parsed[0].text, "hello");
    }
}
