use super::*;
use nsh_client::playlist::Move;
use ui_model::playlist::{ORDERS, playback_position};

impl Details {
    pub(super) fn load_queue_history(self) {
        let Some(session) = self.data.get().history else {
            return;
        };
        let Some(entries) = self.nav.playlist.queue.with(|queue| {
            queue
                .as_ref()?
                .list()
                .entries()
                .iter()
                .map(|clip| match clip {
                    nsh_client::playlist::Clip::Online(episode) => Some(episode.clone()),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
        }) else {
            return;
        };
        let sync = self.shell.preferences.with_untracked(|p| p.watch_sync);
        let epoch = self.shell.identity_epoch.get_untracked();
        let task = Task::new();
        effect(move || {
            if self.shell.identity_epoch.get() != epoch {
                task.cancel();
                self.queue_history.set(Default::default());
            }
        });
        self.shell.load(
            task,
            Priority::Background,
            move |app| app.episode_history(&entries, session.identity, sync),
            move |result| {
                if session.recording.is_current()
                    && epoch == self.shell.identity_epoch.get_untracked()
                    && let Ok(history) = result
                {
                    self.queue_history.set(history);
                }
            },
        );
    }

    pub(super) fn observe_order(self) {
        effect(move || {
            let Some(old) = self.player.order_changed.get() else {
                return;
            };
            if self.tab.get_untracked() != Tab::Queue {
                return;
            }
            let Focus::Row(row) = self.focus.get_untracked() else {
                return;
            };
            self.nav.playlist.queue.with(|queue| {
                if let Some(queue) = queue {
                    let list = queue.list();
                    let len = list.entries().len();
                    let source = playback_position(row, len, old);
                    self.focus
                        .set(Focus::Row(playback_position(source, len, list.order())));
                }
            });
        });
    }

    fn queue_header(self, current: usize, count: usize) -> View {
        let tv = self.shell.tv;
        let (order, prev, next) = self
            .nav
            .playlist
            .queue
            .with(|queue| {
                let list = queue.as_ref()?.list();
                let label = ORDERS.iter().find(|(order, _)| *order == list.order())?.1;
                Some((
                    label,
                    list.previous_index().is_some(),
                    list.next_index().is_some(),
                ))
            })
            .unwrap_or_default();
        let size = if tv { 48. } else { 44. };
        view()
            .flex_row()
            .items_center()
            .px(px(14.))
            .gap(px(6.))
            .child(
                view()
                    .test_id("queue-options")
                    .flex_1()
                    .h(px(size))
                    .justify_center()
                    .role(AccessibilityRole::Button)
                    .label("播放模式与顺序")
                    .on_press(move || self.player.end_options())
                    .child(label(
                        format!("{order}   {} / {count}   ›", current + 1),
                        if tv { 17. } else { 14. },
                        ACCENT,
                    )),
            )
            .child((count > 1).then(|| self.locator_button(true)))
            .child(prev.then(|| {
                crate::kit::controls::sized_icon_button(
                    self.shell.ui_ctx,
                    PREV,
                    "上一条",
                    size,
                    || false,
                    || false,
                    move || self.player.step(Move::Previous),
                )
                .test_id("queue-prev")
            }))
            .child(next.then(|| {
                crate::kit::controls::sized_icon_button(
                    self.shell.ui_ctx,
                    NEXT,
                    "下一条",
                    size,
                    || false,
                    || false,
                    move || self.player.step(Move::Next),
                )
                .test_id("queue-next")
            }))
    }

    pub(super) fn queue_list(self) -> View {
        self.player.order_changed.get();
        let tv = self.shell.tv;
        let (current, count) = self.nav.playlist.queue_position().unwrap_or_default();
        spawn(async move {
            next_frame().await;
            let row = match self.focus.get_untracked() {
                Focus::Row(row) if row < count => row,
                _ => current,
            };
            if row > 0 && self.tab.get_untracked() == Tab::Queue {
                self.panel
                    .scroll_to_index(row as u32, Percentage(0.4), px(0.), false);
            }
        });
        view()
            .flex_1()
            .test_id("playback-queue")
            .child(self.queue_header(current, count))
            .child(
                list(count, move |at| {
                    let item = move || {
                        let index = at.index();
                        self.nav.playlist.queue.with(|q| {
                            let list = q.as_ref()?.list();
                            let source =
                                playback_position(index, list.entries().len(), list.order());
                            list.entries().get(source).cloned()
                        })
                    };
                    let selected = move || at.index() == current;
                    let row = widgets::episode_button(
                        self.row(at),
                        move || {
                            item().map_or_else(String::new, |c| {
                                format!("第 {} 条  {}", at.index() + 1, c.title())
                            })
                        },
                        selected,
                    )
                    .bg(move || {
                        if selected() {
                            ACTIVE.rgba()
                        } else {
                            transparent()
                        }
                    });
                    if self.shell.family == UiFamily::LargeScreen {
                        let cover = VideoCover::new(self.shell.ui_ctx, move || {
                            item().map_or_else(Default::default, |v| kit::media::Video {
                                title: v.title().to_owned(),
                                duration: v.duration(),
                                cover: v.cover_url(224),
                                ..Default::default()
                            })
                        });
                        return row
                            .h(px(if tv { 62. } else { 50. }))
                            .justify_center()
                            .child(cover.playlist_entry(selected));
                    }
                    row.h(px(76.)).justify_center().child(dynamic(move || {
                        let v = item()?;
                        Some(
                            widgets::Episode {
                                title: v.title().to_owned(),
                                number: format!(
                                    "{}第 {} 条",
                                    if selected() { "当前  " } else { "" },
                                    at.index() + 1
                                ),
                                cover: v.cover_url(224),
                                artwork: Some([91., 51.]),
                                selected: selected(),
                                lines: 2,
                                duration: v.duration().map(|t| clock(t.as_secs())),
                                ..Default::default()
                            }
                            .render(),
                        )
                    }))
                })
                .element_ref(&self.panel)
                .scrollable(move || !self.modal_open())
                .on_scroll(move |event: &ScrollEvent| {
                    self.scroll.replace(*event);
                })
                .estimated_item_size(px(if tv {
                    62.
                } else if self.shell.family == UiFamily::LargeScreen {
                    50.
                } else {
                    76.
                }))
                .content_padding(px(6.))
                .row_gap(px(4.))
                .flex_1(),
            )
    }
}
