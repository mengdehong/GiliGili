use super::*;

impl Details {
    pub(super) fn timeline(self, drawer: bool) -> View {
        self.player.browse_danmaku();
        let ctx = self.shell.ui_ctx;
        let scale = TypeScale::for_distance(ctx.get_untracked().distance);
        let tab = FullscreenDrawerTab::Danmaku;
        let rows = move || self.player.danmaku_rows();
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
                let item = if let Some(panel) = self
                    .workspace
                    .actions()
                    .filter(|_| self.shell.policy_untracked().is_tablet())
                {
                    let more = move || panel.row_menu(self, at.index());
                    item.on_long_press(more).child(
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
        .estimated_item_size(px(44.));
        let timeline = if drawer {
            self.drawer_list(tab, timeline)
        } else {
            timeline
                .element_ref(&self.panel)
                .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
        };
        view()
            .flex_1()
            .min_h_0()
            .test_id("detail-timeline")
            .child(when(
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
            ))
            .child(timeline)
    }
}
