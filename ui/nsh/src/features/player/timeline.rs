//! Part-scoped metadata and scrubbing. Never bind preview pixels to the
//! playback clock. Movement within a sheet changes two offsets only.
use ui_nsh_widgets::player::timeline;

use app_core::timeline::{Chapter, Heatmap, Storyboard, TimeRange};
use mobile_client::timeline::{Timeline, decode_sheet};
use mobile_client::watched::{self, Tracker as WatchedTracker};
use nsh_core::{ResizeMode, element::ImageSrc};

use super::*;
use crate::features::output::{self, PinchGesture, in_edge_guard};
use crate::policy::Experience;

#[derive(Clone, Copy)]
pub(super) struct Watched {
    pub(super) tracker: Stored<WatchedTracker>,
    pub(super) ranges: Signal<Arc<[TimeRange]>>,
    load: Task,
    epoch: Stored<u64>,
}

impl Watched {
    pub(super) fn new(epoch: u64) -> Self {
        Self {
            tracker: stored(WatchedTracker::default()),
            ranges: signal_with(Arc::from([]), SignalEquals::Never),
            load: Task::new(),
            epoch: stored(epoch),
        }
    }

    pub(super) fn reset(self) {
        self.load.cancel();
        self.tracker.replace(WatchedTracker::default());
        self.ranges.set(Arc::from([]));
    }
}

#[derive(Clone)]
enum SheetCache {
    Empty,
    Fetching { url: String },
    Ready { url: String, image: ImageSrc },
    Failed { url: String },
}

impl SheetCache {
    fn image(&self) -> Option<ImageSrc> {
        match self {
            Self::Ready { image, .. } => Some(image.clone()),
            Self::Empty | Self::Fetching { .. } | Self::Failed { .. } => None,
        }
    }

    fn matches_url(&self, url: &str) -> bool {
        match self {
            Self::Empty => false,
            Self::Fetching { url: current }
            | Self::Ready { url: current, .. }
            | Self::Failed { url: current } => current == url,
        }
    }

    fn is_fetching(&self) -> bool {
        matches!(self, Self::Fetching { .. })
    }

    fn is_ready(&self) -> bool {
        matches!(self, Self::Ready { .. })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Guide {
    started: Stored<bool>,
    chapters: Signal<Option<Result<Arc<[Chapter]>, ()>>>,
    heat_data: Stored<Option<Heatmap>>,
    heat_duration_ms: Stored<u64>,
    heat: Signal<Option<ImageSrc>>,
    board: Stored<Option<Storyboard>>,
    load_chapters: Task,
    load_heat: Task,
    load_board: Task,
    load_sheet: Task,
    sheet_cache: Signal<SheetCache>,
    cell: Signal<Option<(u32, u32)>>,
    clear: Task,
    discard: Task,
    gesture: Stored<ActiveGesture>,
    pinch_by_touch: Stored<bool>,
    scrub_chapter: Stored<Option<usize>>,
}

impl Guide {
    pub(super) fn new() -> Self {
        Self {
            started: stored(false),
            chapters: signal(None),
            heat_data: stored(None),
            heat_duration_ms: stored(0),
            heat: signal(None),
            board: stored(None),
            load_chapters: Task::new(),
            load_heat: Task::new(),
            load_board: Task::new(),
            load_sheet: Task::new(),
            sheet_cache: signal_with(SheetCache::Empty, SignalEquals::Never),
            cell: signal(None),
            clear: Task::new(),
            discard: Task::new(),
            gesture: stored(ActiveGesture::Idle {
                suppress_click: false,
            }),
            pinch_by_touch: stored(false),
            scrub_chapter: stored(None),
        }
    }

    pub(super) fn reset(self) {
        self.load_chapters.cancel();
        self.load_heat.cancel();
        self.load_board.cancel();
        self.load_sheet.cancel();
        self.clear.cancel();
        self.discard.cancel();
        self.started.replace(false);
        self.chapters.set(None);
        self.heat_data.replace(None);
        self.heat_duration_ms.replace(0);
        self.heat.set(None);
        self.board.replace(None);
        self.gesture.replace(ActiveGesture::Idle {
            suppress_click: false,
        });
        self.pinch_by_touch.replace(false);
        self.scrub_chapter.replace(None);
        self.drop_sheet();
    }

    pub(super) fn sync_heat(self, duration_ms: u64) {
        if duration_ms == 0 {
            return;
        }
        if self.heat_duration_ms.get() == duration_ms && self.heat.with_untracked(Option::is_some) {
            return;
        }
        let markup = self
            .heat_data
            .with(|heat| heat.as_ref().and_then(|heat| graph(heat, duration_ms)));
        if let Some(markup) = markup {
            self.heat_duration_ms.replace(duration_ms);
            self.heat.set(Some(ImageSrc::svg_markup(&markup)));
        }
    }

    fn drop_sheet(self) {
        self.sheet_cache.set(SheetCache::Empty);
        self.cell.set(None);
    }

    pub(super) fn can_hold(self) -> bool {
        matches!(self.gesture.get(), ActiveGesture::Pending { .. })
    }

    pub(super) fn suppress_click(self) -> bool {
        match self.gesture.get() {
            ActiveGesture::Idle {
                suppress_click: true,
            } => {
                self.gesture.replace(ActiveGesture::Idle {
                    suppress_click: false,
                });
                true
            }
            ActiveGesture::Pinch(_) | ActiveGesture::PinchCooldown => true,
            ActiveGesture::Idle {
                suppress_click: false,
            }
            | ActiveGesture::Bar { .. }
            | ActiveGesture::Pending { .. }
            | ActiveGesture::Relative { .. }
            | ActiveGesture::Vertical { .. } => false,
        }
    }

    fn chapter_index(self, seconds: f64) -> Option<usize> {
        self.chapters.with_untracked(|value| {
            let chapters = value.as_ref()?.as_ref().ok()?;
            let at = chapters.partition_point(|chapter| chapter.start <= seconds);
            let index = at.checked_sub(1)?;
            (chapters.get(index)?.end > seconds).then_some(index)
        })
    }

    fn current_chapter(self, seconds: f64) -> Option<String> {
        self.chapters.with(|value| {
            let chapters = value.as_ref()?.as_ref().ok()?;
            let at = chapters.partition_point(|chapter| chapter.start <= seconds);
            let chapter = chapters.get(at.checked_sub(1)?)?;
            (chapter.end > seconds).then(|| chapter.title.clone())
        })
    }
}

impl Player {
    // Schedule behind subtitles and the first overlay window. A quality
    // change retains the board; opening a different part cancels all four jobs.
    pub(super) fn prepare_guide(self) {
        let guide = self.guide;
        if guide.started.replace(true) {
            return;
        }
        let detail = self.detail.get();
        if self.access.get_untracked().is_limited() || detail.series().is_some() {
            guide.chapters.set(Some(Ok(Arc::from([]))));
            return;
        }
        let Ok(index) = Timeline::new(&detail, self.active_clip()) else {
            guide.chapters.set(Some(Err(())));
            return;
        };
        self.read_chapters(index.clone());
        if detail.local().is_some() {
            return;
        }
        let heat = index.clone();
        self.shell.load(
            guide.load_heat,
            Priority::Background,
            move |app| heat.heat(app),
            move |result| {
                guide.heat_data.replace(result.ok().flatten());
                guide.heat_duration_ms.replace(0);
                self.sync_heat(self.duration_ms_untracked());
            },
        );
        self.shell.load(
            guide.load_board,
            Priority::Background,
            move |app| index.storyboard(app),
            move |result| {
                let board = result.ok().flatten();
                if cfg!(debug_assertions) {
                    log::info!("storyboard available={}", board.is_some());
                }
                guide.board.replace(board);
                self.update_tile();
            },
        );
    }

    fn read_chapters(self, index: Timeline) {
        self.guide.chapters.set(None);
        self.shell.load(
            self.guide.load_chapters,
            Priority::Background,
            move |app| index.chapters(app),
            move |result| {
                self.guide
                    .chapters
                    .set(Some(result.map(Arc::from).map_err(|_| ())))
            },
        );
    }

    pub(in crate::features) fn retry_chapters(self) {
        if self
            .guide
            .chapters
            .with_untracked(|state| matches!(state, Some(Err(_))))
            && let Ok(index) = Timeline::new(&self.detail.get(), self.active_clip())
        {
            self.read_chapters(index);
        }
    }

    pub(in crate::features) fn chapter_count(self) -> usize {
        self.guide.chapters.with(|state| match state {
            Some(Ok(values)) => values.len(),
            _ => 0,
        })
    }

    pub(in crate::features) fn chapter_status(self) -> Option<&'static str> {
        self.guide.chapters.with(|state| match state {
            Some(Ok(chapters)) if !chapters.is_empty() => None,
            Some(Ok(_)) if self.access.get().is_limited() => Some("片源不完整，无法查看章节"),
            Some(Ok(_)) => Some("这段视频没有章节"),
            Some(Err(_)) => Some("暂时无法加载，点按章节重试"),
            None => Some("正在准备章节…"),
        })
    }

    pub(in crate::features) fn chapter_label(self, index: usize) -> String {
        self.guide.chapters.with(|value| {
            index
                .checked_sub(1)
                .and_then(|i| value.as_ref()?.as_ref().ok()?.get(i))
                .map_or_else(
                    || "00:00    从头播放".into(),
                    |chapter| format!("{}    {}", clock(chapter.start as u64), chapter.title),
                )
        })
    }

    pub(in crate::features) fn jump_to_chapter(self, index: usize) {
        let seconds = self.guide.chapters.with_untracked(|value| {
            let i = index.checked_sub(1)?;
            Some(value.as_ref()?.as_ref().ok()?.get(i)?.start)
        });
        if index == 0 || seconds.is_some() {
            self.seek_to(seconds.unwrap_or(0.));
        }
    }

    fn update_tile(self) {
        let guide = self.guide;
        let Some(position) = self.scrub.get_untracked() else {
            return;
        };
        let action = guide.board.with(|board| {
            let board = board.as_ref()?;
            let frame = board.frame_at(position as f64 / 1000.)?;
            let (cell, load) = guide.sheet_cache.with_untracked(|cache| {
                let resident = cache.matches_url(frame.sheet.as_str());
                let cell = (resident && cache.is_ready()).then_some((frame.column, frame.row));
                let load = (!resident && !cache.is_fetching())
                    .then(|| (frame.sheet.clone(), board.grid()));
                (cell, load)
            });
            Some((cell, load))
        });
        let (cell, load) = action.unwrap_or_default();
        guide.cell.set(cell);
        let Some((url, grid)) = load else { return };
        let key = url.as_str().to_owned();
        guide
            .sheet_cache
            .set(SheetCache::Fetching { url: key.clone() });
        let client = self.shell.client.get();
        guide.load_sheet.start(async move {
            timer(Duration::from_millis(65)).await;
            // Skip sheets crossed during the debounce. Only the current
            // destination can schedule the next request.
            if self.scrub.get_untracked().is_some_and(|position| {
                guide.board.with(|board| {
                    board
                        .as_ref()
                        .and_then(|b| b.frame_at(position as f64 / 1000.))
                        .is_some_and(|f| *f.sheet == url)
                })
            }) {
                let result = client
                    .read(Priority::Background, move |app| {
                        decode_sheet(app, &url, grid)
                    })
                    .await;
                // Remember failures as well, so moving inside a failed sheet
                // cannot keep resending it for each pointer event.
                if cfg!(debug_assertions) && result.is_err() {
                    log::info!("storyboard sheet unavailable");
                }
                match result {
                    Ok(s) => {
                        if cfg!(debug_assertions) {
                            log::info!("storyboard sheet={}x{}", s.width, s.height);
                        }
                        guide.sheet_cache.set(SheetCache::Ready {
                            url: key,
                            image: ImageSrc::rgba(s.width, s.height, s.rgba),
                        });
                    }
                    Err(_) => {
                        guide.sheet_cache.set(SheetCache::Failed { url: key });
                    }
                }
            } else if guide.sheet_cache.with_untracked(SheetCache::is_fetching) {
                guide.sheet_cache.set(SheetCache::Empty);
            }
            self.update_tile();
        });
    }

    pub(super) fn show_sample(self, target: u64, momentary: bool) {
        let starting = self.scrub.get_untracked().is_none();
        if starting {
            self.clear_hint.cancel();
            self.hint.set(None);
            self.guide.discard.cancel();
            self.guide
                .scrub_chapter
                .replace(self.guide.chapter_index(target as f64 / 1000.));
            self.reveal();
        } else if !momentary {
            let next = self.guide.chapter_index(target as f64 / 1000.);
            let prev = self.guide.scrub_chapter.replace(next);
            if prev.is_some() && next.is_some() && prev != next {
                crate::kit::trigger_haptic(self.shell.policy_untracked(), Haptic::Selection);
            }
        }
        self.scrub.set(Some(target));
        self.update_tile();
        if momentary {
            self.guide.clear.start(async move {
                timer(Duration::from_millis(1250)).await;
                self.end_sample();
            });
        }
    }

    pub(super) fn end_sample(self) {
        let suppress_click = match self.guide.gesture.get() {
            ActiveGesture::Idle { suppress_click } => suppress_click,
            ActiveGesture::Bar { .. }
            | ActiveGesture::Pending { .. }
            | ActiveGesture::Relative { .. }
            | ActiveGesture::Vertical { .. }
            | ActiveGesture::Pinch(_)
            | ActiveGesture::PinchCooldown => false,
        };
        if let ActiveGesture::Vertical { vertical, .. } = self
            .guide
            .gesture
            .replace(ActiveGesture::Idle { suppress_click })
        {
            match vertical {
                Some(Vertical::Level(level)) => level.cancel(self),
                Some(Vertical::Caption(_)) => self.caption_preview.set(None),
                Some(Vertical::Details(_)) => self.finish_details(true),
                None => {}
            }
        }
        if self.scrub.get_untracked().is_none() {
            return;
        }
        self.scrub.set(None);
        self.guide.cell.set(None);
        self.guide.scrub_chapter.replace(None);
        self.guide.discard.start(async move {
            timer(Duration::from_secs(12)).await;
            self.guide.load_sheet.cancel();
            self.guide.drop_sheet();
        });
        self.reveal();
    }

    pub(super) fn pinch_end_fallback(self, scale: f32) {
        if self.guide.pinch_by_touch.replace(false) {
            return;
        }
        if let Some(action) = output::pinch_action_from_scale(scale) {
            self.handle_pinch(action);
        }
    }

    pub(super) fn scrub_input(self, event: &TouchEvent, bar: Option<f32>, height: f32) {
        let guide = self.guide;
        if self.hold.touching() {
            if event.phase != TouchPhase::Move || event.points.len() != 1 {
                self.release_touch();
                if bar.is_some() || event.points.len() < 2 {
                    return;
                }
            } else {
                return;
            }
        }
        if bar.is_none() && event.points.len() >= 2 {
            guide.pinch_by_touch.replace(true);
            if event.phase == TouchPhase::Cancel {
                self.end_sample();
                guide.gesture.replace(ActiveGesture::Idle {
                    suppress_click: true,
                });
                return;
            }
            if event.phase == TouchPhase::End {
                let remaining = event.points.iter().filter(|p| !p.changed).count();
                if remaining == 0 {
                    self.end_sample();
                    guide.gesture.replace(ActiveGesture::Idle {
                        suppress_click: true,
                    });
                } else if remaining == 1 {
                    self.end_sample();
                    guide.gesture.replace(ActiveGesture::PinchCooldown);
                }
                return;
            }
            if !self.can_stage_pinch() {
                self.end_sample();
                guide.gesture.replace(ActiveGesture::PinchCooldown);
                return;
            }
            match guide.gesture.get() {
                ActiveGesture::Pinch(mut pinch) => {
                    if event.phase == TouchPhase::Move {
                        let action = pinch.update(&event.points);
                        guide.gesture.replace(ActiveGesture::Pinch(pinch));
                        if let Some(action) = action {
                            self.handle_pinch(action);
                            guide.gesture.replace(ActiveGesture::PinchCooldown);
                        }
                    }
                }
                ActiveGesture::PinchCooldown => {}
                _ => {
                    self.cancel_hold();
                    self.end_sample();
                    self.levels.clear();
                    let pinch = PinchGesture::start(&event.points[0], &event.points[1]);
                    guide.gesture.replace(ActiveGesture::Pinch(pinch));
                }
            }
            return;
        }
        let [point] = event.points.as_slice() else {
            self.end_sample();
            guide.gesture.replace(ActiveGesture::Idle {
                suppress_click: true,
            });
            return;
        };
        if matches!(
            guide.gesture.get(),
            ActiveGesture::Pinch(_) | ActiveGesture::PinchCooldown
        ) && event.phase != TouchPhase::Start
        {
            if matches!(event.phase, TouchPhase::End | TouchPhase::Cancel) {
                guide.gesture.replace(ActiveGesture::Idle {
                    suppress_click: true,
                });
            }
            return;
        }
        if event.phase == TouchPhase::Cancel {
            self.end_sample();
            guide.gesture.replace(ActiveGesture::Idle {
                suppress_click: true,
            });
            return;
        }
        if event.phase == TouchPhase::Start {
            self.cancel_hold();
            guide.pinch_by_touch.replace(false);
            let duration = self.duration_ms_untracked();
            if (bar.is_some() && duration == 0)
                || (bar.is_none()
                    && self.shell.policy_untracked().is_touch()
                    && in_edge_guard(
                        point.page.x.0,
                        self.shell.ui_ctx.get_untracked().viewport.width.0,
                    ))
            {
                guide.gesture.replace(ActiveGesture::Idle {
                    suppress_click: false,
                });
                return;
            }
            guide.clear.cancel();
            self.end_sample();
            self.levels.clear();
            let width = bar.unwrap_or_else(|| self.width.get_untracked()).max(1.);
            let next = if bar.is_some() {
                ActiveGesture::Bar {
                    id: point.id,
                    width,
                    duration,
                }
            } else {
                let fraction = point.location.x.0 / width;
                let vertical = self
                    .start_caption_drag(point.location, width, height)
                    .map(Vertical::Caption)
                    .or_else(|| {
                        (crate::features::output::level_zone(fraction).is_none()
                            && untracked(|| self.portrait_fullscreen())
                            && !self.selecting()
                            && !self.has_error_untracked())
                        .then(|| Vertical::Details(untracked(|| self.detail_fraction())))
                    })
                    .or_else(|| self.start_level(fraction, height).map(Vertical::Level));
                ActiveGesture::Pending {
                    id: point.id,
                    x: point.page.x.0,
                    y: point.page.y.0,
                    width,
                    position: self.position(),
                    duration,
                    vertical,
                }
            };
            guide.gesture.replace(next);
        }
        let mut gesture = guide.gesture.get();
        let Some(gesture_id) = gesture.pointer_id() else {
            return;
        };
        if gesture_id != point.id {
            self.end_sample();
            return;
        }
        let target = gesture.update(point.page.x.0, point.page.y.0, point.location.x.0);
        let moved = !matches!(gesture, ActiveGesture::Pending { .. });
        if let ActiveGesture::Vertical { y, vertical, .. } = &mut gesture {
            let dy = point.page.y.0 - *y;
            match vertical {
                Some(Vertical::Level(level)) => level.update(self, dy),
                Some(Vertical::Caption(drag)) => drag.update(self, dy),
                Some(Vertical::Details(start)) => self.drag_details(*start, dy),
                None => {}
            }
        }
        if event.phase == TouchPhase::End {
            guide.gesture.replace(ActiveGesture::Idle {
                suppress_click: moved,
            });
            if let ActiveGesture::Vertical { vertical, .. } = gesture {
                match vertical {
                    Some(Vertical::Level(level)) => {
                        if level.channel() == crate::features::output::Channel::Volume {
                            self.levels.commit_volume();
                        }
                        self.levels.finish_touch();
                    }
                    Some(Vertical::Caption(_)) => self.finish_caption_drag(),
                    Some(Vertical::Details(_)) => self.finish_details(false),
                    None => {}
                }
            }
            self.end_sample();
            if let Some(target) = target {
                self.command("seek", json!(target));
            }
        } else {
            guide.gesture.replace(gesture);
            if let Some(target) = target {
                self.shell.keys.set(false);
                self.tool.set(None);
                self.show_sample(target, false);
            }
        }
    }

    pub(super) fn preview_mounted(self) -> bool {
        self.scrub.with(Option::is_some) || self.guide.sheet_cache.with(SheetCache::is_ready)
    }

    pub(super) fn preview_card(self) -> View {
        let guide = self.guide;
        let time = computed(move || self.scrub.get().unwrap_or(0) / 1000);
        let caption = computed(move || {
            let seconds = time.get();
            match guide.current_chapter(seconds as f64) {
                Some(chapter) => format!("{}   {chapter}", clock(seconds)),
                None => clock(seconds),
            }
        });
        let narrow = computed(move || self.width.get() < 540.);
        view()
            .absolute()
            .inset_0()
            .justify_center()
            .items_center()
            .pb(move || px(if narrow.get() { 58. } else { 24. }))
            .pointer_events(PointerEvents::None)
            .test_id("player-preview")
            .accessibility_elements_hidden(true)
            .opacity(move || {
                if self.scrub.with(Option::is_some) {
                    1_f32
                } else {
                    0_f32
                }
            })
            .child(timeline::preview_card(
                dynamic(move || {
                    let src = guide.sheet_cache.with(SheetCache::image)?;
                    let grid = guide
                        .board
                        .with(|board| board.as_ref().map(Storyboard::grid))?;
                    let ratio = grid.width as f32 / grid.height as f32;
                    let w = move || {
                        let max = if narrow.get() {
                            108_f32
                        } else if self.shell.tv {
                            240.
                        } else {
                            160.
                        };
                        max.min(max * ratio * 0.62)
                    };
                    let h = move || w() / ratio;
                    let ready = signal(false);
                    Some(
                        view()
                            .w(move || px(w()))
                            .h(move || {
                                px(if ready.get() && guide.cell.get().is_some() {
                                    h()
                                } else {
                                    0.
                                })
                            })
                            .overflow_hidden()
                            .rounded(px(3.))
                            .child(
                                image(src)
                                    .on_load(move |_: &Size<DevicePixels>| {
                                        ready.set(true);
                                        if cfg!(debug_assertions) {
                                            log::info!("storyboard mounted");
                                        }
                                    })
                                    .on_error(move |_: &str| {
                                        ready.set(false);
                                        log::warn!("storyboard display failed");
                                    })
                                    .absolute()
                                    .object_fit(ResizeMode::Stretch)
                                    .fade_duration(0_f32)
                                    .w(move || px(w() * grid.columns as f32))
                                    .h(move || px(h() * grid.rows as f32))
                                    .left(move || {
                                        px(-w() * guide.cell.get().unwrap_or_default().0 as f32)
                                    })
                                    .top(move || {
                                        px(-h() * guide.cell.get().unwrap_or_default().1 as f32)
                                    }),
                            ),
                    )
                }),
                label(
                    move || caption.get(),
                    if self.shell.tv { 19. } else { 14. },
                    PRIMARY,
                )
                .max_w(relative(1.))
                .mx(px(4.)),
            ))
    }

    pub(super) fn sync_heat(self, duration_ms: u64) {
        self.guide.sync_heat(duration_ms);
    }

    pub(super) fn heat_strip(self, offset: f32) -> impl IntoElement {
        dynamic(move || {
            self.guide.heat.get().map(|picture| {
                let height = heat_strip_height(self.shell.policy().experience);
                timeline::heat_strip(picture, offset, height)
            })
        })
    }

    pub(super) fn chapter_ticks(self) -> impl IntoElement {
        let duration = computed(move || self.duration_ms() / 1000);
        dynamic(move || {
            let total = duration.get() as f64;
            let state = self.guide.chapters.get()?.ok()?;
            timeline::chapter_ticks(state.iter().map(|chapter| chapter.start), total)
        })
    }

    pub(super) fn prepare_watched(self, position_secs: f64) {
        let watched = self.watched;
        let detail = self.detail.get();
        let clip = self.active_clip();
        let media = if self.access.get_untracked().is_limited() {
            None
        } else {
            watched::media_for(&detail, &clip)
        };
        let same_media = watched.tracker.with(|t| t.media() == media.as_ref());
        if !same_media {
            watched.load.cancel();
            watched.tracker.with(|t| t.select(media.clone()));
            watched.ranges.set(Arc::from([]));
        }
        watched.tracker.with(|t| t.start(position_secs));
        let Some(media) = media else {
            return;
        };
        if same_media {
            return;
        }
        let Some(history) = detail.history else {
            return;
        };
        let identity = history.identity;
        let epoch = self.shell.watched_epoch.get_untracked();
        watched.epoch.replace(epoch);
        self.shell.load(
            watched.load,
            Priority::Background,
            move |app| watched::load(app, identity, media),
            move |result| {
                if self.shell.watched_epoch.get_untracked() != epoch {
                    return;
                }
                if let Ok((key, coverage)) = result {
                    let updated = watched.tracker.with(|tracker| {
                        if tracker.bind(key, coverage, Instant::now()) {
                            Some(Arc::<[TimeRange]>::from(tracker.ranges()))
                        } else {
                            None
                        }
                    });
                    if let Some(ranges) = updated {
                        watched.ranges.set(ranges);
                    }
                }
            },
        );
    }

    pub(super) fn observe_watched(self, next: &NativeStatus, confirmed: bool) {
        if self.audio_only() || self.access.get_untracked().is_limited() {
            return;
        }
        let epoch = self.shell.watched_epoch.get_untracked();
        if self.watched.epoch.get() != epoch {
            self.watched.epoch.replace(epoch);
            self.watched.tracker.with(WatchedTracker::clear);
            self.watched.ranges.set(Arc::from([]));
        }
        let changed = self.watched.tracker.with(|tracker| {
            tracker.observe(
                next.playback_phase(),
                next.position_ms as f64 / 1000.,
                next.duration_ms as f64 / 1000.,
                next.speed,
                next.external_seek_revision,
                confirmed,
                false,
            )
        });
        if changed {
            let ranges = self
                .watched
                .tracker
                .with(|tracker| Arc::<[TimeRange]>::from(tracker.ranges()));
            self.watched.ranges.set(ranges);
        }
        let force =
            next.is_released() || next.is_ended() || matches!(next.state, NativeState::Paused);
        self.flush_watched(force);
    }

    pub(super) fn flush_watched(self, force: bool) {
        if !self.detail.get().records_progress() || self.access.get_untracked().is_limited() {
            return;
        }
        let Some(write) = self
            .watched
            .tracker
            .with(|tracker| tracker.take_pending(force, Instant::now()))
        else {
            return;
        };
        let client = self.shell.client.get();
        let _ = client.save(move |app| {
            let _ = watched::merge(app, &write.key, write.revision, &write.intervals)?;
            Ok(())
        });
    }

    pub(super) fn has_watched_ranges(self) -> bool {
        self.watched.ranges.with_untracked(|r| !r.is_empty())
    }

    pub(super) fn clear_watched(self) {
        let client = self.shell.client.get();
        let shell = self.shell;
        self.watched.load.cancel();
        self.watched.tracker.with(WatchedTracker::clear);
        self.watched.ranges.set(Arc::from([]));
        let next_epoch = shell.watched_epoch.get_untracked().wrapping_add(1);
        shell.watched_epoch.set(next_epoch);
        self.watched.epoch.replace(next_epoch);
        let player = self.watched.load.owner;
        spawn_in(shell.owner, async move {
            let result = client.write(watched::clear_all).await;
            if !player.is_live() || shell.watched_epoch.get_untracked() != next_epoch {
                return;
            }
            match result {
                Ok(()) => self.message("已清除已看区间"),
                Err(_) => self.message("清除已看区间失败，请重试"),
            }
        });
    }

    pub(super) fn watched_marks(self) -> impl IntoElement {
        let duration = computed(move || self.duration_ms() as f64 / 1000.);
        dynamic(move || {
            let total = duration.get();
            if total <= 0. {
                return None;
            }
            let ranges = self.watched.ranges.get();
            if ranges.is_empty() {
                return None;
            }
            Some(
                view()
                    .absolute()
                    .inset_0()
                    .pointer_events(PointerEvents::None)
                    .test_id("player-watched-ranges")
                    .children(ranges.iter().filter_map(move |range| {
                        let start = (range.start() / total).clamp(0., 1.) as f32;
                        let end = (range.end() / total).clamp(start as f64, 1.) as f32;
                        let span = end - start;
                        (span > 0.001).then(|| {
                            view()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(relative(start))
                                .w(relative(span))
                                .bg(rgb(0xf6c358).opacity(0.62))
                        })
                    })),
            )
        })
    }
}

#[derive(Clone, Copy)]
enum Vertical {
    Details(f32),
    Level(levels::Drag),
    Caption(caption_drag::Drag),
}

#[derive(Clone, Copy)]
enum ActiveGesture {
    Idle {
        suppress_click: bool,
    },
    Bar {
        id: u32,
        width: f32,
        duration: u64,
    },
    Pending {
        id: u32,
        x: f32,
        y: f32,
        width: f32,
        position: u64,
        duration: u64,
        vertical: Option<Vertical>,
    },
    Relative {
        id: u32,
        x: f32,
        width: f32,
        position: u64,
        duration: u64,
    },
    Vertical {
        id: u32,
        y: f32,
        vertical: Option<Vertical>,
    },
    Pinch(PinchGesture),
    PinchCooldown,
}

impl ActiveGesture {
    fn pointer_id(self) -> Option<u32> {
        match self {
            Self::Idle { .. } | Self::Pinch(_) | Self::PinchCooldown => None,
            Self::Bar { id, .. }
            | Self::Pending { id, .. }
            | Self::Relative { id, .. }
            | Self::Vertical { id, .. } => Some(id),
        }
    }

    fn update(&mut self, x: f32, y: f32, local_x: f32) -> Option<u64> {
        if let Self::Pending {
            id,
            x: ox,
            y: oy,
            width,
            position,
            duration,
            vertical,
        } = *self
        {
            let dx = x - ox;
            let dy = y - oy;
            if dx.abs().max(dy.abs()) >= 14. {
                *self = if dx.abs() > dy.abs() * 1.2 {
                    if duration > 0 {
                        Self::Relative {
                            id,
                            x: ox,
                            width,
                            position,
                            duration,
                        }
                    } else {
                        Self::Vertical {
                            id,
                            y: oy,
                            vertical: None,
                        }
                    }
                } else {
                    Self::Vertical {
                        id,
                        y: oy,
                        vertical,
                    }
                };
            }
        }
        match *self {
            Self::Bar {
                width, duration, ..
            } => Some(timeline::scrub(local_x, width, duration)),
            Self::Relative {
                x: ox,
                width,
                position,
                duration,
                ..
            } => {
                let dx = x - ox;
                let span = duration.min(120_000);
                let delta = (dx / width * span as f32) as i64;
                Some(position.saturating_add_signed(delta).min(duration))
            }
            Self::Idle { .. }
            | Self::Pending { .. }
            | Self::Vertical { .. }
            | Self::Pinch(_)
            | Self::PinchCooldown => None,
        }
    }
}

fn heat_strip_height(experience: Experience) -> f32 {
    match experience {
        Experience::Phone => 14.,
        Experience::Tablet => 18.,
        Experience::Tv => 22.,
    }
}

fn graph(heat: &Heatmap, duration_ms: u64) -> Option<String> {
    timeline::heat_graph(heat.points(), heat.interval(), duration_ms as f64 / 1000.)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pending(duration: u64) -> ActiveGesture {
        ActiveGesture::Pending {
            id: 1,
            x: 500.,
            y: 500.,
            width: 1000.,
            position: 50_000,
            duration,
            vertical: None,
        }
    }

    #[test]
    fn gesture_locks_first_direction_and_uses_a_stable_origin() {
        let mut drag = pending(200_000);
        assert_eq!(drag.update(510., 504., 12.), None);
        assert_eq!(drag.update(750., 504., 12.), Some(80_000));
        assert_eq!(drag.update(750., 0., 900.), Some(80_000));
        assert_eq!(drag.update(250., 0., 999.), Some(20_000));
        assert_eq!(drag.update(0., 0., 300.), Some(0));
        let mut vertical = pending(200_000);
        assert_eq!(vertical.update(509., 525., 650.), None);
        assert_eq!(vertical.update(900., 512., 650.), None);
    }

    #[test]
    fn bar_clamps_to_media_and_short_clip_fits_a_swipe() {
        let mut bar = ActiveGesture::Bar {
            id: 1,
            width: 1000.,
            duration: 200_000,
        };
        assert_eq!(bar.update(20., 0., -50.), Some(0));
        assert_eq!(bar.update(20., 0., 500.), Some(100_000));
        assert_eq!(bar.update(20., 0., 1003.), Some(200_000));
        let mut drag = pending(60_000);
        assert_eq!(drag.update(250., 500., 100.), Some(35_000));
        assert_eq!(drag.update(890., 500., 100.), Some(60_000));
    }

    #[test]
    fn sheet_cache_distinguishes_fetching_ready_and_failed_urls() {
        let empty = SheetCache::Empty;
        assert!(!empty.is_fetching());
        assert!(!empty.is_ready());
        assert!(!empty.matches_url("https://example.invalid/s1"));

        let fetching = SheetCache::Fetching {
            url: "https://example.invalid/s1".into(),
        };
        assert!(fetching.is_fetching());
        assert!(!fetching.is_ready());
        assert!(fetching.matches_url("https://example.invalid/s1"));

        let failed = SheetCache::Failed {
            url: "https://example.invalid/s1".into(),
        };
        assert!(!failed.is_fetching());
        assert!(!failed.is_ready());
        assert!(failed.matches_url("https://example.invalid/s1"));
        assert!(!failed.matches_url("https://example.invalid/s2"));
    }

    #[test]
    fn heat_graph_has_bounded_size_keeps_peaks_and_respects_early_end() {
        let mut samples = vec![0.; 25_000];
        samples[12_501] = 60.;
        let heat = Heatmap::normalize(0.1, samples).unwrap().unwrap();
        let graph = graph(&heat, 5_000_000).unwrap();
        assert!(graph.contains('C') && graph.len() < 4096);
        assert!(graph.contains("257.8 9.6"));
        assert!(graph.contains("fill=\"none\" stroke="));
    }

    #[test]
    fn guide_rebuilds_heat_strip_when_duration_arrives_later() -> Result<(), String> {
        use nsh_core::platform::Os;
        use nsh_engine::EngineConfig;
        use nsh_testing::{Headless, windowed_root};

        #[component]
        fn HeatSyncFixture() -> impl IntoElement {
            let guide = Guide::new();
            let heat = Heatmap::normalize(1., vec![1., 4., 2.]).unwrap().unwrap();
            guide.heat_data.replace(Some(heat));
            guide.sync_heat(0);
            view()
                .size_full()
                .child(
                    view()
                        .size(px(44.))
                        .test_id("set-duration")
                        .on_press(move || guide.sync_heat(3000)),
                )
                .child(dynamic(move || {
                    guide.heat.get().map(|pic| {
                        timeline::heat_strip(pic, 9., heat_strip_height(Experience::Phone))
                    })
                }))
        }

        let mut config = EngineConfig::new(windowed_root::<HeatSyncFixture>());
        config.environment.os = Os::Android;
        let mut ui = Headless::start(config).map_err(|e| e.to_string())?;
        ui.first_render()?;
        assert!(ui.screen().id("id:player-heat-strip").is_err());
        ui.press("id:set-duration")?;
        ui.wait_for("id:player-heat-strip")?;
        Ok(())
    }

    #[test]
    fn edge_guard_excludes_left_and_right_back_gesture_strips() {
        assert!(in_edge_guard(10., 421.));
        assert!(in_edge_guard(30., 421.));
        assert!(!in_edge_guard(31., 421.));
        assert!(!in_edge_guard(390., 421.));
        assert!(in_edge_guard(391., 421.));
        assert!(in_edge_guard(418., 421.));
        assert!(!in_edge_guard(10., 100.));
    }
}
