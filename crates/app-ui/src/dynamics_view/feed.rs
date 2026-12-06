use std::{
    collections::VecDeque,
    num::NonZeroU64,
    time::{Duration, Instant},
};

use app_core::{
    RequestError,
    dynamics::{DynamicId, FeedItem, FeedPage, Person, Source},
};
use gpui_kit::{Context, Entity, ScrollHandle, Task, px};

use crate::ui::feedback::Feedback;

use super::{Body, DynamicsView, FeedTab, Listing, PageError, Pages};

const FRESH_FOR: Duration = Duration::from_mins(3);
const RETAINED_FEEDS: usize = 5;

pub(super) struct Feed {
    owner: Option<NonZeroU64>,
    pub(super) tab: FeedTab,
    pub(super) active: FeedEntry,
    pub(super) followed: Pages<Person>,
    pub(super) picker: bool,
    recent: VecDeque<FeedEntry>,
}

impl Feed {
    pub(super) fn new(tab: FeedTab, owner: Option<NonZeroU64>) -> Self {
        Self {
            owner,
            tab,
            active: FeedEntry::new(tab.source(), None),
            followed: Pages::default(),
            picker: false,
            recent: VecDeque::new(),
        }
    }

    pub(super) fn set_owner(&mut self, owner: Option<NonZeroU64>) {
        if self.owner != owner {
            *self = Self::new(self.tab, owner);
        }
    }

    pub(super) fn select(&mut self, source: Source, person: Option<Person>) -> bool {
        if self.active.listing.source == source {
            return false;
        }
        let entry = self
            .recent
            .iter()
            .position(|entry| entry.listing.source == source)
            .and_then(|index| self.recent.remove(index))
            .unwrap_or_else(|| FeedEntry::new(source, person));
        self.recent
            .push_front(std::mem::replace(&mut self.active, entry));
        if self.recent.len() > RETAINED_FEEDS {
            let oldest = self
                .recent
                .iter()
                .rposition(|entry| entry.listing.source != Source::All)
                .expect("only one entry can hold the all-dynamics feed");
            self.recent.remove(oldest);
        }
        true
    }

    pub(super) fn entry_mut(&mut self, source: Source) -> Option<&mut FeedEntry> {
        self.entries_mut()
            .find(|entry| entry.listing.source == source)
    }

    pub(super) fn entries_mut(&mut self) -> impl Iterator<Item = &mut FeedEntry> {
        std::iter::once(&mut self.active).chain(self.recent.iter_mut())
    }

    pub(super) fn invalidate(&mut self) {
        for entry in self.entries_mut() {
            entry.head.take();
            entry.listing.posts.request.take();
            entry.pending = None;
            entry.fetched_at = None;
            entry.checked_at = None;
            entry.refreshed_unchanged = None;
        }
    }
}

pub(super) struct FeedEntry {
    pub(super) listing: Listing,
    pub(super) person: Option<Person>,
    pub(super) scroll: ScrollHandle,
    pub(super) refresh_error: Option<RequestError>,
    pub(super) refreshed_unchanged: Option<Entity<Feedback>>,
    fetched_at: Option<Instant>,
    checked_at: Option<Instant>,
    baseline: Option<String>,
    pending: Option<PendingPage>,
    head: Option<HeadRequest>,
}

struct PendingPage {
    page: FeedPage,
    fetched_at: Instant,
}

enum HeadRequest {
    Loading { _task: Task<()> },
    Checking { _task: Task<()> },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum OnEntry {
    Keep,
    Load,
    Check,
}

impl FeedEntry {
    fn new(source: Source, person: Option<Person>) -> Self {
        Self {
            listing: Listing::new(source),
            person,
            scroll: ScrollHandle::new(),
            refresh_error: None,
            refreshed_unchanged: None,
            fetched_at: None,
            checked_at: None,
            baseline: None,
            pending: None,
            head: None,
        }
    }

    fn on_entry(&self, now: Instant) -> OnEntry {
        if self.head.is_some()
            || self
                .fetched_at
                .max(self.checked_at)
                .is_some_and(|last| now.saturating_duration_since(last) < FRESH_FOR)
        {
            OnEntry::Keep
        } else if self.fetched_at.is_some() {
            OnEntry::Check
        } else {
            OnEntry::Load
        }
    }

    pub(super) fn loading_head(&self) -> bool {
        matches!(self.head, Some(HeadRequest::Loading { .. }))
    }

    pub(super) fn has_new_page(&self) -> bool {
        self.pending.is_some()
    }

    fn replace(&mut self, page: FeedPage, fetched_at: Instant, reset_scroll: bool) {
        self.baseline.clone_from(&page.update_baseline);
        self.listing.posts.error = None;
        self.listing.receive(Ok(page), None);
        self.pending = None;
        self.refresh_error = None;
        self.fetched_at = Some(fetched_at);
        if reset_scroll {
            self.scroll.set_offset(Default::default());
        }
    }

    fn has_new_items(&self, items: &[FeedItem]) -> bool {
        use std::collections::HashSet;

        #[derive(PartialEq, Eq, Hash)]
        enum Identity<'a> {
            Post(DynamicId),
            Folded(&'a str),
        }

        fn identity(item: &FeedItem) -> Identity<'_> {
            match item {
                FeedItem::Post(post) => Identity::Post(post.id),
                FeedItem::Folded(id) => Identity::Folded(id),
            }
        }

        let existing: HashSet<_> = self.listing.posts.rows.iter().map(identity).collect();
        items.iter().any(|item| !existing.contains(&identity(item)))
    }

    fn load_failed(&mut self, error: RequestError) {
        if self.listing.posts.loaded {
            self.refresh_error = Some(error);
        } else {
            self.listing.posts.error = Some(PageError {
                error,
                append: false,
            });
        }
    }

    fn stage(&mut self, page: Option<FeedPage>, fetched_at: Instant) {
        let newest = newest_post(&self.listing.posts.rows);
        self.pending = page
            .filter(|page| {
                newest_post(&page.items)
                    .is_some_and(|id| newest.is_none_or(|visible| id.0 > visible.0))
            })
            .map(|page| PendingPage { page, fetched_at });
    }

    fn apply_pending(&mut self) -> bool {
        if self.loading_head() {
            return false;
        }
        let Some(pending) = self.pending.take() else {
            return false;
        };
        self.head.take();
        self.replace(pending.page, pending.fetched_at, true);
        true
    }
}

fn newest_post(rows: &[FeedItem]) -> Option<DynamicId> {
    rows.iter()
        .filter_map(|item| match item {
            FeedItem::Post(post) => Some(post.id),
            FeedItem::Folded(_) => None,
        })
        .max_by_key(|id| id.0)
}

impl DynamicsView {
    pub(super) fn resume_feed(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.signed_in().map(super::Writer::uid) else {
            return;
        };
        let revision = Self::revision(cx);
        let Body::Feed(feed) = &mut self.body else {
            return;
        };
        feed.set_owner(Some(owner));
        if self.content_revision != revision {
            self.content_revision = revision;
            feed.invalidate();
        }
        match feed.active.on_entry(Instant::now()) {
            OnEntry::Keep => {}
            OnEntry::Load => self.load_feed_head(false, cx),
            OnEntry::Check => self.check_feed_head(cx),
        }
    }

    pub(super) fn refresh_feed(&mut self, cx: &mut Context<Self>) {
        self.load_feed_head(true, cx);
    }

    pub(crate) fn reselect_feed(&mut self, cx: &mut Context<Self>) {
        if self.composer.is_some() || self.panel.is_some() || self.signed_in().is_none() {
            return;
        }
        let Body::Feed(feed) = &self.body else { return };
        if feed.active.scroll.offset().y < px(0.) {
            feed.active.scroll.set_offset(Default::default());
            cx.notify();
        } else {
            self.refresh_feed(cx);
        }
    }

    fn load_feed_head(&mut self, reset_scroll: bool, cx: &mut Context<Self>) {
        let Some(owner) = self.signed_in().map(super::Writer::uid) else {
            return;
        };
        let api = self.api.clone();
        let cookie = self.cookie();
        let revision = Self::revision(cx);
        let Body::Feed(feed) = &mut self.body else {
            return;
        };
        feed.set_owner(Some(owner));
        if self.content_revision != revision {
            self.content_revision = revision;
            feed.invalidate();
        }
        let entry = &mut feed.active;
        if entry.loading_head() {
            return;
        }
        let source = entry.listing.source;
        entry.head.take();
        entry.listing.posts.request.take();
        entry.listing.posts.error = None;
        entry.refresh_error = None;
        entry.refreshed_unchanged = None;
        entry.checked_at = Some(Instant::now());
        entry.head = Some(HeadRequest::Loading {
            _task: cx.spawn(async move |view, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        api.dynamic_feed()
                            .dynamic_feed(source, None, cookie.as_ref())
                    })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    let current_revision = Self::revision(cx);
                    let Body::Feed(feed) = &mut view.body else {
                        return;
                    };
                    if feed.owner != Some(owner) {
                        return;
                    }
                    let active = feed.active.listing.source == source;
                    let Some(entry) = feed.entry_mut(source) else {
                        return;
                    };
                    entry.head.take();
                    if current_revision == revision {
                        match result {
                            Ok(page) => {
                                if reset_scroll
                                    && entry.listing.posts.loaded
                                    && !entry.has_new_items(&page.items)
                                {
                                    entry.refreshed_unchanged = Some(Feedback::pulse(cx));
                                }
                                entry.replace(page, Instant::now(), reset_scroll);
                                if active {
                                    view.expanded.clear();
                                    view.comments = None;
                                }
                            }
                            Err(error) => entry.load_failed(error),
                        }
                    }
                    cx.notify();
                });
            }),
        });
        cx.notify();
    }

    fn check_feed_head(&mut self, cx: &mut Context<Self>) {
        let api = self.api.clone();
        let cookie = self.cookie();
        let revision = Self::revision(cx);
        let local = crate::local_data(cx);
        let Body::Feed(feed) = &mut self.body else {
            return;
        };
        let owner = feed.owner;
        let entry = &mut feed.active;
        let source = entry.listing.source;
        let baseline = entry.baseline.clone();
        entry.checked_at = Some(Instant::now());
        entry.head = Some(HeadRequest::Checking {
            _task: cx.spawn(async move |view, cx| {
                let executor = cx.background_executor().clone();
                let updates = if let Some(baseline) = baseline {
                    let api = api.clone();
                    let cookie = cookie.clone();
                    executor
                        .spawn(async move {
                            api.dynamic_feed().has_dynamic_feed_updates(
                                source,
                                &baseline,
                                cookie.as_ref(),
                            )
                        })
                        .await
                } else {
                    Ok(None)
                };
                let result = match updates {
                    Ok(Some(false)) => Ok(None),
                    Ok(_) => {
                        executor
                            .spawn(async move {
                                api.dynamic_feed()
                                    .dynamic_feed(source, None, cookie.as_ref())
                                    .map(Some)
                            })
                            .await
                    }
                    Err(error) => Err(error),
                };
                if let Err(error) = &result {
                    let reason = error.to_string();
                    executor
                        .spawn(async move {
                            local.record_error("后台检查新动态失败", &reason);
                        })
                        .detach();
                }
                let _ = view.update(cx, |view, cx| {
                    let current_revision = Self::revision(cx);
                    let Body::Feed(feed) = &mut view.body else {
                        return;
                    };
                    if feed.owner != owner {
                        return;
                    }
                    let Some(entry) = feed.entry_mut(source) else {
                        return;
                    };
                    entry.head.take();
                    if current_revision == revision
                        && let Ok(page) = result
                    {
                        entry.stage(page, Instant::now());
                    }
                    cx.notify();
                });
            }),
        });
    }

    pub(super) fn accept_new_feed(&mut self, cx: &mut Context<Self>) {
        if self.content_revision != Self::revision(cx)
            || self.account_revision
                != super::AccountChanges::revision(cx, app_core::accounts::Purpose::Main)
        {
            self.activate(cx);
            return;
        }
        let Body::Feed(feed) = &mut self.body else {
            return;
        };
        if feed.active.apply_pending() {
            self.expanded.clear();
            self.comments = None;
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use app_core::dynamics::Post;
    use gpui_kit::point;

    use super::*;

    fn page(id: u64, cursor: &str) -> FeedPage {
        FeedPage {
            items: vec![FeedItem::Post(Box::new(Post {
                id: DynamicId(NonZeroU64::new(id).unwrap()),
                author: None,
                published: String::new(),
                published_action: None,
                title: String::new(),
                body: Vec::new(),
                caption: None,
                commercial: false,
                pictures: Vec::new(),
                topic: None,
                original: None,
                media: None,
                stats: Default::default(),
                pinned: false,
                private: false,
                vote: None,
                vote_title: None,
                reservation: None,
                comment_subject: None,
                folded: None,
                folded_ids: Vec::new(),
                full_text_in_opus: false,
                comments_closed: false,
                comments_selected: false,
            }))],
            next: Some(cursor.into()),
            sorts: Vec::new(),
            default_sort: None,
            update_baseline: Some(id.to_string()),
        }
    }

    #[test]
    fn reopening_checks_only_after_the_freshness_window() {
        let mut entry = FeedEntry::new(Source::All, None);
        let now = Instant::now();
        assert_eq!(entry.on_entry(now), OnEntry::Load);
        entry.replace(page(10, "next"), now, false);
        assert_eq!(
            entry.on_entry(now + Duration::from_secs(179)),
            OnEntry::Keep
        );
        let expired = now + Duration::from_secs(180);
        assert_eq!(entry.on_entry(expired), OnEntry::Check);

        entry.checked_at = Some(expired);
        assert_eq!(
            entry.on_entry(expired + Duration::from_secs(1)),
            OnEntry::Keep
        );
        assert_eq!(
            entry.on_entry(expired + Duration::from_secs(180)),
            OnEntry::Check
        );
    }

    #[test]
    fn new_page_replaces_the_visible_list_only_after_accepting_it() {
        let mut entry = FeedEntry::new(Source::All, None);
        let now = Instant::now();
        entry.replace(page(10, "old"), now, false);
        let offset = point(px(0.), px(-480.));
        entry.scroll.set_offset(offset);
        entry.stage(Some(page(9, "older")), now);
        assert!(!entry.has_new_page());

        entry.stage(Some(page(20, "new")), now);
        assert!(entry.has_new_page());
        assert_eq!(entry.listing.posts.next.as_deref(), Some("old"));
        assert_eq!(entry.scroll.offset(), offset);

        assert!(entry.apply_pending());
        assert_eq!(entry.listing.posts.next.as_deref(), Some("new"));
        assert_eq!(entry.baseline.as_deref(), Some("20"));
        assert_eq!(entry.scroll.offset(), Default::default());
        assert!(!entry.has_new_page());
    }

    #[test]
    fn a_failed_refresh_keeps_the_cached_list_and_scroll_position() {
        let mut entry = FeedEntry::new(Source::Video, None);
        let now = Instant::now();
        entry.replace(page(10, "old"), now, false);
        let offset = point(px(0.), px(-240.));
        entry.scroll.set_offset(offset);
        entry.load_failed(RequestError::Retryable("offline".into()));

        assert!(entry.refresh_error.as_ref().unwrap().can_retry());
        assert_eq!(entry.listing.posts.next.as_deref(), Some("old"));
        assert_eq!(entry.scroll.offset(), offset);
        entry.replace(page(20, "new"), now, true);
        assert!(entry.refresh_error.is_none());
        assert_eq!(entry.listing.posts.next.as_deref(), Some("new"));
        assert_eq!(entry.scroll.offset(), Default::default());
    }

    #[test]
    fn lru_keeps_all_dynamics_and_restores_each_retained_filter() {
        let mut feed = Feed::new(FeedTab::All, Some(NonZeroU64::MIN));
        let now = Instant::now();
        feed.active.replace(page(10, "all"), now, false);
        let offset = point(px(0.), px(-260.));
        feed.active.scroll.set_offset(offset);
        for id in 2..=10 {
            feed.select(Source::Followed(NonZeroU64::new(id).unwrap()), None);
            feed.active.replace(page(id, "followed"), now, false);
        }
        assert!(
            feed.entry_mut(Source::Followed(NonZeroU64::new(2).unwrap()))
                .is_none()
        );
        assert!(feed.select(Source::All, None));
        assert_eq!(feed.active.listing.posts.next.as_deref(), Some("all"));
        assert_eq!(feed.active.scroll.offset(), offset);
        assert!(feed.select(Source::Followed(NonZeroU64::new(10).unwrap()), None));
        assert_eq!(feed.active.listing.posts.next.as_deref(), Some("followed"));
    }

    #[test]
    fn account_switch_discards_pending_and_inactive_feeds() {
        let original = Some(NonZeroU64::MIN);
        let mut feed = Feed::new(FeedTab::All, original);
        let now = Instant::now();
        feed.active.replace(page(10, "all"), now, false);
        feed.select(Source::Video, None);
        feed.active.replace(page(20, "video"), now, false);
        feed.active.stage(Some(page(30, "pending")), now);

        feed.set_owner(original);
        assert!(feed.active.has_new_page());

        feed.set_owner(NonZeroU64::new(2));
        assert_eq!(feed.active.listing.source, Source::All);
        assert_eq!(feed.active.on_entry(now), OnEntry::Load);
        assert!(feed.active.listing.posts.rows.is_empty());
        assert!(!feed.active.has_new_page());
        assert!(feed.entry_mut(Source::Video).is_none());
        feed.active.replace(page(20, "new account"), now, false);
        feed.set_owner(None);
        assert!(feed.active.listing.posts.rows.is_empty());
    }
}
