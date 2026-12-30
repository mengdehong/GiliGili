use std::{
    collections::{BTreeSet, HashMap, HashSet},
    io,
    num::{NonZeroU32, NonZeroU64},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use app_core::{
    Repositories,
    accounts::{
        Account, AccountReader, Accounts, Buvid, Identity, LoginAssignment, LoginOutcome, LoginRequest,
        Purpose, Session,
    },
    backup::{BackupTransfer, WebDavPrefs},
    download::OfflineDownloads,
    history::{
        AccountResume, BlockedAuthor, CommentHistory, History, HistoryResult, LocalWatch,
        MessageHistory, PlaybackActivity, PlaybackHistory, PlaybackSettings, PlayerPreferences,
        ResumePoint, SearchHint, SearchRecords, SeasonEntry, SentComment, WatchPoint, WatchProgress,
        WatchedCoverage, WatchedHistory, WatchedKey, WatchedRevision, WatchedSave,
    },
    links::{Bvid, LinkTarget, VideoId, VideoLink},
    list::{HistoryCategory, HistoryKey, ListItem, ListKey, ListPage, Progress},
    messages::ConversationId,
    offline::{
        DownloadBandwidth, Entry, FetchContext, Key as OfflineKey, MediaAvailability, Metadata,
        OfflineFiles, Options as OfflineOptions, Progress as OfflineProgress, QueueStore, RefreshChange,
        UpdateKind,
    },
    pgc_browse::PgcWatch,
    snapshots::{
        SnapshotLookup, SnapshotPolicy, SnapshotScope, SnapshotStats, SnapshotStore, SnapshotWrite,
    },
    timeline::WatchedIntervals,
};
use media_core::{playback::PlayerOptions, source::LocalMedia};

use crate::fixtures::{DemoState, RemoteHistoryEntry, now_unix_secs, now_utc, utc_at};

#[derive(Clone)]
pub(crate) struct DemoRepositories {
    pub state: Arc<Mutex<DemoState>>,
}

impl Repositories for DemoRepositories {
    fn accounts(&self) -> Result<Box<dyn Accounts>, String> {
        Ok(Box::new(DemoAccounts { state: self.state.clone() }))
    }

    fn history(&self) -> Result<Box<dyn History>, String> {
        Ok(Box::new(DemoHistory { state: self.state.clone() }))
    }
}

struct DemoAccounts {
    state: Arc<Mutex<DemoState>>,
}

impl DemoAccounts {
    fn with_state<T>(&self, f: impl FnOnce(&mut DemoState) -> Result<T, String>) -> Result<T, String> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard)
    }
}

impl AccountReader for DemoAccounts {
    fn selected(&self, purpose: Purpose) -> Result<Identity, String> {
        self.with_state(|s| Ok(s.selected_identities.get(&purpose).copied().unwrap_or(Identity::Guest)))
    }

    fn session(&self, mid: NonZeroU64) -> Result<Option<Session>, String> {
        self.with_state(|s| Ok(s.saved_accounts.iter().find(|sess| sess.account().mid == mid).cloned()))
    }

    fn buvid(&self, identity: Identity) -> Result<Option<Buvid>, String> {
        self.with_state(|s| Ok(s.buvids.iter().find_map(|(id, b)| (*id == identity).then(|| b.clone()))))
    }
}

impl Accounts for DemoAccounts {
    fn accounts(&self) -> Result<Vec<Account>, String> {
        self.with_state(|s| Ok(s.saved_accounts.iter().map(|sess| sess.account().clone()).collect()))
    }

    fn assign(&self, purposes: &[Purpose], identity: Identity) -> Result<(), String> {
        self.with_state(|s| {
            if let Identity::Saved(uid) = identity
                && !s.saved_accounts.iter().any(|sess| sess.account().mid == uid)
            {
                return Err(String::from("所选账号未在本机保存。"));
            }
            for &purpose in purposes {
                s.selected_identities.insert(purpose, identity);
            }
            Ok(())
        })
    }

    fn preview_login(&self, request: LoginRequest) -> Result<LoginAssignment, String> {
        let first = self.with_state(|s| Ok(s.saved_accounts.is_empty()))?;
        request.assignment(self, || Ok(first))
    }

    fn login(&self, request: LoginRequest, session: &Session) -> Result<LoginOutcome, String> {
        request.validate_session(self, session)?;
        let assignment = self.preview_login(request)?;
        self.with_state(|s| {
            let mid = session.account().mid;
            if let Some(existing) = s.saved_accounts.iter_mut().find(|item| item.account().mid == mid) {
                *existing = session.clone();
            } else {
                s.saved_accounts.push(session.clone());
            }
            let saved_id = Identity::Saved(mid);
            if !s.buvids.iter().any(|(id, _)| *id == saved_id)
                && let Some(guest_buvid) = s
                    .buvids
                    .iter()
                    .find_map(|(id, b)| (*id == Identity::Guest).then(|| b.clone()))
            {
                s.buvids.push((saved_id, guest_buvid));
            }
            match assignment {
                LoginAssignment::Preserve => {}
                LoginAssignment::All => {
                    for purpose in Purpose::ALL {
                        s.selected_identities.insert(purpose, saved_id);
                    }
                }
                LoginAssignment::GuestPurpose(purpose) => {
                    s.selected_identities.insert(purpose, saved_id);
                }
            }
            Ok(LoginOutcome {
                bound_guest_history: assignment.binds_guest_history(),
            })
        })
    }

    fn forget(&self, mid: NonZeroU64) -> Result<bool, String> {
        self.with_state(|s| {
            let before = s.saved_accounts.len();
            s.saved_accounts.retain(|sess| sess.account().mid != mid);
            let removed = s.saved_accounts.len() < before;
            if removed {
                let fallback = s
                    .saved_accounts
                    .first()
                    .map(|sess| Identity::Saved(sess.account().mid))
                    .unwrap_or(Identity::Guest);
                for identity in s.selected_identities.values_mut() {
                    if *identity == Identity::Saved(mid) {
                        *identity = fallback;
                    }
                }
            }
            Ok(removed)
        })
    }

    fn forget_session(&self, session: &Session) -> Result<bool, String> {
        self.forget(session.account().mid)
    }

    fn initialize_guest(&self, _previous: Option<&Buvid>, next: &Buvid) -> Result<bool, String> {
        self.set_buvid(Identity::Guest, Some(next)).map(|()| true)
    }

    fn set_buvid(&self, identity: Identity, value: Option<&Buvid>) -> Result<(), String> {
        self.with_state(|s| {
            s.buvids.retain(|(id, _)| *id != identity);
            if let Some(v) = value {
                s.buvids.push((identity, v.clone()));
            }
            Ok(())
        })
    }
}

struct DemoHistory {
    state: Arc<Mutex<DemoState>>,
}

impl DemoHistory {
    fn with_state<T>(&self, f: impl FnOnce(&mut DemoState) -> HistoryResult<T>) -> HistoryResult<T> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard)
    }
}

impl CommentHistory for DemoHistory {
    fn record_sent_comment(&self, account: NonZeroU64, entry: &SentComment) -> HistoryResult<()> {
        self.with_state(|s| {
            s.sent_comments.entry(account).or_default().push(entry.link.clone());
            Ok(())
        })
    }

    fn sent_comment_links(&self, account: NonZeroU64) -> HistoryResult<Vec<String>> {
        self.with_state(|s| Ok(s.sent_comments.get(&account).cloned().unwrap_or_default()))
    }

    fn blocked_authors(&self) -> HistoryResult<Vec<BlockedAuthor>> {
        self.with_state(|s| {
            Ok(s.blocked_authors
                .iter()
                .map(|(&uid, name)| BlockedAuthor::new(uid, name.clone()))
                .collect())
        })
    }

    fn block_author(&self, uid: NonZeroU64, name: &str) -> HistoryResult<()> {
        self.with_state(|s| {
            let label = if name.trim().is_empty() {
                s.creators.get(&uid).map(|c| c.name.clone()).unwrap_or_default()
            } else {
                name.trim().to_owned()
            };
            s.blocked_authors.insert(uid, label);
            Ok(())
        })
    }

    fn import_blocked_authors(&self, uids: &BTreeSet<NonZeroU64>) -> HistoryResult<usize> {
        self.with_state(|s| {
            let mut added = 0;
            for &uid in uids {
                if !s.blocked_authors.contains_key(&uid) {
                    let name = s.creators.get(&uid).map(|c| c.name.clone()).unwrap_or_default();
                    s.blocked_authors.insert(uid, name);
                    added += 1;
                }
            }
            Ok(added)
        })
    }

    fn unblock_author(&self, uid: NonZeroU64) -> HistoryResult<()> {
        self.with_state(|s| {
            s.blocked_authors.remove(&uid);
            Ok(())
        })
    }

    fn unblock_authors(&self, uids: &BTreeSet<NonZeroU64>) -> HistoryResult<usize> {
        self.with_state(|s| {
            let mut removed = 0;
            for uid in uids {
                if s.blocked_authors.remove(uid).is_some() {
                    removed += 1;
                }
            }
            Ok(removed)
        })
    }
}

impl PlayerPreferences for DemoHistory {
    fn player_options(&self) -> HistoryResult<PlayerOptions> {
        self.with_state(|s| Ok(s.player_options.clone()))
    }

    fn set_player_options(&self, options: &PlayerOptions) -> HistoryResult<()> {
        self.with_state(|s| {
            s.player_options = options.clone();
            Ok(())
        })
    }
}

fn identity_tag(identity: Identity) -> (bool, u64) {
    match identity {
        Identity::Guest => (false, 0),
        Identity::Saved(uid) => (true, uid.get()),
    }
}

pub(crate) fn build_history_list_page(s: &DemoState, keyword: &str) -> ListPage {
    let kw = keyword.trim().to_lowercase();
    let mut items = Vec::new();
    for entry in &s.remote_history {
        let Some(video) = s.find_video_by_bvid(&entry.bvid) else {
            continue;
        };
        if !kw.is_empty()
            && !video.title.to_lowercase().contains(&kw)
            && !video.owner_name.to_lowercase().contains(&kw)
            && !video.bvid.as_str().to_lowercase().contains(&kw)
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
                part: Some(entry.part),
                start: None,
            })),
            key: Some(ListKey::History(HistoryKey {
                business: String::from("archive"),
                kid: entry.aid,
            })),
            progress: Some(entry.progress),
            duration: Some(Duration::from_secs(video.total_duration_secs())),
            viewed_at: Some(utc_at(i64::try_from(entry.viewed_at).unwrap_or(1_767_000_000))),
            is_live: None,
            queueable: true,
        });
    }
    ListPage {
        items,
        next: None,
        categories: Some(vec![
            HistoryCategory {
                kind: String::from("archive"),
                name: String::from("视频"),
            },
            HistoryCategory {
                kind: String::from("pgc"),
                name: String::from("番剧"),
            },
        ]),
    }
}

impl PlaybackHistory for DemoHistory {
    fn save_review(&self, identity: Identity, bvid: &Bvid, watch: LocalWatch) -> HistoryResult<()> {
        self.with_state(|s| {
            let (saved, uid) = identity_tag(identity);
            let recency = i64::try_from(now_unix_secs()).unwrap_or(1_767_000_000);
            s.review_watches.insert(
                (saved, uid, bvid.clone()),
                (watch.point.cid, watch.part, watch.point.progress, recency),
            );
            if let Some(video) = s.find_video_by_bvid(bvid) {
                let aid = video.aid;
                let progress = match watch.point.progress {
                    WatchProgress::At(pos) => Progress::Elapsed(pos),
                    WatchProgress::Completed => Progress::Completed,
                };
                s.remote_history.retain(|e| e.bvid != *bvid);
                s.remote_history.insert(
                    0,
                    RemoteHistoryEntry {
                        bvid: bvid.clone(),
                        aid,
                        cid: watch.point.cid,
                        part: watch.part,
                        viewed_at: now_unix_secs(),
                        progress,
                        season_id: None,
                        episode_id: None,
                    },
                );
            }
            Ok(())
        })
    }

    fn save_season_entry(&self, bvid: &Bvid, cid: NonZeroU64, entry: SeasonEntry) -> HistoryResult<()> {
        self.with_state(|s| {
            s.season_entries.insert((bvid.clone(), cid), entry);
            Ok(())
        })
    }

    fn season_activity(
        &self,
        _identity: Identity,
        seasons: &[NonZeroU64],
    ) -> HistoryResult<Vec<(PgcWatch, NonZeroU32)>> {
        self.with_state(|s| {
            let mut out = Vec::new();
            for entry in s.season_entries.values() {
                if seasons.contains(&entry.season) {
                    out.push((
                        PgcWatch {
                            season: entry.season,
                            episode: entry.episode,
                            number: Some(entry.number),
                            viewed_at: now_utc(),
                            progress: Some(Progress::Elapsed(Duration::from_secs(6))),
                            duration: Some(Duration::from_secs(24)),
                        },
                        entry.total,
                    ));
                }
            }
            Ok(out)
        })
    }

    fn season_ids_for_bvids(&self, bvids: &[Bvid]) -> HistoryResult<HashMap<Bvid, NonZeroU64>> {
        self.with_state(|s| {
            let mut out = HashMap::new();
            for ((bvid, _), entry) in &s.season_entries {
                if bvids.contains(bvid) {
                    out.insert(bvid.clone(), entry.season);
                }
            }
            Ok(out)
        })
    }

    fn save_metadata(&self, _detail: &app_core::VideoDetail, _part: NonZeroU32) -> HistoryResult<()> {
        Ok(())
    }

    fn guest_history(&self, keyword: &str, _before: Option<NonZeroU64>) -> HistoryResult<ListPage> {
        self.with_state(|s| Ok(build_history_list_page(s, keyword)))
    }

    fn delete_guest_history(&self, keys: Option<&[HistoryKey]>) -> HistoryResult<()> {
        self.with_state(|s| {
            match keys {
                Some(keys) => {
                    s.remote_history.retain(|e| !keys.iter().any(|k| k.kid == e.aid));
                }
                None => s.remote_history.clear(),
            }
            Ok(())
        })
    }

    fn local_history(
        &self,
        _identity: Identity,
        keyword: &str,
        _before: Option<NonZeroU64>,
    ) -> HistoryResult<ListPage> {
        self.with_state(|s| Ok(build_history_list_page(s, keyword)))
    }

    fn delete_local_history(
        &self,
        _identity: Identity,
        keys: Option<&[HistoryKey]>,
    ) -> HistoryResult<()> {
        self.delete_guest_history(keys)
    }

    fn playback_settings(&self) -> HistoryResult<PlaybackSettings> {
        self.with_state(|s| Ok(s.playback_settings))
    }

    fn set_playback_settings(&self, settings: PlaybackSettings) -> HistoryResult<()> {
        self.with_state(|s| {
            s.playback_settings = settings;
            Ok(())
        })
    }

    fn resume(&self, identity: Identity, bvid: &Bvid) -> HistoryResult<Option<(i64, ResumePoint)>> {
        self.with_state(|s| {
            let recency = i64::try_from(now_unix_secs()).unwrap_or(1_767_000_000);
            if let Identity::Saved(uid) = identity
                && let Some((Some((cid, part, WatchProgress::At(position))), _)) =
                    s.account_resumes.get(&(uid, bvid.clone()))
                && !position.is_zero()
            {
                return Ok(Some((recency, ResumePoint { cid: *cid, part: *part, position: *position })));
            }
            Ok(s.local_resumes.get(bvid).copied().map(|pt| (recency, pt)))
        })
    }

    fn playback_activity(
        &self,
        identity: Identity,
        bvids: &[Bvid],
    ) -> HistoryResult<HashMap<Bvid, Vec<PlaybackActivity>>> {
        self.with_state(|s| {
            let (saved, uid) = identity_tag(identity);
            let mut out = HashMap::new();
            for bvid in bvids {
                let mut list = Vec::new();
                if let Some(&(cid, part, progress, recency)) =
                    s.review_watches.get(&(saved, uid, bvid.clone()))
                {
                    list.push(PlaybackActivity {
                        review: true,
                        part,
                        cid: Some(cid),
                        recency,
                        watched_at: Some(utc_at(recency)),
                        progress,
                    });
                } else if let Some(entry) = s.remote_history.iter().find(|e| &e.bvid == bvid) {
                    let progress = match entry.progress {
                        Progress::Completed => WatchProgress::Completed,
                        Progress::Elapsed(d) => WatchProgress::At(d),
                    };
                    let recency = i64::try_from(entry.viewed_at).unwrap_or(1_767_000_000);
                    list.push(PlaybackActivity {
                        review: false,
                        part: entry.part,
                        cid: Some(entry.cid),
                        recency,
                        watched_at: Some(utc_at(recency)),
                        progress,
                    });
                }
                if !list.is_empty() {
                    out.insert(bvid.clone(), list);
                }
            }
            Ok(out)
        })
    }

    fn save_resume(&self, bvid: &Bvid, point: ResumePoint) -> HistoryResult<()> {
        self.with_state(|s| {
            s.local_resumes.insert(bvid.clone(), point);
            Ok(())
        })
    }

    fn save_guest_completion(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        part: NonZeroU32,
    ) -> HistoryResult<()> {
        self.with_state(|s| {
            s.local_resumes.remove(bvid);
            let recency = i64::try_from(now_unix_secs()).unwrap_or(1_767_000_000);
            s.review_watches
                .insert((false, 0, bvid.clone()), (cid, part, WatchProgress::Completed, recency));
            Ok(())
        })
    }

    fn clear_resume(&self, bvid: &Bvid, _cid: NonZeroU64) -> HistoryResult<()> {
        self.with_state(|s| {
            s.local_resumes.remove(bvid);
            Ok(())
        })
    }

    fn account_resume(&self, uid: NonZeroU64, bvid: &Bvid) -> HistoryResult<AccountResume> {
        self.with_state(|s| {
            let Some((local, synced)) = s.account_resumes.get(&(uid, bvid.clone())) else {
                return Ok(AccountResume::default());
            };
            Ok(AccountResume {
                local: local.map(|(cid, part, progress)| LocalWatch {
                    point: WatchPoint { cid, progress },
                    part,
                }),
                last_synced: *synced,
            })
        })
    }

    fn save_account_resume(&self, uid: NonZeroU64, bvid: &Bvid, watch: LocalWatch) -> HistoryResult<()> {
        self.with_state(|s| {
            let slot = s.account_resumes.entry((uid, bvid.clone())).or_default();
            slot.0 = Some((watch.point.cid, watch.part, watch.point.progress));
            if let WatchProgress::At(position) = watch.point.progress
                && !position.is_zero()
            {
                s.local_resumes.insert(
                    bvid.clone(),
                    ResumePoint { cid: watch.point.cid, part: watch.part, position },
                );
            } else {
                s.local_resumes.remove(bvid);
            }
            Ok(())
        })
    }

    fn save_synced_resume(&self, uid: NonZeroU64, bvid: &Bvid, point: WatchPoint) -> HistoryResult<()> {
        self.with_state(|s| {
            let slot = s.account_resumes.entry((uid, bvid.clone())).or_default();
            slot.1 = Some(point);
            Ok(())
        })
    }
}

impl WatchedHistory for DemoHistory {
    fn watched_coverage(&self, key: &WatchedKey) -> HistoryResult<WatchedCoverage> {
        self.with_state(|s| {
            if let Some((_, rev, ranges)) = s.watched_coverages.iter().find(|(k, _, _)| k == key) {
                let mut intervals = WatchedIntervals::default();
                for &range in ranges {
                    intervals.insert(range);
                }
                return Ok(WatchedCoverage { revision: WatchedRevision(*rev), intervals });
            }
            Ok(WatchedCoverage {
                revision: WatchedRevision(0),
                intervals: WatchedIntervals::default(),
            })
        })
    }

    fn merge_watched_coverage(
        &self,
        key: &WatchedKey,
        revision: WatchedRevision,
        intervals: &WatchedIntervals,
    ) -> HistoryResult<WatchedSave> {
        self.with_state(|s| {
            if let Some(existing) = s.watched_coverages.iter_mut().find(|(k, _, _)| k == key) {
                let mut merged = WatchedIntervals::default();
                for &r in &existing.2 {
                    merged.insert(r);
                }
                for &r in intervals.as_slice() {
                    merged.insert(r);
                }
                existing.1 = revision.0.saturating_add(1);
                existing.2 = merged.as_slice().to_vec();
            } else {
                s.watched_coverages.push((
                    key.clone(),
                    revision.0.saturating_add(1),
                    intervals.as_slice().to_vec(),
                ));
            }
            Ok(WatchedSave::Saved)
        })
    }

    fn clear_watched_coverage(&self) -> HistoryResult<()> {
        self.with_state(|s| {
            s.watched_coverages.clear();
            Ok(())
        })
    }
}

impl SearchRecords for DemoHistory {
    fn search_history(&self, limit: u32) -> HistoryResult<Vec<String>> {
        self.with_state(|s| {
            Ok(s.search_history
                .iter()
                .take(usize::try_from(limit).unwrap_or(20))
                .cloned()
                .collect())
        })
    }

    fn record_search(&self, term: &str) -> HistoryResult<()> {
        let cleaned = term.trim();
        if cleaned.is_empty() {
            return Ok(());
        }
        self.with_state(|s| {
            if !s.search_recording {
                return Ok(());
            }
            s.search_history.retain(|item| item != cleaned);
            s.search_history.insert(0, cleaned.to_owned());
            s.search_history.truncate(50);
            Ok(())
        })
    }

    fn remove_search(&self, term: &str) -> HistoryResult<()> {
        self.with_state(|s| {
            s.search_history.retain(|item| item != term);
            Ok(())
        })
    }

    fn clear_search_history(&self) -> HistoryResult<()> {
        self.with_state(|s| {
            s.search_history.clear();
            Ok(())
        })
    }

    fn search_recording_enabled(&self) -> HistoryResult<bool> {
        self.with_state(|s| Ok(s.search_recording))
    }

    fn set_search_recording_enabled(&self, enabled: bool) -> HistoryResult<()> {
        self.with_state(|s| {
            s.search_recording = enabled;
            Ok(())
        })
    }

    fn search_hint_visible(&self, hint: SearchHint) -> HistoryResult<bool> {
        self.with_state(|s| Ok(s.search_hints_visible.get(&hint).copied().unwrap_or(true)))
    }

    fn set_search_hint_visible(&self, hint: SearchHint, visible: bool) -> HistoryResult<()> {
        self.with_state(|s| {
            s.search_hints_visible.insert(hint, visible);
            Ok(())
        })
    }

    fn search_blocked_users(&self) -> HistoryResult<Vec<NonZeroU64>> {
        self.with_state(|s| {
            let mut list: Vec<NonZeroU64> = s.search_blocked_uids.iter().copied().collect();
            list.sort_unstable();
            Ok(list)
        })
    }

    fn set_search_user_blocked(&self, uid: NonZeroU64, blocked: bool) -> HistoryResult<()> {
        self.with_state(|s| {
            if blocked {
                s.search_blocked_uids.insert(uid);
            } else {
                s.search_blocked_uids.remove(&uid);
            }
            Ok(())
        })
    }
}

impl MessageHistory for DemoHistory {
    fn deleted_messages(
        &self,
        account: NonZeroU64,
        conversation: ConversationId,
    ) -> HistoryResult<HashSet<NonZeroU64>> {
        self.with_state(|s| {
            Ok(s.deleted_messages
                .get(&(account, conversation))
                .cloned()
                .unwrap_or_default())
        })
    }

    fn delete_message(
        &self,
        account: NonZeroU64,
        conversation: ConversationId,
        key: NonZeroU64,
    ) -> HistoryResult<()> {
        self.with_state(|s| {
            s.deleted_messages
                .entry((account, conversation))
                .or_default()
                .insert(key);
            Ok(())
        })
    }
}

impl History for DemoHistory {}

#[derive(Default)]
pub(crate) struct DemoBackup {
    payload: Mutex<Option<Vec<u8>>>,
}

impl BackupTransfer for DemoBackup {
    fn check(&self, prefs: &WebDavPrefs) -> Result<(), String> {
        prefs.directory_url().map(|_| ())
    }

    fn upload(&self, prefs: &WebDavPrefs, bytes: &[u8]) -> Result<(), String> {
        prefs.directory_url()?;
        *self.payload.lock().unwrap_or_else(|e| e.into_inner()) = Some(bytes.to_vec());
        Ok(())
    }

    fn download(&self, prefs: &WebDavPrefs) -> Result<Vec<u8>, String> {
        prefs.directory_url()?;
        self.payload
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| String::from("当前演示会话尚未上传云端备份。"))
    }
}

#[derive(Default)]
struct DemoQueueStore {
    entries: Vec<Entry>,
}

impl QueueStore for DemoQueueStore {
    fn entries(&self) -> &[Entry] {
        &self.entries
    }

    fn enqueue(
        &mut self,
        episodes: Vec<app_core::download::Episode>,
        options: OfflineOptions,
        account: Identity,
        root: &Path,
    ) -> Result<usize, String> {
        let mut added = 0;
        for ep in episodes {
            let key = options.kind().key(&ep);
            if !self.entries.iter().any(|e| e.has_key(&key)) {
                self.entries.push(Entry::new(ep, options, account, root.to_path_buf()));
                added += 1;
            }
        }
        Ok(added)
    }

    fn replace(&mut self, entry: Entry) -> Result<(), String> {
        let key = entry.key();
        if let Some(slot) = self.entries.iter_mut().find(|e| e.has_key(&key)) {
            *slot = entry;
        } else {
            self.entries.push(entry);
        }
        Ok(())
    }

    fn update_entries(&mut self, change: fn(&Entry) -> Option<Entry>) -> Result<(), String> {
        for slot in &mut self.entries {
            if let Some(updated) = change(slot) {
                *slot = updated;
            }
        }
        Ok(())
    }

    fn progress(&mut self, key: &OfflineKey, progress: OfflineProgress) {
        if let Some(slot) = self.entries.iter_mut().find(|e| e.has_key(key)) {
            slot.progress = progress;
        }
    }

    fn refresh_progress(&mut self, _key: &OfflineKey) {}

    fn finish_removal(&mut self, key: &OfflineKey) -> Result<(), String> {
        self.entries.retain(|e| !e.has_key(key));
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct DemoOfflineFiles;

impl OfflineFiles for DemoOfflineFiles {
    fn open_queue(&self) -> Result<Box<dyn QueueStore>, String> {
        Ok(Box::new(DemoQueueStore::default()))
    }

    fn default_path(&self) -> Result<PathBuf, String> {
        Ok(PathBuf::from("/demo-offline"))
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
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "浏览器离线演示不支持本地文件系统缓存",
        ))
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
        Err(String::from("浏览器离线演示模式不写入本地磁盘"))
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

struct SnapshotRecord {
    schema_version: u32,
    bytes: Vec<u8>,
}

pub(crate) struct MemorySnapshots {
    entries: Mutex<HashMap<(SnapshotScope, String), SnapshotRecord>>,
    enabled: AtomicBool,
    revision: AtomicU64,
}

impl Default for MemorySnapshots {
    fn default() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            enabled: AtomicBool::new(true),
            revision: AtomicU64::new(1),
        }
    }
}

impl SnapshotStore for MemorySnapshots {
    fn read(
        &self,
        scope: SnapshotScope,
        key: &str,
        schema_version: u32,
        _policy: SnapshotPolicy,
    ) -> SnapshotLookup<Vec<u8>> {
        if !self.enabled.load(Ordering::Relaxed) {
            return SnapshotLookup::Miss;
        }
        let guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        match guard.get(&(scope, key.to_owned())) {
            Some(rec) if rec.schema_version == schema_version => {
                SnapshotLookup::Fresh(rec.bytes.clone())
            }
            _ => SnapshotLookup::Miss,
        }
    }

    fn write(
        &self,
        scope: SnapshotScope,
        key: &str,
        schema_version: u32,
        bytes: &[u8],
        _max_stale: Duration,
    ) -> SnapshotWrite {
        if !self.enabled.load(Ordering::Relaxed) {
            return SnapshotWrite::Skipped;
        }
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let map_key = (scope, key.to_owned());
        if let Some(existing) = guard.get(&map_key)
            && existing.schema_version == schema_version
            && existing.bytes == bytes
        {
            return SnapshotWrite::Unchanged;
        }
        guard.insert(map_key, SnapshotRecord { schema_version, bytes: bytes.to_vec() });
        SnapshotWrite::Updated
    }

    fn remove_entry(&self, scope: SnapshotScope, key: &str) {
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(&(scope, key.to_owned()));
    }

    fn remove_account(&self, uid: NonZeroU64) {
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|(scope, _), _| *scope != SnapshotScope::Account(uid));
    }

    fn clear(&self) {
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        guard.clear();
        self.revision.fetch_add(1, Ordering::Relaxed);
    }

    fn stats(&self) -> SnapshotStats {
        let guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let bytes = guard.values().map(|r| u64::try_from(r.bytes.len()).unwrap_or(0)).sum();
        SnapshotStats {
            bytes,
            entries: u64::try_from(guard.len()).unwrap_or(0),
        }
    }

    fn set_persist_enabled(&self, enabled: bool) {
        let prev = self.enabled.swap(enabled, Ordering::Relaxed);
        if prev != enabled {
            self.revision.fetch_add(1, Ordering::Relaxed);
            if !enabled {
                self.entries.lock().unwrap_or_else(|e| e.into_inner()).clear();
            }
        }
    }

    fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }
}
