use app_core::list::{ListAction, PlaylistStart};
use media_core::playlist::{EndBehavior, Order, Playlist};
use std::{
    collections::HashSet,
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

use gpui_kit::{
    Anchor, Context, Div, FontWeight, Task, Window,
    component::{
        Disableable,
        button::ButtonVariants,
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
    ui::{self, Load},
};
use media_core::playback::Phase;

use super::{DetailView, Playback, SeasonEvent};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum EpisodeList {
    Parts,
    Collection,
    Playlist,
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
            EpisodeList::Collection => self.collection.as_mut().map(|collection| &mut collection.list),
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
                        format!("P{}", part.number)
                    } else {
                        format!("P{} · {}", part.number, part.title)
                    },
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
            Playlist::new(collection.episodes, index, Order::Forward)
                .map(|list| CollectionQueue { title: collection.title, list, id: collection.id, owner: collection.owner.or(detail.owner_id) })
        });
    }

    pub(super) fn collection_id(&self) -> Option<NonZeroU64> {
        self.episode_queue.collection.as_ref()?.id
    }

    fn same_video(&self, link: &VideoLink) -> bool {
        self.source.video_link().is_some_and(|current| current.id == link.id)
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
        }
        self.timer.update(cx, |timer, cx| timer.finish_waiting(cx));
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
        self.expanded_list = None;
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
        let Some(PlaylistStart { index, order, from_beginning }) = action.start(
            list.entries(),
            selected,
            self.options.reverse_from_first,
            cx.global::<LocalHistory>().store().ok().filter(|_| !cx.global::<crate::Incognito>().is_enabled()),
        ) else {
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
        self.expanded_list = None;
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
            let entries = executor.spawn(async move { crate::content::related_videos(&client, &bvid, &filters, &local?) }).await;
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

    pub(super) fn episode_lists(&self, cx: &Context<Self>) -> Div {
        let mut lists = div().flex().flex_col().gap_2();
        if let Some(list) = &self.episode_queue.parts
            && list.entries().len() > 1
        {
            lists = lists.child(self.episode_list(EpisodeList::Parts, "分 P", list, cx));
        }
        if let Some(collection) = &self.episode_queue.collection {
            let title = &collection.title;
            let heading = if title.is_empty() {
                "合集".into()
            } else {
                format!("合集 · {title}")
            };
            lists = lists.child(self.episode_list(EpisodeList::Collection, &heading, &collection.list, cx));
        }
        if let Some(list) = &self.episode_queue.playlist
            && list.entries().len() > 1
        {
            lists = lists.child(self.episode_list(EpisodeList::Playlist, "播放列表", list, cx));
        }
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
            return panel.child(self.audio_queue(None, &cached.playlist, |key| {
                let entry = queue.get(key)?;
                (entry.state == app_core::offline::State::Complete).then(|| entry.episode.title.clone())
            }, cx));
        }
        if let Some(source) = self.current_episode_list()
            && let Some(list) = self.episode_queue.list(source)
        {
            return panel.child(self.audio_queue(Some(source), list, |entry| Some(entry.title.clone()), cx));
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
        let choose = move |view: &mut DetailView, index, window: &mut Window, cx: &mut Context<Self>| {
            if let Some(source) = source {
                view.select_episode(source, index, window, cx);
            } else {
                view.select_cached(index, window, cx);
            }
        };
        let mut entries = list.entries().iter().enumerate().filter_map(|(index, entry)| {
            Some((index, title(entry)?))
        }).collect::<Vec<_>>();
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
                div()
                    .id("audio-playlist-tracks")
                    .max_h(px(152.))
                    .overflow_y_scroll()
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
        title: &str,
        list: &Playlist<Episode>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let current = self.is_current_episode(&list.current().link);
        let previous = list.previous_index();
        let next = list.next_index();
        let reverse = list.order() == Order::Reverse;
        let expanded = self.expanded_list == Some(source);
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
            .gap_2()
            .pb_3()
            .border_b_1()
            .border_color(rgb(self.palette.border))
            .child(
                div()
                    .text_size(px(16.))
                    .line_height(px(24.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(title.to_owned()),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .children(
                        [
                            ("previous", "skip-prev", "上一集", previous),
                            ("next", "skip-next", "下一集", next),
                        ]
                        .map(|(id, icon, label, target)| {
                            let button = self.tool_button(id, icon, label, false);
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
                    .child(
                        ui::button("choose", "选集", false)
                            .ghost()
                            .rounded(px(16.))
                            .dropdown_caret(true)
                            .aria_expanded(expanded)
                            .when(expanded, |button| {
                                button
                                    .bg(rgb(self.palette.selection))
                                    .text_color(rgb(self.palette.accent))
                            })
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.expanded_list =
                                    (view.expanded_list != Some(source)).then_some(source);
                                cx.notify();
                            })),
                    ),
            )
            .when(expanded, |panel| {
                let entries = list.entries();
                panel
                    .children(collection.map(|(id, owner, title)| {
                        ui::button("open-collection", "查看合集", false)
                            .ghost()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(SeasonEvent::Collection {
                                    id,
                                    owner,
                                    title: title.clone(),
                                });
                            }))
                    }))
                    .child(
                        div()
                            .id("choices")
                            .max_h(px(192.))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children((0..entries.len()).map(|position| {
                                let index = if reverse {
                                    entries.len() - 1 - position
                                } else {
                                    position
                                };
                                let selected = current && index == list.current_index();
                                ui::button(("episode", index), &entries[index].title, selected)
                                    .justify_start()
                                    .overflow_hidden()
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.select_episode(source, index, window, cx);
                                    }))
                            })),
                    )
            })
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
