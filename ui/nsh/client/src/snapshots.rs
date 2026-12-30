use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use crate::catalog::{self, Cursor, Home, Loaded, Page, Target};
use app_core::{
    Application, RequestError,
    accounts::{AccountReader, Identity, Purpose, Session},
    feed::{Listing, PageRequest, Reader, Source, preferences::FeedPrefs},
    snapshots::{
        SnapshotLoad, SnapshotLookup, SnapshotPolicy, SnapshotScope, SnapshotStore, SnapshotWrite,
    },
};

use serde::{Deserialize, Serialize};

const SCHEMA: u32 = 3;
const MAX_ITEMS: usize = 200;
const MAX_BYTES: usize = 1024 * 1024;
static EPOCH: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug)]
pub struct Ticket {
    home: Home,
    identity: Identity,
    source: Source,
    filters: [u8; 32],
    revision: u64,
    epoch: u64,
}

// Keep only the most recent rule set for each source and account. Never put
// filter text into cache keys, diagnostics, or the public page payload.
#[derive(Serialize, Deserialize)]
struct StoredPage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    issue: Option<app_core::feed::WeeklyIssue>,
    filters: [u8; 32],
    page: Page,
}

fn filters(home: Home, prefs: &FeedPrefs) -> Result<[u8; 32], RequestError> {
    if matches!(home, Home::Anime | Home::Film) || !prefs.filters.active() {
        return Ok([0; 32]);
    }
    let bytes = serde_json::to_vec(&prefs.filters).map_err(|_| changed())?;
    Ok(app_core::snapshots::fingerprint(&bytes))
}

pub struct Opening {
    pub ticket: Ticket,
    pub cached: Option<Loaded>,
    pub refresh: bool,
    pub stale: bool,
}

pub fn epoch() -> u64 {
    EPOCH.load(Ordering::Acquire)
}

pub fn invalidate() {
    EPOCH.fetch_add(1, Ordering::AcqRel);
}

fn changed() -> RequestError {
    RequestError::Unavailable("首页账号或缓存已变更，请重新打开页面。".into())
}

impl Ticket {
    pub fn home(self) -> Home {
        self.home
    }

    fn scope(self) -> SnapshotScope {
        match self.identity {
            Identity::Guest => SnapshotScope::Public,
            Identity::Saved(uid) => SnapshotScope::Account(uid),
        }
    }

    fn key(self) -> &'static str {
        match self.home {
            Home::Popular => "giligili-home-popular",
            Home::Recommended => match self.source {
                Source::App => "giligili-home-app-recommended",
                Source::Web => "giligili-home-web-recommended",
                Source::Desktop => "giligili-home-desktop-recommended",
            },
            Home::Ranking => "giligili-home-ranking",
            Home::Weekly => "giligili-home-weekly",
            Home::Classics => "giligili-home-classics",
            Home::Anime => "giligili-home-anime",
            Home::Film => "giligili-home-film",
        }
    }

    fn policy(self) -> SnapshotPolicy {
        let (minutes, days) = match self.home {
            Home::Popular => (10, 1),
            Home::Recommended => (5, 1),
            Home::Ranking => (15, 1),
            Home::Weekly => (120, 7),
            Home::Classics => (360, 1),
            Home::Anime | Home::Film => (20, 1),
        };
        SnapshotPolicy {
            fresh_for: Duration::from_secs(minutes * 60),
            max_stale: Duration::from_secs(days * 24 * 60 * 60),
        }
    }

    fn matches(self, identity: Identity, revision: u64, epoch: u64) -> bool {
        self.identity == identity && self.revision == revision && self.epoch == epoch
    }

    fn check(self, app: &Application) -> Result<(), RequestError> {
        if self.epoch != EPOCH.load(Ordering::Acquire)
            || self.revision != app.snapshots().revision()
        {
            return Err(changed());
        }
        let accounts = app.accounts().map_err(|_| changed())?;
        self.check_selection(app, accounts.as_ref())
    }

    fn check_selection(
        self,
        app: &Application,
        accounts: &dyn AccountReader,
    ) -> Result<(), RequestError> {
        let current = accounts
            .selected(Purpose::Recommendations)
            .map_err(|_| changed())?;
        if self.matches(
            current,
            app.snapshots().revision(),
            EPOCH.load(Ordering::Acquire),
        ) {
            Ok(())
        } else {
            Err(changed())
        }
    }
}

pub fn open(
    app: &Application,
    home: Home,
    mode: SnapshotLoad,
    prefs: &FeedPrefs,
) -> Result<Opening, RequestError> {
    lookup(app, home, mode, prefs).map(|(opening, _)| opening)
}

fn lookup(
    app: &Application,
    home: Home,
    mode: SnapshotLoad,
    prefs: &FeedPrefs,
) -> Result<(Opening, Option<Session>), RequestError> {
    let epoch = EPOCH.load(Ordering::Acquire);
    let accounts = app.accounts().map_err(|_| changed())?;
    let identity = accounts
        .selected(Purpose::Recommendations)
        .map_err(|_| changed())?;
    let session = match identity {
        Identity::Guest => None,
        Identity::Saved(uid) => Some(
            accounts
                .session(uid)
                .map_err(|_| changed())?
                .ok_or_else(changed)?,
        ),
    };
    let ticket = Ticket {
        home,
        identity,
        source: crate::preferences::feed::source(prefs, session.as_ref()),
        filters: filters(home, prefs)?,
        revision: app.snapshots().revision(),
        epoch,
    };
    drop(accounts);
    let mut opening = read(app.snapshots(), ticket, mode);
    if let Some(page) = &mut opening.cached {
        page.page.hide_blocked(app)?;
    }
    ticket.check(app)?;
    Ok((opening, session))
}

pub enum Recommendations {
    Cached(Opening),
    Fetched(Loaded),
}

pub fn recommendations(
    app: &Application,
    prefs: &FeedPrefs,
) -> Result<Recommendations, RequestError> {
    let (opening, session) = lookup(app, Home::Recommended, SnapshotLoad::Open, prefs)?;
    if opening.cached.is_some() {
        return Ok(Recommendations::Cached(opening));
    }
    let ticket = opening.ticket;
    let buvid = app
        .accounts()
        .and_then(|accounts| accounts.buvid(ticket.identity))
        .map_err(|_| changed())?;
    let page = catalog::feed::list(
        app,
        Listing::Recommended(ticket.source),
        &Reader { session, buvid },
        PageRequest::Initial,
        &prefs.filters,
    )?;
    finish(app, ticket, page.into()).map(Recommendations::Fetched)
}

fn read(store: &dyn SnapshotStore, ticket: Ticket, mode: SnapshotLoad) -> Opening {
    if mode == SnapshotLoad::Refresh {
        return Opening {
            ticket,
            cached: None,
            refresh: true,
            stale: false,
        };
    }
    let lookup = store
        .read(ticket.scope(), ticket.key(), SCHEMA, ticket.policy())
        .and_then(|bytes| {
            if bytes.len() > MAX_BYTES {
                return None;
            }
            let stored: StoredPage = serde_json::from_slice(&bytes).ok()?;
            if ticket.filters != stored.filters {
                return None;
            }
            let page = safe_page(ticket.home, stored.page)?;
            Some(Loaded {
                issue: stored.issue,
                ..page.into()
            })
        });
    let lookup = match lookup {
        SnapshotLookup::Fresh(page)
            if ticket.home == Home::Weekly
                && !page.page.items.is_empty()
                && page.issue.is_none() =>
        {
            SnapshotLookup::Stale(page)
        }
        lookup => lookup,
    };
    let stale = matches!(lookup, SnapshotLookup::Stale(_));
    let (cached, refresh) = SnapshotLoad::Open.plan(|| lookup);
    Opening {
        ticket,
        cached,
        refresh,
        stale,
    }
}

pub fn fetch(
    app: &Application,
    ticket: Ticket,
    mut prefs: FeedPrefs,
    refresh: Option<u32>,
) -> Result<Loaded, RequestError> {
    ticket.check(app)?;
    if ticket.filters != filters(ticket.home, &prefs)? {
        return Err(changed());
    }
    prefs.source = Some(ticket.source);
    let loaded = catalog::home_page(app, ticket.home, None, &prefs, refresh)?;
    finish(app, ticket, loaded)
}

fn finish(app: &Application, ticket: Ticket, mut loaded: Loaded) -> Result<Loaded, RequestError> {
    ticket.check(app)?;
    if app_core::network::ReadContext::current().cancelled() {
        return Err(changed());
    }
    commit(app.snapshots(), ticket, &loaded.page, loaded.issue.clone());
    loaded.page.hide_blocked(app)?;
    ticket.check(app)?;
    Ok(loaded)
}

fn commit(
    store: &dyn SnapshotStore,
    ticket: Ticket,
    page: &Page,
    issue: Option<app_core::feed::WeeklyIssue>,
) -> SnapshotWrite {
    if page.items.len() > MAX_ITEMS
        || store.revision() != ticket.revision
        || ticket.epoch != EPOCH.load(Ordering::Acquire)
    {
        return SnapshotWrite::Skipped;
    }
    let Some(page) = safe_page(ticket.home, page.clone()) else {
        return SnapshotWrite::Skipped;
    };
    let Ok(bytes) = serde_json::to_vec(&StoredPage {
        filters: ticket.filters,
        issue,
        page,
    }) else {
        return SnapshotWrite::Skipped;
    };
    if bytes.len() > MAX_BYTES {
        return SnapshotWrite::Skipped;
    }
    if ticket.epoch != EPOCH.load(Ordering::Acquire) {
        return SnapshotWrite::Skipped;
    }
    store.write_at(
        ticket.revision,
        ticket.scope(),
        ticket.key(),
        SCHEMA,
        &bytes,
        ticket.policy().max_stale,
    )
}

fn has_image_suffix(path: &str) -> bool {
    let Some(original) = path.split('@').next() else {
        return false;
    };
    let lower = original.to_ascii_lowercase();
    [".jpg", ".jpeg", ".png", ".webp", ".avif", ".gif"]
        .iter()
        .any(|suffix| lower.ends_with(suffix))
}

fn cover(value: Option<&str>) -> Option<String> {
    let raw = value?;
    if let Some(path) = crate::catalog::safe_relative_image_path(raw) {
        return has_image_suffix(path).then(|| path.to_owned());
    }
    let mut url = app_core::image_url(raw)?;
    if !app_core::bili_image_host(&url) || url.port().is_some() || !url.path().starts_with("/bfs/")
    {
        return None;
    }
    if !has_image_suffix(url.path()) {
        return None;
    }
    url.set_query(None);
    Some(url.into())
}

fn safe_page(home: Home, mut page: Page) -> Option<Page> {
    if page.items.len() > MAX_ITEMS {
        return None;
    }
    let valid_cursor = match (&home, &page.next) {
        (_, None) => true,
        (Home::Recommended, Some(Cursor::Recommendation(next))) => *next > 0,
        (Home::Popular | Home::Classics | Home::Anime | Home::Film, Some(Cursor::Page(_))) => true,
        _ => false,
    };
    if !valid_cursor {
        return None;
    }
    let mut bytes = 0usize;
    for card in &page.items {
        if card.history_key.is_some() || card.progress.is_some() {
            return None;
        }
        match &card.target {
            Target::Online(link) if link.start.is_none() => {}
            Target::Series(link) if !link.is_course() => {}
            _ => return None,
        }
        bytes = bytes
            .checked_add(card.title.len())?
            .checked_add(card.owner.len())?
            .checked_add(card.cover.as_ref().map_or(0, String::len))?
            .checked_add(card.badge.as_ref().map_or(0, String::len))?;
        if bytes > MAX_BYTES {
            return None;
        }
    }
    for card in &mut page.items {
        card.cover = cover(card.cover.as_deref());
    }
    Some(page)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Card;
    use app_core::{links::VideoLink, snapshots::SnapshotStats};
    use std::{collections::HashMap, num::NonZeroU64, sync::Mutex};

    #[derive(Default)]
    struct Cache {
        entries: Mutex<HashMap<(SnapshotScope, String), Entry>>,
        now: AtomicU64,
        revision: AtomicU64,
        reads: AtomicU64,
    }
    struct Entry {
        version: u32,
        created: u64,
        max_stale: Duration,
        bytes: Vec<u8>,
    }
    impl SnapshotStore for Cache {
        fn read(
            &self,
            scope: SnapshotScope,
            key: &str,
            version: u32,
            policy: SnapshotPolicy,
        ) -> SnapshotLookup<Vec<u8>> {
            self.reads.fetch_add(1, Ordering::Relaxed);
            let entries = self.entries.lock().unwrap();
            let Some(entry) = entries.get(&(scope, key.into())) else {
                return SnapshotLookup::Miss;
            };
            let age = Duration::from_secs(
                self.now
                    .load(Ordering::Relaxed)
                    .saturating_sub(entry.created),
            );
            if entry.version != version || age >= entry.max_stale {
                SnapshotLookup::Miss
            } else {
                policy.classify(age, entry.bytes.clone())
            }
        }
        fn write(
            &self,
            scope: SnapshotScope,
            key: &str,
            version: u32,
            bytes: &[u8],
            max_stale: Duration,
        ) -> SnapshotWrite {
            self.entries.lock().unwrap().insert(
                (scope, key.into()),
                Entry {
                    version,
                    created: self.now.load(Ordering::Relaxed),
                    max_stale,
                    bytes: bytes.to_vec(),
                },
            );
            SnapshotWrite::Updated
        }
        fn remove_entry(&self, scope: SnapshotScope, key: &str) {
            self.entries.lock().unwrap().remove(&(scope, key.into()));
        }
        fn remove_account(&self, uid: NonZeroU64) {
            self.revision.fetch_add(1, Ordering::Relaxed);
            self.entries
                .lock()
                .unwrap()
                .retain(|(scope, _), _| *scope != SnapshotScope::Account(uid));
        }
        fn clear(&self) {
            self.revision.fetch_add(1, Ordering::Relaxed);
            self.entries.lock().unwrap().clear();
        }
        fn stats(&self) -> SnapshotStats {
            SnapshotStats::default()
        }
        fn set_persist_enabled(&self, _: bool) {
            self.revision.fetch_add(1, Ordering::Relaxed);
        }
        fn revision(&self) -> u64 {
            self.revision.load(Ordering::Relaxed)
        }
    }
    fn ticket(identity: Identity) -> Ticket {
        Ticket {
            home: Home::Popular,
            identity,
            source: Source::Web,
            filters: [0; 32],
            revision: 0,
            epoch: EPOCH.load(Ordering::Acquire),
        }
    }
    fn page() -> Page {
        Page {
            items: vec![Card {
                target: Target::Online(VideoLink::parse("BV1B7411m7LV").unwrap()),
                title: "Title".into(),
                owner: "Owner".into(),
                cover: Some("https://i0.hdslb.com/bfs/archive/cover.jpg?token=discarded".into()),
                duration: None,
                views: Some(10),
                document: None,
                post: None,
                published: None,
                owner_id: None,
                danmaku: None,
                viewed_at: None,
                history_key: None,
                progress: None,
                badge: None,
            }],
            next: None,
        }
    }

    #[test]
    fn weekly_metadata_and_cards_share_a_snapshot() {
        let cache = Cache::default();
        let mut ticket = ticket(Identity::Guest);
        ticket.home = Home::Weekly;
        let issue = app_core::feed::WeeklyIssue {
            number: 83,
            name: String::new(),
            subject: String::new(),
            dates: None,
        };
        commit(&cache, ticket, &page(), None);
        let old = read(&cache, ticket, SnapshotLoad::Open);
        assert!(old.refresh && old.stale && old.cached.is_some());
        commit(&cache, ticket, &page(), Some(issue.clone()));
        let loaded = read(&cache, ticket, SnapshotLoad::Open).cached.unwrap();
        assert_eq!(loaded.issue, Some(issue));
        assert_eq!(loaded.page.items.len(), 1);
    }

    #[test]
    fn fresh_stale_refresh_and_expiry_use_the_existing_snapshot_policy() {
        let cache = Cache::default();
        let ticket = ticket(Identity::Guest);
        assert!(read(&cache, ticket, SnapshotLoad::Open).refresh);
        assert_eq!(
            commit(&cache, ticket, &page(), None),
            SnapshotWrite::Updated
        );
        let fresh = read(&cache, ticket, SnapshotLoad::Open);
        assert!(fresh.cached.is_some());
        assert!(!fresh.refresh);
        assert!(!fresh.stale);
        cache
            .now
            .store(ticket.policy().fresh_for.as_secs(), Ordering::Relaxed);
        let stale = read(&cache, ticket, SnapshotLoad::Open);
        assert!(stale.cached.is_some());
        assert!(stale.refresh);
        assert!(stale.stale);
        let reads = cache.reads.load(Ordering::Relaxed);
        let refresh = read(&cache, ticket, SnapshotLoad::Refresh);
        assert!(refresh.cached.is_none());
        assert!(refresh.refresh);
        assert_eq!(cache.reads.load(Ordering::Relaxed), reads);
        let mut updated = page();
        updated.items[0].views = Some(11);
        assert_eq!(
            commit(&cache, ticket, &updated, None),
            SnapshotWrite::Updated
        );
        let refreshed = read(&cache, ticket, SnapshotLoad::Open);
        assert!(!refreshed.refresh);
        assert_eq!(refreshed.cached.unwrap().page.items[0].views, Some(11));
        cache.now.store(
            ticket.policy().fresh_for.as_secs() + ticket.policy().max_stale.as_secs(),
            Ordering::Relaxed,
        );
        assert!(read(&cache, ticket, SnapshotLoad::Open).cached.is_none());
    }

    #[test]
    fn source_and_filter_changes_cannot_reveal_cards_from_the_previous_selection() {
        let cache = Cache::default();
        let web = Ticket {
            home: Home::Recommended,
            ..ticket(Identity::Guest)
        };
        assert_eq!(commit(&cache, web, &page(), None), SnapshotWrite::Updated);
        for source in [Source::App, Source::Desktop] {
            let different = Ticket { source, ..web };
            assert!(read(&cache, different, SnapshotLoad::Open).cached.is_none());
        }
        let mut prefs = FeedPrefs::default();
        prefs.filters.titles.push("private-keyword".into());
        let filtered = Ticket {
            filters: filters(web.home, &prefs).unwrap(),
            ..web
        };
        assert!(read(&cache, filtered, SnapshotLoad::Open).cached.is_none());
        assert_eq!(
            commit(&cache, filtered, &page(), None),
            SnapshotWrite::Updated
        );
        assert!(read(&cache, web, SnapshotLoad::Open).cached.is_none());
        assert!(read(&cache, filtered, SnapshotLoad::Open).cached.is_some());
        let entries = cache.entries.lock().unwrap();
        assert_eq!(entries.len(), 1);
        assert!(
            entries
                .iter()
                .all(|((_, key), entry)| !key.contains("private-keyword")
                    && !String::from_utf8_lossy(&entry.bytes).contains("private-keyword"))
        );
    }

    #[test]
    fn account_cache_cannot_be_read_as_guest_and_old_revisions_cannot_write() {
        let cache = Cache::default();
        let account = Identity::Saved(NonZeroU64::MIN);
        let saved = ticket(account);
        commit(&cache, saved, &page(), None);
        assert!(
            read(&cache, ticket(Identity::Guest), SnapshotLoad::Open)
                .cached
                .is_none()
        );
        assert!(read(&cache, saved, SnapshotLoad::Open).cached.is_some());
        assert!(!saved.matches(Identity::Guest, 0, 0));
        assert!(!saved.matches(account, 0, saved.epoch.wrapping_add(1)));
        cache.remove_account(NonZeroU64::MIN);
        assert_eq!(commit(&cache, saved, &page(), None), SnapshotWrite::Skipped);
        assert!(read(&cache, saved, SnapshotLoad::Open).cached.is_none());
    }

    #[test]
    fn public_images_drop_queries_while_unknown_images_keep_placeholder_cards() {
        let mut page = page();
        let safe = safe_page(Home::Popular, page.clone()).unwrap();
        assert_eq!(
            safe.items[0].cover.as_deref(),
            Some("https://i0.hdslb.com/bfs/archive/cover.jpg")
        );
        page.items[0].cover = Some("https://private.invalid/image.jpg?secret=discarded".into());
        let safe = safe_page(Home::Popular, page.clone()).unwrap();
        assert_eq!(safe.items.len(), 1);
        assert!(safe.items[0].cover.is_none());
        page.items[0].target = Target::Offline(app_core::offline::Key {
            bvid: app_core::links::Bvid::parse("BV1B7411m7LV").unwrap(),
            cid: NonZeroU64::MIN,
            kind: app_core::offline::Kind::Video,
        });
        assert!(safe_page(Home::Popular, page.clone()).is_none());
        page.items[0].target = Target::Online(VideoLink::parse("BV1B7411m7LV").unwrap());
        page.items[0].progress = Some(app_core::list::Progress::Completed);
        assert!(safe_page(Home::Popular, page.clone()).is_none());
    }
    #[test]
    fn malformed_or_oversized_snapshots_do_not_replace_a_valid_home_page() {
        let cache = Cache::default();
        let ticket = ticket(Identity::Guest);
        let original = page();
        commit(&cache, ticket, &original, None);
        let mut invalid = original.clone();
        invalid.next = Some(Cursor::History(NonZeroU64::MIN));
        assert_eq!(
            commit(&cache, ticket, &invalid, None),
            SnapshotWrite::Skipped
        );
        invalid = original.clone();
        invalid.items[0].title = "x".repeat(MAX_BYTES + 1);
        assert_eq!(
            commit(&cache, ticket, &invalid, None),
            SnapshotWrite::Skipped
        );
        assert_eq!(
            read(&cache, ticket, SnapshotLoad::Open)
                .cached
                .unwrap()
                .page
                .items[0]
                .title,
            "Title"
        );
        cache.write(
            ticket.scope(),
            ticket.key(),
            SCHEMA,
            b"invalid JSON",
            ticket.policy().max_stale,
        );
        assert!(read(&cache, ticket, SnapshotLoad::Open).cached.is_none());
    }
}
