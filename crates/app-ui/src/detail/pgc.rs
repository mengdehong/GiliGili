use media_core::playlist::{EndBehavior, Order, Playlist};
use std::sync::Arc;
use std::{num::NonZeroU64, time::Duration};

use app_core::{
    accounts::Purpose,
    links::VideoLink,
    messages::{ShareCard, ShareSource},
    pgc::{FollowStatus, PlaybackEpisode, Season, SeasonEpisode, SeasonKind, SeasonLink},
};
use gpui_kit::{
    Anchor, AnyElement, Context, Div, ScrollHandle, Task, Window,
    assets::IconName,
    component::{
        Disableable, Icon,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb, transparent_black,
};

use crate::{
    account_view::AccountChanges,
    ui::{self, Load},
};

use super::{
    DetailView, ReadyVideo, VideoIdentity, VideoTools,
    episodes::{EpisodeListLayout, SidebarRow, playback_positions},
};

pub(crate) enum SeasonEvent {
    Open(SeasonLink),
    Reviews {
        media: NonZeroU64,
        title: String,
    },
    FollowChanged,
    Collection {
        id: NonZeroU64,
        owner: Option<NonZeroU64>,
        title: String,
    },
    SignIn,
}

pub(crate) struct SeasonPlayback {
    pub(super) work: Arc<Season>,
    pub(super) section: usize,
    pub(super) shown_section: usize,
    pub(super) queue: Playlist<usize>,
    pub(super) scroll: ScrollHandle,
    follow: Follow,
}

#[derive(Default)]
struct Follow {
    revision: Option<u64>,
    status: Option<Load<FollowStatus>>,
    pending: Option<Task<()>>,
    notice: Option<String>,
}

impl SeasonPlayback {
    pub(crate) fn new(work: Season) -> Option<(Self, VideoLink)> {
        let (section, index) = work.selected?;
        Self::restore(Arc::new(work), section, index, section, Order::Forward)
    }

    pub(super) fn restore(
        work: Arc<Season>,
        section: usize,
        index: usize,
        shown_section: usize,
        order: Order,
    ) -> Option<(Self, VideoLink)> {
        let episode = work.sections.get(section)?.episodes.get(index)?;
        let link = episode.video_link()?;
        let queue = Self::queue(&work, section, index, order)?;
        Some((
            Self {
                work,
                section,
                shown_section,
                queue,
                scroll: ScrollHandle::new(),
                follow: Follow::default(),
            },
            link,
        ))
    }

    fn queue(work: &Season, section: usize, index: usize, order: Order) -> Option<Playlist<usize>> {
        let episodes = &work.sections.get(section)?.episodes;
        let indices: Vec<_> = episodes
            .iter()
            .enumerate()
            .filter(|&(position, episode)| {
                episode.bvid.is_some() && (position == index || episode.cid.is_some())
            })
            .map(|(position, _)| position)
            .collect();
        let current = indices.iter().position(|&position| position == index)?;
        Playlist::new(indices, current, order)
    }

    pub(super) fn episode(&self) -> &SeasonEpisode {
        &self.work.sections[self.section].episodes[*self.queue.current()]
    }

    pub(super) fn playback_episode(&self) -> Option<PlaybackEpisode> {
        self.episode().playback(self.work.kind)
    }

    pub(super) fn is_course(&self) -> bool {
        self.work.kind == SeasonKind::Course
    }
}

impl DetailView {
    pub(super) fn prepare_season_episode(&mut self, cx: &mut Context<Self>) {
        let season = self.season.as_ref().expect("season playback is selected");
        let detail = season
            .episode()
            .detail(&season.work)
            .expect("selected episode has a video ID");
        self.tools = VideoTools::default();
        self.reset_session_controls();
        let Some(link) = self.source.video_link() else {
            return;
        };
        self.detail = Load::Ready(ReadyVideo::new(detail, link, self.restart_is_private(), cx));
        self.refresh_options(cx);
        self.refresh_video_relation(cx);
    }

    pub(super) fn pick_season_episode(
        &mut self,
        section: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(season) = &mut self.season else {
            return;
        };
        if season.section == section && *season.queue.current() == index {
            return;
        }
        let Some(queue) = SeasonPlayback::queue(&season.work, section, index, season.queue.order())
        else {
            return;
        };
        season.section = section;
        season.queue = queue;
        self.play_selected_season_episode(None, window, cx);
    }

    fn play_selected_season_episode(
        &mut self,
        start: Option<Duration>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.history_pending = false;
        self.return_playback = None;
        let mut link = self
            .season
            .as_ref()
            .and_then(|season| season.episode().video_link())
            .expect("queued episode has a video ID");
        link.start = start;
        self.timer.update(cx, |timer, cx| timer.cancel_waiting(cx));
        self.stop_for_episode_switch(false, window, cx);
        self.source = super::DetailSource::Video(link);
        self.prepare_season_episode(cx);
        self.play(window, cx);
    }

    pub(super) fn step_season_episode(
        &mut self,
        direction: super::input::Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(season) = &mut self.season
            && let Some(index) =
                super::episodes::episode_index_in_direction(&season.queue, direction)
        {
            season.queue.select(index);
            season.shown_section = season.section;
            self.play_selected_season_episode(None, window, cx);
        }
    }

    pub(super) fn finish_season_episode(
        &mut self,
        behavior: EndBehavior,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(season) = &mut self.season else {
            return false;
        };
        let current = season.queue.current_index();
        if season.queue.on_finished(behavior).is_none() {
            return false;
        }
        if current == season.queue.current_index() {
            self.toggle(window, cx);
        } else {
            season.shown_section = season.section;
            self.play_selected_season_episode(Some(Duration::ZERO), window, cx);
        }
        true
    }

    pub(super) fn refresh_season_follow(&mut self, retry: bool, cx: &mut Context<Self>) {
        let Some(season) = self.season.as_mut().filter(|season| !season.is_course()) else {
            return;
        };
        let revision = AccountChanges::revision(cx, Purpose::Main);
        if !retry && season.follow.revision == Some(revision) {
            return;
        }
        season.follow = Follow {
            revision: Some(revision),
            ..Follow::default()
        };
        let identity = match VideoIdentity::selected(&self.api) {
            Ok(Some(identity)) => identity,
            Ok(None) => {
                cx.notify();
                return;
            }
            Err(error) => {
                season.follow.status = Some(Load::Failed(error));
                cx.notify();
                return;
            }
        };
        let api = self.api.clone();
        let id = season.work.id;
        season.follow.status = Some(Load::Loading);
        season.follow.pending = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api.seasons().season_follow(id, &identity.account()) })
                .await;
            let _ = view.update(cx, |view, cx| {
                let Some(season) = &mut view.season else {
                    return;
                };
                season.follow.pending = None;
                season.follow.status = Some(result.into());
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn set_season_follow(&mut self, next: FollowStatus, cx: &mut Context<Self>) {
        let Some(season) = &mut self.season else {
            return;
        };
        let Some(Load::Ready(previous)) = season.follow.status else {
            return;
        };
        if previous == next || season.follow.pending.is_some() {
            return;
        }
        let identity = match VideoIdentity::required(&self.api) {
            Ok(identity) => identity,
            Err(error) => {
                season.follow.notice = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        let api = self.api.clone();
        let id = season.work.id;
        season.follow.notice = None;
        season.follow.pending = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    api.seasons()
                        .set_season_follow(id, previous, next, &identity.account())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                let Some(season) = &mut view.season else {
                    return;
                };
                season.follow.pending = None;
                match result {
                    Ok(()) => {
                        season.follow.status = Some(Load::Ready(next));
                        cx.emit(SeasonEvent::FollowChanged);
                    }
                    Err(error) => season.follow.notice = Some(error.to_string()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn season_header(&self, cx: &Context<Self>) -> Option<Div> {
        let season = self.season.as_ref()?;
        let work = &season.work;
        let episode = season.episode();
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(ui::player::title(work.title.clone()).line_clamp(2))
                        .children(self.season_follow(cx)),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x_3()
                        .text_sm()
                        .text_color(rgb(self.palette.muted))
                        .children((episode.title != work.title).then(|| episode.title.clone()))
                        .children(
                            work.rating
                                .as_ref()
                                .map(|rating| format!("评分 {:.1}", rating.score)),
                        )
                        .children(
                            work.stats
                                .views
                                .map(|views| format!("{} 播放", ui::abbreviated_count(views))),
                        ),
                )
                .children(season.follow.notice.as_ref().map(|notice| {
                    div()
                        .text_sm()
                        .text_color(rgb(self.palette.danger.ink))
                        .child(notice.clone())
                })),
        )
    }

    fn season_follow(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let season = self.season.as_ref().filter(|season| !season.is_course())?;
        let (follow, followed, cancel) = if season.work.kind == SeasonKind::Anime {
            ("追番", "已追番", "取消追番")
        } else {
            ("追剧", "已追剧", "取消追剧")
        };
        let button = |label| ui::chip("season-follow", label, false, self.palette).flex_none();
        Some(match &season.follow.status {
            None => button(follow)
                .icon(IconName::Star)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SeasonEvent::SignIn)))
                .into_any_element(),
            Some(Load::Loading) => button("查询中…").disabled(true).into_any_element(),
            Some(Load::Failed(error)) => button("重试查询")
                .tooltip(error.to_string())
                .on_click(cx.listener(|view, _, _, cx| view.refresh_season_follow(true, cx)))
                .into_any_element(),
            Some(Load::Ready(status)) => {
                let status = *status;
                let following = status != FollowStatus::Unfollowed;
                let label = if following {
                    format!("{followed} · {}", status.label())
                } else {
                    follow.to_string()
                };
                let view = cx.weak_entity();
                ui::chip("season-follow", label, following, self.palette)
                    .flex_none()
                    .icon(IconName::Star)
                    .child(Icon::new(IconName::ChevronDown).size(px(12.)))
                    .disabled(season.follow.pending.is_some())
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                        for next in FollowStatus::FOLLOWING
                            .into_iter()
                            .chain(following.then_some(FollowStatus::Unfollowed))
                        {
                            let view = view.clone();
                            let label = if next == FollowStatus::Unfollowed {
                                cancel
                            } else {
                                next.label()
                            };
                            menu = menu.item(
                                PopupMenuItem::new(label).checked(status == next).on_click(
                                    move |_, _, cx| {
                                        let _ = view.update(cx, |view, cx| {
                                            view.set_season_follow(next, cx)
                                        });
                                    },
                                ),
                            );
                        }
                        menu
                    })
                    .into_any_element()
            }
        })
    }

    pub(super) fn season_share_card(&self) -> Option<ShareCard> {
        let season = self.season.as_ref().filter(|season| !season.is_course())?;
        let work = &season.work;
        let episode = season.episode();
        Some(ShareCard {
            title: format!("{} · {}", work.title, episode.title),
            description: work.description.clone(),
            cover: episode.cover.clone().or_else(|| work.cover.clone()),
            url: SeasonLink::Episode(episode.id).address(),
            source: ShareSource::Season(episode.id),
        })
    }

    pub(super) fn season_metadata(&self, cx: &Context<Self>) -> Option<Div> {
        let season = self.season.as_ref()?;
        let work = &season.work;
        let caption = |value: String| {
            div()
                .text_sm()
                .text_color(rgb(self.palette.muted))
                .child(value)
        };
        let metadata = [
            work.rating.as_ref().map(|rating| match rating.count {
                Some(count) => format!("评分 {:.1} · {count} 人", rating.score),
                None => format!("评分 {:.1}", rating.score),
            }),
            Some(work.areas.join(" / ")).filter(|text| !text.is_empty()),
            Some(work.styles.join(" / ")).filter(|text| !text.is_empty()),
            work.stats
                .danmakus
                .map(|count| format!("{} 弹幕", ui::abbreviated_count(count))),
            work.stats
                .follow_text
                .clone()
                .filter(|text| !text.is_empty()),
            work.published.clone(),
            work.update.clone(),
        ];
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .children(
                    work.subtitle
                        .as_ref()
                        .filter(|title| !metadata.iter().flatten().any(|text| text == *title))
                        .map(|title| caption(title.clone())),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x_3()
                        .gap_y_1()
                        .children(metadata.into_iter().flatten().map(caption))
                        .children(work.media_id.filter(|_| !season.is_course()).map(|media| {
                            let title = work.title.clone();
                            ui::chip("season-reviews", "作品评价", false, self.palette).on_click(
                                cx.listener(move |view, _, window, cx| {
                                    view.dismiss_video_panel(window, cx);
                                    cx.emit(SeasonEvent::Reviews {
                                        media,
                                        title: title.clone(),
                                    });
                                }),
                            )
                        })),
                ),
        )
    }

    pub(super) fn season_episodes(
        &self,
        layout: EpisodeListLayout,
        keyboard_row: Option<&SidebarRow>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let season = self.season.as_ref()?;
        let work = &season.work;
        let section = &work.sections[season.shown_section];
        let reverse = season.queue.order() == Order::Reverse;
        let order = if reverse {
            Order::Forward
        } else {
            Order::Reverse
        };
        let palette = layout.palette(self.palette);
        let group = season.shown_section;
        let rows = playback_positions(section.episodes.len(), season.queue.order()).map(|index| {
            let item = &section.episodes[index];
            let selected = season.section == group && *season.queue.current() == index;
            let focused = keyboard_row
                == Some(&SidebarRow::Season {
                    section: group,
                    index,
                });
            div()
                .id(("season-episode", index))
                .relative()
                .flex()
                .items_center()
                .gap_2()
                .p_1()
                .pr_2()
                .rounded_sm()
                .border_1()
                .border_color(if focused {
                    rgb(palette.accent).into()
                } else {
                    transparent_black()
                })
                .when(selected, |row| row.bg(rgb(palette.accent).opacity(0.10)))
                .children(selected.then(|| {
                    div()
                        .absolute()
                        .left_0()
                        .top_1()
                        .bottom_1()
                        .w(px(2.))
                        .rounded_full()
                        .bg(rgb(palette.accent))
                }))
                .when(item.bvid.is_some(), |row| {
                    row.cursor_pointer()
                        .focusable()
                        .tab_stop(true)
                        .hover(move |style| {
                            if selected {
                                style.bg(rgb(palette.accent).opacity(0.16))
                            } else {
                                style.bg(rgb(palette.hover))
                            }
                        })
                        .focus_visible(move |style| style.border_color(rgb(palette.accent)))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.pick_season_episode(group, index, window, cx)
                        }))
                })
                .when(item.bvid.is_none(), |row| row.opacity(0.6))
                .child(
                    div()
                        .relative()
                        .w(px(72.))
                        .h(px(42.))
                        .flex_none()
                        .rounded_sm()
                        .overflow_hidden()
                        .child(ui::video_cover(item.cover.as_ref()))
                        .children(item.badge.as_ref().map(|badge| {
                            div()
                                .absolute()
                                .top_0()
                                .right_0()
                                .rounded_bl_sm()
                                .bg(rgb(palette.ink).opacity(0.85))
                                .text_color(rgb(palette.background))
                                .px_1()
                                .text_size(px(10.))
                                .child(badge.clone())
                        })),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_sm()
                        .line_clamp(2)
                        .child(item.title.clone()),
                )
        });
        let picker = (work.seasons.len() > 1).then(|| {
            let current = work.id;
            let choices: Vec<_> = work
                .seasons
                .iter()
                .map(|choice| (choice.id, choice.title.clone()))
                .collect();
            let view = cx.weak_entity();
            let label = format!("{}（共 {} 季）", work.title, choices.len());
            ui::chip("season-picker", "", false, palette)
                .w_full()
                .accessibility_label(label.clone())
                .child(div().min_w_0().flex_1().truncate().child(label))
                .child(Icon::new(IconName::ChevronDown).size(px(14.)))
                .dropdown_menu(move |mut menu, _, _| {
                    for (id, title) in &choices {
                        let id = *id;
                        let view = view.clone();
                        menu = menu.item(
                            PopupMenuItem::new(title.clone())
                                .checked(current == id)
                                .on_click(move |_, _, cx| {
                                    if current != id {
                                        let _ = view.update(cx, |_, cx| {
                                            cx.emit(SeasonEvent::Open(SeasonLink::Season(id)));
                                        });
                                    }
                                }),
                        );
                    }
                    menu.max_h(px(360.)).scrollable(true)
                })
        });
        Some(
            div()
                .w_full()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .gap_1()
                .when(layout.in_player_sidebar(), |list| list.flex_1())
                .children(picker)
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_1()
                        .pb_1()
                        .border_b_1()
                        .border_color(rgb(palette.border))
                        .child(div().flex().flex_1().min_w_0().flex_wrap().children(
                            work.sections.iter().enumerate().map(|(index, section)| {
                                ui::chip(
                                    ("season-group", index),
                                    &section.title,
                                    group == index,
                                    palette,
                                )
                                .on_click(cx.listener(
                                    move |view, _, _, cx| {
                                        if let Some(season) = &mut view.season {
                                            season.shown_section = index;
                                            season.scroll.set_offset(Default::default());
                                            cx.notify();
                                        }
                                    },
                                ))
                            }),
                        ))
                        .child(
                            ui::chip(
                                "season-order",
                                if reverse { "倒序" } else { "正序" },
                                false,
                                palette,
                            )
                            .flex_none()
                            .child(
                                Icon::empty()
                                    .path(if reverse {
                                        "iconoir/sort-descending.svg"
                                    } else {
                                        "iconoir/sort-ascending.svg"
                                    })
                                    .size(px(14.)),
                            )
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    if let Some(season) = &mut view.season {
                                        season.queue.set_order(order);
                                        season.scroll.set_offset(Default::default());
                                        view.sync_media_episode_neighbors();
                                        cx.notify();
                                    }
                                },
                            )),
                        ),
                )
                .child(
                    layout.scroll(
                        div()
                            .id("season-episode-list")
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(rows),
                        &season.scroll,
                    ),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::{links::Bvid, pgc::EpisodeSection};

    #[test]
    fn season_playback_requires_an_available_selection() {
        for (selected, available) in [
            (Some((0, 0)), true),
            (None, false),
            (Some((1, 0)), false),
            (Some((0, 1)), false),
        ] {
            let work = Season {
                id: NonZeroU64::MIN,
                kind: SeasonKind::Anime,
                media_id: None,
                title: "Season".into(),
                subtitle: None,
                description: String::new(),
                cover: None,
                areas: Vec::new(),
                styles: Vec::new(),
                rating: None,
                stats: Default::default(),
                update: None,
                published: None,
                seasons: Vec::new(),
                sections: vec![EpisodeSection {
                    title: "Episodes".into(),
                    episodes: vec![SeasonEpisode {
                        id: NonZeroU64::MIN,
                        title: "Episode".into(),
                        cover: None,
                        badge: None,
                        restriction: None,
                        preview: None,
                        aid: None,
                        bvid: Some(Bvid::from_aid(NonZeroU64::MIN).unwrap()),
                        cid: None,
                        duration_ms: 0,
                    }],
                }],
                selected,
                resume: None,
                owner: None,
            };
            assert_eq!(
                SeasonPlayback::new(work).is_some(),
                available,
                "{selected:?}"
            );
        }
    }
}
