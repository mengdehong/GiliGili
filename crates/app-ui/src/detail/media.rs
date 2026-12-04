mod translation;

use std::{
    num::NonZeroU64,
    time::{Duration, Instant},
};

use app_core::{
    RequestError,
    pgc::PlaybackEpisode,
    streams::{
        AudioTranslation, Rebuffering, RebufferingPhase, Selection, StreamCatalog, VideoQuality,
        VideoQualityPreference,
    },
};
use gpui_kit::{
    Context, Div, ElementId, FontWeight, Task, Window,
    assets::IconName,
    component::{
        Icon, Sizable,
        button::{Button, ButtonVariants},
        popover::Popover,
        tab::{Tab, TabBar},
    },
    div,
    prelude::*,
    px, rgb,
};
use media_core::source::LocalMedia;

use crate::{
    CurrentSettings,
    preferences::media::{MediaChange, MediaPrefs, StreamPrefs},
    ui, volume_control,
};
use media_core::{
    playback::{Command, HardwareDecode, Phase, SuperResolution},
    source::Source,
};

use super::{DetailView, Load, Playback, Progress, chrome::ControlPanel};

pub(super) enum ResolvedPlayback {
    Local(Box<LocalMedia>),
    Online(StreamCatalog, StreamPrefs),
}

#[derive(Default)]
pub(super) struct MediaState {
    pub(super) audio_only: bool,
    streams: Option<SelectedStreams>,
    pub(super) super_resolution: Option<SuperResolution>,
    cdn: Option<CdnSelection>,
    translation: translation::TranslationState,
}

#[derive(PartialEq, Eq)]
enum CdnSelection {
    Auto,
    Host(String),
}

struct SelectedStreams {
    catalog: StreamCatalog,
    selection: Selection,
    profile: StreamPrefs,
    automatic: Option<AutomaticQuality>,
}

#[derive(Default)]
struct AutomaticQuality {
    buffering: Rebuffering,
    timer: Option<Task<()>>,
}

impl SelectedStreams {
    fn selection_in(&self, catalog: &StreamCatalog, profile: &StreamPrefs) -> Selection {
        let video = &self.catalog.video[self.selection.video];
        let audio = self
            .selection
            .audio
            .map(|index| self.catalog.audio[index].quality);
        let preferred = VideoQuality::from_code(video.quality)
            .map_or(profile.video_quality, VideoQualityPreference::Fixed);
        let defaults = catalog.default_selection(preferred, profile.audio, &profile.codecs);
        Selection {
            video: catalog
                .video_for_quality(video.quality, video.codec, &profile.codecs)
                .unwrap_or(defaults.video),
            audio: audio
                .and_then(|quality| {
                    catalog
                        .audio
                        .iter()
                        .position(|track| track.quality == quality)
                })
                .or(defaults.audio),
        }
    }
}

fn compact_quality_label(label: &str) -> &str {
    match label.split_once(' ') {
        Some((value, "高清" | "准高清" | "标清" | "流畅")) => value,
        _ => label,
    }
}

impl MediaState {
    pub(super) fn quality(&self) -> Option<u32> {
        let streams = self.streams.as_ref()?;
        Some(streams.catalog.video[streams.selection.video].quality)
    }

    pub(super) fn resolve(&mut self, playback: ResolvedPlayback, prefs: &MediaPrefs) -> Source {
        match playback {
            ResolvedPlayback::Local(local) => Source::Local(*local),
            ResolvedPlayback::Online(catalog, profile) => {
                let automatic = self.streams.as_ref().map_or(
                    profile.video_quality == VideoQualityPreference::Automatic,
                    |streams| streams.automatic.is_some(),
                );
                let selection = self.streams.as_ref().map_or_else(
                    || {
                        catalog.default_selection(
                            profile.video_quality,
                            profile.audio,
                            &profile.codecs,
                        )
                    },
                    |streams| streams.selection_in(&catalog, &profile),
                );
                self.streams = Some(SelectedStreams {
                    catalog,
                    selection,
                    profile,
                    automatic: automatic.then(AutomaticQuality::default),
                });
                Source::Online(self.online_source(prefs).expect("streams were selected"))
            }
        }
    }

    pub(super) fn is_preview(&self) -> bool {
        self.streams
            .as_ref()
            .is_some_and(|streams| streams.catalog.preview)
    }

    pub(super) fn selected_translation(&self) -> Option<AudioTranslation> {
        let translation = &self.streams.as_ref()?.catalog.translation;
        (*translation != AudioTranslation::Off).then(|| translation.clone())
    }

    fn online_source(&self, prefs: &MediaPrefs) -> Option<media_core::source::Media> {
        let streams = self.streams.as_ref()?;
        Some(streams.catalog.media(
            streams.selection,
            self.cdn_host(prefs),
            prefs.audio_follows_cdn,
            self.audio_only,
        ))
    }

    fn cdn_host<'a>(&'a self, prefs: &'a MediaPrefs) -> Option<&'a str> {
        match &self.cdn {
            Some(CdnSelection::Auto) => None,
            Some(CdnSelection::Host(host)) => Some(host),
            None => prefs.cdn_host.as_deref(),
        }
    }

    pub(super) fn reset_cdn(&mut self) {
        self.cdn = None;
    }

    pub(super) fn clear_streams(&mut self) {
        self.streams = None;
        self.translation = translation::TranslationState::default();
    }

    pub(super) fn reset_picture(&mut self) {
        self.super_resolution = None;
    }

    pub(super) fn reset_quality_monitor(&mut self) {
        if let Some(automatic) = self
            .streams
            .as_mut()
            .and_then(|streams| streams.automatic.as_mut())
        {
            *automatic = AutomaticQuality::default();
        }
    }
}

impl DetailView {
    pub fn set_media_preferences(
        &mut self,
        prefs: MediaPrefs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = self.player_volume();
        self.media_prefs = prefs;
        let volume = self.player_volume();
        if previous != volume {
            self.volume_slider.update(cx, |slider, cx| {
                slider.set_value(volume_control::fraction(volume), window, cx);
            });
            self.apply_player_volume(previous.level, cx);
        }
        cx.notify();
    }

    pub(super) fn bangumi_episode(&self) -> Option<NonZeroU64> {
        match self.season.as_ref()?.playback_episode()? {
            PlaybackEpisode::Bangumi(id) => Some(id),
            PlaybackEpisode::Course { .. } => None,
        }
    }

    pub(super) fn super_resolution(&self, cx: &Context<Self>) -> SuperResolution {
        self.media.super_resolution.unwrap_or_else(|| {
            let bangumi = self.bangumi_episode().is_some()
                || self
                    .cached_entry(cx)
                    .is_some_and(|entry| entry.episode.episode_id.is_some());
            if bangumi {
                self.media_prefs.bangumi_super_resolution
            } else {
                SuperResolution::Off
            }
        })
    }

    pub(super) fn player_volume(&self) -> media_core::playback::Volume {
        self.volume_input.effective(self.media_prefs.volume)
    }

    pub(super) fn step_player_volume(
        &mut self,
        delta: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(fraction) = self.volume_input.stepped(self.media_prefs.volume, delta) else {
            return;
        };
        self.volume_slider
            .update(cx, |slider, cx| slider.set_value(fraction, window, cx));
        self.adjust_volume(fraction, true, cx);
    }

    pub(super) fn toggle_player_mute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let previous = self.player_volume().level;
        self.volume_input.muted = !self.volume_input.muted;
        let volume = self.player_volume();
        self.volume_slider.update(cx, |slider, cx| {
            slider.set_value(volume_control::fraction(volume), window, cx);
        });
        self.apply_player_volume(previous, cx);
    }

    pub(super) fn adjust_volume(&mut self, fraction: f32, commit: bool, cx: &mut Context<Self>) {
        let previous = self.player_volume().level;
        let limit = self.media_prefs.volume.limit;
        let level = (fraction.clamp(0., 1.) * f32::from(limit)).round() as u16;
        self.volume_input.muted = false;
        self.media_prefs.volume.level = level;
        self.apply_player_volume(previous, cx);
        if commit {
            cx.emit(MediaChange::Volume(level));
        }
    }

    fn apply_player_volume(&mut self, previous: u16, cx: &mut Context<Self>) {
        let level = self.player_volume().level;
        if previous == level {
            return;
        }
        if let Playback::Active { player, .. } = &self.playback {
            player.send(Command::SetVolume(level));
        }
        if (previous == 0) != (level == 0) {
            self.sync_subtitles(cx);
        }
        cx.notify();
    }

    pub fn playing_vod(&self) -> bool {
        matches!(&self.playback, Playback::Active { status, .. }
            if status.duration > 0. && matches!(status.phase, Phase::Playing | Phase::Buffering))
    }

    pub fn pause_for_timer(&mut self, cx: &mut Context<Self>) {
        self.play_on_load = false;
        self.paused_while_hidden = false;
        self.media.reset_quality_monitor();
        match &mut self.playback {
            Playback::Active {
                player,
                initial,
                status,
                ..
            } => {
                player.send(Command::SetPaused(true));
                if status.phase == Phase::Loading {
                    initial.paused = true;
                }
            }
            Playback::Resolving => {
                self.playback_request.take();
                self.playback = Playback::Idle;
                self.fullscreen.pending = false;
                self.clear_timeline(cx);
                cx.notify();
            }
            _ => {}
        }
    }

    pub(super) fn selection_start(&self) -> Option<media_core::playback::Start> {
        let (status, initial, checkpoint, progress) = match &self.playback {
            Playback::Active {
                status,
                initial,
                checkpoint,
                progress,
                ..
            } => (status, initial, checkpoint, progress),
            Playback::Failed { retry, .. } => return *retry,
            _ => return None,
        };
        Some(if status.phase == Phase::Loading {
            *initial
        } else {
            let position = match progress {
                super::Progress::Seeking { position, .. } | super::Progress::Dragging(position) => {
                    Duration::try_from_secs_f64(*position).ok()
                }
                super::Progress::Following => status.confirmed_position.or(checkpoint.position),
            };
            media_core::playback::Start {
                position,
                paused: self.paused_while_hidden
                    || matches!(status.phase, Phase::Paused | Phase::Ended),
            }
        })
    }

    fn restart_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(start) = self.selection_start() else {
            return;
        };
        let Load::Ready(video) = &self.detail else {
            return;
        };
        let title = video.detail.title.clone();
        let source = if let Some(entry) = self.cached_entry(cx) {
            match self.api.offline().media(entry) {
                Ok(media) => Source::Local(media),
                Err(error) => {
                    self.playback = Playback::Failed {
                        error: RequestError::Retryable(format!("无法读取缓存媒体。{error}")),
                        retry: Some(start),
                    };
                    cx.notify();
                    return;
                }
            }
        } else if let Some(media) = self.media.online_source(&self.media_prefs) {
            Source::Online(media)
        } else {
            return;
        };
        self.cancel_player_input(cx);
        self.frame
            .update(cx, |frame, cx| frame.replace(None, window, cx));
        self.start_player(source, title, start, window, cx);
    }

    fn set_streams(&mut self, selection: Selection, window: &mut Window, cx: &mut Context<Self>) {
        let Some(streams) = &mut self.media.streams else {
            return;
        };
        if streams.selection == selection {
            return;
        }
        streams.selection = selection;
        self.restart_selection(window, cx);
    }

    fn select_quality(&mut self, quality: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(streams) = &mut self.media.streams else {
            return;
        };
        let current = &streams.catalog.video[streams.selection.video];
        let video = if current.quality == quality {
            streams.selection.video
        } else if let Some(video) =
            streams
                .catalog
                .video_for_quality(quality, current.codec, &streams.profile.codecs)
        {
            video
        } else {
            return;
        };
        streams.automatic = None;
        let selection = Selection {
            video,
            ..streams.selection
        };
        self.set_streams(selection, window, cx);
        cx.notify();
    }

    fn select_automatic_quality(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(streams) = &mut self.media.streams else {
            return;
        };
        if streams.automatic.is_some() {
            return;
        }
        let Some(video) = streams.catalog.highest_video(&streams.profile.codecs) else {
            return;
        };
        streams.automatic = Some(AutomaticQuality::default());
        let selection = Selection {
            video,
            ..streams.selection
        };
        self.set_streams(selection, window, cx);
        self.watch_automatic_quality(window, cx);
        cx.notify();
    }

    fn rebuffering_phase(&self) -> RebufferingPhase {
        if self.media.audio_only
            || self.paused_while_hidden
            || self.return_playback.is_some()
            || self.previewing_segment()
            || self.interaction_waiting()
        {
            return RebufferingPhase::Inactive;
        }
        match &self.playback {
            Playback::Active {
                status,
                progress: Progress::Following,
                ..
            } if status.confirmed_position.is_some() => match status.phase {
                Phase::Playing => RebufferingPhase::Playing,
                Phase::Buffering => RebufferingPhase::Buffering,
                _ => RebufferingPhase::Inactive,
            },
            _ => RebufferingPhase::Inactive,
        }
    }

    pub(super) fn watch_automatic_quality(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .media
            .streams
            .as_ref()
            .is_none_or(|streams| streams.automatic.is_none())
        {
            return;
        }
        let phase = self.rebuffering_phase();
        let Some(streams) = &mut self.media.streams else {
            return;
        };
        let Some(automatic) = &mut streams.automatic else {
            return;
        };
        let Some(deadline) = automatic.buffering.observe(phase, Instant::now()) else {
            automatic.timer = None;
            return;
        };
        if automatic.timer.is_some() {
            return;
        }
        let Some(video) = streams
            .catalog
            .lower_video(streams.selection, &streams.profile.codecs)
        else {
            return;
        };
        let selection = Selection {
            video,
            ..streams.selection
        };
        automatic.timer = Some(cx.spawn_in(window, async move |view, cx| {
            cx.background_executor()
                .timer(deadline.saturating_duration_since(Instant::now()))
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                if view.rebuffering_phase() == RebufferingPhase::Buffering {
                    view.set_streams(selection, window, cx);
                } else {
                    view.watch_automatic_quality(window, cx);
                }
            });
        }));
    }

    fn set_cdn(&mut self, choice: CdnSelection, window: &mut Window, cx: &mut Context<Self>) {
        if self.media.cdn.as_ref() != Some(&choice) {
            self.media.cdn = Some(choice);
            self.restart_selection(window, cx);
        }
        self.close_control_panel();
        self.show_controls(window, cx);
        cx.notify();
    }

    pub(crate) fn cdn_sample(&self) -> Option<crate::settings_view::CdnSample> {
        if self.media.audio_only || self.media.streams.is_none() {
            return None;
        }
        let Load::Ready(video) = &self.detail else {
            return None;
        };
        let cid = self
            .interaction
            .active_cid()
            .unwrap_or(video.start.as_ref().ok()?.cid);
        Some(crate::settings_view::CdnSample {
            bvid: video.detail.bvid.clone(),
            cid,
            episode: self
                .season
                .as_ref()
                .and_then(|season| season.playback_episode()),
            title: video.detail.title.clone(),
        })
    }

    pub(super) fn stream_menu(&self, width: f32, cx: &Context<Self>) -> Option<Popover> {
        let streams = self.media.streams.as_ref()?;
        let (kind, label) = if self.media.audio_only {
            (
                "音质",
                streams
                    .selection
                    .audio
                    .map(|index| streams.catalog.audio[index].label.as_str())
                    .unwrap_or("音质"),
            )
        } else {
            (
                "画质",
                streams.catalog.video[streams.selection.video]
                    .label
                    .as_str(),
            )
        };
        let automatic = !self.media.audio_only && streams.automatic.is_some();
        let caption = format!(
            "{kind} · {label}{}",
            if automatic { "（自动）" } else { "" }
        );
        let trigger = ui::player::text_button(
            "track-settings",
            compact_quality_label(label).to_owned(),
            cx,
        )
        .px_2()
        .max_w(px(92.))
        .accessibility_label(caption.clone())
        .when(self.control_panel.is_none(), |button| {
            button.tooltip(caption)
        });
        let (content, preferred_width) = match self.control_panel {
            Some(ControlPanel::Cdn) => (Some(self.cdn_options(streams, cx)), 260.),
            panel => (
                (panel == Some(ControlPanel::Quality)).then(|| self.quality_options(streams, cx)),
                224.,
            ),
        };
        let scale = cx.global::<CurrentSettings>().0.scale().max(1.);
        Some(self.control_popover(
            "player-quality",
            ControlPanel::Quality,
            false,
            trigger,
            width.min(preferred_width * scale),
            content,
            cx,
        ))
    }

    pub(super) fn audio_mode_button(&self, cx: &Context<Self>) -> Option<Button> {
        if self.cached_audio()
            || !matches!(&self.detail, Load::Ready(video) if !video.detail.interactive)
        {
            return None;
        }
        let label = if self.media.audio_only {
            "返回视频"
        } else {
            "仅听音频"
        };
        Some(
            ui::button("audio-mode", label, false).on_click(cx.listener(|view, _, window, cx| {
                view.media.audio_only = !view.media.audio_only;
                view.fullscreen.pending = false;
                if view.is_player_fullscreen(window) && view.media.audio_only {
                    view.toggle_fullscreen(window, cx);
                }
                view.restart_selection(window, cx);
                view.close_control_panel();
                cx.notify();
            })),
        )
    }

    pub(super) fn has_cdn_choices(&self) -> bool {
        !self.media.audio_only
            && self
                .media
                .streams
                .as_ref()
                .is_some_and(|streams| !streams.catalog.cdn_hosts(streams.selection).is_empty())
    }

    fn quality_options(&self, streams: &SelectedStreams, cx: &Context<Self>) -> Div {
        let selection = streams.selection;
        let current = &streams.catalog.video[selection.video];
        let cdn_hosts = streams.catalog.cdn_hosts(selection);
        let heading = |label| div().text_sm().font_weight(FontWeight::MEDIUM).child(label);
        let muted = rgb(self.palette.muted);
        let mut qualities = std::collections::HashSet::new();
        let automatic = streams.automatic.is_some();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .font_features(ui::tabular_numbers())
            .when(!self.media.audio_only, |panel| {
                panel
                    .child(heading("画质"))
                    .child(
                        self.quality_row(
                            "stream-quality-auto",
                            compact_quality_label(&current.label),
                            true,
                            automatic,
                        )
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.close_control_panel();
                            view.select_automatic_quality(window, cx);
                            cx.notify();
                        })),
                    )
                    .children(streams.catalog.video.iter().filter_map(|track| {
                        let quality = track.quality;
                        qualities.insert(quality).then(|| {
                            self.quality_row(
                                ("stream-quality", quality as usize),
                                &track.label,
                                false,
                                !automatic && quality == current.quality,
                            )
                            .on_click(cx.listener(
                                move |view, _, window, cx| {
                                    view.close_control_panel();
                                    view.select_quality(quality, window, cx);
                                    cx.notify();
                                },
                            ))
                        })
                    }))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pt_1()
                    .when(!self.media.audio_only, |row| {
                        row.border_t_1().border_color(rgb(self.palette.border))
                    })
                    .map(|row| {
                        if !streams.catalog.audio.is_empty()
                            && (self.media.audio_only || current.separate_audio)
                        {
                            let has_bitrate = streams
                                .catalog
                                .audio
                                .iter()
                                .any(|track| track.label.ends_with(" kbps"));
                            row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(heading("音质"))
                                    .children(
                                        has_bitrate.then(|| {
                                            div().text_xs().text_color(muted).child("kbps")
                                        }),
                                    ),
                            )
                            .child(self.audio_quality_control(streams, cx))
                        } else {
                            row.child(heading("音质"))
                                .child(div().text_xs().text_color(muted).child("随视频流"))
                        }
                    }),
            )
            .when(!self.media.audio_only && !cdn_hosts.is_empty(), |panel| {
                let host = self.available_cdn_host(&cdn_hosts);
                panel.child(
                    div()
                        .mt_1()
                        .pt_1()
                        .border_t_1()
                        .border_color(rgb(self.palette.border))
                        .child(
                            Button::new("quality-cdn")
                                .ghost()
                                .small()
                                .w_full()
                                .px_1()
                                .justify_start()
                                .label("线路 (CDN)")
                                .accessibility_label(format!(
                                    "线路 (CDN) · {}",
                                    host.unwrap_or("默认")
                                ))
                                .child(div().flex_1())
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(host.unwrap_or("默认").to_owned()),
                                )
                                .child(
                                    Icon::new(IconName::ChevronRight)
                                        .size(px(14.))
                                        .text_color(muted),
                                )
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.open_control_panel(ControlPanel::Cdn, window, cx)
                                })),
                        ),
                )
            })
    }

    fn quality_row(
        &self,
        id: impl Into<ElementId>,
        label: &str,
        automatic: bool,
        selected: bool,
    ) -> Button {
        let (value, description) = label
            .split_once(' ')
            .filter(|(value, _)| value.as_bytes().first().is_some_and(u8::is_ascii_digit))
            .map_or((label, None), |(value, description)| {
                (value, Some(description))
            });
        let muted = rgb(self.palette.muted);
        let accent = rgb(self.palette.accent);
        Button::new(id)
            .ghost()
            .small()
            .w_full()
            .px_1()
            .justify_start()
            .toggled(selected)
            .when(selected, |row| row.bg(accent.opacity(0.09)))
            .accessibility_label(if automatic {
                format!("自动 · {label}")
            } else {
                label.to_owned()
            })
            .when(automatic, |row| {
                row.child(div().text_xs().text_color(muted).child("自动"))
            })
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child(value.to_owned()),
            )
            .children(description.map(|description| {
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(description.to_owned())
            }))
            .child(div().flex_1())
            .when(selected, |row| {
                row.child(Icon::new(IconName::Check).size(px(14.)).text_color(accent))
            })
    }

    fn audio_quality_control(&self, streams: &SelectedStreams, cx: &Context<Self>) -> TabBar {
        ui::page::segmented_filter("stream-audio", cx)
            .last_empty_space(div())
            .children(streams.catalog.audio.iter().map(|track| {
                let label = track.label.strip_suffix(" kbps").unwrap_or(&track.label);
                Tab::from(label.to_owned()).min_w(px(40.))
            }))
            .when_some(streams.selection.audio, TabBar::selected_index)
            .on_click(cx.listener(|view, &index: &usize, window, cx| {
                if let Some(streams) = &view.media.streams
                    && index < streams.catalog.audio.len()
                {
                    view.set_streams(
                        Selection {
                            audio: Some(index),
                            ..streams.selection
                        },
                        window,
                        cx,
                    );
                }
                cx.notify();
            }))
    }

    fn available_cdn_host<'a>(&'a self, hosts: &[String]) -> Option<&'a str> {
        self.media
            .cdn_host(&self.media_prefs)
            .filter(|host| hosts.iter().any(|choice| choice == host))
    }

    pub(super) fn cdn_button(&self, cx: &Context<Self>) -> Button {
        ui::button("switch-cdn", "切换线路 (CDN)", false)
            .ghost()
            .on_click(cx.listener(|view, _, window, cx| {
                view.open_control_panel(ControlPanel::Cdn, window, cx)
            }))
    }

    fn cdn_options(&self, streams: &SelectedStreams, cx: &Context<Self>) -> Div {
        let hosts = streams.catalog.cdn_hosts(streams.selection);
        let current = self.available_cdn_host(&hosts);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                ui::chip("cdn-back", "‹ 画质与音质", false, self.palette)
                    .w_full()
                    .child(div().flex_1())
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.open_control_panel(ControlPanel::Quality, window, cx)
                    })),
            )
            .child(
                ui::chip("cdn-auto", "自动选择线路", current.is_none(), self.palette)
                    .w_full()
                    .child(div().flex_1())
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.set_cdn(CdnSelection::Auto, window, cx)
                    })),
            )
            .children(hosts.into_iter().enumerate().map(|(index, host)| {
                let selected = current == Some(host.as_str());
                ui::chip(("cdn-host", index), host.clone(), selected, self.palette)
                    .w_full()
                    .tooltip(host.clone())
                    .child(div().flex_1())
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.set_cdn(CdnSelection::Host(host.clone()), window, cx)
                    }))
            }))
    }

    pub(super) fn super_resolution_options(&self, cx: &Context<Self>) -> Div {
        let preference = self.super_resolution(cx);
        let status = match &self.playback {
            Playback::Active { status, .. } if status.phase != Phase::Loading => Some(status),
            _ => None,
        };
        let available = self.media_prefs.hardware != HardwareDecode::Off
            && status.is_none_or(|status| status.supports_super_resolution);
        let notice = if self.media_prefs.hardware == HardwareDecode::Off {
            Some("超分辨率需要开启硬件解码")
        } else if !available {
            Some("当前渲染环境不支持超分辨率")
        } else if preference != SuperResolution::Off
            && status.is_some_and(|status| status.super_resolution == SuperResolution::Off)
        {
            Some("需要正在使用硬件解码，且显示区域大于原画尺寸")
        } else {
            None
        };
        super::options::row("超分辨率")
            .children(SuperResolution::ALL.iter().copied().map(|mode| {
                let button = ui::button(mode.label(), mode.label(), preference == mode);
                if !available && mode != SuperResolution::Off {
                    button.tab_stop(false).opacity(0.45)
                } else {
                    button.on_click(cx.listener(move |view, _, _, cx| {
                        view.media.super_resolution = Some(mode);
                        if let Playback::Active { player, .. } = &view.playback {
                            player.send(Command::SetSuperResolution(mode));
                        }
                        cx.notify();
                    }))
                }
            }))
            .children(notice.map(|notice| {
                div()
                    .text_sm()
                    .text_color(rgb(self.palette.muted))
                    .child(notice)
            }))
    }
}
