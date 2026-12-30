//! Read the public topic directory or the selected main account's timeline.
//! No mark-read, like, subscription or other write is implied by browsing.
use std::{fmt, num::NonZeroU64, sync::Arc, time::Duration};

use app_core::{
    Application, RequestError,
    accounts::{Identity, Purpose},
    comments::Picture,
    dynamics::{
        self, Access, CommentMode, Draft, DynamicAction, DynamicId, FeedItem, FeedPage,
        OTHER_REPORT_REASON, Person, Post, Reservation, ReservationControl, ReservationUpdate,
        Segment, Source, Stats, Topic, TopicAction, TopicSort, Vote,
    },
    links::PageLink,
    snapshots::{self, SnapshotLoad},
};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    article::{self, social_card, video_card},
    catalog::{Card, Cursor, Loaded, Page, Target},
};

#[derive(Clone)]
pub struct PostPreview {
    pub source: article::Source,
    pub author: Option<Person>,
    pub published: String,
    pub action: Option<String>,
    pub title: String,
    pub text: String,
    pub spans: Vec<app_core::article::ArticleSpan>,
    pub pictures: Vec<article::Image>,
    pub media: Option<PostMedia>,
    pub original: Option<Box<PostPreview>>,
    pub stats: Stats,
    pub commercial: bool,
    pub folded: Option<String>,
    pub pinned: bool,
    pub private: bool,
    pub owned: bool,
    pub topic: Option<Topic>,
    pub vote: Option<(NonZeroU64, Option<String>)>,
    pub reservation: Option<Reservation>,
    pub post: Option<Arc<Post>>,
}

#[derive(Clone)]
pub struct PostMedia {
    pub label: String,
    pub target: Option<Target>,
    pub cover: Option<String>,
    pub duration: Option<Duration>,
    pub views: Option<String>,
    pub danmaku: Option<String>,
    pub detail: Option<&'static str>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct FollowedAuthor {
    pub id: NonZeroU64,
    pub name: String,
    pub avatar: Option<String>,
    pub has_update: bool,
    pub room: Option<NonZeroU64>,
}

pub struct FollowingStrip {
    pub authors: Vec<FollowedAuthor>,
    pub has_more: bool,
}

fn strip_authors(
    mut page: dynamics::Page<dynamics::FollowedAuthor>,
    rooms: &[crate::live::LiveRoomCard],
) -> FollowingStrip {
    const LIMIT: usize = 32;
    ui_model::dynamics::merge_followed(&mut page.items, rooms);
    let has_more = page.next.is_some() || page.items.len() > LIMIT;
    let authors = page
        .items
        .into_iter()
        .take(LIMIT)
        .map(|author| {
            let Person { id, name, avatar } = author.person;
            FollowedAuthor {
                id,
                name: name.trim().chars().take(128).collect(),
                avatar: avatar
                    .as_deref()
                    .and_then(|url| crate::rich::thumbnail(url, 128)),
                has_update: author.has_update,
                room: author.room,
            }
        })
        .collect();
    FollowingStrip { authors, has_more }
}

pub(crate) fn invalidate_following(app: &Application, uid: NonZeroU64) {
    snapshots::mine_following(uid).remove(app.snapshots());
    snapshots::followed_authors(uid).remove(app.snapshots());
    snapshots::live_following(uid).remove(app.snapshots());
}

pub struct Authors {
    uid: NonZeroU64,
    page: dynamics::Page<dynamics::FollowedAuthor>,
}

impl Authors {
    pub fn cached(app: &Application) -> Result<(Option<Self>, bool), RequestError> {
        let uid = app
            .playback_account_for(Purpose::Main)?
            .uid
            .ok_or_else(sign_in)?;
        let (cached, refresh) =
            SnapshotLoad::Open.plan(|| snapshots::followed_authors(uid).read(app.snapshots()));
        Ok((cached.map(|page| Self { uid, page }), refresh))
    }

    pub fn fetch(app: &Application) -> Result<Self, RequestError> {
        let account = app.playback_account_for(Purpose::Main)?;
        let uid = account.uid.ok_or_else(sign_in)?;
        let cookie = account.cookie.as_ref().ok_or_else(sign_in)?;
        let revision = app.snapshots().revision();
        let page = app.dynamic_feed().dynamic_followed(None, Some(cookie))?;
        app.verify_reader(Purpose::Main, Identity::Saved(uid))?;
        snapshots::followed_authors(uid).write_at(app.snapshots(), revision, &page);
        Ok(Self { uid, page })
    }

    pub fn preview(&self) -> FollowingStrip {
        strip_authors(self.page.clone(), &[])
    }

    pub fn with_live(
        self,
        app: &Application,
        refresh: bool,
    ) -> Result<FollowingStrip, RequestError> {
        let account = app.playback_account_for(Purpose::Main)?;
        if account.uid != Some(self.uid) {
            return Err(sign_in());
        }
        let mode = if refresh {
            SnapshotLoad::Refresh
        } else {
            SnapshotLoad::Open
        };
        let context = app_core::network::ReadContext::current();
        let rooms = app_core::live_browse::followed_rooms(|number| {
            if context.cancelled() {
                return None;
            }
            crate::live::followed_page(app, &account, number, mode)
                .inspect_err(|error| {
                    log::warn!("followed live status unavailable ({})", error.diagnostic())
                })
                .ok()
        });
        app.verify_reader(Purpose::Main, Identity::Saved(self.uid))?;
        Ok(strip_authors(self.page, &rooms))
    }
}

fn sign_in() -> RequestError {
    RequestError::SignIn("登录主账号后可查看关注动态。".into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Link {
    Topic(NonZeroU64),
    Following(NonZeroU64),
}

impl Link {
    pub fn from_url(url: &Url) -> Option<Self> {
        if !matches!(url.scheme(), "https" | "http")
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return None;
        }
        match PageLink::from_url(url)? {
            PageLink::Topic(id) => Some(Self::Topic(id)),
            _ => None,
        }
    }

    pub fn key(self) -> String {
        match self {
            Self::Topic(id) => format!("topic/{id}"),
            Self::Following(id) => format!("following/{id}"),
        }
    }

    pub fn query(self, title: String) -> Query {
        let stream = match self {
            Self::Topic(id) => Stream::Topic { id, sort: None },
            Self::Following(id) => Stream::Following(id),
        };
        Query {
            stream,
            title,
            video_only: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Filter {
    All,
    Video,
    Pictures,
    Forward,
    Series,
}

impl From<ui_model::navigation::FeedTab> for Filter {
    fn from(tab: ui_model::navigation::FeedTab) -> Self {
        use ui_model::navigation::FeedTab;
        match tab {
            FeedTab::All => Self::All,
            FeedTab::Video => Self::Video,
            FeedTab::TextAndImage => Self::Pictures,
            FeedTab::Forward => Self::Forward,
            FeedTab::Pgc => Self::Series,
        }
    }
}

impl Filter {
    fn source(self) -> Source {
        match self {
            Self::All => Source::All,
            Self::Video => Source::Video,
            Self::Pictures => Source::TextAndImage,
            Self::Forward => Source::Forward,
            Self::Series => Source::Pgc,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部动态",
            Self::Video => "视频",
            Self::Pictures => "图文",
            Self::Forward => "转发",
            Self::Series => "番剧与影视",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stream {
    Topics(String),
    Topic { id: NonZeroU64, sort: Option<i32> },
    Timeline(Filter),
    Authors,
    Following(NonZeroU64),
}

impl Stream {
    fn needs_sign_in(&self) -> bool {
        !matches!(self, Self::Topics(_) | Self::Topic { .. })
    }

    fn feed(&self, effective_sort: Option<i32>) -> Option<Source> {
        match self {
            Self::Topic { id, sort } => Some(Source::Topic {
                id: *id,
                sort: sort.or(effective_sort),
            }),
            Self::Timeline(filter) => Some(filter.source()),
            Self::Following(id) => Some(Source::Followed(*id)),
            _ => None,
        }
    }

    pub fn link(&self) -> Option<Link> {
        match self {
            Self::Topic { id, .. } => Some(Link::Topic(*id)),
            Self::Following(id) => Some(Link::Following(*id)),
            _ => None,
        }
    }

    pub fn directory(&self) -> bool {
        matches!(self, Self::Topics(_) | Self::Authors)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Query {
    pub stream: Stream,
    pub title: String,
    pub video_only: bool,
}

impl From<Stream> for Query {
    fn from(stream: Stream) -> Self {
        Self {
            stream,
            title: String::new(),
            video_only: false,
        }
    }
}

impl Query {
    pub fn video_timeline() -> Self {
        Self {
            stream: Stream::Timeline(Filter::Video),
            title: String::new(),
            video_only: true,
        }
    }

    pub fn followed_videos(uid: NonZeroU64, title: String) -> Self {
        Self {
            stream: Stream::Following(uid),
            title,
            video_only: true,
        }
    }
    pub fn topics(keyword: &str) -> Self {
        let keyword = keyword
            .trim()
            .trim_matches('#')
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect();
        Stream::Topics(keyword).into()
    }

    pub fn heading(&self) -> String {
        match &self.stream {
            Stream::Topics(keyword) if !keyword.is_empty() => format!("话题  ·  {keyword}"),
            Stream::Topics(_) => "动态与话题".into(),
            Stream::Timeline(filter) => format!("关注  ·  {}", filter.label()),
            Stream::Authors => "关注的 UP 主".into(),
            Stream::Following(_) if !self.title.is_empty() => format!("动态  ·  {}", self.title),
            Stream::Following(_) => "UP 主动态".into(),
            Stream::Topic { .. } if !self.title.is_empty() => {
                format!("#{}#", self.title.trim_matches('#'))
            }
            Stream::Topic { .. } => "话题动态".into(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    reader: Option<NonZeroU64>,
    stream: Stream,
    effective_sort: Option<i32>,
    page: u16,
    offset: String,
}

impl fmt::Debug for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SocialPosition")
    }
}

#[derive(Clone, Default)]
pub struct Order {
    pub sorts: Vec<TopicSort>,
    pub selected: Option<i32>,
    pub folded: bool,
}

impl Order {
    fn receive(&mut self, page: &FeedPage, requested: Option<i32>) {
        if self.sorts.is_empty() {
            for sort in page.sorts.iter().take(16) {
                if sort.label.trim().is_empty() || self.sorts.iter().any(|v| v.id == sort.id) {
                    continue;
                }
                self.sorts.push(TopicSort {
                    id: sort.id,
                    label: sort.label.trim().chars().take(20).collect(),
                });
            }
        }
        self.selected = requested.or(self.selected).or(page.default_sort);
    }
}

#[derive(Clone, Debug)]
pub struct Heading {
    pub id: NonZeroU64,
    pub title: String,
    pub description: String,
    pub likes: u64,
    pub liked: bool,
    pub favorite: bool,
    pub signed_in: bool,
}

pub fn topic(app: &Application, id: NonZeroU64) -> Result<Heading, RequestError> {
    let account = app.playback_account_for(Purpose::Main)?;
    let detail = app
        .dynamic_feed()
        .dynamic_topic(id, account.cookie.as_ref())?;
    app.verify_reader(
        Purpose::Main,
        account.uid.map_or(Identity::Guest, Identity::Saved),
    )?;
    Ok(Heading {
        id: detail.topic.id,
        title: detail
            .topic
            .name
            .trim()
            .trim_matches('#')
            .chars()
            .take(128)
            .collect(),
        description: detail.description.trim().chars().take(2048).collect(),
        likes: detail.likes,
        liked: detail.liked,
        favorite: detail.favorite,
        signed_in: account.uid.is_some(),
    })
}

pub fn topic_report_url(id: NonZeroU64, name: &str) -> Url {
    dynamics::topic_report_url(&Topic {
        id,
        name: name.trim().trim_matches('#').to_owned(),
    })
}

pub fn topic_action(
    app: &Application,
    id: NonZeroU64,
    action: TopicAction,
) -> Result<(), RequestError> {
    let (session, buvid) = app.selected_session(Purpose::Main)?;
    let session = session.ok_or_else(|| RequestError::SignIn("登录主账号后可操作话题。".into()))?;
    let cookie = session.cookie_header(buvid.as_ref());
    app.dynamic_write()
        .dynamic_topic_action(&session, &cookie, id, action)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReactionKind {
    Likes,
    Reposts,
}

impl ReactionKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Likes => "点赞",
            Self::Reposts => "转发",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReactionItem {
    pub person: Person,
    pub action: String,
    pub post: Option<DynamicId>,
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReactionPage {
    pub items: Vec<ReactionItem>,
    pub next: Option<String>,
}

fn sanitize_reactions(
    page: dynamics::Page<dynamics::Reaction>,
    filter: Option<ReactionKind>,
    offset: Option<&str>,
) -> ReactionPage {
    let items = page
        .items
        .into_iter()
        .filter(|row| match filter {
            None => true,
            Some(ReactionKind::Likes) => row.action.contains('赞'),
            Some(ReactionKind::Reposts) => row.post.is_some() || row.action.contains("转发"),
        })
        .take(100)
        .map(|row| ReactionItem {
            person: Person {
                id: row.person.id,
                name: row.person.name.trim().chars().take(128).collect(),
                avatar: row
                    .person
                    .avatar
                    .as_deref()
                    .and_then(|url| crate::rich::thumbnail(url, 128)),
            },
            action: row.action.trim().chars().take(64).collect(),
            post: row.post,
            text: row
                .text
                .map(|s| s.trim().chars().take(512).collect::<String>())
                .filter(|s| !s.is_empty()),
        })
        .collect();
    let next = page
        .next
        .filter(|s| !s.is_empty() && s.len() <= 8192 && Some(s.as_str()) != offset);
    ReactionPage { items, next }
}

pub fn reactions(
    app: &Application,
    id: DynamicId,
    kind: ReactionKind,
    offset: Option<&str>,
) -> Result<ReactionPage, RequestError> {
    if let Some(cursor) = offset
        && (cursor.is_empty() || cursor.len() > 8192)
    {
        return Err(invalid());
    }
    let (session, buvid) = app.selected_session(Purpose::Main)?;
    let identity = session
        .as_ref()
        .map_or(Identity::Guest, |s| Identity::Saved(s.account().mid));
    let cookie = session.as_ref().map(|s| s.cookie_header(buvid.as_ref()));
    let access_key = session
        .as_ref()
        .and_then(|s| s.access_key())
        .map(str::to_owned);
    let (page, filter) = if let Some(key) = access_key.as_deref() {
        let page = match kind {
            ReactionKind::Likes => app
                .dynamic_reactions()
                .dynamic_likes(id, offset, Some(key))?,
            ReactionKind::Reposts => {
                app.dynamic_reactions()
                    .dynamic_reposts(id, offset, Some(key))?
            }
        };
        (page, None)
    } else {
        let page = app
            .dynamic_feed()
            .dynamic_reactions(id, offset, cookie.as_ref())?;
        (page, Some(kind))
    };
    app.verify_reader(Purpose::Main, identity)?;
    Ok(sanitize_reactions(page, filter, offset))
}

pub fn vote(app: &Application, id: NonZeroU64) -> Result<Vote, RequestError> {
    let account = app.playback_account_for(Purpose::Main)?;
    let identity = account.uid.map_or(Identity::Guest, Identity::Saved);
    let mut vote = app
        .dynamic_feed()
        .dynamic_vote(id, account.cookie.as_ref())?;
    app.verify_reader(Purpose::Main, identity)?;
    vote.title = vote.title.trim().chars().take(128).collect();
    for option in &mut vote.options {
        option.text = option.text.trim().chars().take(128).collect();
        option.image = option
            .image
            .as_deref()
            .and_then(|url| crate::rich::thumbnail(url, 144));
    }
    Ok(vote)
}

pub fn vote_ended(vote: &Vote, now: i64) -> bool {
    vote.ends_at.is_some_and(|end| end <= now)
}

pub fn is_vote_ended(vote: &Vote) -> bool {
    vote_ended(vote, chrono::Utc::now().timestamp())
}

pub fn format_vote_deadline(ends_at: i64) -> Option<String> {
    chrono::DateTime::from_timestamp(ends_at, 0).map(|end| {
        format!(
            "截止 {}",
            end.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M")
        )
    })
}

pub fn cast_vote(
    app: &Application,
    post: DynamicId,
    vote: NonZeroU64,
    choices: Vec<NonZeroU64>,
) -> Result<(), RequestError> {
    let mut unique = Vec::with_capacity(choices.len());
    for id in choices {
        if !unique.contains(&id) {
            unique.push(id);
        }
    }
    if unique.is_empty() {
        return Err(RequestError::Unavailable("请至少选择一个投票选项。".into()));
    }
    let (session, buvid) = app.selected_session(Purpose::Main)?;
    let session = session.ok_or_else(|| RequestError::SignIn("登录主账号后可参与投票。".into()))?;
    let cookie = session.cookie_header(buvid.as_ref());
    app.dynamic_attachments()
        .cast_dynamic_vote(&session, &cookie, post, vote, unique)
}

pub fn toggle_reservation(
    app: &Application,
    post: DynamicId,
    reservation: &Reservation,
) -> Result<ReservationUpdate, RequestError> {
    if !matches!(reservation.control, ReservationControl::Toggle(_)) {
        return Err(RequestError::Unavailable("当前预约不可操作。".into()));
    }
    let (session, buvid) = app.selected_session(Purpose::Main)?;
    let session = session.ok_or_else(|| RequestError::SignIn("登录主账号后可预约直播。".into()))?;
    let cookie = session.cookie_header(buvid.as_ref());
    app.dynamic_attachments()
        .click_dynamic_reservation(&session, &cookie, post, reservation)
}

pub fn apply_reservation_update(reservation: &mut Reservation, update: &ReservationUpdate) {
    if let ReservationControl::Toggle(toggle) = &mut reservation.control {
        toggle.status = update.status;
    }
    if let Some(total) = update.total {
        reservation.total = Some(total);
    }
    if let Some(participation) = &update.participation {
        reservation.participation = Some(participation.clone());
    }
}

const MAX_UPLOAD_PICTURE_BYTES: usize = 20 * 1024 * 1024;

pub fn validate_upload_picture(bytes: &[u8]) -> Result<&'static str, RequestError> {
    if bytes.is_empty() {
        return Err(RequestError::Unavailable("图片文件为空。".into()));
    }
    if bytes.len() > MAX_UPLOAD_PICTURE_BYTES {
        return Err(RequestError::Unavailable(
            "单张图片大小不能超过 20 MiB。".into(),
        ));
    }
    let format = image::guess_format(bytes)
        .map_err(|_| RequestError::Unavailable("仅支持 PNG、JPG、GIF 或 WebP 图片。".into()))?;
    let ext = match format {
        image::ImageFormat::Png => ".png",
        image::ImageFormat::Jpeg => ".jpg",
        image::ImageFormat::Gif => ".gif",
        image::ImageFormat::WebP => ".webp",
        _ => {
            return Err(RequestError::Unavailable(
                "仅支持 PNG、JPG、GIF 或 WebP 图片。".into(),
            ));
        }
    };
    Ok(ext)
}

pub fn upload_picture_bytes(app: &Application, bytes: &[u8]) -> Result<Picture, RequestError> {
    let ext = validate_upload_picture(bytes)?;
    let (session, buvid) = app.selected_session(Purpose::Main)?;
    let session = session.ok_or_else(|| RequestError::SignIn("登录主账号后可上传图片。".into()))?;
    let cookie = session.cookie_header(buvid.as_ref());
    app.dynamic_write()
        .upload_dynamic_picture_bytes(&session, &cookie, &format!("dyn{ext}"), bytes)
}

pub fn build_draft(
    title: &str,
    text: &str,
    pictures: Vec<Picture>,
    topic: Option<Topic>,
    access: Access,
    comments: CommentMode,
    repost: Option<DynamicId>,
) -> Result<Draft, RequestError> {
    let body = if text.is_empty() {
        Vec::new()
    } else {
        vec![Segment::Text(text.to_owned())]
    };
    let draft = Draft {
        title: title.trim().to_owned(),
        body,
        pictures,
        topic,
        access,
        comments,
        scheduled_at: None,
        vote: None,
        reservation: None,
        repost,
    };
    draft.validate()?;
    Ok(draft)
}

pub fn publish(app: &Application, draft: Draft) -> Result<Option<DynamicId>, RequestError> {
    draft.validate()?;
    let (session, buvid) = app.selected_session(Purpose::Main)?;
    let session = session.ok_or_else(|| RequestError::SignIn("登录主账号后可发布动态。".into()))?;
    let cookie = session.cookie_header(buvid.as_ref());
    app.dynamic_write()
        .publish_dynamic(&session, &cookie, draft)
}

pub fn edit(app: &Application, id: DynamicId, draft: Draft) -> Result<(), RequestError> {
    draft.validate()?;
    let (session, buvid) = app.selected_session(Purpose::Main)?;
    let session = session.ok_or_else(|| RequestError::SignIn("登录主账号后可编辑动态。".into()))?;
    let cookie = session.cookie_header(buvid.as_ref());
    app.dynamic_write()
        .edit_dynamic(&session, &cookie, id, draft)
}

pub fn search_topics(app: &Application, keyword: Option<&str>) -> Result<Vec<Topic>, RequestError> {
    let keyword = keyword
        .map(|s| s.trim().trim_matches('#').trim())
        .filter(|s| !s.is_empty());
    let account = app.playback_account_for(Purpose::Main)?;
    let identity = account.uid.map_or(Identity::Guest, Identity::Saved);
    let topics = app
        .dynamic_feed()
        .dynamic_topics(keyword, account.cookie.as_ref())?;
    app.verify_reader(Purpose::Main, identity)?;
    Ok(topics.into_iter().take(40).collect())
}

pub fn validate_action(action: &DynamicAction) -> Result<(), RequestError> {
    if let DynamicAction::Report { reason, detail, .. } = action
        && *reason == OTHER_REPORT_REASON
        && detail.trim().is_empty()
    {
        return Err(RequestError::Unavailable("请填写举报说明。".into()));
    }
    Ok(())
}

pub fn action(app: &Application, id: DynamicId, action: DynamicAction) -> Result<(), RequestError> {
    validate_action(&action)?;
    let (session, buvid) = app.selected_session(Purpose::Main)?;
    let session = session.ok_or_else(|| RequestError::SignIn("登录主账号后可操作动态。".into()))?;
    let cookie = session.cookie_header(buvid.as_ref());
    app.dynamic_write()
        .dynamic_action(&session, &cookie, id, action)
}

fn invalid() -> RequestError {
    RequestError::Unavailable("动态分页位置已失效，请重新加载。".into())
}

fn validate(
    reader: Option<NonZeroU64>,
    stream: &Stream,
    position: Option<&Position>,
) -> Result<(), RequestError> {
    if stream.needs_sign_in() && reader.is_none() {
        return Err(RequestError::SignIn("登录主账号后可查看关注动态。".into()));
    }
    if let Some(p) = position
        && (p.reader != reader
            || p.stream != *stream
            || matches!(stream, Stream::Topics(_))
            || p.offset.is_empty()
            || p.offset.len() > 8192
            || !(1..=256).contains(&p.page))
    {
        return Err(invalid());
    }
    Ok(())
}

fn directory_card(link: Link, title: &str, owner: &str, cover: Option<String>) -> Card {
    Card {
        target: Target::Social(link),
        title: title.trim().chars().take(128).collect(),
        owner: owner.into(),
        cover,
        duration: None,
        views: None,
        document: None,
        post: None,
        published: None,
        owner_id: None,
        danmaku: None,
        viewed_at: None,
        history_key: None,
        progress: None,
        badge: None,
    }
}

pub(crate) fn apply_cards(filters: &dynamics::Filters, post: &mut dynamics::Post) {
    if filters.visible_media(post).is_none() {
        post.media = None
    }
    if let Some(inner) = &mut post.original {
        apply_cards(filters, inner)
    }
}

/// The server can return a page containing only other content types.
/// Follow at most three consecutive filtered pages per explicit read.
pub fn load(
    app: &Application,
    query: &Query,
    position: Option<&Position>,
    filters: &dynamics::Filters,
) -> Result<Loaded, RequestError> {
    load_with_mode(app, query, position, filters, SnapshotLoad::Open)
}

pub fn load_with_mode(
    app: &Application,
    query: &Query,
    position: Option<&Position>,
    filters: &dynamics::Filters,
    mode: SnapshotLoad,
) -> Result<Loaded, RequestError> {
    let account = app.playback_account_for(Purpose::Main)?;
    let reader = account.uid;
    let stream = &query.stream;
    validate(reader, stream, position)?;
    let api = app.dynamic_feed();
    let cookie = account.cookie.as_ref();
    let identity = reader.map_or(Identity::Guest, Identity::Saved);
    let blocked = if stream.directory() {
        Default::default()
    } else {
        crate::creator::blocked(app)?
    };
    let mut page_number = position.map_or(0, |p| p.page);
    let mut order = Order {
        selected: position.and_then(|p| p.effective_sort),
        ..Default::default()
    };
    let mut offset = position.map(|p| p.offset.clone());
    let mut items = vec![];
    let mut stale = false;
    for attempt in 0..3 {
        let next =
            match stream {
                Stream::Topics(keyword) => {
                    if keyword.chars().count() > 64 || app_core::search::looks_like_url(keyword) {
                        return Err(RequestError::Unavailable("请输入话题关键词。".into()));
                    }
                    let topics =
                        api.dynamic_topics((!keyword.is_empty()).then_some(keyword), cookie)?;
                    items.extend(topics.into_iter().take(100).map(|topic| {
                        directory_card(Link::Topic(topic.id), &topic.name, "话题", None)
                    }));
                    None
                }
                Stream::Authors => {
                    let revision = app.snapshots().revision();
                    let snapshot = reader
                        .filter(|_| attempt == 0 && offset.is_none())
                        .map(snapshots::followed_authors);
                    let page = if let Some(snapshot) = snapshot {
                        let (cached, refresh) = mode.plan(|| snapshot.read(app.snapshots()));
                        if let Some(page) = cached {
                            stale |= refresh;
                            page
                        } else {
                            let page = api.dynamic_followed(None, cookie)?;
                            app.verify_reader(Purpose::Main, identity)?;
                            snapshot.write_at(app.snapshots(), revision, &page);
                            page
                        }
                    } else {
                        api.dynamic_followed(offset.as_deref(), cookie)?
                    };
                    items.extend(page.items.into_iter().take(200).map(|author| {
                        let person = author.person;
                        directory_card(
                            Link::Following(person.id),
                            &person.name,
                            if author.has_update {
                                "有新动态"
                            } else {
                                "查看动态"
                            },
                            person
                                .avatar
                                .as_deref()
                                .and_then(|url| crate::rich::thumbnail(url, 128)),
                        )
                    }));
                    page.next
                }
                _ => {
                    let source = stream.feed(order.selected).ok_or_else(invalid)?;
                    let revision = app.snapshots().revision();
                    let snapshot = reader
                        .filter(|_| attempt == 0 && offset.is_none())
                        .and_then(|uid| snapshots::dynamic_feed(uid, source));
                    let page = if let Some(snapshot) = snapshot {
                        let (cached, refresh) = mode.plan(|| snapshot.read(app.snapshots()));
                        if let Some(page) = cached {
                            stale |= refresh;
                            page
                        } else {
                            let page = api.dynamic_feed(source, None, cookie)?;
                            app.verify_reader(Purpose::Main, identity)?;
                            snapshot.write_at(app.snapshots(), revision, &page);
                            page
                        }
                    } else {
                        api.dynamic_feed(source, offset.as_deref(), cookie)?
                    };
                    if let Stream::Topic { sort, .. } = stream {
                        order.receive(&page, *sort);
                    }
                    items = post_cards(
                        page.items,
                        query.video_only,
                        identity,
                        filters,
                        &blocked,
                        &mut order,
                    );
                    page.next
                }
            };
        app.verify_reader(Purpose::Main, identity)?;
        page_number += 1;
        offset = next.filter(|s| {
            !s.is_empty()
                && s.len() <= 8192
                && Some(s) != offset.as_ref()
                && !position.is_some_and(|p| p.offset == *s)
                && page_number <= 256
        });
        if !items.is_empty() || offset.is_none() {
            break;
        }
    }
    Ok(loaded(
        identity,
        stream,
        items,
        order,
        page_number,
        offset,
        stale,
    ))
}

fn post_cards(
    entries: Vec<FeedItem>,
    video_only: bool,
    identity: Identity,
    filters: &dynamics::Filters,
    blocked: &app_core::history::BlockedCreators,
    order: &mut Order,
) -> Vec<Card> {
    let mut items = Vec::new();
    for entry in entries.into_iter().take(100) {
        match entry {
            FeedItem::Post(mut post) => {
                if filters.allows(&post, &|id| blocked.contains_key(&id)) {
                    apply_cards(filters, &mut post);
                    if video_only {
                        if let Some(card) = video_card(*post) {
                            items.push(card);
                        }
                    } else {
                        items.push(social_card(*post, identity));
                    }
                }
            }
            FeedItem::Folded(_) => order.folded = true,
        }
    }
    items
}

fn loaded(
    identity: Identity,
    stream: &Stream,
    items: Vec<Card>,
    order: Order,
    page_number: u16,
    offset: Option<String>,
    stale: bool,
) -> Loaded {
    let reader = match identity {
        Identity::Saved(uid) => Some(uid),
        Identity::Guest => None,
    };
    let next = offset.map(|offset| {
        Cursor::Social(Box::new(Position {
            reader,
            stream: stream.clone(),
            effective_sort: order.selected,
            page: page_number,
            offset,
        }))
    });
    Loaded {
        identity: Some(identity),
        order: matches!(stream, Stream::Topic { .. }).then_some(order),
        stale,
        ..Page { items, next }.into()
    }
}

pub(crate) fn cached_timeline(
    app: &Application,
    query: &Query,
    filters: &dynamics::Filters,
) -> Result<Option<Loaded>, RequestError> {
    let Stream::Timeline(filter) = &query.stream else {
        return Ok(None);
    };
    let uid = app
        .playback_account_for(Purpose::Main)?
        .uid
        .ok_or_else(sign_in)?;
    let Some(snapshot) = snapshots::dynamic_feed(uid, filter.source()) else {
        return Ok(None);
    };
    let (cached, stale) = SnapshotLoad::Open.plan(|| snapshot.read(app.snapshots()));
    let Some(page) = cached else { return Ok(None) };
    let identity = Identity::Saved(uid);
    let mut order = Order::default();
    let items = post_cards(
        page.items,
        query.video_only,
        identity,
        filters,
        &crate::creator::blocked(app)?,
        &mut order,
    );
    let offset = page.next.filter(|s| !s.is_empty() && s.len() <= 8192);
    if items.is_empty() && offset.is_some() {
        return Ok(None);
    }
    app.verify_reader(Purpose::Main, identity)?;
    Ok(Some(loaded(
        identity,
        &query.stream,
        items,
        order,
        1,
        offset,
        stale,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_deduplicates_by_uid_and_matches_only_live_rooms() {
        let author = |uid| dynamics::FollowedAuthor {
            person: Person {
                id: NonZeroU64::new(uid).unwrap(),
                name: "同名".into(),
                avatar: Some("https://example.invalid/avatar.jpg".into()),
            },
            has_update: uid == 2 || uid == 99,
            room: None,
        };
        let room = |uid, live| crate::live::LiveRoomCard {
            room: NonZeroU64::new(uid + 10).unwrap(),
            title: String::new(),
            streamer_id: NonZeroU64::new(uid),
            streamer: Some("同名".into()),
            area: None,
            cover: None,
            first_frame: None,
            live,
            online: None,
        };
        let page = |items| dynamics::Page { items, next: None };
        let strip = strip_authors(
            page(vec![author(1), author(2), author(1), author(3)]),
            &[room(0, true), room(1, false), room(3, true)],
        );
        assert!(!strip.has_more);
        let authors = strip.authors;
        assert_eq!(authors.len(), 3);
        assert!(authors.iter().all(|author| author.avatar.is_none()));
        assert_eq!(authors[0].room, NonZeroU64::new(13));
        assert!(authors[1].has_update && authors[1].room.is_none());
        assert_eq!(authors[2].id, NonZeroU64::MIN);

        let rooms = app_core::live_browse::followed_rooms(|number| {
            let rooms = match number.get() {
                1 => vec![room(101, true), room(3, false)],
                2 => vec![room(101, true), room(100, true)],
                _ => return None,
            };
            Some(app_core::live_browse::LiveRoomPage {
                rooms,
                has_next: true,
            })
        });
        let strip = strip_authors(page((1..=100).map(author).collect()), &rooms);
        assert!(strip.has_more);
        assert_eq!(strip.authors.len(), 32);
        assert_eq!(strip.authors[0].room, NonZeroU64::new(110));
        assert_eq!(strip.authors[1].room, NonZeroU64::new(111));
        assert_eq!(strip.authors[2].id.get(), 2);
        assert_eq!(strip.authors[3].id.get(), 99);
        assert_eq!(strip.authors[4].id.get(), 1);
    }

    #[test]
    fn cursor_is_bound_to_reader_filter_and_originating_sort() {
        let id = NonZeroU64::MIN;
        let stream = Stream::Topic { id, sort: None };
        let mut cursor = Position {
            stream: stream.clone(),
            effective_sort: Some(2),
            reader: None,
            page: 1,
            offset: "private".into(),
        };
        assert!(validate(None, &stream, Some(&cursor)).is_ok());
        assert_eq!(
            stream.feed(cursor.effective_sort),
            Some(Source::Topic { id, sort: Some(2) })
        );
        assert!(validate(Some(id), &stream, Some(&cursor)).is_err());
        assert!(validate(None, &Stream::Topic { id, sort: Some(1) }, Some(&cursor)).is_err());
        assert!(validate(None, &Stream::Topics(String::new()), Some(&cursor)).is_err());
        assert!(validate(Some(id), &Stream::Timeline(Filter::Series), Some(&cursor)).is_err());
        assert!(!format!("{cursor:?}").contains("private"));
        cursor.offset = "x".repeat(8193);
        assert!(validate(None, &stream, Some(&cursor)).is_err());
        cursor.page = 257;
        cursor.offset.clear();
        assert!(validate(None, &stream, Some(&cursor)).is_err());
    }

    #[test]
    fn private_sources_check_login_before_sending_requests() {
        for stream in [
            Stream::Timeline(Filter::All),
            Stream::Authors,
            Stream::Following(NonZeroU64::MIN),
        ] {
            assert!(validate(None, &stream, None).unwrap_err().needs_sign_in());
            assert!(validate(Some(NonZeroU64::MIN), &stream, None).is_ok());
        }
    }

    #[test]
    fn topic_links_ignore_trackers_and_reject_credentials_and_foreign_hosts() {
        let parse = |s: &str| Link::from_url(&s.parse().unwrap());
        assert_eq!(
            parse("https://www.bilibili.com/v/topic/detail?topic_id=3&from=4"),
            Some(Link::Topic(NonZeroU64::new(3).unwrap()))
        );
        assert!(parse("https://www.bilibili.com/v/topic/detail?topic_id=0").is_none());
        assert!(parse("https://user@www.bilibili.com/v/topic/detail?topic_id=3").is_none());
        assert!(parse("https://example.test/v/topic/detail?topic_id=3").is_none());
    }

    #[test]
    fn reactions_sanitize_filter_and_guard_cursors() {
        let raw = dynamics::Page {
            items: vec![
                dynamics::Reaction {
                    person: Person {
                        id: NonZeroU64::MIN,
                        name: "  点赞用户  ".into(),
                        avatar: Some("https://i0.hdslb.com/a.jpg".into()),
                    },
                    action: "赞了".into(),
                    post: None,
                    text: None,
                },
                dynamics::Reaction {
                    person: Person {
                        id: NonZeroU64::new(2).unwrap(),
                        name: "转发用户".into(),
                        avatar: Some("https://evil.invalid/a.jpg".into()),
                    },
                    action: "转发了".into(),
                    post: Some(DynamicId(NonZeroU64::new(9).unwrap())),
                    text: Some("  好耶  ".into()),
                },
            ],
            next: Some("next-cursor".into()),
        };
        let likes = sanitize_reactions(raw.clone(), Some(ReactionKind::Likes), None);
        assert_eq!(likes.items.len(), 1);
        assert_eq!(likes.items[0].person.name, "点赞用户");
        assert!(likes.items[0].person.avatar.is_some());
        assert_eq!(likes.next.as_deref(), Some("next-cursor"));

        let reposts = sanitize_reactions(
            raw.clone(),
            Some(ReactionKind::Reposts),
            Some("next-cursor"),
        );
        assert_eq!(reposts.items.len(), 1);
        assert!(reposts.items[0].person.avatar.is_none());
        assert_eq!(reposts.items[0].text.as_deref(), Some("好耶"));
        assert!(reposts.next.is_none());
    }

    #[test]
    fn draft_report_vote_and_reservation_helpers_enforce_rules() {
        assert!(
            build_draft(
                "",
                "   ",
                vec![],
                None,
                Access::Public,
                CommentMode::Open,
                None
            )
            .is_err()
        );
        assert!(
            build_draft(
                "",
                "",
                vec![],
                None,
                Access::Public,
                CommentMode::Open,
                Some(DynamicId(NonZeroU64::MIN))
            )
            .is_ok()
        );
        assert!(
            build_draft(
                &"标".repeat(dynamics::TITLE_LIMIT + 1),
                "正文",
                vec![],
                None,
                Access::Public,
                CommentMode::Open,
                None
            )
            .is_err()
        );
        assert!(
            validate_action(&DynamicAction::Report {
                author: NonZeroU64::MIN,
                reason: OTHER_REPORT_REASON,
                detail: "   ".into(),
            })
            .is_err()
        );
        assert!(
            validate_action(&DynamicAction::Report {
                author: NonZeroU64::MIN,
                reason: OTHER_REPORT_REASON,
                detail: "包含违规外链".into(),
            })
            .is_ok()
        );
        assert!(validate_upload_picture(&[]).is_err());
        assert!(validate_upload_picture(b"not-an-image").is_err());

        let mut reservation = Reservation {
            id: NonZeroU64::MIN,
            title: "晚间直播".into(),
            time: Some("今晚 20:00".into()),
            participation: Some("100 人预约".into()),
            total: Some(100),
            control: ReservationControl::Toggle(dynamics::ReservationToggle {
                status: 0,
                checked_status: 1,
                check_label: "已预约".into(),
                uncheck_label: "预约".into(),
            }),
        };
        apply_reservation_update(
            &mut reservation,
            &ReservationUpdate {
                status: 1,
                total: Some(101),
                participation: Some("101 人预约".into()),
            },
        );
        assert_eq!(reservation.total, Some(101));
        assert_eq!(reservation.participation.as_deref(), Some("101 人预约"));
        assert!(matches!(
            reservation.control,
            ReservationControl::Toggle(ref t) if t.reserved()
        ));

        let url = topic_report_url(NonZeroU64::new(77).unwrap(), "#测试话题#");
        assert!(url.as_str().contains("topic_id=77"));
        assert!(url.as_str().contains("topic-report"));
    }
}
