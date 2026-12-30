use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU64,
    path::Path,
    time::Duration,
};

use app_core::{
    RequestError,
    accounts::{Account, Buvid, Session},
    comments::Emote,
    dynamics::{FeedPage, Source as DynamicSource},
    favorites::{FavoritePage, FavoriteResource, ResourceId, ResourceKind},
    links::{Bvid, LinkTarget, VideoId, VideoLink},
    live_events::LiveDanmaku,
    live_interaction::{
        LiveInteraction, LiveLike, MedalDisplay, MedalDisplayOption, MedalPage, OutgoingDanmaku,
        PendingTrace, RankEntry, RankPeriod, ReportReason as LiveReportReason, ShieldEdit,
        ShieldUser, Shields, TraceSession,
    },
    messages::{
        AssistantCursor, AssistantPage, ChatSettings, Conversation, ConversationId, EmoteSource,
        History as ChatHistory, HistoryCursor, Inbox, InboxCursor, InboxEntry, InboxMenu,
        LikeCursor, LikePage, Message, MessageBody, MessageKeywords, MessagePreference,
        MessagesSession, NoticeActor, NoticeCursor, NoticeKind, NoticePage, NoticeSubject,
        Notification, Outgoing as OutgoingMessage, ReadReceipt, ReportReason as MessageReportReason,
        SessionGroup, SystemNoticeSegment, UnreadCounts,
    },
    space::{
        SpaceSession, UserLevel,
        account::{
            BalanceRecord, CoinBalance, LoginDevice, LoginRecord, Membership, MembershipTier,
            OwnSpaceSession, PrivacyKey, PrivacySetting, Profile as AccountProfile, ProfileFields,
            ProfileSummary, Sex,
        },
        content::{
            CollectionId, ContentItem, ContentKind, ContentPage, Cursor as SpaceCursor, ItemTarget,
            Live as SpaceLive, Medal as SpaceMedal, Profile as SpaceProfile, SpaceTab,
            Tab as SpaceTabDef, VideoMetadata,
        },
        relations::{
            ConnectionEdit, FollowGroup, FollowState, GroupId, RelationBatchResult, RelationEdit,
            RelationList, RelationPage, RelationUser, Relationship, RelationshipChange,
        },
    },
    streams::LiveArea,
};
use chrono::{DateTime, Utc};
use http::HeaderValue;
use serde_json::{Value, json};

use crate::live::{
    call_bili_json_opts, parse_duration_text, parse_dynamic_feed_items, parse_u64_field,
    proxy_image_url, strip_html_tags,
};

fn browser_unsupported(feature: &str) -> RequestError {
    RequestError::Unavailable(format!("浏览器端暂不支持{feature}。"))
}

fn require_cookie_and_csrf(
    session: Option<&Session>,
    buvid: Option<&Buvid>,
) -> Result<(HeaderValue, String), RequestError> {
    let sess = session.ok_or_else(|| RequestError::SignIn(String::from("请先登录 B 站账号。")))?;
    let csrf = sess
        .csrf()
        .map(str::to_owned)
        .ok_or_else(|| RequestError::SignIn(String::from("缺少账号 CSRF 凭据，请重新登录。")))?;
    Ok((sess.cookie_header(buvid), csrf))
}

fn parse_relationship_json(data: &Value) -> Relationship {
    let attribute = data.get("attribute").and_then(Value::as_u64).unwrap_or(0);
    let state = match attribute {
        1 => FollowState::Quiet,
        2 => FollowState::Following,
        6 => FollowState::Mutual,
        128 => FollowState::Blocked,
        _ => FollowState::None,
    };
    let special = data.get("special").and_then(Value::as_u64) == Some(1);
    let followed_at = data.get("mtime").and_then(Value::as_i64).filter(|&t| t > 0);
    let groups = data
        .get("tag")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_i64().map(GroupId))
                .collect()
        })
        .unwrap_or_default();
    Relationship {
        state,
        special,
        followed_at,
        groups,
    }
}

fn format_unix_ts(ts: i64) -> String {
    DateTime::<Utc>::from_timestamp(ts, 0)
        .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

pub(crate) struct LiveSpaceSession {
    pub api_base: String,
    pub media_base: String,
    pub session: Option<Session>,
    pub buvid: Option<Buvid>,
}

impl LiveSpaceSession {
    fn cookie(&self) -> Option<HeaderValue> {
        self.session.as_ref().map(|s| s.cookie_header(self.buvid.as_ref()))
    }

    fn space_referer(uid: NonZeroU64) -> String {
        format!("https://space.bilibili.com/{uid}/")
    }

    fn fetch_videos(
        &self,
        uid: NonZeroU64,
        keyword: &str,
        page: u64,
    ) -> Result<ContentPage, RequestError> {
        let pn = page.max(1);
        let kw: String = url::form_urlencoded::byte_serialize(keyword.trim().as_bytes()).collect();
        let path = format!(
            "/x/space/wbi/arc/search?mid={uid}&ps=30&pn={pn}&order=pubdate&keyword={kw}"
        );
        let referer = Self::space_referer(uid);
        let cookie = self.cookie();
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            &path,
            cookie.as_ref(),
            None,
            true,
            false,
            Some(&referer),
        )?;
        let list = data
            .get("list")
            .and_then(|l| l.get("vlist"))
            .and_then(Value::as_array);
        let items: Vec<ContentItem> = list
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| {
                        let bvid = v.get("bvid").and_then(Value::as_str).and_then(Bvid::parse)?;
                        let title = strip_html_tags(
                            v.get("title").and_then(Value::as_str).unwrap_or("视频"),
                        );
                        let duration = v
                            .get("length")
                            .and_then(Value::as_str)
                            .and_then(parse_duration_text)
                            .map(Duration::from_secs);
                        Some(ContentItem {
                            article_id: None,
                            title,
                            description: v
                                .get("description")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            image: v
                                .get("pic")
                                .and_then(Value::as_str)
                                .and_then(|u| proxy_image_url(&self.media_base, u)),
                            target: ItemTarget::Link(LinkTarget::Video(VideoLink {
                                id: VideoId::Bv(bvid),
                                part: None,
                                start: None,
                            })),
                            video_metadata: Some(VideoMetadata {
                                creator: v
                                    .get("author")
                                    .and_then(Value::as_str)
                                    .map(str::to_owned),
                                duration,
                                views: v.get("play").and_then(parse_u64_field),
                                published_at: v
                                    .get("created")
                                    .and_then(Value::as_i64)
                                    .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0)),
                            }),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let total = data
            .get("page")
            .and_then(|p| p.get("count"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let has_next = pn.saturating_mul(30) < total && !items.is_empty();
        Ok(ContentPage {
            items,
            next: has_next.then(|| SpaceCursor::next(pn, None)),
        })
    }
}

impl SpaceSession for LiveSpaceSession {
    fn relationship(
        &self,
        _owner: NonZeroU64,
        target: NonZeroU64,
    ) -> Result<Relationship, RequestError> {
        let cookie = self.cookie();
        if cookie.is_none() {
            return Ok(Relationship::default());
        }
        let path = format!("/x/relation?fid={target}");
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            &path,
            cookie.as_ref(),
            None,
            false,
            false,
            None,
        )?;
        Ok(parse_relationship_json(&data))
    }

    fn followed_users(
        &self,
        _owner: NonZeroU64,
        targets: &[NonZeroU64],
    ) -> Result<BTreeSet<NonZeroU64>, RequestError> {
        let cookie = self.cookie();
        if cookie.is_none() || targets.is_empty() {
            return Ok(BTreeSet::new());
        }
        let mut out = BTreeSet::new();
        for chunk in targets.chunks(20) {
            let fids = chunk
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(",");
            let path = format!("/x/relation/relations?fids={fids}");
            if let Ok((data, _)) = call_bili_json_opts(
                &self.api_base,
                "api",
                "GET",
                &path,
                cookie.as_ref(),
                None,
                false,
                false,
                None,
            ) && let Some(map) = data.as_object()
            {
                for (k, v) in map {
                    if let Ok(raw) = k.parse::<u64>()
                        && let Some(uid) = NonZeroU64::new(raw)
                        && parse_relationship_json(v).follows()
                    {
                        out.insert(uid);
                    }
                }
            }
        }
        Ok(out)
    }

    fn followed_by(&self, owner: NonZeroU64, target: NonZeroU64) -> Result<bool, RequestError> {
        let rel = self.relationship(owner, target)?;
        Ok(rel.state == FollowState::Mutual)
    }

    fn relation_list(
        &self,
        target: &RelationList,
        page: NonZeroU64,
    ) -> Result<RelationPage, RequestError> {
        let cookie = self.cookie();
        let (path, key) = match target {
            RelationList::Following { uid, .. } => (
                format!("/x/relation/followings?vmid={uid}&pn={page}&ps=20&order=desc"),
                "list",
            ),
            RelationList::Fans(uid) | RelationList::MutualFans(uid) => (
                format!("/x/relation/followers?vmid={uid}&pn={page}&ps=20&order=desc"),
                "list",
            ),
            RelationList::Mutual(uid) => (
                format!("/x/relation/same/followings?vmid={uid}&pn={page}&ps=20"),
                "list",
            ),
            RelationList::Group { group, .. } => (
                format!("/x/relation/tag?tagid={}&pn={page}&ps=20", group.0),
                "",
            ),
            RelationList::Blacklist => (format!("/x/relation/blacks?pn={page}&ps=20"), "list"),
            RelationList::QuietFollowing(_) => {
                (format!("/x/relation/whispers?pn={page}&ps=20"), "list")
            }
            RelationList::SearchFollowing { owner, name } => {
                let kw: String =
                    url::form_urlencoded::byte_serialize(name.trim().as_bytes()).collect();
                (
                    format!(
                        "/x/relation/followings/search?vmid={owner}&pn={page}&ps=20&name={kw}"
                    ),
                    "list",
                )
            }
        };
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            &path,
            cookie.as_ref(),
            None,
            false,
            false,
            None,
        )?;
        let arr = if key.is_empty() {
            data.as_array()
        } else {
            data.get(key).and_then(Value::as_array)
        };
        let users: Vec<RelationUser> = arr
            .map(|items| {
                items
                    .iter()
                    .filter_map(|u| {
                        let uid = u.get("mid").and_then(parse_u64_field).and_then(NonZeroU64::new)?;
                        Some(RelationUser {
                            uid,
                            name: u
                                .get("uname")
                                .and_then(Value::as_str)
                                .unwrap_or("UP主")
                                .to_owned(),
                            avatar: u
                                .get("face")
                                .and_then(Value::as_str)
                                .and_then(|s| proxy_image_url(&self.media_base, s)),
                            signature: u
                                .get("sign")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned),
                            relationship: parse_relationship_json(u),
                            live: u
                                .get("live")
                                .and_then(|l| l.get("live_status"))
                                .and_then(Value::as_u64)
                                == Some(1),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let total = data.get("total").and_then(Value::as_u64);
        let has_more = total
            .map(|t| page.get().saturating_mul(20) < t)
            .unwrap_or(users.len() >= 20);
        Ok(RelationPage { users, has_more })
    }

    fn relationship_counts(&self, uid: NonZeroU64) -> Result<(u64, u64), RequestError> {
        let cookie = self.cookie();
        let path = format!("/x/relation/stat?vmid={uid}");
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            &path,
            cookie.as_ref(),
            None,
            false,
            false,
            None,
        )?;
        let following = data.get("following").and_then(Value::as_u64).unwrap_or(0);
        let followers = data.get("follower").and_then(Value::as_u64).unwrap_or(0);
        Ok((following, followers))
    }

    fn follow_groups(&self, _owner: NonZeroU64) -> Result<Vec<FollowGroup>, RequestError> {
        let cookie = self.cookie();
        if cookie.is_none() {
            return Ok(Vec::new());
        }
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            "/x/relation/tags",
            cookie.as_ref(),
            None,
            false,
            false,
            None,
        )?;
        Ok(data
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|g| {
                        Some(FollowGroup {
                            id: GroupId(g.get("tagid")?.as_i64()?),
                            name: g.get("name")?.as_str()?.to_owned(),
                            count: g.get("count").and_then(Value::as_u64).unwrap_or(0),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    fn edit_relations(&self, _owner: NonZeroU64, edit: RelationEdit) -> Result<(), RequestError> {
        let (cookie, csrf) = require_cookie_and_csrf(self.session.as_ref(), self.buvid.as_ref())?;
        match edit {
            RelationEdit::Relationship(target, change) => {
                let act = match change {
                    RelationshipChange::Follow => 1,
                    RelationshipChange::Unfollow => 2,
                    RelationshipChange::Block => 5,
                    RelationshipChange::Unblock => 6,
                    RelationshipChange::RemoveFan => 7,
                };
                let body = format!("fid={target}&act={act}&re_src=11&csrf={csrf}");
                call_bili_json_opts(
                    &self.api_base,
                    "api",
                    "POST",
                    "/x/relation/modify",
                    Some(&cookie),
                    Some(&body),
                    false,
                    false,
                    None,
                )
                .map(|_| ())
            }
            RelationEdit::Special(target, enabled) => {
                let path = if enabled {
                    "/x/relation/tags/addUsers"
                } else {
                    "/x/relation/tags/delUsers"
                };
                let body = format!("fids={target}&tagids=-10&csrf={csrf}");
                call_bili_json_opts(
                    &self.api_base,
                    "api",
                    "POST",
                    path,
                    Some(&cookie),
                    Some(&body),
                    false,
                    false,
                    None,
                )
                .map(|_| ())
            }
            RelationEdit::CreateGroup(name) => {
                let encoded: String = url::form_urlencoded::byte_serialize(name.as_bytes()).collect();
                let body = format!("tag={encoded}&csrf={csrf}");
                call_bili_json_opts(
                    &self.api_base,
                    "api",
                    "POST",
                    "/x/relation/tag/create",
                    Some(&cookie),
                    Some(&body),
                    false,
                    false,
                    None,
                )
                .map(|_| ())
            }
            RelationEdit::RenameGroup(group, name) => {
                let encoded: String = url::form_urlencoded::byte_serialize(name.as_bytes()).collect();
                let body = format!("tagid={}&name={encoded}&csrf={csrf}", group.0);
                call_bili_json_opts(
                    &self.api_base,
                    "api",
                    "POST",
                    "/x/relation/tag/update",
                    Some(&cookie),
                    Some(&body),
                    false,
                    false,
                    None,
                )
                .map(|_| ())
            }
            RelationEdit::DeleteGroup(group) => {
                let body = format!("tagid={}&csrf={csrf}", group.0);
                call_bili_json_opts(
                    &self.api_base,
                    "api",
                    "POST",
                    "/x/relation/tag/del",
                    Some(&cookie),
                    Some(&body),
                    false,
                    false,
                    None,
                )
                .map(|_| ())
            }
            RelationEdit::AssignGroups(target, groups) => {
                let tagids = groups
                    .iter()
                    .map(|g| g.0.to_string())
                    .collect::<Vec<_>>()
                    .join(",");
                let body = format!("fids={target}&tagids={tagids}&csrf={csrf}");
                call_bili_json_opts(
                    &self.api_base,
                    "api",
                    "POST",
                    "/x/relation/tags/addUsers",
                    Some(&cookie),
                    Some(&body),
                    false,
                    false,
                    None,
                )
                .map(|_| ())
            }
            RelationEdit::SortGroups(_) | RelationEdit::Report { .. } => {
                Err(browser_unsupported("该关系管理操作"))
            }
        }
    }

    fn edit_connections(
        &self,
        owner: NonZeroU64,
        edit: ConnectionEdit,
        targets: BTreeSet<NonZeroU64>,
    ) -> Result<RelationBatchResult, RequestError> {
        let mut completed = Vec::with_capacity(targets.len());
        for target in targets {
            let outcome = self.edit_relations(owner, edit.for_target(target));
            completed.push((target, outcome));
        }
        Ok(RelationBatchResult {
            completed,
            paused: None,
        })
    }

    fn dynamic_posts(
        &self,
        uid: NonZeroU64,
        keyword: &str,
        page: u64,
        offset: Option<&str>,
        _filter: DynamicSource,
    ) -> Result<FeedPage, RequestError> {
        let cookie = self.cookie();
        let referer = format!("https://space.bilibili.com/{uid}/dynamic");
        let path = if !keyword.trim().is_empty() {
            let kw: String =
                url::form_urlencoded::byte_serialize(keyword.trim().as_bytes()).collect();
            format!(
                "/x/polymer/web-dynamic/v1/feed/space/search?host_mid={uid}&keyword={kw}&page={}",
                page.max(1)
            )
        } else {
            let mut p = format!("/x/polymer/web-dynamic/v1/feed/space?host_mid={uid}");
            if let Some(off) = offset.filter(|s| !s.is_empty()) {
                p.push_str("&offset=");
                p.push_str(off);
            }
            p
        };
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            &path,
            cookie.as_ref(),
            None,
            true,
            false,
            Some(&referer),
        )?;
        Ok(parse_dynamic_feed_items(&self.media_base, &data))
    }

    fn content(
        &self,
        uid: NonZeroU64,
        kind: ContentKind,
        keyword: &str,
        cursor: Option<&SpaceCursor>,
    ) -> Result<ContentPage, RequestError> {
        let page = cursor.map_or(1, |c| c.page.max(1));
        match kind {
            ContentKind::Videos => self.fetch_videos(uid, keyword, page),
            _ => Ok(ContentPage::done(Vec::new())),
        }
    }

    fn collection(
        &self,
        uid: NonZeroU64,
        id: CollectionId,
        cursor: Option<&SpaceCursor>,
    ) -> Result<ContentPage, RequestError> {
        let page = cursor.map_or(1, |c| c.page.max(1));
        let cookie = self.cookie();
        let path = match id {
            CollectionId::Season(sid) => format!(
                "/x/polymer/web-space/seasons_archives_list?mid={uid}&season_id={sid}&page_num={page}&page_size=30"
            ),
            CollectionId::Series(sid) => format!(
                "/x/series/archives?mid={uid}&series_id={sid}&pn={page}&ps=30"
            ),
            _ => return Ok(ContentPage::done(Vec::new())),
        };
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            &path,
            cookie.as_ref(),
            None,
            false,
            false,
            Some(&Self::space_referer(uid)),
        )?;
        let items: Vec<ContentItem> = data
            .get("archives")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| {
                        let bvid = v.get("bvid").and_then(Value::as_str).and_then(Bvid::parse)?;
                        Some(ContentItem {
                            article_id: None,
                            title: v.get("title")?.as_str()?.to_owned(),
                            description: String::new(),
                            image: v
                                .get("pic")
                                .and_then(Value::as_str)
                                .and_then(|u| proxy_image_url(&self.media_base, u)),
                            target: ItemTarget::Link(LinkTarget::Video(VideoLink {
                                id: VideoId::Bv(bvid),
                                part: None,
                                start: None,
                            })),
                            video_metadata: Some(VideoMetadata {
                                creator: None,
                                duration: v.get("duration").and_then(Value::as_u64).map(Duration::from_secs),
                                views: v
                                    .get("stat")
                                    .and_then(|s| s.get("view"))
                                    .and_then(Value::as_u64),
                                published_at: v
                                    .get("pubdate")
                                    .and_then(Value::as_i64)
                                    .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0)),
                            }),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let total = data
            .get("page")
            .and_then(|p| p.get("total"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let has_next = page.saturating_mul(30) < total && !items.is_empty();
        Ok(ContentPage {
            items,
            next: has_next.then(|| SpaceCursor::next(page, None)),
        })
    }

    fn favorite_season(
        &self,
        _owner: NonZeroU64,
        id: NonZeroU64,
        page: u64,
    ) -> Result<FavoritePage, RequestError> {
        let pn = page.max(1);
        let cookie = self.cookie();
        let path = format!("/x/space/fav/season/list?season_id={id}&pn={pn}&ps=20");
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            &path,
            cookie.as_ref(),
            None,
            false,
            false,
            None,
        )?;
        let items: Vec<FavoriteResource> = data
            .get("medias")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| {
                        let aid = m.get("id").and_then(parse_u64_field).and_then(NonZeroU64::new);
                        let bvid = m.get("bvid").and_then(Value::as_str).and_then(Bvid::parse);
                        let target = bvid.map(|b| {
                            LinkTarget::Video(VideoLink {
                                id: VideoId::Bv(b),
                                part: None,
                                start: None,
                            })
                        });
                        Some(FavoriteResource {
                            owner_id: m
                                .get("upper")
                                .and_then(|u| u.get("mid"))
                                .and_then(parse_u64_field)
                                .and_then(NonZeroU64::new),
                            id: aid.map(|id| ResourceId {
                                id,
                                kind: ResourceKind::Video,
                            }),
                            title: m.get("title")?.as_str()?.to_owned(),
                            subtitle: m
                                .get("upper")
                                .and_then(|u| u.get("name"))
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            cover: m
                                .get("cover")
                                .and_then(Value::as_str)
                                .and_then(|u| proxy_image_url(&self.media_base, u)),
                            target,
                            duration: m
                                .get("duration")
                                .and_then(Value::as_u64)
                                .map(Duration::from_secs),
                            added_at: m
                                .get("pubtime")
                                .and_then(Value::as_i64)
                                .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0)),
                            views: m
                                .get("cnt_info")
                                .and_then(|c| c.get("play"))
                                .and_then(Value::as_u64),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let has_more = data
            .get("info")
            .and_then(|i| i.get("media_count"))
            .and_then(Value::as_u64)
            .is_some_and(|c| pn.saturating_mul(20) < c);
        Ok(FavoritePage {
            complete: !has_more,
            total: data.get("info").and_then(|i| i.get("media_count")).and_then(Value::as_u64),
            items,
            info: None,
            has_more,
        })
    }

    fn profile(&self, uid: NonZeroU64) -> Result<SpaceProfile, RequestError> {
        let cookie = self.cookie();
        let referer = Self::space_referer(uid);
        let path = format!("/x/space/wbi/acc/info?mid={uid}");
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            &path,
            cookie.as_ref(),
            None,
            true,
            false,
            Some(&referer),
        )?;
        let (following, followers) = self.relationship_counts(uid).unwrap_or((0, 0));
        let level = data
            .get("level")
            .and_then(Value::as_u64)
            .and_then(|n| u8::try_from(n).ok())
            .map(|l| {
                let senior = data.get("is_senior_member").and_then(Value::as_u64) == Some(1);
                UserLevel::new(l, senior)
            });
        let live = data.get("live_room").and_then(|lr| {
            let room = lr.get("roomid").and_then(parse_u64_field).and_then(NonZeroU64::new)?;
            Some(SpaceLive {
                room,
                title: lr
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("直播间")
                    .to_owned(),
                online: lr.get("liveStatus").and_then(Value::as_u64) == Some(1),
            })
        });
        let tabs = vec![
            SpaceTabDef {
                kind: SpaceTab::Home,
                sections: vec![ContentKind::Videos, ContentKind::Dynamics],
                collections: Vec::new(),
            },
            SpaceTabDef {
                kind: SpaceTab::Dynamics,
                sections: vec![ContentKind::Dynamics],
                collections: Vec::new(),
            },
            SpaceTabDef {
                kind: SpaceTab::Uploads,
                sections: vec![ContentKind::Videos],
                collections: Vec::new(),
            },
        ];
        let preview_videos = self
            .fetch_videos(uid, "", 1)
            .ok()
            .into_iter()
            .map(|page| (ContentKind::Videos, page))
            .collect();
        Ok(SpaceProfile {
            uid,
            name: data
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("UP主")
                .to_owned(),
            avatar: data
                .get("face")
                .and_then(Value::as_str)
                .and_then(|u| proxy_image_url(&self.media_base, u)),
            banner: data
                .get("top_photo")
                .and_then(Value::as_str)
                .and_then(|u| proxy_image_url(&self.media_base, u)),
            description: data
                .get("sign")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            level,
            following: Some(following),
            followers: Some(followers),
            tabs,
            default_tab: Some(SpaceTab::Home),
            previews: preview_videos,
            live,
            reservations: Vec::new(),
            medals_visible: false,
        })
    }

    fn mine_profile(&self) -> Result<SpaceProfile, RequestError> {
        let uid = self
            .session
            .as_ref()
            .map(|s| s.account().mid)
            .ok_or_else(|| RequestError::SignIn(String::from("请先登录 B 站账号。")))?;
        self.profile(uid)
    }

    fn mine_banner(&self) -> Result<Option<String>, RequestError> {
        Ok(self.mine_profile().ok().and_then(|p| p.banner))
    }

    fn mine_dynamic_count(&self) -> Result<u64, RequestError> {
        let cookie = self.cookie();
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            "/x/web-interface/nav/stat",
            cookie.as_ref(),
            None,
            false,
            false,
            None,
        )?;
        Ok(data.get("dynamic_count").and_then(Value::as_u64).unwrap_or(0))
    }

    fn medals(&self, uid: NonZeroU64) -> Result<Vec<SpaceMedal>, RequestError> {
        let cookie = self.cookie();
        let path = format!("/xlive/web-ucenter/user/MedalWall?target_id={uid}");
        if let Ok((data, _)) = call_bili_json_opts(
            &self.api_base,
            "live",
            "GET",
            &path,
            cookie.as_ref(),
            None,
            false,
            false,
            None,
        ) {
            return Ok(data
                .get("list")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|item| {
                            let info = item.get("medal_info")?;
                            Some(SpaceMedal {
                                creator: item
                                    .get("target_name")
                                    .and_then(Value::as_str)
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_owned),
                                avatar: item
                                    .get("target_icon")
                                    .and_then(Value::as_str)
                                    .and_then(|u| proxy_image_url(&self.media_base, u)),
                                name: info.get("medal_name")?.as_str()?.to_owned(),
                                level: u32::try_from(info.get("level")?.as_u64()?).ok()?,
                                user: info
                                    .get("target_id")
                                    .and_then(parse_u64_field)
                                    .and_then(NonZeroU64::new),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default());
        }
        Ok(Vec::new())
    }

    fn uid(&self) -> Option<NonZeroU64> {
        self.session.as_ref().map(|s| s.account().mid)
    }
}

pub(crate) struct LiveOwnSpaceSession {
    pub api_base: String,
    pub media_base: String,
    pub session: Session,
    pub buvid: Option<Buvid>,
}

impl LiveOwnSpaceSession {
    fn cookie(&self) -> HeaderValue {
        self.session.cookie_header(self.buvid.as_ref())
    }
}

impl OwnSpaceSession for LiveOwnSpaceSession {
    fn summary(&self) -> Result<ProfileSummary, RequestError> {
        let cookie = self.cookie();
        let (nav, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            "/x/web-interface/nav",
            Some(&cookie),
            None,
            false,
            false,
            None,
        )?;
        let vip_status = nav.get("vipStatus").and_then(Value::as_u64).unwrap_or(0);
        let vip_type = nav.get("vipType").and_then(Value::as_u64).unwrap_or(0);
        let due_ms = nav.get("vipDueDate").and_then(Value::as_i64).unwrap_or(0);
        let membership = if vip_status == 1 {
            let tier = if vip_type >= 2 {
                MembershipTier::Annual
            } else {
                MembershipTier::Monthly
            };
            Membership::Active {
                tier,
                expires_at: DateTime::<Utc>::from_timestamp_millis(due_ms),
            }
        } else if due_ms > 0 {
            Membership::Expired
        } else {
            Membership::Inactive
        };
        let level = nav
            .get("level_info")
            .and_then(|l| l.get("current_level"))
            .and_then(Value::as_u64)
            .and_then(|n| u8::try_from(n).ok())
            .map(|l| {
                let senior = nav.get("is_senior_member").and_then(Value::as_u64) == Some(1);
                UserLevel::new(l, senior)
            });
        let coin_balance = nav
            .get("money")
            .and_then(Value::as_f64)
            .and_then(CoinBalance::new);
        let bcoin_balance = nav
            .get("wallet")
            .and_then(|w| w.get("bcoin_balance"))
            .and_then(Value::as_f64)
            .and_then(CoinBalance::new);
        Ok(ProfileSummary {
            membership,
            avatar: nav
                .get("face")
                .and_then(Value::as_str)
                .and_then(|u| proxy_image_url(&self.media_base, u)),
            level,
            coin_balance,
            bcoin_balance,
        })
    }

    fn profile(&self) -> Result<AccountProfile, RequestError> {
        let cookie = self.cookie();
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            "/x/member/web/account",
            Some(&cookie),
            None,
            false,
            false,
            None,
        )?;
        let sex = match data.get("sex").and_then(Value::as_str) {
            Some("男") => Sex::Male,
            Some("女") => Sex::Female,
            _ => Sex::Private,
        };
        Ok(AccountProfile {
            fields: ProfileFields {
                uname: data
                    .get("uname")
                    .and_then(Value::as_str)
                    .unwrap_or(&self.session.account().name)
                    .to_owned(),
                sign: data.get("sign").and_then(Value::as_str).map(str::to_owned),
                birthday: data.get("birthday").and_then(Value::as_str).map(str::to_owned),
                sex,
            },
            face: None,
        })
    }

    fn save_profile(&self, fields: &ProfileFields) -> Result<(), RequestError> {
        let (cookie, csrf) = require_cookie_and_csrf(Some(&self.session), self.buvid.as_ref())?;
        let uname: String = url::form_urlencoded::byte_serialize(fields.uname.as_bytes()).collect();
        let sign: String = url::form_urlencoded::byte_serialize(
            fields.sign.as_deref().unwrap_or("").as_bytes(),
        )
        .collect();
        let birthday: String = url::form_urlencoded::byte_serialize(
            fields.birthday.as_deref().unwrap_or("").as_bytes(),
        )
        .collect();
        let sex = match fields.sex {
            Sex::Male => "男",
            Sex::Female => "女",
            Sex::Private => "保密",
        };
        let sex_enc: String = url::form_urlencoded::byte_serialize(sex.as_bytes()).collect();
        let body = format!(
            "uname={uname}&usersign={sign}&sex={sex_enc}&birthday={birthday}&csrf={csrf}"
        );
        call_bili_json_opts(
            &self.api_base,
            "api",
            "POST",
            "/x/member/web/update",
            Some(&cookie),
            Some(&body),
            false,
            false,
            None,
        )
        .map(|_| ())
    }

    fn upload_avatar(&self, _path: &Path) -> Result<(), RequestError> {
        Err(browser_unsupported("从本地文件路径上传头像"))
    }

    fn upload_avatar_bytes(&self, _bytes: &[u8]) -> Result<(), RequestError> {
        Err(browser_unsupported("在浏览器中上传头像"))
    }

    fn privacy(&self) -> Result<Vec<PrivacySetting>, RequestError> {
        let cookie = self.cookie();
        let path = format!("/x/space/setting/app?mid={}", self.session.account().mid);
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            &path,
            Some(&cookie),
            None,
            false,
            false,
            None,
        )?;
        let privacy = data.get("privacy").unwrap_or(&data);
        let mut out = Vec::new();
        for key in PrivacyKey::ALL {
            let (field, inverted) = privacy_wire_key(key);
            if let Some(val) = privacy.get(field).and_then(Value::as_u64) {
                let raw_on = val == 1;
                out.push(PrivacySetting {
                    key,
                    enabled: if inverted { !raw_on } else { raw_on },
                });
            }
        }
        Ok(out)
    }

    fn save_privacy(&self, settings: &[PrivacySetting]) -> Result<(), RequestError> {
        let (cookie, csrf) = require_cookie_and_csrf(Some(&self.session), self.buvid.as_ref())?;
        let mut parts = Vec::with_capacity(settings.len() + 1);
        for item in settings {
            let (field, inverted) = privacy_wire_key(item.key);
            let wire_val = if inverted { !item.enabled } else { item.enabled };
            parts.push(format!("{field}={}", u8::from(wire_val)));
        }
        parts.push(format!("csrf={csrf}"));
        let body = parts.join("&");
        call_bili_json_opts(
            &self.api_base,
            "api",
            "POST",
            "/x/space/privacy/batch/modify",
            Some(&cookie),
            Some(&body),
            false,
            false,
            None,
        )
        .map(|_| ())
    }

    fn devices(&self) -> Result<Vec<LoginDevice>, RequestError> {
        let cookie = self.cookie();
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "passport",
            "GET",
            "/x/safecenter/user_login_devices",
            Some(&cookie),
            None,
            false,
            false,
            None,
        )?;
        Ok(data
            .get("devices")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|d| LoginDevice {
                        device_name: d.get("device_name").and_then(Value::as_str).map(str::to_owned),
                        is_current_device: d.get("is_current_device").and_then(Value::as_bool),
                        latest_login_at: d
                            .get("latest_login_at")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        source: d.get("source").and_then(Value::as_str).map(str::to_owned),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    fn login_history(&self) -> Result<Vec<LoginRecord>, RequestError> {
        let cookie = self.cookie();
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            "/x/member/web/login/log",
            Some(&cookie),
            None,
            false,
            false,
            None,
        )?;
        Ok(data
            .get("list")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|r| LoginRecord {
                        ip: r.get("ip").and_then(Value::as_str).map(str::to_owned),
                        time_at: r.get("time_at").and_then(Value::as_str).map(str::to_owned),
                        geo: r.get("geo").and_then(Value::as_str).map(str::to_owned),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    fn coin_history(&self) -> Result<Vec<BalanceRecord>, RequestError> {
        let cookie = self.cookie();
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            "/x/member/web/coin/log",
            Some(&cookie),
            None,
            false,
            false,
            None,
        )?;
        Ok(data
            .get("list")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|r| BalanceRecord {
                        time: r.get("time").and_then(Value::as_str).unwrap_or("").to_owned(),
                        delta: r
                            .get("delta")
                            .map(|v| v.to_string().trim_matches('"').to_owned())
                            .unwrap_or_default(),
                        reason: r.get("reason").and_then(Value::as_str).unwrap_or("").to_owned(),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    fn experience_history(&self) -> Result<Vec<BalanceRecord>, RequestError> {
        let cookie = self.cookie();
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            "/x/member/web/exp/log",
            Some(&cookie),
            None,
            false,
            false,
            None,
        )?;
        Ok(data
            .get("list")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|r| BalanceRecord {
                        time: r.get("time").and_then(Value::as_str).unwrap_or("").to_owned(),
                        delta: r
                            .get("delta")
                            .map(|v| v.to_string().trim_matches('"').to_owned())
                            .unwrap_or_default(),
                        reason: r.get("reason").and_then(Value::as_str).unwrap_or("").to_owned(),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }
}

pub(crate) struct LiveInteractionSession {
    pub api_base: String,
    pub session: Option<Session>,
    pub buvid: Option<Buvid>,
}

struct UnsupportedTrace;
impl TraceSession for UnsupportedTrace {
    fn prepare(self: Box<Self>) -> Result<PendingTrace, RequestError> {
        Err(browser_unsupported("直播心跳上报"))
    }
}

impl LiveInteraction for LiveInteractionSession {
    fn uid(&self) -> Option<NonZeroU64> {
        self.session.as_ref().map(|s| s.account().mid)
    }

    fn emotes(&self, _room: NonZeroU64) -> Result<Vec<app_core::live_interaction::LiveEmote>, RequestError> {
        Ok(Vec::new())
    }

    fn send(&self, room: NonZeroU64, outgoing: OutgoingDanmaku<'_>) -> Result<(), RequestError> {
        let (cookie, csrf) = require_cookie_and_csrf(self.session.as_ref(), self.buvid.as_ref())?;
        let text = match outgoing {
            OutgoingDanmaku::Text { message, .. } => message,
            OutgoingDanmaku::Emote(unique) => unique,
        };
        let encoded: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect();
        let rnd = (media_core::time::unix_ms() / 1000.0) as u64;
        let body = format!(
            "bubble=0&msg={encoded}&color=16777215&mode=1&room_type=0&jumpfrom=0&fontsize=25&rnd={rnd}&roomid={room}&csrf={csrf}&csrf_token={csrf}"
        );
        call_bili_json_opts(
            &self.api_base,
            "live",
            "POST",
            "/msg/send",
            Some(&cookie),
            Some(&body),
            false,
            false,
            Some("https://live.bilibili.com/"),
        )
        .map(|_| ())
    }

    fn shields(&self, _room: NonZeroU64) -> Result<Shields, RequestError> {
        Ok(Shields {
            keywords: Vec::new(),
            users: Vec::new(),
        })
    }

    fn edit_shield(
        &self,
        _room: NonZeroU64,
        _edit: &ShieldEdit,
    ) -> Result<Option<ShieldUser>, RequestError> {
        Err(browser_unsupported("直播间屏蔽规则同步"))
    }

    fn report(
        &self,
        _room: NonZeroU64,
        _message: &LiveDanmaku,
        _reason: LiveReportReason,
    ) -> Result<(), RequestError> {
        Err(browser_unsupported("直播弹幕举报"))
    }

    fn medals(
        &self,
        _room: NonZeroU64,
        _anchor: Option<NonZeroU64>,
        _page: u32,
    ) -> Result<MedalPage, RequestError> {
        Ok(MedalPage {
            items: Vec::new(),
            has_more: false,
        })
    }

    fn wear(&self, _room: NonZeroU64, _medal: Option<NonZeroU64>) -> Result<(), RequestError> {
        Err(browser_unsupported("粉丝勋章佩戴切换"))
    }

    fn medal_display(&self, _room: NonZeroU64) -> Result<MedalDisplay, RequestError> {
        Ok(MedalDisplay {
            hide_profile: None,
            only_wearing: None,
        })
    }

    fn set_medal_display(
        &self,
        _room: NonZeroU64,
        _option: MedalDisplayOption,
        _value: bool,
    ) -> Result<(), RequestError> {
        Err(browser_unsupported("粉丝勋章显示设置"))
    }

    fn ranking(
        &self,
        _room: NonZeroU64,
        _anchor: NonZeroU64,
        _period: RankPeriod,
    ) -> Result<Vec<RankEntry>, RequestError> {
        Ok(Vec::new())
    }

    fn prepare_like(
        &self,
        room: NonZeroU64,
        anchor: Option<NonZeroU64>,
        count: u32,
    ) -> Result<LiveLike, RequestError> {
        let (cookie, csrf) = require_cookie_and_csrf(self.session.as_ref(), self.buvid.as_ref())?;
        let Some(anchor_id) = anchor else {
            return Err(browser_unsupported("直播间点赞"));
        };
        let uid = self
            .session
            .as_ref()
            .map(|s| s.account().mid.get())
            .unwrap_or(0);
        let body = format!(
            "click_time={count}&room_id={room}&uid={uid}&anchor_id={anchor_id}&csrf={csrf}&csrf_token={csrf}"
        );
        let api_base = self.api_base.clone();
        Ok(Box::new(move || {
            call_bili_json_opts(
                &api_base,
                "live",
                "POST",
                "/xlive/app-ucenter/v1/like_info_v3/like/likeReportV3",
                Some(&cookie),
                Some(&body),
                false,
                false,
                Some("https://live.bilibili.com/"),
            )
            .map(|_| ())
        }))
    }

    fn begin_trace(
        &self,
        _room: NonZeroU64,
        _anchor: NonZeroU64,
        _area: LiveArea,
    ) -> Result<Box<dyn TraceSession>, RequestError> {
        Ok(Box::new(UnsupportedTrace))
    }
}

pub(crate) struct LiveMessagesSession {
    pub api_base: String,
    pub media_base: String,
    pub session: Session,
    pub buvid: Option<Buvid>,
}

impl LiveMessagesSession {
    fn cookie(&self) -> HeaderValue {
        self.session.cookie_header(self.buvid.as_ref())
    }
}

impl MessagesSession for LiveMessagesSession {
    fn emotes(&self, _source: EmoteSource) -> Result<Vec<Emote>, RequestError> {
        Ok(Vec::new())
    }

    fn owner(&self) -> NonZeroU64 {
        self.session.account().mid
    }

    fn account(&self) -> &Account {
        self.session.account()
    }

    fn history(
        &self,
        id: ConversationId,
        _before: Option<&HistoryCursor>,
    ) -> Result<ChatHistory, RequestError> {
        let cookie = self.cookie();
        let session_type = if id.is_direct() { 1 } else { 2 };
        let path = format!(
            "/svr_sync/v1/svr_sync/fetch_session_msgs?talker_id={}&session_type={session_type}&size=30&sender_device_id=1",
            id.uid()
        );
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "vc",
            "GET",
            &path,
            Some(&cookie),
            None,
            false,
            false,
            Some("https://message.bilibili.com/"),
        )?;
        let owner = self.owner();
        let messages: Vec<Message> = data
            .get("messages")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .rev()
                    .map(|m| {
                        let sender = m
                            .get("sender_uid")
                            .and_then(parse_u64_field)
                            .and_then(NonZeroU64::new);
                        let msg_type = m.get("msg_type").and_then(Value::as_u64).unwrap_or(1);
                        let raw_content = m.get("content").and_then(Value::as_str).unwrap_or("");
                        let parsed = serde_json::from_str::<Value>(raw_content).ok();
                        let body = match msg_type {
                            1 => MessageBody::Text(
                                parsed
                                    .as_ref()
                                    .and_then(|v| v.get("content"))
                                    .and_then(Value::as_str)
                                    .unwrap_or(raw_content)
                                    .to_owned(),
                            ),
                            2 => {
                                let url = parsed
                                    .as_ref()
                                    .and_then(|v| v.get("url"))
                                    .and_then(Value::as_str)
                                    .and_then(|u| proxy_image_url(&self.media_base, u))
                                    .unwrap_or_default();
                                let width = parsed
                                    .as_ref()
                                    .and_then(|v| v.get("width"))
                                    .and_then(Value::as_u64)
                                    .and_then(|n| u32::try_from(n).ok())
                                    .unwrap_or(320);
                                let height = parsed
                                    .as_ref()
                                    .and_then(|v| v.get("height"))
                                    .and_then(Value::as_u64)
                                    .and_then(|n| u32::try_from(n).ok())
                                    .unwrap_or(240);
                                MessageBody::Image { url, width, height }
                            }
                            5 => MessageBody::Recalled,
                            _ => MessageBody::Text(
                                parsed
                                    .as_ref()
                                    .and_then(|v| v.get("title").or_else(|| v.get("content")))
                                    .and_then(Value::as_str)
                                    .unwrap_or("[暂不支持的消息类型]")
                                    .to_owned(),
                            ),
                        };
                        Message {
                            sender,
                            timestamp: m.get("timestamp").and_then(Value::as_u64).unwrap_or(0),
                            body,
                            conversation: id,
                            owner,
                            key: m
                                .get("msg_key")
                                .and_then(parse_u64_field)
                                .and_then(NonZeroU64::new),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(ChatHistory {
            messages,
            emotes: BTreeMap::new(),
            next: None,
            receipt: None,
        })
    }

    fn send(&self, id: ConversationId, message: OutgoingMessage) -> Result<(), RequestError> {
        let (cookie, csrf) = require_cookie_and_csrf(Some(&self.session), self.buvid.as_ref())?;
        let text = match message {
            OutgoingMessage::Text(t) => t,
            _ => return Err(browser_unsupported("发送图片或分享卡片私信")),
        };
        let content = json!({ "content": text }).to_string();
        let encoded_content: String =
            url::form_urlencoded::byte_serialize(content.as_bytes()).collect();
        let receiver_type = if id.is_direct() { 1 } else { 2 };
        let ts = (media_core::time::unix_ms() / 1000.0) as u64;
        let body = format!(
            "msg[sender_uid]={}&msg[receiver_id]={}&msg[receiver_type]={receiver_type}&msg[msg_type]=1&msg[msg_status]=0&msg[content]={encoded_content}&msg[timestamp]={ts}&msg[new_face_version]=0&msg[dev_id]=GILIGILI-WEB&csrf={csrf}&csrf_token={csrf}",
            self.owner(),
            id.uid()
        );
        call_bili_json_opts(
            &self.api_base,
            "vc",
            "POST",
            "/web_im/v1/web_im/send_msg",
            Some(&cookie),
            Some(&body),
            false,
            false,
            Some("https://message.bilibili.com/"),
        )
        .map(|_| ())
    }

    fn recall(&self, _id: ConversationId, _message: &Message) -> Result<(), RequestError> {
        Err(browser_unsupported("撤回私信"))
    }

    fn assistant_messages(
        &self,
        _cursor: Option<&AssistantCursor>,
    ) -> Result<AssistantPage, RequestError> {
        Ok(AssistantPage {
            messages: Vec::new(),
            next: None,
        })
    }

    fn unread(&self) -> Result<UnreadCounts, RequestError> {
        let cookie = self.cookie();
        let mut counts = UnreadCounts::default();
        if let Ok((data, _)) = call_bili_json_opts(
            &self.api_base,
            "api",
            "GET",
            "/x/msgfeed/unread",
            Some(&cookie),
            None,
            false,
            false,
            Some("https://message.bilibili.com/"),
        ) {
            counts.reply = data.get("reply").and_then(Value::as_u64).unwrap_or(0);
            counts.mention = data.get("at").and_then(Value::as_u64).unwrap_or(0);
            counts.like = data.get("like").and_then(Value::as_u64).unwrap_or(0);
            counts.system = data.get("sys_msg").and_then(Value::as_u64).unwrap_or(0);
        }
        if let Ok((data, _)) = call_bili_json_opts(
            &self.api_base,
            "vc",
            "GET",
            "/session_svr/v1/session_svr/single_unread?unread_type=0&show_unfollow_list=1",
            Some(&cookie),
            None,
            false,
            false,
            Some("https://message.bilibili.com/"),
        ) {
            let follow = data.get("follow_unread").and_then(Value::as_u64).unwrap_or(0);
            let unfollow = data.get("unfollow_unread").and_then(Value::as_u64).unwrap_or(0);
            counts.conversations = follow.saturating_add(unfollow);
        }
        Ok(counts)
    }

    fn notifications(
        &self,
        kind: NoticeKind,
        cursor: Option<&NoticeCursor>,
    ) -> Result<NoticePage, RequestError> {
        let cookie = self.cookie();
        let owner = self.owner();
        match kind {
            NoticeKind::System => {
                let mut path = String::from("/x/sys-msg/query_notify_list?data_type=1");
                if let Some(c) = cursor {
                    path.push_str(&format!("&cursor={}", c.id));
                }
                let (data, _) = call_bili_json_opts(
                    &self.api_base,
                    "vc",
                    "GET",
                    &path,
                    Some(&cookie),
                    None,
                    false,
                    false,
                    Some("https://message.bilibili.com/"),
                )?;
                let items: Vec<Notification> = data
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .map(|row| {
                                let text = row
                                    .get("content")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_owned();
                                Notification {
                                    kind: NoticeKind::System,
                                    actors: Vec::new(),
                                    title: row
                                        .get("title")
                                        .and_then(Value::as_str)
                                        .unwrap_or("系统通知")
                                        .to_owned(),
                                    content: text.clone(),
                                    subject: NoticeSubject::Unknown,
                                    quoted_reply: None,
                                    comment: None,
                                    cover: None,
                                    system_segments: vec![SystemNoticeSegment::Text(text)],
                                    target: None,
                                    timestamp: row
                                        .get("time_at")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_owned(),
                                    likes: 0,
                                    muted: false,
                                    owner,
                                    id: row.get("id").and_then(Value::as_u64),
                                    system_cursor: row.get("cursor").and_then(Value::as_u64),
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let next = items.last().and_then(|n| n.system_cursor).map(|id| NoticeCursor {
                    kind,
                    owner,
                    id,
                    time: None,
                });
                Ok(NoticePage { items, next })
            }
            NoticeKind::Reply | NoticeKind::Mention | NoticeKind::Like => {
                let (base, time_key) = match kind {
                    NoticeKind::Reply => ("/x/msgfeed/reply", "reply_time"),
                    NoticeKind::Mention => ("/x/msgfeed/at", "at_time"),
                    NoticeKind::Like => ("/x/msgfeed/like", "like_time"),
                    NoticeKind::System => unreachable!(),
                };
                let mut path = format!("{base}?platform=web");
                if let Some(c) = cursor {
                    path.push_str(&format!("&id={}", c.id));
                    if let Some(t) = c.time {
                        path.push_str(&format!("&{time_key}={t}"));
                    }
                }
                let (data, _) = call_bili_json_opts(
                    &self.api_base,
                    "api",
                    "GET",
                    &path,
                    Some(&cookie),
                    None,
                    false,
                    false,
                    Some("https://message.bilibili.com/"),
                )?;
                let raw_list = if kind == NoticeKind::Like {
                    data.get("total")
                        .and_then(|t| t.get("items"))
                        .and_then(Value::as_array)
                } else {
                    data.get("items").and_then(Value::as_array)
                };
                let items: Vec<Notification> = raw_list
                    .map(|arr| {
                        arr.iter()
                            .map(|row| {
                                let actors = if let Some(users) = row.get("users").and_then(Value::as_array) {
                                    users
                                        .iter()
                                        .map(|u| NoticeActor {
                                            name: u
                                                .get("nickname")
                                                .and_then(Value::as_str)
                                                .unwrap_or("用户")
                                                .to_owned(),
                                            avatar: u
                                                .get("avatar")
                                                .and_then(Value::as_str)
                                                .and_then(|a| proxy_image_url(&self.media_base, a)),
                                        })
                                        .collect()
                                } else if let Some(u) = row.get("user") {
                                    vec![NoticeActor {
                                        name: u
                                            .get("nickname")
                                            .and_then(Value::as_str)
                                            .unwrap_or("用户")
                                            .to_owned(),
                                        avatar: u
                                            .get("avatar")
                                            .and_then(Value::as_str)
                                            .and_then(|a| proxy_image_url(&self.media_base, a)),
                                    }]
                                } else {
                                    Vec::new()
                                };
                                let item = row.get("item");
                                let title = item
                                    .and_then(|i| i.get("title"))
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_owned();
                                let content = item
                                    .and_then(|i| i.get("source_content"))
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_owned();
                                let ts = row.get(time_key).and_then(Value::as_i64).unwrap_or(0);
                                Notification {
                                    kind,
                                    actors,
                                    title,
                                    content,
                                    subject: NoticeSubject::Comment,
                                    quoted_reply: item
                                        .and_then(|i| i.get("target_reply_content"))
                                        .and_then(Value::as_str)
                                        .filter(|s| !s.is_empty())
                                        .map(str::to_owned),
                                    comment: None,
                                    cover: item
                                        .and_then(|i| i.get("image"))
                                        .and_then(Value::as_str)
                                        .and_then(|u| proxy_image_url(&self.media_base, u)),
                                    system_segments: Vec::new(),
                                    target: None,
                                    timestamp: format_unix_ts(ts),
                                    likes: row.get("counts").and_then(Value::as_u64).unwrap_or(0),
                                    muted: false,
                                    owner,
                                    id: row.get("id").and_then(Value::as_u64),
                                    system_cursor: None,
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let cursor_obj = if kind == NoticeKind::Like {
                    data.get("total").and_then(|t| t.get("cursor"))
                } else {
                    data.get("cursor")
                };
                let is_end = cursor_obj
                    .and_then(|c| c.get("is_end"))
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let next = (!is_end).then(|| {
                    let id = cursor_obj.and_then(|c| c.get("id")).and_then(Value::as_u64).unwrap_or(0);
                    let time = cursor_obj.and_then(|c| c.get("time")).and_then(Value::as_u64);
                    NoticeCursor { kind, owner, id, time }
                });
                Ok(NoticePage { items, next })
            }
        }
    }

    fn mark_notice_read(&self, _notice: &Notification) -> Result<(), RequestError> {
        Ok(())
    }

    fn delete_notification(&self, _notice: &Notification) -> Result<(), RequestError> {
        Err(browser_unsupported("删除通知消息"))
    }

    fn set_like_muted(&self, _notice: &Notification, _muted: bool) -> Result<(), RequestError> {
        Err(browser_unsupported("点赞免打扰设置"))
    }

    fn like_details(
        &self,
        _notice: &Notification,
        _cursor: Option<&LikeCursor>,
    ) -> Result<LikePage, RequestError> {
        Ok(LikePage {
            items: Vec::new(),
            next: None,
        })
    }

    fn chat_settings(&self, _id: ConversationId) -> Result<ChatSettings, RequestError> {
        Ok(ChatSettings {
            push: None,
            muted: false,
            pinned: false,
            blocked: false,
        })
    }

    fn set_muted(&self, _id: ConversationId, _muted: bool) -> Result<(), RequestError> {
        Err(browser_unsupported("会话免打扰设置"))
    }

    fn set_push(&self, _id: ConversationId, _enabled: bool) -> Result<(), RequestError> {
        Err(browser_unsupported("会话推送设置"))
    }

    fn set_blocked(&self, _id: ConversationId, _blocked: bool) -> Result<(), RequestError> {
        Err(browser_unsupported("私信拉黑设置"))
    }

    fn report(
        &self,
        _id: ConversationId,
        _message: Option<&Message>,
        _reason: MessageReportReason,
        _description: &str,
    ) -> Result<(), RequestError> {
        Err(browser_unsupported("举报私信"))
    }

    fn settings(&self) -> Result<Vec<MessagePreference>, RequestError> {
        Ok(Vec::new())
    }

    fn set_setting(&self, _preference: MessagePreference) -> Result<(), RequestError> {
        Err(browser_unsupported("修改消息偏好设置"))
    }

    fn keywords(&self) -> Result<MessageKeywords, RequestError> {
        Ok(MessageKeywords {
            words: Vec::new(),
            max_length: 20,
            max_count: 20,
        })
    }

    fn add_keyword(&self, _keyword: &str) -> Result<(), RequestError> {
        Err(browser_unsupported("新增消息屏蔽词"))
    }

    fn delete_keyword(&self, _keyword: &str) -> Result<(), RequestError> {
        Err(browser_unsupported("删除消息屏蔽词"))
    }

    fn inbox(&self, group: SessionGroup, _cursor: Option<&InboxCursor>) -> Result<Inbox, RequestError> {
        let cookie = self.cookie();
        let path = format!(
            "/session_svr/v1/session_svr/get_sessions?session_type={}&group_fold=1&unfollow_fold=0&sort_rule=2&size=20",
            group.0
        );
        let (data, _) = call_bili_json_opts(
            &self.api_base,
            "vc",
            "GET",
            &path,
            Some(&cookie),
            None,
            false,
            false,
            Some("https://message.bilibili.com/"),
        )?;
        let entries: Vec<InboxEntry> = data
            .get("session_list")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|s| {
                        let talker = s
                            .get("talker_id")
                            .and_then(parse_u64_field)
                            .and_then(NonZeroU64::new)?;
                        let session_type = s.get("session_type").and_then(Value::as_u64).unwrap_or(1);
                        let id = if session_type == 2 {
                            ConversationId::Group(talker)
                        } else {
                            ConversationId::Direct(talker)
                        };
                        let name = s
                            .get("account_info")
                            .and_then(|a| a.get("name"))
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("UID {talker}"));
                        let avatar = s
                            .get("account_info")
                            .and_then(|a| a.get("pic_url"))
                            .and_then(Value::as_str)
                            .and_then(|u| proxy_image_url(&self.media_base, u));
                        let preview = s
                            .get("last_msg")
                            .and_then(|m| m.get("content"))
                            .and_then(Value::as_str)
                            .and_then(|raw| {
                                serde_json::from_str::<Value>(raw)
                                    .ok()
                                    .and_then(|v| {
                                        v.get("content")
                                            .or_else(|| v.get("title"))
                                            .and_then(Value::as_str)
                                            .map(str::to_owned)
                                    })
                                    .or_else(|| Some(raw.to_owned()))
                            })
                            .unwrap_or_default();
                        Some(InboxEntry::Conversation(Conversation {
                            id,
                            name,
                            avatar,
                            preview,
                            unread: s.get("unread_count").and_then(Value::as_u64).unwrap_or(0),
                            pinned: s.get("top_ts").and_then(Value::as_u64).unwrap_or(0) > 0,
                            muted: s.get("is_dnd").and_then(Value::as_u64) == Some(1),
                            timestamp: s
                                .get("session_ts")
                                .and_then(Value::as_u64)
                                .map(|us| us / 1_000_000)
                                .unwrap_or(0),
                        }))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Inbox {
            entries,
            next: None,
            menu: InboxMenu::default(),
        })
    }

    fn mark_read(&self, _id: ConversationId) -> Result<(), RequestError> {
        Ok(())
    }

    fn mark_history_read(&self, _receipt: ReadReceipt) -> Result<(), RequestError> {
        Ok(())
    }

    fn conversation_unread(&self, _id: ConversationId) -> Result<u64, RequestError> {
        Ok(0)
    }

    fn mark_all_read(&self, _group: SessionGroup) -> Result<(), RequestError> {
        Ok(())
    }

    fn clear_inbox(&self, _group: SessionGroup) -> Result<(), RequestError> {
        Err(browser_unsupported("清空私信列表"))
    }

    fn set_pinned(&self, _id: ConversationId, _pinned: bool) -> Result<(), RequestError> {
        Err(browser_unsupported("置顶私信会话"))
    }

    fn delete_conversation(&self, _id: ConversationId) -> Result<(), RequestError> {
        Err(browser_unsupported("删除私信会话"))
    }
}

fn privacy_wire_key(key: PrivacyKey) -> (&'static str, bool) {
    match key {
        PrivacyKey::Favorites => ("fav_video", false),
        PrivacyKey::Bangumi => ("bangumi", false),
        PrivacyKey::Comic => ("comic", false),
        PrivacyKey::Coins => ("coins_video", false),
        PrivacyKey::Likes => ("likes_video", false),
        PrivacyKey::Games => ("played_game", false),
        PrivacyKey::DressUp => ("dress_up", false),
        PrivacyKey::Following => ("disable_following", true),
        PrivacyKey::Fans => ("disable_show_fans", true),
        PrivacyKey::Medal => ("close_space_medal", true),
        PrivacyKey::MedalWall => ("only_show_wearing", true),
        PrivacyKey::School => ("disable_show_school", true),
        PrivacyKey::LiveReplay => ("live_playback", false),
        PrivacyKey::ChargeVideo => ("charge_video", false),
        PrivacyKey::LessonVideo => ("lesson_video", false),
    }
}
