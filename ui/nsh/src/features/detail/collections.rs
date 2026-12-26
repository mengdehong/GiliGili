//! Collections contain uploads with their own details and history. Seasons
//! change the current work. Each uses the same card focus and virtual list.
use mobile_client::playlist::{LIMIT, Queue};

use super::*;

pub(super) fn watch_title(
    history: &app_core::list::EpisodeHistory,
    index: usize,
    title: String,
) -> String {
    match history.status(index) {
        Some(app_core::list::Progress::Completed) => format!("已看完 · {title}"),
        Some(app_core::list::Progress::Elapsed(time)) if !time.is_zero() => {
            let prefix = if history.latest() == Some(index) {
                "上次看到"
            } else {
                "看到"
            };
            format!("{prefix} {} · {title}", clock(time.as_secs()))
        }
        _ => title,
    }
}

impl Details {
    pub(super) fn collection_row(self, index: usize) {
        let data = self.data.get();
        let Some(collection) = &data.video.collection else {
            return;
        };
        if index == 0 {
            if let Some(queue) =
                Queue::collection(collection, data.collection_history.continuation())
            {
                self.play_collection(queue);
            }
            return;
        }
        if let Some(episode) = collection.episodes.get(index - 1) {
            if data.collection_index(self.player.part.get_untracked()) == Some(index - 1) {
                self.focus.set(Focus::Player);
                self.player.key("play");
            } else {
                let mut link = episode.playback_link(false);
                if let Some(app_core::list::Progress::Elapsed(time)) =
                    data.collection_history.status(index - 1)
                {
                    link.start.get_or_insert(time);
                }
                self.follow(Target::Online(link), index);
            }
        }
    }

    pub(super) fn collection_style(self) -> impl IntoElement {
        dynamic(move || {
            let plain = self.nav.plain_collection.get();
            crate::kit::controls::sized_icon_button(
                self.shell.ui_ctx,
                if plain { MEDIA_IMAGE } else { LIST },
                if plain {
                    "切换为图文列表"
                } else {
                    "切换为纯文字列表"
                },
                32.,
                || false,
                move || plain,
                move || {
                    self.nav.plain_collection.set(!plain);
                    if let Some(index) = self.active_row(Tab::Collection) {
                        spawn(async move {
                            next_frame().await;
                            self.panel.scroll_to_index(
                                index as u32,
                                Percentage(0.5),
                                px(0.),
                                false,
                            );
                        });
                    }
                },
            )
            .test_id("collection-style")
        })
    }

    pub(super) fn collection_list(self) -> impl IntoElement {
        let selected = computed(move || self.data.get().collection_index(self.player.part.get()));
        let data = self.data.get();
        let tv = self.shell.tv;
        let large = self.shell.family == UiFamily::LargeScreen;
        let plain = self.nav.plain_collection.get();
        let height = if plain {
            PART_HEIGHT
        } else if large {
            if tv { 62. } else { 50. }
        } else {
            78.
        };
        let collection = data.video.collection.as_ref();
        let title = collection.map_or_else(String::new, |c| c.title.clone());
        let count = collection.map_or(0, |c| c.episodes.len());
        let action = if data.collection_history.latest().is_some() {
            data.collection_history.continuation().label()
        } else if count > LIMIT {
            format!("连播前 {LIMIT} 个视频")
        } else if large {
            "连播".to_owned()
        } else {
            format!("顺序连播  ·  {count} 个视频")
        };
        list(count + 1, move |at| {
            let episode = move || {
                let index = at.index().checked_sub(1)?;
                let data = self.data.get();
                let mut item = data.video.collection.as_ref()?.episodes.get(index)?.clone();
                item.title = watch_title(&data.collection_history, index, item.title);
                Some(item)
            };
            let active = move || at.index() > 0 && selected.get() == at.index().checked_sub(1);
            let title = title.clone();
            let action = action.clone();
            self.row(at)
                .role(AccessibilityRole::Button)
                .accessibility_state(move || selection(active()))
                .h(move || {
                    px(if large && at.index() == 0 {
                        if tv { 44. } else { 38. }
                    } else {
                        height
                    })
                })
                .flex_row()
                .items_center()
                .gap(px(10.))
                .bg(move || {
                    if active() {
                        ACTIVE.rgba()
                    } else {
                        transparent()
                    }
                })
                .child(
                    when(
                        move || at.index() == 0,
                        move || {
                            if large {
                                return view()
                                    .flex_1()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.))
                                    .test_id("play-collection")
                                    .child(
                                        label(title.clone(), if tv { 16. } else { 13. }, PRIMARY)
                                            .flex_1(),
                                    )
                                    .child(label(
                                        action.clone(),
                                        if tv { 16. } else { 13. },
                                        ACCENT,
                                    ));
                            }
                            view()
                                .flex_1()
                                .flex_row()
                                .items_center()
                                .gap(px(10.))
                                .test_id("play-collection")
                                .child(icon(PLAY, 24., || ACCENT.rgba()))
                                .child(
                                    view()
                                        .flex_1()
                                        .gap(px(5.))
                                        .child(label(
                                            title.clone(),
                                            if tv { 17. } else { 15. },
                                            PRIMARY,
                                        ))
                                        .child(label(
                                            action.clone(),
                                            if tv { 16. } else { 14. },
                                            ACCENT,
                                        )),
                                )
                        },
                    )
                    .otherwise(move || {
                        if plain {
                            return view()
                                .flex_1()
                                .bind_test_id(move || format!("collection-text-{}", at.index()))
                                .child(dynamic(move || {
                                    let v = episode()?;
                                    Some(
                                        widgets::Episode {
                                            number: format!("{:02}", at.index()),
                                            title: v.title,
                                            duration: v.duration.map(|d| clock(d.as_secs())),
                                            selected: active(),
                                            ..Default::default()
                                        }
                                        .render(),
                                    )
                                }));
                        }
                        if large {
                            let cover = VideoCover::new(self.shell.ui_ctx, move || {
                                episode().map_or_else(Default::default, |v| kit::media::Video {
                                    title: v.title,
                                    cover: catalog::thumbnail(v.cover.as_deref(), 224),
                                    duration: v.duration,
                                    ..Default::default()
                                })
                            });
                            return cover.playlist_entry(active);
                        }
                        view()
                            .flex_1()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                image(move || {
                                    ImageSrc::from(
                                        episode()
                                            .and_then(|v| {
                                                catalog::cover_url(v.cover.as_deref(), 320, false)
                                            })
                                            .unwrap_or_default(),
                                    )
                                })
                                .w(px(if tv { 108. } else { 96. }))
                                .aspect_ratio(16. / 9.)
                                .bg(RAISED)
                                .rounded(px(4.)),
                            )
                            .child(
                                view()
                                    .flex_1()
                                    .gap(px(4.))
                                    .child(
                                        text(move || {
                                            episode().map_or_else(String::new, |v| v.title)
                                        })
                                        .text_size(px(if tv { 17. } else { 14. }))
                                        .text_color(move || {
                                            (if active() { ACCENT } else { PRIMARY }).rgba()
                                        })
                                        .number_of_lines(2),
                                    )
                                    .child(label(
                                        move || {
                                            let duration = episode()
                                                .and_then(|v| v.duration)
                                                .map(|d| clock(d.as_secs()))
                                                .unwrap_or_default();
                                            format!("{}    {duration}", at.index())
                                        },
                                        13.,
                                        MUTED,
                                    )),
                            )
                    }),
                )
        })
        .element_ref(&self.panel)
        .on_scroll(move |event: &ScrollEvent| {
            self.scroll.replace(*event);
        })
        .flex_1()
        .initial_scroll_index(
            selected
                .get_untracked()
                .map_or(0, |index| index.saturating_sub(1)),
        )
        .estimated_item_size(px(height))
        .row_gap(px(4.))
        .content_padding(px(8.))
    }

    pub(super) fn seasons(self) -> impl IntoElement {
        let selected = self.data.get().series().and_then(|s| s.active_season());
        let tv = self.shell.tv;
        list(self.count(), move |at| {
            let active = move || selected == Some(at.index());
            self.row(at)
                .role(AccessibilityRole::Button)
                .accessibility_state(move || selection(active()))
                .min_h(px(58.))
                .justify_center()
                .bg(move || {
                    if active() {
                        ACTIVE.rgba()
                    } else {
                        transparent()
                    }
                })
                .child(
                    text(move || {
                        let i = at.index();
                        self.data
                            .get()
                            .series()
                            .and_then(|s| s.info.seasons.get(i))
                            .map(|s| {
                                s.progress_label().map_or_else(
                                    || s.title.clone(),
                                    |progress| format!("{} · {progress}", s.title),
                                )
                            })
                            .unwrap_or_default()
                    })
                    .number_of_lines(2)
                    .text_size(px(if tv { 18. } else { 15. }))
                    .text_color(move || (if active() { ACCENT } else { PRIMARY }).rgba()),
                )
        })
        .element_ref(&self.panel)
        .on_scroll(move |event: &ScrollEvent| {
            self.scroll.replace(*event);
        })
        .flex_1()
        .initial_scroll_index(selected.unwrap_or_default())
        .estimated_item_size(px(58.))
        .content_padding(px(10.))
        .row_gap(px(4.))
    }
}
