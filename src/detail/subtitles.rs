mod overlay;
mod panel;

use std::{
    fs::{self, File},
    io::{Read, Write},
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use giligili::bilibili::{
    download::Subtitle,
    links::Bvid,
    subtitles::{OnlineTrack, SubtitleFormat, export_bilibili},
};
use gpui_kit::{Context, PathPromptOptions, Pixels, Task};

use crate::{
    account_view::playback_account,
    playback::{Command, Player, Status, SubtitleFile},
};

use super::{DetailView, OptionsPage, Playback};

#[derive(Default)]
pub(super) struct Subtitles {
    video: Option<(Bvid, NonZeroU64)>,
    tracks: Vec<Track>,
    selection: Selection,
    active: Option<usize>,
    revision: u64,
    pending: Option<(usize, Task<()>)>,
    catalog: Option<Task<()>>,
    catalog_error: Option<String>,
    dialog: Option<Task<()>>,
    export: Option<usize>,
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

struct Drag {
    origin: Pixels,
    start_margin: u16,
    margin: u16,
}

impl Subtitles {
    pub(super) fn restore(&self, player: &Player) {
        if self.revision != 0 {
            let file = self
                .active
                .and_then(|index| self.tracks[index].file.clone());
            player.send(Command::SetSubtitle {
                file,
                revision: self.revision,
            });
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
        if let Some(cached) = &self.cached {
            self.subtitles.tracks = cached
                .info
                .subtitles
                .iter()
                .cloned()
                .map(|track| Track {
                    label: track.label.clone(),
                    source: TrackSource::Cached(track),
                    file: None,
                })
                .collect();
            self.sync_subtitles(cx);
            return;
        }
        let api = self.api.clone();
        let bvid = bvid.clone();
        self.subtitles.catalog = Some(cx.spawn(async move |view, cx| {
            let tracks = cx
                .background_executor()
                .spawn(async move {
                    let account = playback_account()?;
                    api.subtitle_tracks(&bvid, aid, cid, account.cookie.as_ref())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.subtitles.catalog = None;
                match tracks {
                    Ok(tracks) => view
                        .subtitles
                        .tracks
                        .extend(tracks.into_iter().map(|track| Track {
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

    pub(super) fn sync_subtitles(&mut self, cx: &mut Context<Self>) {
        let target = match self.subtitles.selection {
            Selection::Off => None,
            Selection::Track(index) => Some(index),
            Selection::Default => self.options.subtitles.policy.select(
                self.subtitles
                    .tracks
                    .iter()
                    .map(|track| match &track.source {
                        TrackSource::Online(track) => track.automatic,
                        TrackSource::Cached(track) => track.automatic,
                        TrackSource::Local => false,
                    }),
                self.player_volume().level == 0,
            ),
        };
        if self
            .subtitles
            .pending
            .as_ref()
            .is_some_and(|(index, _)| Some(*index) == target)
        {
            return;
        }
        self.subtitles.pending = None;
        if target == self.subtitles.active {
            return;
        }
        let Some(index) = target else {
            self.apply_subtitle(None, cx);
            return;
        };
        let track = &self.subtitles.tracks[index];
        if track.file.is_some() {
            self.apply_subtitle(Some(index), cx);
            return;
        }
        let source = track.source.clone();
        let Some((bvid, _)) = self.subtitles.video.clone() else {
            return;
        };
        let api = self.api.clone();
        self.subtitles.pending = Some((
            index,
            cx.spawn(async move |view, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let vtt = match source {
                            TrackSource::Cached(track) => track.vtt,
                            TrackSource::Online(track) => {
                                let json = api
                                    .subtitle_document(&bvid, &track)
                                    .map_err(|error| error.to_string())?;
                                export_bilibili(&json, SubtitleFormat::WebVtt)
                                    .map_err(|error| error.to_string())?
                            }
                            TrackSource::Local => unreachable!(),
                        };
                        SubtitleFile::vtt(&vtt).map_err(|error| error.to_string())
                    })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    view.subtitles.pending = None;
                    match result {
                        Ok(file) => {
                            view.subtitles.tracks[index].file = Some(file);
                            view.apply_subtitle(Some(index), cx);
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
            self.subtitles.restore(player);
        }
        cx.notify();
    }

    fn choose_local_subtitle(&mut self, cx: &mut Context<Self>) {
        if self.subtitles.video.is_none() || self.subtitles.dialog.is_some() {
            return;
        }
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("载入本地字幕".into()),
        });
        self.subtitles.dialog = Some(cx.spawn(async move |view, cx| {
            let result = match prompt.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(path) => Some(
                        cx.background_executor()
                            .spawn(async move { local_track(path) })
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
                    Some(Err(error)) => {
                        view.subtitles.notice = Some(format!("字幕加载失败。{error}"))
                    }
                    None => {}
                }
                cx.notify();
            });
        }));
    }

    fn export_subtitle(&mut self, format: SubtitleFormat, cx: &mut Context<Self>) {
        let Some(index) = self.subtitles.export else {
            return;
        };
        let TrackSource::Online(track) = &self.subtitles.tracks[index].source else {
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
                !c.is_control()
                    && !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            })
            .take(48)
            .collect();
        let name = format!("{bvid}-{label}.{extension}");
        let directory = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let prompt = cx.prompt_for_new_path(&directory, Some(&name));
        let track = track.clone();
        let api = self.api.clone();
        self.subtitles.dialog = Some(cx.spawn(async move |view, cx| {
            let notice = match prompt.await {
                Ok(Ok(Some(mut path))) => Some(
                    cx.background_executor()
                        .spawn(async move {
                            if path.extension().is_none() {
                                path.set_extension(extension);
                            }
                            let json = api
                                .subtitle_document(&bvid, &track)
                                .map_err(|error| error.to_string())?;
                            let data = export_bilibili(&json, format)
                                .map_err(|error| error.to_string())?;
                            save_export(&path, &data).map_err(|error| error.to_string())?;
                            Ok::<_, String>(format!("字幕已导出到 {}", path.display()))
                        })
                        .await
                        .unwrap_or_else(|error| format!("字幕导出失败。{error}")),
                ),
                Ok(Ok(None)) => None,
                Ok(Err(error)) => Some(format!("无法打开字幕保存对话框。{error}")),
                Err(_) => Some("字幕保存对话框已关闭。".into()),
            };
            let _ = view.update(cx, |view, cx| {
                view.subtitles.dialog = None;
                view.subtitles.notice = notice;
                cx.notify();
            });
        }));
    }
}

fn local_track(path: PathBuf) -> Result<Track, String> {
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    let label = path
        .file_name()
        .ok_or("没有字幕文件名。")?
        .to_string_lossy()
        .into_owned();
    if !fs::metadata(&path)
        .map_err(|error| error.to_string())?
        .is_file()
    {
        return Err("请选择字幕文件。".into());
    }
    let file = match extension.as_deref() {
        Some("vtt" | "srt" | "ass" | "ssa") => SubtitleFile::Local(path),
        Some("json" | "bcc" | "subtitle") => {
            const LIMIT: u64 = 4 * 1024 * 1024;
            let mut json = String::new();
            File::open(&path)
                .and_then(|file| file.take(LIMIT + 1).read_to_string(&mut json))
                .map_err(|error| error.to_string())?;
            if json.len() as u64 > LIMIT {
                return Err("字幕文件超过 4 MiB。".into());
            }
            let vtt = export_bilibili(json.trim_start_matches('\u{feff}'), SubtitleFormat::WebVtt)
                .map_err(|error| error.to_string())?;
            SubtitleFile::vtt(&vtt).map_err(|error| error.to_string())?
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
