use app_core::list::{ListAction, PlaylistStart};
use media_core::playlist::{EndBehavior, Order, Playlist};
use std::{
    collections::HashSet,
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

use gpui_kit::{
    Anchor, Context, Div, Global, Task, Window,
    component::{
        Disableable,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};

use app_core::{
    Episode, VideoDetail,
    links::{Bvid, VideoId, VideoLink},
};

use crate::{
    LocalHistory,
    preferences::media::MediaChange,
    ui::{self, Load, split::vertical_split_handle},
};
use media_core::playback::Phase;

use super::{DetailView, Playback, SeasonEvent};

const MIN_SIDEBAR_LIST_HEIGHT: f32 = 96.;
const EPISODE_ROW_HEIGHT: f32 = 34.;
const EPISODE_ROW_GAP: f32 = 2.;
const EPISODE_LIST_END_INSET: f32 = 4.;

#[derive(Clone, Copy, PartialEq)]
struct SidebarListHeight(Option<f32>);

impl Global for SidebarListHeight {}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum EpisodeList {
    Parts,
    Collection,
    Playlist,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SidebarTab {
    Episodes(EpisodeList),
    Season,
    Danmaku,
}

impl EpisodeList {
    fn id(self) -> &'static str {
        match self {
            Self::Parts => "video-parts",
            Self::Collection => "video-collection",
            Self::Playlist => "video-playlist",
        }
    }
}

struct CollectionQueue {
    title: String,
    list: Playlist<Episode>,
    id: Option<NonZeroU64>,
    owner: Option<NonZeroU64>,
}

pub(super) struct EpisodeQueue {
    parts: Option<Playlist<Episode>>,
    collection: Option<CollectionQueue>,
    playlist: Option<Playlist<Episode>>,
    source: Option<EpisodeList>,
    autoplay: bool,
    related_seen: HashSet<Bvid>,
    related_request: Option<Task<()>>,
    related_notice: Option<String>,
}

impl EpisodeQueue {
    pub(super) fn new(playlist: Option<Playlist<Episode>>, play_now: bool) -> Self {
        let source = (play_now && playlist.is_some()).then_some(EpisodeList::Playlist);
        Self {
            parts: None,
            collection: None,
            playlist,
            source,
            autoplay: source.is_some(),
            related_seen: HashSet::new(),
            related_request: None,
            related_notice: None,
        }
    }

    pub(super) fn cancel_related(&mut self) {
        self.related_request.take();
        self.related_notice = None;
    }

    fn list(&self, source: EpisodeList) -> Option<&Playlist<Episode>> {
        match source {
            EpisodeList::Parts => self.parts.as_ref(),
            EpisodeList::Collection => self.collection.as_ref().map(|collection| &collection.list),
            EpisodeList::Playlist => self.playlist.as_ref(),
        }
    }

    fn list_mut(&mut self, source: EpisodeList) -> Option<&mut Playlist<Episode>> {
        match source {
            EpisodeList::Parts => self.parts.as_mut(),
            EpisodeList::Collection => self
                .collection
                .as_mut()
                .map(|collection| &mut collection.list),
            EpisodeList::Playlist => self.playlist.as_mut(),
        }
    }
}

impl DetailView {
    pub(super) fn selected_part(&self) -> Option<NonZeroU32> {
        if let Load::Ready(video) = &self.detail
            && let Ok(start) = video.start
        {
            return Some(start.part);
        }
        self.source.video_link().and_then(|link| link.part)
    }

    pub(super) fn update_lists(&mut self) {
        let number = self.selected_part().unwrap_or(NonZeroU32::MIN);
        let Load::Ready(video) = &mut self.detail else {
            return;
        };
        let detail = &mut video.detail;
        let queue = &mut self.episode_queue;
        if let Some(list) = &mut queue.parts
            && detail.matches_id(&list.current().link.id)
        {
            sync_playlist(list, detail, number);
        } else {
            let parts = detail.parts();
            let index = parts
                .iter()
                .position(|part| part.number == number)
                .unwrap_or(0);
            let entries = parts
                .iter()
                .map(|part| Episode {
                    link: VideoLink {
                        id: VideoId::Bv(detail.bvid.clone()),
                        part: Some(part.number),
                        start: None,
                    },
                    title: if part.title.is_empty() {
                        format!("第 {} 部分", part.number)
                    } else {
                        part.title.clone()
                    },
                    duration: part.duration,
                })
                .collect();
            queue.parts = Playlist::new(entries, index, Order::Forward);
        }
        if let Some(list) = &mut queue.playlist {
            sync_playlist(list, detail, number);
        }
        if let Some(collection) = &mut queue.collection
            && sync_playlist(&mut collection.list, detail, number)
        {
            return;
        }
        queue.collection = detail.collection.take().and_then(|collection| {
            let index = episode_index(&collection.episodes, detail, number)?;
            Playlist::new(collection.episodes, index, Order::Forward).map(|list| CollectionQueue {
                title: collection.title,
                list,
                id: collection.id,
                owner: collection.owner.or(detail.owner_id),
            })
        });
    }

    pub(super) fn collection_id(&self) -> Option<NonZeroU64> {
        self.episode_queue.collection.as_ref()?.id
    }

    fn same_video(&self, link: &VideoLink) -> bool {
        self.source
            .video_link()
            .is_some_and(|current| current.id == link.id)
            || matches!(&self.detail, Load::Ready(video) if video.detail.matches_id(&link.id))
    }

    fn is_current_episode(&self, link: &VideoLink) -> bool {
        self.same_video(link)
            && link
                .part
                .is_none_or(|part| Some(part) == self.selected_part())
    }

    pub(super) fn open_episode(
        &mut self,
        link: VideoLink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same_video = self.same_video(&link);
        let changing_episode = !self.is_current_episode(&link);
        let start = match &self.detail {
            Load::Ready(video) if same_video && changing_episode && !self.private_playback => {
                Some(video.start_for(&link))
            }
            _ => None,
        };
        if changing_episode {
            self.tools.close_panel();
            self.timer.update(cx, |timer, cx| timer.cancel_waiting(cx));
            if same_video {
                self.reset_session_controls();
            }
        }
        self.stop(Some(window), cx);
        self.source = super::DetailSource::Video(link.clone());
        if same_video && let Load::Ready(video) = &mut self.detail {
            video.start = start.unwrap_or_else(|| video.start_for(&link));
            self.update_lists();
            self.play(window, cx);
        } else {
            self.card = None;
            self.play_on_load = true;
            self.fetch_detail(window, cx);
        }
    }

    fn select_episode(
        &mut self,
        source: EpisodeList,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(episode) = self
            .episode_queue
            .list_mut(source)
            .and_then(|list| list.select(index))
        else {
            return;
        };
        let link = episode.link.clone();
        let queue = &mut self.episode_queue;
        queue.autoplay &= queue.source == Some(source);
        queue.source = Some(source);
        queue.related_seen.clear();
        queue.cancel_related();
        if !self.is_current_episode(&link) {
            self.open_episode(link, window, cx);
        }
        cx.notify();
    }

    fn start_episode_list(
        &mut self,
        source: EpisodeList,
        action: ListAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(list) = self.episode_queue.list(source) else {
            return;
        };
        let selected = self
            .is_current_episode(&list.current().link)
            .then_some(list.current_index());
        let Some(PlaylistStart {
            index,
            order,
            from_beginning,
        }) = action.start(
            list.entries(),
            selected,
            self.options.reverse_from_first,
            cx.global::<LocalHistory>()
                .store()
                .ok()
                .filter(|_| !cx.global::<crate::Incognito>().is_enabled()),
        )
        else {
            return;
        };
        let queue = &mut self.episode_queue;
        let Some(list) = queue.list_mut(source) else {
            return;
        };
        list.set_order(order);
        let Some(episode) = list.select(index) else {
            return;
        };
        let link = episode.playback_link(from_beginning);
        queue.source = Some(source);
        queue.autoplay = true;
        queue.related_seen.clear();
        queue.cancel_related();
        if !from_beginning && self.is_current_episode(&link) {
            match &self.playback {
                Playback::Resolving => {}
                Playback::Active { status, .. } => {
                    if matches!(status.phase, Phase::Paused | Phase::Ended) {
                        self.toggle(window, cx);
                    }
                }
                _ => self.open_episode(link, window, cx),
            }
        } else {
            self.open_episode(link, window, cx);
        }
        cx.notify();
    }

    fn current_episode_list(&self) -> Option<EpisodeList> {
        let queue = &self.episode_queue;
        let is_current = |source| {
            queue
                .list(source)
                .is_some_and(|list| self.is_current_episode(&list.current().link))
        };
        if let Some(source) = queue.source.filter(|&source| is_current(source)) {
            return Some(source);
        }
        let sources = [
            EpisodeList::Parts,
            EpisodeList::Collection,
            EpisodeList::Playlist,
        ];
        sources
            .into_iter()
            .find(|&source| {
                is_current(source)
                    && queue
                        .list(source)
                        .is_some_and(|list| list.entries().len() > 1)
            })
            .or_else(|| sources.into_iter().find(|&source| is_current(source)))
    }

    pub(super) fn step_episode(
        &mut self,
        direction: super::input::Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(cached) = &self.cached {
            if let Some(index) = episode_index_in_direction(&cached.playlist, direction) {
                self.select_cached(index, window, cx);
            }
        } else if self.season.is_some() {
            self.step_season_episode(direction, window, cx);
        } else if let Some(source) = self.current_episode_list()
            && let Some(list) = self.episode_queue.list(source)
            && let Some(index) = episode_index_in_direction(list, direction)
        {
            self.select_episode(source, index, window, cx);
        }
    }

    pub(super) fn finish_episode(
        &mut self,
        behavior: Option<EndBehavior>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.cached.is_some() {
            return self.finish_cached_episode(behavior, window, cx);
        }
        let behavior = behavior.unwrap_or(if self.episode_queue.autoplay {
            EndBehavior::Advance
        } else {
            EndBehavior::Stop
        });
        if self.season.is_some() {
            return self.finish_season_episode(behavior, window, cx);
        }
        match behavior {
            EndBehavior::Stop => return false,
            EndBehavior::RepeatCurrent => {
                self.toggle(window, cx);
                return true;
            }
            EndBehavior::Related => {
                if let Load::Ready(video) = &self.detail {
                    self.episode_queue
                        .related_seen
                        .insert(video.detail.bvid.clone());
                }
            }
            _ => {}
        }
        if let Some(source) = self.current_episode_list()
            && let Some(list) = self.episode_queue.list_mut(source)
        {
            let previous = list.current_index();
            if let Some(episode) = list.on_finished(behavior) {
                let link = episode.playback_link(true);
                let same_entry = previous == list.current_index();
                self.episode_queue.source = Some(source);
                if same_entry
                    && link.part.unwrap_or(NonZeroU32::MIN)
                        == self.selected_part().unwrap_or(NonZeroU32::MIN)
                {
                    self.toggle(window, cx);
                } else {
                    self.open_episode(link, window, cx);
                }
                return true;
            }
        }
        behavior == EndBehavior::Related && self.play_related(window, cx)
    }

    fn play_related(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Load::Ready(video) = &self.detail else {
            return false;
        };
        let bvid = video.detail.bvid.clone();
        let api = self.api.clone();
        let filters = self.related_filters.clone();
        let local = crate::content::local_blocks(cx);
        let seen = self.episode_queue.related_seen.clone();
        let client = api.clone();
        self.episode_queue.related_request = Some(cx.spawn_in(window, async move |view, cx| {
            let executor = cx.background_executor();
            let entries =
                executor
                    .spawn(async move {
                        crate::content::related_videos(&client, &bvid, &filters, &local?)
                    })
                    .await;
            let result = match entries {
                Ok(entries) => {
                    let mut found = None;
                    for bvid in entries
                        .into_iter()
                        .map(|card| card.bvid)
                        .filter(|bvid| !seen.contains(bvid))
                    {
                        let id = VideoId::Bv(bvid);
                        let client = api.clone();
                        let candidate = id.clone();
                        let detail = executor
                            .spawn(async move { client.catalog().detail(&candidate) })
                            .await;
                        if detail.is_ok_and(|detail| detail.part(None).is_ok()) {
                            found = Some(VideoLink {
                                id,
                                part: None,
                                start: Some(Duration::ZERO),
                            });
                            break;
                        }
                    }
                    Ok(found)
                }
                Err(error) => Err(error),
            };
            let _ = view.update_in(cx, |view, window, cx| {
                let queue = &mut view.episode_queue;
                queue.related_request.take();
                let message = match result {
                    Ok(Some(link)) => {
                        queue.source = None;
                        queue.autoplay = false;
                        queue.playlist = None;
                        queue.collection = None;
                        view.open_episode(link, window, cx);
                        return;
                    }
                    Ok(None) => "暂无可播放的相关推荐。".to_string(),
                    Err(error) => format!("无法加载相关推荐。{error}"),
                };
                queue.related_notice = Some(message);
                view.exit_fullscreen_on_completion(window, cx);
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    pub(super) fn episode_lists(
        &self,
        sidebar: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut tabs = Vec::new();
        let parts = self.episode_queue.parts.as_ref();
        if let Some(parts) = parts.filter(|list| list.entries().len() > 1) {
            tabs.push((
                SidebarTab::Episodes(EpisodeList::Parts),
                format!("分 P ({})", parts.entries().len()),
            ));
        }
        if self.season.is_some() {
            tabs.push((SidebarTab::Season, "分集".into()));
        }
        if self.episode_queue.collection.is_some() {
            tabs.push((SidebarTab::Episodes(EpisodeList::Collection), "合集".into()));
        }
        if self
            .episode_queue
            .playlist
            .as_ref()
            .is_some_and(|list| list.entries().len() > 1)
        {
            tabs.push((
                SidebarTab::Episodes(EpisodeList::Playlist),
                "播放列表".into(),
            ));
        }
        let first = tabs.first().map(|(tab, _)| *tab);
        if self.source.video_link().is_some() && !self.media.audio_only {
            tabs.push((SidebarTab::Danmaku, "弹幕列表".into()));
        }
        let selected = self
            .sidebar_tab
            .filter(|selected| tabs.iter().any(|(tab, _)| *tab == *selected))
            .or(first);
        let maximum = (self.content_height * 0.72).max(MIN_SIDEBAR_LIST_HEIGHT);
        let default_height = match selected {
            Some(SidebarTab::Season) => maximum,
            Some(SidebarTab::Danmaku) => 224.,
            _ => 146.,
        }
        .clamp(MIN_SIDEBAR_LIST_HEIGHT, maximum);
        let list_maximum = match selected {
            Some(SidebarTab::Episodes(source)) => {
                self.episode_queue
                    .list(source)
                    .map_or(default_height, |list| {
                        let rows = list.entries().len() as f32;
                        (rows * EPISODE_ROW_HEIGHT
                            + (rows - 1.) * EPISODE_ROW_GAP
                            + EPISODE_LIST_END_INSET)
                            .min(maximum)
                    })
            }
            _ => maximum,
        };
        let resizable = sidebar
            && selected.is_some()
            && (!matches!(selected, Some(SidebarTab::Episodes(_)))
                || list_maximum > default_height);
        let height = cx
            .try_global::<SidebarListHeight>()
            .and_then(|height| height.0)
            .map(|height| height.clamp(MIN_SIDEBAR_LIST_HEIGHT, maximum))
            .filter(|height| resizable && *height <= list_maximum)
            .unwrap_or(default_height);
        let splitter = resizable.then(|| {
            div()
                .relative()
                .h(px(8.))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .w(px(28.))
                        .h(px(2.))
                        .rounded_full()
                        .bg(rgb(self.palette.input)),
                )
                .child(vertical_split_handle(
                    "episode-list-height",
                    px(height),
                    window,
                    cx,
                    move |_: &mut Self, height, _, cx| {
                        let next = SidebarListHeight(height.map(|height| {
                            f32::from(height).clamp(MIN_SIDEBAR_LIST_HEIGHT, list_maximum)
                        }));
                        if cx.try_global::<SidebarListHeight>() != Some(&next) {
                            cx.set_global(next);
                            cx.notify();
                        }
                    },
                ))
        });
        let lists = div()
            .flex()
            .flex_col()
            .gap_2()
            .when(!tabs.is_empty(), |panel| {
                panel.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(1.))
                        .pb_2()
                        .border_b_1()
                        .border_color(rgb(self.palette.border))
                        .children(tabs.into_iter().enumerate().map(|(index, (tab, title))| {
                            ui::chip(
                                ("player-sidebar-tab", index),
                                title,
                                Some(tab) == selected,
                                self.palette,
                            )
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    if tab == SidebarTab::Danmaku {
                                        view.show_danmaku_list(false, cx);
                                    } else {
                                        view.sidebar_tab = Some(tab);
                                        cx.notify();
                                    }
                                },
                            ))
                        })),
                )
            })
            .children(match selected {
                Some(SidebarTab::Episodes(source)) => self.episode_queue.list(source).map(|list| {
                    self.episode_list(source, list, height, cx)
                        .into_any_element()
                }),
                Some(SidebarTab::Season) => self.season_episodes(sidebar.then_some(height), cx),
                Some(SidebarTab::Danmaku) => self
                    .danmaku_list(sidebar.then_some(height), cx)
                    .map(IntoElement::into_any_element),
                None => None,
            })
            .children(splitter);
        let related_status = if self.episode_queue.related_request.is_some() {
            Some("正在查找相关推荐…")
        } else {
            self.episode_queue.related_notice.as_deref()
        };
        lists.children(related_status.map(|status| {
            div()
                .text_sm()
                .text_color(rgb(self.palette.muted))
                .child(status.to_string())
        }))
    }

    pub(super) fn audio_options(&self, cx: &Context<Self>) -> Div {
        let policy = [
            (EndBehavior::Advance, "顺序播放"),
            (EndBehavior::RepeatCurrent, "单曲循环"),
            (EndBehavior::RepeatList, "列表循环"),
            (EndBehavior::Stop, "播完暂停"),
        ];
        let options = super::options::row("播完后").children(policy.map(|(behavior, label)| {
            ui::button(label, label, self.media_prefs.audio_end == behavior).on_click(cx.listener(
                move |view, _, _, cx| {
                    view.media_prefs.audio_end = behavior;
                    cx.emit(MediaChange::AudioEnd(behavior));
                    cx.notify();
                },
            ))
        }));
        let panel = div().flex().flex_col().gap_2().child(options);
        if let Some(cached) = &self.cached {
            let entity = crate::downloads::global(cx);
            let queue = entity.read(cx);
            return panel.child(self.audio_queue(
                None,
                &cached.playlist,
                |key| {
                    let entry = queue.get(key)?;
                    (entry.state == app_core::offline::State::Complete)
                        .then(|| entry.episode.title.clone())
                },
                cx,
            ));
        }
        if let Some(source) = self.current_episode_list()
            && let Some(list) = self.episode_queue.list(source)
        {
            return panel.child(self.audio_queue(
                Some(source),
                list,
                |entry| Some(entry.title.clone()),
                cx,
            ));
        }
        panel
    }

    fn audio_queue<T>(
        &self,
        source: Option<EpisodeList>,
        list: &Playlist<T>,
        title: impl Fn(&T) -> Option<String>,
        cx: &Context<Self>,
    ) -> Div {
        let order = list.order();
        let current = list.current_index();
        let choose =
            move |view: &mut DetailView, index, window: &mut Window, cx: &mut Context<Self>| {
                if let Some(source) = source {
                    view.select_episode(source, index, window, cx);
                } else {
                    view.select_cached(index, window, cx);
                }
            };
        let mut entries = list
            .entries()
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| Some((index, title(entry)?)))
            .collect::<Vec<_>>();
        if order == Order::Reverse {
            entries.reverse();
        }
        let position = entries.iter().position(|(index, _)| *index == current);
        let previous = position
            .and_then(|index| index.checked_sub(1))
            .map(|index| entries[index].0);
        let next = position
            .and_then(|index| entries.get(index + 1))
            .map(|(index, _)| *index);
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                super::options::row("播放顺序")
                    .children([(Order::Forward, "正序"), (Order::Reverse, "倒序")].map(
                        |(value, label)| {
                            ui::button(label, label, order == value).on_click(cx.listener(
                                move |view, _, _, cx| {
                                    if let Some(source) = source
                                        && let Some(list) = view.episode_queue.list_mut(source)
                                    {
                                        list.set_order(value);
                                    } else if let Some(cached) = &mut view.cached {
                                        cached.playlist.set_order(value);
                                    }
                                    cx.notify();
                                },
                            ))
                        },
                    ))
                    .children(
                        [("上一曲", previous), ("下一曲", next)]
                            .into_iter()
                            .filter_map(|(label, index)| {
                                let index = index?;
                                Some(ui::button(label, label, false).on_click(cx.listener(
                                    move |view, _, window, cx| choose(view, index, window, cx),
                                )))
                            }),
                    ),
            )
            .child(
                ui::nested_vertical_scroll(div().id("audio-playlist-tracks"))
                    .max_h(px(152.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(entries.into_iter().map(|(index, title)| {
                        ui::button(("audio-track", index), &title, current == index)
                            .justify_start()
                            .on_click(cx.listener(move |view, _, window, cx| {
                                choose(view, index, window, cx)
                            }))
                    })),
            )
    }

    fn episode_list(
        &self,
        source: EpisodeList,
        list: &Playlist<Episode>,
        height: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let current = self.is_current_episode(&list.current().link);
        let previous = list.previous_index();
        let next = list.next_index();
        let reverse = list.order() == Order::Reverse;
        let weak = cx.weak_entity();
        let collection = self
            .episode_queue
            .collection
            .as_ref()
            .filter(|_| source == EpisodeList::Collection)
            .and_then(|collection| {
                Some((collection.id?, collection.owner, collection.title.clone()))
            });
        div()
            .id(source.id())
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap_1()
                    .children(
                        [
                            ("previous", "skip-prev", "上一集", previous),
                            ("next", "skip-next", "下一集", next),
                        ]
                        .map(|(id, icon, label, target)| {
                            let shortcut = if id == "previous" {
                                crate::shortcuts::Shortcut::PreviousEpisode
                            } else {
                                crate::shortcuts::Shortcut::NextEpisode
                            };
                            let button = self
                                .tool_button(id, icon, label, false)
                                .when_some(self.shortcut_label(shortcut, cx), |button, key| {
                                    button.tooltip(format!("{label}  [{key}]"))
                                });
                            match target {
                                Some(target) => {
                                    button.on_click(cx.listener(move |view, _, window, cx| {
                                        view.select_episode(source, target, window, cx);
                                    }))
                                }
                                None => button.disabled(true),
                            }
                        }),
                    )
                    .child(
                        self.tool_button(
                            "episode-order",
                            if reverse { "sort-descending" } else { "repeat" },
                            "播放顺序",
                            reverse,
                        )
                        .dropdown_menu_with_anchor(
                            Anchor::BottomRight,
                            move |mut menu, _, _| {
                                for (action, label) in [
                                    (ListAction::All, "播放全部"),
                                    (ListAction::Continue, "继续播放"),
                                    (ListAction::Reverse, "倒序播放"),
                                ] {
                                    let weak = weak.clone();
                                    menu = menu.item(
                                        PopupMenuItem::new(label)
                                            .checked(reverse && action == ListAction::Reverse)
                                            .on_click(move |_, window, cx| {
                                                let _ = weak.update(cx, |view, cx| {
                                                    view.start_episode_list(
                                                        source, action, window, cx,
                                                    );
                                                });
                                            }),
                                    );
                                }
                                menu
                            },
                        ),
                    )
                    .children(collection.map(|(id, owner, title)| {
                        self.tool_button("open-collection", "external-link", "查看合集", false)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(SeasonEvent::Collection {
                                    id,
                                    owner,
                                    title: title.clone(),
                                });
                            }))
                    })),
            )
            .child(
                ui::nested_vertical_scroll(div().id("choices"))
                    .max_h(px(height))
                    .pb(px(EPISODE_LIST_END_INSET))
                    .flex()
                    .flex_col()
                    .gap(px(EPISODE_ROW_GAP))
                    .children((0..list.entries().len()).map(|position| {
                        let entries = list.entries();
                        let index = if reverse {
                            entries.len() - 1 - position
                        } else {
                            position
                        };
                        let episode = &entries[index];
                        let selected = current && index == list.current_index();
                        let number = if source == EpisodeList::Parts {
                            format!(
                                "P{}",
                                episode
                                    .link
                                    .part
                                    .map_or(index + 1, |part| part.get() as usize)
                            )
                        } else {
                            format!("{:02}", position + 1)
                        };
                        ui::chip(("episode", index), "", selected, self.palette)
                            .h(px(EPISODE_ROW_HEIGHT))
                            .flex_none()
                            .w_full()
                            .justify_start()
                            .px_2()
                            .accessibility_label(episode.title.clone())
                            .tooltip(episode.title.clone())
                            .child(
                                div()
                                    .w(px(26.))
                                    .flex_none()
                                    .text_xs()
                                    .font_features(ui::tabular_numbers())
                                    .when(!selected, |number| {
                                        number.text_color(rgb(self.palette.muted))
                                    })
                                    .child(number),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(episode.title.clone()),
                            )
                            .children(episode.duration.map(|duration| {
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .font_features(ui::tabular_numbers())
                                    .text_color(rgb(self.palette.meta))
                                    .child(super::timestamp(duration.as_secs_f64()))
                            }))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.select_episode(source, index, window, cx);
                            }))
                    })),
            )
    }
}

pub(super) fn episode_index_in_direction<T>(
    list: &Playlist<T>,
    direction: super::input::Direction,
) -> Option<usize> {
    match direction {
        super::input::Direction::Backward => list.previous_index(),
        super::input::Direction::Forward => list.next_index(),
    }
}

fn sync_playlist(list: &mut Playlist<Episode>, detail: &VideoDetail, number: NonZeroU32) -> bool {
    let current = &list.current().link;
    if detail.matches_id(&current.id) && current.part.is_none_or(|part| part == number) {
        return true;
    }
    if let Some(index) = episode_index(list.entries(), detail, number) {
        list.select(index);
        return true;
    }
    false
}

fn episode_index(episodes: &[Episode], detail: &VideoDetail, number: NonZeroU32) -> Option<usize> {
    let same_video = |episode: &Episode| detail.matches_id(&episode.link.id);
    episodes
        .iter()
        .position(|episode| {
            same_video(episode) && episode.link.part.unwrap_or(NonZeroU32::MIN) == number
        })
        .or_else(|| episodes.iter().position(same_video))
}
