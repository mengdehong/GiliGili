use std::{
    num::{NonZeroU32, NonZeroU64},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::Duration,
};

use app_core::{
    Application, RequestError, VideoDetail,
    accounts::{AccountReader, AccountScope, AccountSelection, Identity, Purpose},
    history::{LocalWatch, PlaybackRecord, ResumePoint, WatchPoint, WatchProgress},
    list::{HistoryKey, HistoryKeys, ListPage},
};

struct Privacy {
    epoch: AtomicU64,
    remember: AtomicBool,
}
static PRIVACY: Privacy = Privacy {
    epoch: AtomicU64::new(0),
    remember: AtomicBool::new(true),
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recording {
    epoch: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session {
    pub identity: Identity,
    pub recording: Recording,
}

impl Privacy {
    fn capture(&self, remember: bool) -> Option<Recording> {
        (remember && self.remember.load(Ordering::Acquire)).then(|| Recording {
            epoch: self.epoch.load(Ordering::Acquire),
        })
    }
    fn current(&self, recording: Recording) -> bool {
        self.remember.load(Ordering::Acquire)
            && self.epoch.load(Ordering::Acquire) == recording.epoch
    }
    fn remember(&self, remember: bool) {
        if self.remember.swap(remember, Ordering::AcqRel) != remember {
            self.epoch.fetch_add(1, Ordering::AcqRel);
        }
    }
}

impl Recording {
    pub fn is_current(self) -> bool {
        PRIVACY.current(self)
    }
    pub fn check(self) -> Result<(), RequestError> {
        if self.is_current() {
            Ok(())
        } else {
            Err(RequestError::Unavailable(
                "记录策略或账号已变更，此播放会话不再保存进度。".into(),
            ))
        }
    }
}

pub fn recording(remember: bool) -> Option<Recording> {
    PRIVACY.capture(remember)
}
pub fn invalidate() {
    PRIVACY.epoch.fetch_add(1, Ordering::AcqRel);
}
pub(crate) fn set_remember(remember: bool) {
    PRIVACY.remember(remember);
}

fn storage_error(_: impl std::fmt::Display) -> RequestError {
    RequestError::Retryable("无法访问本机观看记录，请重试。".into())
}

fn selected(accounts: &dyn AccountReader) -> Result<Identity, RequestError> {
    let selection = AccountSelection::read(accounts, Purpose::History, AccountScope::SavedOnly)
        .map_err(storage_error)?;
    let identity = selection.identity;
    let (session, _) = selection
        .require_saved("观看记录账号已从本机移除。")
        .map_err(|_| RequestError::SignIn("观看记录账号已从本机移除，请重新选择。".into()))?;
    if let Identity::Saved(uid) = identity
        && session.is_none_or(|session| session.account().mid != uid)
    {
        return Err(RequestError::SignIn("观看记录账号的会话不可用。".into()));
    }
    Ok(identity)
}

pub fn identity(app: &Application) -> Result<Identity, RequestError> {
    selected(app.accounts().map_err(storage_error)?.as_ref())
}

fn require_identity(accounts: &dyn AccountReader, expected: Identity) -> Result<(), RequestError> {
    if accounts.selected(Purpose::History).map_err(storage_error)? != expected {
        return Err(RequestError::Unavailable(
            "观看记录账号已切换，请重新打开视频或历史页面。".into(),
        ));
    }
    Ok(())
}

pub fn page(
    app: &Application,
    keyword: &str,
    before: Option<NonZeroU64>,
) -> Result<(Identity, ListPage), RequestError> {
    let accounts = app.accounts().map_err(storage_error)?;
    let identity = selected(accounts.as_ref())?;
    let page = app
        .history()
        .map_err(storage_error)?
        .local_history(identity, keyword, before)
        .map_err(storage_error)?;
    require_identity(accounts.as_ref(), identity)?;
    Ok((identity, page))
}

pub fn prepare(
    app: &Application,
    video: &VideoDetail,
    remember: bool,
) -> Result<(Option<Session>, Option<ResumePoint>), RequestError> {
    // A story's branch CID and variables cannot be reconstructed from an
    // ordinary part resume point. Keep this bookmark in the navigation stack.
    let Some(recording) = recording(remember && !video.interactive) else {
        return Ok((None, None));
    };
    let accounts = app.accounts().map_err(storage_error)?;
    let identity = selected(accounts.as_ref())?;
    recording.check()?;
    let point = app
        .history()
        .map_err(storage_error)?
        .resume(identity, &video.bvid)
        .map_err(storage_error)?
        .map(|(_, point)| point)
        .filter(|point| {
            video
                .parts
                .iter()
                .any(|part| part.number == point.part && part.cid == point.cid)
        });
    require_identity(accounts.as_ref(), identity)?;
    recording.check()?;
    Ok((
        Some(Session {
            identity,
            recording,
        }),
        point,
    ))
}

pub fn save_progress(
    app: &Application,
    expected: Session,
    detail: &crate::catalog::Detail,
    part: NonZeroU32,
    position: Duration,
    completed: bool,
    review: bool,
) -> Result<(), RequestError> {
    expected.recording.check()?;
    let accounts = app.accounts().map_err(storage_error)?;
    require_identity(accounts.as_ref(), expected.identity)?;
    if let Identity::Saved(uid) = expected.identity
        && !accounts
            .accounts()
            .map_err(storage_error)?
            .iter()
            .any(|account| account.mid == uid)
    {
        return Err(RequestError::SignIn("观看记录账号已从本机移除。".into()));
    }
    let video = &detail.video;
    let selected = video.part(Some(part)).map_err(RequestError::Unavailable)?;
    let season = detail
        .series()
        .and_then(|series| series.info.entry(series.selected))
        .map(|entry| (selected.cid, entry));
    let progress = if completed {
        WatchProgress::Completed
    } else {
        WatchProgress::At(position)
    };
    let record = if review {
        PlaybackRecord::Review {
            identity: expected.identity,
            watch: LocalWatch {
                part,
                point: WatchPoint {
                    cid: selected.cid,
                    progress,
                },
            },
        }
    } else {
        match expected.identity {
            Identity::Guest if completed => PlaybackRecord::GuestCompletion {
                cid: selected.cid,
                part,
            },
            Identity::Guest => PlaybackRecord::GuestResume(ResumePoint {
                cid: selected.cid,
                part,
                position,
            }),
            Identity::Saved(uid) => PlaybackRecord::AccountResume {
                uid,
                watch: LocalWatch {
                    part,
                    point: WatchPoint {
                        cid: selected.cid,
                        progress,
                    },
                },
            },
        }
    };
    expected.recording.check()?;
    require_identity(accounts.as_ref(), expected.identity)?;
    app.with_history(|history| {
        history.save_progress(&video.bvid, Some((video, part)), season, record)
    })
    .map_err(storage_error)
}

#[cfg(test)]
fn save(
    history: &dyn app_core::history::PlaybackHistory,
    identity: Identity,
    bvid: &app_core::links::Bvid,
    point: ResumePoint,
    completed: bool,
) -> Result<(), RequestError> {
    match identity {
        Identity::Guest if completed => history.save_guest_completion(bvid, point.cid, point.part),
        Identity::Guest => history.save_resume(bvid, point),
        Identity::Saved(uid) => history.save_account_resume(
            uid,
            bvid,
            LocalWatch {
                point: WatchPoint {
                    cid: point.cid,
                    progress: if completed {
                        WatchProgress::Completed
                    } else {
                        WatchProgress::At(point.position)
                    },
                },
                part: point.part,
            },
        ),
    }
    .map_err(storage_error)
}

pub fn delete(
    app: &Application,
    expected: Identity,
    keys: Option<&[HistoryKey]>,
) -> Result<(), RequestError> {
    let accounts = app.accounts().map_err(storage_error)?;
    require_identity(accounts.as_ref(), expected)?;
    let history = app.history().map_err(storage_error)?;
    require_identity(accounts.as_ref(), expected)?;
    history
        .delete_local_history(expected, keys)
        .map_err(storage_error)?;
    invalidate();
    Ok(())
}

fn cloud_account(
    app: &Application,
    expected: Option<NonZeroU64>,
) -> Result<
    (
        NonZeroU64,
        app_core::accounts::PlaybackAccount,
        Option<String>,
    ),
    RequestError,
> {
    let accounts = app
        .accounts()
        .map_err(|_| RequestError::Retryable("无法读取观看记录账号。".into()))?;
    let selection =
        AccountSelection::read(accounts.as_ref(), Purpose::History, AccountScope::SavedOnly)
            .map_err(|_| RequestError::Retryable("无法读取观看记录账号。".into()))?;
    let Identity::Saved(uid) = selection.identity else {
        return Err(RequestError::SignIn("请先登录观看记录账号。".into()));
    };
    if expected.is_some_and(|want| want != uid) {
        return Err(RequestError::Unavailable(
            "观看记录账号已切换，请刷新后重试。".into(),
        ));
    }
    let session = selection
        .session
        .filter(|s| s.account().mid == uid)
        .ok_or_else(|| RequestError::SignIn("观看记录账号的会话不可用。".into()))?;
    let csrf = session.csrf().map(str::to_owned);
    let source = app_core::accounts::PlaybackAccount::from_session(Some(session), selection.buvid);
    Ok((uid, source, csrf))
}

fn verify_cloud_account(app: &Application, uid: NonZeroU64) -> Result<(), RequestError> {
    let accounts = app
        .accounts()
        .map_err(|_| RequestError::Retryable("无法读取观看记录账号。".into()))?;
    require_identity(accounts.as_ref(), Identity::Saved(uid))
}

pub fn cloud_paused(app: &Application) -> Result<(NonZeroU64, bool), RequestError> {
    let (uid, source, _) = cloud_account(app, None)?;
    let cookie = source
        .cookie
        .as_ref()
        .ok_or_else(|| RequestError::SignIn("观看记录账号的会话不可用。".into()))?;
    let paused = app.library().history_paused(cookie)?;
    verify_cloud_account(app, uid)?;
    Ok((uid, paused))
}

pub fn set_cloud_paused(
    app: &Application,
    expected: NonZeroU64,
    paused: bool,
) -> Result<bool, RequestError> {
    let (uid, source, csrf) = cloud_account(app, Some(expected))?;
    let cookie = source
        .cookie
        .as_ref()
        .ok_or_else(|| RequestError::SignIn("观看记录账号的会话不可用。".into()))?;
    let csrf = csrf
        .as_deref()
        .ok_or_else(|| RequestError::Unavailable("当前登录缺少操作凭据，请重新登录。".into()))?;
    app.library().set_history_paused(cookie, csrf, paused)?;
    verify_cloud_account(app, uid)?;
    Ok(paused)
}

pub fn delete_cloud(
    app: &Application,
    expected: NonZeroU64,
    keys: &[HistoryKey],
) -> Result<(), RequestError> {
    if keys.is_empty() {
        return Err(RequestError::Unavailable(
            "请先选择要删除的观看记录。".into(),
        ));
    }
    let (uid, source, csrf) = cloud_account(app, Some(expected))?;
    let cookie = source
        .cookie
        .as_ref()
        .ok_or_else(|| RequestError::SignIn("观看记录账号的会话不可用。".into()))?;
    let csrf = csrf
        .as_deref()
        .ok_or_else(|| RequestError::Unavailable("当前登录缺少操作凭据，请重新登录。".into()))?;
    app.library().delete_history(cookie, csrf, keys)?;
    app.invalidate_history(uid);
    verify_cloud_account(app, uid)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeleteOutcome {
    Complete,
    CloudOnly,
}

pub fn delete_selected(
    app: &Application,
    expected: Identity,
    keys: &HistoryKeys,
) -> Result<DeleteOutcome, RequestError> {
    if keys.local.is_empty() && keys.cloud.is_empty() {
        return Err(RequestError::Unavailable(
            "请先选择要删除的观看记录。".into(),
        ));
    }
    if !keys.cloud.is_empty() {
        let Identity::Saved(uid) = expected else {
            return Err(RequestError::SignIn("请先登录观看记录账号。".into()));
        };
        delete_cloud(app, uid, &keys.cloud)?;
    }
    if !keys.local.is_empty()
        && let Err(error) = delete(app, expected, Some(&keys.local))
    {
        if keys.cloud.is_empty() {
            return Err(error);
        }
        log::warn!(
            "local history deletion after cloud removal: {}",
            error.diagnostic()
        );
        return Ok(DeleteOutcome::CloudOnly);
    }
    Ok(DeleteOutcome::Complete)
}

pub fn clear_cloud(app: &Application, expected: NonZeroU64) -> Result<(), RequestError> {
    let (uid, source, csrf) = cloud_account(app, Some(expected))?;
    let cookie = source
        .cookie
        .as_ref()
        .ok_or_else(|| RequestError::SignIn("观看记录账号的会话不可用。".into()))?;
    let csrf = csrf
        .as_deref()
        .ok_or_else(|| RequestError::Unavailable("当前登录缺少操作凭据，请重新登录。".into()))?;
    app.library().clear_history(cookie, csrf)?;
    app.invalidate_history(uid);
    verify_cloud_account(app, uid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::{
        accounts::{Account, Buvid, Cookies, LoginMethod, Session},
        history::PlaybackHistory,
        links::{Bvid, LinkTarget},
    };

    fn uid(value: u64) -> NonZeroU64 {
        NonZeroU64::new(value).unwrap()
    }
    fn point(part: u32, position: u64) -> ResumePoint {
        ResumePoint {
            cid: uid(100 + u64::from(part)),
            part: NonZeroU32::new(part).unwrap(),
            position: Duration::from_secs(position),
        }
    }

    #[test]
    fn saved_and_guest_history_keep_part_progress_and_delete_only_the_selected_identity() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.sqlite3");
        let store = storage::history::HistoryStore::open(&path).unwrap();
        let bvid = Bvid::parse("BV1B7411m7LV").unwrap();
        let alice = Identity::Saved(uid(1));
        let bob = Identity::Saved(uid(2));
        save(&store, Identity::Guest, &bvid, point(1, 10), false).unwrap();
        save(&store, alice, &bvid, point(2, 20), false).unwrap();
        save(&store, bob, &bvid, point(3, 30), false).unwrap();
        assert_eq!(store.resume(alice, &bvid).unwrap().unwrap().1, point(2, 20));
        save(&store, alice, &bvid, point(4, 40), true).unwrap();
        let page = store.local_history(alice, "", None).unwrap();
        assert_eq!(page.items.len(), 2);
        let filtered = store.local_history(alice, "Ｐ４", None).unwrap();
        assert_eq!(filtered.items.len(), 1);
        assert_eq!(filtered.items[0].target, page.items[0].target);
        assert!(
            store
                .local_history(bob, "P4", None)
                .unwrap()
                .items
                .is_empty()
        );
        let Some(LinkTarget::Video(link)) = &page.items[0].target else {
            panic!("video history target");
        };
        assert_eq!(link.part, Some(NonZeroU32::new(4).unwrap()));
        assert_eq!(link.start, Some(Duration::ZERO));
        let Some(LinkTarget::Video(link)) = &page.items[1].target else {
            panic!("video history target");
        };
        assert_eq!(link.part, Some(NonZeroU32::new(2).unwrap()));
        assert_eq!(link.start, Some(Duration::from_secs(20)));
        assert_eq!(
            store.resume(Identity::Guest, &bvid).unwrap().unwrap().1,
            point(1, 10)
        );
        assert_eq!(store.resume(bob, &bvid).unwrap().unwrap().1, point(3, 30));
        assert!(store.resume(alice, &bvid).unwrap().is_none());
        let keys = page
            .items
            .iter()
            .filter_map(|item| match item.key.clone() {
                Some(app_core::list::ListKey::History(key)) => Some(key),
                _ => None,
            })
            .collect::<Vec<_>>();
        store.delete_local_history(bob, Some(&keys)).unwrap();
        assert_eq!(store.local_history(bob, "", None).unwrap().items.len(), 1);
        store.delete_local_history(alice, Some(&keys)).unwrap();
        assert!(
            store
                .local_history(alice, "", None)
                .unwrap()
                .items
                .is_empty()
        );
        assert_eq!(store.local_history(bob, "", None).unwrap().items.len(), 1);
        assert_eq!(store.guest_history("", None).unwrap().items.len(), 1);
        drop(store);
        let store = storage::history::HistoryStore::open(&path).unwrap();
        assert!(
            store
                .local_history(alice, "", None)
                .unwrap()
                .items
                .is_empty()
        );
        assert_eq!(store.local_history(bob, "", None).unwrap().items.len(), 1);
        store.delete_local_history(bob, None).unwrap();
        assert!(store.local_history(bob, "", None).unwrap().items.is_empty());
        assert_eq!(store.guest_history("", None).unwrap().items.len(), 1);
    }

    struct Accounts {
        selected: Identity,
        session: Option<Session>,
        session_reads: std::cell::Cell<usize>,
    }
    impl AccountReader for Accounts {
        fn selected(&self, purpose: Purpose) -> Result<Identity, String> {
            assert_eq!(purpose, Purpose::History);
            Ok(self.selected)
        }
        fn session(&self, _: NonZeroU64) -> Result<Option<Session>, String> {
            self.session_reads.set(self.session_reads.get() + 1);
            Ok(self.session.clone())
        }
        fn buvid(&self, _: Identity) -> Result<Option<Buvid>, String> {
            Ok(None)
        }
    }

    #[test]
    fn captured_history_identity_rejects_account_switch_or_removal() {
        let identity = Identity::Saved(uid(1));
        let session = Session::new(
            Account {
                mid: uid(1),
                name: "test".into(),
                method: LoginMethod::Cookie,
            },
            Cookies::parse("SESSDATA=synthetic-test; bili_jct=test").unwrap(),
            None,
        );
        let mut accounts = Accounts {
            selected: identity,
            session: Some(session),
            session_reads: std::cell::Cell::new(0),
        };
        assert_eq!(selected(&accounts).unwrap(), identity);
        for _ in 0..3 {
            assert!(require_identity(&accounts, identity).is_ok());
        }
        assert_eq!(accounts.session_reads.get(), 1);
        accounts.selected = Identity::Guest;
        assert!(require_identity(&accounts, identity).is_err());
        accounts.selected = identity;
        accounts.session = None;
        assert!(selected(&accounts).is_err());
    }

    #[test]
    fn local_history_pages_stay_in_account_scope() {
        let dir = tempfile::tempdir().unwrap();
        let store =
            storage::history::HistoryStore::open(dir.path().join("history.sqlite3")).unwrap();
        let bvid = Bvid::parse("BV1B7411m7LV").unwrap();
        let alice = Identity::Saved(uid(1));
        for part in 1..=45 {
            save(&store, alice, &bvid, point(part, u64::from(part)), false).unwrap();
            save(&store, Identity::Guest, &bvid, point(part, 1), false).unwrap();
        }
        let first = store.local_history(alice, "", None).unwrap();
        assert_eq!(first.items.len(), 40);
        let Some(app_core::list::Cursor::Local(before)) = first.next else {
            panic!("local cursor");
        };
        let second = store.local_history(alice, "", Some(before)).unwrap();
        assert_eq!(second.items.len(), 5);
        assert!(second.next.is_none());
        assert!(
            store
                .local_history(alice, "missing title", None)
                .unwrap()
                .items
                .is_empty()
        );
    }
    #[test]
    fn recording_tokens_reject_account_aba_and_privacy_disable_then_enable() {
        let state = Privacy {
            epoch: AtomicU64::new(0),
            remember: AtomicBool::new(true),
        };
        assert!(state.capture(false).is_none());
        let before = state.capture(true).unwrap();
        assert!(state.current(before));
        state.epoch.fetch_add(1, Ordering::AcqRel);
        state.epoch.fetch_add(1, Ordering::AcqRel);
        assert!(!state.current(before));
        let current = state.capture(true).unwrap();
        state.remember(false);
        assert!(state.capture(true).is_none());
        assert!(!state.current(current));
        state.remember(true);
        assert!(!state.current(current));
        assert!(state.current(state.capture(true).unwrap()));
    }

    #[test]
    fn merged_history_rejects_empty_selection_and_guest_cloud_deletion() {
        let client = crate::catalog::engagement::test_client();
        let empty = futures_executor::block_on(
            client.write(move |app| delete_selected(app, Identity::Guest, &HistoryKeys::default())),
        );
        assert!(matches!(empty, Err(RequestError::Unavailable(_))));
        let mixed = HistoryKeys {
            local: vec![HistoryKey {
                business: "local".into(),
                kid: uid(1),
            }],
            cloud: vec![HistoryKey {
                business: "archive".into(),
                kid: uid(2),
            }],
        };
        let guest = futures_executor::block_on(
            client.write(move |app| delete_selected(app, Identity::Guest, &mixed)),
        );
        assert!(matches!(guest, Err(RequestError::SignIn(_))));
    }

    #[test]
    fn cloud_history_mutations_validate_empty_keys_and_require_saved_account() {
        let client = crate::catalog::engagement::test_client();
        let uid = uid(1);
        let key = HistoryKey {
            business: "archive".into(),
            kid: uid,
        };
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| delete_cloud(app, uid, &[]))),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| delete_cloud(app, uid, &[key]))),
            Err(RequestError::SignIn(_))
        ));
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| clear_cloud(app, uid))),
            Err(RequestError::SignIn(_))
        ));
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| set_cloud_paused(app, uid, true))),
            Err(RequestError::SignIn(_))
        ));
        assert!(matches!(
            futures_executor::block_on(
                client.read(app_core::network::Priority::Interactive, cloud_paused,)
            ),
            Err(RequestError::SignIn(_))
        ));
    }
}
