use super::*;
use crate::{
    kit::{
        controls::{icon_button, switch_indicator, switch_state},
        focus::{focus_chrome, shows_focus},
        sheet::SheetPresentation,
    },
    tokens::{self, TypeScale},
};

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
        };

        let header = view()
            .flex_row()
            .items_center()
            .gap(px(tokens::space::SM))
            .min_h(move || px(if ctx.get().is_tv() { 76. } else { 68. }))
            .px(px(tokens::space::MD))
            .border_b_1()
            .border_color(tokens::hairline())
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
                            .text_color(rgb(tokens::INK))
                            .font_weight(FontWeight::SEMIBOLD)
                            .number_of_lines(1),
                    )
                    .child(
                        text(hint)
                            .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                            .text_color(rgb(tokens::MUTED))
                            .number_of_lines(1),
                    ),
            );

        let panel_view = view()
            .flex_col()
            .bg(rgb(tokens::CHROME))
            .overflow_hidden()
            .w(move || {
                let p = ctx.get();
                match SheetPresentation::from_context(p) {
                    SheetPresentation::BottomSheet => px(p.viewport.width.0),
                    SheetPresentation::RightDrawer => {
                        let pad = p.overscan_padding();
                        let max_w = (p.viewport.width.0 - pad.left).max(280.);
                        px((p.sheet_drawer_width() + 40. + pad.right).min(max_w))
                    }
                }
            })
            .h(move || {
                let p = ctx.get();
                match SheetPresentation::from_context(p) {
                    SheetPresentation::BottomSheet => {
                        let row_h = p.sheet_row_height();
                        let max_h = (p.viewport.height.0 * p.sheet_max_height_ratio()).max(220.);
                        let wanted =
                            row_h * count().clamp(1, 9) as f32 + 96. + p.overscan_padding().bottom;
                        px(wanted.min(max_h))
                    }
                    SheetPresentation::RightDrawer => px(p.viewport.height.0),
                }
            })
            .rounded_t(move || {
                px(match SheetPresentation::from_context(ctx.get()) {
                    SheetPresentation::BottomSheet => tokens::radius::SHEET,
                    SheetPresentation::RightDrawer => 0.,
                })
            })
            .rounded_l(move || {
                px(match SheetPresentation::from_context(ctx.get()) {
                    SheetPresentation::BottomSheet => 0.,
                    SheetPresentation::RightDrawer => tokens::radius::XL,
                })
            })
            .pt(move || {
                let p = ctx.get();
                match SheetPresentation::from_context(p) {
                    SheetPresentation::BottomSheet => px(tokens::space::SM),
                    SheetPresentation::RightDrawer => px(p.overscan_padding().top),
                }
            })
            .pb(move || px(ctx.get().overscan_padding().bottom))
            .pr(move || {
                let p = ctx.get();
                match SheetPresentation::from_context(p) {
                    SheetPresentation::BottomSheet => px(p.safe_area.right),
                    SheetPresentation::RightDrawer => px(p.overscan_padding().right),
                }
            })
            .pl(move || {
                let p = ctx.get();
                match SheetPresentation::from_context(p) {
                    SheetPresentation::BottomSheet => px(p.safe_area.left),
                    SheetPresentation::RightDrawer => px(0.),
                }
            })
            .child(header)
            .child(
                list(count, move |at| self.order_row(group, at))
                    .element_ref(&panel.list)
                    .flex_1()
                    .content_padding_x(px(tokens::space::SM))
                    .content_padding_y(px(tokens::space::SM))
                    .estimated_item_size(move || px(ctx.get().sheet_row_height()))
                    .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input()),
            );

        view()
            .test_id("navigation-order")
            .absolute()
            .inset_0()
            .bg(rgb(tokens::player::SCRIM).opacity(tokens::player::BACKDROP_ALPHA))
            .justify_end()
            .items_end()
            .child(view().absolute().inset_0().on_press(back))
            .child(panel_view)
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
                    .hover(|v| v.bg(rgb(tokens::HOVER)));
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
                                .text_color(rgb(tokens::ACCENT))
                                .number_of_lines(1),
                        ),
                }
            }));
        focus_chrome(row, ctx, focused, || false, tokens::radius::MD)
    }

    fn order_entry(self, group: Group, index: usize, entry: Entry, button: View) -> View {
        let ctx = self.shell.ui_ctx;
        let visible = entry.visible;
        let name = entry.item.label();
        let detail = entry.detail();
        let id = entry.item.id();
        let enabled = move || entry.can_toggle && !self.busy.get();
        let focused = move || self.shell.keys.get() && self.navigation.focus.get() == index;
        let title = button
            .flex_row()
            .items_center()
            .gap(px(tokens::space::SM))
            .role(AccessibilityRole::Switch)
            .label(if detail.is_empty() {
                name.to_owned()
            } else {
                format!("{name}，{detail}")
            })
            .test_id(&id)
            .disabled(move || !enabled())
            .accessibility_state(move || {
                switch_state(visible, shows_focus(ctx.get(), focused()), enabled())
            })
            .child(
                text(name)
                    .flex_1()
                    .min_w_0()
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body))
                    .text_color(rgb(if visible { tokens::INK } else { tokens::MUTED }))
                    .number_of_lines(1),
            )
            .children((!detail.is_empty()).then(|| {
                text(detail)
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                    .text_color(rgb(if entry.startup {
                        tokens::ACCENT
                    } else {
                        tokens::MUTED
                    }))
                    .number_of_lines(1)
            }))
            .child(
                switch_indicator(ctx, move || visible)
                    .opacity(move || if enabled() { 1. } else { 0.45_f32 }),
            );
        let is_remote = ctx.get_untracked().is_remote();
        view()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex_row()
            .items_center()
            .child(title)
            .when(!is_remote, |v| {
                let move_button = |up: bool, enabled: bool| {
                    if !enabled {
                        return view().w(px(42.));
                    }
                    let (delta, glyph, caption, suffix) = if up {
                        (-1, MOVE_UP, "上移", "up")
                    } else {
                        (1, MOVE_DOWN, "下移", "down")
                    };
                    icon_button(
                        ctx,
                        glyph,
                        caption,
                        || false,
                        || false,
                        move || {
                            self.shell.note_touch_input();
                            self.edit_navigation(group, index, delta);
                        },
                    )
                    .label(format!("{caption}{name}"))
                    .test_id(&format!("{id}-{suffix}"))
                };
                v.child(move_button(true, index > 0)).child(move_button(
                    false,
                    index + 1 < self.navigation.rows.with(Vec::len),
                ))
            })
    }
}
