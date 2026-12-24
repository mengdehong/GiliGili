mod list;
mod overlay;
pub use ui_kit::ui::player::subtitles::caption;
mod panel;

use ui_core::network::{Priority, ReadExecutor};
use std::{
    fs::{self, File},
    io::{Read, Write},
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use app_core::{
    Application,
    download::Subtitle,
    links::Bvid,
    subtitles::{OnlineTrack, SubtitleFormat, language_order, track_label},
};
use gpui_kit::{Context, PathPromptOptions, Pixels, Task, Window, component::WindowExt};

use media_core::playback::{Status, SubtitleFile};
use media_output::{Backend, Command, Player};

use super::{DetailView, Playback};

#[derive(Default)]
pub(super) struct Subtitles {
    video: Option<(Bvid, NonZeroU64)>,
    tracks: Vec<Track>,
    selection: Selection,
    previous: Option<usize>,
    list: Option<list::SubtitleList>,
    active: Option<usize>,
    revision: u64,
    pending: Option<(usize, Task<()>)>,
    catalog: Option<Task<()>>,
    catalog_error: Option<String>,
    dialog: Option<Task<()>>,
    notice: Option<String>,
    drag: Option<Drag>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Selection {
    #[default]
    Default,
    Off,
    Track(usize),
}

struct Track {
    label: String,
    source: TrackSource,
    file: Option<SubtitleFile>,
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

struct Drag {
    origin: Pixels,
    start_margin: u16,
    margin: u16,
}

impl Subtitles {
    fn add_tracks(&mut self, tracks: impl Iterator<Item = Track>) {
        let start = self.tracks.len();
        self.tracks.extend(tracks);
        self.tracks[start..].sort_by_cached_key(|track| {
            (language_order(&track.label), track.automatic(), track.label.to_lowercase())
        });
    }

    fn replace_cached(&mut self, tracks: &[Subtitle]) {
        let mut old = std::mem::take(&mut self.tracks);
        let locals =
            old.split_off(old.partition_point(|track| matches!(track.source, TrackSource::Cached(_))));
        self.add_tracks(tracks.iter().cloned().map(|mut track| {
            let (label, automatic) = track_label(&track.label, track.automatic);
            track.automatic = automatic;
            Track {
                label: label.to_owned(),
                source: TrackSource::Cached(track),
                file: None,
            }
        }));
        let cached = self.tracks.len();
        self.tracks.extend(locals);
        let remap = |index: usize| {
            let Some(previous) = old.get(index) else {
                return Some(cached + (index - old.len()));
            };
            self.tracks[..cached].iter().position(|track| {
                track.label == previous.label && track.automatic() == previous.automatic()
            })
        };
        self.pending = None;
        self.notice = None;
        self.previous = self.previous.and_then(remap);
        if let Selection::Track(index) = self.selection {
            self.selection = remap(index).map_or(Selection::Off, Selection::Track);
        }
        if self.tracks.is_empty() {
            self.list = None;
        } else if let Some(list) = &mut self.list {
            list.index = remap(list.index).unwrap_or(0);
            list.reset();
        }
    }

    fn preferred_track(&self) -> Option<usize> {
        self.list
            .as_ref()
            .map(|list| list.index)
            .or(self.previous)
            .or_else(|| (!self.tracks.is_empty()).then_some(0))
    }

    pub(super) fn take_detached(&mut self) -> Self {
        if self.catalog.is_some() {
            return Self::default();
        }
        Self {
            video: self.video.clone(),
            tracks: std::mem::take(&mut self.tracks),
            selection: self.selection,
            previous: self.previous,
            active: self.active.take(),
            revision: self.revision,
            ..Self::default()
        }
    }

    pub(super) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub(super) fn restore(&self, player: &dyn Player) {
        if self.revision != 0 {
            let file = self.active.and_then(|index| self.tracks[index].file.clone());
            player.send(Command::SetSubtitle { file, revision: self.revision });
        }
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
        if self.mode.cached().is_some() {
            self.refresh_cached_subtitles(cx);
            return;
        }
        let api = self.api.clone();
        let bvid = bvid.clone();
        self.subtitles.catalog = Some(cx.spawn(async move |view, cx| {
            let tracks = cx
                .background_executor()
                .spawn_read(Priority::Interactive, async move {
                    let account = api.playback_account()?;
                    api.subtitles()
                        .subtitle_tracks(&bvid, aid, cid, account.cookie.as_ref())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.subtitles.catalog = None;
                match tracks {
                    Ok(tracks) => view.subtitles.add_tracks(tracks.into_iter().map(|track| Track {
                        label: track.label.clone(),
                        source: TrackSource::Online(track),
                        file: None,
                    })),
                    Err(error) => view.subtitles.catalog_error = Some(error.to_string()),
                }
                view.sync_subtitles(cx);
                cx.notify();
            });
        }));
    }

    pub(super) fn refresh_cached_subtitles(&mut self, cx: &mut Context<Self>) {
        if self.subtitles.video.is_none() {
            return;
        }
        if self.subtitles.active.is_some() {
            self.apply_subtitle(None, cx);
        }
        if let Some(cached) = self.mode.cached() {
            self.subtitles.replace_cached(&cached.info.subtitles);
            self.sync_subtitles(cx);
        }
    }

    fn subtitle_target(&self) -> Option<usize> {
        match self.subtitles.selection {
            Selection::Off => None,
            Selection::Track(index) => Some(index),
            Selection::Default => self.options.subtitles.policy.select(
                self.subtitles.tracks.iter().map(Track::automatic),
                self.player_volume().level == 0,
            ),
        }
    }

    pub(super) fn sync_subtitles(&mut self, cx: &mut Context<Self>) {
        let target = self.subtitle_target();
        if let Some(index) = target {
            self.subtitles.previous = Some(index);
            if let Some(list) = &mut self.subtitles.list {
                list.select(index);
            }
        } else if self.subtitles.active.is_some() {
            self.apply_subtitle(None, cx);
        }
        let requested = target.or_else(|| self.subtitles.list.as_ref().map(|list| list.index));
        if self
            .subtitles
            .pending
            .as_ref()
            .is_some_and(|(index, _)| Some(*index) == requested)
        {
            return;
        }
        self.subtitles.pending = None;
        let Some(index) = requested else { return };
        let track = &self.subtitles.tracks[index];
        if let Some(file) = track.file.clone() {
            if target.is_some() && target != self.subtitles.active {
                self.apply_subtitle(target, cx);
            }
            if let Some(list) = &mut self.subtitles.list {
                list.load(file, cx);
            }
            return;
        }
        let source = track.source.clone();
        let Some((bvid, _)) = self.subtitles.video.clone() else {
            return;
        };
        let api = self.api.clone();
        let backend = ui_core::services::playback_backend(cx);
        self.subtitles.pending = Some((
            index,
            cx.spawn(async move |view, cx| {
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
                    view.subtitles.pending = None;
                    match result {
                        Ok(file) => {
                            view.subtitles.tracks[index].file = Some(file);
                            view.sync_subtitles(cx);
                            cx.notify();
                        }
                        Err(error) => {
                            view.subtitles.notice = Some(format!("字幕加载失败。{error}"));
                            cx.notify();
                        }
                    }
                });
            }),
        ));
    }

    pub(super) fn captions_available(&self) -> bool {
        !self.media.audio_only && !self.subtitles.tracks.is_empty()
    }

    pub(super) fn captions_menu_state(&self) -> Option<bool> {
        self.captions_available().then_some(
            self.subtitles.active.is_some()
                || self.subtitles.pending.is_some() && self.subtitle_target().is_some(),
        )
    }

    pub(super) fn toggle_captions(&mut self, cx: &mut Context<Self>) {
        let selection = if self.captions_menu_state() == Some(true) {
            Selection::Off
        } else if let Some(index) = self.subtitles.preferred_track() {
            Selection::Track(index)
        } else {
            return;
        };
        self.select_subtitle(selection, cx);
    }

    fn select_subtitle(&mut self, selection: Selection, cx: &mut Context<Self>) {
        self.subtitles.selection = selection;
        self.subtitles.notice = None;
        if let Playback::Active { status, .. } = &self.playback
            && self
                .subtitles
                .status(status)
                .is_some_and(|status| status.subtitle_error.is_some())
        {
            self.apply_subtitle(None, cx);
        }
        self.sync_subtitles(cx);
        cx.notify();
    }

    fn apply_subtitle(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        self.subtitles.active = index;
        self.subtitles.revision = self.subtitles.revision.wrapping_add(1);
        if let Playback::Active { player, .. } = &self.playback {
            self.subtitles.restore(player.as_ref());
        }
        cx.notify();
    }

    fn local_subtitle_available(&self) -> bool {
        !self.media.audio_only
            && (self.subtitles.video.is_some() || self.playback_kind().is_local_file())
    }

    fn choose_local_subtitle(&mut self, cx: &mut Context<Self>) {
        if !self.local_subtitle_available() || self.subtitles.dialog.is_some() {
            return;
        }
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("载入本地字幕".into()),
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
                    Some(Ok(track)) => {
                        let index = view.subtitles.tracks.len();
                        view.subtitles.tracks.push(track);
                        view.select_subtitle(Selection::Track(index), cx);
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
        index: usize,
        format: SubtitleFormat,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Track { source: TrackSource::Online(track), .. }) = self.subtitles.tracks.get(index)
        else {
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
        let label: String = track
            .label
            .chars()
            .filter(|c| {
                !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            })
            .take(48)
            .collect();
        let source = if track.automatic { "-AI" } else { "" };
        let name = format!("{bvid}-{label}{source}.{extension}");
        let directory = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let prompt = cx.prompt_for_new_path(&directory, Some(&name));
        let track = track.clone();
        let api = self.api.clone();
        self.subtitles.dialog = Some(cx.spawn_in(window, async move |view, cx| {
            let result = match prompt.await {
                Ok(Ok(Some(mut path))) => Some(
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
                Ok(Ok(None)) => None,
                Ok(Err(error)) => Some(Err(format!("无法打开字幕保存对话框。{error}"))),
                Err(_) => Some(Err("字幕保存对话框已关闭。".into())),
            };
            let _ = view.update_in(cx, |view, window, cx| {
                view.subtitles.dialog = None;
                view.subtitles.notice = match result {
                    Some(Ok(path)) => {
                        window.push_notification(format!("字幕已导出到 {}", path.display()), cx);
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

fn local_track(path: PathBuf, api: &Application, backend: &dyn Backend) -> Result<Track, String> {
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
    Ok(Track {
        label,
        source: TrackSource::Local,
        file: Some(file),
    })
}

fn save_export(path: &Path, data: &str) -> std::io::Result<()> {
    let directory = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(data.as_bytes())?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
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
        state.selection = Selection::Track(0);
        state.tracks.push(Track {
            label: "本地".into(),
            source: TrackSource::Local,
            file: None,
        });
        state.previous = Some(2);
        state.replace_cached(&[cached("中文"), cached("中文（自动生成）"), cached("英语")]);
        assert!(state.selection == Selection::Track(1));
        assert_eq!(state.previous, Some(3));
        state.replace_cached(&[cached("中文")]);
        assert!(state.selection == Selection::Off);
        assert_eq!(state.previous, Some(1));
        assert!(matches!(state.tracks[1].source, TrackSource::Local));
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
}
