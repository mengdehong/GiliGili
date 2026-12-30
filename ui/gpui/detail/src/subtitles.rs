mod list;
mod overlay;
pub(crate) use overlay::SubtitleOverlay;
pub use ui_kit::ui::player::subtitles::caption;
mod panel;

use ui_core::network::{Priority, ReadExecutor};
#[cfg(not(target_arch = "wasm32"))]
use std::io::Write;
use std::{
    fs::{self, File},
    io::Read,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use app_core::{
    Application,
    download::Subtitle,
    links::Bvid,
    subtitles::{OnlineTrack, SubtitleFormat, language_order, track_label},
};
use gpui_kit::{Context, PathPromptOptions, Task, Window, component::WindowExt};

use media_core::playback::{Status, SubtitleDelay, SubtitleFile};
use media_output::{Backend, Command, Player};

use super::DetailView;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct TrackId(u64);

#[derive(Default)]
enum CatalogState {
    #[default]
    Idle,
    Loading {
        _task: Task<()>,
    },
    Ready,
    Failed(String),
}

enum TrackLoad {
    Idle,
    Loading { _task: Task<()> },
    Ready(SubtitleFile),
    Failed(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SubtitleSlot {
    #[default]
    Primary,
    Secondary,
}

#[derive(Default)]
pub(super) struct Subtitles {
    video: Option<(Bvid, NonZeroU64)>,
    next_track_id: u64,
    tracks: Vec<Track>,
    selection: Selection,
    previous: Option<TrackId>,
    secondary: Option<TrackId>,
    slot: SubtitleSlot,
    list: Option<list::SubtitleList>,
    active: Option<TrackId>,
    active_secondary: Option<TrackId>,
    revision: u64,
    catalog: CatalogState,
    dialog: Option<Task<()>>,
    delay_repeat: Option<Task<()>>,
    notice: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Selection {
    #[default]
    Default,
    Off,
    Track(TrackId),
}

struct Track {
    id: TrackId,
    label: String,
    source: TrackSource,
    load: TrackLoad,
    delay: SubtitleDelay,
}

#[derive(Clone)]
enum TrackSource {
    Online(OnlineTrack),
    Cached(Subtitle),
    Local,
}

impl Track {
    fn automatic(&self) -> bool {
        match &self.source {
            TrackSource::Online(track) => track.automatic,
            TrackSource::Cached(track) => track.automatic,
            TrackSource::Local => false,
        }
    }

    fn file(&self) -> Option<&SubtitleFile> {
        match &self.load {
            TrackLoad::Ready(file) => Some(file),
            TrackLoad::Idle | TrackLoad::Loading { .. } | TrackLoad::Failed(_) => None,
        }
    }

    fn display(&self) -> (&str, Option<&'static str>) {
        if matches!(self.source, TrackSource::Local) {
            return (&self.label, Some("本地"));
        }
        let translated = app_core::subtitles::translated_language(&self.label);
        let language = match translated.unwrap_or(&self.label) {
            "English" | "en" | "ai-en" => "英语",
            "English(US)" | "English (US)" | "en-US" => "英语（美国）",
            "English(UK)" | "English (UK)" | "en-GB" => "英语（英国）",
            "zh-Hans" => "中文（简体）",
            "zh-Hant" => "中文（繁体）",
            "zh" | "ai-zh" => "中文",
            language => language,
        };
        let source = if translated.is_some() {
            Some("AI 翻译")
        } else {
            self.automatic().then_some("AI 生成")
        };
        (language, source)
    }

    fn title(&self) -> String {
        let (language, source) = self.display();
        source.map_or_else(|| language.to_owned(), |source| format!("{language} · {source}"))
    }
}

impl Subtitles {
    pub(super) fn cancel_delay_repeat(&mut self) {
        self.delay_repeat = None;
    }

    fn allocate_track_id(&mut self) -> TrackId {
        self.next_track_id += 1;
        TrackId(self.next_track_id)
    }

    fn track(&self, id: TrackId) -> Option<&Track> {
        self.tracks.iter().find(|track| track.id == id)
    }

    fn track_mut(&mut self, id: TrackId) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|track| track.id == id)
    }

    fn has_loading_track(&self) -> bool {
        self.tracks
            .iter()
            .any(|track| matches!(track.load, TrackLoad::Loading { .. }))
    }

    fn is_loading_track(&self, id: TrackId) -> bool {
        self.track(id)
            .is_some_and(|track| matches!(track.load, TrackLoad::Loading { .. }))
    }

    fn cancel_other_loads(&mut self, keep: &[TrackId]) {
        for track in &mut self.tracks {
            if !keep.contains(&track.id) && matches!(track.load, TrackLoad::Loading { .. }) {
                track.load = TrackLoad::Idle;
            }
        }
    }

    fn resolve_secondary(&self, primary: Option<TrackId>) -> Option<TrackId> {
        let primary = primary?;
        self.secondary.filter(|&id| id != primary && self.track(id).is_some())
    }

    fn select_primary_state(&mut self, selection: Selection) {
        self.selection = selection;
        self.notice = None;
        match selection {
            Selection::Track(id) => {
                self.retry_track(id);
                if self.secondary == Some(id) {
                    self.secondary = None;
                }
            }
            Selection::Off => {
                self.secondary = None;
                self.slot = SubtitleSlot::Primary;
            }
            Selection::Default => {}
        }
    }

    fn select_secondary_state(&mut self, primary: Option<TrackId>, id: Option<TrackId>) -> bool {
        let Some(primary) = primary else {
            self.secondary = None;
            self.slot = SubtitleSlot::Primary;
            return false;
        };
        if let Some(id) = id {
            if id == primary || self.track(id).is_none() {
                return false;
            }
            self.retry_track(id);
        }
        self.secondary = id;
        self.notice = None;
        true
    }

    fn retry_track(&mut self, id: TrackId) {
        if let Some(track) = self.track_mut(id)
            && matches!(track.load, TrackLoad::Failed(_))
        {
            track.load = TrackLoad::Idle;
        }
    }

    fn push_local_track(&mut self, label: String, file: SubtitleFile) -> TrackId {
        let id = self.allocate_track_id();
        self.tracks.push(Track {
            id,
            label,
            source: TrackSource::Local,
            load: TrackLoad::Ready(file),
            delay: SubtitleDelay::default(),
        });
        id
    }

    fn add_tracks(&mut self, tracks: impl Iterator<Item = (String, TrackSource, TrackLoad)>) {
        for (label, source, load) in tracks {
            let id = self.allocate_track_id();
            self.tracks.push(Track {
                id,
                label,
                source,
                load,
                delay: SubtitleDelay::default(),
            });
        }
        self.tracks.sort_by_cached_key(|track| match &track.source {
            TrackSource::Local => (true, u8::MAX, false, String::new()),
            TrackSource::Online(_) | TrackSource::Cached(_) => (
                false,
                language_order(&track.label),
                track.automatic(),
                track.label.to_lowercase(),
            ),
        });
    }

    fn replace_cached(&mut self, tracks: &[Subtitle]) {
        let mut old_cached = Vec::new();
        let mut locals = Vec::new();
        for track in std::mem::take(&mut self.tracks) {
            match track.source {
                TrackSource::Cached(_) => old_cached.push(track),
                TrackSource::Local | TrackSource::Online(_) => locals.push(track),
            }
        }
        let mut next = Vec::with_capacity(tracks.len() + locals.len());
        for track in tracks {
            let mut track = track.clone();
            let (label, automatic) = track_label(&track.label, track.automatic);
            track.automatic = automatic;
            let (id, delay) = old_cached
                .iter()
                .position(|old| old.label == label && old.automatic() == automatic)
                .map(|index| {
                    let old = old_cached.remove(index);
                    (old.id, old.delay)
                })
                .unwrap_or_else(|| (self.allocate_track_id(), SubtitleDelay::default()));
            next.push(Track {
                id,
                label: label.to_owned(),
                source: TrackSource::Cached(track),
                load: TrackLoad::Idle,
                delay,
            });
        }
        next.sort_by_cached_key(|track| {
            (language_order(&track.label), track.automatic(), track.label.to_lowercase())
        });
        next.extend(locals);
        self.tracks = next;
        self.notice = None;
        self.previous = self.previous.filter(|&id| self.track(id).is_some());
        self.active = self.active.filter(|&id| self.track(id).is_some());
        self.secondary = self.secondary.filter(|&id| self.track(id).is_some());
        self.active_secondary = self.active_secondary.filter(|&id| self.track(id).is_some());
        if let Selection::Track(id) = self.selection {
            if self.track(id).is_none() {
                self.selection = Selection::Off;
                self.secondary = None;
                self.active_secondary = None;
                self.slot = SubtitleSlot::Primary;
            } else if self.secondary == Some(id) {
                self.secondary = None;
            }
        }
        if self.active.is_none() || self.active_secondary == self.active {
            self.active_secondary = None;
        }
        if let Some(first) = self.tracks.first().map(|track| track.id) {
            let missing_list_track =
                self.list.as_ref().is_some_and(|list| self.track(list.track).is_none());
            if let Some(list) = &mut self.list {
                if missing_list_track {
                    list.track = first;
                }
                list.reset();
            }
        } else {
            self.list = None;
        }
    }

    fn preferred_track(&self) -> Option<TrackId> {
        self.list
            .as_ref()
            .map(|list| list.track)
            .filter(|&id| self.track(id).is_some())
            .or_else(|| self.previous.filter(|&id| self.track(id).is_some()))
            .or_else(|| self.tracks.first().map(|track| track.id))
    }

    pub(super) fn take_detached(&mut self) -> Self {
        let catalog = match &self.catalog {
            CatalogState::Loading { .. } => return Self::default(),
            CatalogState::Idle => CatalogState::Idle,
            CatalogState::Ready => CatalogState::Ready,
            CatalogState::Failed(error) => CatalogState::Failed(error.clone()),
        };
        let mut tracks = std::mem::take(&mut self.tracks);
        for track in &mut tracks {
            if matches!(track.load, TrackLoad::Loading { .. }) {
                track.load = TrackLoad::Idle;
            }
        }
        Self {
            video: self.video.clone(),
            next_track_id: self.next_track_id,
            tracks,
            selection: self.selection,
            previous: self.previous,
            secondary: self.secondary,
            active: self.active.take(),
            active_secondary: self.active_secondary.take(),
            revision: self.revision,
            catalog,
            ..Self::default()
        }
    }

    pub(super) fn restore(&self, player: &dyn Player) {
        if self.revision != 0 {
            let track = self.active.and_then(|id| self.track(id));
            let file = track.and_then(Track::file).cloned();
            let secondary = file.as_ref().and_then(|_| {
                self.active_secondary
                    .filter(|&id| Some(id) != self.active)
                    .and_then(|id| self.track(id))
                    .and_then(Track::file)
                    .cloned()
            });
            let delay = track.map(|track| track.delay).unwrap_or_default();
            player.send(Command::SetSubtitle { file, secondary, delay, revision: self.revision });
        }
    }

    #[cfg(feature = "memory-soak")]
    pub(super) fn enable_probe_track(&mut self) -> u64 {
        if self.active.is_none() {
            let id = self.allocate_track_id();
            self.active = Some(id);
            self.selection = Selection::Track(id);
        }
        self.revision
    }

    fn status<'a>(&self, status: &'a Status) -> Option<&'a Status> {
        (status.subtitle_revision == self.revision).then_some(status)
    }
}

impl DetailView {
    pub(super) fn load_subtitle_tracks(
        &mut self,
        bvid: &Bvid,
        aid: Option<NonZeroU64>,
        cid: NonZeroU64,
        cx: &mut Context<Self>,
    ) {
        if self
            .subtitles
            .video
            .as_ref()
            .is_some_and(|(video, part)| video == bvid && *part == cid)
        {
            return;
        }
        self.subtitles = Subtitles {
            video: Some((bvid.clone(), cid)),
            ..Subtitles::default()
        };
        self.clear_subtitle_overlay(cx);
        if self.mode.cached().is_some() {
            self.refresh_cached_subtitles(cx);
            return;
        }
        let api = self.api.clone();
        let bvid = bvid.clone();
        self.subtitles.catalog = CatalogState::Loading {
            _task: cx.spawn(async move |view, cx| {
                let tracks = cx
                    .background_executor()
                    .spawn_read(Priority::Interactive, async move {
                        let account = api.playback_account()?;
                        api.subtitles()
                            .subtitle_tracks(&bvid, aid, cid, account.cookie.as_ref())
                    })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    match tracks {
                        Ok(tracks) => {
                            view.subtitles.catalog = CatalogState::Ready;
                            view.subtitles.add_tracks(tracks.into_iter().map(|track| {
                                (track.label.clone(), TrackSource::Online(track), TrackLoad::Idle)
                            }));
                        }
                        Err(error) => {
                            view.subtitles.catalog = CatalogState::Failed(error.to_string());
                        }
                    }
                    view.sync_subtitles(cx);
                    cx.notify();
                });
            }),
        };
    }

    pub(super) fn refresh_cached_subtitles(&mut self, cx: &mut Context<Self>) {
        if self.subtitles.video.is_none() {
            return;
        }
        if self.subtitles.active.is_some() || self.subtitles.active_secondary.is_some() {
            self.apply_subtitle(None, None, cx);
        }
        if let Some(cached) = self.mode.cached() {
            self.subtitles.catalog = CatalogState::Ready;
            self.subtitles.replace_cached(&cached.info.subtitles);
            self.sync_subtitles(cx);
        }
    }

    fn subtitle_target(&self) -> Option<TrackId> {
        match self.subtitles.selection {
            Selection::Off => None,
            Selection::Track(id) => self.subtitles.track(id).map(|track| track.id),
            Selection::Default => self
                .options
                .subtitles
                .policy
                .select(
                    self.subtitles.tracks.iter().map(Track::automatic),
                    self.player_volume().level == 0,
                )
                .and_then(|index| self.subtitles.tracks.get(index))
                .map(|track| track.id),
        }
    }

    fn secondary_subtitle_target(&self) -> Option<TrackId> {
        self.subtitles.resolve_secondary(self.subtitle_target())
    }

    fn start_track_load(&mut self, id: TrackId, cx: &mut Context<Self>) {
        let Some(track) = self.subtitles.track(id) else {
            return;
        };
        let source = match &track.load {
            TrackLoad::Idle => track.source.clone(),
            TrackLoad::Loading { .. } | TrackLoad::Ready(_) | TrackLoad::Failed(_) => return,
        };
        let Some((bvid, _)) = self.subtitles.video.clone() else {
            return;
        };
        let api = self.api.clone();
        let backend = ui_core::services::playback_backend(cx);
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Interactive, async move {
                    let vtt = match source {
                        TrackSource::Cached(track) => track.vtt,
                        TrackSource::Online(track) => api
                            .subtitles()
                            .subtitle_text(&bvid, &track, SubtitleFormat::WebVtt)
                            .map_err(|error| error.to_string())?,
                        TrackSource::Local => unreachable!(),
                    };
                    backend.prepare_vtt(&vtt).map_err(|error| error.to_string())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                let Some(track) = view.subtitles.track_mut(id) else {
                    return;
                };
                match result {
                    Ok(file) => {
                        track.load = TrackLoad::Ready(file);
                        view.sync_subtitles(cx);
                        cx.notify();
                    }
                    Err(error) => {
                        let notice = format!("字幕加载失败。{error}");
                        track.load = TrackLoad::Failed(error);
                        view.subtitles.notice = Some(notice);
                        cx.notify();
                    }
                }
            });
        });
        if let Some(track) = self.subtitles.track_mut(id) {
            track.load = TrackLoad::Loading { _task: task };
        }
    }

    pub(super) fn sync_subtitles(&mut self, cx: &mut Context<Self>) {
        let primary = self.subtitle_target();
        if let Some(id) = primary {
            if self.subtitles.secondary == Some(id) {
                self.subtitles.secondary = None;
            }
            self.subtitles.previous = Some(id);
            if let Some(list) = &mut self.subtitles.list {
                list.select(id);
            }
        } else {
            self.subtitles.secondary = None;
            self.subtitles.slot = SubtitleSlot::Primary;
            if self.subtitles.active.is_some() || self.subtitles.active_secondary.is_some() {
                self.apply_subtitle(None, None, cx);
            }
        }
        let secondary = self.subtitles.resolve_secondary(primary);
        let list_track = self
            .subtitles
            .list
            .as_ref()
            .map(|list| list.track)
            .filter(|&id| self.subtitles.track(id).is_some());
        let mut needed = Vec::with_capacity(3);
        for id in [primary, secondary, list_track].into_iter().flatten() {
            if !needed.contains(&id) {
                needed.push(id);
            }
        }
        self.subtitles.cancel_other_loads(&needed);

        if let Some(pri_id) = primary
            && self.subtitles.track(pri_id).and_then(Track::file).is_some()
        {
            let ready_secondary =
                secondary.filter(|&sec_id| self.subtitles.track(sec_id).and_then(Track::file).is_some());
            if (Some(pri_id), ready_secondary)
                != (self.subtitles.active, self.subtitles.active_secondary)
            {
                self.apply_subtitle(Some(pri_id), ready_secondary, cx);
            }
        }

        if let Some(list_id) = list_track
            && let Some(file) = self.subtitles.track(list_id).and_then(Track::file).cloned()
            && let Some(list) = &mut self.subtitles.list
        {
            list.load(file, cx);
        }

        for id in needed {
            self.start_track_load(id, cx);
        }
    }

    pub(super) fn captions_loading(&self) -> bool {
        matches!(self.subtitles.catalog, CatalogState::Loading { .. })
    }

    pub(super) fn captions_available(&self) -> bool {
        !self.media.audio_only && !self.subtitles.tracks.is_empty()
    }

    pub(super) fn captions_menu_state(&self) -> Option<bool> {
        self.captions_available().then_some(
            self.subtitles.active.is_some()
                || self
                    .subtitle_target()
                    .is_some_and(|id| self.subtitles.is_loading_track(id)),
        )
    }

    pub(super) fn toggle_captions(&mut self, cx: &mut Context<Self>) {
        let selection = if self.captions_menu_state() == Some(true) {
            Selection::Off
        } else if let Some(id) = self.subtitles.preferred_track() {
            Selection::Track(id)
        } else {
            return;
        };
        self.select_subtitle(selection, cx);
    }

    fn subtitle_error(&self) -> Option<&str> {
        let active = self.playback.active()?;
        self.subtitles.status(&active.status)?.subtitle_error.as_deref()
    }

    fn select_subtitle(&mut self, selection: Selection, cx: &mut Context<Self>) {
        self.subtitles.select_primary_state(selection);
        if self.subtitle_error().is_some() {
            self.apply_subtitle(None, None, cx);
        }
        self.sync_subtitles(cx);
        cx.notify();
    }

    fn select_secondary_subtitle(&mut self, id: Option<TrackId>, cx: &mut Context<Self>) {
        let primary = self.subtitle_target();
        if !self.subtitles.select_secondary_state(primary, id) {
            cx.notify();
            return;
        }
        if self.subtitle_error().is_some() {
            self.apply_subtitle(None, None, cx);
        }
        self.sync_subtitles(cx);
        cx.notify();
    }

    fn apply_subtitle(
        &mut self,
        primary: Option<TrackId>,
        secondary: Option<TrackId>,
        cx: &mut Context<Self>,
    ) {
        self.subtitles.cancel_delay_repeat();
        self.subtitles.active = primary;
        self.subtitles.active_secondary = primary.and(secondary.filter(|&id| Some(id) != primary));
        self.subtitles.revision = self.subtitles.revision.wrapping_add(1);
        if let Some(active) = self.playback.active() {
            self.subtitles.restore(active.player.as_ref());
        }
        cx.notify();
    }

    fn set_subtitle_delay(&mut self, delay: SubtitleDelay, cx: &mut Context<Self>) {
        let Some(id) = self.subtitles.active else { return };
        let Some(track) = self.subtitles.track_mut(id) else {
            return;
        };
        if track.delay == delay {
            return;
        }
        track.delay = delay;
        if let Some(active) = self.playback.active() {
            active.player.send(Command::SetSubtitleDelay(delay));
        }
        if let Some(list) = &mut self.subtitles.list
            && list.track == id
        {
            list.sync_sections(&self.timeline.chapters, delay);
            self.follow_subtitle_position();
        }
        cx.notify();
    }

    fn local_subtitle_available(&self) -> bool {
        !self.media.audio_only
            && (self.subtitles.video.is_some() || self.playback_kind().is_local_file())
    }

    fn choose_local_subtitle(&mut self, for_secondary: bool, cx: &mut Context<Self>) {
        if !self.local_subtitle_available() || self.subtitles.dialog.is_some() {
            return;
        }
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                if for_secondary {
                    "载入本地副字幕"
                } else {
                    "载入本地字幕"
                }
                .into(),
            ),
        });
        let api = self.api.clone();
        let backend = ui_core::services::playback_backend(cx);
        self.subtitles.dialog = Some(cx.spawn(async move |view, cx| {
            let result = match prompt.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(path) => Some(
                        cx.background_executor()
                            .spawn(async move { local_track(path, &api, backend.as_ref()) })
                            .await,
                    ),
                    None => None,
                },
                Ok(Ok(None)) => None,
                Ok(Err(error)) => Some(Err(format!("无法打开字幕文件对话框。{error}"))),
                Err(_) => Some(Err("字幕文件对话框已关闭。".into())),
            };
            let _ = view.update(cx, |view, cx| {
                view.subtitles.dialog = None;
                match result {
                    Some(Ok((label, file))) => {
                        let id = view.subtitles.push_local_track(label, file);
                        if for_secondary && view.subtitle_target().is_some() {
                            view.select_secondary_subtitle(Some(id), cx);
                        } else {
                            view.select_subtitle(Selection::Track(id), cx);
                        }
                    }
                    Some(Err(error)) => view.subtitles.notice = Some(format!("字幕加载失败。{error}")),
                    None => {}
                }
                cx.notify();
            });
        }));
    }

    fn export_subtitle(
        &mut self,
        id: TrackId,
        format: SubtitleFormat,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Track { source: TrackSource::Online(track), .. }) = self.subtitles.track(id) else {
            return;
        };
        let Some((bvid, _)) = self.subtitles.video.clone() else {
            return;
        };
        if self.subtitles.dialog.is_some() {
            return;
        }
        let extension = match format {
            SubtitleFormat::WebVtt => "vtt",
            SubtitleFormat::Srt => "srt",
            SubtitleFormat::Json => "json",
        };
        let title = match &self.detail {
            super::Load::Ready(video) => Some(video.detail.title.as_str()),
            _ => None,
        };
        let name = ui_core::export::subtitle_filename(
            title,
            bvid.as_str(),
            &track.label,
            track.automatic,
            extension,
        );
        use ui_kit::ui::export::{ExportKind, prompt_path};
        let track = track.clone();
        let api = self.api.clone();
        self.subtitles.dialog = Some(cx.spawn_in(window, async move |view, cx| {
            let result = match prompt_path(ExportKind::Subtitle, &name, cx).await {
                Ok(Some(mut path)) => Some(
                    cx.background_executor()
                        .spawn(async move {
                            if path.extension().is_none() {
                                path.set_extension(extension);
                            }
                            let data = api
                                .subtitles()
                                .subtitle_text(&bvid, &track, format)
                                .map_err(|error| error.to_string())?;
                            save_export(&path, &data).map_err(|error| error.to_string())?;
                            Ok::<_, String>(path)
                        })
                        .await
                        .map_err(|error| format!("字幕导出失败。{error}")),
                ),
                Ok(None) => None,
                Err(error) => Some(Err(error)),
            };
            let _ = view.update_in(cx, |view, window, cx| {
                view.subtitles.dialog = None;
                view.subtitles.notice = match result {
                    Some(Ok(path)) => {
                        window.push_notification(
                            format!("字幕已导出到 {}", ui_kit::ui::export::display_path(&path)),
                            cx,
                        );
                        None
                    }
                    Some(Err(error)) => Some(error),
                    None => None,
                };
                cx.notify();
            });
        }));
    }
}

fn local_track(
    path: PathBuf,
    api: &Application,
    backend: &dyn Backend,
) -> Result<(String, SubtitleFile), String> {
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    let label = path
        .file_name()
        .ok_or("没有字幕文件名。")?
        .to_string_lossy()
        .into_owned();
    if !fs::metadata(&path).map_err(|error| error.to_string())?.is_file() {
        return Err("请选择字幕文件。".into());
    }
    let file = match extension.as_deref() {
        Some("vtt" | "srt" | "ass" | "ssa") => SubtitleFile::Local(path),
        Some("json" | "bcc" | "subtitle") => {
            const LIMIT: u64 = 4 * 1024 * 1024;
            let mut source = String::new();
            File::open(&path)
                .and_then(|file| file.take(LIMIT + 1).read_to_string(&mut source))
                .map_err(|error| error.to_string())?;
            if source.len() as u64 > LIMIT {
                return Err("字幕文件超过 4 MiB。".into());
            }
            let vtt = api.subtitles().import_bcc(&source)?;
            backend.prepare_vtt(&vtt).map_err(|error| error.to_string())?
        }
        _ => return Err("请选择 VTT、SRT、ASS、SSA 或哔哩哔哩 JSON 字幕。".into()),
    };
    Ok((label, file))
}

#[cfg(not(target_arch = "wasm32"))]
fn save_export(path: &Path, data: &str) -> std::io::Result<()> {
    let directory = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(data.as_bytes())?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn save_export(_path: &Path, _data: &str) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "Web 端暂不支持直接写入本地字幕文件",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cached(label: &str) -> Subtitle {
        Subtitle {
            label: label.to_owned(),
            automatic: false,
            vtt: String::new(),
        }
    }

    #[test]
    fn refreshed_cache_preserves_the_selected_source_and_local_imports() {
        let mut state = Subtitles::default();
        state.replace_cached(&[cached("中文（自动生成）"), cached("英语")]);
        let auto_zh = state.tracks[0].id;
        state.selection = Selection::Track(auto_zh);
        let delay = SubtitleDelay::default().step(media_core::playback::Direction::Forward);
        state.tracks[0].delay = delay;
        let local = state.push_local_track("本地".into(), SubtitleFile::Local(PathBuf::from("a.vtt")));
        state.previous = Some(local);
        state.replace_cached(&[cached("中文"), cached("中文（自动生成）"), cached("英语")]);
        assert!(state.selection == Selection::Track(auto_zh));
        assert_eq!(state.tracks[1].id, auto_zh);
        assert_eq!(state.tracks[1].delay, delay);
        assert_eq!(state.tracks[0].delay, SubtitleDelay::default());
        assert_eq!(state.previous, Some(local));
        assert_eq!(state.tracks[3].id, local);
        state.replace_cached(&[cached("中文")]);
        assert!(state.selection == Selection::Off);
        assert_eq!(state.previous, Some(local));
        assert_eq!(state.tracks[1].id, local);
        assert!(matches!(state.tracks[1].source, TrackSource::Local));
    }

    #[test]
    fn track_ids_remain_stable_when_add_tracks_sorts_before_local_imports() {
        let mut state = Subtitles::default();
        let local =
            state.push_local_track("本地.vtt".into(), SubtitleFile::Local(PathBuf::from("local.vtt")));
        state.selection = Selection::Track(local);
        state.previous = Some(local);
        state.active = Some(local);

        state.add_tracks(
            [
                ("英语".to_owned(), TrackSource::Cached(cached("英语")), TrackLoad::Idle),
                ("中文".to_owned(), TrackSource::Cached(cached("中文")), TrackLoad::Idle),
            ]
            .into_iter(),
        );

        assert_eq!(state.tracks.len(), 3);
        assert_eq!(state.tracks[0].label, "中文");
        assert_eq!(state.tracks[1].label, "英语");
        assert_eq!(state.tracks[2].id, local);
        assert!(state.selection == Selection::Track(local));
        assert_eq!(state.previous, Some(local));
        assert_eq!(state.active, Some(local));
        assert_eq!(state.track(local).map(|track| track.label.as_str()), Some("本地.vtt"));
    }

    #[test]
    fn language_order_and_automatic_selection_have_distinct_priorities() {
        let mut state = Subtitles::default();
        state.replace_cached(&[
            cached("英语"),
            cached("中文（繁体）"),
            cached("中文（自动生成）"),
            cached("日语（自动翻译）"),
            cached("中文"),
        ]);
        assert_eq!(
            state.tracks.iter().map(Track::title).collect::<Vec<_>>(),
            ["中文", "中文 · AI 生成", "中文（繁体）", "英语", "日语 · AI 翻译"]
        );
        assert_eq!(
            media_core::playback::SubtitleOptions::default()
                .policy
                .select(state.tracks.iter().map(Track::automatic), true),
            None
        );
    }

    type RecordedSubtitle = (Option<PathBuf>, Option<PathBuf>, SubtitleDelay, u64);

    struct RecordingPlayer {
        commands: std::sync::Mutex<Vec<RecordedSubtitle>>,
    }

    impl Player for RecordingPlayer {
        fn output_gate(&self) -> media_output::OutputGate {
            media_output::OutputGate::default()
        }

        fn send(&self, command: Command) {
            if let Command::SetSubtitle { file, secondary, delay, revision } = command {
                self.commands.lock().unwrap().push((
                    file.map(|f| f.path().to_path_buf()),
                    secondary.map(|f| f.path().to_path_buf()),
                    delay,
                    revision,
                ));
            }
        }

        fn resize(&self, _: f32, _: f32, _: f32) {}
    }

    #[test]
    fn dual_subtitle_rules_prevent_same_track_clear_on_close_and_restore_both() {
        let mut state = Subtitles::default();
        let primary =
            state.push_local_track("zh.vtt".into(), SubtitleFile::Local(PathBuf::from("zh.vtt")));
        let secondary =
            state.push_local_track("en.vtt".into(), SubtitleFile::Local(PathBuf::from("en.vtt")));

        assert!(!state.select_secondary_state(None, Some(secondary)));
        assert_eq!(state.secondary, None);

        state.select_primary_state(Selection::Track(primary));
        assert!(!state.select_secondary_state(Some(primary), Some(primary)));
        assert_eq!(state.secondary, None);

        assert!(state.select_secondary_state(Some(primary), Some(secondary)));
        assert_eq!(state.resolve_secondary(Some(primary)), Some(secondary));

        state.active = Some(primary);
        state.active_secondary = Some(secondary);
        state.revision = 3;
        let delay = SubtitleDelay::default().step(media_core::playback::Direction::Forward);
        state.track_mut(primary).unwrap().delay = delay;

        let player = RecordingPlayer { commands: Default::default() };
        state.restore(&player);
        assert_eq!(
            *player.commands.lock().unwrap(),
            vec![(Some(PathBuf::from("zh.vtt")), Some(PathBuf::from("en.vtt")), delay, 3,)]
        );

        let detached = state.take_detached();
        assert_eq!(detached.selection, Selection::Track(primary));
        assert_eq!(detached.secondary, Some(secondary));
        assert_eq!(detached.active, Some(primary));
        assert_eq!(detached.active_secondary, Some(secondary));

        let mut state = detached;
        state.select_primary_state(Selection::Track(secondary));
        assert_eq!(state.secondary, None);

        assert!(state.select_secondary_state(Some(secondary), Some(primary)));
        state.slot = SubtitleSlot::Secondary;
        state.select_primary_state(Selection::Off);
        assert_eq!(state.secondary, None);
        assert_eq!(state.slot, SubtitleSlot::Primary);
    }

    #[test]
    fn cached_refresh_clears_secondary_when_primary_disappears_and_keeps_valid_pair() {
        let mut state = Subtitles::default();
        state.replace_cached(&[cached("中文"), cached("英语")]);
        let zh = state.tracks[0].id;
        let en = state.tracks[1].id;
        let local =
            state.push_local_track("ja.vtt".into(), SubtitleFile::Local(PathBuf::from("ja.vtt")));
        state.select_primary_state(Selection::Track(zh));
        assert!(state.select_secondary_state(Some(zh), Some(local)));
        state.active = Some(zh);
        state.active_secondary = Some(local);

        state.replace_cached(&[cached("中文"), cached("法语")]);
        assert_eq!(state.selection, Selection::Track(zh));
        assert_eq!(state.secondary, Some(local));
        assert_eq!(state.active_secondary, Some(local));
        assert!(state.track(en).is_none());

        state.replace_cached(&[cached("法语")]);
        assert_eq!(state.selection, Selection::Off);
        assert_eq!(state.secondary, None);
        assert_eq!(state.active, None);
        assert_eq!(state.active_secondary, None);
    }
}
