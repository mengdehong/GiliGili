use super::*;

impl Details {
    pub(super) fn timeline(self, drawer: bool) -> View {
        self.player.browse_danmaku();
        let can_pull = computed(move || self.player.can_refresh_danmaku());
        view()
            .flex_1()
            .min_h_0()
            .test_id("detail-timeline")
            .child(dynamic(move || self.timeline_list(drawer, can_pull.get())))
    }

    fn timeline_list(self, drawer: bool, can_pull: bool) -> View {
        let ctx = self.shell.ui_ctx;
        let scale = TypeScale::for_distance(ctx.get_untracked().distance);
        let tab = FullscreenDrawerTab::Danmaku;
        let rows = move || self.player.danmaku_rows();
        let pull = animated_value(0.);
        let refreshing = move || self.player.refreshing_danmaku();
        let timeline = list(
            move || rows().len(),
            move |at| {
                let focused = move || {
                    if drawer {
                        self.drawer_row(tab).get() == at.index()
                    } else {
                        self.focus.get() == Focus::Row(at.index())
                    }
                };
                let item = view()
                    .bind_test_id(move || format!("danmaku-row-{}", at.index()))
                    .role(AccessibilityRole::Button)
                    .min_h(px(if self.shell.tv { 48. } else { 40. }))
                    .px(px(6.))
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .hover(|s| s.bg(tokens::HOVER))
                    .on_press(move || {
                        self.shell.note_touch_input();
                        if drawer {
                            self.choose_drawer(tab, at.index());
                        } else {
                            self.choose_in(Tab::Danmaku, at.index());
                        }
                    })
                    .child(label(
                        move || {
                            rows()
                                .get(at.index())
                                .map_or_else(String::new, |row| clock(row.time_ms / 1000))
                        },
                        scale.meta,
                        tokens::MUTED,
                    ))
                    .child(
                        text(move || {
                            rows()
                                .get(at.index())
                                .map_or_else(String::new, |row| row.text.clone())
                        })
                        .flex_1()
                        .number_of_lines(2)
                        .text_color(tokens::INK)
                        .text_size(px(scale.body)),
                    );
                let item = if let Some(panel) = self.workspace.actions().filter(|_| !self.shell.tv)
                {
                    let more = move || panel.row_menu(self, at.index());
                    item.on_long_press(more)
                        .child(when(
                            move || rows().get(at.index()).is_some_and(|row| row.own),
                            move || {
                                kit::controls::button(
                                    ctx,
                                    None,
                                    "撤回",
                                    kit::controls::ButtonVariant::Ghost,
                                    || false,
                                    || false,
                                    || true,
                                    move || panel.request_recall(self, at.index()),
                                )
                                .bind_test_id(move || format!("danmaku-recall-{}", at.index()))
                            },
                        ))
                        .child(
                            icon_button(ctx, MORE_HORIZ, "弹幕操作", || false, || false, more)
                                .bind_test_id(move || format!("danmaku-more-{}", at.index())),
                        )
                } else {
                    item
                };
                focus_ring_only(item, ctx, focused, tokens::radius::SM)
            },
        )
        .flex_1()
        .test_id("danmaku-list")
        .estimated_item_size(px(44.))
        .on_scroll(move |event: &ScrollEvent| {
            self.player.hold_danmaku_rows(event.offset.y.0 > 0.);
        });
        let timeline = if drawer {
            self.drawer_list(tab, timeline)
        } else {
            timeline
                .element_ref(&self.panel)
                .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
        };
        let timeline = timeline
            .when(can_pull, |list| {
                list.refreshing(refreshing)
                    .pull_value(&pull)
                    .refresh_indicator(Some(px(ui_nsh_widgets::status::pull_refresh_height())))
                    .on_refresh(move || self.player.refresh_danmaku())
            })
            .header(when(
                move || rows().is_empty(),
                move || {
                    dynamic(move || {
                        let message = if self.player.danmaku_unavailable() {
                            "当前视频暂不支持弹幕"
                        } else if !self.player.danmaku_enabled() {
                            "弹幕已关闭"
                        } else if self.player.danmaku_loading() {
                            return Notice::Loading.inline(ctx, "正在加载弹幕…");
                        } else {
                            "当前时段暂无弹幕"
                        };
                        Notice::Empty.inline(ctx, message)
                    })
                },
            ));
        view().relative().flex_1().min_h_0().child(timeline).child(
            can_pull.then(|| ui_nsh_widgets::status::pull_refresh_indicator(pull, refreshing)),
        )
    }
}
