use std::{collections::BTreeMap, path::PathBuf};

use app_core::{
    download::Episode,
    offline::{
        Entry, FetchContext, Key, MediaAvailability, Options, QueueStore, RefreshChange, Scheduler,
        State, TransferEvent, UpdateKind,
    },
};
use gpui_kit::{App, AppContext, Context, Entity, EventEmitter, Global, Task};

use crate::CurrentSettings;

struct GlobalDownloads(Entity<Downloads>);

impl Global for GlobalDownloads {}

pub fn init(root: Result<PathBuf, String>, cx: &mut App) {
    let entity = cx.new(|cx| Downloads::open(root, cx));
    cx.set_global(GlobalDownloads(entity));
}

pub fn global(cx: &App) -> Entity<Downloads> {
    cx.global::<GlobalDownloads>().0.clone()
}

pub fn cache_path(path: Option<&PathBuf>, cx: &App) -> Result<PathBuf, String> {
    path.cloned()
        .map_or_else(|| crate::application(cx).offline().default_path(), Ok)
}

pub struct Refreshed {
    pub key: Key,
    pub kind: UpdateKind,
}

pub(crate) enum RefreshRequest<'a> {
    CachePage {
        keys: &'a [Key],
        kinds: &'a [UpdateKind],
    },
    PlayerDanmaku(&'a Key),
}

#[derive(PartialEq)]
enum RefreshSource {
    CachePage,
    Player(Key),
}

struct Refresh {
    source: RefreshSource,
    notice: String,
    task: Option<Task<()>>,
}

enum Queue {
    Opening {
        _task: Task<()>,
        check_media: bool,
    },
    Ready(Box<dyn QueueStore>),
    Failed(String),
}

impl Queue {
    const OPENING: &str = "正在打开离线缓存…";

    fn as_mut(&mut self) -> Result<&mut dyn QueueStore, &str> {
        match self {
            Self::Opening { .. } => Err(Self::OPENING),
            Self::Ready(queue) => Ok(queue.as_mut()),
            Self::Failed(error) => Err(error),
        }
    }
}

pub struct Downloads {
    root: Result<PathBuf, String>,
    queue: Queue,
    scheduler: Scheduler,
    transfer: Option<Task<()>>,
    refresh: Option<Refresh>,
    media: BTreeMap<Key, MediaAvailability>,
    media_check: Option<Task<()>>,
    pub notice: Option<String>,
}

impl EventEmitter<Refreshed> for Downloads {}

impl Downloads {
    fn open(root: Result<PathBuf, String>, cx: &mut Context<Self>) -> Self {
        let api = crate::application(cx);
        let open = cx
            .background_executor()
            .spawn(async move { api.offline().open_queue() });
        let task = cx.spawn(async move |this, cx| {
            let result = open.await;
            let _ = this.update(cx, |downloads, cx| {
                let check_media = matches!(
                    downloads.queue,
                    Queue::Opening {
                        check_media: true,
                        ..
                    }
                );
                downloads.queue = match result {
                    Ok(queue) => Queue::Ready(queue),
                    Err(error) => Queue::Failed(error),
                };
                downloads.start_next(cx);
                if check_media {
                    downloads.check_pending_media(cx);
                }
                cx.notify();
            });
        });
        Self {
            root,
            queue: Queue::Opening {
                _task: task,
                check_media: false,
            },
            scheduler: Scheduler::default(),
            transfer: None,
            refresh: None,
            media: BTreeMap::new(),
            media_check: None,
            notice: None,
        }
    }

    pub fn root(&self) -> Result<&PathBuf, &str> {
        self.root.as_ref().map_err(String::as_str)
    }

    pub fn set_root(&mut self, root: Result<PathBuf, String>, cx: &mut Context<Self>) {
        self.root = root;
        cx.notify();
    }

    pub fn entries(&self) -> Result<&[Entry], &str> {
        match &self.queue {
            Queue::Opening { .. } => Err(Queue::OPENING),
            Queue::Ready(queue) => Ok(queue.entries()),
            Queue::Failed(error) => Err(error),
        }
    }

    pub fn opening(&self) -> bool {
        matches!(self.queue, Queue::Opening { .. })
    }

    pub fn get(&self, key: &Key) -> Option<&Entry> {
        let Queue::Ready(queue) = &self.queue else {
            return None;
        };
        queue.get(key)
    }

    pub fn media_availability(&self, key: &Key) -> Option<MediaAvailability> {
        self.media.get(key).copied()
    }

    pub fn checking_media(&self) -> bool {
        self.media_check.is_some()
    }

    pub fn check_media(&mut self, cx: &mut Context<Self>) {
        if let Queue::Opening { check_media, .. } = &mut self.queue {
            *check_media = true;
            return;
        }
        self.media_check.take();
        self.media.clear();
        self.check_pending_media(cx);
        cx.notify();
    }

    fn check_pending_media(&mut self, cx: &mut Context<Self>) {
        if self.checking_media() {
            return;
        }
        let Ok(entries) = self.entries() else {
            return;
        };
        let pending = entries
            .iter()
            .filter(|entry| {
                entry.state == State::Complete && !self.media.contains_key(&entry.key())
            })
            .cloned()
            .collect::<Vec<_>>();
        if pending.is_empty() {
            return;
        }
        let api = crate::application(cx);
        let local = crate::local_data(cx);
        self.media_check = Some(cx.spawn(async move |this, cx| {
            let results = cx
                .background_executor()
                .spawn(async move {
                    pending
                        .iter()
                        .map(|entry| {
                            let key = entry.key();
                            let status = api.offline().media_availability(entry);
                            if let MediaAvailability::ReadError(error) = status {
                                local.record_error(
                                    "无法检查缓存文件",
                                    &format!(
                                        "{} / {}：{error}",
                                        key.bvid.as_str(),
                                        key.storage_id()
                                    ),
                                );
                            }
                            (key, status)
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |downloads, cx| {
                downloads.media_check.take();
                downloads.media.extend(results);
                downloads.check_pending_media(cx);
                cx.notify();
            });
        }));
    }

    pub fn enqueue(
        &mut self,
        episodes: Vec<Episode>,
        options: Options,
        cx: &mut Context<Self>,
    ) -> Result<usize, String> {
        let root = self.root.as_ref().map_err(String::clone)?;
        let queue = self.queue.as_mut().map_err(str::to_owned)?;
        let added = queue.enqueue(episodes, options, root)?;
        self.start_next(cx);
        cx.notify();
        Ok(added)
    }

    pub fn activate(&mut self, key: &Key, cx: &mut Context<Self>) {
        let Ok(queue) = self.queue.as_mut() else {
            return;
        };
        match self.scheduler.activate(queue, key) {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => self.notice = Some(error),
        }
        self.start_next(cx);
        cx.notify();
    }

    pub fn remove(&mut self, keys: Vec<Key>, cx: &mut Context<Self>) {
        if self.refresh.is_some() {
            return;
        }
        let Ok(queue) = self.queue.as_mut() else {
            return;
        };
        let mut removed_complete = false;
        for key in keys {
            removed_complete |= queue
                .get(&key)
                .is_some_and(|entry| entry.state == State::Complete);
            self.media.remove(&key);
            if let Err(error) = self.scheduler.remove(queue, &key) {
                self.notice = Some(error);
            }
        }
        if removed_complete {
            self.media_check.take();
            self.check_pending_media(cx);
        }
        self.start_next(cx);
        cx.notify();
    }

    pub fn retry_cached(&mut self, key: &Key, cx: &mut Context<Self>) {
        if self.refreshing() || self.media_availability(key) != Some(MediaAvailability::Incomplete)
        {
            return;
        }
        let Ok(queue) = self.queue.as_mut() else {
            return;
        };
        match self.scheduler.retry_cached(queue, key) {
            Ok(true) => {
                self.media.remove(key);
                self.start_next(cx);
            }
            Ok(false) => return,
            Err(error) => self.notice = Some(error),
        }
        cx.notify();
    }

    pub fn save_position(
        &mut self,
        key: &Key,
        position_ms: u64,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let queue = self.queue.as_mut().map_err(str::to_owned)?;
        if Scheduler::save_position(queue, key, position_ms)? {
            cx.notify();
        }
        Ok(())
    }

    fn start_next(&mut self, cx: &mut Context<Self>) {
        let Ok(queue) = self.queue.as_mut() else {
            return;
        };
        let (entry, cancelled) = match self.scheduler.start(queue) {
            Ok(Some(job)) => job,
            Ok(None) => return,
            Err(error) => {
                self.notice = Some(error);
                return;
            }
        };
        let key = entry.key();
        let (sender, receiver) = async_channel::unbounded();
        let api = crate::application(cx);
        let sponsor_server = cx.global::<CurrentSettings>().0.segments.configured_server();
        cx.background_executor()
            .spawn(async move {
                let result = api
                    .playback_account()
                    .map_err(|error| error.to_string())
                    .and_then(|account| {
                        api.download_offline(
                            &entry,
                            FetchContext {
                                cookie: account.cookie.as_ref(),
                                sponsor_server: sponsor_server.as_ref(),
                            },
                            &cancelled,
                            |progress| {
                                let _ = sender.try_send(TransferEvent::Progress(progress));
                            },
                        )
                    });
                let _ = sender.try_send(TransferEvent::Finished(result));
            })
            .detach();
        let task = cx.spawn(async move |this, cx| {
            while let Ok(event) = receiver.recv().await {
                let finished = matches!(event, TransferEvent::Finished(_));
                if this
                    .update(cx, |view, cx| view.transfer_event(&key, event, cx))
                    .is_err()
                    || finished
                {
                    break;
                }
            }
        });
        self.transfer = Some(task);
    }

    fn transfer_event(&mut self, key: &Key, event: TransferEvent, cx: &mut Context<Self>) {
        let Ok(queue) = self.queue.as_mut() else {
            return;
        };
        let finished = matches!(event, TransferEvent::Finished(_));
        if finished {
            self.transfer.take();
        }
        if let Err(error) = self.scheduler.transfer_event(queue, key, event) {
            self.notice = Some(error);
        }
        if finished {
            if queue
                .get(key)
                .is_some_and(|entry| entry.state == State::Complete)
            {
                self.check_pending_media(cx);
            }
            self.start_next(cx);
        }
        cx.notify();
    }

    pub fn refreshing(&self) -> bool {
        self.refresh
            .as_ref()
            .is_some_and(|refresh| refresh.task.is_some())
    }

    pub(crate) fn cache_refresh_notice(&self) -> Option<&str> {
        self.refresh
            .as_ref()
            .filter(|refresh| refresh.source == RefreshSource::CachePage)
            .map(|refresh| refresh.notice.as_str())
    }

    pub(crate) fn player_refresh_notice(&self, key: &Key) -> Option<&str> {
        self.refresh
            .as_ref()
            .filter(
                |refresh| matches!(&refresh.source, RefreshSource::Player(source) if source == key),
            )
            .map(|refresh| refresh.notice.as_str())
    }

    pub(crate) fn refresh(&mut self, request: RefreshRequest<'_>, cx: &mut Context<Self>) {
        if self.refreshing() {
            return;
        }
        let Queue::Ready(queue) = &self.queue else {
            return;
        };
        let (source, keys, kinds) = match request {
            RefreshRequest::CachePage { keys, kinds } => (RefreshSource::CachePage, keys, kinds),
            RefreshRequest::PlayerDanmaku(key) => (
                RefreshSource::Player(key.clone()),
                std::slice::from_ref(key),
                &[UpdateKind::Danmaku][..],
            ),
        };
        let items = Scheduler::refresh_entries(queue.as_ref(), keys);
        if items.is_empty() {
            return;
        }
        let kinds = kinds.to_vec();
        let api = crate::application(cx);
        let sponsor_server = cx.global::<CurrentSettings>().0.segments.configured_server();
        let total = items.len() * kinds.len();
        let task = cx.spawn(async move |this, cx| {
            let (sender, receiver) = async_channel::unbounded();
            cx.background_executor()
                .spawn(async move {
                    let account = api.playback_account().map_err(|error| error.to_string());
                    for entry in items {
                        for kind in &kinds {
                            let result = account.as_ref().map_err(|error| error.clone()).and_then(
                                |account| {
                                    api.refresh_offline(
                                        &entry,
                                        *kind,
                                        FetchContext {
                                            cookie: account.cookie.as_ref(),
                                            sponsor_server: sponsor_server.as_ref(),
                                        },
                                    )
                                },
                            );
                            if sender.try_send((entry.key(), *kind, result)).is_err() {
                                return;
                            }
                        }
                    }
                })
                .detach();
            let mut done = 0;
            let mut failed = 0;
            while let Ok((key, kind, result)) = receiver.recv().await {
                done += 1;
                if this
                    .update(cx, |view, cx| {
                        if view.finish_refresh(&key, kind, result, cx).is_err() {
                            failed += 1;
                            eprintln!(
                                "更新缓存资料失败：{}，{}，{}",
                                key.bvid,
                                key.cid,
                                kind.label()
                            );
                        }
                        if let Some(refresh) = &mut view.refresh {
                            refresh.notice = format!("正在更新缓存资料 · {done} / {total}");
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let _ = this.update(cx, |view, cx| {
                if let Some(refresh) = &mut view.refresh {
                    refresh.task = None;
                    refresh.notice = match failed {
                        0 => format!("已更新 {done} 项缓存资料"),
                        failed if failed == done => "缓存资料更新失败".into(),
                        failed => format!("已更新 {} 项，{failed} 项失败", done - failed),
                    };
                }
                cx.notify();
            });
        });
        self.refresh = Some(Refresh {
            source,
            notice: format!("正在更新缓存资料 · 0 / {total}"),
            task: Some(task),
        });
        cx.notify();
    }

    fn finish_refresh(
        &mut self,
        key: &Key,
        kind: UpdateKind,
        result: Result<RefreshChange, String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let queue = self.queue.as_mut().map_err(str::to_owned)?;
        Scheduler::record_refresh(queue, key, result?)?;
        cx.emit(Refreshed {
            key: key.clone(),
            kind,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use app_core::{links::Bvid, offline::Kind};

    use super::*;

    #[test]
    fn refresh_feedback_stays_with_its_origin() {
        let mut downloads = Downloads {
            root: Ok(PathBuf::new()),
            queue: Queue::Failed(String::new()),
            scheduler: Scheduler::default(),
            transfer: None,
            refresh: None,
            media: BTreeMap::new(),
            media_check: None,
            notice: None,
        };
        let first = Key {
            bvid: Bvid::parse("BV1xx411c7mD").unwrap(),
            cid: NonZeroU64::MIN,
            kind: Kind::Video,
        };
        let second = Key {
            cid: NonZeroU64::new(2).unwrap(),
            ..first.clone()
        };

        downloads.refresh = Some(Refresh {
            source: RefreshSource::CachePage,
            notice: "批量更新失败".into(),
            task: None,
        });
        assert_eq!(downloads.cache_refresh_notice(), Some("批量更新失败"));
        assert_eq!(downloads.player_refresh_notice(&first), None);

        downloads.refresh = Some(Refresh {
            source: RefreshSource::Player(first.clone()),
            notice: "弹幕更新失败".into(),
            task: None,
        });
        assert_eq!(downloads.player_refresh_notice(&first), Some("弹幕更新失败"));
        assert_eq!(downloads.player_refresh_notice(&second), None);
        assert_eq!(downloads.cache_refresh_notice(), None);
        assert!(!downloads.refreshing());
    }
}
