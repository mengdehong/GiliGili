use media_core::playlist::{EndBehavior, Order, Playlist};
use std::{num::NonZeroU64, time::Duration};

use app_core::{
    accounts::Purpose,
    links::VideoLink,
    messages::{ShareCard, ShareSource},
    pgc::{FollowStatus, PlaybackEpisode, Season, SeasonEpisode, SeasonKind, SeasonLink},
};
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, ObjectFit, ScrollHandle, Task, Window, div, prelude::*,
    px, rgb,
};

use crate::{
    ShareMessage,
    account_view::AccountChanges,
    ui::{self, Load},
};

use super::{
    DetailView, ReadyVideo, VideoIdentity, VideoTools,
    episodes::{SidebarRow, playback_positions},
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

pub(super) struct SeasonPlayback {
    pub(super) work: Season,
    pub(super) section: usize,
    pub(super) shown_section: usize,
    pub(super) queue: Playlist<usize>,
    pub(super) scroll: ScrollHandle,
    follow: Follow,
    info_expanded: bool,
}

#[derive(Default)]
struct Follow {
    revision: Option<u64>,
    status: Option<Load<FollowStatus>>,
    pending: Option<Task<()>>,
    notice: Option<String>,
}

impl SeasonPlayback {
    pub(super) fn new(work: Season) -> Option<(Self, VideoLink)> {
        let (section, index) = work.selected?;
        let link = work.sections[section].episodes[index].video_link()?;
        let queue = Self::queue(&work, section, index, Order::Forward)?;
        Some((
            Self {
                work,
                section,
                shown_section: section,
                queue,
                scroll: ScrollHandle::new(),
                follow: Follow::default(),
                info_expanded: false,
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
        self.detail = Load::Ready(ReadyVideo::new(detail, link, cx));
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
        let mut link = self
            .season
            .as_ref()
            .and_then(|season| season.episode().video_link())
            .expect("queued episode has a video ID");
        link.start = start;
        self.timer.update(cx, |timer, cx| timer.cancel_waiting(cx));
        self.stop(Some(window), cx);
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

    pub(super) fn season_header(&self) -> Option<Div> {
        let season = self.season.as_ref()?;
        let work = &season.work;
        let episode = season.episode();
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(ui::player::title(work.title.clone()))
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
                ),
        )
    }

    pub(super) fn season_info(&self, cx: &Context<Self>) -> Option<Div> {
        let season = self.season.as_ref()?;
        let work = &season.work;
        let follow_label = match work.kind {
            SeasonKind::Anime => "追番",
            SeasonKind::Film => "追剧",
            SeasonKind::Course => "课堂",
        };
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
        let follow =
            match &season.follow.status {
                None => ui::button("season-sign-in", follow_label, true)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SeasonEvent::SignIn)))
                    .into_any_element(),
                Some(Load::Loading) => caption("正在查询追更状态…".into()).into_any_element(),
                Some(Load::Failed(error)) => div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(caption(error.to_string()))
                    .child(ui::button("season-follow-retry", "重试", false).on_click(
                        cx.listener(|view, _, _, cx| view.refresh_season_follow(true, cx)),
                    ))
                    .into_any_element(),
                Some(Load::Ready(status)) => {
                    let following = *status != FollowStatus::Unfollowed;
                    let pending = season.follow.pending.is_some();
                    let (next, label) = if following {
                        (
                            FollowStatus::Unfollowed,
                            if work.kind == SeasonKind::Anime {
                                "取消追番"
                            } else {
                                "取消追剧"
                            },
                        )
                    } else {
                        (FollowStatus::Watching, follow_label)
                    };
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            ui::button("season-follow-action", label, !following)
                                .when(pending, |button| button.opacity(0.5).tab_stop(false))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.set_season_follow(next, cx)
                                })),
                        )
                        .when(following, |row| {
                            row.children(FollowStatus::FOLLOWING.map(|next| {
                                ui::button(next.label(), next.label(), *status == next)
                                    .when(pending, |button| button.opacity(0.5).tab_stop(false))
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.set_season_follow(next, cx)
                                    }))
                            }))
                        })
                        .into_any_element()
                }
            };
        let share = cx.listener(|view, _, window, cx| {
            let Some(season) = &view.season else { return };
            let work = &season.work;
            let episode = season.episode();
            let card = ShareCard {
                title: format!("{} · {}", work.title, episode.title),
                description: work.description.clone(),
                cover: episode.cover.clone().or_else(|| work.cover.clone()),
                url: SeasonLink::Episode(episode.id).address(),
                source: ShareSource::Season(episode.id),
            };
            window.dispatch_action(Box::new(ShareMessage(card)), cx);
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .when(!season.is_course(), |actions| {
                            actions
                                .child(follow)
                                .children(work.media_id.map(|media| {
                                    let title = work.title.clone();
                                    ui::button("season-reviews", "作品评价", false).on_click(
                                        cx.listener(move |_, _, _, cx| {
                                            cx.emit(SeasonEvent::Reviews {
                                                media,
                                                title: title.clone(),
                                            })
                                        }),
                                    )
                                }))
                                .child(
                                    ui::button("share-season-message", "分享至站内私信", false)
                                        .on_click(share),
                                )
                        })
                        .child(
                            ui::button(
                                "season-info",
                                if season.info_expanded {
                                    "收起简介"
                                } else {
                                    "作品简介"
                                },
                                season.info_expanded,
                            )
                            .aria_expanded(season.info_expanded)
                            .on_click(cx.listener(|view, _, _, cx| {
                                if let Some(season) = &mut view.season {
                                    season.info_expanded = !season.info_expanded;
                                    cx.notify();
                                }
                            })),
                        ),
                )
                .children(season.follow.notice.clone().map(caption))
                .when(season.info_expanded, |info| {
                    info.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .rounded_md()
                            .bg(rgb(self.palette.surface))
                            .p_3()
                            .children(
                                work.subtitle
                                    .as_ref()
                                    .filter(|title| {
                                        !metadata.iter().flatten().any(|text| text == *title)
                                    })
                                    .map(|title| caption(title.clone())),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_x_3()
                                    .gap_y_1()
                                    .children(metadata.into_iter().flatten().map(caption)),
                            )
                            .child(self.description(&work.description, cx)),
                    )
                }),
        )
    }

    pub(super) fn season_episodes(
        &self,
        height: Option<f32>,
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
        let rows = playback_positions(section.episodes.len(), season.queue.order()).map(|index| {
            let item = &section.episodes[index];
            let selected =
                season.section == season.shown_section && *season.queue.current() == index;
            let group = season.shown_section;
            let enabled = item.bvid.is_some();
            let palette = self.palette;
            div()
                .id(("season-episode", index))
                .flex()
                .items_center()
                .gap_2()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(rgb(
                    if selected
                        || keyboard_row
                            == Some(&SidebarRow::Season {
                                section: group,
                                index,
                            })
                    {
                        palette.accent
                    } else {
                        palette.border
                    },
                ))
                .bg(rgb(if selected {
                    palette.hover
                } else {
                    palette.surface
                }))
                .when(enabled, |row| {
                    row.cursor_pointer()
                        .focusable()
                        .tab_stop(true)
                        .hover(move |style| style.bg(rgb(palette.hover)))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.pick_season_episode(group, index, window, cx)
                        }))
                })
                .when(!enabled, |row| row.opacity(0.6))
                .when(height.is_some(), |row| {
                    row.child(
                        div()
                            .w(px(72.))
                            .h(px(42.))
                            .flex_none()
                            .rounded_sm()
                            .overflow_hidden()
                            .child(ui::cover(item.cover.as_ref(), ObjectFit::Cover)),
                    )
                })
                .child(div().min_w_0().flex_1().text_sm().child(item.title.clone()))
                .children(item.badge.as_ref().map(|badge| {
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(rgb(palette.accent))
                        .child(badge.clone())
                }))
        });
        let options = div()
            .flex()
            .flex_col()
            .gap_2()
            .when(work.seasons.len() > 1, |column| {
                column.child(div().flex().flex_wrap().gap_1().children(
                    work.seasons.iter().enumerate().map(|(index, choice)| {
                        let id = choice.id;
                        ui::button(("season-choice", index), &choice.title, work.id == id).on_click(
                            cx.listener(move |view, _, _, cx| {
                                if view
                                    .season
                                    .as_ref()
                                    .is_some_and(|season| season.work.id != id)
                                {
                                    cx.emit(SeasonEvent::Open(SeasonLink::Season(id)));
                                }
                            }),
                        )
                    }),
                ))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .children(work.sections.iter().enumerate().map(|(index, section)| {
                        ui::button(
                            ("season-group", index),
                            &section.title,
                            season.shown_section == index,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Some(season) = &mut view.season {
                                season.shown_section = index;
                                season.scroll.set_offset(Default::default());
                                cx.notify();
                            }
                        }))
                    }))
                    .child(
                        ui::button("season-order", if reverse { "倒序" } else { "正序" }, false)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                if let Some(season) = &mut view.season {
                                    season.queue.set_order(order);
                                    season.scroll.set_offset(Default::default());
                                    cx.notify();
                                }
                            })),
                    ),
            );
        Some(
            div()
                .w_full()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded_lg()
                .bg(rgb(self.palette.surface))
                .border_1()
                .border_color(rgb(self.palette.border))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(if season.is_course() {
                            "课程目录"
                        } else {
                            "分集"
                        }),
                )
                .child(options)
                .child(
                    div()
                        .id("season-episode-list")
                        .flex()
                        .flex_col()
                        .gap_1()
                        .when_some(height, |list, height| {
                            ui::nested_vertical_scroll(list)
                                .max_h(px(height))
                                .track_scroll(&season.scroll)
                        })
                        .children(rows),
                )
                .into_any_element(),
        )
    }

    pub(super) fn preview_notice(&self) -> Option<&str> {
        self.season
            .as_ref()
            .and_then(|season| season.episode().preview.as_deref())
            .or_else(|| {
                self.media
                    .is_preview()
                    .then_some("该视频为专属视频，仅提供试看。")
            })
    }
}
