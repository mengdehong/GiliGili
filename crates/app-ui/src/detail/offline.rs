use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use media_core::{
    playback::{PlaybackInfo, Status},
    playlist::{EndBehavior, Playlist},
};

use app_core::history::ResumePoint;
use app_core::offline::{
    Entry, Key, Kind, MediaAvailability, Metadata, Options, State, UpdateKind,
};
use app_core::{
    RequestError,
    download::Source,
    links::{SpaceLink, VideoId, VideoLink},
    streams::{AudioQuality, VideoQuality},
};
use gpui_kit::{
    App, Context, Div, Entity, FocusHandle, FontWeight, Subscription, Task, Window,
    assets::IconName,
    component::{
        Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    px, rgb,
};

use crate::{
    OpenContentLink, OpenSpace,
    download_panel::{DownloadPanel, Origin},
    downloads::{self, RefreshRequest, Refreshed},
    ui::{self, Load, scroll_latch::ScrollFrame},
};

use super::{
    DetailSource, DetailView, Playback, PlaybackStart, ReadyVideo, SidebarTab,
    episodes::episode_rows, join_metadata, timestamp,
};

pub(super) struct CachedPlayback {
    pub(super) playlist: Playlist<Key>,
    pub(super) info: Metadata,
    pub(super) cover: Option<PathBuf>,
    _events: [Subscription; 2],
}

impl DetailView {
    pub fn offline(
        playlist: Playlist<Key>,
        timer: Entity<crate::shutdown::Timer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self::build_offline(playlist, timer, window, cx);
        view.load_cached(cx);
        view.play_on_load = true;
        cx.defer_in(window, |view, window, cx| {
            if std::mem::take(&mut view.play_on_load) {
                view.play(window, cx);
            }
        });
        view
    }

    pub(super) fn build_offline(
        playlist: Playlist<Key>,
        timer: Entity<crate::shutdown::Timer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let link = VideoLink {
            id: VideoId::Bv(playlist.current().bvid.clone()),
            part: None,
            start: None,
        };
        let mut view = Self::build(
            DetailSource::Video(link),
            None,
            None,
            None,
            false,
            timer,
            window,
            cx,
        );
        let queue = downloads::global(cx);
        let refreshed = cx.subscribe(&queue, |view, _, event: &Refreshed, cx| {
            if view
                .cached
                .as_ref()
                .is_none_or(|cached| *cached.playlist.current() != event.key)
            {
                return;
            }
            match event.kind {
                UpdateKind::Danmaku => view.load_cached_danmaku(cx),
                UpdateKind::PlayInfo | UpdateKind::Sponsor | UpdateKind::Volume => {
                    if let Some(info) = view
                        .cached_entry(cx)
                        .and_then(|entry| view.api.offline().metadata(entry).ok())
                    {
                        if let Some(cached) = &mut view.cached {
                            cached.info = info;
                        }
                        if event.kind == UpdateKind::PlayInfo {
                            view.load_cached_timeline(cx);
                        }
                    }
                }
                UpdateKind::Group => {}
            }
            cx.notify();
        });
        let observed = cx.observe(&queue, |_, _, cx| cx.notify());
        view.cached = Some(CachedPlayback {
            playlist,
            info: Metadata::default(),
            cover: None,
            _events: [refreshed, observed],
        });
        view.local_info = Some(LocalInfo::new(cx));
        view.media.audio_only = view.cached_audio();
        view
    }

    pub(super) fn cached_audio(&self) -> bool {
        self.cached
            .as_ref()
            .is_some_and(|cached| cached.playlist.current().kind == Kind::Audio)
    }

    pub(super) fn cached_entry<'a>(&self, cx: &'a Context<Self>) -> Option<&'a Entry> {
        let key = self.cached.as_ref()?.playlist.current();
        downloads::global(cx)
            .read(cx)
            .get(key)
            .filter(|entry| entry.state == State::Complete)
    }

    pub(super) fn load_cached(&mut self, cx: &mut Context<Self>) {
        if let Some(info) = &mut self.local_info {
            info.panel = None;
            info.bytes = None;
            info.measure = None;
        }
        let Some(entry) = self.cached_entry(cx).cloned() else {
            self.detail = Load::Failed(RequestError::Unavailable("本集缓存已删除。".into()));
            cx.notify();
            return;
        };
        let link = VideoLink {
            id: VideoId::Bv(entry.episode.bvid.clone()),
            part: Some(entry.episode.part),
            start: None,
        };
        let detail = entry.episode.local_detail();
        let position = self.read_cached_position(cx);
        let start = PlaybackStart::resolve(&detail, &link, position);
        self.source = DetailSource::Video(link);
        self.detail = Load::Ready(ReadyVideo {
            saved_revision: crate::account_view::AccountChanges::revision(
                cx,
                app_core::accounts::Purpose::History,
            ),
            detail: std::sync::Arc::new(detail),
            start,
            saved: Ok(position),
        });
        if let Some(cached) = &mut self.cached {
            cached.cover = self.api.offline().cover(&entry);
            cached.info = self.api.offline().metadata(&entry).unwrap_or_default();
        }
        let api = self.api.clone();
        self.measure_local_media(cx, move || match api.offline().media_availability(&entry) {
            MediaAvailability::Available { bytes } if bytes > 0 => Some(bytes),
            _ => None,
        });
        self.load_cached_danmaku(cx);
        self.reset_session_controls();
        cx.notify();
    }

    pub(super) fn read_cached_position(&self, cx: &Context<Self>) -> Option<ResumePoint> {
        if self.restart_is_private() || cx.global::<crate::Incognito>().is_enabled() {
            return None;
        }
        let entry = self.cached_entry(cx)?;
        resume(entry, entry.position_ms)
    }

    pub(super) fn save_cached_position(
        &mut self,
        position: Duration,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let entry = self.cached_entry(cx)?;
        let key = entry.key();
        let millis = u64::try_from(position.as_millis()).unwrap_or(u64::MAX);
        let point = resume(entry, millis);
        let result =
            downloads::global(cx).update(cx, |queue, cx| queue.save_position(&key, millis, cx));
        let error = result.as_ref().err().cloned();
        if let Load::Ready(video) = &mut self.detail {
            video.saved = result.map(|()| point);
        }
        error
    }

    pub(super) fn select_cached(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(cached) = &self.cached else { return };
        if index == cached.playlist.current_index() {
            return;
        }
        self.history_pending = false;
        self.return_playback = None;
        self.timer.update(cx, |timer, cx| timer.cancel_waiting(cx));
        self.stop(Some(window), cx);
        if let Some(cached) = &mut self.cached {
            cached.playlist.select(index);
        }
        if self.cached_audio() {
            self.media.audio_only = true;
        }
        self.load_cached(cx);
        self.play(window, cx);
    }

    pub(super) fn finish_cached_episode(
        &mut self,
        behavior: Option<EndBehavior>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(cached) = &mut self.cached else {
            return false;
        };
        let entity = downloads::global(cx);
        let queue = entity.read(cx);
        let current = cached.playlist.current();
        let entries = cached
            .playlist
            .entries()
            .iter()
            .filter(|key| {
                queue
                    .get(key)
                    .is_some_and(|entry| entry.state == State::Complete)
            })
            .cloned()
            .collect::<Vec<_>>();
        let Some(previous) = entries.iter().position(|key| key == current) else {
            return false;
        };
        cached.playlist = Playlist::new(entries, previous, cached.playlist.order())
            .expect("current cached episode is in the list");
        if cached
            .playlist
            .on_finished(behavior.unwrap_or(EndBehavior::Stop))
            .is_none()
        {
            return false;
        }
        let next = cached.playlist.current_index();
        cached.playlist.select(previous);
        if next == previous {
            self.toggle(window, cx);
        } else {
            self.select_cached(next, window, cx);
        }
        true
    }

    pub(super) fn download_source(&self) -> Option<Source> {
        let Load::Ready(video) = &self.detail else {
            return None;
        };
        if self.cached.is_some()
            || video.detail.interactive
            || self
                .season
                .as_ref()
                .is_some_and(|season| season.is_course())
        {
            return None;
        }
        Some(match self.bangumi_episode() {
            Some(id) => Source::Episode(id),
            None => Source::Video(VideoLink {
                id: VideoId::Bv(video.detail.bvid.clone()),
                part: self.selected_part(),
                start: None,
            }),
        })
    }

    pub(super) fn open_download_panel(
        &mut self,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.download_panel.is_none() {
            self.download_panel =
                Some(cx.new(|cx| DownloadPanel::new(source, Origin::Playback, window, cx)));
            cx.notify();
        }
    }

    pub(super) fn download_button(&self, cx: &Context<Self>) -> Option<Button> {
        let source = self.download_source()?;
        let label = if self.download_panel.is_some() {
            "收起缓存面板"
        } else if matches!(source, Source::Episode(_)) {
            "缓存番剧"
        } else {
            "缓存视频"
        };
        Some(
            self.tool_button(
                "cache-video",
                "download",
                label,
                self.download_panel.is_some(),
            )
            .size(px(28.))
            .rounded(px(6.))
            .on_click(cx.listener(move |view, _, window, cx| {
                if view.download_panel.take().is_none() {
                    view.open_download_panel(source.clone(), window, cx);
                }
                cx.notify();
            })),
        )
    }

    pub(super) fn cached_information(&self, cx: &Context<Self>) -> Option<Div> {
        let cached = self.cached.as_ref()?;
        let info = self.local_info.as_ref()?;
        let entry = self.cached_entry(cx)?;
        let link = self.source.video_link()?.to_url();
        let entity = downloads::global(cx);
        let queue = entity.read(cx);
        let key = cached.playlist.current().clone();
        let notice = queue.player_refresh_notice(&key).map(str::to_owned);
        let has_clips = !cached.info.clips.is_empty();
        let audio = self.cached_audio();
        let specifications = cache_specifications(entry.options);
        let size = info.bytes.map(ui::format_bytes);
        let media = media_information(self.local_status());
        let metadata = join_metadata([
            specifications.clone(),
            media.summary(),
            size.clone(),
            (self.danmaku.cached_count() > 0)
                .then(|| format!("已缓存 {} 条弹幕", self.danmaku.cached_count())),
            has_clips.then(|| format!("{} 个空降片段", cached.info.clips.len())),
            notice,
        ]);
        let actions = flow()
            .gap_1()
            .when(!audio, |actions| {
                actions.child(
                    ui::chip("refresh-cached-danmaku", "更新弹幕", false, self.palette)
                        .disabled(queue.refreshing())
                        .on_click(cx.listener(move |_, _, _, cx| {
                            downloads::global(cx).update(cx, |queue, cx| {
                                queue.refresh(RefreshRequest::PlayerDanmaku(&key), cx)
                            });
                        })),
                )
            })
            .when(has_clips, |actions| {
                actions.child(self.local_disclosure(LocalPanel::Clips, info, cx))
            })
            .child(
                ui::chip("cached-online", "在线查看", false, self.palette).on_click(
                    move |_, window, cx| {
                        window.dispatch_action(Box::new(OpenContentLink(link.clone())), cx);
                    },
                ),
            )
            .child(self.local_disclosure(LocalPanel::Details, info, cx));
        let badge = if audio {
            "离线音频"
        } else {
            "离线缓存"
        };
        let bar = information_bar(
            flow()
                .child(self.local_badge(badge))
                .children(self.cached_author()),
            actions,
        );
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(bar)
                .children(metadata.map(|text| self.information_caption(text)))
                .children(match info.panel {
                    Some(LocalPanel::Details) => {
                        let title = if entry.episode.video_title.trim().is_empty() {
                            entry.episode.title.clone()
                        } else {
                            entry.episode.video_title.clone()
                        };
                        Some(
                            self.local_panel(title)
                                .children(
                                    (!entry.episode.title.trim().is_empty()
                                        && entry.episode.title != entry.episode.video_title
                                        && !entry.episode.video_title.trim().is_empty())
                                    .then(|| self.information_caption(entry.episode.title.clone())),
                                )
                                .children(specifications.map(|text| self.information_caption(text)))
                                .children(size.map(|text| {
                                    self.information_caption(format!("缓存媒体 · {text}"))
                                }))
                                .child(self.local_field(
                                    "缓存目录",
                                    entry.directory().display().to_string(),
                                ))
                                .child(self.copy_field(
                                    "cached-bvid",
                                    "BV 号",
                                    "复制 BV 号",
                                    entry.episode.bvid.to_string(),
                                )),
                        )
                    }
                    Some(LocalPanel::Clips) if has_clips => {
                        Some(self.local_panel("空降片段").child(flow().children(
                            cached.info.clips.iter().enumerate().map(|(index, marker)| {
                                let start = marker.start;
                                ui::chip(
                                    ("cached-clip", index),
                                    format!(
                                        "{} · {} 至 {}",
                                        marker.title,
                                        timestamp(start),
                                        timestamp(marker.end)
                                    ),
                                    false,
                                    self.palette,
                                )
                                .on_click(cx.listener(
                                    move |view, _, _, cx| {
                                        view.seek_to(start);
                                        cx.notify();
                                    },
                                ))
                            }),
                        )))
                    }
                    _ => None,
                }),
        )
    }

    fn cached_author(&self) -> Option<Div> {
        let Load::Ready(video) = &self.detail else {
            return None;
        };
        let name = video.detail.owner.trim();
        if name.is_empty() {
            return None;
        }
        let name = name.to_owned();
        Some(match video.detail.owner_id {
            Some(owner) => div().min_w_0().child(
                ui::chip("cached-owner", name, false, self.palette).on_click(
                    move |_, window, cx| {
                        window.dispatch_action(Box::new(OpenSpace(SpaceLink::home(owner))), cx);
                    },
                ),
            ),
            None => div()
                .min_w_0()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(name),
        })
    }

    fn cached_rows<'a>(&'a self, cx: &'a App) -> impl Iterator<Item = (usize, &'a Entry)> + 'a {
        let queue = downloads::global(cx).read(cx);
        self.cached.iter().flat_map(move |cached| {
            super::episodes::playback_positions(
                cached.playlist.entries().len(),
                cached.playlist.order(),
            )
            .filter_map(move |index| {
                let key = &cached.playlist.entries()[index];
                let entry = queue
                    .get(key)
                    .filter(|entry| entry.state == State::Complete)?;
                Some((index, entry))
            })
        })
    }

    pub(super) fn cached_has_lists(&self, cx: &App) -> bool {
        self.has_cached_danmaku() || self.cached_rows(cx).nth(1).is_some()
    }

    fn has_cached_danmaku(&self) -> bool {
        !self.media.audio_only && self.danmaku.cached_count() > 0
    }

    pub(super) fn cached_lists(
        &mut self,
        frame: &ScrollFrame<SidebarTab>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let playlist = self.cached_rows(cx).nth(1).is_some();
        let danmaku = self.has_cached_danmaku();
        let selected = CachedList::visible(playlist, danmaku, self.sidebar_tab)?;
        if selected == CachedList::Danmaku {
            self.ensure_cached_danmaku_list(cx);
        }
        let tabs = ui::player::sidebar_tabs(self.palette).children(
            [
                (CachedList::Playlist, playlist),
                (CachedList::Danmaku, danmaku),
            ]
            .into_iter()
            .filter(|&(_, available)| available)
            .map(|(tab, _)| {
                let label = match tab {
                    CachedList::Playlist => "播放列表",
                    CachedList::Danmaku => "弹幕列表",
                };
                ui::chip(label, label, selected == tab, self.palette).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.sidebar_tab = match tab {
                            CachedList::Playlist => None,
                            CachedList::Danmaku => Some(SidebarTab::Danmaku),
                        };
                        cx.notify();
                    },
                ))
            }),
        );
        let current = self.cached.as_ref()?.playlist.current_index();
        let body =
            match selected {
                CachedList::Playlist => Some(
                    episode_rows("offline-episode-list", 224.)
                        .children(self.cached_rows(cx).enumerate().map(
                            |(position, (index, entry))| {
                                let title = if entry.episode.title.is_empty() {
                                    entry.episode.video_title.clone()
                                } else {
                                    entry.episode.title.clone()
                                };
                                self.episode_button(
                                    ("play-cached-episode", index),
                                    format!("{:02}", position + 1),
                                    title,
                                    (entry.episode.duration_ms > 0)
                                        .then(|| Duration::from_millis(entry.episode.duration_ms)),
                                    index == current,
                                )
                                .on_click(cx.listener(
                                    move |view, _, window, cx| {
                                        view.select_cached(index, window, cx);
                                    },
                                ))
                            },
                        ))
                        .into_any_element(),
                ),
                CachedList::Danmaku => self
                    .sidebar_danmaku_list(Some(224.), false, frame, cx)
                    .map(IntoElement::into_any_element),
            };
        Some(div().flex().flex_col().gap_2().child(tabs).children(body))
    }

    pub(super) fn init_file_information(&mut self, cx: &mut Context<Self>) {
        let DetailSource::File(path) = &self.source else {
            return;
        };
        let path = path.clone();
        self.local_info = Some(LocalInfo::new(cx));
        self.measure_local_media(cx, move || {
            std::fs::metadata(path)
                .ok()
                .filter(|item| item.is_file())
                .map(|file| file.len())
        });
    }

    fn measure_local_media(
        &mut self,
        cx: &mut Context<Self>,
        measure: impl FnOnce() -> Option<u64> + Send + 'static,
    ) {
        let Some(info) = &mut self.local_info else {
            return;
        };
        info.measure = Some(cx.spawn(async move |view, cx| {
            let bytes = cx
                .background_executor()
                .spawn(async move { measure() })
                .await;
            let _ = view.update(cx, |view, cx| {
                if let Some(info) = &mut view.local_info {
                    info.bytes = bytes;
                    info.measure.take();
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn file_information(&self, path: &Path, cx: &Context<Self>) -> Option<Div> {
        let info = self.local_info.as_ref()?;
        let media = media_information(self.local_status());
        let size = info.bytes.map(ui::format_bytes);
        let summary = join_metadata([media.summary(), size.clone()]);
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        let reveal = path.to_owned();
        let reveal_label = if cfg!(target_os = "macos") {
            "在访达中显示"
        } else {
            "打开所在文件夹"
        };
        let actions = flow()
            .gap_1()
            .child(
                ui::chip("file-reveal", reveal_label, false, self.palette).on_click(
                    move |_, _, cx| {
                        if cfg!(target_os = "macos") {
                            cx.reveal_path(&reveal);
                        } else if let Some(parent) = reveal.parent() {
                            cx.open_with_system(parent);
                        }
                    },
                ),
            )
            .child(self.local_disclosure(LocalPanel::Details, info, cx));
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(information_bar(
                    flow()
                        .min_w_0()
                        .child(self.local_badge("本地文件"))
                        .children(summary.map(|text| self.information_caption(text))),
                    actions,
                ))
                .when(info.panel == Some(LocalPanel::Details), |content| {
                    content.child(
                        self.local_panel(name.into_owned())
                            .child(self.copy_field(
                                "local-file-path",
                                "完整路径",
                                "复制路径",
                                path.display().to_string(),
                            ))
                            .children(size.map(|text| self.local_field("文件大小", text)))
                            .children(media.video().map(|text| self.local_field("视频轨道", text)))
                            .children(media.audio().map(|text| self.local_field("音频轨道", text))),
                    )
                }),
        )
    }

    pub(super) fn dismiss_local_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(info) = &mut self.local_info else {
            return false;
        };
        let Some(panel) = info.panel.take() else {
            return false;
        };
        window.focus(info.trigger(panel), cx);
        cx.notify();
        true
    }

    fn local_status(&self) -> Option<&Status> {
        match &self.playback {
            Playback::Active { status, .. } => Some(status),
            _ => None,
        }
    }

    fn local_badge(&self, label: &'static str) -> Div {
        ui::badge(self.palette, label, Some(self.palette.info), true)
    }

    fn local_disclosure(&self, panel: LocalPanel, info: &LocalInfo, cx: &Context<Self>) -> Button {
        let (id, label) = match panel {
            LocalPanel::Details => ("local-playback-details", "详情"),
            LocalPanel::Clips => ("cached-clips", "空降片段"),
        };
        let open = info.panel == Some(panel);
        ui::chip(id, label, open, self.palette)
            .aria_expanded(open)
            .track_focus(info.trigger(panel))
            .child(
                Icon::new(if open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .size(px(14.)),
            )
            .on_click(cx.listener(move |view, _, window, cx| {
                if let Some(info) = &mut view.local_info {
                    info.panel = (info.panel != Some(panel)).then_some(panel);
                    window.focus(info.trigger(panel), cx);
                    cx.notify();
                }
            }))
    }

    fn local_panel(&self, title: impl Into<gpui_kit::SharedString>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(rgb(self.palette.border))
            .bg(rgb(self.palette.surface))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.into()),
            )
    }

    fn local_field(&self, label: &'static str, value: String) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0()
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(self.palette.muted))
                    .child(label),
            )
            .child(div().text_sm().child(value))
    }

    fn copy_field(
        &self,
        id: &'static str,
        label: &'static str,
        action: &'static str,
        value: String,
    ) -> Div {
        flow()
            .justify_between()
            .child(self.local_field(label, value.clone()).flex_1())
            .child(ui::feedback::copy_button(id, action, value, |button| {
                button.small().ghost().flex_none()
            }))
    }

    fn information_caption(&self, text: String) -> Div {
        div()
            .min_w_0()
            .text_sm()
            .text_color(rgb(self.palette.meta))
            .font_features(ui::tabular_numbers())
            .child(text)
    }
}

pub(super) struct LocalInfo {
    panel: Option<LocalPanel>,
    details: FocusHandle,
    clips: FocusHandle,
    bytes: Option<u64>,
    measure: Option<Task<()>>,
}

impl LocalInfo {
    fn new(cx: &App) -> Self {
        Self {
            panel: None,
            details: cx.focus_handle().tab_stop(true),
            clips: cx.focus_handle().tab_stop(true),
            bytes: None,
            measure: None,
        }
    }

    fn trigger(&self, panel: LocalPanel) -> &FocusHandle {
        match panel {
            LocalPanel::Details => &self.details,
            LocalPanel::Clips => &self.clips,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LocalPanel {
    Details,
    Clips,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CachedList {
    Playlist,
    Danmaku,
}

impl CachedList {
    fn visible(playlist: bool, danmaku: bool, requested: Option<SidebarTab>) -> Option<Self> {
        match (playlist, danmaku, requested) {
            (_, true, Some(SidebarTab::Danmaku)) | (false, true, _) => Some(Self::Danmaku),
            (true, _, _) => Some(Self::Playlist),
            _ => None,
        }
    }
}

fn cache_specifications(options: Options) -> Option<String> {
    let (video, audio) = match options {
        Options::Video { video, audio, .. } => (Some(video), audio),
        Options::Audio { audio_quality } => (None, Some(audio_quality)),
    };
    join_metadata([
        video
            .and_then(VideoQuality::from_code)
            .map(|quality| format!("缓存画质 {}", quality.label())),
        audio
            .and_then(AudioQuality::from_code)
            .map(|quality| format!("缓存音质 {}", quality.label())),
    ])
}

#[derive(Default)]
struct MediaInformation {
    resolution: Option<String>,
    fps: Option<String>,
    video_codec: Option<String>,
    pixel_format: Option<String>,
    bit_depth: Option<String>,
    audio_codec: Option<String>,
    sample_rate: Option<String>,
    channels: Option<String>,
}

impl MediaInformation {
    fn summary(&self) -> Option<String> {
        join_metadata([
            self.resolution.clone(),
            self.fps.clone(),
            self.video_codec.clone(),
            self.audio_codec.clone(),
        ])
    }

    fn video(&self) -> Option<String> {
        join_metadata([
            self.resolution.clone(),
            self.fps.clone(),
            self.video_codec.clone(),
            self.pixel_format.clone(),
            self.bit_depth.clone(),
        ])
    }

    fn audio(&self) -> Option<String> {
        join_metadata([
            self.audio_codec.clone(),
            self.sample_rate.clone(),
            self.channels.clone(),
        ])
    }
}

fn media_information(status: Option<&Status>) -> MediaInformation {
    let Some(status) = status else {
        return MediaInformation::default();
    };
    let (video, audio) = status
        .info
        .as_deref()
        .map_or((None, None), |PlaybackInfo { video, audio, .. }| {
            (video.as_ref(), audio.as_ref())
        });
    MediaInformation {
        resolution: video
            .and_then(|video| video.resolution)
            .or(status.display_size)
            .filter(|&[width, height]| width > 0 && height > 0)
            .map(|[width, height]| format!("{width}×{height}")),
        fps: video
            .and_then(|video| video.source_fps)
            .filter(|fps| fps.is_finite() && *fps > 0.)
            .map(|fps| format!("{fps:.2} fps")),
        video_codec: video.and_then(|video| codec_label(video.codec.as_deref())),
        pixel_format: video.and_then(|video| video.color.pixel_format.clone()),
        bit_depth: video
            .and_then(|video| video.color.bit_depth)
            .filter(|&depth| depth > 0)
            .map(|depth| format!("{depth}-bit")),
        audio_codec: audio.and_then(|audio| codec_label(audio.codec.as_deref())),
        sample_rate: audio
            .and_then(|audio| audio.sample_rate)
            .filter(|&rate| rate > 0)
            .map(|rate| format!("{rate} Hz")),
        channels: audio.and_then(|audio| {
            audio
                .channels
                .as_ref()
                .filter(|text| !text.trim().is_empty())
                .cloned()
                .or_else(|| {
                    audio
                        .channel_count
                        .filter(|&count| count > 0)
                        .map(|count| format!("{count} 声道"))
                })
        }),
    }
}

fn codec_label(codec: Option<&str>) -> Option<String> {
    Some(
        match codec?.trim() {
            "" => return None,
            "h264" => "H.264",
            "hevc" => "HEVC",
            "av1" => "AV1",
            "vp9" => "VP9",
            "aac" => "AAC",
            "flac" => "FLAC",
            codec => codec,
        }
        .to_owned(),
    )
}

fn information_bar(identity: Div, actions: Div) -> Div {
    flow()
        .justify_between()
        .child(identity.flex_auto().min_w_0().max_w_full())
        .child(actions.ml_auto().max_w_full())
}

fn resume(entry: &Entry, millis: u64) -> Option<ResumePoint> {
    (millis > 0).then_some(ResumePoint {
        cid: entry.episode.cid,
        part: entry.episode.part,
        position: Duration::from_millis(millis),
    })
}

fn flow() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}

#[cfg(test)]
mod tests {
    use super::*;
    use media_core::playback::{AudioStreamInfo, VideoStreamInfo};

    #[test]
    fn cached_lists_only_show_available_content() {
        use CachedList::{Danmaku, Playlist};

        assert_eq!(CachedList::visible(false, false, None), None);
        assert_eq!(
            CachedList::visible(true, false, Some(SidebarTab::Danmaku)),
            Some(Playlist)
        );
        assert_eq!(CachedList::visible(false, true, None), Some(Danmaku));
        assert_eq!(CachedList::visible(true, true, None), Some(Playlist));
        assert_eq!(
            CachedList::visible(true, true, Some(SidebarTab::Danmaku)),
            Some(Danmaku)
        );
    }

    #[test]
    fn local_track_summary_uses_available_stream_properties() {
        let status = Status {
            display_size: Some([1280, 720]),
            info: Some(
                PlaybackInfo {
                    video: Some(VideoStreamInfo {
                        resolution: Some([1920, 1080]),
                        source_fps: Some(24000. / 1001.),
                        codec: Some("hevc".into()),
                        ..Default::default()
                    }),
                    audio: Some(AudioStreamInfo {
                        codec: Some("aac".into()),
                        sample_rate: Some(48000),
                        channel_count: Some(2),
                        ..Default::default()
                    }),
                    ..Default::default()
                }
                .into(),
            ),
            ..Default::default()
        };

        let media = media_information(Some(&status));
        assert_eq!(
            media.summary().as_deref(),
            Some("1920×1080 · 23.98 fps · HEVC · AAC")
        );
        assert_eq!(media.audio().as_deref(), Some("AAC · 48000 Hz · 2 声道"));
        assert!(media_information(None).summary().is_none());
    }

    #[test]
    fn audio_cache_specs_omit_video_quality_and_unknown_options() {
        let audio = Options::Audio {
            audio_quality: AudioQuality::Kbps192.code(),
        };
        assert_eq!(
            cache_specifications(audio).as_deref(),
            Some("缓存音质 192 kbps")
        );
        assert!(cache_specifications(Options::Audio { audio_quality: 0 }).is_none());
    }
}
