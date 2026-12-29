//! Space navigation and paging share the desktop's account-bound SpaceSession.
//! A cursor is scoped to the reader, section, owner and search term.
use std::{collections::BTreeSet, fmt, num::NonZeroU64};

use crate::catalog::{self, Card, Page, Target};
use app_core::{
    Application, RequestError,
    accounts::{Identity, Purpose},
    article::ArticleSource,
    links::{PageLink, SpaceLink, SpaceSection},
    space::{
        content::{ContentItem, ContentKind, Cursor, ItemTarget},
        relations::{
            ConnectionEdit, FollowGroup, FollowOrder, GroupId, RelationBatchResult, RelationEdit,
            RelationList, RelationshipChange,
        },
    },
};
use serde::{Deserialize, Serialize};
use url::Url;

pub use app_core::space::content::{CollectionId, Profile};
pub use app_core::space::relations::{
    ConnectionEdit as RelationConnectionEdit, FollowGroup as CreatorFollowGroup, FollowState,
    GroupId as FollowGroupId, Relationship, RelationshipChange as RelationChange, ReportContent,
    ReportReason,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Section {
    Profile,
    Privacy,
    Security,
    Coins,
    Experience,
}

impl Section {
    pub fn label(self) -> &'static str {
        match self {
            Self::Profile => "账号资料",
            Self::Privacy => "空间隐私",
            Self::Security => "登录与安全",
            Self::Coins => "硬币记录",
            Self::Experience => "经验记录",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shelf {
    Start,
    Overview,
    Courses,
    Uploads,
    Charging,
    Audio,
    Comics,
    PostVideos,
    PostPictures,
    Following,
    FollowingGroup(i64),
    Fans,
    MutualFans,
    Mutual,
    Blacklist,
    Medals,
    Account(Section),
    Videos,
    Collections,
    Articles,
    Posts,
    Books,
    Favorites,
    Subscriptions,
    Series,
    Cinema,
    List(CollectionId),
    RecentCoins,
    RecentLikes,
}

impl Shelf {
    pub const MAIN: [Self; 4] = [Self::Videos, Self::Collections, Self::Articles, Self::Posts];
    pub const EXTRA: [Self; 5] = [
        Self::Books,
        Self::Favorites,
        Self::Subscriptions,
        Self::Series,
        Self::Cinema,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Start | Self::Overview => "主页",
            Self::Courses => "课堂",
            Self::Uploads => "全部",
            Self::Charging => "充电专属",
            Self::Audio => "音频",
            Self::Comics => "漫画",
            Self::PostVideos => "视频",
            Self::PostPictures => "图文",
            Self::Following => "关注",
            Self::FollowingGroup(_) => "关注分组",
            Self::Fans => "粉丝",
            Self::MutualFans => "互相关注",
            Self::Mutual => "共同关注",
            Self::Blacklist => "平台黑名单",
            Self::Medals => "粉丝勋章",
            Self::Account(section) => section.label(),
            Self::Videos => "视频",
            Self::RecentCoins => "最近投币",
            Self::RecentLikes => "最近点赞",
            Self::Collections => "合集",
            Self::Articles => "图文",
            Self::Posts => "动态",
            Self::Books => "文集",
            Self::Favorites => "收藏夹",
            Self::Subscriptions => "订阅",
            Self::Series => "追番",
            Self::Cinema => "追剧",
            Self::List(CollectionId::Series(_) | CollectionId::Season(_)) => "合集与列表",
            Self::List(CollectionId::Article(_)) => "专栏文集",
            Self::List(CollectionId::Favorite(_)) => "收藏夹",
            Self::List(CollectionId::SubscribedSeason(_)) => "订阅合集",
        }
    }

    pub fn parent(self) -> Self {
        match self {
            Self::List(CollectionId::Article(_)) => Self::Books,
            Self::List(CollectionId::Favorite(_)) => Self::Favorites,
            Self::List(CollectionId::SubscribedSeason(_)) => Self::Subscriptions,
            Self::List(_) => Self::Collections,
            item => item,
        }
    }

    pub fn index(self) -> usize {
        Self::MAIN
            .iter()
            .position(|&s| s == self.parent())
            .unwrap_or(Self::MAIN.len())
    }

    pub fn posts(self) -> bool {
        matches!(self, Self::Posts | Self::PostVideos | Self::PostPictures)
    }

    pub fn directory(self) -> bool {
        matches!(
            self,
            Self::Following
                | Self::FollowingGroup(_)
                | Self::Fans
                | Self::MutualFans
                | Self::Mutual
                | Self::Blacklist
                | Self::Medals
        )
    }

    pub fn is_following(self) -> bool {
        matches!(self, Self::Following | Self::FollowingGroup(_))
    }

    pub fn is_fans(self) -> bool {
        matches!(self, Self::Fans | Self::MutualFans)
    }

    pub fn follow_group(self) -> Option<GroupId> {
        match self {
            Self::FollowingGroup(id) => Some(GroupId(id)),
            _ => None,
        }
    }

    pub fn supports_relation_batch(self) -> bool {
        matches!(
            self,
            Self::Following
                | Self::FollowingGroup(_)
                | Self::Fans
                | Self::MutualFans
                | Self::Blacklist
        )
    }

    pub fn searchable(self) -> bool {
        self.posts() || matches!(self, Self::Videos | Self::Articles | Self::Uploads)
    }

    pub fn playable(self) -> bool {
        matches!(
            self,
            Self::Videos
                | Self::List(
                    CollectionId::Season(_)
                        | CollectionId::Series(_)
                        | CollectionId::Favorite(_)
                        | CollectionId::SubscribedSeason(_)
                )
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub uid: NonZeroU64,
    pub shelf: Shelf,
}
impl From<NonZeroU64> for Location {
    fn from(uid: NonZeroU64) -> Self {
        Self {
            uid,
            shelf: Shelf::Start,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Query {
    pub at: Location,
    pub mine: bool,
    pub caption: String,
    pub keyword: String,
}

impl From<Location> for Query {
    fn from(at: Location) -> Self {
        Self {
            at,
            mine: false,
            caption: String::new(),
            keyword: String::new(),
        }
    }
}

impl Query {
    pub fn mine(uid: NonZeroU64, shelf: Shelf) -> Self {
        Self {
            mine: true,
            ..Location { uid, shelf }.into()
        }
    }

    pub fn title(&self) -> String {
        if !self.keyword.is_empty() {
            return format!("{}内搜索  ·  {}", self.at.shelf.label(), self.keyword);
        }
        if matches!(
            self.at.shelf,
            Shelf::List(_) | Shelf::RecentCoins | Shelf::RecentLikes
        ) {
            if !self.caption.is_empty() {
                self.caption.clone()
            } else {
                self.at.shelf.label().to_owned()
            }
        } else {
            "UP 主空间".into()
        }
    }
    pub fn search(&self, value: &str) -> Self {
        let mut query = self.clone();
        if self.at.shelf.searchable() {
            query.keyword = value
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(80)
                .collect();
        }
        query
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Position {
    reader: Option<NonZeroU64>,
    at: Location,
    keyword: String,
    cursor: Cursor,
}

impl fmt::Debug for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CreatorPosition")
    }
}

impl Position {
    fn validate(&self, query: &Query, reader: Option<NonZeroU64>) -> Result<&Cursor, RequestError> {
        if self.reader != reader || self.at != query.at || self.keyword != query.keyword {
            return Err(RequestError::Unavailable(
                "空间分页位置已改变，请刷新后再试。".into(),
            ));
        }
        validate_cursor(Some(&self.cursor))?;
        Ok(&self.cursor)
    }
}

pub fn direct(input: &str) -> Option<Location> {
    let input = input.trim();
    if input
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("uid:"))
    {
        let number = input[4..].trim();
        return (!number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| number.parse::<NonZeroU64>().ok().map(Location::from))
            .flatten();
    }
    let url = if input.starts_with("space.bilibili.com/") {
        Url::parse(&format!("https://{input}")).ok()?
    } else {
        Url::parse(input).ok()?
    };
    if let Some(PageLink::SpaceCollection { uid, id }) = PageLink::from_url(&url) {
        return Some(Location {
            uid,
            shelf: Shelf::List(id),
        });
    }
    let link = SpaceLink::from_url(&url)?;
    let shelf = match link.section {
        SpaceSection::Home => Shelf::Start,
        SpaceSection::Videos => Shelf::Videos,
        SpaceSection::Collections => Shelf::Collections,
        SpaceSection::Articles => Shelf::Articles,
        SpaceSection::Dynamics => Shelf::Posts,
        SpaceSection::Favorites => Shelf::Favorites,
        SpaceSection::Bangumi => Shelf::Series,
        SpaceSection::Courses => Shelf::Courses,
    };
    Some(Location {
        uid: link.uid,
        shelf,
    })
}

fn block_error(_: impl std::fmt::Display) -> RequestError {
    RequestError::Retryable("无法访问本机屏蔽名单，请重试。".into())
}

pub fn blocked(app: &Application) -> Result<app_core::history::BlockedCreators, RequestError> {
    app.history()
        .map_err(block_error)?
        .blocked_creators()
        .map_err(block_error)
}

pub fn blocked_uids(
    app: &Application,
) -> Result<std::collections::HashSet<NonZeroU64>, RequestError> {
    app.history()
        .map_err(block_error)?
        .blocked_author_uids()
        .map_err(block_error)
}

pub fn hide(app: &Application, uid: NonZeroU64, name: &str) -> Result<(), RequestError> {
    let name = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect::<String>();
    app.history()
        .map_err(block_error)?
        .block_author(uid, &name)
        .map_err(block_error)
}

pub fn unhide(app: &Application, uid: NonZeroU64) -> Result<(), RequestError> {
    app.history()
        .map_err(block_error)?
        .unblock_author(uid)
        .map_err(block_error)
}

pub fn profile(app: &Application, uid: NonZeroU64) -> Result<Profile, RequestError> {
    let space = app.space_client()?;
    let profile = space.profile(uid)?;
    app.verify_reader(
        Purpose::Main,
        space.uid().map_or(Identity::Guest, Identity::Saved),
    )?;
    Ok(profile)
}

fn validate_cursor(cursor: Option<&Cursor>) -> Result<(), RequestError> {
    if cursor.is_some_and(|cursor| {
        cursor.page == 0
            || cursor.page == u64::MAX
            || cursor.offset.as_ref().is_some_and(|s| s.len() > 8192)
    }) {
        return Err(RequestError::Unavailable(
            "投稿分页位置无效，请重新打开作品页。".into(),
        ));
    }
    Ok(())
}

pub(crate) fn card(owner: Location, item: ContentItem) -> Option<Card> {
    let target = match item.target {
        ItemTarget::Link(link) => Target::from_link(link),
        ItemTarget::Collection(id) => Some(Target::Creator(Location {
            uid: owner.uid,
            shelf: Shelf::List(id),
        })),
        ItemTarget::None => None,
    }
    .or_else(|| {
        item.article_id
            .map(|id| Target::Reading(ArticleSource::Read(id).into()))
    })?;
    let target = match target {
        Target::Reading(source) if owner.shelf == Shelf::Posts => Target::Reading(source.as_post()),
        other => other,
    };
    let badge = match target {
        Target::Creator(location) => Some(location.shelf.label()),
        Target::Reading(_) if owner.shelf == Shelf::Posts => Some("动态"),
        Target::Reading(_) => Some("图文"),
        Target::Series(_) | Target::TimedSeries(..) => Some("番剧"),
        Target::Live(_) => Some("直播"),
        _ => None,
    }
    .map(str::to_owned);
    let metadata = item.video_metadata;
    let date = metadata.as_ref().and_then(|v| v.published_at).map(|v| {
        v.with_timezone(&chrono::Local)
            .format("%Y-%m-%d")
            .to_string()
    });
    let author = date
        .or_else(|| metadata.as_ref()?.creator.clone())
        .unwrap_or_else(|| item.description.chars().take(128).collect());
    let title = if item.title.trim().is_empty() {
        owner.shelf.label().to_owned()
    } else {
        item.title
    };
    Some(Card {
        target,
        title,
        owner: author,
        cover: item.image,
        views: metadata.as_ref().and_then(|v| v.views),
        duration: metadata.as_ref().and_then(|v| v.duration),
        document: None,
        post: None,
        published: None,
        owner_id: None,
        danmaku: None,
        viewed_at: None,
        history_key: None,
        progress: None,
        badge,
    })
}

pub fn overview(profile: Profile) -> Page {
    let at = Location {
        uid: profile.uid,
        shelf: Shelf::Overview,
    };
    let items = profile
        .previews
        .into_iter()
        .flat_map(|(kind, page)| {
            page.items.into_iter().filter_map(move |item| {
                let mut card = card(at, item)?;
                card.badge.get_or_insert_with(|| kind.label().into());
                Some(card)
            })
        })
        .collect();
    Page { items, next: None }
}

pub fn page(
    app: &Application,
    query: &Query,
    cursor: Option<&Position>,
) -> Result<Page, RequestError> {
    filtered_page(app, query, cursor, &Default::default())
}

pub(crate) fn filtered_page(
    app: &Application,
    query: &Query,
    cursor: Option<&Position>,
    filters: &app_core::dynamics::Filters,
) -> Result<Page, RequestError> {
    let space = app.space_client()?;
    let reader = space.uid();
    let cursor = cursor
        .map(|position| position.validate(query, reader))
        .transpose()?;
    let Location { uid, shelf } = query.at;
    if (query.mine
        || matches!(
            shelf,
            Shelf::Following
                | Shelf::FollowingGroup(_)
                | Shelf::Fans
                | Shelf::MutualFans
                | Shelf::Blacklist
        ))
        && reader != Some(uid)
    {
        return Err(RequestError::Unavailable("主账号已变更".into()));
    }
    if shelf == Shelf::Mutual {
        match reader {
            None => return Err(RequestError::SignIn("登录主账号后可查看共同关注".into())),
            Some(current) if current == uid => {
                return Err(RequestError::Unavailable("无法查看自己的共同关注".into()));
            }
            Some(_) => {}
        }
    }
    let get = |kind| space.content(uid, kind, &query.keyword, cursor);
    let result = match shelf {
        Shelf::RecentCoins | Shelf::RecentLikes if reader != Some(uid) => {
            return Err(RequestError::Unavailable("主账号已变更".into()));
        }
        Shelf::RecentCoins => get(ContentKind::RecentCoins),
        Shelf::RecentLikes => get(ContentKind::RecentLikes),
        Shelf::Start | Shelf::Videos => get(ContentKind::Videos),
        Shelf::Overview => return Ok(overview(profile(app, uid)?)),
        Shelf::Courses => get(ContentKind::Courses),
        Shelf::Collections => get(ContentKind::Collections),
        Shelf::Articles => get(ContentKind::Articles),
        Shelf::Uploads => get(ContentKind::AllUploads),
        Shelf::Charging => get(ContentKind::ChargingVideos),
        Shelf::Audio => get(ContentKind::Audio),
        Shelf::Comics => get(ContentKind::Comics),
        Shelf::Account(_) => return Err(RequestError::Unavailable("账号资料没有投稿列表".into())),
        Shelf::Fans
        | Shelf::MutualFans
        | Shelf::Mutual
        | Shelf::Following
        | Shelf::FollowingGroup(_)
        | Shelf::Blacklist
        | Shelf::Medals => {
            let person = |id: NonZeroU64,
                          name: String,
                          avatar: Option<String>,
                          description: String,
                          badge: Option<String>| Card {
                target: Target::Creator(id.into()),
                title: name,
                owner: description,
                cover: avatar,
                owner_id: Some(id),
                duration: None,
                views: None,
                document: None,
                post: None,
                published: None,
                danmaku: None,
                viewed_at: None,
                history_key: None,
                progress: None,
                badge,
            };
            let (items, next) = if shelf == Shelf::Medals {
                if reader.is_none() {
                    return Err(RequestError::SignIn("登录主账号后可查看粉丝勋章。".into()));
                }
                let items = space
                    .medals(uid)?
                    .into_iter()
                    .filter_map(|m| {
                        Some(person(
                            m.user?,
                            m.creator.unwrap_or_else(|| m.name.clone()),
                            m.avatar,
                            format!("{} · Lv.{}", m.name, m.level),
                            None,
                        ))
                    })
                    .collect();
                (items, None)
            } else {
                let target = match shelf {
                    Shelf::Following => RelationList::Following {
                        uid,
                        order: FollowOrder::default(),
                    },
                    Shelf::FollowingGroup(id) => RelationList::Group {
                        owner: uid,
                        group: GroupId(id),
                        order: FollowOrder::default(),
                    },
                    Shelf::Fans => RelationList::Fans(uid),
                    Shelf::MutualFans => RelationList::MutualFans(uid),
                    Shelf::Mutual => RelationList::Mutual(uid),
                    Shelf::Blacklist => RelationList::Blacklist,
                    _ => unreachable!(),
                };
                let number = cursor
                    .and_then(|c| NonZeroU64::new(c.page))
                    .unwrap_or(NonZeroU64::MIN);
                let result = space.relation_list(&target, number)?;
                let items = result
                    .users
                    .into_iter()
                    .map(|user| {
                        let badge = if user.relationship.special {
                            Some("特别关注".to_owned())
                        } else if user.relationship.state == FollowState::Mutual {
                            Some("互相关注".to_owned())
                        } else {
                            None
                        };
                        person(
                            user.uid,
                            user.name,
                            user.avatar,
                            user.signature.unwrap_or_default(),
                            badge,
                        )
                    })
                    .collect();
                let next = result.has_more.then(|| Cursor::next(number.get(), None));
                (items, next)
            };
            app.verify_reader(
                Purpose::Main,
                reader.map_or(Identity::Guest, Identity::Saved),
            )?;
            return Ok(Page {
                items,
                next: next_position(query, reader, cursor, next),
            });
        }
        Shelf::Posts | Shelf::PostVideos | Shelf::PostPictures => {
            use app_core::dynamics::{FeedItem, Source};
            let page = cursor.map_or(1, |c| c.page);
            let dynamic = space.dynamic_posts(
                uid,
                &query.keyword,
                page,
                cursor.and_then(|c| c.offset.as_deref()),
                match shelf {
                    Shelf::PostVideos => Source::Video,
                    Shelf::PostPictures => Source::TextAndImage,
                    _ => Source::User(uid),
                },
            )?;
            let identity = reader.map_or(Identity::Guest, Identity::Saved);
            app.verify_reader(Purpose::Main, identity)?;
            let blocked = blocked(app)?;
            let items = dynamic
                .items
                .into_iter()
                .filter_map(|item| match item {
                    FeedItem::Post(mut post) => {
                        if !filters.allows(&post, &|id| blocked.contains_key(&id)) {
                            return None;
                        }
                        crate::social::apply_cards(filters, &mut post);
                        Some(crate::article::social_card(*post, identity))
                    }
                    FeedItem::Folded(_) => None,
                })
                .collect();
            let next = dynamic.next.map(|offset| Cursor::next(page, Some(offset)));
            return Ok(Page {
                items,
                next: next_position(query, reader, cursor, next),
            });
        }
        Shelf::Books => get(ContentKind::ArticleCollections),
        Shelf::Favorites => get(ContentKind::Favorites),
        Shelf::Subscriptions => get(ContentKind::FavoriteSubscriptions),
        Shelf::Series => get(ContentKind::Bangumi),
        Shelf::Cinema => get(ContentKind::Cinema),
        Shelf::List(id) => space.collection(uid, id, cursor),
    }?;
    app.verify_reader(
        Purpose::Main,
        reader.map_or(Identity::Guest, Identity::Saved),
    )?;
    let items = result
        .items
        .into_iter()
        .filter_map(|item| card(query.at, item))
        .collect();
    let next = next_position(query, reader, cursor, result.next);
    Ok(Page { items, next })
}

fn next_position(
    query: &Query,
    reader: Option<NonZeroU64>,
    cursor: Option<&Cursor>,
    next: Option<Cursor>,
) -> Option<catalog::Cursor> {
    next.filter(|p| {
        validate_cursor(Some(p)).is_ok()
            && p.page > cursor.map_or(1, |prev| prev.page)
            && p.page <= 1000
            && p.offset
                .as_ref()
                .is_none_or(|s| !s.is_empty() && cursor.and_then(|q| q.offset.as_ref()) != Some(s))
    })
    .map(|cursor| {
        catalog::Cursor::Uploads(Position {
            reader,
            at: query.at,
            keyword: query.keyword.clone(),
            cursor,
        })
    })
}

fn require_owner_space(
    app: &Application,
    owner: NonZeroU64,
) -> Result<app_core::space::SpaceClient, RequestError> {
    let space = app.space_client()?;
    match space.uid() {
        None => Err(RequestError::SignIn("请先登录主账号。".into())),
        Some(current) if current != owner => Err(RequestError::Unavailable("主账号已变更".into())),
        Some(_) => Ok(space),
    }
}

pub fn validate_group_name(name: &str) -> Result<String, RequestError> {
    let trimmed = name.trim();
    if (1..=16).contains(&trimmed.chars().count()) {
        Ok(trimmed.to_owned())
    } else {
        Err(RequestError::Unavailable(
            "分组名称需要 1 至 16 个字符。".into(),
        ))
    }
}

fn require_custom_group(id: GroupId) -> Result<(), RequestError> {
    if id.is_custom() {
        Ok(())
    } else {
        Err(RequestError::Unavailable("请选择自定义关注分组。".into()))
    }
}

pub fn follow_groups(
    app: &Application,
    owner: NonZeroU64,
) -> Result<Vec<FollowGroup>, RequestError> {
    let space = require_owner_space(app, owner)?;
    let groups = space.follow_groups(owner)?;
    app.verify_reader(Purpose::Main, Identity::Saved(owner))?;
    Ok(groups)
}

pub fn create_follow_group(
    app: &Application,
    owner: NonZeroU64,
    name: &str,
) -> Result<(), RequestError> {
    let name = validate_group_name(name)?;
    let space = require_owner_space(app, owner)?;
    space.edit_relations(owner, RelationEdit::CreateGroup(name))?;
    app.verify_reader(Purpose::Main, Identity::Saved(owner))
}

pub fn rename_follow_group(
    app: &Application,
    owner: NonZeroU64,
    id: GroupId,
    name: &str,
) -> Result<(), RequestError> {
    require_custom_group(id)?;
    let name = validate_group_name(name)?;
    let space = require_owner_space(app, owner)?;
    space.edit_relations(owner, RelationEdit::RenameGroup(id, name))?;
    app.verify_reader(Purpose::Main, Identity::Saved(owner))
}

pub fn delete_follow_group(
    app: &Application,
    owner: NonZeroU64,
    id: GroupId,
) -> Result<(), RequestError> {
    require_custom_group(id)?;
    let space = require_owner_space(app, owner)?;
    space.edit_relations(owner, RelationEdit::DeleteGroup(id))?;
    app.verify_reader(Purpose::Main, Identity::Saved(owner))
}

pub fn sort_follow_groups(
    app: &Application,
    owner: NonZeroU64,
    order: &[GroupId],
) -> Result<(), RequestError> {
    if order.is_empty() {
        return Err(RequestError::Unavailable("没有可排序的自定义分组。".into()));
    }
    let mut seen = BTreeSet::new();
    for &id in order {
        require_custom_group(id)?;
        if !seen.insert(id) {
            return Err(RequestError::Unavailable("分组排序包含重复项。".into()));
        }
    }
    let space = require_owner_space(app, owner)?;
    space.edit_relations(owner, RelationEdit::SortGroups(order.to_vec()))?;
    app.verify_reader(Purpose::Main, Identity::Saved(owner))
}

#[derive(Debug)]
pub struct BatchSummary {
    pub requested: usize,
    pub succeeded: BTreeSet<NonZeroU64>,
    pub failed: Vec<(NonZeroU64, RequestError)>,
    pub paused: Option<RequestError>,
    pub pending: usize,
}

impl BatchSummary {
    pub fn from_result(requested: usize, result: RelationBatchResult) -> Self {
        let pending = requested.saturating_sub(result.completed.len());
        let mut succeeded = BTreeSet::new();
        let mut failed = Vec::new();
        for (uid, outcome) in result.completed {
            match outcome {
                Ok(()) => {
                    succeeded.insert(uid);
                }
                Err(error) => failed.push((uid, error)),
            }
        }
        Self {
            requested,
            succeeded,
            failed,
            paused: result.paused,
            pending,
        }
    }

    pub fn has_failures(&self) -> bool {
        !self.failed.is_empty() || self.paused.is_some()
    }

    pub fn message(&self) -> String {
        if let Some(error) = &self.paused {
            if self.requested == 1 {
                error.to_string()
            } else {
                format!(
                    "已完成 {} 项，失败 {} 项，暂停 {} 项：{error}",
                    self.succeeded.len(),
                    self.failed.len(),
                    self.pending
                )
            }
        } else if let Some((_, error)) = self.failed.first() {
            if self.requested == 1 {
                error.to_string()
            } else {
                format!(
                    "已完成 {} 项，{} 项失败：{error}",
                    self.succeeded.len(),
                    self.failed.len()
                )
            }
        } else {
            format!("已完成 {} 项", self.succeeded.len())
        }
    }
}

pub fn edit_connections(
    app: &Application,
    owner: NonZeroU64,
    edit: ConnectionEdit,
    targets: BTreeSet<NonZeroU64>,
) -> Result<BatchSummary, RequestError> {
    if targets.is_empty() {
        return Err(RequestError::Unavailable("请至少选择一位用户。".into()));
    }
    if targets.contains(&owner) {
        return Err(RequestError::Unavailable("不能对自己执行此操作。".into()));
    }
    if let ConnectionEdit::AssignGroups(groups) = &edit {
        for &id in groups {
            require_custom_group(id)?;
        }
    }
    let space = require_owner_space(app, owner)?;
    let requested = targets.len();
    let affects_following = matches!(
        edit,
        ConnectionEdit::Relationship(
            RelationshipChange::Follow | RelationshipChange::Unfollow | RelationshipChange::Block
        )
    );
    let result = space.edit_connections(owner, edit, targets)?;
    if affects_following {
        app_core::snapshots::mine_following(owner).remove(app.snapshots());
    }
    app.verify_reader(Purpose::Main, Identity::Saved(owner))?;
    Ok(BatchSummary::from_result(requested, result))
}

pub fn batch_assign_groups(
    app: &Application,
    owner: NonZeroU64,
    groups: BTreeSet<GroupId>,
    targets: BTreeSet<NonZeroU64>,
) -> Result<BatchSummary, RequestError> {
    edit_connections(app, owner, ConnectionEdit::AssignGroups(groups), targets)
}

pub fn batch_unfollow(
    app: &Application,
    owner: NonZeroU64,
    targets: BTreeSet<NonZeroU64>,
) -> Result<BatchSummary, RequestError> {
    edit_connections(
        app,
        owner,
        ConnectionEdit::Relationship(RelationshipChange::Unfollow),
        targets,
    )
}

pub fn batch_remove_fans(
    app: &Application,
    owner: NonZeroU64,
    targets: BTreeSet<NonZeroU64>,
) -> Result<BatchSummary, RequestError> {
    edit_connections(
        app,
        owner,
        ConnectionEdit::Relationship(RelationshipChange::RemoveFan),
        targets,
    )
}

pub fn batch_unblock(
    app: &Application,
    owner: NonZeroU64,
    targets: BTreeSet<NonZeroU64>,
) -> Result<BatchSummary, RequestError> {
    edit_connections(
        app,
        owner,
        ConnectionEdit::Relationship(RelationshipChange::Unblock),
        targets,
    )
}

pub fn relationship(
    app: &Application,
    owner: NonZeroU64,
    target: NonZeroU64,
) -> Result<Relationship, RequestError> {
    if target == owner {
        return Ok(Relationship::default());
    }
    let space = require_owner_space(app, owner)?;
    let relation = space.relationship(owner, target)?;
    app.verify_reader(Purpose::Main, Identity::Saved(owner))?;
    Ok(relation)
}

pub fn set_special_follow(
    app: &Application,
    owner: NonZeroU64,
    target: NonZeroU64,
    special: bool,
) -> Result<(), RequestError> {
    if target == owner {
        return Err(RequestError::Unavailable("不能对自己执行此操作。".into()));
    }
    let space = require_owner_space(app, owner)?;
    space.edit_relations(owner, RelationEdit::Special(target, special))?;
    app.verify_reader(Purpose::Main, Identity::Saved(owner))
}

pub fn remove_fan(
    app: &Application,
    owner: NonZeroU64,
    target: NonZeroU64,
) -> Result<(), RequestError> {
    if target == owner {
        return Err(RequestError::Unavailable("不能对自己执行此操作。".into()));
    }
    let space = require_owner_space(app, owner)?;
    space.edit_relations(
        owner,
        RelationEdit::Relationship(target, RelationshipChange::RemoveFan),
    )?;
    app.verify_reader(Purpose::Main, Identity::Saved(owner))
}

pub fn report_user(
    app: &Application,
    owner: NonZeroU64,
    target: NonZeroU64,
    content: BTreeSet<ReportContent>,
    reason: Option<ReportReason>,
) -> Result<(), RequestError> {
    if target == owner {
        return Err(RequestError::Unavailable("不能举报自己。".into()));
    }
    if content.is_empty() {
        return Err(RequestError::Unavailable("请至少选择一项违规内容。".into()));
    }
    let space = require_owner_space(app, owner)?;
    space.edit_relations(
        owner,
        RelationEdit::Report {
            target,
            content,
            reason,
        },
    )?;
    app.verify_reader(Purpose::Main, Identity::Saved(owner))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_space_switches_streams_without_leaking_a_search_to_another_filter() {
        let owner = NonZeroU64::MIN;
        let posts = Query::mine(owner, Shelf::Posts).search(" rust ");
        let position = Position {
            reader: Some(owner),
            at: posts.at,
            keyword: posts.keyword.clone(),
            cursor: Cursor::next(1, None),
        };
        assert!(position.validate(&posts, Some(owner)).is_ok());
        for section in [Shelf::PostVideos, Shelf::PostPictures, Shelf::Uploads] {
            let query = Query::mine(owner, section).search("rust");
            assert_eq!(query.keyword, "rust");
            assert!(position.validate(&query, Some(owner)).is_err());
        }
        assert!(!Query::from(Location::from(owner)).mine);
    }

    #[test]
    fn space_links_keep_the_creator_id_without_capturing_plain_numeric_searches() {
        for (path, shelf) in [("", Shelf::Start), ("/video", Shelf::Videos)] {
            assert_eq!(
                direct(&format!("https://space.bilibili.com/42{path}"))
                    .unwrap()
                    .shelf,
                shelf
            );
        }
        for link in [
            "https://space.bilibili.com/42",
            "https://space.bilibili.com/42/video?from=share",
            "space.bilibili.com/42/",
            "uid:42",
        ] {
            assert_eq!(direct(link).unwrap().uid.get(), 42);
        }
        for link in [
            "42",
            "uid:0",
            "uid:+42",
            "https://space.bilibili.com/0",
            "https://space.bilibili.com.invalid/42",
            "https://user@space.bilibili.com/42",
            "https://www.bilibili.com/video/av42",
            "https://space.bilibili.com/42/unknown",
        ] {
            assert!(direct(link).is_none());
        }
    }

    #[test]
    fn valid_native_video_cursors_are_passed_through_and_overflowing_pages_are_rejected() {
        assert!(validate_cursor(None).is_ok());
        let mut cursor = Cursor::next(1, Some("opaque-next-position".into()));
        let original = cursor.clone();
        assert!(validate_cursor(Some(&cursor)).is_ok());
        assert_eq!(cursor, original);
        cursor.page = 0;
        assert!(validate_cursor(Some(&cursor)).is_err());
        cursor.page = u64::MAX;
        assert!(validate_cursor(Some(&cursor)).is_err());
    }

    #[test]
    fn scoped_positions_cannot_cross_a_creator_tab_query_or_reader() {
        let owner = NonZeroU64::MIN;
        let query = Query::from(Location {
            uid: owner,
            shelf: Shelf::Videos,
        })
        .search(" abc ");
        let cursor = Position {
            reader: None,
            at: query.at,
            keyword: query.keyword.clone(),
            cursor: Cursor::next(1, None),
        };
        assert!(cursor.validate(&query, None).is_ok());
        assert!(cursor.validate(&query, Some(owner)).is_err());
        assert!(cursor.validate(&query.search("def"), None).is_err());
        let mut other = query.clone();
        other.at.shelf = Shelf::Posts;
        assert!(cursor.validate(&other, None).is_err());
        other.at.uid = NonZeroU64::new(2).unwrap();
        other.at.shelf = Shelf::Videos;
        assert!(cursor.validate(&other, None).is_err());
        assert_eq!(query.keyword, "abc");
        assert!(!format!("{cursor:?}").contains("abc"));
    }

    #[test]
    fn link_keeps_a_specific_collection_and_scope() {
        assert!(matches!(
            direct("https://space.bilibili.com/42/lists/3?type=series"),
            Some(Location {
                shelf: Shelf::List(CollectionId::Series(_)),
                ..
            })
        ));
        assert_eq!(
            direct("space.bilibili.com/42/article").unwrap().shelf,
            Shelf::Articles
        );
        assert_eq!(
            direct("space.bilibili.com/42/dynamic").unwrap().shelf,
            Shelf::Posts
        );
        assert_eq!(
            direct("space.bilibili.com/42/favlist").unwrap().shelf,
            Shelf::Favorites
        );
        assert_eq!(
            direct("space.bilibili.com/42/cheese").unwrap().shelf,
            Shelf::Courses
        );
    }
    #[test]
    fn follow_group_validation_and_batch_summary_cover_partial_failures_and_pauses() {
        assert_eq!(validate_group_name(" 技术 ").unwrap(), "技术");
        assert!(validate_group_name("   ").is_err());
        assert!(validate_group_name(&"字".repeat(16)).is_ok());
        assert!(validate_group_name(&"字".repeat(17)).is_err());

        let u1 = NonZeroU64::new(10).unwrap();
        let u2 = NonZeroU64::new(20).unwrap();
        let ok = BatchSummary::from_result(
            2,
            RelationBatchResult {
                completed: vec![(u1, Ok(())), (u2, Ok(()))],
                paused: None,
            },
        );
        assert!(!ok.has_failures());
        assert_eq!(ok.succeeded, BTreeSet::from([u1, u2]));
        assert_eq!(ok.pending, 0);
        assert_eq!(ok.message(), "已完成 2 项");

        let partial = BatchSummary::from_result(
            3,
            RelationBatchResult {
                completed: vec![
                    (u1, Ok(())),
                    (u2, Err(RequestError::Retryable("网络繁忙".into()))),
                ],
                paused: Some(RequestError::Retryable("触发频率限制".into())),
            },
        );
        assert!(partial.has_failures());
        assert_eq!(partial.succeeded, BTreeSet::from([u1]));
        assert_eq!(partial.failed.len(), 1);
        assert_eq!(partial.pending, 1);
        assert!(
            partial
                .message()
                .contains("已完成 1 项，失败 1 项，暂停 1 项")
        );

        assert!(Shelf::FollowingGroup(42).directory());
        assert!(Shelf::FollowingGroup(42).is_following());
        assert_eq!(Shelf::FollowingGroup(42).follow_group(), Some(GroupId(42)));
        assert!(Shelf::FollowingGroup(42).supports_relation_batch());
        assert!(Shelf::Blacklist.directory());
        assert!(Shelf::Blacklist.supports_relation_batch());
        assert!(!Shelf::Medals.supports_relation_batch());
    }

    #[test]
    fn follow_group_and_batch_mutations_validate_inputs_and_require_sign_in() {
        let client = crate::catalog::engagement::test_client();
        let owner = NonZeroU64::MIN;
        let other = NonZeroU64::new(2).unwrap();

        assert!(matches!(
            futures_executor::block_on(client.read(crate::Priority::Interactive, move |app| {
                follow_groups(app, owner)
            })),
            Err(RequestError::SignIn(_))
        ));
        assert!(matches!(
            futures_executor::block_on(
                client.write(move |app| create_follow_group(app, owner, "技术"))
            ),
            Err(RequestError::SignIn(_))
        ));
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| rename_follow_group(
                app,
                owner,
                GroupId::DEFAULT,
                "默认"
            ))),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| delete_follow_group(
                app,
                owner,
                GroupId::SPECIAL
            ))),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| sort_follow_groups(
                app,
                owner,
                &[GroupId(10), GroupId(10)]
            ))),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| batch_unfollow(
                app,
                owner,
                BTreeSet::new()
            ))),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| batch_unfollow(
                app,
                owner,
                BTreeSet::from([owner])
            ))),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| batch_assign_groups(
                app,
                owner,
                BTreeSet::from([GroupId::SPECIAL]),
                BTreeSet::from([other])
            ))),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| batch_remove_fans(
                app,
                owner,
                BTreeSet::from([other])
            ))),
            Err(RequestError::SignIn(_))
        ));
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| batch_unblock(
                app,
                owner,
                BTreeSet::from([other])
            ))),
            Err(RequestError::SignIn(_))
        ));
        assert!(matches!(
            futures_executor::block_on(
                client.write(move |app| set_special_follow(app, owner, owner, true))
            ),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            futures_executor::block_on(
                client.write(move |app| set_special_follow(app, owner, other, true))
            ),
            Err(RequestError::SignIn(_))
        ));
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| remove_fan(app, owner, owner))),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| remove_fan(app, owner, other))),
            Err(RequestError::SignIn(_))
        ));
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| report_user(
                app,
                owner,
                other,
                BTreeSet::new(),
                None
            ))),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| report_user(
                app,
                owner,
                owner,
                BTreeSet::from([ReportContent::Name]),
                Some(ReportReason::Harassment)
            ))),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| report_user(
                app,
                owner,
                other,
                BTreeSet::from([ReportContent::Avatar]),
                Some(ReportReason::Explicit)
            ))),
            Err(RequestError::SignIn(_))
        ));
        assert!(Shelf::Mutual.directory());
        assert!(!Shelf::Mutual.supports_relation_batch());
        assert!(Shelf::MutualFans.directory());
        assert!(Shelf::MutualFans.is_fans());
        assert!(Shelf::MutualFans.supports_relation_batch());
    }
}
