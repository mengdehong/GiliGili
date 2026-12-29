use std::{
    collections::HashSet,
    num::{NonZeroU32, NonZeroU64},
    sync::Arc,
};
use ui_model::comments::{ReplyRow, ThreadMode, reply_rows};

use app_core::{
    Application, RequestError, VideoDetail,
    accounts::{Identity, Purpose},
    comments::{Comment, Replies, ReplyWindow, Sort, Subject, SubjectKind},
    history::{SentComment, sent_comment_anchors},
    links::{CommentAnchor, VideoId, VideoLink},
};

/// Topic owns both the subject and the account purpose. A page opened
/// under a specific reader cannot silently continue under a new account.
#[derive(Clone, Copy)]
pub struct Topic {
    subject: Subject,
    purpose: Purpose,
    expected: Option<Identity>,
    owner: Option<NonZeroU64>,
}

#[derive(Clone)]
pub enum Cursor {
    Feed { sort: Sort, offset: Option<String> },
    Mine { roots: Arc<[NonZeroU64]>, at: usize },
}

pub struct DiscussionPage {
    pub items: Vec<Comment>,
    pub next: Option<Cursor>,
    pub total: Option<u64>,
    pub located: Option<bool>,
    pub sent: Vec<CommentAnchor>,
    pub unavailable: bool,
}

#[derive(Clone)]
pub struct Display {
    pub prefs: app_core::comments::Preferences,
    pub description: Option<Arc<str>>,
}

impl Display {
    fn allowed(&self, row: &Comment, blocked: &app_core::history::BlockedCreators) -> bool {
        self.prefs.allows(row, self.description.as_deref(), |id| {
            blocked.contains_key(&id)
        })
    }

    fn prepare(&self, row: &mut Comment) {
        if !self.prefs.show_ip_location {
            row.ip_location = None
        }
        if !self.prefs.show_level {
            row.author.level = None
        }
        row.author.vip &= self.prefs.show_vip;
        row.author_liked &= self.prefs.show_author_liked;
    }

    fn filter(&self, rows: &mut Vec<Comment>, blocked: &app_core::history::BlockedCreators) {
        rows.retain_mut(|row| {
            if !self.allowed(row, blocked) {
                return false;
            }
            self.prepare(row);
            true
        })
    }

    pub fn discussion(
        &self,
        app: &Application,
        topic: Topic,
        cursor: Cursor,
        anchor: Option<CommentAnchor>,
    ) -> Result<DiscussionPage, RequestError> {
        let blocked = crate::creator::blocked(app)?;
        let mut page = topic.discussion(app, cursor, anchor)?;
        if page.located == Some(true)
            && page
                .items
                .first()
                .is_some_and(|row| !self.allowed(row, &blocked))
        {
            page.located = Some(false);
        }
        self.filter(&mut page.items, &blocked);
        for _ in 0..2 {
            if !page.items.is_empty() {
                break;
            }
            let Some(cursor) = page.next.take() else {
                break;
            };
            let mut more = topic.discussion(app, cursor, None)?;
            self.filter(&mut more.items, &blocked);
            page.items = more.items;
            page.next = more.next;
            page.unavailable |= more.unavailable;
        }
        Ok(page)
    }

    pub fn replies(
        &self,
        app: &Application,
        topic: Topic,
        root: NonZeroU64,
        page: NonZeroU32,
        target: Option<NonZeroU64>,
    ) -> Result<Batch, RequestError> {
        let blocked = crate::creator::blocked(app)?;
        let mut batch = topic.replies(app, root, page, target)?;
        for (_, data) in &mut batch.pages {
            self.prepare(&mut data.root);
            self.filter(&mut data.items, &blocked);
        }
        if let Location::Found(id) = batch.location
            && !batch
                .pages
                .iter()
                .any(|(_, r)| r.items.iter().any(|item| item.id == id))
        {
            batch.location = Location::Missing;
        }
        Ok(batch)
    }
}

fn changed() -> RequestError {
    RequestError::Unavailable("阅读账号已变更，请重新打开。".into())
}

impl Topic {
    pub fn video(video: &VideoDetail) -> Option<Self> {
        Some(Self {
            subject: Subject {
                kind: SubjectKind::Video,
                oid: video.aid?,
            },
            purpose: Purpose::Playback,
            expected: None,
            owner: video.owner_id,
        })
    }

    pub fn phone_video(video: &VideoDetail) -> Option<Self> {
        Some(Self {
            purpose: Purpose::Main,
            ..Self::video(video)?
        })
    }

    pub fn owner(self) -> Option<NonZeroU64> {
        self.owner
    }

    pub fn is_video(self) -> bool {
        self.subject.kind == SubjectKind::Video
    }

    pub fn phone_interactions(self) -> bool {
        self.purpose == Purpose::Main
    }

    pub fn bind(self, app: &Application, identity: Option<Identity>) -> Result<Self, RequestError> {
        if !self.is_video() || self.expected.is_some() {
            return Ok(self);
        }
        let reader = match identity {
            Some(id) => id,
            None => app
                .playback_account_for(self.purpose)?
                .uid
                .map_or(Identity::Guest, Identity::Saved),
        };
        Ok(Self {
            expected: Some(reader),
            ..self
        })
    }

    pub fn expected(self) -> Option<Identity> {
        self.expected
    }

    pub(crate) fn main(subject: Subject, identity: Identity, owner: Option<NonZeroU64>) -> Self {
        Self {
            subject,
            purpose: Purpose::Main,
            expected: Some(identity),
            owner,
        }
    }

    fn read<T>(
        self,
        app: &Application,
        fetch: impl FnOnce(&app_core::accounts::PlaybackAccount) -> Result<T, RequestError>,
    ) -> Result<T, RequestError> {
        let account = app.playback_account_for(self.purpose)?;
        let identity = account.uid.map_or(Identity::Guest, Identity::Saved);
        if self.expected.is_some_and(|previous| previous != identity) {
            return Err(changed());
        }
        let data = fetch(&account)?;
        app.verify_reader(self.purpose, identity)?;
        Ok(data)
    }

    fn video_url(self) -> url::Url {
        VideoLink {
            id: VideoId::Av(self.subject.oid),
            part: None,
            start: None,
        }
        .to_url()
    }

    fn sent(self, app: &Application) -> Vec<CommentAnchor> {
        let Some(Identity::Saved(uid)) = self.expected else {
            return Vec::new();
        };
        if !self.is_video() {
            return Vec::new();
        }
        match app
            .history()
            .and_then(|store| store.sent_comment_links(uid).map_err(|e| e.to_string()))
        {
            Ok(links) => sent_comment_anchors(&links, self.subject, &self.video_url()),
            Err(_) => {
                log::warn!("cannot read sent comment links");
                Vec::new()
            }
        }
    }

    pub fn discussion(
        self,
        app: &Application,
        cursor: Cursor,
        anchor: Option<CommentAnchor>,
    ) -> Result<DiscussionPage, RequestError> {
        match cursor {
            Cursor::Feed { sort, offset } => {
                let (page, located) = self.anchored(app, sort, offset.as_deref(), anchor)?;
                let sent = if offset.is_none() {
                    self.sent(app)
                } else {
                    Vec::new()
                };
                let next = page
                    .next
                    .filter(|s| !s.is_empty() && s.len() <= 8192 && Some(s) != offset.as_ref())
                    .map(|s| Cursor::Feed {
                        sort,
                        offset: Some(s),
                    });
                Ok(DiscussionPage {
                    items: page.items,
                    next,
                    total: page.total,
                    located,
                    sent,
                    unavailable: false,
                })
            }
            Cursor::Mine { roots, at } => {
                if !self.is_video() || !matches!(self.expected, Some(Identity::Saved(_))) {
                    return Err(RequestError::PermissionDenied);
                }
                self.read(app, |account| {
                    sent_page(roots, at, |id| {
                        app.comments()
                            .comment_at(self.subject, id, account.cookie.as_ref())
                    })
                })
            }
        }
    }

    pub fn page(
        self,
        app: &Application,
        sort: Sort,
        offset: Option<&str>,
    ) -> Result<app_core::comments::Page, RequestError> {
        self.read(app, |account| {
            app.comments()
                .comments(self.subject, sort, offset, account.cookie.as_ref())
        })
    }

    /// Resolve a shared row and its surrounding list under one account lease.
    /// Losing the shared row must not hide a usable first page.
    pub fn anchored(
        self,
        app: &Application,
        sort: Sort,
        offset: Option<&str>,
        anchor: Option<CommentAnchor>,
    ) -> Result<(app_core::comments::Page, Option<bool>), RequestError> {
        let Some(anchor) = anchor.filter(|_| offset.is_none()) else {
            return self.page(app, sort, offset).map(|page| (page, None));
        };
        let anchor = CommentAnchor {
            id: anchor.root.unwrap_or(anchor.id),
            root: anchor.root,
        };
        self.read(app, |account| {
            let service = app.comments();
            let cookie = account.cookie.as_ref();
            let mut page = service.comments(self.subject, sort, None, cookie)?;
            let matched = page
                .items
                .iter()
                .position(|r| validate_anchor(anchor, r).is_ok());
            let row = if let Some(index) = matched {
                Some(page.items.remove(index))
            } else {
                service
                    .comment_at(self.subject, anchor.id, cookie)
                    .ok()
                    .filter(|r| validate_anchor(anchor, r).is_ok())
            };
            let found = row.is_some();
            if let Some(row) = row {
                page.items.insert(0, row);
            }
            Ok((page, Some(found)))
        })
    }

    pub fn supports_timestamps(self) -> bool {
        self.is_video()
    }

    pub fn replies(
        self,
        app: &Application,
        root: NonZeroU64,
        page: NonZeroU32,
        target: Option<NonZeroU64>,
    ) -> Result<Batch, RequestError> {
        self.read(app, |account| {
            collect(root, page, target, |number| {
                app.comments()
                    .replies(self.subject, root, number, account.cookie.as_ref())
            })
        })
    }
}

mod interaction;
pub use interaction::{
    COMMENT_REPORT_REASONS, Change, Edit, MAX_COMMENT_PICTURES, comment_report_needs_detail,
    emote_packages, search_mentions, upload_picture_bytes,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location {
    Ordinary,
    Found(NonZeroU64),
    More,
    Missing,
}

pub struct Batch {
    pub pages: Vec<(NonZeroU32, Replies)>,
    pub location: Location,
    pub paused: Option<RequestError>,
}

/// Manual search in a thread runs inside the same identity/cancellation scope.
/// Stop after three pages per user action, even with an unending next cursor.
/// A later failure keeps valid preceding pages and surfaces the error.
fn collect(
    root: NonZeroU64,
    mut page: NonZeroU32,
    target: Option<NonZeroU64>,
    mut read: impl FnMut(NonZeroU32) -> Result<Replies, RequestError>,
) -> Result<Batch, RequestError> {
    let mut batch = Batch {
        pages: vec![],
        location: Location::Ordinary,
        paused: None,
    };
    loop {
        let result = read(page).and_then(|data| {
            validate(root, &data)?;
            Ok(data)
        });
        let replies = match result {
            Ok(replies) => replies,
            Err(error) if !batch.pages.is_empty() => {
                batch.paused = Some(error);
                return Ok(batch);
            }
            Err(error) => return Err(error),
        };
        let next = replies.next.filter(|p| *p > page);
        batch.location = match target {
            None => Location::Ordinary,
            Some(id) if replies.items.iter().any(|c| c.id == id) => Location::Found(id),
            _ if next.is_none() => Location::Missing,
            _ => Location::More,
        };
        batch.pages.push((page, replies));
        if batch.location != Location::More || batch.pages.len() >= 3 {
            return Ok(batch);
        }
        let Some(next) = next else { return Ok(batch) };
        page = next;
    }
}

fn sent_page(
    roots: Arc<[NonZeroU64]>,
    at: usize,
    mut fetch: impl FnMut(NonZeroU64) -> Result<Comment, RequestError>,
) -> Result<DiscussionPage, RequestError> {
    let batch = roots
        .get(at..)
        .ok_or_else(|| RequestError::Unavailable("评论位置已失效".into()))?;
    let mut items = Vec::new();
    let mut end = at;
    for &id in batch.iter().take(10) {
        end += 1;
        match fetch(id) {
            Ok(row) => {
                validate_anchor(CommentAnchor { id, root: Some(id) }, &row)?;
                items.push(row);
            }
            Err(RequestError::Unavailable(_)) => {}
            Err(error) => return Err(error),
        }
    }
    let unavailable = items.len() < end - at;
    let next = (end < roots.len()).then_some(Cursor::Mine { roots, at: end });
    Ok(DiscussionPage {
        items,
        next,
        total: None,
        located: None,
        sent: Vec::new(),
        unavailable,
    })
}

fn validate_anchor(anchor: CommentAnchor, row: &Comment) -> Result<(), RequestError> {
    if row.id != anchor.id
        || anchor
            .root
            .is_some_and(|id| row.root.unwrap_or(row.id) != id)
    {
        return Err(RequestError::InvalidResponse(
            "目标评论与分享链接不匹配。".into(),
        ));
    }
    Ok(())
}

fn validate(root: NonZeroU64, replies: &Replies) -> Result<(), RequestError> {
    if replies.root.id != root
        || replies
            .items
            .iter()
            .any(|row| row.root.is_some_and(|id| id != root))
    {
        return Err(RequestError::InvalidResponse(
            "子回复与原评论不匹配。".into(),
        ));
    }
    Ok(())
}

pub struct Thread {
    window: ReplyWindow,
    fold_depth: usize,
    open: HashSet<NonZeroU64>,
    ordered: bool,
}

impl Thread {
    pub fn new(page: NonZeroU32, replies: Replies, fold_depth: u16) -> Result<Self, RequestError> {
        validate(replies.root.id, &replies)?;
        Ok(Self {
            window: ReplyWindow::new(page, replies),
            fold_depth: usize::from(fold_depth),
            open: HashSet::new(),
            ordered: false,
        })
    }

    pub fn receive(&mut self, page: NonZeroU32, incoming: Replies) -> Result<(), RequestError> {
        validate(self.window.replies.root.id, &incoming)?;
        if self.previous() != Some(page) && self.next() != Some(page) {
            return Err(RequestError::Unavailable("回复分页已变更，请重试。".into()));
        }
        let root = incoming.root.clone();
        self.window.extend(page, incoming, self.ordered);
        if !self.ordered {
            self.open.retain(|id| self.window.contains(*id));
        }
        self.window.replies.root = root;
        Ok(())
    }

    pub fn root(&self) -> &Comment {
        &self.window.replies.root
    }
    pub fn previous(&self) -> Option<NonZeroU32> {
        self.window.previous()
    }
    pub fn next(&self) -> Option<NonZeroU32> {
        self.window.replies.next
    }
    pub fn items(&self) -> &[Comment] {
        &self.window.replies.items
    }
    pub fn ordered(&mut self, ordered: bool) {
        self.ordered = ordered;
        if !ordered {
            self.window.limit_to_first_window();
            self.open.retain(|id| self.window.contains(*id));
        }
    }

    pub fn is_open(&self, id: NonZeroU64) -> bool {
        self.open.contains(&id)
    }

    pub fn toggle(&mut self, id: NonZeroU64) {
        if !self.open.remove(&id) && self.window.contains(id) {
            self.open.insert(id);
        }
    }

    pub fn reveal(&mut self, id: NonZeroU64) {
        if self.fold_depth == 0 {
            return;
        }
        let path = self.rows(Sort::New, ThreadMode::Context(id));
        if path.len() > self.fold_depth {
            self.open.insert(path[self.fold_depth - 1].id);
        }
    }

    pub fn rows(&self, sort: Sort, mode: ThreadMode) -> Vec<ReplyRow> {
        reply_rows(
            &self.window.replies,
            sort,
            mode,
            self.fold_depth,
            &self.open,
            |_| true,
        )
    }

    pub fn remove_author(&mut self, uid: NonZeroU64) -> bool {
        let removed: Vec<NonZeroU64> = self
            .window
            .replies
            .items
            .iter()
            .filter(|row| row.author.id == Some(uid))
            .map(|row| row.id)
            .collect();
        if removed.is_empty() {
            return false;
        }
        for id in removed {
            self.window.remove(id);
            self.open.remove(&id);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::comments::{Author, Vote};
    use std::collections::BTreeMap;
    use ui_model::comments::DEFAULT_FOLD_DEPTH;

    #[test]
    fn display_filters_comments_and_metadata_without_losing_the_remaining_rows() {
        let display = Display {
            prefs: app_core::comments::Preferences {
                keywords: vec!["spam".to_owned()],
                hide_commercial: true,
                hide_description: true,
                show_ip_location: false,
                show_level: false,
                show_vip: false,
                show_author_liked: false,
                ..Default::default()
            },
            description: Some("video".into()),
        };
        let mut rows = (1..=5).map(comment).collect::<Vec<_>>();
        rows[0].commercial = true;
        rows[1].message = "SPAM".into();
        rows[2].message = " video ".into();
        rows[3].author.id = Some(id(100));
        rows[4].ip_location = Some("location".into());
        rows[4].author.vip = true;
        rows[4].author.level = Some(app_core::space::UserLevel::Senior);
        rows[4].author_liked = true;
        display.filter(&mut rows, &[(id(100), String::new())].into_iter().collect());
        assert_eq!(rows, [comment(5)]);
    }

    pub(super) fn id(value: u64) -> NonZeroU64 {
        NonZeroU64::new(value).unwrap()
    }
    pub(super) fn comment(value: u64) -> Comment {
        Comment {
            id: id(value),
            root: (value != 1).then(|| id(1)),
            parent: None,
            author: Author {
                name: format!("author-{value}"),
                ..Author::default()
            },
            message: format!("reply-{value}"),
            posted_at: value,
            ip_location: None,
            likes: value % 3,
            vote: Vote::None,
            reply_count: 1000,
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
    fn sent_pages_advance_past_unavailable_comments_and_reject_wrong_roots() {
        let ids = (1..=11).map(id).collect::<Vec<_>>();
        let fetch = |id: NonZeroU64| {
            let mut row = comment(id.get());
            row.root = None;
            Ok(row)
        };
        let page = sent_page(ids.into(), 0, |root| {
            if root == id(2) {
                return Err(RequestError::Unavailable("不可见".into()));
            }
            fetch(root)
        })
        .unwrap();
        assert!(page.unavailable);
        assert_eq!(page.items.len(), 9);
        let Some(Cursor::Mine { roots, at }) = page.next else {
            panic!()
        };
        assert!(sent_page(roots.clone(), at, |_| Ok(comment(1))).is_err());
        assert!(matches!(
            sent_page(roots.clone(), at, |_| Err(RequestError::PermissionDenied)),
            Err(RequestError::PermissionDenied)
        ));
        let last = sent_page(roots, at, fetch).unwrap();
        assert_eq!(last.items[0].id, id(11));
        assert!(!last.unavailable && last.next.is_none());
    }

    #[test]
    fn anchor_must_match_requested_row_and_parent() {
        let child = CommentAnchor {
            id: id(2),
            root: Some(id(1)),
        };
        assert!(validate_anchor(child, &comment(2)).is_ok());
        assert!(validate_anchor(child, &comment(3)).is_err());
        assert!(
            validate_anchor(
                CommentAnchor {
                    root: Some(id(3)),
                    ..child
                },
                &comment(2)
            )
            .is_err()
        );
        assert!(
            validate_anchor(
                CommentAnchor {
                    id: id(1),
                    root: Some(id(1))
                },
                &comment(1)
            )
            .is_ok()
        );
        assert!(
            validate_anchor(
                CommentAnchor {
                    root: None,
                    ..child
                },
                &comment(2)
            )
            .is_ok()
        );
    }

    fn page(number: u32) -> Replies {
        Replies {
            root: comment(1),
            items: (0..20)
                .map(|at| comment(100 + u64::from(number) * 20 + at))
                .collect(),
            next: NonZeroU32::new(number + 1),
        }
    }

    #[test]
    fn locate_short_circuits_bounds_and_retains_partial_results() {
        let start = NonZeroU32::MIN;
        let read = |p: NonZeroU32| Ok(page(p.get()));
        let found = collect(id(1), start, Some(id(149)), read).unwrap();
        assert_eq!(found.location, Location::Found(id(149)));
        assert_eq!(found.pages.len(), 2);
        let limited = collect(id(1), start, Some(id(599)), read).unwrap();
        assert_eq!(limited.location, Location::More);
        assert_eq!(limited.pages.len(), 3);
        let partial = collect(id(1), start, Some(id(599)), |n| {
            if n.get() == 2 {
                Err(changed())
            } else {
                read(n)
            }
        })
        .unwrap();
        assert_eq!(partial.pages.len(), 1);
        assert_eq!(partial.location, Location::More);
        assert!(partial.paused.is_some());
        let missing = collect(id(1), start, Some(id(599)), |n| {
            let mut data = page(n.get());
            data.next = Some(n);
            Ok(data)
        })
        .unwrap();
        assert_eq!(missing.location, Location::Missing);
        assert_eq!(missing.pages.len(), 1);
        assert_eq!(collect(id(1), start, None, read).unwrap().pages.len(), 1);
    }

    #[test]
    fn time_order_keeps_older_replies_before_new_pages() {
        let mut thread = Thread::new(NonZeroU32::MIN, page(1), DEFAULT_FOLD_DEPTH).unwrap();
        thread
            .receive(NonZeroU32::new(2).unwrap(), page(2))
            .unwrap();
        let rows = thread.rows(Sort::New, ThreadMode::List);
        assert_eq!(rows.first().unwrap().id, id(120));
        assert_eq!(rows.last().unwrap().id, id(159));
    }

    #[test]
    fn tree_folds_deep_replies_until_their_branch_is_opened() {
        let mut data = page(1);
        data.items.truncate(5);
        for (i, item) in data.items.iter_mut().enumerate() {
            item.parent = Some(if i == 0 { id(1) } else { id(item.id.get() - 1) });
        }
        let mut thread = Thread::new(NonZeroU32::MIN, data, DEFAULT_FOLD_DEPTH).unwrap();
        let rows = thread.rows(Sort::New, ThreadMode::Tree);
        assert_eq!(rows.len(), 3);
        assert!(rows[2].branch);
        thread.toggle(id(122));
        assert_eq!(thread.rows(Sort::New, ThreadMode::Tree).len(), 5);
        thread.toggle(id(122));
        assert_eq!(thread.rows(Sort::New, ThreadMode::Tree).len(), 3);
        thread.reveal(id(124));
        assert!(thread.is_open(id(122)));
        assert_eq!(thread.rows(Sort::New, ThreadMode::Tree)[4].id, id(124));
    }

    #[test]
    fn ordered_replies_keep_ancestors_and_top_votes_across_window_edges() {
        let mut thread = Thread::new(NonZeroU32::MIN, page(1), DEFAULT_FOLD_DEPTH).unwrap();
        for number in 2..=13 {
            thread
                .receive(NonZeroU32::new(number).unwrap(), page(number))
                .unwrap();
        }
        thread.ordered(true);
        let mut first = page(1);
        first.items[0].likes = 10_000;
        thread.receive(NonZeroU32::MIN, first).unwrap();
        let mut last = page(14);
        last.items[0].parent = Some(id(120));
        thread.receive(NonZeroU32::new(14).unwrap(), last).unwrap();
        assert_eq!(thread.rows(Sort::New, ThreadMode::Tree)[1].id, id(380));
        assert_eq!(thread.rows(Sort::Hot, ThreadMode::List)[0].id, id(120));
        assert_eq!(thread.items().len(), 280);
        thread.ordered(false);
        assert_eq!(thread.items().len(), 240);
        assert_eq!(thread.next(), NonZeroU32::new(13));
    }

    #[test]
    fn replies_share_the_bounded_window_and_restore_preceding_pages() {
        let mut thread = Thread::new(NonZeroU32::MIN, page(1), DEFAULT_FOLD_DEPTH).unwrap();
        for number in 2..=14 {
            thread
                .receive(NonZeroU32::new(number).unwrap(), page(number))
                .unwrap();
        }
        assert_eq!(thread.rows(Sort::New, ThreadMode::List).len(), 240);
        assert_eq!(thread.previous().unwrap().get(), 2);
        thread
            .receive(NonZeroU32::new(2).unwrap(), page(2))
            .unwrap();
        assert_eq!(thread.previous().unwrap().get(), 1);
        assert_eq!(thread.next().unwrap().get(), 14);
        assert_eq!(thread.root().author.name, "author-1");
        assert!(
            thread
                .receive(NonZeroU32::new(99).unwrap(), page(99))
                .is_err()
        );
    }

    #[test]
    fn replies_reject_a_different_thread_and_use_shared_sorting_without_duplicates() {
        let mut incoming = page(1);
        incoming.items.push(incoming.items[0].clone());
        let mut thread = Thread::new(NonZeroU32::MIN, incoming, DEFAULT_FOLD_DEPTH).unwrap();
        assert_eq!(thread.rows(Sort::New, ThreadMode::List).len(), 20);
        let hot = thread.rows(Sort::Hot, ThreadMode::List);
        assert!(
            hot.windows(2)
                .all(|pair| Sort::Hot.reply_order(&thread.items()[pair[0].index])
                    <= Sort::Hot.reply_order(&thread.items()[pair[1].index]))
        );
        let mut wrong = page(2);
        wrong.root.id = id(2);
        assert!(thread.receive(NonZeroU32::new(2).unwrap(), wrong).is_err());
        let mut wrong = page(2);
        wrong.items[0].root = Some(id(2));
        assert!(thread.receive(NonZeroU32::new(2).unwrap(), wrong).is_err());
        assert_eq!(thread.rows(Sort::New, ThreadMode::List).len(), 20);
    }
}
