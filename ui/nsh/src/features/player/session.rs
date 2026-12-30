//! Shared playback session controller, stream lifecycle, input routing, and
//! hierarchical `More Tools` state. Zero duplicated business logic between
//! TV and Touch/Pointer chrome.

use super::*;
use crate::kit::player_chrome::{AUTO_HIDE_DELAY, QuickActionTile, ToolEntry, more_tools_key};
use crate::kit::sheet::sheet_key;
use app_core::pgc::SeasonKind;

const AUDIO_OUTPUT_FALLBACK: &str = "音频输出设备暂不可用，请检查输出设备后重试。";

impl Player {
    pub fn new(
        shell: Shell,
        detail: Stored<Arc<Detail>>,
        launch: Launch,
        locator_open: Memo<bool>,
        replace: impl Fn(nsh_client::catalog::Target, Option<Transfer>) + 'static,
        related: Signal<Vec<Card>>,
    ) -> Self {
        let Launch {
            playlist,
            start_audio,
            transfer,
            opened_from_drawer,
            returning,
            drawer,
        } = launch;
        let prefs = shell.preferences.get_untracked();
        let listen = start_audio && shell.caps.online_audio;
        let options = returning
            .as_ref()
            .or_else(|| transfer.as_ref().map(|t| &t.state));
        let starts_full = opened_from_drawer || shell.policy_untracked().player_starts_fullscreen();
        let full = transfer.as_ref().map_or_else(
            || {
                drawer.is_some()
                    || (returning.is_none() && (starts_full || detail.get().local().is_some()))
            },
            |t| t.full,
        );
        let play = transfer.as_ref().map_or_else(
            || {
                playlist
                    .queue
                    .with(|queue| queue.as_ref().is_some_and(|queue| queue.play_immediately()))
                    || listen
                    || prefs.autoplay
            },
            |t| t.intent != Intent::Pause && t.pause_by.is_none_or(|end| end > crate::media_now()),
        );
        let offline = detail.get().local().map(|local| local.key.kind);
        let locked =
            full && transfer.as_ref().is_some_and(|t| t.locked) && offline != Some(Kind::Audio);
        let on_start = media_core::playback::AutoFullscreen::new(
            (shell.policy_untracked().is_phone()
                || (prefs.enter_fullscreen && shell.policy_untracked().is_tablet()))
                && options.is_none()
                && !listen
                && !full,
        );
        let theater_only = shell.policy_untracked().is_tablet()
            && offline != Some(Kind::Audio)
            && matches!(
                detail.get().season_kind(),
                Some(SeasonKind::Anime | SeasonKind::Film)
            );
        let theater = theater_only || options.is_some_and(|o| o.theater);
        let initial_presentation = if full {
            Presentation::Fullscreen {
                return_to_theater: theater,
            }
        } else if theater {
            Presentation::Theater
        } else {
            Presentation::Inline { focused: true }
        };
        let presentation = signal(initial_presentation);
        let surface = signal(if locked {
            PlayerSurface::LockShield
        } else {
            PlayerSurface::None
        });
        let sidebar_open = signal(false);
        let p = Self {
            shell,
            theater_only,
            playlist,
            replace: stored(Rc::new(replace)),
            detail,
            offline,
            mode: signal(
                detail
                    .get()
                    .local()
                    .map_or(Mode::Video, |l| l.source.mode()),
            ),
            session: signal(SessionState::Idle),
            presentation,
            surface,
            chrome: ChromeVisibility::new(!locked),
            on_start: stored(on_start),
            restore_choices: stored(
                options
                    .and_then(|s| s.choices)
                    .or_else(|| listen.then(|| Choices::listening(prefs.quality))),
            ),
            related,
            behavior: signal(options.map_or(prefs.end_behavior, |s| s.behavior)),
            before_repeat: stored(None),
            trail: stored(options.map_or_else(Trail::default, |s| s.trail.clone())),
            order_changed: signal_with(None, SignalEquals::Never),
            locator_open,
            auto_transfer: stored(
                transfer
                    .as_ref()
                    .is_some_and(|t| t.intent == Intent::Advance),
            ),
            caption_bounds: stored(None),
            caption_preview: signal(None),
            captions: captions::State::new(
                options.map(|s| s.subtitle.clone()).unwrap_or_default(),
                returning.as_ref().map_or(0, |s| s.delay),
                options.map_or(prefs.caption_position, |s| s.caption_position),
                options.map_or(prefs.caption_scales(), |s| s.caption_scales),
                presentation,
            ),
            layers: layers::Layers::new(),
            reader: transcript::Reader::new(surface, sidebar_open),
            stall: Task::new(),
            request: Task::new(),
            source: signal(Value::Null),
            artwork: Task::new(),
            quality: signal(String::new()),
            access: signal(PlaybackAccess::Full),
            progress: stored(None),
            resume_check: Task::new(),
            review: stored(Default::default()),
            reviewing: stored(false),
            resume_notice: signal(None),
            notice_timer: Task::new(),
            watch: stored(None),
            rates: stored({
                let active =
                    options.map_or(prefs.rate_percent, |s| (s.speed * 100.).round() as u16);
                prefs.playback_rates(shell.tv, active)
            }),
            speed: signal(options.map_or(f64::from(prefs.rate_percent) / 100., |s| s.speed)),
            picture: signal(options.map_or_else(Picture::default, |s| s.picture)),
            sr_override: signal(None),
            source_aspect: signal(media_core::playback::ASPECT_RATIO),
            portrait: phone::Portrait::new(),
            video: element_ref(),
            part: signal(
                returning
                    .as_ref()
                    .map_or(NonZeroU32::MIN, |state| state.clip.number()),
            ),
            width: signal(640.),
            downloading: signal(false),
            lock: control_lock::ControlLock::new(locked),
            controls_height: signal(0.),
            tool: signal(None),
            statistics: statistics::Statistics::new(shell),
            sleep_menu: sleep_timer::Menu::new(shell, !detail.get().video.interactive),
            time: time::Tools::new(),
            levels: crate::features::output::Levels::new(
                shell,
                options.map_or(prefs.muted, |s| s.muted),
                options.and_then(|s| s.light),
            ),
            credits: credits::Credits::new(prefs.segments()),
            triggers: popover::Triggers::new(),
            menu_labels: stored(Vec::new()),
            stream_actions: stored(Vec::new()),
            checked: stored(None),
            item: signal(0),
            menu_list: element_ref(),
            menu_reveal: Task::new(),
            more_quick_actions: signal(Vec::new()),
            more_quick_ids: stored(Vec::new()),
            more_entries: signal(Vec::new()),
            more_actions: stored(Vec::new()),
            more_focus: signal(0),
            audio_delay_save: Task::new(),
            audio_delay_dirty: stored(None),
            exit_detail: stored(None),
            watch_later_complete: stored(None),
            watch_later_auto_removed: stored(false),
            compose: stored(None),
            reactions: stored(None),
            theater_toggle: stored(None),
            sidebar_open,
            open_subtitles: stored(None),
            danmaku: signal(options.map_or(prefs.danmaku, |s| s.danmaku.clone())),
            hint: signal(None),
            clear_hint: Task::new(),
            scrub: signal(None),
            guide: timeline::Guide::new(),
            watched: timeline::Watched::new(shell.watched_epoch.get_untracked()),
            cast: cast::CastState::new(),
            translation_task: Task::new(),
            story: story::Story::new(returning.as_ref().map(|p| &p.story)),
            hold: hold::Hold::new(),
        };
        shell.sleep.bind(move |wait| p.on_alarm(wait));
        p.listen_for_release();
        if shell.family == UiFamily::Phone {
            effect(move || {
                p.width.get();
                p.shell.ui_ctx.get();
                p.quality.get();
                if p.more_open_untracked() {
                    let at = p.more_focus.get_untracked();
                    let action = p
                        .more_actions
                        .with(|items| items.get(at).copied().flatten());
                    untracked(|| p.open_more_tools_at(action));
                }
            });
        }
        effect(move || {
            if !shell.can_rotate.get()
                && matches!(
                    p.tool.get_untracked(),
                    Some(Tool::Rotate | Tool::OrientationLock)
                )
            {
                p.tool.set(None);
            }
        });
        effect(move || {
            if p.audio_only() && p.shell.orientation_locked_untracked() {
                untracked(|| p.shell.release_orientation());
            }
        });
        effect(move || {
            if p.is_locked() && (p.has_error() || p.shell.in_pip.get()) {
                untracked(|| p.set_locked(false));
            }
        });
        effect(move || {
            if lifecycle() == Lifecycle::Background || p.shell.in_pip.get() {
                p.levels.flush_volume();
                p.on_start.with(|start| start.cancel());
                p.end_sample();
                p.credits.release();
                if p.surface.get().dismisses_on_background_or_pip() {
                    untracked(|| p.set_surface(PlayerSurface::None));
                }
            }
        });
        p.shell.refresh_cloud(false);
        effect(move || {
            p.shell.cloud.rules.get();
            if p.session_id().is_some() {
                untracked(|| p.comments_changed());
            }
        });
        if detail.get().video.interactive {
            p.listen_for_story();
        }
        spawn(async move {
            if full {
                crate::host::post(crate::host::FULLSCREEN, Value::Bool(true));
            }
            if let Some(previous) = returning {
                p.open_clip(previous.clip, previous.position, false);
                if let Some(saved) = drawer {
                    p.open_drawer(saved.tab);
                    p.tool
                        .set(saved.trigger.filter(|tool| p.toolbar().visible(*tool)));
                }
                return;
            }
            let detail = p.detail.get();
            match detail.start() {
                Ok(start) => {
                    p.session.set(SessionState::CheckingResume {
                        pause_on_open: false,
                    });
                    let client = p.shell.client.get();
                    p.resume_check.start(async move {
                        let (part, pos) = client
                            .resume_online(&detail, start, timer(nsh_client::watch::RESUME_TIMEOUT))
                            .await;
                        let is_resume_origin = detail.requested.start.is_none()
                            || p.playlist.queued()
                            || detail
                                .series()
                                .is_some_and(|series| series.info.viewing.start == Some(pos));
                        let pos = if is_resume_origin {
                            app_core::history::resumable_position(pos).unwrap_or_default()
                        } else {
                            pos
                        };
                        let play = play && !p.session.with_untracked(SessionState::pause_on_open);
                        p.open(part, pos, play);
                        if is_resume_origin
                            && detail.local().is_none()
                            && let Some(resumed) = app_core::history::resumable_position(pos)
                        {
                            p.resume_notice.set(Some(resumed.as_secs()));
                        }
                    });
                }
                Err(e) => {
                    p.session.set(SessionState::Failed {
                        clip: Clip::from(p.part.get_untracked()),
                        position_ms: 0,
                        catalog: None,
                        native: None,
                        error: PlaybackError::Retry(describe(&e)),
                    });
                }
            }
        });
        p
    }

    pub(super) fn set_surface(self, next: PlayerSurface) {
        let current = self.surface.get_untracked();
        if current == next {
            return;
        }
        match current {
            PlayerSurface::LockShield => self.lock.set(false),
            PlayerSurface::SleepTimer => self.sleep_menu.dismiss(),
            PlayerSurface::Statistics => self.statistics.close(),
            PlayerSurface::Menu {
                kind: Menu::Time, ..
            } => {
                if !matches!(
                    next,
                    PlayerSurface::Menu {
                        kind: Menu::Time,
                        ..
                    }
                ) {
                    self.time.close();
                }
                if !matches!(next, PlayerSurface::Menu { .. }) {
                    self.triggers.pin();
                }
            }
            PlayerSurface::Menu {
                kind: Menu::Sound, ..
            } => {
                if !matches!(
                    next,
                    PlayerSurface::Menu {
                        kind: Menu::Sound,
                        ..
                    }
                ) {
                    self.levels.flush_volume();
                }
                if !matches!(next, PlayerSurface::Menu { .. }) {
                    self.triggers.pin();
                }
            }
            PlayerSurface::Menu { .. } => {
                if !matches!(next, PlayerSurface::Menu { .. }) {
                    self.triggers.pin();
                }
            }
            PlayerSurface::Transcript { .. } => {
                self.reader.load.cancel();
                self.reader.document.set(None);
                self.reader.input.blur();
                self.reader.reset();
                dismiss_keyboard();
            }
            PlayerSurface::Story => {
                self.story.close_panel();
            }
            PlayerSurface::None
            | PlayerSurface::Settings
            | PlayerSurface::Cast
            | PlayerSurface::MoreTools
            | PlayerSurface::Drawer(_) => {}
        }
        self.surface.set(next);
        match next {
            PlayerSurface::None => {}
            PlayerSurface::LockShield => {
                self.cancel_hold();
                self.end_sample();
                self.levels.clear();
                self.chrome.hide();
                self.clear_hint.cancel();
                self.hint.set(None);
                self.tool.set(None);
                self.lock.set(true);
            }
            PlayerSurface::Settings => {
                self.chrome.pin();
            }
            PlayerSurface::Story => {
                self.cancel_hold();
                self.end_sample();
                self.levels.clear();
                self.stall.cancel();
                self.tool.set(None);
                self.chrome.hide();
            }
            PlayerSurface::SleepTimer => {
                self.chrome.cancel_timer();
                self.levels.clear();
                self.end_sample();
                self.sleep_menu.show();
            }
            PlayerSurface::Statistics => {
                self.chrome.cancel_timer();
                self.levels.clear();
                self.end_sample();
                self.statistics.open(self.video);
            }
            PlayerSurface::Cast => {
                self.cancel_hold();
                self.chrome.cancel_timer();
                self.levels.clear();
                self.end_sample();
            }
            PlayerSurface::MoreTools => {
                self.cancel_hold();
                self.stall.cancel();
                self.end_sample();
                self.levels.clear();
                if self.use_popover() {
                    self.chrome.pin();
                } else {
                    self.chrome.cancel_timer();
                }
            }
            PlayerSurface::Drawer(_) => {
                self.chrome.cancel_timer();
            }
            PlayerSurface::Menu { .. } => {
                self.cancel_hold();
                self.stall.cancel();
                self.end_sample();
                self.levels.clear();
            }
            PlayerSurface::Transcript { .. } => {
                self.tool.set(None);
            }
        }
    }

    pub(in crate::features) fn bind_exit(self, on_exit: impl Fn() + 'static) {
        self.exit_detail.replace(Some(Rc::new(on_exit)));
    }

    pub(in crate::features) fn bind_watch_later_complete(
        self,
        on_complete: impl Fn(bool) + 'static,
    ) {
        self.watch_later_complete
            .replace(Some(Rc::new(on_complete)));
    }

    pub(super) fn trigger_exit_detail(self) {
        if let Some(cb) = self.exit_detail.get() {
            cb();
        }
    }

    pub(in crate::features) fn on_blur_inline(self) {
        if matches!(
            self.presentation.get_untracked(),
            Presentation::Inline { .. }
        ) {
            self.presentation
                .set(Presentation::Inline { focused: false });
        }
        if !self.is_fullscreen_untracked() && self.shell.policy_untracked().is_tv() {
            self.tool.set(None);
            self.chrome.hide();
        }
    }

    pub(in crate::features) fn on_focus_inline(self) {
        if matches!(
            self.presentation.get_untracked(),
            Presentation::Inline { .. }
        ) {
            self.presentation
                .set(Presentation::Inline { focused: true });
        }
        if !self.is_fullscreen_untracked() && self.shell.policy_untracked().is_tv() {
            self.reveal();
        }
    }

    pub(super) fn open(self, part: NonZeroU32, position: Duration, autoplay: bool) {
        self.story.restart();
        self.open_clip(Clip::from(part), position, autoplay);
    }

    pub(in crate::features) fn reload_video(self) {
        if self.has_error_untracked() {
            self.command("play", Value::Null);
            return;
        }
        self.open_clip(
            self.active_clip(),
            Duration::from_millis(self.position()),
            self.session
                .with_untracked(|state| state.is_requested() || state.is_playing()),
        );
    }

    pub(in crate::features) fn active_clip(self) -> Clip {
        self.session
            .with_untracked(SessionState::active_clip)
            .unwrap_or_else(|| Clip::from(self.part.get_untracked()))
    }

    pub(super) fn reset_media(self, part: NonZeroU32) {
        self.cancel_hold();
        self.end_sample();
        self.levels.clear();
        let keep_lock = self.is_locked_untracked();
        if !keep_lock {
            self.set_surface(PlayerSurface::None);
        }
        self.shell.sleep.cancel_waiting();
        self.resume_check.cancel();
        self.translation_task.cancel();
        self.persist();
        self.flush_watched(true);
        if let Some(mut watch) = self.watch.replace(None) {
            watch.flush();
        }
        let changed = self.part.get_untracked() != part;
        if changed {
            self.end_cast();
            self.watched.reset();
        }
        if changed && self.session_id().is_some() {
            self.on_start.with(|start| start.cancel());
        }
        self.source.set(Value::Null);
        self.artwork.cancel();
        self.stall.cancel();
        self.restore_choices.replace(self.choices());
        self.session.set(SessionState::Idle);
        self.progress.replace(None);
        self.notice_timer.cancel();
        self.resume_notice.set(None);
        self.review.replace(Default::default());
        let queued_review = self
            .playlist
            .queue
            .with(|queue| queue.as_ref().is_some_and(|queue| queue.reviewing()));
        self.reviewing
            .replace(queued_review || self.detail.get().reviewing(part));
        self.access.set(PlaybackAccess::Full);
        self.watch_later_auto_removed.replace(false);
        self.credits.reset(changed);
        self.part.set(part);
        self.downloading.set(false);
        if keep_lock {
            self.chrome.hide();
        } else {
            self.chrome.pin();
        }
        self.layers.reset();
        self.captions.reset();
        self.scrub.set(None);
        self.guide.reset();
        self.story.clear();
    }

    pub(super) fn open_clip(self, clip: Clip, position: Duration, autoplay: bool) {
        self.reset_media(clip.number());
        let video = self.detail.get();
        if let Some(local) = video.local() {
            let mut source = local.source.clone();
            source.position = position;
            self.present_session(clip, None, source, autoplay);
            return;
        }
        let position_ms = position.as_millis() as u64;
        self.session.set(SessionState::Resolving {
            clip: clip.clone(),
            position_ms,
            autoplay,
            pause_on_open: false,
        });
        let network = self.shell.client.get().network();
        let streams = self
            .shell
            .preferences
            .with_untracked(|p| p.streams_for(&self.shell.codecs.get(), network));
        let choices = self.restore_choices.get();
        let resolving_clip = clip.clone();
        self.shell.load(
            self.request,
            Priority::Playback,
            move |app| {
                let mut playback = Playback::open(app, &video, clip, streams, choices)?;
                if choices.is_some_and(Choices::audio_only) && !playback.audio_only() {
                    return Ok(None);
                }
                let src = playback.source(position)?;
                Ok(Some((playback, src)))
            },
            move |result| match result {
                Ok(None) => {
                    self.mode.set(Mode::Audio);
                    self.session.set(SessionState::Failed {
                        clip: resolving_clip,
                        position_ms,
                        catalog: None,
                        native: None,
                        error: PlaybackError::NeedsVideo,
                    });
                }
                Ok(Some((playback, source))) => {
                    if app_core::history::resumable_position(source.position).is_none() {
                        self.resume_notice.set(None);
                    }
                    let clip = playback.clip().clone();
                    let should_play = self.session.with_untracked(SessionState::is_requested);
                    self.present_session(
                        clip,
                        Some(Rc::new(RefCell::new(playback))),
                        source,
                        should_play,
                    );
                    self.load_community();
                }
                Err(e) => {
                    log::warn!("resolve media: {}", e.diagnostic());
                    self.session.set(SessionState::Failed {
                        clip: resolving_clip,
                        position_ms,
                        catalog: None,
                        native: None,
                        error: PlaybackError::Retry(describe(&e)),
                    });
                }
            },
        );
    }

    pub fn change_part(self, number: NonZeroU32) {
        if self.part.get_untracked() != number {
            let detail = self.detail.get();
            let position = detail
                .part_history
                .part_resume(&detail.video, Some(number))
                .and_then(|point| app_core::history::resumable_position(point.position))
                .unwrap_or(Duration::ZERO);
            self.open(number, position, true);
        }
    }

    pub(super) fn present(self, source: Source, playing: bool) {
        let clip = self.active_clip();
        let catalog = self.session.with_untracked(SessionState::catalog);
        self.present_session(clip, catalog, source, playing);
    }

    pub(super) fn present_session(
        self,
        clip: Clip,
        catalog: Option<Rc<RefCell<Playback>>>,
        source: Source,
        playing: bool,
    ) {
        self.cancel_hold();
        let mode = source.mode();
        if self.mode.get_untracked() != mode {
            self.mode.set(mode);
            self.layers.reset();
            self.captions.reset();
            self.guide.reset();
            self.levels.clear();
            self.tool.set(None);
            self.chrome.pin();
            if mode.audio_only() {
                self.on_start.with(|start| start.cancel());
                if self.is_locked_untracked() {
                    self.set_surface(PlayerSurface::None);
                }
                if self.is_fullscreen_untracked() && !self.shell.policy_untracked().is_tv() {
                    self.set_full(false);
                }
            }
        }
        if self.surface.get_untracked() == PlayerSurface::Statistics {
            self.set_surface(PlayerSurface::None);
        }
        self.stall.cancel();
        let hold = self.auto_transfer.replace(false) && source.access.is_limited();
        let pause_on_open = self.session.with_untracked(SessionState::pause_on_open);
        let playing = !pause_on_open && playing && !hold;
        if hold {
            self.message(match source.access {
                PlaybackAccess::Partial {
                    reason: app_core::streams::PartialReason::Unknown,
                    ..
                } => "下一集片源不完整，按播放继续",
                _ => "下一集仅可试看，按播放继续",
            });
        }
        let id = self.shell.next_session();
        self.caption_bounds.replace(None);
        self.end_sample();
        self.access.set(source.access);
        if source.access.is_limited() {
            self.watch.replace(None);
        } else if self.watch.with(|watch| watch.is_none()) {
            self.watch.replace(
                self.shell
                    .client
                    .get()
                    .track_watch(&self.detail.get(), self.part.get_untracked()),
            );
        }
        let position_ms = source.position.as_millis() as u64;
        self.session.set(SessionState::Active {
            session_id: id,
            clip: clip.clone(),
            catalog,
            native: NativeStatus::initial(id, position_ms, playing),
            pending_seek: None,
        });
        let detail = self.detail.get();
        self.story
            .title
            .set(clip.scene().and_then(|s| s.title().map(str::to_owned)));
        let expected = match source.access {
            PlaybackAccess::Partial { available, .. } => Some(available),
            _ => clip.expected(&detail),
        };
        let audio_only = mode.audio_only();
        let hardware_decode = if audio_only {
            media_core::playback::HardwareDecode::Auto
        } else {
            self.shell.preferences.with_untracked(|p| p.hardware_decode)
        };
        let super_resolution = if audio_only {
            media_core::playback::SuperResolution::Off
        } else {
            self.active_super_resolution()
        };
        let mut props = json!({
            "id": id, "video": source.video, "audio": source.audio,
            "expectedMs": expected.map_or(0, |d| d.as_millis() as u64),
            "preview": matches!(source.access, PlaybackAccess::Preview { .. }),
            "audioOnly": audio_only,
            "hardwareDecode": nsh_client::preferences::hardware_decode_wire(hardware_decode),
            "superResolution": nsh_client::preferences::super_resolution_wire(super_resolution),
            "hdr": !audio_only,
            "hdrContent": !audio_only && source.hdr,
            "positionMs": position_ms,
            "playing": playing, "speed": self.speed.get_untracked(),
            "muted": self.levels.muted.get_untracked(),
            "limitMs": source.access.preview_limit().map_or(0, |d| d.as_millis() as u64)
        });
        if !audio_only {
            if let Some(height) = source.source_height {
                props["sourceHeight"] = json!(height);
            }
            if let Some(fps) = source.source_fps {
                props["sourceFps"] = json!(fps);
            }
        }
        let publish = self
            .shell
            .media_options(&mut props, detail.records_progress(), || {
                self.playback_title()
            });
        self.artwork.cancel();
        if publish && !self.shell.tv {
            props["artist"] = json!(detail.video.owner);
            if let Some(address) = self.public_address(None) {
                props["shareUrl"] = json!(address);
            }
            if detail.local().is_none()
                && let Some(cover) = detail.video.cover.clone()
            {
                self.shell.load(
                    self.artwork,
                    Priority::Cover,
                    move |app| nsh_client::media_artwork::load(app, &cover),
                    move |result| {
                        if let Ok(Some(jpeg)) = result
                            && self.source.with_untracked(|v| v["id"] == id)
                        {
                            self.video
                                .command("mediaArtwork", json!({"id":id,"jpeg":jpeg}));
                        }
                    },
                );
            }
        }
        self.shell.vod_tuning_options(&mut props, &source);
        self.quality.set(source.quality);
        self.media_navigation(&mut props);
        if let Some(kind) = self.offline {
            props["segments"] = json!(source.segments);
            log::info!(
                "offline playback kind={kind:?} parts={}",
                source.segments.len().max(1)
            );
        } else {
            props["referer"] = json!(source.referer);
            props["userAgent"] = json!(self.shell.client.get().user_agent());
        }
        self.source.set(props);
        if self.shell.family == UiFamily::Phone && self.active_menu_untracked() == Some(Menu::Video)
        {
            self.show_menu(Menu::Video);
        }
        log::info!(
            "source id={id} video={} audio={}",
            source.video.len(),
            source.audio.len()
        );
        if !self.audio_only() {
            self.prepare_watched(position_ms as f64 / 1000.);
            self.prepare_layers();
        }
    }

    pub(in crate::features) fn audio_only(self) -> bool {
        self.mode.get().audio_only()
    }

    pub(super) fn status(self, event: &NativeEvent) {
        if event.name.as_ref() == "systemBrightness" {
            self.levels.follow_system_light();
            return;
        }
        if event.name.as_ref() == "captionBounds" {
            self.caption_rect(&event.data);
            return;
        }
        if event.name.as_ref() == "screenshot"
            && let Some(active_id) = self.session_id()
            && event.data.get("id").and_then(Value::as_i64) == Some(active_id)
        {
            let ok = event.data.get("ok").and_then(Value::as_bool) == Some(true);
            let detail = event
                .data
                .get("message")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            self.message(match (ok, detail) {
                (true, Some(msg)) => msg.to_owned(),
                (true, None) => "截图已保存".to_owned(),
                (false, Some(msg)) => format!("截图失败：{msg}"),
                (false, None) => "截图失败".to_owned(),
            });
            return;
        }
        if event.name.as_ref() == "backgroundUnavailable"
            && let Some(active_id) = self.session_id()
            && event.data.get("id").and_then(Value::as_i64) == Some(active_id)
        {
            self.message("未能开启后台播放，请在前台暂停后继续播放以重试");
            return;
        }
        if event.name.as_ref() == "statistics" {
            self.statistics.receive(
                &event.data,
                self.session_id().unwrap_or(0),
                self.audio_only(),
                |candidate| {
                    self.with_catalog(|c| c.map(|p| p.manifest(candidate)).unwrap_or_default())
                },
            );
            return;
        }
        if event.name.as_ref() == "skip"
            && let Some(active_id) = self.session_id()
            && event.data.get("id").and_then(Value::as_i64) == Some(active_id)
            && !self.shell.in_pip.get_untracked()
            && !self.downloading.get_untracked()
            && !self.locator_open.get()
            && !self.story.open()
        {
            match event.data.get("direction").and_then(Value::as_str) {
                Some("previous") => self.step(Move::Previous),
                Some("next") => self.step(Move::Next),
                _ => {}
            }
            return;
        }
        if event.name.as_ref() != "status" {
            return;
        }
        let Ok(raw) = RawStatus::deserialize(&event.data) else {
            log::warn!("invalid media status");
            return;
        };
        let next = NativeStatus::from(raw);
        let Some((active_id, clip, catalog, old, pending_seek)) =
            self.session.with_untracked(|state| match state {
                SessionState::Active {
                    session_id,
                    clip,
                    catalog,
                    native,
                    pending_seek,
                } if *session_id == next.id && next.id != 0 => Some((
                    *session_id,
                    clip.clone(),
                    catalog.clone(),
                    native.clone(),
                    *pending_seek,
                )),
                SessionState::Active { .. }
                | SessionState::Idle
                | SessionState::CheckingResume { .. }
                | SessionState::Resolving { .. }
                | SessionState::Failed { .. } => None,
            })
        else {
            return;
        };
        if !next.foreground || next.is_released() || next.is_ended() || next.is_error() {
            self.cancel_hold();
        } else {
            self.sync_hold_playing(next.playing || next.requested);
        }
        if cfg!(debug_assertions) && next.speed > 0. && old.speed != next.speed {
            log::info!(
                "media rate id={} speed={} position={}",
                next.id,
                next.speed,
                next.position_ms
            );
        }
        let had_output = old.output_ready();
        let was_playing = old.playing;
        let old_ended = old.is_ended();
        let old_phase_label = old.phase_label();
        if let NativeState::Error {
            category: NativeErrorCategory::AudioOutput,
            ref message,
            ..
        } = next.state
        {
            self.stall.cancel();
            let message = message
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| AUDIO_OUTPUT_FALLBACK.to_owned());
            self.credits.release();
            let position_ms = next.position_ms;
            self.session.set(SessionState::Failed {
                clip,
                position_ms,
                catalog,
                native: Some(next),
                error: PlaybackError::AudioOutput(message),
            });
            self.reveal();
            return;
        }
        if !self.downloading.get_untracked() && self.observe_recovery(was_playing, &next) {
            return;
        }
        if next.output_ready() && !had_output && !next.is_released() && !next.is_error() {
            self.with_catalog_mut(|session| {
                if let Some(playback) = session {
                    playback.confirm(next.candidate as usize);
                    if self.shell.policy_untracked().is_tablet()
                        && self.shell.preferences.with_untracked(|p| p.remember())
                    {
                        let sample = playback.cdn_sample(&self.detail.get());
                        self.shell.cdn_sample.replace(sample);
                    }
                }
            });
        }
        if next.audio_ready && !had_output {
            log::info!("audio ready id={} candidate={}", next.id, next.candidate);
        }
        if next.first_frame && !had_output {
            log::info!(
                "first frame id={} ms={} size={}x{} decoder={} candidate={}",
                next.id,
                next.first_frame_ms,
                next.width,
                next.height,
                next.decoder,
                next.candidate
            );
        }
        if next.phase_label() != old_phase_label || next.playing != was_playing {
            self.with_catalog_mut(|session| {
                if let Some(playback) = session {
                    playback.update(&next.playback_phase());
                }
            });
            log::info!(
                "media id={} {} playing={} position={} duration={} dropped={} released={}",
                next.id,
                next.phase_label(),
                next.playing,
                next.position_ms,
                next.duration_ms,
                next.dropped_frames,
                next.is_released()
            );
        }
        if let NativeState::Error {
            message: Some(ref message),
            ..
        } = next.state
        {
            let position_ms = next.position_ms;
            let error = PlaybackError::Retry(message.clone());
            self.credits.release();
            self.session.set(SessionState::Failed {
                clip,
                position_ms,
                catalog,
                native: Some(next),
                error,
            });
            self.reveal();
            return;
        }
        let play = next.playing;
        let ended = next.is_ended();
        let visible = next.foreground;
        let position = next.position_ms;
        let ready = next.output_ready();
        let released = next.is_released();
        let next_pending_seek = if pending_seek
            .is_some_and(|seek| released || ended || seek.projected(position, now()) == position)
        {
            None
        } else {
            pending_seek
        };
        if next.width > 0 && next.height > 0 && !released {
            let pixel = if next.pixel_ratio.is_finite() && next.pixel_ratio > 0. {
                next.pixel_ratio
            } else {
                1.
            };
            self.source_aspect
                .set(next.width as f32 * pixel / next.height as f32);
        }
        if ready && !had_output && self.resume_notice.get_untracked().is_some() {
            self.notice_timer.start(async move {
                timer(Duration::from_millis(3500)).await;
                self.resume_notice.set(None);
            });
        }
        self.review.with(|review| {
            review.observe(
                crate::media_now(),
                &next.playback_phase(),
                (ready && next_pending_seek.is_none() && !released)
                    .then(|| Duration::from_millis(position)),
                next.external_seek_revision,
                next.speed,
            )
        });
        let confirmed_position =
            ready && next_pending_seek.is_none() && !released && !next.is_error();
        self.observe_watched(&next, confirmed_position);
        self.watch.with(|watch| {
            let Some(watch) = watch else { return };
            if self.protected_review() {
                return;
            }
            if old.external_seek_revision != next.external_seek_revision {
                watch.sought();
            }
            let confirmed = (ready && next_pending_seek.is_none() && !next.is_error())
                .then(|| Duration::from_millis(position));
            watch.observe(
                &next.playback_phase(),
                confirmed,
                Duration::from_millis(next.duration_ms),
                next.speed,
            );
            if released {
                watch.flush();
            }
        });
        let policy = self.shell.policy_untracked();
        let fullscreen = ready
            && !released
            && visible
            && (!policy.is_phone() || (next.width > 0 && next.height > 0))
            && self
                .on_start
                .with(|start| start.take_on_start(&next.playback_phase()));
        let start_background = self.shell.caps.background_audio
            && next.playing_audio_in_foreground()
            && !next.background_audio
            && !old.playing_audio_in_foreground()
            && self.mode.get_untracked().audio_only()
            && untracked(lifecycle) != Lifecycle::Background;
        let duration_ms = next.duration_ms;
        self.session.set(SessionState::Active {
            session_id: active_id,
            clip,
            catalog,
            native: next,
            pending_seek: next_pending_seek,
        });
        if start_background {
            self.video.command("backgroundAudio", json!(active_id));
        }
        if !released && duration_ms > 0 {
            self.sync_heat(duration_ms);
        }
        if fullscreen
            && self.can_auto_fullscreen()
            && (policy.is_tablet()
                || (policy.auto_fullscreen_on_portrait(untracked(|| self.inline_aspect()))
                    && untracked(|| keyboard_height().0 <= policy.safe_area.bottom)))
        {
            self.set_full(true);
        }
        if old_ended && !ended {
            self.credits.seek_started();
        }
        if ready && !released && visible && !ended {
            if !had_output
                && self.hint.get_untracked().is_none()
                && let Some(source) =
                    ui_model::format::PartialSource::from_access(self.access.get_untracked())
                && !source.is_supporter_preview()
            {
                self.message(source.notice());
            }
            self.check_credits();
        } else if released || ended || !visible {
            self.credits.release();
        }
        if play != was_playing || ready != had_output {
            self.reveal();
        }
        if ready {
            if released
                || ended
                || play != was_playing
                || self
                    .progress
                    .get()
                    .is_none_or(|(t, _)| position.abs_diff(t) >= 10_000)
            {
                self.persist();
            }
            let interaction = self.sync_story();
            let stop = ended && !old_ended && !interaction && self.shell.sleep.stop_at_end();
            if stop {
                if visible
                    && !released
                    && !self.access.get_untracked().is_limited()
                    && !self.shell.in_pip.get_untracked()
                    && untracked(lifecycle) != Lifecycle::Background
                    && !self.has_error_untracked()
                {
                    self.maybe_auto_remove_watch_later(&nsh_client::playlist::Finish::Stop, false);
                }
                self.stop_at_end();
                self.message("本集已播完，定时结束");
            }
            if ended
                && visible
                && !stop
                && !interaction
                && !old_ended
                && !self.downloading.get_untracked()
                && !self.locator_open.get()
                && self.active_menu_untracked() != Some(Menu::Time)
                && !self.access.get_untracked().is_limited()
                && !released
                && !self.shell.in_pip.get_untracked()
                && untracked(lifecycle) != Lifecycle::Background
                && !self.has_error_untracked()
            {
                self.finished();
            }
            if !released && !ended && !self.audio_only() {
                self.check_layers(position);
                if !had_output && untracked(lifecycle) != Lifecycle::Background {
                    self.prepare_guide();
                }
            }
        }
    }

    pub(super) fn playback_title(self) -> String {
        let detail = self.detail.get();
        let video = &detail.video;
        if video.interactive {
            return self.story_title(&video.title);
        }
        if video.parts.len() > 1
            && let Ok(part) = video.part(Some(self.part.get()))
        {
            if self.shell.policy_untracked().is_tablet() {
                return ui_model::playlist::title_with_suffix(&video.title, Some(&part.title));
            }
            let name = ui_model::playlist::title_with_suffix(&part.title, Some(&video.title));
            return format!("P{} · {name}", part.number);
        }
        video.title.clone()
    }

    pub(in crate::features) fn display_title(self) -> String {
        let title = self.playback_title();
        if self.detail.get().records_progress() {
            title
        } else {
            format!("不记进度 · {title}")
        }
    }

    fn protected_review(self) -> bool {
        self.reviewing.get() && !self.review.with(|review| review.committed())
    }

    pub fn persist(self) {
        if !self.detail.get().records_progress()
            || self.access.get_untracked().is_limited()
            || self.detail.get().video.interactive
        {
            return;
        }
        let Some((position, completed)) = self.session.with_untracked(|state| match state {
            SessionState::Active { native, .. } if native.output_ready() && !native.is_error() => {
                Some((native.position_ms, native.is_ended()))
            }
            SessionState::Active { .. }
            | SessionState::Idle
            | SessionState::CheckingResume { .. }
            | SessionState::Resolving { .. }
            | SessionState::Failed { .. } => None,
        }) else {
            return;
        };
        if self.progress.get() == Some((position, completed)) {
            return;
        }
        let detail = self.detail.get();
        let part = self.part.get_untracked();
        let client = self.shell.client.get();
        let queue_client = client.clone();
        let review = self.protected_review();
        let result = client.save(move |app| {
            if let Some(local) = detail.local() {
                if let (Some(queue), Some(recording)) = (queue_client.downloads(), detail.recording)
                {
                    queue.save_position(
                        &local.key,
                        if completed { 0 } else { position },
                        recording,
                    )?;
                }
                return Ok(());
            }
            let Some(identity) = detail.history else {
                return Ok(());
            };
            nsh_client::history::save_progress(
                app,
                identity,
                &detail,
                part,
                Duration::from_millis(position),
                completed,
                review,
            )
        });
        if result.is_ok() {
            self.progress.replace(Some((position, completed)));
        }
    }

    pub(in crate::features) fn message(self, s: impl Into<String>) {
        self.end_sample();
        self.levels.clear();
        self.hint.set(Some(s.into()));
        self.clear_hint.start(async move {
            timer(Duration::from_millis(1300)).await;
            self.hint.set(None);
        });
    }

    pub(in crate::features) fn position(self) -> u64 {
        self.session.with_untracked(|state| {
            let reported = state.position_ms();
            state
                .pending_seek()
                .map_or(reported, |seek| seek.projected(reported, now()))
        })
    }

    pub(super) fn set_locked(self, locked: bool) {
        if self.is_locked_untracked() == locked
            || (locked
                && (!self.is_fullscreen_untracked() || self.audio_only() || self.selecting()))
        {
            return;
        }
        if locked {
            self.set_surface(PlayerSurface::LockShield);
        } else {
            self.set_surface(PlayerSurface::None);
            self.reveal();
        }
    }

    pub(super) fn reveal(self) {
        if self.is_locked_untracked() {
            return;
        }
        if !self.audio_only()
            && self.is_playing_untracked()
            && self.tool.get_untracked().is_none()
            && !self.surface.get_untracked().blocks_auto_hide()
        {
            self.chrome.auto_hide(AUTO_HIDE_DELAY, move || {
                self.scrub.get_untracked().is_none()
            });
        } else {
            self.chrome.pin();
        }
    }

    pub(super) fn command(self, action: &str, value: Value) {
        self.cancel_hold();
        if matches!(action, "seek" | "pause" | "toggle" | "stop") {
            self.stall.cancel();
        }
        if matches!(action, "pause" | "stop")
            && self.session.with_untracked(|state| {
                matches!(
                    state,
                    SessionState::Idle
                        | SessionState::CheckingResume { .. }
                        | SessionState::Resolving { .. }
                )
            })
        {
            self.session.update(|state| {
                state.request_pause_before_open();
            });
            return;
        }
        if matches!(action, "play" | "toggle")
            && self.session.with_untracked(|state| {
                matches!(
                    state,
                    SessionState::CheckingResume { .. } | SessionState::Resolving { .. }
                )
            })
        {
            let toggle = action == "toggle";
            self.session.update(|state| {
                state.request_play_before_open(toggle);
            });
            self.reveal();
            return;
        }
        if matches!(action, "play" | "toggle")
            && let Some(error) = self.session.with_untracked(SessionState::error)
        {
            if error == PlaybackError::NeedsVideo {
                self.restore_choices
                    .with(|saved| *saved = saved.map(Choices::return_to_video));
            }
            self.open_clip(
                self.active_clip(),
                Duration::from_millis(self.position()),
                true,
            );
            return;
        }
        if action == "seek"
            && let Some(target) = value.as_u64()
        {
            self.credits.seek_started();
            self.watched
                .tracker
                .with(nsh_client::watched::Tracker::seek_started);
            self.watch.with(|watch| {
                if let Some(watch) = watch {
                    watch.sought();
                }
            });
            self.session.update(|state| {
                if let SessionState::Active { pending_seek, .. } = state {
                    *pending_seek = Some(PendingSeek {
                        target,
                        requested: now(),
                    });
                }
            });
        }
        self.video.command(action, value);
        self.reveal();
    }

    pub(super) fn seek_step(self, forward: bool) {
        let delta = self
            .shell
            .preferences
            .with_untracked(|p| 1000 * i64::from(p.skip_seconds));
        self.seek(if forward { delta } else { -delta });
    }

    pub(super) fn seek(self, delta: i64) {
        let duration = self.duration_ms_untracked();
        if duration == 0 {
            return;
        }
        let target = self.position().saturating_add_signed(delta).min(duration);
        self.command("seek", json!(target));
        self.show_sample(target, true);
    }

    fn can_auto_fullscreen(self) -> bool {
        !self.audio_only()
            && !self.shell.in_pip.get_untracked()
            && untracked(lifecycle) != Lifecycle::Background
            && !self.downloading.get_untracked()
            && !self.selecting()
            && !self.has_error_untracked()
    }

    pub(super) fn stop_at_end(self) {
        if self.is_fullscreen_untracked()
            && self.shell.policy_untracked().is_tablet()
            && self.shell.preferences.with_untracked(|p| p.exit_fullscreen)
            && self.with_native_untracked(|s| s.is_some_and(|s| s.foreground && !s.is_released()))
            && self.can_auto_fullscreen()
        {
            self.set_full(false);
        } else {
            self.set_locked(false);
        }
    }

    pub(super) fn toggle_fullscreen(self) {
        self.set_full(!self.is_fullscreen_untracked());
    }

    pub(in crate::features) fn pause_for_overlay(self) {
        self.command("pause", Value::Null);
    }

    #[cfg(test)]
    pub(in crate::features) fn set_active_for_test(self, mode: Mode) {
        self.mode.set(mode);
        self.request.cancel();
        self.resume_check.cancel();
        let clip = self.active_clip();
        let mut native = NativeStatus::initial(1, 0, true);
        native.state = NativeState::Playing;
        native.foreground = true;
        native.first_frame = !mode.audio_only();
        native.duration_ms = 300_000;
        native.width = 1920;
        native.height = 1080;
        self.session.set(SessionState::Active {
            session_id: 1,
            clip,
            catalog: None,
            native,
            pending_seek: None,
        });
    }

    pub(in crate::features) fn set_full(self, yes: bool) {
        self.on_start.with(|start| start.cancel());
        self.cancel_hold();
        match self.surface.get_untracked() {
            PlayerSurface::LockShield | PlayerSurface::Drawer(_) | PlayerSurface::MoreTools => {
                self.set_surface(PlayerSurface::None);
            }
            PlayerSurface::Transcript { .. } if yes => {
                self.set_surface(PlayerSurface::None);
            }
            PlayerSurface::None
            | PlayerSurface::Settings
            | PlayerSurface::Story
            | PlayerSurface::SleepTimer
            | PlayerSurface::Statistics
            | PlayerSurface::Cast
            | PlayerSurface::Menu { .. }
            | PlayerSurface::Transcript { .. } => {}
        }
        self.end_sample();
        let current = self.presentation.get_untracked();
        let next = if yes {
            current.enter_fullscreen()
        } else {
            current.exit_fullscreen()
        };
        self.presentation.set(next);
        if !self.audio_only()
            && (self.danmaku.get_untracked().enabled()
                || self.captions.content.with_untracked(Option::is_some))
        {
            self.draw_layers(self.position());
        }
        let policy = self.shell.policy_untracked();
        let can_rotate = self.shell.can_rotate.get_untracked();
        if !yes {
            if policy.return_portrait_on_exit_fullscreen(can_rotate) {
                self.shell.return_portrait_orientation();
                crate::host::post(crate::host::FULLSCREEN, Value::Bool(false));
            } else {
                crate::host::post(crate::host::FULLSCREEN, Value::Bool(false));
                self.shell.release_orientation();
            }
        } else {
            self.shell.clear_manual_rotation();
            crate::host::post(crate::host::FULLSCREEN, Value::Bool(true));
            if !self.audio_only() {
                let aspect = untracked(|| self.inline_aspect());
                if policy.auto_landscape_fullscreen(can_rotate, aspect)
                    && policy.window != crate::policy::WindowClass::ShortWide
                {
                    crate::host::post(crate::host::ROTATE, Value::String("landscape".into()));
                }
            }
        }
        self.tool.set(None);
        self.reveal();
    }

    pub(in crate::features) fn ended(self) -> bool {
        !self.access.get().is_limited() && self.video_ended()
    }

    pub(super) fn video_ended(self) -> bool {
        !self.shell.in_pip.get()
            && !self.audio_only()
            && !self.showing_story()
            && self.session.with(|state| match state {
                SessionState::Active { native, .. } => {
                    native.is_ended() && !native.is_released() && native.foreground
                }
                SessionState::Idle
                | SessionState::CheckingResume { .. }
                | SessionState::Resolving { .. }
                | SessionState::Failed { .. } => false,
            })
    }

    pub fn fills_window(self) -> bool {
        self.shell.in_pip.get()
            || match self.presentation.get() {
                Presentation::Fullscreen { .. } | Presentation::Theater => true,
                Presentation::Inline { .. } => false,
            }
    }

    pub(in crate::features) fn dismiss_drawer(self) {
        if matches!(self.surface.get_untracked(), PlayerSurface::Drawer(_)) {
            self.set_surface(PlayerSurface::None);
        }
        if self.shell.policy_untracked().is_touch()
            || self
                .tool
                .get_untracked()
                .is_some_and(|tool| !self.toolbar().visible(tool))
        {
            self.tool.set(None);
        }
        self.reveal();
    }

    pub fn back(self) -> bool {
        self.cancel_hold();
        if self.shell.in_pip.get_untracked() || self.cancel_story_request() {
            return true;
        }
        match self.surface.get_untracked() {
            PlayerSurface::LockShield => self.set_locked(false),
            PlayerSurface::Settings => return true,
            PlayerSurface::Story => return false,
            PlayerSurface::SleepTimer => {
                self.sleep_menu.back(|message| self.timer_done(message));
            }
            PlayerSurface::Statistics => self.hide_statistics(),
            PlayerSurface::Cast => self.close_cast(),
            PlayerSurface::MoreTools => self.close_more_tools(),
            PlayerSurface::Drawer(_) => self.dismiss_drawer(),
            PlayerSurface::Menu { kind, .. } => self.menu_back(kind),
            PlayerSurface::Transcript { .. } => self.close_reader(),
            PlayerSurface::None => match self.presentation.get_untracked() {
                Presentation::Fullscreen { .. } => self.set_full(false),
                Presentation::Theater if self.theater_only => return false,
                Presentation::Theater => {
                    self.set_theater(false);
                    self.reveal();
                }
                Presentation::Inline { .. } => return false,
            },
        }
        true
    }

    pub(super) fn choices(self) -> Option<Choices> {
        self.with_catalog(|session| session.map(Playback::choices))
            .or_else(|| self.restore_choices.get())
    }

    pub fn checkpoint(self) -> Checkpoint {
        let position = if self.story.open() {
            self.position().saturating_sub(240)
        } else if self.with_native_untracked(|s| s.is_some_and(NativeStatus::is_ended)) {
            0
        } else {
            self.position()
        };
        let theater = match self.presentation.get_untracked() {
            Presentation::Theater
            | Presentation::Fullscreen {
                return_to_theater: true,
            } => true,
            Presentation::Inline { .. }
            | Presentation::Fullscreen {
                return_to_theater: false,
            } => false,
        };
        Checkpoint {
            theater,
            clip: self.active_clip(),
            story: self.story.bookmark(),
            position: Duration::from_millis(position),
            muted: self.levels.muted.get_untracked(),
            light: self.levels.light.get_untracked(),
            speed: self.speed.get_untracked(),
            picture: self.picture.get_untracked(),
            behavior: self.behavior.get_untracked(),
            trail: self.trail.get(),
            danmaku: self.danmaku.get_untracked(),
            choices: self.choices(),
            subtitle: self.captions.choice.get(),
            caption_position: self.captions.position.get_untracked(),
            caption_scales: self.captions.scales.get(),
            delay: self.captions.delay.get_untracked(),
        }
    }

    pub fn leave(self) {
        self.levels.flush_volume();
        self.flush_audio_delay();
        self.request.cancel();
        self.translation_task.cancel();
        self.stall.cancel();
        self.chrome.hide();
        self.clear_hint.cancel();
        self.menu_reveal.cancel();
        self.layers.reset();
        self.captions.reset();
        self.guide.reset();
        self.flush_watched(true);
        self.watched.reset();
        self.end_cast();
        self.cancel_hold();
        self.end_sample();
        self.levels.clear();
        self.set_surface(PlayerSurface::None);
        self.shell.sleep.cancel_waiting();
        self.resume_check.cancel();
        self.persist();
        if let Some(mut watch) = self.watch.replace(None) {
            watch.flush();
        }
        self.session.set(SessionState::Idle);
        if self.is_fullscreen_untracked()
            || self.shell.orientation_locked_untracked()
            || self.shell.can_rotate.get_untracked()
        {
            self.shell.release_orientation();
        }
        if self.is_fullscreen_untracked() {
            crate::host::post(crate::host::FULLSCREEN, Value::Bool(false));
        }
        self.video.command("stop", Value::Null);
        self.artwork.cancel();
        self.source.set(Value::Null);
    }

    pub(in crate::features) fn has_episodes(self) -> bool {
        if self.playlist.queued() {
            return true;
        }
        let detail = self.detail.get();
        detail.series().is_some()
            || (!detail.video.interactive && detail.video.parts.len() > 1)
            || detail
                .video
                .collection
                .as_ref()
                .is_some_and(|c| c.episodes.len() > 1)
    }

    pub(super) fn toolbar(self) -> Toolbar {
        let policy = self.shell.policy_untracked();
        let stage_w = self.width.get_untracked();
        let detail = self.detail.get();
        let full = self.is_fullscreen_untracked();
        let has_episodes = self.has_episodes();
        let available = stage_w
            - if full {
                policy.playback_hud_insets().horizontal()
            } else {
                8.
            };
        let phone = self.shell.family == UiFamily::Phone;
        let usable = if full && !policy.is_tv() {
            stage_w - policy.safe_area.horizontal()
        } else {
            stage_w
        };
        let compact = usable < COMPACT_WIDTH;
        let buttons = if phone { 5. } else { 4. };
        let remaining = available - buttons * tokens::MIN_TOUCH_TARGET - 60.;
        let quality_in_more = !policy.is_tv() && !self.audio_only() && remaining < QUALITY_WIDTH;
        let episodes_in_more = phone
            && if compact {
                remaining < QUALITY_WIDTH + tokens::MIN_TOUCH_TARGET
            } else {
                usable < COMPACT_WIDTH + QUALITY_WIDTH
            };
        Toolbar {
            portrait: untracked(|| self.portrait_fullscreen()),
            quality_in_more,
            episodes_in_more,
            tv: policy.is_tv(),
            phone,
            small: !policy.player_shows_skip_buttons(usable),
            compact,
            offline: self.offline.is_some(),
            audio_only: self.mode.get_untracked().audio_only(),
            pip: self.shell.caps.pip,
            rotate: self.shell.can_rotate.get_untracked(),
            full,
            floating_player_only: policy.floating_player_only(),
            has_next: self.shell.family == UiFamily::LargeScreen && self.can_step(true),
            wide: usable >= if policy.is_tv() { 920. } else { 740. },
            has_captions: policy.is_phone() || self.captions_available(),
            has_episodes,
            has_related: detail.local().is_none(),
            has_comments: detail.local().is_none()
                && self
                    .shell
                    .preferences
                    .with(|p| p.show_comments(detail.series().is_some())),
        }
    }

    pub(super) fn open_more_tools(self) {
        self.open_more_tools_at(None);
    }

    pub(super) fn open_more_tools_at(self, focus_action: Option<MoreToolAction>) {
        let policy = self.shell.policy_untracked();
        let bar = self.toolbar();
        let audio = self.audio_only();
        let mut tools = Vec::new();
        let mut push = |entry: ToolEntry, act: Option<MoreToolAction>| {
            tools.push((entry, act));
        };

        if self.offline.is_none() && !bar.visible(Tool::Video) {
            let quality = self.quality.get_untracked();
            push(
                ToolEntry::submenu(
                    "more-quality",
                    HD_DISPLAY,
                    if audio {
                        "音质与画面"
                    } else {
                        Menu::Video.title()
                    },
                    (!quality.is_empty()).then_some(quality),
                ),
                Some(MoreToolAction::Video),
            );
        }
        if !bar.visible(Tool::Rate) {
            push(
                ToolEntry::submenu(
                    "more-speed",
                    tokens::icons::SPEED,
                    "播放速度",
                    Some(format!("{}×", self.speed.get_untracked())),
                ),
                Some(MoreToolAction::Speed),
            );
        }
        if !audio {
            if bar.full && bar.has_episodes && !bar.visible(Tool::Episodes) {
                push(
                    ToolEntry::action("more-episodes", PLAYLIST, "选集"),
                    Some(MoreToolAction::Episodes),
                );
            }
            if bar.portrait {
                if bar.pip {
                    push(
                        ToolEntry::action("more-pip", PICTURE, "画中画"),
                        Some(MoreToolAction::Picture),
                    );
                }
                push(
                    ToolEntry::action("more-lock", tokens::icons::LOCK, "锁定控件"),
                    Some(MoreToolAction::Lock),
                );
                if bar.rotate {
                    push(
                        ToolEntry::action("more-rotate", ROTATE, "切换横竖屏"),
                        Some(MoreToolAction::Rotate),
                    );
                    push(
                        ToolEntry::toggle(
                            "more-orientation",
                            tokens::icons::LOCK,
                            "锁定屏幕方向",
                            self.shell.orientation_locked_untracked(),
                        ),
                        Some(MoreToolAction::OrientationLock),
                    );
                }
            }
            if !bar.visible(Tool::DanmakuSettings) && !self.centered_danmaku_compose_for(bar) {
                push(
                    ToolEntry::submenu(
                        "more-danmaku",
                        DANMAKU_SETTINGS,
                        "弹幕设置",
                        Some(
                            if self.danmaku.get_untracked().enabled() {
                                "开启"
                            } else {
                                "关闭"
                            }
                            .into(),
                        ),
                    ),
                    Some(MoreToolAction::Danmaku),
                );
            }
            if self.is_fullscreen_untracked()
                && policy.is_phone()
                && !bar.visible(Tool::DanmakuList)
            {
                push(
                    ToolEntry::action("more-danmaku-list", DANMAKU_ON, "弹幕列表"),
                    Some(MoreToolAction::DanmakuList),
                );
            }
            if !bar.visible(Tool::Subtitles) && bar.has_captions {
                push(
                    ToolEntry::submenu(
                        "more-captions",
                        SUBTITLE,
                        "字幕",
                        Some(
                            if self.captions.active.get_untracked().is_some() {
                                "已开启"
                            } else {
                                "关闭"
                            }
                            .into(),
                        ),
                    ),
                    Some(MoreToolAction::Captions),
                );
            }
        }
        if self.offline.is_none() && (self.can_listen() || audio) {
            push(
                ToolEntry::toggle("more-audio-only", HEADSET, "听视频", audio),
                Some(MoreToolAction::AudioOnly),
            );
        }
        push(
            ToolEntry::submenu("more-end", tokens::icons::REPEAT, "播完后", None),
            Some(MoreToolAction::EndBehavior),
        );
        push(
            ToolEntry::submenu("more-timer", TIMER, "定时暂停", self.shell.sleep.summary()),
            Some(MoreToolAction::Timer),
        );

        push(ToolEntry::divider(), None);

        if !audio {
            let pic = self.picture.get_untracked();
            let pic_summary = if pic == Picture::default() {
                "默认".into()
            } else {
                format!("{}°", pic.rotation())
            };
            push(
                ToolEntry::submenu("more-picture", ASPECT, "画面比例与方向", Some(pic_summary)),
                Some(MoreToolAction::Fit),
            );
            let delay = self
                .shell
                .preferences
                .with_untracked(|p| media_core::playback::format_audio_delay_ms(p.audio_delay_ms));
            push(
                ToolEntry::submenu("more-audio-delay", SOUND, "音画同步", Some(delay)),
                Some(MoreToolAction::AudioDelay),
            );
            if !policy.is_tv() && (!policy.is_phone() || self.offline.is_some()) {
                push(
                    ToolEntry::submenu(
                        "more-super-resolution",
                        FRAME,
                        "超分辨率",
                        Some(self.active_super_resolution_mode().label().into()),
                    ),
                    Some(MoreToolAction::SuperResolution),
                );
            }
            if self.shell.caps.screenshot {
                push(
                    ToolEntry::action("more-screenshot", CAMERA, "截图"),
                    Some(MoreToolAction::Screenshot),
                );
            }
            if self.can_cast() {
                push(
                    ToolEntry::submenu("more-cast", AIRPLAY, "投屏", None),
                    Some(MoreToolAction::Cast),
                );
            }
        }
        if self.has_markers() {
            push(
                ToolEntry::submenu("more-markers", PLAYLIST, "片段标记", None),
                Some(MoreToolAction::Markers),
            );
        }
        push(
            ToolEntry::submenu("more-time", COPY, "时间与分享", None),
            Some(MoreToolAction::TimeShare),
        );
        push(
            ToolEntry::action("more-stats", STATS, "播放统计"),
            Some(MoreToolAction::Statistics),
        );

        if policy.is_phone() {
            self.prepare_phone_tools(&mut tools);
        }
        let (entries, actions): (Vec<_>, Vec<_>) = tools.into_iter().unzip();
        let first = focus_action
            .and_then(|parent| actions.iter().position(|action| *action == Some(parent)))
            .or_else(|| entries.iter().position(ToolEntry::is_focusable))
            .unwrap_or(0);
        self.more_actions.replace(actions);
        self.more_entries.set(entries);
        self.more_focus.set(first);
        if !policy.is_phone() {
            self.prepare_quick_tiles(bar, audio);
        }
        self.set_surface(PlayerSurface::MoreTools);
    }

    fn prepare_quick_tiles(self, bar: Toolbar, audio: bool) {
        let speed = self.speed.get_untracked();
        let sleep_summary = self.shell.sleep.summary();
        let sleep_active = sleep_summary.is_some();
        let mut quick_tiles = Vec::new();
        let mut quick_ids = Vec::new();
        if !bar.visible(Tool::Rate) {
            quick_tiles.push(
                QuickActionTile::new("more-speed", tokens::icons::SPEED, "倍速")
                    .with_value(format!("{speed}×"))
                    .active((speed - 1.0).abs() > 0.01),
            );
            quick_ids.push(MoreToolAction::Speed);
        }
        if self.offline.is_none() && !bar.visible(Tool::Video) {
            let quality_label = if audio {
                "音频".to_owned()
            } else {
                let q = self.quality.get_untracked();
                q.split_whitespace().next().unwrap_or("默认").to_owned()
            };
            quick_tiles.push(
                QuickActionTile::new("more-quality", HD_DISPLAY, "清晰度")
                    .with_value(quality_label),
            );
            quick_ids.push(MoreToolAction::Video);
        }
        if self.offline.is_none() && (self.can_listen() || audio) {
            quick_tiles.push(
                QuickActionTile::new("more-audio-only", HEADSET, "听视频")
                    .with_value(if audio { "开启" } else { "关闭" })
                    .active(audio),
            );
            quick_ids.push(MoreToolAction::AudioOnly);
        }
        quick_tiles.push(
            QuickActionTile::new("more-timer", TIMER, "定时暂停")
                .with_value(sleep_summary.unwrap_or_else(|| "关闭".into()))
                .active(sleep_active),
        );
        quick_ids.push(MoreToolAction::Timer);
        self.more_quick_ids.replace(quick_ids);
        self.more_quick_actions.set(quick_tiles);
    }

    pub(super) fn close_more_tools(self) {
        self.set_surface(PlayerSurface::None);
        self.reveal();
    }

    pub(super) fn choose_more_quick(self, index: usize) {
        let Some(action) = self.more_quick_ids.with(|a| a.get(index).copied()) else {
            return;
        };
        self.set_surface(PlayerSurface::None);
        self.run_more_action(action);
    }

    pub(super) fn choose_more_tool(self, index: usize) {
        let Some(Some(action)) = self.more_actions.with(|a| a.get(index).copied()) else {
            return;
        };
        self.set_surface(PlayerSurface::None);
        self.run_more_action(action);
    }

    fn run_more_action(self, action: MoreToolAction) {
        match action {
            MoreToolAction::Lock => self.activate(Tool::Lock),
            MoreToolAction::Rotate => self.activate(Tool::Rotate),
            MoreToolAction::OrientationLock => self.activate(Tool::OrientationLock),
            MoreToolAction::Picture => self.activate(Tool::Picture),
            MoreToolAction::Episodes => self.activate(Tool::Episodes),
            MoreToolAction::Video => self.show_menu_from(Menu::Video, None, Some(action)),
            MoreToolAction::AudioOnly => self.toggle_audio(),
            MoreToolAction::AutoQuality => {
                self.change_stream(nsh_client::playback::Choice::Automatic)
            }
            MoreToolAction::AudioTracks => self.show_menu_from(Menu::Audio, None, Some(action)),
            MoreToolAction::VideoRoutes => {
                self.show_menu_from(Menu::VideoRoutes, None, Some(action))
            }
            MoreToolAction::AudioRoutes => {
                self.show_menu_from(Menu::AudioRoutes, None, Some(action))
            }
            MoreToolAction::Translation => {
                self.show_menu_from(Menu::Translation, None, Some(action))
            }
            MoreToolAction::Speed => self.show_menu_from(Menu::Speed, None, Some(action)),
            MoreToolAction::Captions => {
                self.subtitle_menu();
                self.attach_menu_parent(action);
            }
            MoreToolAction::Danmaku => {
                self.show_menu_from(Menu::Comments(None), None, Some(action))
            }
            MoreToolAction::DanmakuList => self.open_drawer(FullscreenDrawerTab::Danmaku),
            MoreToolAction::AudioDelay => {
                self.show_menu_from(Menu::AudioDelay, Some(0), Some(action))
            }
            MoreToolAction::Fit => self.show_menu_from(Menu::Fit, None, Some(action)),
            MoreToolAction::SuperResolution => {
                self.show_menu_from(Menu::SuperResolution, None, Some(action))
            }
            MoreToolAction::Screenshot => self.capture_screenshot(),
            MoreToolAction::Cast => self.open_cast(),
            MoreToolAction::EndBehavior => {
                self.end_options();
                self.attach_menu_parent(action);
            }
            MoreToolAction::TimeShare => self.show_menu_from(Menu::Time, None, Some(action)),
            MoreToolAction::Markers => self.show_menu_from(Menu::Markers, None, Some(action)),
            MoreToolAction::Timer => self.activate(Tool::Timer),
            MoreToolAction::Statistics => self.activate(Tool::Statistics),
        }
    }

    fn attach_menu_parent(self, parent: MoreToolAction) {
        if let PlayerSurface::Menu { kind, .. } = self.surface.get_untracked() {
            self.surface.set(PlayerSurface::Menu {
                kind,
                parent: Some(parent),
            });
        }
    }

    pub fn key(self, key: &str) -> bool {
        match self.surface.get_untracked() {
            PlayerSurface::Settings => return true,
            PlayerSurface::LockShield => {
                if self.lock.intercept(key, || self.set_locked(false)) {
                    return true;
                }
            }
            PlayerSurface::Story => return self.story_key(key),
            PlayerSurface::SleepTimer => {
                self.sleep_menu.key(key, |message| self.timer_done(message));
                return true;
            }
            PlayerSurface::Statistics => {
                self.statistics
                    .key(step_key(key, false), move || self.hide_statistics());
                return true;
            }
            PlayerSurface::Cast => {
                if matches!(key, "back" | "menu" | "escape") {
                    self.close_cast();
                }
                return true;
            }
            PlayerSurface::MoreTools => {
                if key != "right" {
                    self.cancel_hold();
                }
                if self.shell.family == UiFamily::Phone {
                    return self.phone_grid_key(None, key);
                }
                let entries = self.more_entries.get_untracked();
                return more_tools_key(
                    key,
                    &entries,
                    self.more_focus,
                    || self.close_more_tools(),
                    |i| self.choose_more_tool(i),
                );
            }
            PlayerSurface::Menu { kind: menu, .. } => {
                if key != "right" {
                    self.cancel_hold();
                }
                self.triggers.pin();
                if self.phone_grid(menu) {
                    return self.phone_grid_key(Some(menu), key);
                }
                if menu == Menu::Speed && !self.shell.tv {
                    self.speed_key(key);
                    return true;
                }
                if menu == Menu::AudioDelay {
                    self.audio_delay_key(key);
                    return true;
                }
                if menu == Menu::Sound && (!self.shell.tv || self.popover_tool(menu).is_some()) {
                    self.volume_key(key);
                    return true;
                }
                if menu == Menu::Time && self.time_key(key) {
                    return true;
                }
                if key == "menu" {
                    self.menu_back(menu);
                    return true;
                }
                let len = self.menu_labels.with(|l| l.len());
                if matches!(menu, Menu::Comments(None)) && key == "right" {
                    self.choose(menu, self.item.get_untracked());
                    return true;
                }
                let handled = sheet_key(
                    key,
                    self.item,
                    len,
                    || self.menu_back(menu),
                    |i| self.choose(menu, i),
                );
                if handled {
                    let next = self.item.get_untracked();
                    self.menu_list
                        .scroll_to_index(next as u32, Percentage(0.5), px(0.), false);
                }
                return true;
            }
            PlayerSurface::Transcript { .. } => {
                if key != "right" {
                    self.cancel_hold();
                }
                if self.reader_key(key) {
                    return true;
                }
            }
            PlayerSurface::None | PlayerSurface::Drawer(_) => {
                if self.story_key(key) {
                    return true;
                }
                if key != "right" {
                    self.cancel_hold();
                }
            }
        }
        if matches!(key, "previous" | "next") && self.media_keys_seek() {
            self.seek_step(key == "next");
            return true;
        }
        if self.shell.tv
            && key == "left"
            && self.is_fullscreen_untracked()
            && self.resume_notice.get_untracked().is_some()
            && self.with_native(|native| native.is_some_and(|s| s.output_ready() && s.is_ready()))
        {
            self.restart_resume();
            return true;
        }
        if self.shell.policy_untracked().is_tv() && !self.is_fullscreen_untracked() {
            match key {
                "ok" => {
                    self.set_full(true);
                    return true;
                }
                "toggle" | "pause" | "play" => {
                    self.command(key, Value::Null);
                    return true;
                }
                "pageUp" | "previous" if self.playlist.queued() || self.can_step(false) => {
                    self.step(Move::Previous);
                    return true;
                }
                "pageDown" | "next" if self.playlist.queued() || self.can_step(true) => {
                    self.step(Move::Next);
                    return true;
                }
                "menu" => {
                    self.open_more_tools();
                    return true;
                }
                _ => return false,
            }
        }
        match key {
            "pageUp" | "previous" if self.playlist.queued() || self.can_step(false) => {
                self.step(Move::Previous)
            }
            "pageDown" | "next" if self.playlist.queued() || self.can_step(true) => {
                self.step(Move::Next)
            }
            "tab" | "shiftTab" => {
                let forward = key == "tab";
                let bar = self.toolbar();
                let next = bar.step(self.tool.get_untracked(), forward).or_else(|| {
                    if bar.full {
                        bar.step(None, forward)
                    } else {
                        None
                    }
                });
                self.tool.set(next);
                self.reveal();
                if next.is_none() {
                    return false;
                }
            }
            "left" | "right" if self.tool.get_untracked().is_some() => {
                if let Some(next) = self
                    .toolbar()
                    .step(self.tool.get_untracked(), key == "right")
                {
                    self.tool.set(Some(next));
                }
                self.reveal();
            }
            "left" | "rewind" => self.seek_step(false),
            "right" if self.right_down() => {}
            "right" | "forward" => self.seek_step(true),
            "ok" if self.skip_credits_on_confirm() => {}
            "ok" => self.activate(self.tool.get_untracked().unwrap_or(Tool::Play)),
            "toggle" | "pause" | "play" => self.command(key, Value::Null),
            "menu" | "up"
                if matches!(
                    self.tool.get_untracked(),
                    Some(Tool::Rewind | Tool::Forward | Tool::Rate)
                ) =>
            {
                self.show_menu(Menu::Time)
            }
            "menu" | "up" if self.tool.get_untracked() == Some(Tool::Play) => self.end_options(),
            "menu" | "up" if self.tool.get_untracked() == Some(Tool::Sound) => {
                self.show_menu(Menu::Sound)
            }
            "menu" | "up" if self.tool.get_untracked() == Some(Tool::Danmaku) => {
                self.show_menu(Menu::Comments(None))
            }
            "menu" => self.open_more_tools(),
            "up" if self.skip_credits() => {}
            "up" => {
                self.tool.set(None);
                self.reveal();
            }
            "down" if self.tool.get_untracked().is_none() => {
                self.tool.set(Some(Tool::Play));
                self.reveal();
            }
            "down" if self.is_fullscreen_untracked() => {
                self.tool.set(None);
                self.reveal();
            }
            _ => {
                self.tool.set(None);
                self.reveal();
                return false;
            }
        }
        true
    }

    pub(super) fn activate(self, tool: Tool) {
        self.cancel_hold();
        match tool {
            Tool::Play => self.command("toggle", Value::Null),
            Tool::Next => self.step(Move::Next),
            Tool::Rewind => self.seek_step(false),
            Tool::Forward => self.seek_step(true),
            Tool::Sound => self.toggle_mute(),
            Tool::Episodes => self.open_drawer(FullscreenDrawerTab::Episodes),
            Tool::Related => self.open_drawer(FullscreenDrawerTab::Related),
            Tool::Comments => self.open_drawer(FullscreenDrawerTab::Comments),
            Tool::DanmakuSettings => self.show_menu(Menu::Comments(None)),
            Tool::DanmakuList => self.open_drawer(FullscreenDrawerTab::Danmaku),
            Tool::Danmaku => {
                self.danmaku.update(|d| d.toggle());
                self.comments_changed();
                if !self.chrome.is_visible_untracked() {
                    self.message(if self.danmaku.get_untracked().enabled() {
                        "弹幕已开启"
                    } else {
                        "弹幕已关闭"
                    });
                }
            }
            Tool::Subtitles => self.subtitle_menu(),
            Tool::Video => self.show_menu(Menu::Video),
            Tool::Rate => self.show_menu(Menu::Speed),
            Tool::More => self.open_more_tools(),
            Tool::Fullscreen => self.toggle_fullscreen(),
            Tool::Rotate if self.is_fullscreen_untracked() && !self.audio_only() => {
                self.reveal();
                self.shell
                    .rotate_screen(move || self.message("当前窗口无法旋转"));
            }
            Tool::Rotate => {}
            Tool::OrientationLock if self.is_fullscreen_untracked() && !self.audio_only() => {
                self.reveal();
                self.shell
                    .toggle_orientation_lock(|_| {}, move || self.message("当前窗口无法锁定方向"));
            }
            Tool::OrientationLock => {}
            Tool::Lock => self.set_locked(!self.is_locked_untracked()),
            Tool::Timer => self.set_surface(PlayerSurface::SleepTimer),
            Tool::Statistics => {
                if self.session_id().is_none() {
                    self.message("正在获取片源");
                    return;
                }
                self.set_surface(PlayerSurface::Statistics);
            }
            Tool::Picture
                if !self
                    .with_native_untracked(|s| s.is_some_and(|s| s.playing && s.first_frame)) =>
            {
                self.message("开始播放后可进入画中画")
            }
            Tool::Picture => self
                .shell
                .picture_in_picture(move || self.message("暂时无法进入画中画")),
        }
    }

    pub fn download_quality(self) -> Option<(u32, Option<u32>)> {
        self.with_catalog(|c| c.and_then(Playback::download_quality))
    }

    pub fn request_download(self) {
        if self.access.get_untracked().is_limited() {
            self.message(match self.access.get_untracked() {
                PlaybackAccess::Partial {
                    reason: app_core::streams::PartialReason::Unknown,
                    ..
                } => "片源不完整，无法离线下载",
                _ => "试看内容不能离线下载",
            });
        } else if self.shell.caps.offline && self.download_quality().is_some() {
            self.command("pause", Value::Null);
            self.set_surface(PlayerSurface::None);
            self.downloading.set(true);
        } else {
            self.message("当前内容暂不可下载");
        }
    }

    pub(super) fn timer_done(self, message: Option<String>) {
        if self.surface.get_untracked() == PlayerSurface::SleepTimer {
            self.set_surface(PlayerSurface::None);
        }
        self.reveal();
        if let Some(message) = message {
            self.message(message);
        }
    }

    pub(super) fn on_alarm(self, wait: bool) {
        if self.surface.get_untracked() == PlayerSurface::SleepTimer {
            self.set_surface(PlayerSurface::None);
        }
        if wait
            && self.with_native_untracked(|s| s.is_some_and(|s| s.playing && !s.is_released()))
            && !self.detail.get().video.interactive
            && !self.access.get_untracked().is_limited()
        {
            self.shell.sleep.wait_for_end();
            self.message("倒计时结束，播完本集暂停");
            return;
        }
        self.command("pause", Value::Null);
        self.set_locked(false);
        self.message("定时结束，已暂停");
    }

    pub(super) fn hide_statistics(self) {
        if self.surface.get_untracked() == PlayerSurface::Statistics {
            self.set_surface(PlayerSurface::None);
        }
        self.reveal();
    }

    pub fn selecting(self) -> bool {
        self.locator_open.get() || self.surface.get_untracked().is_selecting()
    }

    pub fn seek_to(self, seconds: f64) {
        self.resume_notice.set(None);
        if seconds.is_finite() && seconds >= 0. {
            self.command("seek", json!((seconds * 1000.) as u64));
        }
    }

    pub(super) fn options(self, menu: Menu) -> Vec<String> {
        match menu {
            Menu::Video | Menu::Audio => self.stream_labels(menu),
            Menu::VideoRoutes => self.video_route_labels(),
            Menu::AudioRoutes => self.audio_route_labels(),
            Menu::Translation => self.translation_labels(),
            Menu::Time => self.time_labels(),
            Menu::Markers => self.marker_labels(),
            Menu::End => self.end_labels(),
            Menu::Order => ui_model::playlist::ORDERS
                .iter()
                .map(|(_, label)| (*label).into())
                .collect(),
            Menu::Sound => self.sound_labels(),
            Menu::AudioDelay => vec!["音画同步".into(), "恢复同步".into()],
            Menu::Speed => self.rates.with(|rates| {
                rates
                    .iter()
                    .map(|&s| nsh_client::preferences::format_rate(s))
                    .collect()
            }),
            Menu::Fit => self.picture_labels(),
            Menu::SuperResolution => self.super_resolution_labels(),
            Menu::Caption(panel) => self.captions.labels(panel, self.shell.policy_untracked()),
            Menu::Comments(None) => Self::comment_labels(),
            Menu::Comments(Some(c)) => self.danmaku.with_untracked(|p| c.labels(p)),
        }
    }

    fn selected(self, menu: Menu) -> Option<usize> {
        Some(match menu {
            Menu::Speed => untracked(|| self.rate_index()),
            Menu::Time | Menu::Markers | Menu::Comments(None) => return None,
            Menu::End => self.end_index(),
            Menu::Order => self.order_index(),
            Menu::Sound => self.sound_index(),
            Menu::AudioDelay => 0,
            Menu::Fit => self.picture_choice(),
            Menu::SuperResolution => self.super_resolution_index(),
            Menu::Caption(panel) => return self.captions.current(panel),
            Menu::Comments(Some(c)) => c.selected(&self.danmaku.get_untracked()),
            Menu::Video | Menu::Audio => self.stream_index(menu),
            Menu::VideoRoutes => self.video_route_index(),
            Menu::AudioRoutes => self.audio_route_index(),
            Menu::Translation => self.translation_index(),
        })
    }

    pub(super) fn show_menu(self, menu: Menu) {
        self.show_menu_at(menu, None);
    }

    pub(super) fn show_menu_at(self, menu: Menu, focus: Option<usize>) {
        let parent = self.menu_parent_untracked();
        self.show_menu_from(menu, focus, parent);
    }

    pub(super) fn show_menu_from(
        self,
        menu: Menu,
        focus: Option<usize>,
        parent: Option<MoreToolAction>,
    ) {
        if menu == Menu::Speed && !self.shell.tv {
            self.triggers.hold_source.set(None);
        }
        let labels = self.options(menu);
        if labels.is_empty() && !self.phone_quality(menu) {
            return;
        }
        let focus = focus.or_else(|| match (self.active_menu_untracked(), menu) {
            (Some(Menu::Caption(child)), Menu::Caption(panel))
                if child.parent(self.shell.tv) == Some(panel) =>
            {
                self.captions.trigger(child)
            }
            _ => None,
        });
        let len = labels.len();
        self.menu_labels.replace(labels);
        let selected = self.selected(menu);
        self.checked.replace(selected);
        let popover = self.popover_tool(menu);
        let first = match menu {
            Menu::Video if self.audio_only() => 0,
            Menu::Sound if popover.is_some() || !self.shell.tv => self.volume_row(),
            _ => selected.unwrap_or(0),
        };
        if let Some(tool) = popover
            && self.shell.keys.get_untracked()
            && self.tool.get_untracked().is_none()
        {
            self.tool.set(Some(tool));
        }
        self.item
            .set(focus.unwrap_or(first).min(len.saturating_sub(1)));
        self.set_surface(PlayerSurface::Menu { kind: menu, parent });
        self.menu_reveal.start(async move {
            next_frame().await;
            if self.active_menu_untracked() == Some(menu) {
                let item = self.item.get_untracked();
                let anchor = if menu == Menu::Fit && item == picture::FIT_START {
                    0.8
                } else {
                    0.5
                };
                self.menu_list
                    .scroll_to_index(item as u32, Percentage(anchor), px(0.), false);
            }
        });
        self.reveal();
    }

    pub(super) fn choose(self, menu: Menu, index: usize) {
        if self.active_menu_untracked() != Some(menu) {
            return;
        }
        if menu == Menu::Speed && self.shell.tv && self.popover_tool(menu).is_some() {
            if let Some(rate) = self.rates.with(|rates| rates.get(index).copied()) {
                self.item.set(index);
                self.apply_rate(rate);
            }
            return;
        }
        if self.shell.family == UiFamily::LargeScreen && menu == Menu::Video {
            self.triggers.parent.replace(index);
        }
        let parent = self.menu_parent_untracked();
        if !matches!(menu, Menu::Comments(_) | Menu::Caption(_) | Menu::Time) {
            self.set_surface(PlayerSurface::None);
        }
        match menu {
            Menu::Time => self.choose_time(index),
            Menu::Markers => self.choose_marker(index),
            Menu::End => self.choose_end(index),
            Menu::Order => self.choose_order(index),
            Menu::Sound => self.choose_level(index),
            Menu::AudioDelay => {}
            Menu::Speed => {
                if let Some(rate) = self.rates.with(|rates| rates.get(index).copied()) {
                    self.apply_rate(rate);
                }
            }
            Menu::Fit => self.choose_picture(index),
            Menu::SuperResolution => self.choose_super_resolution(index),
            Menu::Caption(_) => self.choose_caption(index),
            Menu::Comments(control) => self.choose_comment(control, index),
            Menu::Video | Menu::Audio => {
                self.choose_stream(index);
                if let Some(parent) = parent {
                    self.attach_menu_parent(parent);
                }
            }
            Menu::VideoRoutes => self.choose_video_route(index),
            Menu::AudioRoutes => self.choose_audio_route(index),
            Menu::Translation => self.choose_translation(index),
        }
        self.reveal();
    }
}
