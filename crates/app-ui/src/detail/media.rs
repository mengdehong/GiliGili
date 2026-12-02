mod translation;

use std::{num::NonZeroU64, time::Duration};

use app_core::{
    RequestError,
    pgc::PlaybackEpisode,
    streams::{AudioTranslation, Selection, StreamCatalog},
};
use gpui_kit::{Context, Div, Stateful, Task, Window, div, prelude::*, rgb};
use media_core::source::LocalMedia;

use crate::{
    preferences::media::{MediaChange, MediaPrefs, StreamPrefs},
    ui, volume_control,
};
use media_core::{
    playback::{Command, HardwareDecode, Phase, SuperResolution},
    source::Source,
};

use super::{DetailView, Load, OptionsPage, Playback};

pub(super) enum ResolvedPlayback {
    Local(Box<LocalMedia>),
    Online(StreamCatalog, StreamPrefs),
}

#[derive(Default)]
pub(super) struct MediaState {
    pub(super) audio_only: bool,
    streams: Option<SelectedStreams>,
    super_resolution: Option<SuperResolution>,
    tests: CdnTests,
    translation: translation::TranslationState,
}

struct SelectedStreams {
    catalog: StreamCatalog,
    selection: Selection,
    profile: StreamPrefs,
}

impl SelectedStreams {
    fn selection_in(&self, catalog: &StreamCatalog, profile: &StreamPrefs) -> Selection {
        let video = &self.catalog.video[self.selection.video];
        let audio = self
            .selection
            .audio
            .map(|index| self.catalog.audio[index].quality);
        let defaults = catalog.default_selection(profile.video, profile.audio, &profile.codecs);
        Selection {
            video: catalog
                .video
                .iter()
                .position(|track| track.quality == video.quality && track.codec == video.codec)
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

#[derive(Default)]
enum CdnTests {
    #[default]
    Idle,
    Running {
        _task: Task<()>,
    },
    Done(Vec<(String, Result<u64, RequestError>)>),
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
                let selection = self.streams.as_ref().map_or_else(
                    || catalog.default_selection(profile.video, profile.audio, &profile.codecs),
                    |streams| streams.selection_in(&catalog, &profile),
                );
                self.tests = CdnTests::Idle;
                self.streams = Some(SelectedStreams {
                    catalog,
                    selection,
                    profile,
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
            prefs.cdn_host.as_deref(),
            prefs.audio_follows_cdn,
            self.audio_only,
        ))
    }

    pub(super) fn clear_streams(&mut self) {
        self.streams = None;
        self.tests = CdnTests::Idle;
        self.translation = translation::TranslationState::default();
    }

    pub(super) fn reset_picture(&mut self) {
        self.super_resolution = None;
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
        if streams.selection.video != selection.video {
            self.media.tests = CdnTests::Idle;
        }
        streams.selection = selection;
        self.restart_selection(window, cx);
    }

    fn select_quality(&mut self, quality: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(streams) = &self.media.streams else {
            return;
        };
        let codec = streams.catalog.video[streams.selection.video].codec;
        let Some((index, _)) = streams
            .catalog
            .video
            .iter()
            .enumerate()
            .filter(|(_, track)| track.quality == quality)
            .min_by_key(|(_, track)| {
                (
                    codec != track.codec,
                    track
                        .codec
                        .and_then(|codec| {
                            streams
                                .profile
                                .codecs
                                .iter()
                                .position(|&item| item == codec)
                        })
                        .unwrap_or(usize::MAX),
                )
            })
        else {
            return;
        };
        self.set_streams(
            Selection {
                video: index,
                ..streams.selection
            },
            window,
            cx,
        );
    }

    fn set_cdn(&mut self, host: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.media_prefs.cdn_host == host {
            return;
        }
        self.media_prefs.cdn_host = host.clone();
        cx.emit(MediaChange::Cdn(host));
        self.restart_selection(window, cx);
    }

    fn probe_cdn(&mut self, cx: &mut Context<Self>) {
        let Some(streams) = &self.media.streams else {
            return;
        };
        let endpoints = streams.catalog.cdn_probes(streams.selection);
        let api = self.api.clone();
        let task = cx.spawn(async move |this, cx| {
            let tests = endpoints
                .into_iter()
                .map(|endpoint| {
                    let api = api.clone();
                    cx.background_executor().spawn(async move {
                        let result = api.streams().probe_cdn(&endpoint);
                        (endpoint.host, result)
                    })
                })
                .collect::<Vec<_>>();
            let mut results = Vec::with_capacity(tests.len());
            for test in tests {
                results.push(test.await);
            }
            let _ = this.update(cx, |view, cx| {
                view.media.tests = CdnTests::Done(results);
                cx.notify();
            });
        });
        self.media.tests = CdnTests::Running { _task: task };
        cx.notify();
    }

    fn open_media_page(&mut self, page: OptionsPage, window: &mut Window, cx: &mut Context<Self>) {
        if page == OptionsPage::Timer {
            self.timer
                .update(cx, |timer, cx| timer.set_layout(self.palette, false, cx));
        }
        self.settings_open = !self.settings_open || self.options_page != page;
        self.options_page = page;
        if self.is_player_fullscreen(window) {
            self.show_controls(window, cx);
        }
        cx.notify();
    }

    pub(super) fn media_buttons(&self, cx: &Context<Self>) -> Vec<Stateful<Div>> {
        let mut buttons = Vec::new();
        if let Some(streams) = &self.media.streams {
            let label = if self.media.audio_only {
                streams
                    .selection
                    .audio
                    .map(|index| streams.catalog.audio[index].label.as_str())
                    .unwrap_or("音质")
            } else {
                streams.catalog.video[streams.selection.video]
                    .label
                    .as_str()
            };
            buttons.push(
                ui::button(self.palette, "track-settings", label, false).on_click(cx.listener(
                    |view, _, window, cx| view.open_media_page(OptionsPage::Media, window, cx),
                )),
            );
        }
        if !self.cached_audio()
            && matches!(&self.detail, Load::Ready(video) if !video.detail.interactive)
        {
            buttons.push(
                ui::button(
                    self.palette,
                    "audio-mode",
                    if self.media.audio_only {
                        "返回视频"
                    } else {
                        "音频播放"
                    },
                    false,
                )
                .on_click(cx.listener(|view, _, window, cx| {
                    view.media.audio_only = !view.media.audio_only;
                    view.fullscreen.pending = false;
                    if view.is_player_fullscreen(window) && view.media.audio_only {
                        view.toggle_fullscreen(window, cx);
                    }
                    view.options_page = if view.media.audio_only {
                        OptionsPage::Audio
                    } else {
                        OptionsPage::Media
                    };
                    view.settings_open = view.media.audio_only;
                    view.restart_selection(window, cx);
                    cx.notify();
                })),
            );
        }
        if self.media.audio_only {
            buttons.push(
                ui::button(self.palette, "audio-playlist", "音频播放列表", false).on_click(
                    cx.listener(|view, _, window, cx| {
                        view.open_media_page(OptionsPage::Audio, window, cx)
                    }),
                ),
            );
        }
        buttons.push(
            ui::button(
                self.palette,
                "shutdown-timer",
                &self.timer.read(cx).label(),
                false,
            )
            .on_click(cx.listener(|view, _, window, cx| {
                view.open_media_page(OptionsPage::Timer, window, cx)
            })),
        );
        buttons
    }

    pub(super) fn media_options(&self, cx: &Context<Self>) -> Div {
        let mut panel = div().flex().flex_col().gap_2();
        if let Some(streams) = &self.media.streams {
            let selection = streams.selection;
            let current = &streams.catalog.video[selection.video];
            if !self.media.audio_only {
                let mut qualities = std::collections::HashSet::new();
                panel =
                    panel
                        .child(super::options::row("画质").children(
                            streams.catalog.video.iter().filter_map(|track| {
                                let quality = track.quality;
                                qualities.insert(quality).then(|| {
                                    ui::button(
                                        self.palette,
                                        ("stream-quality", quality as usize),
                                        &track.label,
                                        quality == current.quality,
                                    )
                                    .on_click(cx.listener(
                                        move |view, _, window, cx| {
                                            view.select_quality(quality, window, cx)
                                        },
                                    ))
                                })
                            }),
                        ))
                        .child(super::options::row("视频编码").children(
                            streams.catalog.video.iter().enumerate().filter_map(
                                |(index, track)| {
                                    let codec =
                                        track.codec.filter(|_| track.quality == current.quality)?;
                                    Some(
                                        ui::button(
                                            self.palette,
                                            ("stream-codec", index),
                                            codec.label(),
                                            index == selection.video,
                                        )
                                        .on_click(
                                            cx.listener(move |view, _, window, cx| {
                                                view.set_streams(
                                                    Selection {
                                                        video: index,
                                                        ..selection
                                                    },
                                                    window,
                                                    cx,
                                                )
                                            }),
                                        ),
                                    )
                                },
                            ),
                        ));
            }
            if !streams.catalog.audio.is_empty()
                && (self.media.audio_only || current.separate_audio)
            {
                panel = panel.child(
                    super::options::row("音质").children(
                        streams
                            .catalog
                            .audio
                            .iter()
                            .enumerate()
                            .map(|(index, track)| {
                                ui::button(
                                    self.palette,
                                    ("stream-audio", index),
                                    &track.label,
                                    selection.audio == Some(index),
                                )
                                .on_click(cx.listener(
                                    move |view, _, window, cx| {
                                        view.set_streams(
                                            Selection {
                                                audio: Some(index),
                                                ..selection
                                            },
                                            window,
                                            cx,
                                        )
                                    },
                                ))
                            }),
                    ),
                );
            } else {
                panel = panel
                    .child(super::options::row("音质").child(div().text_sm().child("随视频流")));
            }
            if !self.media.audio_only {
                panel = panel.child(self.cdn_options(streams, cx));
            }
        }
        if !self.media.audio_only {
            panel = panel.child(self.super_resolution_options(cx));
        }
        panel
    }

    fn cdn_options(&self, streams: &SelectedStreams, cx: &Context<Self>) -> Div {
        let hosts = streams.catalog.cdn_hosts(streams.selection);
        let active = self
            .media_prefs
            .cdn_host
            .as_ref()
            .filter(|host| hosts.contains(host));
        let mut row = super::options::row("首选视频 CDN")
            .child(
                ui::button(self.palette, "cdn-auto", "自动", active.is_none())
                    .on_click(cx.listener(|view, _, window, cx| view.set_cdn(None, window, cx))),
            )
            .children(hosts.iter().cloned().enumerate().map(|(index, host)| {
                ui::button(
                    self.palette,
                    ("cdn-host", index),
                    &host,
                    active == Some(&host),
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.set_cdn(Some(host.clone()), window, cx)
                }))
            }));
        if !hosts.is_empty() {
            row = row.child(if matches!(self.media.tests, CdnTests::Running { .. }) {
                div().text_sm().child("正在测速…").into_any_element()
            } else {
                ui::button(self.palette, "cdn-test", "测试 CDN", false)
                    .on_click(cx.listener(|view, _, _, cx| view.probe_cdn(cx)))
                    .into_any_element()
            });
        }
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(row)
            .children(match &self.media.tests {
                CdnTests::Done(tests) => tests
                    .iter()
                    .map(|(host, result)| {
                        let speed = match result {
                            Ok(bytes) => format!("{:.1} MiB/s", *bytes as f64 / 1048576.),
                            Err(error) => error.to_string(),
                        };
                        div()
                            .text_sm()
                            .text_color(rgb(self.palette.muted))
                            .child(format!("{host} · {speed}"))
                    })
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            })
    }

    fn super_resolution_options(&self, cx: &Context<Self>) -> Div {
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
                let button =
                    ui::button(self.palette, mode.label(), mode.label(), preference == mode);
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
