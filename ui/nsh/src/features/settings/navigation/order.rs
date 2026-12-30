use super::*;
use crate::{
    kit::{
        controls::icon_button,
        focus::{focus_chrome, shows_focus},
        sheet::ListSheetMetrics,
    },
    tokens::{self, TypeScale},
};
use ui_nsh_widgets::sheet::{sheet_backdrop, sheet_surface};

impl Editor {
    pub(super) fn order_view(self, group: Group) -> View {
        let ctx = self.shell.ui_ctx;
        let panel = self.navigation;
        let count = move || panel.rows.with(Vec::len) + 1;
        let back = move || {
            self.shell.note_touch_input();
            self.navigation_back();
        };
        let hint = move || match (ctx.get().is_remote(), group) {
            (true, _) => "左右键移位，确认键切换显示",
            (false, Group::Tabs) => "至少保留一个栏目",
            (false, Group::Rail) => "首页固定在顶部，设置和我的固定在底部",
            (false, Group::PhoneBar) => "首页固定在最左，我的固定在最右，共 3–5 项",
        };

        let header = view()
            .flex_row()
            .items_center()
            .gap(px(tokens::space::SM))
            .min_h(move || px(if ctx.get().is_tv() { 76. } else { 68. }))
            .px(px(tokens::space::MD))
            .border_b_1()
            .border_color(tokens::hairline)
            .child(icon_button(ctx, BACK, "返回", || false, || false, back))
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        text(group.title())
                            .text_size(move || {
                                px(TypeScale::for_distance(ctx.get().distance).section)
                            })
                            .text_color(tokens::INK)
                            .font_weight(FontWeight::SEMIBOLD)
                            .number_of_lines(1),
                    )
                    .child(
                        text(hint)
                            .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                            .text_color(tokens::MUTED)
                            .number_of_lines(1),
                    ),
            );

        let layout = ListSheetMetrics {
            max_rows: 9,
            header: 68. + 2. * tokens::space::SM,
            min_height: 220.,
            extra_width: 40.,
            min_width: 280.,
        }
        .layout(ctx, count);
        crate::kit::back::sheet(ctx, layout, |surface| {
            let panel_view = sheet_surface(surface, layout, tokens::radius::XL)
                .bg(tokens::CHROME)
                .child(header)
                .child(
                    list(count, move |at| self.order_row(group, at))
                        .element_ref(&panel.list)
                        .flex_1()
                        .content_padding_x(px(tokens::space::SM))
                        .content_padding_y(px(tokens::space::SM))
                        .estimated_item_size(move || px(ctx.get().sheet_row_height()))
                        .on_scroll_drag_start(move |_: &Point<Points>| {
                            self.shell.note_touch_input()
                        }),
                );

            sheet_backdrop("navigation-order", layout, back, panel_view)
        })
    }

    fn order_row(self, group: Group, at: Position) -> View {
        let ctx = self.shell.ui_ctx;
        let panel = self.navigation;
        let focused = move || self.shell.keys.get() && panel.focus.get() == at.index();
        let row = view()
            .flex_row()
            .items_center()
            .px(px(tokens::space::SM))
            .h(move || px(ctx.get().sheet_row_height()))
            .child(dynamic(move || {
                let index = at.index();
                let toggle = move || {
                    self.shell.note_touch_input();
                    self.edit_navigation(group, index, 0);
                };
                let button = view()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .on_press(toggle)
                    .hover(|v| v.bg(tokens::HOVER));
                match list_item(panel.rows, at) {
                    Some(entry) => self.order_entry(group, index, entry, button),
                    None => button
                        .role(AccessibilityRole::Button)
                        .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
                        .justify_center()
                        .label("恢复默认")
                        .test_id("nav-reset")
                        .child(
                            text("恢复默认")
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).label)
                                })
                                .text_color(tokens::ACCENT)
                                .number_of_lines(1),
                        ),
                }
            }));
        focus_chrome(row, ctx, focused, || false, tokens::radius::MD)
    }

    fn order_entry(self, group: Group, index: usize, entry: Entry, button: View) -> View {
        let ctx = self.shell.ui_ctx;
        let visible = entry.visible;
        let name = entry.item.label(group);
        let detail = entry.detail();
        let id = entry.item.id();
        let enabled = move || entry.can_toggle && !self.busy.get();
        let focused = move || self.shell.keys.get() && self.navigation.focus.get() == index;
        settings::order_entry(
            ctx,
            button,
            settings::OrderEntry {
                visible,
                name,
                detail,
                id,
                startup: entry.startup,
                index,
                len: self.navigation.rows.with(Vec::len),
                remote: ctx.get_untracked().is_remote(),
            },
            enabled,
            focused,
            move |delta| {
                self.shell.note_touch_input();
                self.edit_navigation(group, index, delta);
            },
        )
    }
}
