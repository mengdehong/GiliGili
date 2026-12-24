use super::*;
use crate::kit::focus::{focus_chrome, shows_focus};

impl Browser {
    fn phone_tab(
        self,
        id: &str,
        title: &'static str,
        focus: Focus,
        selected: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(focus);
        let base = view()
            .test_id(id)
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .justify_center()
            .role(AccessibilityRole::Tab)
            .label(title)
            .accessibility_state(move || selection(selected() || shows_focus(ctx.get(), focused())))
            .on_press(move || {
                self.shell.note_touch_input();
                press();
            })
            .child(
                text(title)
                    .text_size(move || {
                        px(if ctx.get().safe_width() < 350. {
                            14.
                        } else {
                            16.
                        })
                    })
                    .font_weight(FontWeight::MEDIUM)
                    .number_of_lines(1)
                    .text_color(move || {
                        rgb(if selected() {
                            tokens::ACCENT
                        } else {
                            tokens::INK
                        })
                    }),
            )
            .child(when(selected, || {
                view()
                    .absolute()
                    .bottom(px(2.))
                    .w(px(22.))
                    .h(px(3.))
                    .rounded(px(2.))
                    .bg(rgb(tokens::ACCENT))
                    .pointer_events(PointerEvents::None)
            }));
        focus_chrome(base, ctx, focused, || false, tokens::radius::SM)
    }

    pub(super) fn phone_tabs(self, social: bool) -> View {
        let row = view().flex_1().min_w_0().h_full().flex_row().items_center();
        if social {
            row.children(
                ["全部", "视频", "图文"]
                    .into_iter()
                    .enumerate()
                    .map(move |(i, title)| {
                        self.phone_tab(
                            &format!("social-tab-{i}"),
                            title,
                            Focus::Filter(i),
                            move || self.route.with(social::phone_index) == Some(i),
                            move || social::activate(self, i),
                        )
                    }),
            )
        } else {
            row.children(PHONE_TABS.into_iter().map(move |tab| {
                let id = match tab {
                    Tab::Live => "home-tab-live".into(),
                    Tab::Feed(home) => format!("home-tab-{}", home as usize),
                };
                let tool = navigation::tool(tab);
                self.phone_tab(
                    &id,
                    tab.label(),
                    Focus::Tool(tool),
                    move || self.route.with(Tab::of).map(Tab::primary) == Some(tab),
                    move || self.select_tool(tool),
                )
            }))
        }
    }

    pub(super) fn phone_search(self) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(Focus::Tool(SEARCH_TOOL));
        let button = view()
            .test_id("search-open")
            .size(px(48.))
            .flex_none()
            .items_center()
            .justify_center()
            .role(AccessibilityRole::Button)
            .label("搜索")
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
            .on_press(move || {
                self.shell.note_touch_input();
                self.select_tool(SEARCH_TOOL);
            })
            .child(icon(SEARCH, 20., || rgb(tokens::INK)));
        focus_chrome(button, ctx, focused, || false, tokens::radius::SM)
    }

    pub(super) fn popular_chips(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .test_id("popular-chips")
            .w_full()
            .flex_none()
            .flex_row()
            .pl(move || px(self.left_inset() + tokens::space::SM))
            .pr(move || px(ctx.get().overscan_padding().right + tokens::space::SM))
            .gap(px(6.))
            .children(POPULAR_TABS.into_iter().enumerate().map(move |(i, home)| {
                let title = if home == Home::Popular {
                    "综合热门"
                } else {
                    home.label()
                };
                let selected = move || self.route.with(Browse::tab) == Some(home);
                let focused = move || self.focused(Focus::Popular(i));
                let chip = view()
                    .w_full()
                    .h(px(30.))
                    .items_center()
                    .justify_center()
                    .child(
                        text(title)
                            .text_size(move || {
                                px(if ctx.get().safe_width() < 350. {
                                    12.
                                } else {
                                    13.
                                })
                            })
                            .text_color(move || {
                                rgb(if selected() {
                                    tokens::ACCENT
                                } else {
                                    tokens::MUTED
                                })
                            })
                            .number_of_lines(1),
                    );
                view()
                    .test_id(&format!("popular-chip-{i}"))
                    .flex_1()
                    .min_w_0()
                    .h(px(44.))
                    .justify_center()
                    .role(AccessibilityRole::Tab)
                    .label(title)
                    .accessibility_state(move || {
                        selection(selected() || shows_focus(ctx.get(), focused()))
                    })
                    .on_press(move || {
                        self.shell.note_touch_input();
                        self.home(Tab::Feed(home));
                    })
                    .child(
                        focus_chrome(chip, ctx, focused, selected, tokens::radius::PILL)
                            .bg(move || {
                                if shows_focus(ctx.get(), focused()) {
                                    rgb(tokens::FOCUS_SURFACE)
                                } else if selected() {
                                    tokens::active_fill_rgba()
                                } else {
                                    rgb(tokens::RAISED)
                                }
                            })
                            .pointer_events(PointerEvents::None),
                    )
            }))
    }
}
