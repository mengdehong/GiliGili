//! Shared playback session controller, stream lifecycle, input routing, and
//! hierarchical `More Tools` state. Zero duplicated business logic between
//! TV and Touch/Pointer chrome.

use super::*;
use crate::kit::player_chrome::{QuickActionTile, ToolEntry, more_tools_key};
use crate::kit::sheet::sheet_key;

const AUDIO_OUTPUT_FALLBACK: &str = "音频输出设备暂不可用，请检查输出设备后重试。";

impl Player {
    pub fn new(
        shell: Shell,
        detail: Stored<Arc<Detail>>,
        launch: Launch,
        locator_open: Memo<bool>,
        replace: impl Fn(mobile_client::catalog::Target) + 'static,
        related: Signal<Vec<Card>>,
    ) -> Self {
        let Launch {
            playlist,
            start_audio,
            opened_from_drawer,
            returning,
            drawer,
        } = launch;
        let prefs = shell.preferences.get_untracked();
        let transfer = playlist.transfer.replace(None);
        let listen = start_audio && shell.online_audio;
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
            || playlist.queued() || listen || prefs.autoplay,
            |t| t.intent != Intent::Pause && t.pause_by.is_none_or(|end| end > Instant::now()),
        );
        let locked = full
            && transfer.as_ref().is_some_and(|t| t.locked)
            && !detail
                .get()
                .local()
                .is_some_and(|l| l.key.kind == Kind::Audio);
        let on_start = media_core::playback::AutoFullscreen::new(
            prefs.enter_fullscreen
                && shell.policy_untracked().is_tablet()
                && options.is_none()
                && !listen
                && !full,
        );
        let full = signal(full);
        let p = Self {
            shell,
            playlist,
            replace: stored(Rc::new(replace)),
            detail,
            offline: detail.get().local().map(|l| l.key.kind),
            mode: signal(
                detail
                    .get()
                    .local()
                    .map_or(Mode::Video, |l| l.source.mode()),
            ),
            catalog: stored(None),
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
                full,
            ),
            layers: layers::Layers::new(),
            reader: transcript::Reader::new(),
            stall: Task::new(),
            request: Task::new(),
            source: signal(Value::Null),
            quality: signal(String::new()),
            access: signal(PlaybackAccess::Full),
            error: signal(None),
            id: stored(0),
            status: signal(Status::default()),
            progress: stored(None),
            resume_check: Task::new(),
            watch: stored(None),
            rates: stored(prefs.rates.clone()),
            speed: signal(options.map_or(f64::from(prefs.rate_percent) / 100., |s| s.speed)),
            picture: signal(options.map_or_else(Picture::default, |s| s.picture)),
            source_aspect: signal(media_core::playback::ASPECT_RATIO),
            video: element_ref(),
            part: signal(
                returning
                    .as_ref()
                    .map_or(NonZeroU32::MIN, |state| state.clip.number()),
            ),
            full,
            theater: signal(options.is_some_and(|o| o.theater)),
            width: signal(640.),
            downloading: signal(false),
            tools: signal(!locked),
            lock: control_lock::ControlLock::new(locked),
            controls_height: signal(0.),
            hide: Task::new(),
            tool: signal(None),
            statistics: statistics::Statistics::new(shell),
            sleep_menu: sleep_timer::Menu::new(shell, !detail.get().video.interactive),
            time: time::Tools::new(),
            pause_on_open: stored(false),
            levels: crate::features::output::Levels::new(
                options.map_or(prefs.muted, |s| s.muted),
                options.map(|s| s.volume),
                options.and_then(|s| s.light),
            ),
            pending_seek: stored(None),
            credits: credits::Credits::new(prefs.segments()),
            triggers: popover::Triggers::new(),
            menu: signal(None),
            menu_labels: stored(Vec::new()),
            stream_actions: stored(Vec::new()),
            checked: stored(0),
            item: signal(0),
            menu_list: element_ref(),
            menu_reveal: Task::new(),
            more_open: signal(false),
            more_quick_actions: signal(Vec::new()),
            more_quick_ids: stored(Vec::new()),
            more_entries: signal(Vec::new()),
            more_actions: stored(Vec::new()),
            more_focus: signal(0),
            more_parent: stored(None),
            inline_focused: signal(true),
            drawer: signal(None),
            exit_detail: stored(None),
            compose: stored(None),
            reactions: stored(None),
            danmaku: signal(options.map_or(prefs.danmaku, |s| s.danmaku.clone())),
            hint: signal(None),
            clear_hint: Task::new(),
            scrub: signal(None),
            guide: timeline::Guide::new(),
            story: story::Story::new(returning.as_ref().map(|p| &p.story)),
            hold: hold::Hold::new(),
        };
        shell.sleep.bind(move |wait| p.on_alarm(wait));
        p.listen_for_release();
        effect(move || {
            if !shell.can_rotate.get() && p.tool.get_untracked() == Some(Tool::Rotate) {
                p.tool.set(None);
            }
        });
        effect(move || {
            if p.lock.active.get()
                && (p.error.with(Option::is_some) || p.showing_story() || p.shell.in_pip.get())
            {
                untracked(|| p.set_locked(false));
            }
        });
        effect(move || {
            if lifecycle() == Lifecycle::Background || p.shell.in_pip.get() {
                p.on_start.with(|start| start.cancel());
                p.end_sample();
                p.credits.release();
            }
        });
        effect(move || {
            if p.menu.get() == Some(Menu::Time)
                && (lifecycle() == Lifecycle::Background || p.shell.in_pip.get())
            {
                p.menu.set(None);
            }
            if p.menu.get_untracked().is_none() {
                p.more_parent.replace(None);
            }
            if p.menu.get_untracked() != Some(Menu::Time) {
                p.time.close();
            }
        });
        effect(move || {
            if (lifecycle() == Lifecycle::Background || p.shell.in_pip.get())
                && (p.more_open.get() || p.drawer.get().is_some())
            {
                p.more_open.set(false);
                p.drawer.set(None);
            }
        });
        p.shell.refresh_cloud(false);
        effect(move || {
            p.shell.cloud.rules.get();
            if p.id.get() != 0 {
                untracked(|| p.comments_changed());
            }
        });
        if detail.get().video.interactive {
            p.listen_for_story();
        }
        spawn(async move {
            if p.full.get_untracked() {
                host_post("giligili.fullscreen", Value::Bool(true));
            }
            if let Some(previous) = returning {
                p.open_clip(previous.clip, previous.position, false);
                if let Some(saved) = drawer {
                    p.drawer.set(Some(saved.tab));
                    p.tool
                        .set(saved.trigger.filter(|tool| p.toolbar().visible(*tool)));
                }
                return;
            }
            let detail = p.detail.get();
            match detail.start() {
                Ok(start) => {
                    let client = p.shell.client.get();
                    p.resume_check.start(async move {
                        let (part, pos) = client
                            .resume_online(
                                &detail,
                                start,
                                timer(mobile_client::watch::RESUME_TIMEOUT),
                            )
                            .await;
                        p.open(part, pos, play);
                    });
                }
                Err(e) => p.error.set(Some(PlaybackError::Retry(describe(&e)))),
            }
        });
        p
    }

    pub(in crate::features) fn bind_exit(self, on_exit: impl Fn() + 'static) {
        self.exit_detail.replace(Some(Rc::new(on_exit)));
    }

    pub(super) fn trigger_exit_detail(self) {
        if let Some(cb) = self.exit_detail.get() {
            cb();
        }
    }

    /// Auto-hide the inline TV HUD immediately when focus leaves the Player onto Detail tabs/rows.
    pub(in crate::features) fn on_blur_inline(self) {
        self.inline_focused.set(false);
        if !self.full.get_untracked() && self.shell.policy_untracked().is_tv() {
            self.hide.cancel();
            self.tool.set(None);
            self.tools.set(false);
        }
    }

    pub(in crate::features) fn on_focus_inline(self) {
        self.inline_focused.set(true);
        if !self.full.get_untracked() && self.shell.policy_untracked().is_tv() {
            self.reveal();
        }
    }

    pub(super) fn open(self, part: NonZeroU32, position: Duration, autoplay: bool) {
        self.story.restart();
        self.open_clip(Clip::from(part), position, autoplay);
    }

    pub(in crate::features) fn reload_video(self) {
        if self.error.with_untracked(Option::is_some) {
            self.command("play", Value::Null);
            return;
        }
        self.open_clip(
            self.active_clip(),
            Duration::from_millis(self.position()),
            self.status
                .with_untracked(|status| status.requested || status.playing),
        );
    }

    pub(in crate::features) fn active_clip(self) -> Clip {
        self.catalog
            .with(|playback| playback.as_ref().map(|p| p.clip().clone()))
            .or_else(|| self.story.resolving.get())
            .unwrap_or_else(|| Clip::from(self.part.get_untracked()))
    }

    pub(super) fn reset_media(self, part: NonZeroU32) {
        self.cancel_hold();
        self.end_sample();
        self.levels.clear();
        self.statistics.close();
        self.sleep_menu.dismiss();
        self.time.close();
        self.more_open.set(false);
        self.drawer.set(None);
        self.shell.sleep.cancel_waiting();
        self.resume_check.cancel();
        self.persist();
        if let Some(mut watch) = self.watch.replace(None) {
            watch.flush();
        }
        let changed = self.part.get_untracked() != part;
        if changed && self.id.get() != 0 {
            self.on_start.with(|start| start.cancel());
        }
        self.id.replace(0);
        self.source.set(Value::Null);
        self.stall.cancel();
        self.restore_choices.replace(self.choices());
        self.catalog.replace(None);
        self.progress.replace(None);
        self.pending_seek.replace(None);
        self.error.set(None);
        self.status.set(Status::default());
        self.access.set(PlaybackAccess::Full);
        self.credits.reset(changed);
        self.part.set(part);
        self.downloading.set(false);
        self.menu.set(None);
        self.tools.set(!self.lock.active.get_untracked());
        self.close_reader();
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
            self.present(source, autoplay);
            return;
        }
        self.status.update(|s| {
            s.requested = autoplay && !self.pause_on_open.get();
            s.position_ms = position.as_millis() as u64;
        });
        self.story.resolving.replace(Some(clip.clone()));
        let streams = self
            .shell
            .preferences
            .with_untracked(|p| p.streams(&self.shell.codecs.get()));
        let choices = self.restore_choices.get();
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
                    self.status.update(|s| s.phase = "error".into());
                    self.error.set(Some(PlaybackError::NeedsVideo));
                }
                Ok(Some((playback, source))) => {
                    self.catalog.replace(Some(playback));
                    self.present(source, autoplay);
                    self.load_community();
                }
                Err(e) => {
                    log::warn!("resolve media: {}", e.diagnostic());
                    self.error.set(Some(PlaybackError::Retry(describe(&e))));
                }
            },
        );
    }

    pub fn change_part(self, number: NonZeroU32) {
        if self.part.get_untracked() != number {
            self.open(number, Duration::ZERO, true);
        }
    }

    pub(super) fn present(self, source: Source, playing: bool) {
        self.cancel_hold();
        let mode = source.mode();
        if self.mode.get_untracked() != mode {
            self.mode.set(mode);
            self.layers.reset();
            self.captions.reset();
            self.guide.reset();
            self.levels.clear();
            self.hide.cancel();
            self.tool.set(None);
            self.tools.set(true);
            if mode.audio_only() {
                self.on_start.with(|start| start.cancel());
                self.lock.set(false);
                if self.full.get_untracked() && !self.shell.policy_untracked().is_tv() {
                    self.set_full(false);
                }
            }
        }
        self.statistics.close();
        self.stall.cancel();
        let hold = self.auto_transfer.replace(false) && source.access.is_limited();
        let playing = !self.pause_on_open.replace(false) && playing && !hold;
        if hold {
            self.message(match source.access {
                PlaybackAccess::Partial { .. } => "下一集片源不完整，按播放继续",
                _ => "下一集仅可试看，按播放继续",
            });
        }
        let id = self.shell.next_session();
        self.id.replace(id);
        self.caption_bounds.replace(None);
        self.pending_seek.replace(None);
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
        self.error.set(None);
        self.status.set(Status {
            id,
            position_ms: source.position.as_millis() as u64,
            requested: playing,
            ..Status::default()
        });
        let detail = self.detail.get();
        let clip = self.active_clip();
        self.story.resolving.replace(None);
        self.story
            .title
            .set(clip.scene().and_then(|s| s.title().map(str::to_owned)));
        let expected = match source.access {
            PlaybackAccess::Partial { available, .. } => Some(available),
            _ => clip.expected(&detail),
        };
        let mut props = json!({
            "id": id, "video": source.video, "audio": source.audio,
            "expectedMs": expected.map_or(0, |d| d.as_millis() as u64),
            "preview": matches!(source.access, PlaybackAccess::Preview { .. }),
            "audioOnly": mode.audio_only(),
            "positionMs": source.position.as_millis() as u64,
            "playing": playing, "speed": self.speed.get_untracked(),
            "muted": self.levels.muted.get_untracked(),
            "limitMs": source.access.preview_limit().map_or(0, |d| d.as_millis() as u64)
        });
        self.shell
            .media_options(&mut props, detail.records_progress(), || {
                self.playback_title()
            });
        if self.shell.can_tune_playback() {
            self.shell.preferences.with_untracked(|p| {
                props["volumeGainDb"] = json!(source.volume_gain(p.volume_balance));
                props["buffer"] = json!(p.vod_buffer);
            });
        }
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
        log::info!(
            "source id={id} video={} audio={}",
            source.video.len(),
            source.audio.len()
        );
        if !self.audio_only() {
            self.prepare_layers();
        }
    }

    pub(super) fn audio_only(self) -> bool {
        self.mode.get().audio_only()
    }

    pub(super) fn status(self, event: &NativeEvent) {
        if event.name.as_ref() == "captionBounds" {
            self.caption_rect(&event.data);
            return;
        }
        if event.name.as_ref() == "backgroundUnavailable"
            && self.id.get() != 0
            && event.data.get("id").and_then(Value::as_i64) == Some(self.id.get())
        {
            self.message("未能开启后台播放，请留在前台重试");
            return;
        }
        if event.name.as_ref() == "statistics" {
            self.statistics
                .receive(&event.data, self.id.get(), self.audio_only(), |candidate| {
                    self.catalog.with(|c| {
                        c.as_ref()
                            .map(|p| p.manifest(candidate))
                            .unwrap_or_default()
                    })
                });
            return;
        }
        if event.name.as_ref() == "skip"
            && self.id.get() != 0
            && event.data.get("id").and_then(Value::as_i64) == Some(self.id.get())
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
        let Ok(next) = serde_json::from_value::<Status>(event.data.clone()) else {
            log::warn!("invalid media status");
            return;
        };
        if next.id != self.id.get() || next.id == 0 {
            return;
        }
        if !next.foreground
            || next.released
            || matches!(next.phase.as_str(), "ended" | "error")
            || (!next.playing && !next.requested)
        {
            self.cancel_hold();
        }
        if cfg!(debug_assertions)
            && next.speed > 0.
            && self.status.with_untracked(|s| s.speed != next.speed)
        {
            log::info!(
                "media rate id={} speed={} position={}",
                next.id,
                next.speed,
                next.position_ms
            );
        }
        let (had_output, was_playing, old_phase, background_audio) =
            self.status.with_untracked(|s| {
                (
                    s.output_ready(),
                    s.playing,
                    s.phase.clone(),
                    s.background_audio,
                )
            });
        if next.background_audio != background_audio
            && next.foreground
            && !next.released
            && next.phase != "ended"
        {
            self.message(if next.background_audio {
                "已开启后台播放 · 仅当前音轨"
            } else {
                "后台播放已关闭"
            });
        }
        // `audio_output` errors skip all automatic CDN/decoder retries and surface
        // an actionable output-device error with manual retry.
        if next.is_audio_output_error() {
            self.stall.cancel();
            let message = next
                .error
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| AUDIO_OUTPUT_FALLBACK.to_owned());
            self.credits.release();
            self.error.set(Some(PlaybackError::AudioOutput(message)));
            self.status.set(next);
            self.reveal();
            return;
        }
        if !self.downloading.get_untracked() && self.observe_recovery(was_playing, &next) {
            return;
        }
        if next.output_ready() && !had_output && !next.released && next.phase != "error" {
            self.catalog.with(|session| {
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
        if next.phase != old_phase || next.playing != was_playing {
            self.catalog.with(|session| {
                if let Some(playback) = session {
                    playback.update(&next.playback_phase());
                }
            });
            log::info!(
                "media id={} {} playing={} position={} duration={} dropped={} released={}",
                next.id,
                next.phase,
                next.playing,
                next.position_ms,
                next.duration_ms,
                next.dropped_frames,
                next.released
            );
        }
        if let Some(message) = &next.error {
            self.error.set(Some(PlaybackError::Retry(message.clone())));
        }
        let play = next.playing;
        let ended = next.phase == "ended";
        let visible = next.foreground;
        let position = next.position_ms;
        let ready = next.output_ready();
        let released = next.released;
        if self.pending_seek.get().is_some_and(|seek| {
            released || ended || seek.projected(position, Instant::now()) == position
        }) {
            self.pending_seek.replace(None);
        }
        if next.width > 0 && next.height > 0 && !released {
            let pixel = if next.pixel_ratio.is_finite() && next.pixel_ratio > 0. {
                next.pixel_ratio
            } else {
                1.
            };
            self.source_aspect
                .set(next.width as f32 * pixel / next.height as f32);
        }
        self.watch.with(|watch| {
            let Some(watch) = watch else { return };
            if self
                .status
                .with_untracked(|prev| prev.external_seek_revision != next.external_seek_revision)
            {
                watch.sought();
            }
            let confirmed = (ready && self.pending_seek.get().is_none() && next.phase != "error")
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
        let fullscreen = ready
            && !released
            && visible
            && self
                .on_start
                .with(|start| start.take_on_start(&next.playback_phase()));
        self.status.set(next);
        if fullscreen && self.can_auto_fullscreen() {
            self.set_full(true);
        }
        if old_phase == "ended" && !ended {
            self.credits.seek_started();
        }
        if ready && !released && visible && !ended {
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
            let stop =
                ended && old_phase != "ended" && !interaction && self.shell.sleep.stop_at_end();
            if stop {
                self.stop_at_end();
                self.message("本集已播完，定时结束");
            }
            if ended
                && visible
                && !stop
                && !interaction
                && old_phase != "ended"
                && !self.downloading.get_untracked()
                && !self.locator_open.get()
                && self.menu.get_untracked() != Some(Menu::Time)
                && !self.access.get_untracked().is_limited()
                && !released
                && !self.shell.in_pip.get_untracked()
                && untracked(lifecycle) != Lifecycle::Background
                && self.error.get_untracked().is_none()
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
        if video.parts().len() > 1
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

    pub fn persist(self) {
        if !self.detail.get().records_progress()
            || self.access.get_untracked().is_limited()
            || self.detail.get().video.interactive
        {
            return;
        }
        let Some((position, completed)) = self.status.with_untracked(|s| {
            (s.output_ready() && s.id == self.id.get() && s.phase != "error")
                .then_some((s.position_ms, s.phase == "ended"))
        }) else {
            return;
        };
        if self.progress.get() == Some((position, completed)) {
            return;
        }
        let detail = self.detail.get();
        let part = self.part.get_untracked();
        let client = self.shell.client.get();
        let queue = client.downloads();
        let result = client.save(move |app| {
            if let Some(local) = detail.local() {
                if let (Some(queue), Some(recording)) = (queue, detail.recording) {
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
            mobile_client::history::save_progress(
                app,
                identity,
                &detail.video,
                part,
                Duration::from_millis(position),
                completed,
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
            timer(Duration::from_secs(2)).await;
            self.hint.set(None);
        });
    }

    pub(in crate::features) fn position(self) -> u64 {
        let reported = self.status.with_untracked(|s| s.position_ms);
        self.pending_seek
            .get()
            .map_or(reported, |seek| seek.projected(reported, Instant::now()))
    }

    pub(super) fn set_locked(self, locked: bool) {
        if self.lock.active.get_untracked() == locked
            || (locked && (!self.full.get_untracked() || self.audio_only() || self.selecting()))
        {
            return;
        }
        self.cancel_hold();
        self.end_sample();
        self.levels.clear();
        self.hide.cancel();
        self.clear_hint.cancel();
        self.hint.set(None);
        self.tool.set(None);
        self.tools.set(false);
        self.lock.set(locked);
        if !locked {
            self.reveal();
        }
    }

    pub(super) fn reveal(self) {
        if self.lock.active.get_untracked() {
            return;
        }
        self.tools.set(true);
        self.hide.cancel();
        if !self.audio_only()
            && self.status.with_untracked(|s| s.playing)
            && self.tool.get_untracked().is_none()
            && self.menu.get_untracked().is_none()
            && !self.more_open.get_untracked()
            && self.drawer.get_untracked().is_none()
            && !self.statistics.visible.get_untracked()
            && !self.sleep_menu.active()
        {
            self.hide.start(async move {
                timer(Duration::from_millis(3250)).await;
                if self.scrub.get_untracked().is_none() {
                    self.tools.set(false);
                }
            });
        }
    }

    pub(super) fn command(self, action: &str, value: Value) {
        self.cancel_hold();
        if matches!(action, "seek" | "pause" | "toggle" | "stop") {
            self.stall.cancel();
        }
        if self.id.get() == 0 && matches!(action, "pause" | "stop") {
            self.pause_on_open.replace(true);
            self.status.update(|s| s.requested = false);
            return;
        }
        if matches!(action, "play" | "toggle")
            && let Some(error) = self.error.get_untracked()
        {
            self.pause_on_open.replace(false);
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
            self.watch.with(|watch| {
                if let Some(watch) = watch {
                    watch.sought();
                }
            });
            self.pending_seek.replace(Some(PendingSeek {
                target,
                requested: Instant::now(),
            }));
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
        let duration = self.status.with_untracked(|s| s.duration_ms);
        if duration == 0 {
            return;
        }
        let target = self.position().saturating_add_signed(delta).min(duration);
        self.command("seek", json!(target));
        self.show_sample(target, true);
    }

    fn can_auto_fullscreen(self) -> bool {
        self.shell.policy_untracked().is_tablet()
            && !self.audio_only()
            && !self.shell.in_pip.get_untracked()
            && untracked(lifecycle) != Lifecycle::Background
            && !self.downloading.get_untracked()
            && !self.selecting()
            && self.error.get_untracked().is_none()
    }

    pub(super) fn stop_at_end(self) {
        if self.full.get_untracked()
            && self.shell.preferences.with_untracked(|p| p.exit_fullscreen)
            && self.status.with_untracked(|s| s.foreground && !s.released)
            && self.can_auto_fullscreen()
        {
            self.set_full(false);
        } else {
            self.set_locked(false);
        }
    }

    pub(in crate::features) fn set_full(self, yes: bool) {
        self.on_start.with(|start| start.cancel());
        self.lock.set(false);
        self.cancel_hold();
        self.drawer.set(None);
        self.more_open.set(false);
        if yes && self.reader.open.get_untracked() {
            self.reader.restore_full.replace(false);
            self.close_reader();
        }
        self.end_sample();
        self.full.set(yes);
        if !self.audio_only()
            && (self.danmaku.get_untracked().enabled()
                || self.captions.content.with_untracked(Option::is_some))
        {
            self.draw_layers(self.position());
        }
        host_post("giligili.fullscreen", Value::Bool(yes));
        // Auto-rotate landscape videos into landscape fullscreen on Phone (fixes B2).
        // Portrait videos (`source_aspect < 1.15`) stay upright; exiting fullscreen
        // releases orientation via `giligili.fullscreen(false)`.
        if yes && !self.audio_only() {
            let aspect = untracked(|| self.inline_aspect());
            if self
                .shell
                .policy_untracked()
                .auto_landscape_fullscreen(self.shell.can_rotate.get_untracked(), aspect)
            {
                host_post("giligili.rotate", Value::String("landscape".into()));
            }
        }
        self.tool.set(None);
        self.reveal();
    }

    pub(in crate::features) fn ended(self) -> bool {
        !self.shell.in_pip.get()
            && !self.audio_only()
            && !self.showing_story()
            && !self.access.get().is_limited()
            && self.error.get().is_none()
            && self
                .status
                .with(|s| s.phase == "ended" && !s.released && s.foreground)
    }

    pub fn fills_window(self) -> bool {
        self.full.get() || self.theater.get() || self.shell.in_pip.get()
    }

    pub(in crate::features) fn dismiss_drawer(self) {
        self.drawer.set(None);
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
        } else if self.lock.active.get_untracked() {
            self.set_locked(false);
        } else if self.sleep_menu.active() {
            self.sleep_menu.back(|message| self.timer_done(message));
        } else if self.statistics.visible.get_untracked() {
            self.hide_statistics();
        } else if self.more_open.get_untracked() {
            self.close_more_tools();
        } else if self.drawer.get_untracked().is_some() {
            self.dismiss_drawer();
        } else if let Some(menu) = self.menu.get_untracked() {
            self.menu_back(menu);
        } else if self.reader.open.get_untracked() {
            self.close_reader();
        } else if self.full.get_untracked() {
            self.set_full(false);
        } else if self.theater.get_untracked() {
            self.theater.set(false);
            self.reveal();
        } else {
            return false;
        }
        true
    }

    pub(super) fn choices(self) -> Option<Choices> {
        self.catalog
            .with(|session| session.as_ref().map(Playback::choices))
            .or_else(|| self.restore_choices.get())
    }

    pub fn checkpoint(self) -> Checkpoint {
        let position = if self.story.open() {
            self.position().saturating_sub(240)
        } else if self.status.with_untracked(|s| s.phase == "ended") {
            0
        } else {
            self.position()
        };
        Checkpoint {
            theater: self.theater.get_untracked(),
            clip: self.active_clip(),
            story: self.story.bookmark(),
            position: Duration::from_millis(position),
            muted: self.levels.muted.get_untracked(),
            volume: self.levels.volume.get_untracked(),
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

    /// Explicitly stop the native decoder and clear `source` to `Null` on exit so
    /// no background audio or decoder lingers after leaving Detail.
    pub fn leave(self) {
        self.request.cancel();
        self.stall.cancel();
        self.hide.cancel();
        self.clear_hint.cancel();
        self.menu_reveal.cancel();
        self.layers.reset();
        self.captions.reset();
        self.guide.reset();
        self.cancel_hold();
        self.end_sample();
        self.levels.clear();
        self.statistics.close();
        self.sleep_menu.dismiss();
        self.time.close();
        self.more_open.set(false);
        self.drawer.set(None);
        self.shell.sleep.cancel_waiting();
        self.resume_check.cancel();
        self.persist();
        if let Some(mut watch) = self.watch.replace(None) {
            watch.flush();
        }
        self.id.replace(0);
        if self.full.get_untracked() {
            host_post("giligili.fullscreen", Value::Bool(false));
        }
        self.video.command("stop", Value::Null);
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
        Toolbar {
            tv: policy.is_tv(),
            phone: self.shell.family == UiFamily::Phone,
            small: !policy.player_shows_skip_buttons(stage_w),
            compact: stage_w < COMPACT_WIDTH,
            offline: self.offline.is_some(),
            audio_only: self.mode.get_untracked().audio_only(),
            background_audio: self.shell.background_audio,
            pip: self.shell.pip,
            rotate: self.shell.can_rotate.get_untracked(),
            full: self.full.get_untracked(),
            has_next: self.shell.family == UiFamily::LargeScreen && self.can_step(true),
            wide: stage_w >= if policy.is_tv() { 920. } else { 740. },
            has_episodes: self.has_episodes(),
            has_related: detail.local().is_none(),
            has_comments: detail.local().is_none()
                && self
                    .shell
                    .preferences
                    .with(|p| p.show_comments(detail.series().is_some())),
        }
    }

    pub(super) fn open_more_tools(self) {
        self.cancel_hold();
        self.stall.cancel();
        self.end_sample();
        self.levels.clear();
        self.hide.cancel();
        self.menu.set(None);
        self.drawer.set(None);

        let policy = self.shell.policy_untracked();
        let audio = self.audio_only();
        let mut entries = Vec::new();
        let mut actions = Vec::new();
        let mut push = |entry: ToolEntry, act: Option<MoreToolAction>| {
            entries.push(entry);
            actions.push(act);
        };

        if self.offline.is_none() {
            let quality = self.quality.get_untracked();
            push(
                ToolEntry::submenu(
                    "more-quality",
                    SETTINGS,
                    if audio {
                        "音质与画面"
                    } else {
                        "画质与编码"
                    },
                    (!quality.is_empty()).then_some(quality),
                ),
                Some(MoreToolAction::Video),
            );
        }
        if self.offline.is_none() && (self.can_listen() || audio) {
            push(
                ToolEntry::toggle("more-audio-only", SOUND, "仅播放音频", audio),
                Some(MoreToolAction::AudioOnly),
            );
        }
        push(
            ToolEntry::submenu(
                "more-speed",
                tokens::icons::SPEED,
                "播放速度",
                Some(format!("{}×", self.speed.get_untracked())),
            ),
            Some(MoreToolAction::Speed),
        );
        if !audio {
            push(
                ToolEntry::submenu(
                    "more-danmaku",
                    CHAT,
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
        let vol_summary = if self.silent_untracked() {
            "静音".into()
        } else {
            format!("{}%", self.levels.volume.get_untracked().level)
        };
        push(
            ToolEntry::submenu(
                "more-sound",
                if self.silent_untracked() { MUTE } else { SOUND },
                if self.levels.light.get_untracked().is_some() && !audio && !policy.is_tv() {
                    "声音与亮度"
                } else {
                    "播放器音量"
                },
                Some(vol_summary),
            ),
            Some(MoreToolAction::Sound),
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
        }
        push(
            ToolEntry::submenu("more-end", tokens::icons::REPEAT, "播完后", None),
            Some(MoreToolAction::EndBehavior),
        );
        if self.has_markers() {
            push(
                ToolEntry::submenu("more-markers", CLOCK, "片段标记", None),
                Some(MoreToolAction::Markers),
            );
        }
        push(
            ToolEntry::submenu("more-time", COPY, "时间与分享", None),
            Some(MoreToolAction::TimeShare),
        );
        push(
            ToolEntry::submenu("more-timer", CLOCK, "定时暂停", self.shell.sleep.summary()),
            Some(MoreToolAction::Timer),
        );
        push(
            ToolEntry::action("more-stats", STATS, "播放统计"),
            Some(MoreToolAction::Statistics),
        );
        if self.full.get_untracked() && !audio {
            push(
                ToolEntry::action("more-lock", tokens::icons::LOCK, "锁定控件"),
                Some(MoreToolAction::Lock),
            );
        }
        if policy.is_tv() && self.full.get_untracked() {
            push(
                ToolEntry::action("more-exit-full", SMALL, "退出全屏"),
                Some(MoreToolAction::ExitFullscreen),
            );
        }

        let first = self
            .more_parent
            .replace(None)
            .and_then(|parent| actions.iter().position(|action| *action == Some(parent)))
            .or_else(|| entries.iter().position(ToolEntry::is_focusable))
            .unwrap_or(0);
        let speed = self.speed.get_untracked();
        let quality_label = if audio {
            "音频".to_owned()
        } else {
            let q = self.quality.get_untracked();
            q.split_whitespace().next().unwrap_or("默认").to_owned()
        };
        let sleep_summary = self.shell.sleep.summary();
        let sleep_active = sleep_summary.is_some();
        let quick_tiles = vec![
            QuickActionTile::new("more-speed", tokens::icons::SPEED, "倍速")
                .with_value(format!("{speed}×"))
                .active((speed - 1.0).abs() > 0.01),
            QuickActionTile::new("more-quality", SETTINGS, "清晰度")
                .with_value(quality_label)
                .enabled(self.offline.is_none()),
            QuickActionTile::new("more-audio-only", SOUND, "仅音频")
                .with_value(if audio { "开启" } else { "关闭" })
                .active(audio)
                .enabled(self.offline.is_none() && (self.can_listen() || audio)),
            QuickActionTile::new("more-timer", CLOCK, "定时暂停")
                .with_value(sleep_summary.unwrap_or_else(|| "关闭".into()))
                .active(sleep_active),
        ];
        let quick_ids = vec![
            MoreToolAction::Speed,
            MoreToolAction::Video,
            MoreToolAction::AudioOnly,
            MoreToolAction::Timer,
        ];
        self.more_quick_ids.replace(quick_ids);
        self.more_quick_actions.set(quick_tiles);
        self.more_actions.replace(actions);
        self.more_entries.set(entries);
        self.more_focus.set(first);
        if self.use_popover() {
            self.tools.set(true);
        }
        self.more_open.set(true);
    }

    pub(super) fn close_more_tools(self) {
        self.more_open.set(false);
        self.reveal();
    }

    pub(super) fn choose_more_quick(self, index: usize) {
        let Some(action) = self.more_quick_ids.with(|a| a.get(index).copied()) else {
            return;
        };
        self.more_open.set(false);
        self.run_more_action(action);
    }

    pub(super) fn choose_more_tool(self, index: usize) {
        let Some(Some(action)) = self.more_actions.with(|a| a.get(index).copied()) else {
            return;
        };
        self.more_open.set(false);
        self.run_more_action(action);
    }

    fn run_more_action(self, action: MoreToolAction) {
        match action {
            MoreToolAction::Video => self.show_menu(Menu::Video),
            MoreToolAction::AudioOnly => self.toggle_audio(),
            MoreToolAction::Speed => self.show_menu(Menu::Speed),
            MoreToolAction::Captions => self.subtitle_menu(),
            MoreToolAction::Danmaku => self.show_menu(Menu::Comments(None)),
            MoreToolAction::Sound => self.show_menu(Menu::Sound),
            MoreToolAction::Fit => self.show_menu(Menu::Fit),
            MoreToolAction::EndBehavior => self.end_options(),
            MoreToolAction::TimeShare => self.show_menu(Menu::Time),
            MoreToolAction::Markers => self.show_menu(Menu::Markers),
            MoreToolAction::Timer => self.activate(Tool::Timer),
            MoreToolAction::Statistics => self.activate(Tool::Statistics),
            MoreToolAction::Lock => self.set_locked(true),
            MoreToolAction::ExitFullscreen => self.set_full(false),
        }
        if self.menu.get_untracked().is_some() {
            self.more_parent.replace(Some(action));
        }
    }

    pub fn key(self, key: &str) -> bool {
        if self.triggers.settings.get_untracked() {
            return true;
        }
        if self.lock.intercept(key, || self.set_locked(false)) || self.story_key(key) {
            return true;
        }
        if self.sleep_menu.active() {
            self.sleep_menu.key(key, |message| self.timer_done(message));
            return true;
        }
        if self.statistics.visible.get_untracked() {
            self.statistics
                .key(step_key(key, false), move || self.hide_statistics());
            return true;
        }
        if key != "right" {
            self.cancel_hold();
        }
        if self.more_open.get_untracked() {
            let entries = self.more_entries.get_untracked();
            return more_tools_key(
                key,
                &entries,
                self.more_focus,
                || self.close_more_tools(),
                |i| self.choose_more_tool(i),
            );
        }
        if let Some(menu) = self.menu.get_untracked() {
            self.triggers.pin();
            if menu == Menu::Speed
                && !self.shell.tv
                && (self.popover_tool(menu).is_some() || self.full.get_untracked())
            {
                let index = self.item.get_untracked();
                match key {
                    "left" | "up" | "shiftTab" => self.item.set(index.saturating_sub(1)),
                    "right" | "down" | "tab" => self
                        .item
                        .set((index + 1).min(self.rates.with(|rates| rates.len()) - 1)),
                    "ok" => self.choose(menu, index),
                    "back" | "menu" => self.menu_back(menu),
                    _ => {}
                }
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
            if key == "right" && self.shell.family == UiFamily::Phone {
                self.menu_back(menu);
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
        if self.reader_key(key) {
            return true;
        }
        if matches!(key, "previous" | "next") && self.media_keys_seek() {
            self.seek_step(key == "next");
            return true;
        }
        // Minimalist TV inline preview: OK enters fullscreen immediately; Down/Right return
        // `false` so Detail moves cleanly to the Action Bar or Right Tabs in 1 press.
        if self.shell.policy_untracked().is_tv() && !self.full.get_untracked() {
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
            "down" if self.full.get_untracked() => {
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
            Tool::Episodes => {
                self.hide.cancel();
                self.drawer.set(Some(FullscreenDrawerTab::Episodes));
            }
            Tool::Related => {
                self.hide.cancel();
                self.drawer.set(Some(FullscreenDrawerTab::Related));
            }
            Tool::Comments => {
                self.hide.cancel();
                self.drawer.set(Some(FullscreenDrawerTab::Comments));
            }
            Tool::DanmakuSettings => self.show_menu(Menu::Comments(None)),
            Tool::DanmakuList => {
                self.hide.cancel();
                self.drawer.set(Some(FullscreenDrawerTab::Danmaku));
            }
            Tool::Danmaku => {
                self.danmaku.update(|d| d.toggle());
                self.comments_changed();
                self.message(if self.danmaku.get_untracked().enabled() {
                    "弹幕已开启"
                } else {
                    "弹幕已关闭"
                });
            }
            Tool::Subtitles => self.subtitle_menu(),
            Tool::Video => self.show_menu(Menu::Video),
            Tool::Rate => self.show_menu(Menu::Speed),
            Tool::More => self.open_more_tools(),
            Tool::Fit => self.show_menu(Menu::Fit),
            Tool::Rotate if self.full.get_untracked() && !self.audio_only() => {
                self.reveal();
                self.shell
                    .rotate_screen(move || self.message("当前窗口无法旋转"));
            }
            Tool::Rotate => {}
            Tool::Lock => self.set_locked(!self.lock.active.get_untracked()),
            Tool::Background => self.toggle_background(),
            Tool::Timer => {
                self.hide.cancel();
                self.levels.clear();
                self.end_sample();
                self.sleep_menu.show();
            }
            Tool::Statistics => {
                if self.id.get() == 0 {
                    self.message("正在获取片源");
                    return;
                }
                self.hide.cancel();
                self.levels.clear();
                self.end_sample();
                self.statistics.open(self.video);
            }
            Tool::Expand => self.set_full(!self.full.get_untracked()),
            Tool::Picture if !self.status.with_untracked(|s| s.playing && s.first_frame) => {
                self.message("开始播放后可进入画中画")
            }
            Tool::Picture => self
                .shell
                .picture_in_picture(move || self.message("暂时无法进入画中画")),
        }
    }

    pub fn download_quality(self) -> Option<(u32, Option<u32>)> {
        self.catalog
            .with(|c| c.as_ref().and_then(Playback::download_quality))
    }

    pub fn request_download(self) {
        if self.access.get_untracked().is_limited() {
            self.message(match self.access.get_untracked() {
                PlaybackAccess::Partial { .. } => "片源不完整，无法离线下载",
                _ => "试看内容不能离线下载",
            });
        } else if self.shell.offline && self.download_quality().is_some() {
            self.command("pause", Value::Null);
            self.menu.set(None);
            self.more_open.set(false);
            self.drawer.set(None);
            self.downloading.set(true);
        } else {
            self.message("当前内容暂不可下载");
        }
    }

    pub(super) fn timer_done(self, message: Option<String>) {
        self.reveal();
        if let Some(message) = message {
            self.message(message);
        }
    }

    pub(super) fn on_alarm(self, wait: bool) {
        self.sleep_menu.dismiss();
        if wait
            && self.status.with_untracked(|s| s.playing && !s.released)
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
        self.statistics.close();
        self.reveal();
    }

    pub fn selecting(self) -> bool {
        self.triggers.settings.get_untracked()
            || self.locator_open.get()
            || self.sleep_menu.active()
            || self.statistics.visible.get_untracked()
            || self.more_open.get_untracked()
            || self.drawer.get_untracked().is_some()
            || self.menu.get_untracked().is_some()
            || self.reader.open.get_untracked()
            || self.story.open()
    }

    pub fn seek_to(self, seconds: f64) {
        if seconds.is_finite() && seconds >= 0. {
            self.command("seek", json!((seconds * 1000.) as u64));
        }
    }

    pub(super) fn options(self, menu: Menu) -> Vec<String> {
        match menu {
            Menu::Video | Menu::Audio => self.stream_labels(menu),
            Menu::Time => self.time_labels(),
            Menu::Markers => self.marker_labels(),
            Menu::End => self.end_labels(),
            Menu::Order => ui_model::playlist::ORDERS
                .iter()
                .map(|(_, label)| (*label).into())
                .collect(),
            Menu::Sound => self.sound_labels(),
            Menu::Speed => self.rates.with(|rates| {
                rates
                    .iter()
                    .map(|&s| {
                        if !self.shell.tv && s % 10 == 0 {
                            format!("{:.1}×", f64::from(s) / 100.)
                        } else {
                            format!("{}×", f64::from(s) / 100.)
                        }
                    })
                    .collect()
            }),
            Menu::Fit => self.picture_labels(),
            Menu::Caption(panel) => self.captions.labels(panel),
            Menu::Comments(None) => Self::comment_labels(),
            Menu::Comments(Some(c)) => self.danmaku.with_untracked(|p| c.labels(p)),
        }
    }

    pub(super) fn selected(self, menu: Menu) -> usize {
        match menu {
            Menu::Speed => untracked(|| self.rate_index()),
            Menu::Time | Menu::Markers => 0,
            Menu::End => self.end_index(),
            Menu::Order => self.order_index(),
            Menu::Sound => self.sound_index(),
            Menu::Fit => self.picture_choice(),
            Menu::Caption(panel) => self.captions.current(panel),
            Menu::Comments(None) => 0,
            Menu::Comments(Some(c)) => c.selected(&self.danmaku.get_untracked()),
            Menu::Video | Menu::Audio => self.stream_index(menu),
        }
    }

    pub(super) fn show_menu(self, menu: Menu) {
        self.show_menu_at(menu, None);
    }

    pub(super) fn show_menu_at(self, menu: Menu, focus: Option<usize>) {
        self.cancel_hold();
        self.stall.cancel();
        self.end_sample();
        self.levels.clear();
        self.more_open.set(false);
        let labels = self.options(menu);
        if labels.is_empty() {
            return;
        }
        let len = labels.len();
        self.menu_labels.replace(labels);
        let selected = self.selected(menu);
        self.checked.replace(selected);
        let first = if menu == Menu::Video && self.audio_only() {
            0
        } else {
            selected
        };
        let popover = self.popover_tool(menu);
        let first = if menu == Menu::Sound && (popover.is_some() || !self.shell.tv) {
            self.volume_row()
        } else {
            first
        };
        if let Some(tool) = popover
            && self.shell.keys.get_untracked()
            && self.tool.get_untracked().is_none()
        {
            self.tool.set(Some(tool));
        }
        self.item.set(focus.unwrap_or(first).min(len - 1));
        self.menu.set(Some(menu));
        self.menu_reveal.start(async move {
            next_frame().await;
            if self.menu.get_untracked() == Some(menu) {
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
        if self.menu.get_untracked() != Some(menu) {
            return;
        }
        if menu == Menu::Speed
            && (self.popover_tool(menu).is_some() || (!self.shell.tv && self.full.get_untracked()))
        {
            if let Some(rate) = self.rates.with(|rates| rates.get(index).copied()) {
                self.item.set(index);
                self.apply_rate(rate);
            }
            return;
        }
        if self.shell.family == UiFamily::LargeScreen
            && matches!(menu, Menu::Video | Menu::Caption(captions::Panel::Tracks))
        {
            self.triggers.parent.replace(index);
        }
        if !matches!(menu, Menu::Comments(_) | Menu::Time) {
            self.menu.set(None);
        }
        match menu {
            Menu::Time => self.choose_time(index),
            Menu::Markers => self.choose_marker(index),
            Menu::End => self.choose_end(index),
            Menu::Order => self.choose_order(index),
            Menu::Sound => self.choose_level(index),
            Menu::Speed => {
                if let Some(rate) = self.rates.with(|rates| rates.get(index).copied()) {
                    self.apply_rate(rate);
                }
            }
            Menu::Fit => self.choose_picture(index),
            Menu::Caption(_) => self.choose_caption(index),
            Menu::Comments(control) => self.choose_comment(control, index),
            Menu::Video | Menu::Audio => self.choose_stream(index),
        }
        self.reveal();
    }
}
