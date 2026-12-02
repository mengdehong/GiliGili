use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use giligili::{
    bilibili::{
        Api,
        download::{Episode, Group},
    },
    offline::{self, Entry, Key, Options, Progress, Queue, State, UpdateKind},
};
use gpui_kit::{App, AppContext, Context, Entity, EventEmitter, Global, Task};

use crate::{account_view::playback_account, data_dir};

struct GlobalDownloads(Entity<Downloads>);

impl Global for GlobalDownloads {}

pub fn init(root: Result<PathBuf, String>, cx: &mut App) {
    let entity = cx.new(|cx| Downloads::open(root, cx));
    cx.set_global(GlobalDownloads(entity));
}

pub fn global(cx: &App) -> Entity<Downloads> {
    cx.global::<GlobalDownloads>().0.clone()
}

pub fn default_path() -> Result<PathBuf, String> {
    data_dir().map(|directory| directory.join("offline"))
}

struct Running {
    key: Key,
    stop: Arc<AtomicBool>,
    _task: Task<()>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

enum TransferEvent {
    Progress(Progress),
    Finished(Result<u64, String>),
}

pub struct Refreshed {
    pub key: Key,
    pub kind: UpdateKind,
}

pub struct Downloads {
    root: Result<PathBuf, String>,
    queue: Result<Queue, String>,
    running: Option<Running>,
    next: Option<Key>,
    refresh: Option<Task<()>>,
    pub notice: Option<String>,
}

impl EventEmitter<Refreshed> for Downloads {}

impl Downloads {
    fn open(root: Result<PathBuf, String>, cx: &mut Context<Self>) -> Self {
        let mut downloads = Self {
            root,
            queue: data_dir().and_then(|path| Queue::open(&path)),
            running: None,
            next: None,
            refresh: None,
            notice: None,
        };
        downloads.start_next(cx);
        downloads
    }

    pub fn root(&self) -> Result<&PathBuf, &str> {
        self.root.as_ref().map_err(String::as_str)
    }

    pub fn set_root(&mut self, root: Result<PathBuf, String>, cx: &mut Context<Self>) {
        self.root = root;
        cx.notify();
    }

    pub fn entries(&self) -> Result<&[Entry], &str> {
        self.queue
            .as_ref()
            .map(Queue::entries)
            .map_err(String::as_str)
    }

    pub fn get(&self, key: &Key) -> Option<&Entry> {
        self.queue.as_ref().ok()?.get(key)
    }

    pub fn enqueue(
        &mut self,
        episodes: Vec<Episode>,
        options: Options,
        cx: &mut Context<Self>,
    ) -> Result<usize, String> {
        let root = self.root.as_ref().map_err(String::clone)?;
        let queue = self.queue.as_mut().map_err(|error| error.clone())?;
        let added = queue.enqueue(episodes, options, root)?;
        self.start_next(cx);
        cx.notify();
        Ok(added)
    }

    pub fn activate(&mut self, key: &Key, cx: &mut Context<Self>) {
        let Ok(queue) = &mut self.queue else { return };
        let Some(entry) = queue.get(key) else { return };
        let state = match entry.state {
            State::Downloading => State::Paused,
            State::Queued | State::Paused | State::Failed(_) => State::Queued,
            State::Complete | State::Removing | State::DeleteFailed(_) => return,
        };
        if let Err(error) = queue.edit(key, |entry| entry.state = state.clone()) {
            self.notice = Some(error);
        } else if state == State::Paused {
            if let Some(running) = &self.running
                && running.key == *key
            {
                running.stop.store(true, Ordering::Relaxed);
            }
        } else {
            self.next = Some(key.clone());
        }
        self.start_next(cx);
        cx.notify();
    }

    pub fn remove(&mut self, keys: Vec<Key>, cx: &mut Context<Self>) {
        if self.refresh.is_some() {
            return;
        }
        let Ok(queue) = &mut self.queue else { return };
        for key in keys {
            let result = queue
                .edit(&key, |entry| entry.state = State::Removing)
                .and_then(|()| {
                    if let Some(running) = &self.running
                        && running.key == key
                    {
                        running.stop.store(true, Ordering::Relaxed);
                        Ok(())
                    } else {
                        queue.finish_removal(&key)
                    }
                });
            if let Err(error) = result {
                self.notice = Some(error);
            }
        }
        self.start_next(cx);
        cx.notify();
    }

    pub fn save_position(
        &mut self,
        key: &Key,
        position_ms: u64,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let queue = self.queue.as_mut().map_err(|error| error.clone())?;
        if queue
            .get(key)
            .is_some_and(|entry| entry.state == State::Complete && entry.position_ms != position_ms)
        {
            queue.edit(key, |entry| entry.position_ms = position_ms)?;
            cx.notify();
        }
        Ok(())
    }

    fn start_next(&mut self, cx: &mut Context<Self>) {
        if self.running.is_some() {
            return;
        }
        let Ok(queue) = &mut self.queue else { return };
        let next = self.next.take();
        let Some(entry) = next
            .as_ref()
            .and_then(|key| queue.get(key))
            .filter(|entry| entry.state == State::Queued)
            .or_else(|| {
                queue
                    .entries()
                    .iter()
                    .find(|entry| entry.state == State::Queued)
            })
            .cloned()
        else {
            return;
        };
        let key = entry.key();
        if let Err(error) = queue.edit(&key, |entry| entry.state = State::Downloading) {
            self.notice = Some(error);
            return;
        }
        let (sender, receiver) = async_channel::unbounded();
        let stop = Arc::new(AtomicBool::new(false));
        let cancelled = stop.clone();
        let api = cx.global::<Api>().clone();
        cx.background_executor()
            .spawn(async move {
                let result = playback_account()
                    .map_err(|error| error.to_string())
                    .and_then(|account| {
                        offline::download(
                            &api,
                            &entry,
                            account.cookie.as_ref(),
                            &cancelled,
                            |progress| {
                                let _ = sender.try_send(TransferEvent::Progress(progress));
                            },
                        )
                    });
                let _ = sender.try_send(TransferEvent::Finished(result));
            })
            .detach();
        let task_key = key.clone();
        let task = cx.spawn(async move |this, cx| {
            while let Ok(event) = receiver.recv().await {
                let finished = matches!(event, TransferEvent::Finished(_));
                if this
                    .update(cx, |view, cx| view.transfer_event(&task_key, event, cx))
                    .is_err()
                    || finished
                {
                    break;
                }
            }
        });
        self.running = Some(Running {
            key,
            stop,
            _task: task,
        });
    }

    fn transfer_event(&mut self, key: &Key, event: TransferEvent, cx: &mut Context<Self>) {
        let Ok(queue) = &mut self.queue else { return };
        match event {
            TransferEvent::Progress(progress) => queue.progress(key, progress),
            TransferEvent::Finished(result) => {
                self.running.take();
                queue.refresh_progress(key);
                let operation = if matches!(
                    queue.get(key).map(|entry| &entry.state),
                    Some(State::Removing)
                ) {
                    queue.finish_removal(key)
                } else {
                    queue.edit(key, |entry| match result {
                        Ok(duration) => {
                            entry.episode.duration_ms = duration;
                            entry.state = State::Complete;
                        }
                        Err(message) if entry.state == State::Downloading => {
                            entry.state = State::Failed(message)
                        }
                        Err(_) => {}
                    })
                };
                if let Err(error) = operation {
                    self.notice = Some(error);
                }
                self.start_next(cx);
            }
        }
        cx.notify();
    }

    pub fn refreshing(&self) -> bool {
        self.refresh.is_some()
    }

    pub fn refresh(&mut self, keys: &[Key], kinds: &[UpdateKind], cx: &mut Context<Self>) {
        if self.refreshing() {
            return;
        }
        let items = keys
            .iter()
            .filter_map(|key| self.get(key))
            .filter(|entry| entry.state == State::Complete)
            .cloned()
            .collect::<Vec<_>>();
        if items.is_empty() {
            return;
        }
        let kinds = kinds.to_vec();
        let api = cx.global::<Api>().clone();
        let total = items.len() * kinds.len();
        self.notice = Some(format!("正在更新缓存资料 · 0 / {total}"));
        self.refresh = Some(cx.spawn(async move |this, cx| {
            let (sender, receiver) = async_channel::unbounded();
            cx.background_executor()
                .spawn(async move {
                    let account = playback_account().map_err(|error| error.to_string());
                    for entry in items {
                        for kind in &kinds {
                            let result = account.as_ref().map_err(|error| error.clone()).and_then(
                                |account| {
                                    offline::update(&api, &entry, *kind, account.cookie.as_ref())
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
            let mut first = None;
            while let Ok((key, kind, result)) = receiver.recv().await {
                done += 1;
                if this
                    .update(cx, |view, cx| {
                        if let Err(error) = view.finish_refresh(&key, kind, result, cx) {
                            failed += 1;
                            first.get_or_insert_with(|| format!("{}：{error}", kind.label()));
                        }
                        view.notice = Some(format!("正在更新缓存资料 · {done} / {total}"));
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let _ = this.update(cx, |view, cx| {
                view.refresh.take();
                view.notice = Some(match first {
                    Some(error) => format!("已更新 {} 项，{failed} 项失败。{error}", done - failed),
                    None => format!("已更新 {done} 项缓存资料。"),
                });
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn finish_refresh(
        &mut self,
        key: &Key,
        kind: UpdateKind,
        result: Result<Option<Option<Group>>, String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if let Some(group) = result? {
            let queue = self.queue.as_mut().map_err(|error| error.clone())?;
            queue.edit(key, |entry| entry.episode.group = group)?;
        }
        cx.emit(Refreshed {
            key: key.clone(),
            kind,
        });
        Ok(())
    }
}
