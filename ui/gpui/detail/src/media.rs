mod entitlement;
mod quality_select;
mod translation;

use quality_select::QualityAction;

use std::{num::NonZeroU64, time::Duration};

use ui_core::time::Instant;

use app_core::{
    Application, RequestError,
    pgc::{PlaybackEpisode, SeasonKind},
    streams::{
        AudioQualityPreference, AudioTranslation, PlaybackAccess, Selection, StreamCatalog,
        VideoQuality, VideoQualityPreference,
    },
};
use gpui_kit::{
    Context, Div, SharedString, Window,
    assets::IconName,
    component::{
        Disableable, Icon, Selectable, Sizable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    px, rems, rgb,
};
use media_core::playback::stream::{RecoveryStep, RouteRecovery, RouteTrack};
use media_core::source::LocalMedia;
use ui_core::playback::{CdnSample, PlaybackSurface};

use ui_core::services::CurrentSettings;
use ui_core::preferences::media::{
    AnimeScope, CdnChoice, CdnKind, EnhancementPreset, MediaChange, MediaPrefs, StreamPrefs,
};
use ui_kit::ui::{
    self,
    cdn::{CdnLines, CdnProbe},
    player::{
        VolumeHint,
        overlay::PlayerControls,
        volume::{VolumeAction, VolumeChange},
    },
    quality::{ENHANCEMENT_TIERS, enhancement_status, video_label},
    theme::Palette,
};
use media_core::{
    playback::{Enhancement, EnhancementState, Phase, SuperResolution, VideoCommand},
    source::Source,
};
use media_output::Command;

use super::{
    ActiveVisibility, DeferredResume, DetailView, Load, PlaybackSession, VideoFrame,
    chrome::ControlPanel,
};

pub(super) enum ResolvedPlayback {
    Local(Box<LocalMedia>),
    Online(Box<StreamCatalog>, StreamPrefs),
}

#[derive(Default)]
pub(super) struct MediaState {
    pub(super) audio_only: bool,
    streams: Option<SelectedStreams>,
    pub(super) recovery: RouteRecovery,
    pub(super) super_resolution: Option<EnhancementPreset>,
    cdn: CdnChoice,
    cdn_probe: CdnProbe,
    translation: translation::TranslationState,
    accounts: Option<entitlement::PlaybackAccounts>,
}

struct SelectedStreams {
    catalog: StreamCatalog,
    selection: Selection,
    profile: StreamPrefs,
    automatic: bool,
    audio_preference: AudioQualityPreference,
}

impl SelectedStreams {
    fn fallback(&self, track: RouteTrack) -> Option<Selection> {
        let mut selection = self.selection;
        match track {
            RouteTrack::Video if self.automatic => {
                selection.video = self.catalog.lower_video(selection, &self.profile.codecs)?;
            }
            RouteTrack::Audio if self.audio_preference == AudioQualityPreference::Automatic => {
                selection.audio = Some(self.catalog.lower_audio(selection)?);
            }
            _ => return None,
        }
        Some(selection)
    }

    fn fixed_quality(&self) -> Option<u32> {
        (!self.automatic).then(|| self.catalog.video[self.selection.video].quality)
    }

    fn selection_in(&self, catalog: &StreamCatalog, profile: &StreamPrefs) -> Selection {
        let video = &self.catalog.video[self.selection.video];
        let account_changed = self.catalog.account_uid != catalog.account_uid;
        let preferred = VideoQuality::from_code(video.quality)
            .map_or(profile.video_quality, VideoQualityPreference::Fixed);
        let defaults = catalog.default_selection(preferred, self.audio_preference, &profile.codecs);
        let video = if account_changed && self.automatic {
            catalog.highest_video(&profile.codecs)
        } else {
            catalog.video_for_quality(video.quality, video.codec, &profile.codecs)
        };
        Selection { video: video.unwrap_or(defaults.video), ..defaults }
    }
}

fn stream_track<E: Styled>(element: E, palette: Palette) -> E {
    element
        .w_full()
        .p(px(2.))
        .rounded_md()
        .border_1()
        .border_color(palette.panel_border())
        .bg(palette.field_fill())
}

impl MediaState {
    pub(super) fn new(audio_only: bool) -> Self {
        Self { audio_only, ..Self::default() }
    }

    pub(super) fn quality(&self) -> Option<u32> {
        let streams = self.streams.as_ref()?;
        Some(streams.catalog.video[streams.selection.video].quality)
    }

    pub(super) fn resolve(
        &mut self,
        playback: ResolvedPlayback,
        prefs: &MediaPrefs,
        api: &Application,
    ) -> Source {
        self.cdn_probe = CdnProbe::default();
        match playback {
            ResolvedPlayback::Local(local) => Source::Local(*local),
            ResolvedPlayback::Online(catalog, profile) => {
                let catalog = *catalog;
                let automatic = self
                    .streams
                    .as_ref()
                    .map_or(profile.video_quality == VideoQualityPreference::Automatic, |streams| {
                        streams.automatic
                    });
                let audio_preference = self
                    .streams
                    .as_ref()
                    .map_or(profile.audio, |streams| streams.audio_preference);
                let selection = self.streams.as_ref().map_or_else(
                    || {
                        catalog.default_selection(
                            profile.video_quality,
                            audio_preference,
                            &profile.codecs,
                        )
                    },
                    |streams| streams.selection_in(&catalog, &profile),
                );
                let media = api.vod_media(&catalog, selection, self.cdn_host(prefs), self.audio_only);
                self.streams = Some(SelectedStreams {
                    catalog,
                    selection,
                    profile,
                    automatic,
                    audio_preference,
                });
                Source::Online(media)
            }
        }
    }

    pub(super) fn access(&self) -> PlaybackAccess {
        self.stream_access().unwrap_or(PlaybackAccess::Full)
    }

    pub(super) fn stream_access(&self) -> Option<PlaybackAccess> {
        self.streams.as_ref().map(|streams| streams.catalog.access)
    }

    pub(super) fn cancel_translation(&mut self) {
        self.translation = translation::TranslationState::default();
    }

    pub(super) fn selected_translation(&self) -> Option<(Option<NonZeroU64>, AudioTranslation)> {
        let catalog = &self.streams.as_ref()?.catalog;
        (catalog.translation != AudioTranslation::Off)
            .then(|| (catalog.account_uid, catalog.translation.clone()))
    }

    fn online_source(&self, prefs: &MediaPrefs, api: &Application) -> Option<media_core::source::Media> {
        let streams = self.streams.as_ref()?;
        Some(api.vod_media(&streams.catalog, streams.selection, self.cdn_host(prefs), self.audio_only))
    }

    fn cdn_host<'a>(&'a self, prefs: &'a MediaPrefs) -> Option<&'a str> {
        self.cdn.host(prefs.cdn_host.as_deref())
    }

    pub(super) fn reset_cdn(&mut self) {
        self.cdn = CdnChoice::Preferred;
        self.cdn_probe = CdnProbe::default();
    }

    pub(super) fn take_detached(&mut self) -> Self {
        Self {
            streams: self.streams.take(),
            cdn: self.cdn.clone(),
            super_resolution: self.super_resolution,
            ..Self::default()
        }
    }

    pub(super) fn clear_streams(&mut self) {
        self.recovery = RouteRecovery::default();
        self.streams = None;
        self.cdn_probe = CdnProbe::default();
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
        self.sync_picture_preferences(&prefs, cx);
        self.media_prefs = prefs;
        let volume = self.player_volume();
        if previous != volume {
            self.volume.sync_slider(self.media_prefs.volume, window, cx);
            self.apply_volume_change(VolumeChange::between(previous.level, volume.level), cx);
        }
        cx.notify();
    }

    pub fn sync_picture_preferences(&mut self, prefs: &MediaPrefs, cx: &mut Context<Self>) {
        if self.media_prefs.show_online_viewers != prefs.show_online_viewers {
            self.media_prefs.show_online_viewers = prefs.show_online_viewers;
            cx.notify();
        }
        if prefs.hdr == self.media_prefs.hdr
            && prefs.interpolation == self.media_prefs.interpolation
            && prefs.enhancement == self.media_prefs.enhancement
            && prefs.anime_repair == self.media_prefs.anime_repair
            && prefs.audio_delay_ms == self.media_prefs.audio_delay_ms
        {
            return;
        }
        let previous = self.super_resolution(cx);
        let previous_interpolation = self.media_prefs.interpolation;
        self.media_prefs.interpolation = prefs.interpolation;
        let previous_hdr = self.media_prefs.hdr;
        let previous_audio_delay = self.media_prefs.audio_delay_ms;
        if let Some(scope) = self.anime_scope(cx)
            && prefs.anime_repair.contains(&scope)
            && !self.media_prefs.anime_repair.contains(&scope)
            && !matches!(self.media.super_resolution, Some(EnhancementPreset::Anime(_)))
        {
            self.media.reset_picture();
        }
        self.media_prefs.anime_repair.clone_from(&prefs.anime_repair);
        self.media_prefs.enhancement = prefs.enhancement;
        self.media_prefs.hdr = prefs.hdr;
        self.media_prefs.audio_delay_ms = prefs.audio_delay_ms;
        if let Some(active) = self.playback.active() {
            let mode = self.super_resolution(cx);
            if previous != mode {
                active
                    .player
                    .send(Command::Video(VideoCommand::SetSuperResolution(mode)));
            }
            if previous_interpolation != prefs.interpolation {
                active
                    .player
                    .send(Command::Video(VideoCommand::SetInterpolation(prefs.interpolation)));
            }
            if previous_hdr != prefs.hdr {
                active
                    .player
                    .send(Command::Video(VideoCommand::SetHdrOutput(prefs.hdr)));
            }
            if previous_audio_delay != prefs.audio_delay_ms {
                active.player.send(Command::SetAudioDelay(prefs.audio_delay_ms));
            }
        }
        cx.notify();
    }

    pub(super) fn set_audio_delay(&mut self, ms: i32, cx: &mut Context<Self>) {
        let next = media_core::playback::normalize_audio_delay_ms(ms);
        if self.media_prefs.audio_delay_ms == next {
            return;
        }
        self.media_prefs.audio_delay_ms = next;
        if let Some(active) = self.playback.active() {
            active.player.send(Command::SetAudioDelay(next));
        }
        cx.emit(MediaChange::AudioDelay(next));
        cx.notify();
    }

    pub(super) fn bangumi_episode(&self) -> Option<NonZeroU64> {
        match self.mode.season()?.playback_episode()? {
            PlaybackEpisode::Bangumi(id) => Some(id),
            PlaybackEpisode::Course { .. } => None,
        }
    }

    fn enhancement_context(&self, cx: &Context<Self>) -> (Option<SeasonKind>, Option<AnimeScope>) {
        use super::PlaybackKind;
        use app_core::download::GroupKind;
        match self.playback_kind() {
            PlaybackKind::Season(kind) => {
                let season = self.mode.season().filter(|_| kind == SeasonKind::Anime);
                (Some(kind), season.map(|s| AnimeScope::Season(s.work.id)))
            }
            PlaybackKind::Vod => (None, self.collection_id().map(AnimeScope::Collection)),
            PlaybackKind::OfflineVideo => {
                let Some(entry) = self.cached_entry(cx) else {
                    return (None, None);
                };
                let episode = &entry.episode;
                let group = episode.group.as_ref();
                let kind = group
                    .and_then(|g| g.season_kind)
                    .or_else(|| episode.episode_id.map(|_| SeasonKind::Anime));
                let scope = group.and_then(|g| match g.kind {
                    GroupKind::Collection => Some(AnimeScope::Collection(g.id)),
                    GroupKind::Bangumi if kind == Some(SeasonKind::Anime) => {
                        Some(AnimeScope::Season(g.id))
                    }
                    GroupKind::Bangumi => None,
                });
                (kind, scope)
            }
            PlaybackKind::LocalFile | PlaybackKind::OfflineAudio => (None, None),
        }
    }

    pub(super) fn anime_scope(&self, cx: &Context<Self>) -> Option<AnimeScope> {
        self.enhancement_context(cx).1
    }

    fn video_enhancement(&self, cx: &Context<Self>) -> (EnhancementPreset, SuperResolution) {
        let (kind, scope) = self.enhancement_context(cx);
        self.media_prefs
            .video_enhancement(kind, scope, self.media.super_resolution)
    }

    pub(super) fn super_resolution(&self, cx: &Context<Self>) -> SuperResolution {
        self.video_enhancement(cx).1
    }

    pub(super) fn player_volume(&self) -> media_core::playback::Volume {
        self.volume.effective(self.media_prefs.volume)
    }

    pub(super) fn volume_hint(&self) -> VolumeHint {
        self.volume.hint(self.media_prefs.volume)
    }

    pub(super) fn on_volume_action(
        &mut self,
        action: VolumeAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let change = self.volume.apply(action, &mut self.media_prefs.volume, window, cx);
        self.apply_volume_change(change, cx);
        if action.shows_hud()
            && self.surface == PlaybackSurface::Page
            && !self.player_window.in_pip()
            && !self.media.audio_only
            && !self.control_menu.is_open_for(ControlPanel::Volume)
        {
            self.show_volume_hint(self.volume_hint(), window, cx);
        }
    }

    fn apply_volume_change(&mut self, change: VolumeChange, cx: &mut Context<Self>) {
        if let Some(level) = change.level {
            if let Some(active) = self.playback.active() {
                active.player.send(Command::SetVolume(level));
                active
                    .media_track
                    .update_menu_controls(|controls| controls.muted = level == 0);
            }
            if change.mute_changed {
                self.sync_subtitles(cx);
            }
            self.player_window.refresh(cx);
            if self.media.audio_only {
                cx.notify();
            }
        }
        if let Some(level) = change.committed {
            cx.emit(MediaChange::Volume(level));
        }
    }

    pub fn playing_vod(&self) -> bool {
        self.playback.active().is_some_and(|active| {
            active.status.duration > 0.
                && matches!(active.status.phase, Phase::Playing | Phase::Buffering)
        })
    }

    pub fn pause_for_timer(&mut self, cx: &mut Context<Self>) {
        match &mut self.playback {
            PlaybackSession::Active { active, visibility } => {
                *visibility = ActiveVisibility::Normal;
                active.player.send(Command::SetPaused(true));
                if active.status.phase == Phase::Loading {
                    active.initial.paused = true;
                }
            }
            PlaybackSession::Resolving { .. } => {
                self.playback = PlaybackSession::Idle;
                self.end_startup(media_core::playback::StartupStage::PlaybackCancelled);
                self.fullscreen.on_start.cancel();
                self.clear_timeline(cx);
                cx.notify();
            }
            PlaybackSession::Idle
            | PlaybackSession::PendingAutoplay
            | PlaybackSession::PendingRestart(_) => {
                self.playback = PlaybackSession::Idle;
                self.end_startup(media_core::playback::StartupStage::PlaybackCancelled);
            }
            PlaybackSession::HistoryDeferred { resume, .. } => {
                *resume = DeferredResume::Idle;
                self.end_startup(media_core::playback::StartupStage::PlaybackCancelled);
            }
            PlaybackSession::SuspendedHot { .. } | PlaybackSession::Failed { .. } => {}
        }
    }

    pub(super) fn selection_start(&self) -> Option<media_core::playback::Start> {
        let (active, paused_while_hidden) = match &self.playback {
            PlaybackSession::Active { active, visibility } => {
                (active, *visibility == ActiveVisibility::AutoPausedWhileHidden)
            }
            PlaybackSession::Failed { retry, .. } => return *retry,
            PlaybackSession::Idle
            | PlaybackSession::PendingAutoplay
            | PlaybackSession::PendingRestart(_)
            | PlaybackSession::HistoryDeferred { .. }
            | PlaybackSession::Resolving { .. }
            | PlaybackSession::SuspendedHot { .. } => return None,
        };
        Some(if active.status.phase == Phase::Loading {
            active.initial
        } else {
            let position = match active.progress {
                super::Progress::Seeking { position, .. } | super::Progress::Dragging(position) => {
                    Duration::try_from_secs_f64(position).ok()
                }
                super::Progress::Following => active
                    .status
                    .confirmed_position
                    .or_else(|| active.checkpoint.position())
                    .or(active.initial.position),
            };
            media_core::playback::Start {
                position,
                paused: paused_while_hidden
                    || matches!(active.status.phase, Phase::Paused | Phase::Ended),
            }
        })
    }

    fn restart_selection(
        &mut self,
        quality_switch: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(start) = self.selection_start() {
            self.restart_at(start, quality_switch, window, cx);
        }
    }

    pub(super) fn restart_at(
        &mut self,
        start: media_core::playback::Start,
        quality_switch: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.media.recovery = RouteRecovery::default();
        self.start_selection(start, quality_switch, window, cx);
    }

    fn start_selection(
        &mut self,
        start: media_core::playback::Start,
        quality_switch: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = self.mode.file_path() {
            self.start_player(
                Source::File(path.to_owned()),
                super::local_title(path),
                start,
                None,
                window,
                cx,
            );
            return;
        }
        let Load::Ready(video) = &self.detail else {
            return;
        };
        let title = video.detail.title.clone();
        let source = if let Some(entry) = self.cached_entry(cx) {
            match self.api.offline().media(entry) {
                Ok(media) => Source::Local(media),
                Err(error) => {
                    self.hold_frame(window, cx);
                    self.playback = PlaybackSession::Failed {
                        error: RequestError::Retryable(format!("无法读取缓存媒体。{error}")),
                        retry: Some(start),
                    };
                    cx.notify();
                    return;
                }
            }
        } else if let Some(media) = self
            .media
            .online_source(&cx.global::<CurrentSettings>().0.media, &self.api)
        {
            Source::Online(media)
        } else {
            return;
        };
        self.cancel_player_input(cx);
        let notice = quality_switch.map(super::StartNotice::QualitySwitch);
        self.start_player(source, title, start, notice, window, cx);
    }

    fn set_streams(&mut self, selection: Selection, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(start) = self.selection_start() {
            self.media.recovery = RouteRecovery::default();
            self.switch_streams(selection, start, window, cx);
        }
    }

    fn switch_streams(
        &mut self,
        selection: Selection,
        start: media_core::playback::Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(streams) = &mut self.media.streams else {
            return;
        };
        if streams.selection == selection {
            return;
        }
        let previous = &streams.catalog.video[streams.selection.video];
        let next = &streams.catalog.video[selection.video];
        let quality_switch = (!self.media.audio_only && next.quality != previous.quality)
            .then(|| video_label(next.quality, &next.label).into());
        streams.selection = selection;
        self.media.cdn_probe = CdnProbe::default();
        if self.control_menu.active() == Some(ControlPanel::Cdn) {
            self.start_cdn_probe(cx);
        }
        self.start_selection(start, quality_switch, window, cx);
    }

    pub(super) fn recover_routes(
        &mut self,
        track: RouteTrack,
        start: media_core::playback::Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Load::Ready(video) = &self.detail else {
            return false;
        };
        if !self.playback_kind().is_online() || self.active_streams().is_none() {
            return false;
        }
        let Some(cid) = self
            .interaction
            .active_cid()
            .or_else(|| video.start.as_ref().ok().map(|s| s.cid))
        else {
            return false;
        };
        match self.media.recovery.advance(Instant::now()) {
            Some(RecoveryStep::Refresh) => {
                eprintln!("CDN 线路耗尽，刷新播放地址 track={track:?}");
                self.load_media(
                    video.detail.bvid.clone(),
                    cid,
                    super::PlaybackLoad::Refresh(start),
                    window,
                    cx,
                );
            }
            Some(RecoveryStep::LowerQuality) => {
                let Some(selection) = self.active_streams().and_then(|streams| streams.fallback(track))
                else {
                    return false;
                };
                eprintln!("CDN 刷新后线路耗尽，降低一档 track={track:?}");
                self.switch_streams(selection, start, window, cx);
            }
            None => return false,
        }
        true
    }

    fn active_streams(&self) -> Option<&SelectedStreams> {
        self.playback
            .is_active()
            .then_some(self.media.streams.as_ref())
            .flatten()
    }

    pub fn keyboard_quality_choices(&self) -> Vec<(Option<u32>, String)> {
        let Some(streams) = self.active_streams() else {
            return Vec::new();
        };
        if self.media.audio_only {
            return Vec::new();
        }
        std::iter::once((None, "自动".into()))
            .chain(
                ui_core::format::playable_video_qualities(&streams.catalog)
                    .map(|(quality, label)| (Some(quality), label.to_owned())),
            )
            .collect()
    }

    pub(crate) fn keyboard_quality_available(&self, window: &Window) -> bool {
        self.active_streams().is_some()
            && !self.media.audio_only
            && !self.player_window.in_pip()
            && !self.controls_locked(window)
    }

    pub(crate) fn open_keyboard_quality(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.keyboard_quality_available(window) {
            return;
        }
        let Some(streams) = &self.media.streams else {
            return;
        };
        let current = streams.fixed_quality();
        let index = quality_select::video_choices(streams, self, cx)
            .iter()
            .position(|choice| choice.action == QualityAction::Video(current))
            .unwrap_or(0);
        self.reveal_keyboard_controls(window, cx);
        self.open_keyboard_picker(ControlPanel::Quality, index, window, cx);
    }

    fn keyboard_quality_rows(
        &self,
        streams: &SelectedStreams,
        picker: &super::chrome::KeyboardPicker,
        cx: &Context<Self>,
    ) -> Div {
        let current = QualityAction::Video(streams.fixed_quality());
        let choices = quality_select::video_choices(streams, self, cx);
        picker.rows(
            choices.into_iter().enumerate().map(|(index, choice)| {
                picker
                    .choice(
                        index,
                        choice.action == current,
                        div().truncate().child(choice.label),
                        self,
                        cx,
                    )
                    .disabled(choice.unavailable)
            }),
            self.content_height,
        )
    }

    pub(crate) fn keyboard_quality_count(&self, cx: &Context<Self>) -> usize {
        self.active_streams()
            .map_or(0, |streams| quality_select::video_choices(streams, self, cx).len())
    }

    pub(crate) fn confirm_quality_row(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let choice = self
            .active_streams()
            .and_then(|streams| quality_select::video_choices(streams, self, cx).into_iter().nth(index));
        if let Some(choice) = choice.filter(|choice| !choice.unavailable) {
            self.apply_quality_action(choice.action, window, cx);
            true
        } else {
            false
        }
    }

    fn apply_quality_action(
        &mut self,
        action: QualityAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            _ if self.active_streams().is_none() => {}
            QualityAction::Video(quality) => self.apply_quality_choice(quality, window, cx),
            QualityAction::Audio(preference) => self.select_audio_quality(preference, window, cx),
            QualityAction::Account(uid) => self.switch_playback_account(uid, window, cx),
        }
    }

    pub fn select_keyboard_quality(
        &mut self,
        quality: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_control_panel();
        self.apply_quality_action(QualityAction::Video(quality), window, cx);
        cx.notify();
    }

    fn apply_quality_choice(
        &mut self,
        quality: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(quality) = quality {
            self.select_quality(quality, window, cx);
        } else {
            self.select_automatic_quality(window, cx);
        }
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
        streams.automatic = false;
        let selection = Selection { video, ..streams.selection };
        self.set_streams(selection, window, cx);
        cx.notify();
    }

    fn select_automatic_quality(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(streams) = &mut self.media.streams else {
            return;
        };
        if streams.automatic {
            return;
        }
        let Some(video) = streams.catalog.highest_video(&streams.profile.codecs) else {
            return;
        };
        streams.automatic = true;
        let selection = Selection { video, ..streams.selection };
        self.set_streams(selection, window, cx);
        cx.notify();
    }

    fn select_audio_quality(
        &mut self,
        preference: AudioQualityPreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(streams) = &mut self.media.streams else {
            return;
        };
        let audio = streams.catalog.audio_selection(preference);
        if let AudioQualityPreference::Fixed(code) = preference
            && !audio.is_some_and(|index| streams.catalog.audio[index].quality == code)
        {
            return;
        }
        streams.audio_preference = preference;
        let selection = Selection { audio, ..streams.selection };
        self.set_streams(selection, window, cx);
        cx.notify();
    }

    fn set_cdn(&mut self, choice: CdnChoice, window: &mut Window, cx: &mut Context<Self>) {
        let prefs = &cx.global::<CurrentSettings>().0.media;
        let reload = self.media.cdn_host(prefs) != choice.host(prefs.cdn_host.as_deref())
            || matches!(&choice, CdnChoice::Host(host) if self.current_cdn().is_some_and(|current| current != host));
        self.media.cdn = choice;
        if reload {
            self.restart_selection(None, window, cx);
        }
        self.close_control_panel();
        self.show_controls(window, cx);
        cx.notify();
    }

    pub fn cdn_sample(&self) -> Option<CdnSample> {
        if self.media.audio_only {
            return None;
        }
        let streams = self.media.streams.as_ref()?;
        let track = streams.catalog.video.get(streams.selection.video)?;
        let Load::Ready(video) = &self.detail else {
            return None;
        };
        let cid = self.interaction.active_cid().unwrap_or(video.start.as_ref().ok()?.cid);
        Some(CdnSample {
            bvid: video.detail.bvid.clone(),
            cid,
            episode: self.mode.season().and_then(|season| season.playback_episode()),
            title: video.detail.title.clone(),
            quality: track.quality,
            codec: track.codec,
        })
    }

    pub(super) fn start_cdn_probe(&mut self, cx: &mut Context<Self>) {
        if self.media.cdn_probe.lines().is_empty()
            && let Some(streams) = &self.media.streams
        {
            self.media.cdn_probe = CdnProbe::start(
                streams.catalog.cdn_probes(streams.selection),
                |view: &mut DetailView| Some(&mut view.media.cdn_probe),
                cx,
            );
        }
    }

    fn current_cdn(&self) -> Option<&str> {
        let active = self.playback.active()?;
        ui::cdn::playing_cdn(&active.status, false)
    }

    pub(super) fn stream_kind(&self) -> Option<&'static str> {
        let streams = self.active_streams().is_some();
        if self.media.audio_only {
            return streams.then_some("音质");
        }
        (streams || !self.playback_kind().is_online()).then_some("画质")
    }

    pub(super) fn stream_menu(
        &self,
        width: f32,
        max_label_width: f32,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let kind = self.stream_kind()?;
        let streams = self.active_streams();
        let (label, short_label) = streams.map_or((None, None), |streams| {
            if self.media.audio_only {
                let audio = streams.catalog.selected_audio(streams.selection);
                (
                    audio.map(|track| track.label.as_str()),
                    audio.map(quality_select::audio_short_label),
                )
            } else {
                let track = &streams.catalog.video[streams.selection.video];
                let short = (track.quality == VideoQuality::P1080p60.code()).then_some("1080+");
                (Some(video_label(track.quality, &track.label)), short)
            }
        });
        let automatic = streams.is_some_and(|streams| {
            if self.media.audio_only {
                streams.audio_preference == AudioQualityPreference::Automatic
            } else {
                streams.automatic
            }
        });
        let caption = label.map_or_else(
            || kind.to_owned(),
            |label| format!("{kind} · {label}{}", if automatic { "（自动）" } else { "" }),
        );
        let trigger = ui::player::vod::text_button(
            "track-settings",
            short_label.or(label).unwrap_or(kind).to_owned(),
            cx,
        )
        .px_2()
        .max_w(ui::rem(max_label_width))
        .accessibility_label(caption.clone())
        .when(self.control_menu.active().is_none(), |button| {
            if let Some(key) = self.shortcut_label(ui_core::shortcuts::Shortcut::Quality, cx) {
                button.tooltip(format!("{caption}  [{key}]"))
            } else {
                button.tooltip(caption)
            }
        });
        let scale = cx.global::<CurrentSettings>().0.scale().max(1.);
        let menu = self.control_popover(
            "player-quality",
            ControlPanel::Quality,
            trigger,
            width.min(208. * scale),
            self.stream_options(cx),
            cx,
        );
        Some(
            self.shortcut_hints
                .beside(ui_core::shortcuts::Shortcut::Quality, menu, cx),
        )
    }

    pub(super) fn stream_options(&self, cx: &Context<Self>) -> Option<Div> {
        let streams = self.active_streams();
        match self.control_menu.active() {
            Some(ControlPanel::Cdn) => streams.map(|streams| self.cdn_options(streams, cx)),
            Some(ControlPanel::Quality) => Some(streams.map_or_else(
                || self.super_resolution_options(cx),
                |streams| match &self.keyboard_picker {
                    Some(picker) => self.keyboard_quality_rows(streams, picker, cx),
                    None => self.quality_options(streams, cx),
                },
            )),
            _ => None,
        }
    }

    pub fn audio_quality_panel(&self, cx: &Context<Self>) -> Option<Div> {
        self.active_streams().map(|streams| self.quality_options(streams, cx))
    }

    pub(super) fn can_toggle_audio(&self) -> bool {
        self.playback_kind().is_local_file()
            || self.playback_kind() != super::PlaybackKind::OfflineAudio
                && matches!(&self.detail, Load::Ready(video) if !video.detail.interactive)
    }

    fn switch_track(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.cancel_player_input(cx);
        let audio = self.media.audio_only;
        let Some(active) = self.playback.active_mut() else {
            return false;
        };
        if !matches!(active.status.phase, Phase::Playing | Phase::Paused | Phase::Buffering)
            || active.status.info.as_ref().is_none_or(|info| info.audio.is_none())
            || !active.player.switch_audio_only(audio)
        {
            return false;
        }
        active.media_track.set_vod_mode(audio);
        let position = active.status.confirmed_position.unwrap_or_default();
        if audio {
            self.frame.update(cx, |frame, cx| frame.clear(Some(window), cx));
            self.danmaku.release_overlay(cx);
        } else {
            VideoFrame::bind_display(&self.frame, active.player.as_ref(), window, cx);
            if self.playback_kind().supports_danmaku_controls() {
                self.start_danmaku(position, cx);
            }
        }
        self.sync_playback_resources(window, cx);
        self.sync_menu_controls(window, cx);
        true
    }

    pub fn toggle_audio_only(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_toggle_audio() {
            return;
        }
        self.media.audio_only = !self.media.audio_only;
        self.fullscreen.on_start.cancel();
        if self.media.audio_only {
            self.expand_audio_details();
            if self.is_player_fullscreen(window) {
                self.toggle_fullscreen(window, cx);
            }
            if self.layout.is_theater() {
                self.toggle_theater(window, cx);
            }
        }
        if self.media.audio_only
            && (self.playback.is_inactive_unstarted() || self.playback.is_history_deferred())
        {
            self.play(window, cx);
        } else if !self.switch_track(window, cx) {
            self.restart_selection(None, window, cx);
        }
        self.close_control_panel();
        self.scroll.set_offset(Default::default());
        cx.notify();
    }

    pub(super) fn audio_mode_button(&self, cx: &Context<Self>) -> Option<Button> {
        if !self.can_toggle_audio() {
            return None;
        }
        let label = "仅播放音频";
        Some(
            ui::button("audio-mode", label, false)
                .when_some(
                    self.shortcut_label(ui_core::shortcuts::Shortcut::AudioOnly, cx),
                    |button, key| button.tooltip(format!("{label} ({key})")),
                )
                .on_click(cx.listener(|view, _, window, cx| view.toggle_audio_only(window, cx))),
        )
    }

    fn quality_options(&self, streams: &SelectedStreams, cx: &Context<Self>) -> Div {
        let selection = streams.selection;
        let current = &streams.catalog.video[selection.video];
        let cdn_hosts = streams.catalog.cdn_hosts(selection);
        let palette = self.palette.player();
        let ink = rgb(palette.ink);
        let muted = rgb(palette.muted);
        let heading = |label| ui::player::menu_heading(label, palette);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .font_features(ui::tabular_numbers())
            .when(!self.media.audio_only, |panel| {
                panel
                    .child(heading("画质"))
                    .child(quality_select::QualitySelect::video(streams, self, palette, cx))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pt_1()
                    .when(!self.media.audio_only, |row| {
                        row.border_t_1().border_color(palette.panel_border())
                    })
                    .child(heading("音质"))
                    .map(|row| {
                        if let Some(audio) = streams.catalog.selected_audio(selection)
                            && (self.media.audio_only || current.separate_audio)
                        {
                            row.child(quality_select::QualitySelect::audio(streams, audio, palette, cx))
                        } else {
                            row.child(
                                stream_track(div(), palette).child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .h_6()
                                        .px_2()
                                        .text_sm()
                                        .text_color(ink)
                                        .child("随视频流"),
                                ),
                            )
                        }
                    }),
            )
            .when(!self.media.audio_only, |panel| {
                panel.child(
                    div()
                        .pt_1()
                        .border_t_1()
                        .border_color(palette.panel_border())
                        .child(self.super_resolution_options(cx)),
                )
            })
            .when(!self.media.audio_only && !cdn_hosts.is_empty(), |panel| {
                let host = self.available_cdn_host(&cdn_hosts, cx);
                let lines = CdnLines::new(cdn_hosts.iter().map(String::as_str), &self.media.cdn_probe);
                let name = host.map_or_else(|| "默认".into(), |host| lines.name(host));
                panel.child(
                    div().pt_1().border_t_1().border_color(palette.panel_border()).child(
                        ui::player::menu_button(Button::new("quality-cdn"))
                            .label("线路 (CDN)")
                            .accessibility_label(format!("线路 (CDN) · {name}"))
                            .when_some(host, |row, host| row.tooltip(host.to_owned()))
                            .child(div().flex_1())
                            .child(div().min_w_0().truncate().text_xs().text_color(ink).child(name))
                            .child(
                                Icon::new(IconName::ChevronRight).size(ui::rem(14.)).text_color(muted),
                            )
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.open_control_panel(ControlPanel::Cdn, window, cx)
                            })),
                    ),
                )
            })
    }

    fn available_cdn_host<'a>(&'a self, hosts: &[String], cx: &'a Context<Self>) -> Option<&'a str> {
        self.media
            .cdn_host(&cx.global::<CurrentSettings>().0.media)
            .filter(|host| hosts.iter().any(|choice| choice == host))
    }

    fn cdn_options(&self, streams: &SelectedStreams, cx: &Context<Self>) -> Div {
        let hosts = streams.catalog.cdn_hosts(streams.selection);
        let selected = self.available_cdn_host(&hosts, cx);
        let current = self.current_cdn();
        let preferred = CdnKind::Video.preferred(&cx.global::<CurrentSettings>().0.media);
        let lines = CdnLines::new(hosts.iter().map(String::as_str), &self.media.cdn_probe).compact();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .pb_1()
                    .border_b_1()
                    .border_color(rgb(self.palette.player().border))
                    .child(
                        ui::player::menu_row(Button::new("cdn-back").label("切换线路"), "chevron-left")
                            .accessibility_label("返回画质与音质")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.open_control_panel(ControlPanel::Quality, window, cx)
                            })),
                    ),
            )
            .child(
                ui::player::menu_choice(
                    "cdn-auto",
                    selected.is_none(),
                    self.palette.player(),
                    div().child("自动选择线路"),
                )
                .accessibility_label("自动选择线路")
                .on_click(
                    cx.listener(|view, _, window, cx| view.set_cdn(CdnChoice::Automatic, window, cx)),
                ),
            )
            .children(
                lines
                    .choices(selected, preferred, self.palette.player())
                    .map(|(host, button)| {
                        let choice = CdnChoice::Host(host.to_owned());
                        button.on_click(cx.listener(move |view, _, window, cx| {
                            view.set_cdn(choice.clone(), window, cx)
                        }))
                    }),
            )
            .child(lines.current_line(current, preferred, CdnKind::Video, self.palette.player(), cx))
    }

    fn super_resolution_options(&self, cx: &Context<Self>) -> Div {
        let status = self
            .playback
            .active()
            .filter(|active| active.status.phase != Phase::Loading)
            .map(|active| active.status.as_ref());
        let available = status.is_none_or(|s| s.supports_super_resolution);
        let note = if !available {
            Some("当前不可用".into())
        } else {
            status
                .and_then(|s| enhancement_note(s.super_resolution))
                .or_else(|| self.media.super_resolution.map(|_| "仅本次播放".into()))
        };
        let palette = self.palette.player();
        let temporary = self.media.super_resolution;
        let effective = self.video_enhancement(cx).0;
        let option = |preset: Option<EnhancementPreset>, label: &'static str| {
            let name = preset.map_or(label, |p| p.mode().label());
            let selected = preset == Some(effective);
            Button::new(name)
                .ghost()
                .small()
                .flex_1()
                .min_w_0()
                .px_1()
                .label(label)
                .accessibility_label(name)
                .selected(selected)
                .toggled(selected)
                .when(selected, |button| button.bg(rgb(palette.accent).opacity(0.14)))
                .disabled(match preset {
                    None => temporary.is_none(),
                    Some(EnhancementPreset::Original) => false,
                    Some(_) => !available,
                })
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.media.super_resolution = preset;
                    if let Some(active) = view.playback.active() {
                        active.player.send(Command::Video(VideoCommand::SetSuperResolution(
                            view.super_resolution(cx),
                        )));
                    }
                    cx.notify();
                }))
        };
        let row = || div().flex().items_center().gap_1();
        let scene = |title, preset: fn(_) -> EnhancementPreset| {
            row()
                .child(div().w(rems(2.5)).text_xs().text_color(rgb(palette.muted)).child(title))
                .children(ENHANCEMENT_TIERS.map(|(tier, label)| option(Some(preset(tier)), label)))
        };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_color(rgb(palette.muted))
                    .child(ui::player::menu_heading("画面增强", palette).flex_none())
                    .when_some(note, |row, note| {
                        row.child(div().min_w_0().truncate().text_xs().child(note))
                    }),
            )
            .child(scene("番剧", EnhancementPreset::Anime))
            .child(scene("通用", EnhancementPreset::General))
            .child(
                row()
                    .pt_1()
                    .border_t_1()
                    .border_color(palette.panel_border())
                    .child(option(None, "跟随设置"))
                    .child(option(Some(EnhancementPreset::Original), "原画")),
            )
    }
}

fn enhancement_note(sr: Enhancement) -> Option<SharedString> {
    match sr.state {
        EnhancementState::Off if sr.selected != sr.requested => Some("已自动关闭".into()),
        EnhancementState::Submitted if sr.selected != sr.requested => {
            Some(format!("已降至 {}", sr.selected.label()).into())
        }
        _ => enhancement_status(sr.state).map(Into::into),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exhausted_automatic_track_steps_down() {
        let mut catalog = StreamCatalog {
            volume: None,
            video: Vec::new(),
            audio: Vec::new(),
            translations: Vec::new(),
            translation: AudioTranslation::Off,
            access: PlaybackAccess::Full,
            advertised_formats: Vec::new(),
            account_uid: None,
            pgc_segments: Vec::new(),
            resume_position: None,
            referer: String::new(),
        };
        for quality in [80, 64] {
            catalog.add_video(
                quality,
                String::new(),
                None,
                app_core::streams::VideoSource {
                    manifest: Default::default(),
                    segments: vec![vec![format!("https://cdn.example/{quality}")]],
                    separate_audio: false,
                },
            );
        }
        let mut streams = SelectedStreams {
            catalog,
            selection: Selection { video: 0, audio: None },
            profile: StreamPrefs::default(),
            automatic: true,
            audio_preference: AudioQualityPreference::Automatic,
        };
        for quality in [30280, 30216, 30232] {
            streams.catalog.audio.push(app_core::streams::AudioTrack {
                key: None,
                quality,
                label: String::new(),
                bitrate_bps: None,
                urls: vec![format!("https://cdn.example/{quality}")],
            });
        }
        streams.selection.audio = Some(0);
        streams.automatic = false;
        assert_eq!(streams.fallback(RouteTrack::Video), None);
        let audio = streams.fallback(RouteTrack::Audio).unwrap();
        assert_eq!(audio, Selection { video: 0, audio: Some(2) });
        streams.audio_preference = AudioQualityPreference::Fixed(30280);
        assert_eq!(streams.fallback(RouteTrack::Audio), None);
        streams.automatic = true;
        let next = streams.fallback(RouteTrack::Video).unwrap();
        assert_eq!(next, Selection { video: 1, audio: Some(0) });
        streams.selection = next;
        assert_eq!(streams.fallback(RouteTrack::Video), None);
    }

    #[test]
    fn player_reports_the_fallback_and_distinguishes_failures_from_bypass() {
        let mut sr = Enhancement {
            pipeline: None,
            requested: SuperResolution::ArtCnnC4F16,
            selected: SuperResolution::Fsrcnnx,
            state: EnhancementState::Submitted,
        };
        assert_eq!(enhancement_note(sr).as_deref(), Some("已降至 通用 · 性能"));
        sr.state = EnhancementState::Failed;
        assert_eq!(enhancement_note(sr).as_deref(), Some("加载失败，使用原画"));
        sr.state = EnhancementState::Bypassed;
        assert_eq!(enhancement_note(sr).as_deref(), Some("放大倍率不足"));
        sr.state = EnhancementState::Off;
        sr.selected = SuperResolution::Off;
        assert_eq!(enhancement_note(sr).as_deref(), Some("已自动关闭"));
    }
}
