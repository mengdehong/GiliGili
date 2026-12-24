//! Part-scoped metadata and scrubbing. Never bind preview pixels to the
//! playback clock. Movement within a sheet changes two offsets only.
use std::fmt::Write;

use app_core::timeline::{Chapter, Heatmap, Storyboard};
use mobile_client::timeline::{Timeline, decode_sheet};
use nsh_core::{ResizeMode, element::ImageSrc};

use super::*;

#[derive(Clone, Copy)]
pub(super) struct Guide {
    started: Stored<bool>,
    chapters: Signal<Option<Result<Arc<[Chapter]>, ()>>>,
    heat: Signal<Option<ImageSrc>>,
    board: Stored<Option<Storyboard>>,
    load_chapters: Task,
    load_heat: Task,
    load_board: Task,
    load_sheet: Task,
    fetching: Stored<bool>,
    loaded: Stored<Option<String>>,
    sheet: Signal<Option<ImageSrc>>,
    cell: Signal<Option<(u32, u32)>>,
    clear: Task,
    discard: Task,
    gesture: Stored<Option<Gesture>>,
    moved: Stored<bool>,
}

impl Guide {
    pub(super) fn new() -> Self {
        Self {
            started: stored(false),
            chapters: signal(None),
            heat: signal(None),
            board: stored(None),
            load_chapters: Task::new(),
            load_heat: Task::new(),
            load_board: Task::new(),
            load_sheet: Task::new(),
            fetching: stored(false),
            loaded: stored(None),
            sheet: signal(None),
            cell: signal(None),
            clear: Task::new(),
            discard: Task::new(),
            gesture: stored(None),
            moved: stored(false),
        }
    }

    pub(super) fn reset(self) {
        self.moved.replace(false);
        self.load_chapters.cancel();
        self.load_heat.cancel();
        self.load_board.cancel();
        self.load_sheet.cancel();
        self.clear.cancel();
        self.discard.cancel();
        self.started.replace(false);
        self.chapters.set(None);
        self.heat.set(None);
        self.board.replace(None);
        self.fetching.replace(false);
        self.gesture.replace(None);
        self.drop_sheet();
    }

    fn drop_sheet(self) {
        self.loaded.replace(None);
        self.sheet.set(None);
        self.cell.set(None);
    }

    pub(super) fn can_hold(self) -> bool {
        self.gesture.get().is_some_and(|g| g.mode == Mode::Pending)
    }

    pub(super) fn suppress_click(self) -> bool {
        self.moved.replace(false)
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
        let duration = self.status.with_untracked(|s| s.duration_ms);
        self.shell.load(
            guide.load_heat,
            Priority::Background,
            move |app| Ok(heat.heat(app)?.and_then(|heat| graph(&heat, duration))),
            move |result| {
                if let Ok(Some(markup)) = result {
                    guide.heat.set(Some(ImageSrc::svg_markup(&markup)));
                }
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
            let resident = guide
                .loaded
                .with(|key| key.as_deref() == Some(frame.sheet.as_str()));
            let cell = resident.then_some((frame.column, frame.row));
            let load =
                (!resident && !guide.fetching.get()).then(|| (frame.sheet.clone(), board.grid()));
            Some((cell, load))
        });
        let (cell, load) = action.unwrap_or_default();
        guide.cell.set(cell);
        let Some((url, grid)) = load else { return };
        guide.fetching.replace(true);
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
                let key = url.as_str().to_owned();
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
                guide.loaded.replace(Some(key));
                guide.sheet.set(result.ok().map(|s| {
                    if cfg!(debug_assertions) {
                        log::info!("storyboard sheet={}x{}", s.width, s.height);
                    }
                    ImageSrc::rgba(s.width, s.height, s.rgba)
                }));
            }
            guide.fetching.replace(false);
            self.update_tile();
        });
    }

    pub(super) fn show_sample(self, target: u64, momentary: bool) {
        if self.scrub.get_untracked().is_none() {
            self.clear_hint.cancel();
            self.hint.set(None);
            self.guide.discard.cancel();
            self.reveal();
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
        if let Some(drag) = self.guide.gesture.replace(None)
            && drag.mode == Mode::Vertical
        {
            match drag.vertical {
                Some(Vertical::Level(level)) => level.cancel(self),
                Some(Vertical::Caption(_)) => self.caption_preview.set(None),
                None => {}
            }
        }
        if self.scrub.get_untracked().is_none() {
            return;
        }
        self.scrub.set(None);
        self.guide.cell.set(None);
        self.guide.discard.start(async move {
            timer(Duration::from_secs(12)).await;
            self.guide.load_sheet.cancel();
            self.guide.fetching.replace(false);
            self.guide.drop_sheet();
        });
        self.reveal();
    }

    // A bar gesture sets absolute time. On the video the movement is relative
    // to the position at touch down. Neither seeks the player on Move.
    pub(super) fn scrub_input(self, event: &TouchEvent, bar: Option<f32>, height: f32) {
        let guide = self.guide;
        if self.hold.touching() {
            if event.phase != TouchPhase::Move || event.points.len() != 1 {
                self.release_touch();
            }
            return;
        }
        let [point] = event.points.as_slice() else {
            guide.moved.replace(true);
            self.end_sample();
            return;
        };
        if event.phase == TouchPhase::Cancel {
            guide.moved.replace(true);
            self.end_sample();
            return;
        }
        if event.phase == TouchPhase::Start {
            self.cancel_hold();
            guide.moved.replace(false);
            let duration = self.status.with_untracked(|s| s.duration_ms);
            if duration == 0 {
                return;
            }
            guide.clear.cancel();
            self.end_sample();
            self.levels.clear();
            let width = bar.unwrap_or_else(|| self.width.get_untracked()).max(1.);
            let vertical = if bar.is_some() {
                None
            } else if let Some(drag) = self.start_caption_drag(point.location, width, height) {
                Some(Vertical::Caption(drag))
            } else {
                self.start_level(point.location.x.0 / width, height)
                    .map(Vertical::Level)
            };
            guide.gesture.replace(Some(Gesture {
                vertical,
                id: point.id,
                x: point.page.x.0,
                y: point.page.y.0,
                width,
                position: self.position(),
                duration,
                mode: if bar.is_some() {
                    Mode::Bar
                } else {
                    Mode::Pending
                },
            }));
        }
        let Some(mut gesture) = guide.gesture.get() else {
            return;
        };
        if gesture.id != point.id {
            self.end_sample();
            return;
        }
        let target = gesture.update(point.page.x.0, point.page.y.0, point.location.x.0);
        if gesture.mode != Mode::Pending {
            guide.moved.replace(true);
        }
        if gesture.mode == Mode::Vertical {
            let dy = point.page.y.0 - gesture.y;
            match gesture.vertical {
                Some(Vertical::Level(level)) => level.update(self, dy),
                Some(Vertical::Caption(drag)) => drag.update(self, dy),
                None => {}
            }
        }
        if event.phase == TouchPhase::End {
            guide.gesture.replace(None);
            if gesture.mode == Mode::Vertical {
                match gesture.vertical {
                    Some(Vertical::Level(_)) => self.levels.finish(),
                    Some(Vertical::Caption(_)) => self.finish_caption_drag(),
                    None => {}
                }
            }
            self.end_sample();
            if let Some(target) = target {
                self.command("seek", json!(target));
            }
        } else {
            guide.gesture.replace(Some(gesture));
            if let Some(target) = target {
                self.shell.keys.set(false);
                self.tool.set(None);
                self.show_sample(target, false);
            }
        }
    }

    pub(super) fn preview_mounted(self) -> bool {
        self.scrub.with(Option::is_some) || self.guide.sheet.with(Option::is_some)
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
            .child(
                view()
                    .max_w(relative(0.78))
                    .items_center()
                    .p(px(5.))
                    .gap(px(4.))
                    .rounded(px(tokens::radius::MD))
                    .bg(rgb(tokens::player::SCRIM).opacity(tokens::player::TV_DRAWER_ALPHA))
                    .border_1()
                    .border_color(tokens::hairline)
                    .child(dynamic(move || {
                        let src = guide.sheet.get()?;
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
                    }))
                    .child(
                        label(
                            move || caption.get(),
                            if self.shell.tv { 19. } else { 14. },
                            PRIMARY,
                        )
                        .max_w(relative(1.))
                        .mx(px(4.)),
                    ),
            )
    }

    pub(super) fn heat_strip(self, offset: f32) -> impl IntoElement {
        dynamic(move || {
            self.guide.heat.get().map(|picture| {
                image(picture)
                    .absolute()
                    .left_0()
                    .bottom(px(offset))
                    .h(px(if self.shell.tv { 19. } else { 15. }))
                    .w_full()
                    .object_fit(ResizeMode::Stretch)
                    .fade_duration(0_f32)
                    .pointer_events(PointerEvents::None)
            })
        })
    }

    pub(super) fn chapter_ticks(self) -> impl IntoElement {
        let duration = computed(move || self.status.with(|s| s.duration_ms / 1000));
        dynamic(move || {
            let total = duration.get() as f64;
            let state = self.guide.chapters.get()?.ok()?;
            if total <= 0. || state.is_empty() {
                return None;
            }
            let mut path = String::new();
            for chapter in state
                .iter()
                .filter(|c| c.start > 0. && c.start < total)
                .take(128)
            {
                let x = (chapter.start / total * 1000.).round() as u32;
                let _ = write!(&mut path, "M{x} 0v4");
            }
            if path.is_empty() {
                return None;
            }
            let markup = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="4" viewBox="0 0 1000 4" preserveAspectRatio="none"><path d="{path}" stroke="#081018" stroke-width="3"/></svg>"##
            );
            Some(
                image(ImageSrc::svg_markup(&markup))
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ResizeMode::Stretch)
                    .fade_duration(0_f32),
            )
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Bar,
    Pending,
    Relative,
    Vertical,
}

#[derive(Clone, Copy)]
enum Vertical {
    Level(levels::Drag),
    Caption(caption_drag::Drag),
}

#[derive(Clone, Copy)]
struct Gesture {
    vertical: Option<Vertical>,
    id: u32,
    width: f32,
    x: f32,
    y: f32,
    position: u64,
    duration: u64,
    mode: Mode,
}

impl Gesture {
    fn update(&mut self, x: f32, y: f32, local_x: f32) -> Option<u64> {
        let dx = x - self.x;
        let dy = y - self.y;
        if self.mode == Mode::Pending && dx.abs().max(dy.abs()) >= 14. {
            self.mode = if dx.abs() > dy.abs() * 1.2 {
                Mode::Relative
            } else {
                Mode::Vertical
            };
        }
        match self.mode {
            Mode::Bar => {
                Some(((local_x / self.width).clamp(0., 1.) as f64 * self.duration as f64) as u64)
            }
            Mode::Relative => {
                let span = self.duration.min(120_000);
                let delta = (dx / self.width * span as f32) as i64;
                Some(
                    self.position
                        .saturating_add_signed(delta)
                        .min(self.duration),
                )
            }
            Mode::Pending | Mode::Vertical => None,
        }
    }
}

fn graph(heat: &Heatmap, duration_ms: u64) -> Option<String> {
    let seconds = duration_ms as f64 / 1000.;
    let values = heat.points();
    let step = heat.interval();
    if seconds <= 0. || values.len() < 2 || step <= 0. {
        return None;
    }
    // Max-pool narrow peaks and retain gaps. Time comes from the API step,
    // independent of how many points the service provided.
    let bins = values.len().min(250);
    let mut heights = vec![0_u8; bins];
    for (at, value) in values.iter().copied().enumerate() {
        let x = (at as f64 * step / seconds * bins as f64) as usize;
        let Some(height) = heights.get_mut(x) else {
            break;
        };
        *height = (*height).max((value * 29.).round() as u8);
    }
    let mut path = "M0 30".to_owned();
    for (i, height) in heights.into_iter().enumerate() {
        let x = (i * 1000 + 500) / bins;
        let _ = write!(&mut path, "L{x} {}", 30 - height);
    }
    let alpha = tokens::player::HEATMAP_ALPHA;
    Some(format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="30" viewBox="0 0 1000 30" preserveAspectRatio="none"><path d="{path}L1000 30Z" fill="#a4d9ff" fill-opacity="{alpha:.2}"/></svg>"##
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(mode: Mode) -> Gesture {
        Gesture {
            vertical: None,
            id: 1,
            width: 1000.,
            x: 500.,
            y: 500.,
            position: 50_000,
            duration: 200_000,
            mode,
        }
    }

    #[test]
    fn gesture_locks_first_direction_and_uses_a_stable_origin() {
        let mut drag = input(Mode::Pending);
        assert_eq!(drag.update(510., 504., 12.), None);
        assert_eq!(drag.update(750., 504., 12.), Some(80_000));
        assert_eq!(drag.update(750., 0., 900.), Some(80_000));
        assert_eq!(drag.update(250., 0., 999.), Some(20_000));
        assert_eq!(drag.update(0., 0., 300.), Some(0));
        let mut vertical = input(Mode::Pending);
        assert_eq!(vertical.update(509., 525., 650.), None);
        assert_eq!(vertical.update(900., 512., 650.), None);
    }

    #[test]
    fn bar_clamps_to_media_and_short_clip_fits_a_swipe() {
        let mut bar = input(Mode::Bar);
        assert_eq!(bar.update(20., 0., -50.), Some(0));
        assert_eq!(bar.update(20., 0., 500.), Some(100_000));
        assert_eq!(bar.update(20., 0., 1003.), Some(200_000));
        let mut drag = Gesture {
            duration: 60_000,
            ..input(Mode::Pending)
        };
        assert_eq!(drag.update(250., 500., 100.), Some(35_000));
        assert_eq!(drag.update(890., 500., 100.), Some(60_000));
    }

    #[test]
    fn heat_graph_has_bounded_size_keeps_peaks_and_respects_early_end() {
        let mut samples = vec![0.; 25_000];
        samples[12_501] = 60.;
        let heat = Heatmap::normalize(0.1, samples).unwrap().unwrap();
        let graph = graph(&heat, 5_000_000).unwrap();
        assert_eq!(graph.matches('L').count(), 251);
        assert!(graph.contains("L250 1L") && graph.len() < 4096);
    }
}
