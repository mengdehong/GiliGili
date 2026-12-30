use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    io,
    num::{NonZeroU32, NonZeroU64},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::SystemTime,
};

use app_core::{
    Application, NetworkPrefs, Repositories,
    accounts::{
        Account, AccountReader, Accounts, Buvid, Identity, LoginAssignment, LoginOutcome,
        LoginRequest, Purpose, Session,
    },
    backup::{BackupTransfer, WebDavPrefs},
    cache::{CacheStats, Key as CacheKey, ResponseCache},
    download::OfflineDownloads,
    history::{
        AccountResume, BlockedAuthor, CommentHistory, History, HistoryResult, LocalWatch,
        MessageHistory, PlaybackActivity, PlaybackHistory, PlaybackSettings, PlayerPreferences,
        ResumePoint, SearchHint, SearchRecords, SeasonEntry, SentComment, WatchPoint,
        WatchedCoverage, WatchedHistory, WatchedKey, WatchedRevision, WatchedSave,
    },
    links::Bvid,
    list::{HistoryKey, ListPage},
    messages::ConversationId,
    offline::{
        DownloadBandwidth, Entry, FetchContext, Key as OfflineKey, MediaAvailability, Metadata,
        OfflineFiles, Options as OfflineOptions, Progress as OfflineProgress, QueueStore,
        RefreshChange, UpdateKind,
    },
    pgc_browse::PgcWatch,
    timeline::WatchedIntervals,
};
use media_core::{playback::PlayerOptions, source::LocalMedia};

#[derive(Default)]
struct MemoryCache {
    generation: AtomicU64,
    entries: Mutex<HashMap<CacheKey, Arc<[u8]>>>,
}

impl ResponseCache for MemoryCache {
    fn stats(&self) -> CacheStats {
        let bytes = self
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .map(|b| b.len() as u64)
            .sum();
        CacheStats {
            image_bytes: 0,
            network_bytes: bytes,
            memory_bytes: bytes,
            disk_bytes: 0,
            max_bytes: 16 * 1024 * 1024,
        }
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    fn clear(&self) {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    fn set_max_bytes(&self, _max_bytes: u64) {}

    fn set_persist_enabled(&self, _enabled: bool) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    fn lookup(&self, key: CacheKey) -> (u64, Option<Arc<[u8]>>) {
        let current = self.generation.load(Ordering::Relaxed);
        let found = self
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
            .cloned();
        (current, found)
    }

    fn store(&self, generation: u64, key: CacheKey, bytes: Arc<[u8]>, _expires: SystemTime) {
        if self.generation.load(Ordering::Relaxed) == generation {
            self.entries
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(key, bytes);
        }
    }
}

#[derive(Default)]
struct MemoryState {
    selected: HashMap<Purpose, Identity>,
    sessions: Vec<Session>,
    buvids: Vec<(Identity, Buvid)>,
    player_options: PlayerOptions,
    playback_settings: PlaybackSettings,
    resumes: HashMap<Bvid, ResumePoint>,
    account_resumes: HashMap<(NonZeroU64, Bvid), AccountResume>,
    search_history: Vec<String>,
    search_recording: bool,
    search_hints: BTreeMap<SearchHint, bool>,
    search_blocked: BTreeSet<NonZeroU64>,
    blocked_authors: HashMap<NonZeroU64, String>,
    sent_comments: HashMap<NonZeroU64, Vec<String>>,
    deleted_messages: HashMap<(NonZeroU64, ConversationId), HashSet<NonZeroU64>>,
    watched: Vec<(WatchedKey, u64, WatchedIntervals)>,
}

#[derive(Clone, Default)]
struct MemoryRepositories {
    state: Arc<Mutex<MemoryState>>,
}

impl MemoryRepositories {
    fn new() -> Self {
        let state = MemoryState {
            search_recording: true,
            ..MemoryState::default()
        };
        Self {
            state: Arc::new(Mutex::new(state)),
        }
    }
}

impl Repositories for MemoryRepositories {
    fn accounts(&self) -> Result<Box<dyn Accounts>, String> {
        Ok(Box::new(MemoryAccounts {
            state: self.state.clone(),
        }))
    }

    fn history(&self) -> Result<Box<dyn History>, String> {
        Ok(Box::new(MemoryHistory {
            state: self.state.clone(),
        }))
    }
}

struct MemoryAccounts {
    state: Arc<Mutex<MemoryState>>,
}

impl AccountReader for MemoryAccounts {
    fn selected(&self, purpose: Purpose) -> Result<Identity, String> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .selected
            .get(&purpose)
            .copied()
            .unwrap_or(Identity::Guest))
    }

    fn session(&self, mid: NonZeroU64) -> Result<Option<Session>, String> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .iter()
            .find(|s| s.account().mid == mid)
            .cloned())
    }

    fn buvid(&self, identity: Identity) -> Result<Option<Buvid>, String> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .buvids
            .iter()
            .find(|(id, _)| *id == identity)
            .map(|(_, value)| value.clone()))
    }
}

impl Accounts for MemoryAccounts {
    fn accounts(&self) -> Result<Vec<Account>, String> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .iter()
            .map(|s| s.account().clone())
            .collect())
    }

    fn assign(&self, purposes: &[Purpose], identity: Identity) -> Result<(), String> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        for &p in purposes {
            s.selected.insert(p, identity);
        }
        Ok(())
    }

    fn preview_login(&self, request: LoginRequest) -> Result<LoginAssignment, String> {
        let first = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .is_empty();
        request.assignment(self, || Ok(first))
    }

    fn login(&self, request: LoginRequest, session: &Session) -> Result<LoginOutcome, String> {
        let assignment = self.preview_login(request)?;
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mid = session.account().mid;
        s.sessions.retain(|old| old.account().mid != mid);
        s.sessions.push(session.clone());
        if matches!(assignment, LoginAssignment::All) {
            for p in Purpose::ALL {
                s.selected.insert(p, Identity::Saved(mid));
            }
        } else if let LoginAssignment::GuestPurpose(p) = assignment {
            s.selected.insert(p, Identity::Saved(mid));
        }
        Ok(LoginOutcome {
            bound_guest_history: assignment.binds_guest_history(),
        })
    }

    fn forget(&self, mid: NonZeroU64) -> Result<bool, String> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let before = s.sessions.len();
        s.sessions.retain(|item| item.account().mid != mid);
        for value in s.selected.values_mut() {
            if *value == Identity::Saved(mid) {
                *value = Identity::Guest;
            }
        }
        Ok(s.sessions.len() < before)
    }

    fn forget_session(&self, session: &Session) -> Result<bool, String> {
        self.forget(session.account().mid)
    }

    fn initialize_guest(&self, _previous: Option<&Buvid>, next: &Buvid) -> Result<bool, String> {
        self.set_buvid(Identity::Guest, Some(next))?;
        Ok(true)
    }

    fn set_buvid(&self, identity: Identity, value: Option<&Buvid>) -> Result<(), String> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.buvids.retain(|(id, _)| *id != identity);
        if let Some(v) = value {
            s.buvids.push((identity, v.clone()));
        }
        Ok(())
    }
}

struct MemoryHistory {
    state: Arc<Mutex<MemoryState>>,
}

impl CommentHistory for MemoryHistory {
    fn record_sent_comment(&self, account: NonZeroU64, entry: &SentComment) -> HistoryResult<()> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sent_comments
            .entry(account)
            .or_default()
            .push(entry.link.clone());
        Ok(())
    }

    fn sent_comment_links(&self, account: NonZeroU64) -> HistoryResult<Vec<String>> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sent_comments
            .get(&account)
            .cloned()
            .unwrap_or_default())
    }

    fn blocked_authors(&self) -> HistoryResult<Vec<BlockedAuthor>> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .blocked_authors
            .iter()
            .map(|(&uid, name)| BlockedAuthor::new(uid, name.clone()))
            .collect())
    }

    fn block_author(&self, uid: NonZeroU64, name: &str) -> HistoryResult<()> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .blocked_authors
            .insert(uid, name.to_owned());
        Ok(())
    }

    fn import_blocked_authors(&self, uids: &BTreeSet<NonZeroU64>) -> HistoryResult<usize> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut added = 0;
        for &uid in uids {
            if let std::collections::hash_map::Entry::Vacant(entry) = s.blocked_authors.entry(uid) {
                entry.insert(String::new());
                added += 1;
            }
        }
        Ok(added)
    }

    fn unblock_author(&self, uid: NonZeroU64) -> HistoryResult<()> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .blocked_authors
            .remove(&uid);
        Ok(())
    }

    fn unblock_authors(&self, uids: &BTreeSet<NonZeroU64>) -> HistoryResult<usize> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut removed = 0;
        for uid in uids {
            if s.blocked_authors.remove(uid).is_some() {
                removed += 1;
            }
        }
        Ok(removed)
    }
}

impl PlayerPreferences for MemoryHistory {
    fn player_options(&self) -> HistoryResult<PlayerOptions> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .player_options
            .clone())
    }

    fn set_player_options(&self, options: &PlayerOptions) -> HistoryResult<()> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .player_options = options.clone();
        Ok(())
    }
}

impl PlaybackHistory for MemoryHistory {
    fn save_review(
        &self,
        _identity: Identity,
        _bvid: &Bvid,
        _watch: LocalWatch,
    ) -> HistoryResult<()> {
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

    fn save_metadata(
        &self,
        _detail: &app_core::VideoDetail,
        _part: NonZeroU32,
    ) -> HistoryResult<()> {
        Ok(())
    }

    fn guest_history(
        &self,
        _keyword: &str,
        _before: Option<NonZeroU64>,
    ) -> HistoryResult<ListPage> {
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
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .playback_settings)
    }

    fn set_playback_settings(&self, settings: PlaybackSettings) -> HistoryResult<()> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .playback_settings = settings;
        Ok(())
    }

    fn resume(&self, identity: Identity, bvid: &Bvid) -> HistoryResult<Option<(i64, ResumePoint)>> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let point = match identity {
            Identity::Guest => s.resumes.get(bvid).copied(),
            Identity::Saved(uid) => s
                .account_resumes
                .get(&(uid, bvid.clone()))
                .and_then(|r| r.local)
                .and_then(LocalWatch::resume_point),
        };
        Ok(point.map(|p| (1, p)))
    }

    fn playback_activity(
        &self,
        _identity: Identity,
        _bvids: &[Bvid],
    ) -> HistoryResult<HashMap<Bvid, Vec<PlaybackActivity>>> {
        Ok(HashMap::new())
    }

    fn save_resume(&self, bvid: &Bvid, point: ResumePoint) -> HistoryResult<()> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .resumes
            .insert(bvid.clone(), point);
        Ok(())
    }

    fn save_guest_completion(
        &self,
        bvid: &Bvid,
        _cid: NonZeroU64,
        _part: NonZeroU32,
    ) -> HistoryResult<()> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .resumes
            .remove(bvid);
        Ok(())
    }

    fn clear_resume(&self, bvid: &Bvid, _cid: NonZeroU64) -> HistoryResult<()> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .resumes
            .remove(bvid);
        Ok(())
    }

    fn account_resume(&self, uid: NonZeroU64, bvid: &Bvid) -> HistoryResult<AccountResume> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .account_resumes
            .get(&(uid, bvid.clone()))
            .copied()
            .unwrap_or_default())
    }

    fn save_account_resume(
        &self,
        uid: NonZeroU64,
        bvid: &Bvid,
        watch: LocalWatch,
    ) -> HistoryResult<()> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .account_resumes
            .entry((uid, bvid.clone()))
            .or_default()
            .local = Some(watch);
        Ok(())
    }

    fn save_synced_resume(
        &self,
        uid: NonZeroU64,
        bvid: &Bvid,
        point: WatchPoint,
    ) -> HistoryResult<()> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .account_resumes
            .entry((uid, bvid.clone()))
            .or_default()
            .last_synced = Some(point);
        Ok(())
    }
}

fn copy_intervals(intervals: &WatchedIntervals) -> WatchedIntervals {
    let mut out = WatchedIntervals::default();
    for &range in intervals.as_slice() {
        out.insert(range);
    }
    out
}

impl WatchedHistory for MemoryHistory {
    fn watched_coverage(&self, key: &WatchedKey) -> HistoryResult<WatchedCoverage> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, rev, intervals)) = s.watched.iter().find(|(k, _, _)| k == key) {
            return Ok(WatchedCoverage {
                revision: WatchedRevision(*rev),
                intervals: copy_intervals(intervals),
            });
        }
        Ok(WatchedCoverage {
            revision: WatchedRevision(0),
            intervals: WatchedIntervals::default(),
        })
    }

    fn merge_watched_coverage(
        &self,
        key: &WatchedKey,
        revision: WatchedRevision,
        intervals: &WatchedIntervals,
    ) -> HistoryResult<WatchedSave> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = s.watched.iter_mut().find(|(k, _, _)| k == key) {
            existing.1 = revision.0.saturating_add(1);
            for &range in intervals.as_slice() {
                existing.2.insert(range);
            }
        } else {
            s.watched.push((
                key.clone(),
                revision.0.saturating_add(1),
                copy_intervals(intervals),
            ));
        }
        Ok(WatchedSave::Saved)
    }

    fn clear_watched_coverage(&self) -> HistoryResult<()> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .watched
            .clear();
        Ok(())
    }
}

impl SearchRecords for MemoryHistory {
    fn search_history(&self, limit: u32) -> HistoryResult<Vec<String>> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .search_history
            .iter()
            .take(limit as usize)
            .cloned()
            .collect())
    }

    fn record_search(&self, term: &str) -> HistoryResult<()> {
        let cleaned = term.trim();
        if cleaned.is_empty() {
            return Ok(());
        }
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.search_recording {
            s.search_history.retain(|old| old != cleaned);
            s.search_history.insert(0, cleaned.to_owned());
        }
        Ok(())
    }

    fn remove_search(&self, term: &str) -> HistoryResult<()> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .search_history
            .retain(|old| old != term);
        Ok(())
    }

    fn clear_search_history(&self) -> HistoryResult<()> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .search_history
            .clear();
        Ok(())
    }

    fn search_recording_enabled(&self) -> HistoryResult<bool> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .search_recording)
    }

    fn set_search_recording_enabled(&self, enabled: bool) -> HistoryResult<()> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .search_recording = enabled;
        Ok(())
    }

    fn search_hint_visible(&self, hint: SearchHint) -> HistoryResult<bool> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .search_hints
            .get(&hint)
            .copied()
            .unwrap_or(true))
    }

    fn set_search_hint_visible(&self, hint: SearchHint, visible: bool) -> HistoryResult<()> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .search_hints
            .insert(hint, visible);
        Ok(())
    }

    fn search_blocked_users(&self) -> HistoryResult<Vec<NonZeroU64>> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .search_blocked
            .iter()
            .copied()
            .collect())
    }

    fn set_search_user_blocked(&self, uid: NonZeroU64, blocked: bool) -> HistoryResult<()> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if blocked {
            s.search_blocked.insert(uid);
        } else {
            s.search_blocked.remove(&uid);
        }
        Ok(())
    }
}

impl MessageHistory for MemoryHistory {
    fn deleted_messages(
        &self,
        account: NonZeroU64,
        conversation: ConversationId,
    ) -> HistoryResult<HashSet<NonZeroU64>> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .deleted_messages
            .get(&(account, conversation))
            .cloned()
            .unwrap_or_default())
    }

    fn delete_message(
        &self,
        account: NonZeroU64,
        conversation: ConversationId,
        key: NonZeroU64,
    ) -> HistoryResult<()> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .deleted_messages
            .entry((account, conversation))
            .or_default()
            .insert(key);
        Ok(())
    }
}

impl History for MemoryHistory {}

struct NoopBackup;

impl BackupTransfer for NoopBackup {
    fn check(&self, prefs: &WebDavPrefs) -> Result<(), String> {
        prefs.directory_url().map(|_| ())
    }

    fn upload(&self, prefs: &WebDavPrefs, _bytes: &[u8]) -> Result<(), String> {
        prefs.directory_url().map(|_| ())
    }

    fn download(&self, _prefs: &WebDavPrefs) -> Result<Vec<u8>, String> {
        Err("暂无备份".into())
    }
}

#[derive(Default)]
struct EmptyQueue {
    entries: Vec<Entry>,
}

impl QueueStore for EmptyQueue {
    fn entries(&self) -> &[Entry] {
        &self.entries
    }

    fn enqueue(
        &mut self,
        _episodes: Vec<app_core::download::Episode>,
        _options: OfflineOptions,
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

    fn progress(&mut self, _key: &OfflineKey, _progress: OfflineProgress) {}

    fn refresh_progress(&mut self, _key: &OfflineKey) {}

    fn finish_removal(&mut self, _key: &OfflineKey) -> Result<(), String> {
        Ok(())
    }
}

struct NoopOffline;

impl OfflineFiles for NoopOffline {
    fn open_queue(&self) -> Result<Box<dyn QueueStore>, String> {
        Ok(Box::new(EmptyQueue::default()))
    }

    fn default_path(&self) -> Result<PathBuf, String> {
        Ok(PathBuf::from("/memory"))
    }

    fn prepare_directory(&self, path: &Path) -> io::Result<PathBuf> {
        Ok(path.to_path_buf())
    }

    fn cover(&self, _entry: &Entry) -> Option<PathBuf> {
        None
    }

    fn metadata(&self, _entry: &Entry) -> io::Result<Metadata> {
        Ok(Metadata::default())
    }

    fn media(&self, _entry: &Entry) -> io::Result<LocalMedia> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "in-memory"))
    }

    fn danmaku(&self, _entry: &Entry) -> io::Result<Vec<u8>> {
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
        _cancelled: &AtomicBool,
        _report: &mut dyn FnMut(OfflineProgress),
    ) -> Result<u64, String> {
        Err("in-memory".into())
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

pub fn in_memory_replay_application() -> Application {
    let prefs = NetworkPrefs::default();
    let cache = Arc::new(MemoryCache::default());
    Application::new(
        adapter::offline_replay(&prefs, cache, adapter::MediaBudget::Compact),
        MemoryRepositories::new(),
        NoopBackup,
        NoopOffline,
    )
}
