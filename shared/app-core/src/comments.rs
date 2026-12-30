mod mentions;
pub use mentions::{mention_ranges, only_mentions, reaches_mention_limit};
mod window;
pub use window::{REPLY_PAGE_SIZE, ReplyWindow};

use crate::{
    RequestError,
    dynamics::AlbumId,
    links::{CommentAnchor, is_main_host, number as path_id, page_path},
};
use http::HeaderValue;
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashSet},
    num::{NonZeroU32, NonZeroU64},
    path::Path,
    sync::Arc,
    time::{Duration, SystemTime},
};
use url::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct InteractionPrefs {
    pub image_source: bool,
    pub check_visibility: bool,
}

impl Default for InteractionPrefs {
    fn default() -> Self {
        Self { image_source: true, check_visibility: false }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Preferences {
    pub show_video: bool,
    pub show_bangumi: bool,
    pub show_ip_location: bool,
    pub show_vip: bool,
    pub show_level: bool,
    pub show_author_liked: bool,
    pub fold_lines: u16,
    pub fold_depth: u16,
    pub record_sent: bool,
    pub keywords: Vec<String>,
    pub hide_commercial: bool,
    pub hide_description: bool,
    pub mention_limit: u16,
    pub hide_mentions_only: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            show_video: true,
            show_bangumi: true,
            show_ip_location: true,
            show_vip: true,
            show_level: true,
            show_author_liked: true,
            fold_lines: 6,
            fold_depth: 3,
            record_sent: true,
            keywords: Vec::new(),
            hide_commercial: false,
            hide_description: false,
            mention_limit: 0,
            hide_mentions_only: false,
        }
    }
}

impl Preferences {
    pub fn normalize(&mut self) {
        self.fold_lines = self.fold_lines.min(30);
        self.fold_depth = self.fold_depth.min(30);
        self.mention_limit = self.mention_limit.min(30);
    }

    pub fn allows(
        &self,
        row: &Comment,
        description: Option<&str>,
        is_blocked: impl FnOnce(NonZeroU64) -> bool,
    ) -> bool {
        if row.author.id.is_some_and(is_blocked) {
            return false;
        }
        let text = row.message.trim();
        let keywords = crate::feed::preferences::contains_keyword(&self.keywords, text);
        let commercial = self.hide_commercial && row.commercial;
        let description = self.hide_description
            && !text.is_empty()
            && description.is_some_and(|description| text == description.trim());
        let mention_limit = reaches_mention_limit(&row.mentions, self.mention_limit);
        let mentions_only = self.hide_mentions_only
            && row.pictures.is_empty()
            && row.emotes.is_empty()
            && row.links.is_empty()
            && only_mentions(text, &row.mentions);
        !(keywords || commercial || description || mention_limit || mentions_only)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Subject {
    pub kind: SubjectKind,
    pub oid: NonZeroU64,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SubjectKind {
    Video,
    Album,
    Article,
    Other(u32),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Sort {
    #[default]
    Hot,
    New,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Vote {
    #[default]
    None,
    Like,
    Dislike,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pin {
    Owner,
    Platform,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReplyPreview {
    pub id: NonZeroU64,
    pub author_id: Option<NonZeroU64>,
    pub author: String,
    pub message: String,
    pub likes: u64,
    pub emotes: BTreeMap<String, Emote>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Comment {
    pub id: NonZeroU64,
    pub root: Option<NonZeroU64>,
    pub parent: Option<NonZeroU64>,
    pub author: Author,
    pub message: String,
    pub posted_at: u64,
    pub ip_location: Option<String>,
    pub likes: u64,
    pub vote: Vote,
    pub reply_count: u64,
    pub previews: Vec<ReplyPreview>,
    pub pictures: Vec<Picture>,
    pub emotes: BTreeMap<String, Emote>,
    pub mentions: BTreeMap<String, NonZeroU64>,
    pub links: BTreeMap<String, CommentLink>,
    pub folded: bool,
    pub pin: Option<Pin>,
    pub author_liked: bool,
    pub author_replied: bool,
    pub commercial: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommentLink {
    pub url: Url,
    pub title: Option<String>,
    pub icon: Option<String>,
    pub kind: CommentLinkKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommentLinkKind {
    Regular,
    WordSearch { match_once: bool },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FanMedal {
    pub name: String,
    pub level: u32,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Author {
    pub id: Option<NonZeroU64>,
    pub name: String,
    pub avatar: Option<String>,
    pub level: Option<crate::space::UserLevel>,
    pub vip: bool,
    pub verified: bool,
    pub medal: Option<FanMedal>,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Picture {
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub motion: Option<Url>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Emote {
    pub token: String,
    pub url: String,
    pub label: String,
    pub size: EmoteSize,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum EmoteSize {
    #[default]
    Small,
    Large,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum EmoteChoice {
    Image(Emote),
    Text(String),
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct EmotePackage {
    pub name: String,
    pub cover: Option<String>,
    pub items: Vec<EmoteChoice>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct EmotePanel {
    pub packages: Vec<EmotePackage>,
    fetched_at: SystemTime,
}

impl EmotePanel {
    pub fn new(packages: Vec<EmotePackage>) -> Self {
        Self {
            packages,
            fetched_at: media_core::time::system_now(),
        }
    }

    pub fn fresh(&self, uid: Option<NonZeroU64>) -> bool {
        media_core::time::system_now()
            .duration_since(self.fetched_at)
            .is_ok_and(|age| age < crate::snapshots::emote_policy(uid).fresh_for)
    }
}

pub(crate) struct CachedPanel {
    uid: Option<NonZeroU64>,
    revision: u64,
    panel: Arc<EmotePanel>,
}

impl crate::Application {
    pub fn cached_comment_panel(
        &self,
        uid: Option<NonZeroU64>,
        revision: u64,
    ) -> crate::snapshots::SnapshotLookup<Arc<EmotePanel>> {
        use crate::snapshots::{SnapshotLookup, comment_panel};
        {
            let cache = self.comment_panel.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(entry) = cache.as_ref()
                && entry.uid == uid
                && entry.revision == revision
                && entry.panel.fresh(uid)
            {
                return SnapshotLookup::Fresh(entry.panel.clone());
            }
        }
        match comment_panel(uid).read(self.snapshots()) {
            SnapshotLookup::Fresh(panel) if panel.fresh(uid) => {
                SnapshotLookup::Fresh(self.remember_panel(uid, revision, panel))
            }
            SnapshotLookup::Fresh(panel) | SnapshotLookup::Stale(panel) => {
                SnapshotLookup::Stale(Arc::new(panel))
            }
            SnapshotLookup::Miss => SnapshotLookup::Miss,
        }
    }

    pub fn fetch_comment_panel(
        &self,
        uid: Option<NonZeroU64>,
        cookie: Option<&HeaderValue>,
        revision: u64,
    ) -> Result<Arc<EmotePanel>, RequestError> {
        let panel = EmotePanel::new(self.comments().comment_emote_packages(cookie)?);
        if !crate::network::ReadContext::current().cancelled() {
            crate::snapshots::comment_panel(uid).write_at(self.snapshots(), revision, &panel);
            return Ok(self.remember_panel(uid, revision, panel));
        }
        Ok(Arc::new(panel))
    }

    fn remember_panel(
        &self,
        uid: Option<NonZeroU64>,
        revision: u64,
        panel: EmotePanel,
    ) -> Arc<EmotePanel> {
        let panel = Arc::new(panel);
        let mut cache = self.comment_panel.lock().unwrap_or_else(|error| error.into_inner());
        *cache = Some(CachedPanel { uid, revision, panel: panel.clone() });
        panel
    }
}

#[derive(Clone, Debug)]
pub struct Page {
    pub items: Vec<Comment>,
    pub next: Option<String>,
    pub total: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct Replies {
    pub root: Comment,
    pub items: Vec<Comment>,
    pub next: Option<NonZeroU32>,
}

impl Sort {
    pub fn sort_replies(self, replies: &mut [Comment]) {
        replies.sort_by_key(|reply| self.reply_order(reply));
    }

    pub fn reply_order(self, reply: &Comment) -> Reverse<(u64, u64, NonZeroU64)> {
        let likes = match self {
            Self::Hot => reply.likes,
            Self::New => 0,
        };
        Reverse((likes, reply.posted_at, reply.id))
    }
}

pub struct ReplyExport {
    root: NonZeroU64,
    replies: Vec<Comment>,
    next: Option<NonZeroU32>,
    pages_fetched: usize,
}

impl ReplyExport {
    pub const QUICK_LIMIT: u64 = 30;
    pub const LIMIT: usize = 100;
    const REQUEST_LIMIT: usize = 10;

    pub fn new(root: &Comment, loaded: Option<&Replies>) -> Self {
        let (replies, next) = match loaded {
            Some(loaded) => (loaded.items.clone(), loaded.next),
            None => (Vec::new(), (root.reply_count > 0).then_some(NonZeroU32::MIN)),
        };
        Self { root: root.id, replies, next, pages_fetched: 0 }
    }

    pub fn next_page(&self) -> Result<Option<NonZeroU32>, RequestError> {
        if self.loaded_count() >= Self::LIMIT || self.next.is_none() {
            return Ok(None);
        }
        if self.pages_fetched >= Self::REQUEST_LIMIT {
            return Err(RequestError::Retryable("回复分页已达到导出请求上限。".into()));
        }
        Ok(self.next)
    }

    pub fn receive(&mut self, page: NonZeroU32, replies: Replies) -> Result<(), RequestError> {
        if self.next != Some(page)
            || replies.root.id != self.root
            || replies.next.is_some_and(|next| next <= page)
        {
            return Err(RequestError::InvalidResponse("回复分页有误。".into()));
        }
        let mut seen: HashSet<_> = self.replies.iter().map(|reply| reply.id).collect();
        let remaining = Self::LIMIT.saturating_sub(self.replies.len());
        self.replies.extend(
            replies
                .items
                .into_iter()
                .filter(|reply| reply.id != self.root && seen.insert(reply.id))
                .take(remaining),
        );
        self.next = replies.next;
        self.pages_fetched += 1;
        Ok(())
    }

    pub fn loaded_count(&self) -> usize {
        self.replies.len()
    }

    pub fn into_rows(self, sort: Sort, mut visible: impl FnMut(&Comment) -> bool) -> Vec<Comment> {
        let mut replies = self.replies;
        replies.retain(|row| visible(row));
        sort.sort_replies(&mut replies);
        replies.truncate(Self::LIMIT);
        replies
    }
}

#[cfg(test)]
mod reply_export_tests {
    use super::*;

    fn comment(id: u64, reply_count: u64) -> Comment {
        Comment {
            id: NonZeroU64::new(id).unwrap(),
            root: None,
            parent: None,
            author: Author::default(),
            message: String::new(),
            posted_at: id,
            ip_location: None,
            likes: 200u64.saturating_sub(id),
            vote: Vote::None,
            reply_count,
            previews: Vec::new(),
            pictures: Vec::new(),
            emotes: BTreeMap::new(),
            mentions: BTreeMap::new(),
            links: BTreeMap::new(),
            folded: false,
            pin: None,
            author_liked: false,
            author_replied: false,
            commercial: false,
        }
    }

    #[test]
    fn guest_visibility_distinguishes_exhaustion_bad_pagination_and_request_failures() {
        let id = comment(8, 0).id;
        let root = comment(1, 20).id;
        let page = |n: NonZeroU32| {
            Ok(Replies {
                root: comment(1, 20),
                items: vec![comment(u64::from(n.get()) + 2, 0)],
                next: (n.get() < 6).then(|| n.checked_add(1)).flatten(),
            })
        };
        let check = VisibilityCheck::AfterPost;
        assert!(check.in_replies(id, root, page).unwrap());
        assert!(!check.in_replies(comment(9, 0).id, root, page).unwrap());
        assert!(matches!(
            check.in_replies(id, root, |n| Ok(Replies {
                root: comment(1, 20),
                items: vec![],
                next: Some(n)
            })),
            Err(RequestError::InvalidResponse(_))
        ));
        assert!(matches!(
            check.in_replies(id, root, |_| Err(RequestError::PermissionDenied)),
            Err(RequestError::PermissionDenied)
        ));
        let mut pages = 0;
        assert!(matches!(
            check.in_replies(id, root, |n| {
                pages += 1;
                Ok(Replies {
                    root: comment(1, 4000),
                    items: vec![comment(3, 0)],
                    next: n.checked_add(1),
                })
            }),
            Err(RequestError::Retryable(_))
        ));
        assert_eq!(pages, window::WINDOW_PAGES);
    }

    #[test]
    fn time_window_bounds_storage_and_reloads_in_both_directions() {
        let page = |number: u32| {
            let start = u64::from(number - 1) * u64::from(REPLY_PAGE_SIZE) + 2;
            Replies {
                root: comment(1, 2000),
                items: (start..start + u64::from(REPLY_PAGE_SIZE))
                    .rev()
                    .map(|id| comment(id, 0))
                    .collect(),
                next: NonZeroU32::new(number + 1),
            }
        };
        let mut window = ReplyWindow::new(NonZeroU32::MIN, page(1));
        for n in 2..=100 {
            window.extend(window.replies.next.unwrap(), page(n), false);
        }
        let count = window.replies.items.len();
        assert!(count < 2000);
        assert_eq!(window.start() + count, 2000);
        assert!(!window.contains(NonZeroU64::new(2).unwrap()));
        while let Some(n) = window.previous() {
            window.extend(n, page(n.get()), false);
            assert_eq!(window.replies.items.len(), count);
        }
        assert_eq!(window.start(), 0);
        assert!(
            window
                .replies
                .items
                .iter()
                .enumerate()
                .all(|(ix, row)| row.id.get() == ix as u64 + 2)
        );
        assert_eq!(window.replies.next, ReplyWindow::page_at(count));
    }

    #[test]
    fn posted_replies_on_an_empty_last_page_are_evicted_and_can_be_reloaded() {
        let empty = || Replies { root: comment(1, 2), items: Vec::new(), next: None };
        let mut window = ReplyWindow::new(NonZeroU32::MAX, empty());
        let posted = comment(2, 0);
        window.insert_posted(posted.clone());
        window.insert_posted(posted.clone());
        let removed = comment(3, 0);
        let removed_id = removed.id;
        window.insert_posted(removed);
        window.remove(removed_id);
        for _ in 0..window::WINDOW_PAGES {
            window.extend(NonZeroU32::MAX, empty(), false);
        }
        assert_eq!(window.replies.items, std::slice::from_ref(&posted));
        for _ in 0..window::WINDOW_PAGES {
            let Some(previous) = window.previous() else { break };
            window.extend(previous, empty(), false);
        }
        assert_eq!(window.replies.next, Some(NonZeroU32::MAX));
        assert!(window.replies.items.is_empty());
        assert!(!window.contains(posted.id));
        window.extend(NonZeroU32::MAX, Replies { items: vec![posted.clone()], ..empty() }, false);
        assert_eq!(window.replies.items, [posted]);
        assert_eq!(window.replies.next, None);
    }

    #[test]
    fn limiting_retained_pages_resumes_at_the_first_discarded_page() {
        let replies = |page: NonZeroU32| Replies {
            root: comment(1, 100),
            items: vec![comment(u64::from(page.get()) + 1, 0)],
            next: page.checked_add(2),
        };
        let mut window = ReplyWindow::new(NonZeroU32::MIN, replies(NonZeroU32::MIN));
        for _ in 0..window::WINDOW_PAGES * 2 {
            let Some(page) = window.replies.next else { break };
            window.extend(page, replies(page), true);
        }
        let mut loaded = window.replies.items.clone();
        let discarded = loaded.split_off(window::WINDOW_PAGES);
        window.limit_to_first_window();
        assert_eq!(window.replies.items, loaded);
        assert!(discarded.iter().all(|row| !window.contains(row.id)));
        assert_eq!(
            window.replies.next,
            NonZeroU32::MIN.checked_add(2 * window::WINDOW_PAGES as u32)
        );
    }

    #[test]
    fn resumes_loaded_replies_without_duplicates_or_reordering_the_view() {
        let root = comment(1, 3);
        let page = NonZeroU32::new(2).unwrap();
        let loaded = Replies {
            root: root.clone(),
            items: vec![comment(3, 0), comment(4, 0)],
            next: Some(page),
        };
        let mut export = ReplyExport::new(&root, Some(&loaded));
        assert_eq!(export.next_page().unwrap(), Some(page));
        export
            .receive(
                page,
                Replies {
                    root,
                    items: vec![comment(2, 0), comment(3, 0), comment(2, 0)],
                    next: None,
                },
            )
            .unwrap();
        assert_eq!(export.next_page().unwrap(), None);
        let rows = export.into_rows(Sort::New, |reply| reply.id.get() != 3);
        assert_eq!(rows.iter().map(|reply| reply.id.get()).collect::<Vec<_>>(), [4, 2]);
        assert_eq!(loaded.items.len(), 2);
        assert_eq!(loaded.next, Some(page));
    }

    #[test]
    fn caps_export_after_sorting_loaded_replies() {
        let root = comment(1, 150);
        let loaded = Replies {
            root: root.clone(),
            items: (2..=151).rev().map(|id| comment(id, 0)).collect(),
            next: NonZeroU32::new(9),
        };
        let export = ReplyExport::new(&root, Some(&loaded));
        assert_eq!(export.next_page().unwrap(), None);
        let rows = export.into_rows(Sort::Hot, |_| true);
        assert_eq!(rows.len(), ReplyExport::LIMIT);
        assert_eq!(rows.first().unwrap().id.get(), 2);
        assert_eq!(rows.last().unwrap().id.get(), 101);
    }

    #[test]
    fn blocked_author_is_filtered_for_roots_and_replies() {
        let uid = NonZeroU64::MIN;
        let prefs = Preferences::default();
        for root in [None, Some(uid)] {
            let mut item = comment(2, 0);
            item.root = root;
            item.author.id = Some(uid);
            assert!(!prefs.allows(&item, None, |id| id == uid));
            assert!(prefs.allows(&item, None, |_| false));
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source {
    Episode(NonZeroU64),
    Season(NonZeroU64),
    Media(NonZeroU64),
    Dynamic(NonZeroU64),
    Article(NonZeroU64),
}

impl Source {
    pub fn from_url(url: &Url) -> Option<Self> {
        let host = url.host_str()?;
        let path = url.path().trim_matches('/');
        if host == "t.bilibili.com" {
            return path_id(path)
                .filter(|_| AlbumId::from_url(url).is_none())
                .map(Self::Dynamic);
        }
        if !is_main_host(host) {
            return None;
        }
        let (kind, id) = page_path(path).rsplit_once('/')?;
        match kind {
            "opus" | "dynamic" => path_id(id).map(Self::Dynamic),
            "read" => path_id(id.strip_prefix("cv")?).map(Self::Article),
            "bangumi/media" => path_id(id.strip_prefix("md")?).map(Self::Media),
            "bangumi/play" => {
                if let Some(id) = id.strip_prefix("ep") {
                    path_id(id).map(Self::Episode)
                } else {
                    path_id(id.strip_prefix("ss")?).map(Self::Season)
                }
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Content {
    pub subject: Subject,
    pub title: String,
    pub owner: Option<NonZeroU64>,
    pub description: String,
    pub episodes: Vec<(NonZeroU64, String)>,
    pub emotes: BTreeMap<String, Emote>,
}

#[derive(Clone)]
pub struct CommentAccount {
    pub cookie: HeaderValue,
    pub csrf: String,
}

#[derive(Clone, Debug, Default)]
pub struct NewComment {
    pub message: String,
    pub reply_to: Option<(NonZeroU64, NonZeroU64)>,
    pub pictures: Vec<Picture>,
    pub mentions: BTreeMap<String, NonZeroU64>,
}

#[derive(Clone, Debug)]
pub enum Action {
    Vote { previous: Vote, next: Vote },
    Delete,
    Pin(bool),
    Report { reason: u32, detail: String },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VisibilityCheck {
    AfterPost,
    Manual,
}

impl VisibilityCheck {
    pub const DELAY: Duration = Duration::from_secs(8);

    pub fn run(
        self,
        api: &dyn Comments,
        subject: Subject,
        anchor: CommentAnchor,
    ) -> Result<bool, RequestError> {
        let Some(root) = anchor.root.filter(|root| *root != anchor.id) else {
            let row = api.comment_at(subject, anchor.id, None)?;
            return if row.id == anchor.id {
                Ok(true)
            } else {
                Err(RequestError::InvalidResponse("评论与请求不匹配。".into()))
            };
        };
        self.in_replies(anchor.id, root, |page| api.replies(subject, root, page, None))
    }

    fn in_replies(
        self,
        id: NonZeroU64,
        root: NonZeroU64,
        mut read: impl FnMut(NonZeroU32) -> Result<Replies, RequestError>,
    ) -> Result<bool, RequestError> {
        let mut page = NonZeroU32::MIN;
        loop {
            let replies = read(page)?;
            if replies.root.id != root {
                return Err(RequestError::InvalidResponse("回复与原评论不匹配。".into()));
            }
            if replies.items.iter().any(|row| row.id == id) {
                return Ok(true);
            }
            let Some(next) = replies.next else {
                return Ok(false);
            };
            if next <= page {
                return Err(RequestError::InvalidResponse("回复分页信息有误。".into()));
            }
            if self == Self::AfterPost && page.get() as usize >= window::WINDOW_PAGES {
                return Err(RequestError::Retryable("回复较多，暂时无法确认可见性。".into()));
            }
            page = next;
        }
    }
}

pub trait Comments {
    fn comment_content(
        &self,
        source: Source,
        cookie: Option<&HeaderValue>,
    ) -> Result<Content, RequestError>;

    fn comments(
        &self,
        subject: Subject,
        sort: Sort,
        offset: Option<&str>,
        cookie: Option<&HeaderValue>,
    ) -> Result<Page, RequestError>;

    fn comment_at(
        &self,
        subject: Subject,
        id: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Comment, RequestError>;

    fn replies(
        &self,
        subject: Subject,
        root: NonZeroU64,
        page: NonZeroU32,
        cookie: Option<&HeaderValue>,
    ) -> Result<Replies, RequestError>;

    fn comment_emote_packages(
        &self,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<EmotePackage>, RequestError>;

    fn comment_emotes(&self, cookie: Option<&HeaderValue>) -> Result<Vec<Emote>, RequestError> {
        let mut seen = HashSet::new();
        Ok(self
            .comment_emote_packages(cookie)?
            .into_iter()
            .flat_map(|package| package.items)
            .filter_map(|item| match item {
                EmoteChoice::Image(emote) if seen.insert(emote.token.clone()) => Some(emote),
                _ => None,
            })
            .collect())
    }

    fn post_comment(
        &self,
        subject: Subject,
        draft: NewComment,
        account: &CommentAccount,
    ) -> Result<Option<Comment>, RequestError>;

    fn upload_comment_picture(
        &self,
        path: &Path,
        account: &CommentAccount,
    ) -> Result<Picture, RequestError>;

    fn upload_comment_picture_bytes(
        &self,
        filename: &str,
        bytes: &[u8],
        account: &CommentAccount,
    ) -> Result<Picture, RequestError>;

    fn comment_action(
        &self,
        subject: Subject,
        id: NonZeroU64,
        action: Action,
        account: &CommentAccount,
    ) -> Result<(), RequestError>;
}
