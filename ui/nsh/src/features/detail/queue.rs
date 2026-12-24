use super::*;
use mobile_client::playlist::Move;
use ui_model::playlist::{ORDERS, playback_position};

impl Details {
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
                    let row = self
                        .row(at)
                        .role(AccessibilityRole::Button)
                        .label(move || {
                            item().map_or_else(String::new, |c| {
                                format!("第 {} 条  {}", at.index() + 1, c.title())
                            })
                        })
                        .accessibility_state(move || selection(selected()))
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
                    row.flex_row()
                        .items_center()
                        .gap(px(9.))
                        .h(px(76.))
                        .child(
                            view()
                                .w(px(91.))
                                .aspect_ratio(16. / 9.)
                                .rounded(px(5.))
                                .overflow_hidden()
                                .bg(RAISED)
                                .child(
                                    image(move || {
                                        ImageSrc::from(
                                            item()
                                                .and_then(|v| v.cover_url(224))
                                                .unwrap_or_default(),
                                        )
                                    })
                                    .size_full()
                                    .object_fit(ResizeMode::Cover),
                                ),
                        )
                        .child(
                            view()
                                .flex_1()
                                .gap(px(4.))
                                .child(
                                    text(move || {
                                        item().map_or_else(String::new, |v| v.title().to_owned())
                                    })
                                    .text_size(px(14.))
                                    .text_color(move || {
                                        (if selected() { ACCENT } else { PRIMARY }).rgba()
                                    })
                                    .number_of_lines(2),
                                )
                                .child(label(
                                    move || {
                                        let length = item()
                                            .and_then(|c| c.duration())
                                            .map_or_else(String::new, |v| clock(v.as_secs()));
                                        let tag = if selected() { "当前  " } else { "" };
                                        format!("{tag}第 {} 条   {length}", at.index() + 1)
                                    },
                                    12.,
                                    MUTED,
                                )),
                        )
                })
                .element_ref(&self.panel)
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
