//! Isolate comment I/O from caption selection. Frame serialization runs
//! separately and can use the current caption track while a segment loads.
use nsh_client::overlay::{
    Comment, Display, OverlayEdits, OverlayLoader, SEEK_BACK_MS, Window, WindowRequest,
};
use nsh_client::subjects::Subjects;

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Timeline {
    Unavailable,
    Loading,
    Ready,
}

#[derive(Clone, Copy)]
pub(super) struct Layers {
    loader: Stored<Option<Arc<Mutex<OverlayLoader>>>>,
    comments: Stored<Option<Arc<Window>>>,
    rows: Signal<Arc<[Comment]>>,
    browsing: Signal<Option<Arc<[Comment]>>>,
    refreshing: Signal<bool>,
    edits: Stored<Arc<OverlayEdits>>,
    timeline: Signal<Timeline>,
    requested: Stored<Option<(u64, u64)>>,
    drawn: Stored<Option<(u64, u64)>>,
    read: Task,
    draw: Task,
    pub(super) data: Signal<Value>,
    pub(super) subjects: SubjectMask,
}

impl Layers {
    pub(super) fn new() -> Self {
        Self {
            loader: stored(None),
            comments: stored(None),
            rows: signal_with(Arc::default(), SignalEquals::Never),
            browsing: signal_with(None, SignalEquals::Never),
            refreshing: signal(false),
            edits: stored(Arc::default()),
            timeline: signal(Timeline::Loading),
            requested: stored(None),
            drawn: stored(None),
            read: Task::new(),
            draw: Task::new(),
            data: signal(Value::Null),
            subjects: SubjectMask::new(),
        }
    }

    pub(super) fn reset(self) {
        self.read.cancel();
        self.draw.cancel();
        self.subjects.clear();
        self.loader.replace(None);
        self.edits.replace(Arc::default());
        self.refreshing.set(false);
        self.comments.replace(None);
        self.browsing.set(None);
        self.rows.set(Arc::default());
        self.timeline.set(Timeline::Loading);
        self.requested.replace(None);
        self.drawn.replace(None);
        self.data.set(Value::Null);
    }
}

fn covers(range: Option<(u64, u64)>, position: u64) -> bool {
    range.is_some_and(|(a, b)| (a..b).contains(&position))
}

impl Player {
    pub(in crate::features) fn danmaku_enabled(self) -> bool {
        self.danmaku.with(Comments::enabled)
    }

    pub(in crate::features) fn danmaku_unavailable(self) -> bool {
        self.audio_only() || self.layers.timeline.get() == Timeline::Unavailable
    }

    pub(in crate::features) fn danmaku_loading(self) -> bool {
        self.layers.timeline.get() == Timeline::Loading
    }

    pub(in crate::features) fn browse_danmaku(self) {
        let layers = self.layers;
        if self.shell.tv {
            effect(move || {
                let rows = layers.rows.get();
                if !rows.is_empty() && layers.browsing.with_untracked(Option::is_none) {
                    layers.browsing.set(Some(rows));
                }
            });
        }
        cleanup(move || {
            layers.browsing.set(None);
        });
    }

    pub(in crate::features) fn hold_danmaku_rows(self, hold: bool) {
        let layers = self.layers;
        if !self.shell.tv && hold != layers.browsing.with_untracked(Option::is_some) {
            layers
                .browsing
                .set(hold.then(|| layers.rows.get_untracked()));
        }
    }

    pub(in crate::features) fn can_refresh_danmaku(self) -> bool {
        !self.shell.tv
            && self.detail.get().local().is_none()
            && self.danmaku_enabled()
            && !self.audio_only()
            && !self.danmaku_loading()
            && self.session.with(|session| session.session_id().is_some())
            && self.layers.loader.with(|loader| loader.is_some())
    }

    pub(in crate::features) fn refreshing_danmaku(self) -> bool {
        self.layers.refreshing.get()
    }

    pub(in crate::features) fn refresh_danmaku(self) {
        if !self.layers.refreshing.get_untracked() && untracked(|| self.can_refresh_danmaku()) {
            self.hold_danmaku_rows(false);
            self.load_layers(self.position(), WindowRequest::Refresh);
        }
    }

    pub(in crate::features) fn danmaku_rows(self) -> Arc<[Comment]> {
        if self.danmaku_enabled() && !self.audio_only() {
            self.layers
                .browsing
                .get()
                .unwrap_or_else(|| self.layers.rows.get())
        } else {
            Arc::default()
        }
    }

    #[cfg(test)]
    pub(in crate::features) fn set_danmaku_loader_for_test(self, text: &str) {
        self.layers
            .loader
            .replace(Some(Arc::new(Mutex::new(OverlayLoader::fixture(text)))));
    }

    #[cfg(test)]
    pub(in crate::features) fn set_danmaku_rows_for_test(self, rows: Arc<[Comment]>) {
        self.layers.rows.set(rows);
        self.layers.timeline.set(Timeline::Ready);
    }

    #[cfg(test)]
    pub(in crate::features) fn set_danmaku_loading_for_test(self) {
        self.layers.browsing.set(None);
        self.layers.rows.set(Arc::default());
        self.layers.timeline.set(Timeline::Loading);
    }

    #[cfg(test)]
    pub(in crate::features) fn set_danmaku_unavailable_for_test(self) {
        self.layers.browsing.set(None);
        self.layers.rows.set(Arc::default());
        self.layers.timeline.set(Timeline::Unavailable);
    }

    #[cfg(test)]
    pub(in crate::features) fn set_danmaku_enabled_for_test(self, enabled: bool) {
        if self.danmaku.get_untracked().enabled() != enabled {
            self.danmaku.update(|d| d.toggle());
        }
    }

    pub(in crate::features) fn recall_danmaku_local(self, id: std::num::NonZeroU64) {
        let layers = self.layers;
        layers.edits.with(|edits| Arc::make_mut(edits).recall(id));
        layers.browsing.set(None);
        self.draw_layers(self.position());
    }

    pub(in crate::features) fn record_sent_danmaku(self, row: app_core::danmaku::Danmaku) {
        let layers = self.layers;
        layers
            .edits
            .with(|edits| Arc::make_mut(edits).record_sent(row));
        layers.browsing.set(None);
        self.draw_layers(self.position());
    }

    pub(super) fn prepare_layers(self) {
        let layers = self.layers;
        layers.read.cancel();
        layers.refreshing.set(false);
        layers.draw.cancel();
        layers.drawn.replace(None);
        layers.requested.replace(None);
        if layers.loader.with(|l| l.is_some()) {
            // A change of quality retains the part's catalog and caches.
            // The first reported frame will request data under the new ID.
            return;
        }
        self.read_tracks();
        let detail = self.detail.get();
        let loader = if let Some(local) = detail.local() {
            let Some(queue) = self.shell.client.get().downloads() else {
                layers.timeline.set(Timeline::Unavailable);
                return;
            };
            OverlayLoader::local(queue, local)
        } else {
            let Ok(cid) = self.active_clip().cid(&detail) else {
                layers.timeline.set(Timeline::Unavailable);
                return;
            };
            OverlayLoader::new(detail.video.bvid.clone(), cid)
        };
        layers.loader.replace(Some(Arc::new(Mutex::new(loader))));
    }

    pub(super) fn comments_changed(self) {
        let layers = self.layers;
        layers.read.cancel();
        layers.refreshing.set(false);
        layers.draw.cancel();
        layers.requested.replace(None);
        layers.drawn.replace(None);
        layers.browsing.set(None);
        layers.rows.set(Arc::default());
        self.check_layers(self.position());
    }

    pub(super) fn check_layers(self, position: u64) {
        let request = if self.is_playing_untracked() && untracked(lifecycle) == Lifecycle::Active {
            WindowRequest::Playing
        } else {
            WindowRequest::Cached
        };
        self.load_layers(position, request);
    }

    fn load_layers(self, position: u64, request: WindowRequest) {
        let layers = self.layers;
        let comments = self.danmaku.get_untracked().enabled();
        self.check_subjects(position);
        let captions = self.captions.active.get_untracked().is_some();
        if !captions && !comments {
            layers.draw.cancel();
            layers.drawn.replace(None);
            layers.data.set(Value::Null);
            return;
        }
        let Some(id) = self.session_id() else {
            return;
        };
        let manual = request == WindowRequest::Refresh;
        if comments
            && (manual || !covers(layers.requested.get(), position))
            && let Some(loader) = layers.loader.get()
        {
            layers.refreshing.set(manual);
            if !manual
                && !layers
                    .comments
                    .with(|w| w.as_ref().is_some_and(|w| w.covers(position)))
            {
                layers.rows.set(Arc::default());
                layers.timeline.set(Timeline::Loading);
            }
            let previous = layers.requested.replace(Some((
                position.saturating_sub(SEEK_BACK_MS),
                position.saturating_add(45_000),
            )));
            self.shell.load(
                layers.read,
                if manual {
                    Priority::Interactive
                } else {
                    Priority::Background
                },
                move |app| {
                    loader
                        .lock()
                        .map_err(|_| overlay_error())?
                        .window(app, position, request)
                        .map(Arc::new)
                        .map_err(|_| overlay_error())
                },
                move |result| {
                    if self.session_id() != Some(id) {
                        return;
                    }
                    layers.refreshing.set(false);
                    match result {
                        Ok(window) => {
                            layers.comments.replace(Some(window));
                            self.draw_layers(self.position());
                        }
                        Err(_) if manual => {
                            layers.requested.replace(previous);
                            self.message("弹幕刷新失败，请下拉重试");
                            log::warn!("manual danmaku refresh failed");
                        }
                        Err(_) => {
                            layers.requested.replace(Some((
                                position.saturating_sub(5000),
                                position.saturating_add(15_000),
                            )));
                            layers.timeline.set(Timeline::Unavailable);
                            log::warn!("comment segment unavailable");
                        }
                    }
                },
            );
        }
        if !covers(layers.drawn.get(), position)
            && (captions
                || layers
                    .comments
                    .with(|w| w.as_ref().is_some_and(|w| w.covers(position))))
        {
            self.draw_layers(position);
        }
    }

    pub(super) fn draw_layers(self, position: u64) {
        let Some(id) = self.session_id() else {
            return;
        };
        let layers = self.layers;
        let window = layers
            .comments
            .get()
            .unwrap_or_else(|| Arc::new(Window::at(position)));
        let edits = layers.edits.get();
        let ready = layers
            .comments
            .with(|w| w.as_ref().is_some_and(|w| w.covers(position)));
        let captions = self.captions.content.get_untracked();
        let display = Display {
            settings: self.danmaku.get_untracked(),
            cloud: self.shell.cloud.rules.get_untracked(),
            fullscreen: self.is_fullscreen_untracked(),
            advanced: true,
            offset_ms: self.captions.delay.get_untracked(),
            caption_scale: self.captions.scale(),
            caption_style: self.shell.preferences.with_untracked(|p| p.caption_style),
        };
        let start = position.saturating_sub(SEEK_BACK_MS);
        layers
            .drawn
            .replace(Some((start, position.saturating_add(45_000))));
        self.shell.load(
            layers.draw,
            Priority::Interactive,
            move |_| {
                edits
                    .apply(&window)
                    .frame(id, position, captions.as_ref(), display)
                    .map_err(|_| overlay_error())
            },
            move |result| {
                if self.session_id() != Some(id) {
                    return;
                }
                match result {
                    Ok(frame) => {
                        layers
                            .drawn
                            .replace(Some((frame.valid_from_ms, frame.refresh_ms)));
                        log::info!(
                            "overlay id={id} count={} captions={}",
                            frame.comments.len(),
                            frame.captions
                        );
                        if ready {
                            layers.rows.set(frame.comments);
                            layers.timeline.set(Timeline::Ready);
                        }
                        layers.data.set(Value::String(frame.json));
                    }
                    Err(_) => {
                        layers
                            .drawn
                            .replace(Some((start, position.saturating_add(15_000))));
                        layers.timeline.set(Timeline::Unavailable);
                        self.message("弹幕或字幕显示失败");
                    }
                }
            },
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    Loading,
    Ready,
    Unavailable,
    Missing,
    Failed,
    Offline,
}

#[derive(Clone, Copy)]
pub(super) struct SubjectMask {
    read: Task,
    busy: Stored<bool>,
    stage: Signal<Stage>,
    data: Stored<Option<Arc<Subjects>>>,
    pub(super) key: Signal<Value>,
}

impl SubjectMask {
    fn new() -> Self {
        Self {
            read: Task::new(),
            busy: stored(false),
            stage: signal(Stage::Idle),
            data: stored(None),
            key: signal(json!(0)),
        }
    }

    fn clear(self) {
        if self.stage.get_untracked() != Stage::Idle {
            self.read.cancel();
            self.busy.replace(false);
            self.stage.set(Stage::Idle);
            self.data.replace(None);
            self.key.set(json!(0));
        }
    }

    pub(super) fn status(self) -> Option<&'static str> {
        Some(match self.stage.get() {
            Stage::Idle | Stage::Ready => return None,
            Stage::Loading => "正在读取遮罩",
            Stage::Missing => "此视频没有遮罩",
            Stage::Failed | Stage::Unavailable => "暂不可用",
            Stage::Offline => "离线不可用",
        })
    }
}

impl Player {
    pub(super) fn check_subjects(self, position: u64) {
        let mask = self.layers.subjects;
        if !self.danmaku.get_untracked().avoid_subjects() {
            mask.clear();
            return;
        }
        // No synchronous reads on the UI thread. Keep one outstanding
        // decode and collapse any intermediate seeks to the latest position.
        if mask.busy.get()
            || matches!(
                mask.stage.get_untracked(),
                Stage::Failed | Stage::Missing | Stage::Offline
            )
            || mask
                .data
                .with(|data| data.as_ref().is_some_and(|s| s.covers(position)))
        {
            return;
        }
        let detail = self.detail.get();
        if detail.local().is_some() {
            mask.stage.set(Stage::Offline);
            return;
        }
        let previous = mask.data.get();
        if previous.is_none() {
            mask.stage.set(Stage::Loading);
        }
        let clip = self.active_clip();
        mask.busy.replace(true);
        self.shell.load(
            mask.read,
            Priority::Background,
            move |app| match previous {
                Some(data) => Ok(Some(data.advance(position))),
                None => Subjects::open(app, &detail, clip, position),
            },
            move |result| {
                mask.busy.replace(false);
                let stage = match result {
                    Ok(Some(data)) => {
                        let key = data.key();
                        let latest = self.position();
                        let current = data.covers(latest);
                        mask.data.replace(Some(Arc::new(data)));
                        if !current {
                            // Reuse the compressed track but do not publish
                            // intermediate windows from a burst of seeks.
                            self.check_subjects(latest);
                            return;
                        }
                        mask.key.set(json!(key));
                        log::info!("subjects ready={} position={position}", key != 0);
                        if key == 0 {
                            Stage::Unavailable
                        } else {
                            Stage::Ready
                        }
                    }
                    Ok(None) => Stage::Missing,
                    Err(_) => Stage::Failed,
                };
                mask.stage.set(stage);
            },
        );
    }
}

fn overlay_error() -> RequestError {
    RequestError::Retryable("无法加载弹幕或字幕".to_owned())
}
