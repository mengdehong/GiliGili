use media_core::playlist::{EndBehavior, Playlist};
use std::{path::PathBuf, time::Duration};

use app_core::history::ResumePoint;
use app_core::offline::{Entry, Key, Kind, Metadata, State, UpdateKind};
use app_core::{
    RequestError,
    download::Source,
    links::{VideoId, VideoLink},
};
use gpui_kit::{
    Context, Div, Entity, Subscription, Window,
    component::{
        Disableable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    px, rgb,
};

use crate::{
    download_panel::{DownloadPanel, Origin},
    downloads::{self, RefreshRequest, Refreshed},
    ui::Load,
};

use super::{
    DetailSource, DetailView, PlaybackStart, ReadyVideo, episodes::episode_rows, timestamp,
};

pub(super) struct CachedPlayback {
    pub(super) playlist: Playlist<Key>,
    pub(super) info: Metadata,
    pub(super) cover: Option<PathBuf>,
    clips_open: bool,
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
            clips_open: false,
            _events: [refreshed, observed],
        });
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
        let Some(entry) = self.cached_entry(cx) else {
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
            cached.cover = self.api.offline().cover(entry);
            cached.info = self.api.offline().metadata(entry).unwrap_or_default();
            cached.clips_open = false;
        }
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

    pub(super) fn cached_controls(&self, cx: &Context<Self>) -> Div {
        let Some(cached) = &self.cached else {
            return div();
        };
        let entity = downloads::global(cx);
        let queue = entity.read(cx);
        let key = cached.playlist.current().clone();
        let current = cached.playlist.current_index();
        let busy = queue.refreshing();
        let has_clips = !self.cached_audio() && !cached.info.clips.is_empty();
        let notice = queue.player_refresh_notice(&key);
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                flow()
                    .pb_2()
                    .border_b_1()
                    .border_color(rgb(self.palette.border))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .child(if self.cached_audio() {
                                "离线音频"
                            } else {
                                "离线播放"
                            }),
                    )
                    .when(!self.cached_audio(), |row| {
                        row.child(
                            self.tool_button(
                                "refresh-cached-danmaku",
                                "refresh",
                                "更新弹幕",
                                false,
                            )
                            .disabled(busy)
                            .on_click(cx.listener(
                                move |_, _, _, cx| {
                                    downloads::global(cx).update(cx, |queue, cx| {
                                        queue.refresh(RefreshRequest::PlayerDanmaku(&key), cx)
                                    });
                                },
                            )),
                        )
                    })
                    .when(has_clips, |row| {
                        row.child(
                            self.tool_button(
                                "cached-clips",
                                "skip-next",
                                "空降片段",
                                cached.clips_open,
                            )
                            .on_click(cx.listener(|view, _, _, cx| {
                                if let Some(cached) = &mut view.cached {
                                    cached.clips_open = !cached.clips_open;
                                }
                                cx.notify();
                            })),
                        )
                    }),
            )
            .when(cached.clips_open && has_clips, |body| {
                body.child(flow().children(cached.info.clips.iter().enumerate().map(
                    |(index, marker)| {
                        let start = marker.start;
                        Button::new(("cached-clip", index))
                            .ghost()
                            .label(format!(
                                "{} · {} 至 {}",
                                marker.title,
                                timestamp(start),
                                timestamp(marker.end)
                            ))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.seek_to(start);
                                cx.notify();
                            }))
                    },
                )))
            })
            .children(notice.map(|notice| {
                div()
                    .text_sm()
                    .text_color(rgb(self.palette.muted))
                    .child(notice.to_owned())
            }))
            .when(cached.playlist.entries().len() > 1, |body| {
                body.child(
                    episode_rows("offline-episode-list", 224.).children(
                        cached
                            .playlist
                            .entries()
                            .iter()
                            .enumerate()
                            .filter_map(|(index, key)| {
                                let entry = queue
                                    .get(key)
                                    .filter(|entry| entry.state == State::Complete)?;
                                let title = if entry.episode.title.is_empty() {
                                    entry.episode.video_title.clone()
                                } else {
                                    entry.episode.title.clone()
                                };
                                Some(
                                    self.episode_button(
                                        ("play-cached-episode", index),
                                        format!("{:02}", index + 1),
                                        title,
                                        (entry.episode.duration_ms > 0).then(|| {
                                            Duration::from_millis(entry.episode.duration_ms)
                                        }),
                                        index == current,
                                    )
                                    .on_click(cx.listener(
                                        move |view, _, window, cx| {
                                            view.select_cached(index, window, cx)
                                        },
                                    )),
                                )
                            }),
                    ),
                )
            })
    }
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
