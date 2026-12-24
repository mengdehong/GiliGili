//! Toolbar, side rail, and adaptive bottom bar driven by [`crate::policy::UiContext`].
//!
//! Navigation order shares stable page identities with Settings. TV and Tablet
//! rails display icons + short labels; Portrait Phone caps the bottom bar at 5
//! slots (`4 primary + 更多` Bottom Sheet) so all enabled destinations stay reachable.
use super::*;
use crate::{
    kit::{
        focus::{focus_chrome, shows_focus},
        sheet::{SheetConfig, adaptive_sheet, sheet_key, sheet_row},
        tabs::{ScrollableTabs, TabItem},
    },
    tokens::{self, ControlScale, TypeScale},
};
use mobile_client::preferences::navigation::Navigation;
use ui_model::navigation::NavigationLayout;

#[derive(PartialEq, Eq)]
pub(super) struct Chrome {
    pub(super) start: Home,
    pub(super) layout: NavigationLayout,
    pub(super) primary: Vec<Primary>,
    pub(super) tabs: Vec<Home>,
}

impl Chrome {
    pub(super) fn new(prefs: &Navigation, supported: impl Fn(Primary) -> bool) -> Self {
        let tabs: Vec<_> = prefs.tabs().collect();
        Self {
            start: prefs.home_start,
            layout: prefs.layout,
            primary: prefs.primary().filter(|&item| supported(item)).collect(),
            tabs,
        }
    }

    pub(super) fn uses_bottom(&self, ctx: crate::policy::UiContext) -> bool {
        ctx.uses_bottom_nav(self.layout, self.primary.len())
    }

    pub(super) fn uses_rail(&self, ctx: crate::policy::UiContext) -> bool {
        ctx.uses_side_rail(self.layout, self.primary.len())
    }

    pub(super) fn search_in_rail(&self, ctx: crate::policy::UiContext) -> bool {
        self.uses_rail(ctx) && self.primary.contains(&Primary::Search)
    }

    /// Split enabled destinations into directly visible items and overflow items
    /// placed into `"更多"`.
    ///
    /// On bottom-nav layouts (Phone AND Split-Screen / Medium Tablet), excludes
    /// `Primary::Search` when `!ctx.bottom_nav_includes_search()` so Search lives
    /// once in the top-right header, and caps the bar at 5 slots (`4 direct + 更多`).
    pub(super) fn split_primary(
        &self,
        ctx: crate::policy::UiContext,
        horizontal: bool,
    ) -> (Vec<Primary>, Vec<Primary>) {
        if horizontal {
            let candidates: Vec<Primary> = self
                .primary
                .iter()
                .copied()
                .filter(|&item| ctx.bottom_nav_includes_search() || item != Primary::Search)
                .collect();
            if ctx.bottom_nav_overflows(candidates.len()) {
                let direct = ctx
                    .bottom_nav_direct_slots(candidates.len())
                    .min(candidates.len());
                let (left, right) = candidates.split_at(direct);
                (left.to_vec(), right.to_vec())
            } else {
                (candidates, Vec::new())
            }
        } else {
            (self.primary.clone(), Vec::new())
        }
    }

    /// Group side-rail destinations into Primary Browse (top) and System Utilities
    /// (bottom), preserving user order within each group.
    pub(super) fn side_rail_groups(&self) -> (Vec<Primary>, Vec<Primary>) {
        let mut browse = Vec::new();
        let mut utility = Vec::new();
        for &item in &self.primary {
            if matches!(
                item,
                Primary::Downloads | Primary::Account | Primary::Settings
            ) {
                utility.push(item);
            } else {
                browse.push(item);
            }
        }
        (browse, utility)
    }

    pub(super) fn focus(&self, ctx: crate::policy::UiContext, item: Primary) -> Focus {
        let horizontal = self.uses_bottom(ctx);
        if horizontal && !ctx.bottom_nav_includes_search() && item == Primary::Search {
            return Focus::Tool(SEARCH_TOOL);
        }
        let (direct, overflow) = self.split_primary(ctx, horizontal);
        if direct.contains(&item) {
            Focus::Rail(item)
        } else if overflow.contains(&item) {
            Focus::NavMore
        } else {
            Focus::Rail(Primary::Home)
        }
    }

    pub(super) fn adjacent(
        &self,
        ctx: crate::policy::UiContext,
        current: Focus,
        forward: bool,
    ) -> Focus {
        let horizontal = self.uses_bottom(ctx);
        let slots: Vec<Focus> = if horizontal {
            let (direct, overflow) = self.split_primary(ctx, true);
            let mut list: Vec<Focus> = direct.into_iter().map(Focus::Rail).collect();
            if !overflow.is_empty() {
                list.push(Focus::NavMore);
            }
            list
        } else {
            let (browse, utility) = self.side_rail_groups();
            browse.into_iter().chain(utility).map(Focus::Rail).collect()
        };
        let Some(index) = slots.iter().position(|&slot| slot == current) else {
            return slots.first().copied().unwrap_or(Focus::Rail(Primary::Home));
        };
        let next = if forward {
            (index + 1).min(slots.len().saturating_sub(1))
        } else {
            index.saturating_sub(1)
        };
        slots.get(next).copied().unwrap_or(current)
    }

    fn visible(&self, route: &Browse) -> bool {
        route.tab().is_none_or(|tab| self.tabs.contains(&tab))
    }
}

pub(super) fn tool(tab: Home) -> usize {
    tab as usize
}

pub(super) fn destination(route: &Browse) -> Primary {
    match route {
        Browse::Home(_) | Browse::Channel(_) => Primary::Home,
        Browse::Search(_) | Browse::Creator(_) => Primary::Search,
        Browse::History(_) | Browse::Library(..) | Browse::Saved(_) => Primary::History,
        Browse::Live(..) => Primary::Live,
        Browse::Social(_) => Primary::Social,
    }
}

pub(super) fn short_label(item: Primary) -> &'static str {
    match item {
        Primary::Home => "首页",
        Primary::Search => "搜索",
        Primary::History => "历史",
        Primary::Live => "直播",
        Primary::Social => "动态",
        Primary::Downloads => "离线",
        Primary::Account => "账号",
        Primary::Settings => "设置",
    }
}

pub(super) fn rail_icon(item: Primary) -> (&'static str, &'static str) {
    match item {
        Primary::Home => (HOME, "rail-home"),
        Primary::Search => (SEARCH, "rail-search"),
        Primary::History => (HISTORY, "rail-history"),
        Primary::Live => (LIVE, "rail-live"),
        Primary::Social => (SOCIAL, "rail-social"),
        Primary::Downloads => (DOWNLOAD, "rail-downloads"),
        Primary::Account => (PROFILE, "rail-account"),
        Primary::Settings => (SETTINGS, "rail-settings"),
    }
}

impl Browser {
    pub(super) fn reconcile_navigation(self, nav: &Chrome) {
        if !self.route.with_untracked(|r| nav.visible(r)) {
            self.home(nav.start);
        }
        self.tabs.with(|tabs| {
            tabs.saved.retain(|saved| nav.visible(&saved.route));
            if !nav.tabs.contains(&tabs.active) {
                tabs.active = nav.start;
            }
        });
        self.previous
            .with(|stack| stack.retain(|origin| nav.visible(&origin.grid.route)));
        match self.focus.get_untracked() {
            Focus::Rail(item) if !nav.primary.contains(&item) => {
                self.focus.set(Focus::Rail(Primary::Home))
            }
            Focus::Tool(id) if id < SEARCH_TOOL && !nav.tabs.iter().any(|&t| tool(t) == id) => {
                let tab = self.route.with_untracked(Browse::tab).unwrap_or(nav.start);
                self.focus.set(Focus::Tool(tool(tab)));
            }
            _ => {}
        }
    }

    pub(super) fn select_rail(self, item: Primary) {
        match item {
            Primary::Home => self.home(self.tabs.with(|tabs| tabs.active)),
            Primary::Search => self.search.set(true),
            Primary::History => self.go(Browse::History(String::new())),
            Primary::Live if matches!(self.route.get_untracked(), Browse::Live(..)) => {
                self.sheet.set(Some(Sheet::Areas))
            }
            Primary::Live => self.go(Browse::Live(
                mobile_client::live::Browse::Hot,
                "热门".into(),
            )),
            Primary::Social => self.go(Browse::Social(mobile_client::social::Query::topics(""))),
            Primary::Downloads => self.sheet.set(Some(Sheet::Downloads)),
            Primary::Account => self.sheet.set(Some(Sheet::Account)),
            Primary::Settings => self.sheet.set(Some(Sheet::Settings)),
        }
    }

    pub(super) fn rail(self, horizontal: bool) -> View {
        let ctx = self.shell.ui_ctx;
        let nav = self.chrome.get();
        let policy = ctx.get();
        let (direct, overflow) = nav.split_primary(policy, horizontal);
        let has_overflow = !overflow.is_empty();
        let show_labels = horizontal || policy.shows_rail_labels();

        if horizontal {
            let overflow_stored = stored(overflow);
            let more_active = move || {
                let active_dest = self.route.with(destination);
                overflow_stored.with(|list| list.contains(&active_dest))
            };
            let more_focused = move || self.focused(Focus::NavMore);
            let more_button = move || {
                let base = view()
                    .test_id("rail-more")
                    .flex_1()
                    .h(px(policy.bottom_nav_height() - 8.))
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(2.))
                    .role(AccessibilityRole::Button)
                    .label("更多导航入口")
                    .accessibility_state(move || {
                        selection(shows_focus(ctx.get(), more_focused()) || more_active())
                    })
                    .on_press(move || {
                        self.shell.note_touch_input();
                        self.sheet.set(Some(Sheet::NavMore));
                    })
                    .child(dynamic(move || {
                        let size = ControlScale::for_distance(ctx.get().distance).icon;
                        icon(tokens::icons::MORE_HORIZ, size, move || {
                            let is_focused = shows_focus(ctx.get(), more_focused());
                            rgb(if is_focused || more_active() {
                                tokens::ACCENT
                            } else {
                                tokens::MUTED
                            })
                        })
                    }))
                    .child(
                        text("更多")
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || {
                                let is_focused = shows_focus(ctx.get(), more_focused());
                                rgb(if is_focused || more_active() {
                                    tokens::ACCENT
                                } else {
                                    tokens::MUTED
                                })
                            })
                            .number_of_lines(1),
                    );
                focus_chrome(base, ctx, more_focused, more_active, tokens::radius::LG)
            };

            return view()
                .test_id("bottom-nav")
                .bg(rgb(tokens::CHROME))
                .flex_none()
                .w_full()
                .border_t_1()
                .border_color(tokens::hairline())
                .pb(move || px(ctx.get().overscan_padding().bottom))
                .pl(move || px(ctx.get().overscan_padding().left + tokens::space::XS))
                .pr(move || px(ctx.get().overscan_padding().right + tokens::space::XS))
                .child(
                    view()
                        .flex_row()
                        .w_full()
                        .h(move || px(ctx.get().bottom_nav_height()))
                        .items_center()
                        .justify_center()
                        .gap(px(tokens::space::XS))
                        .children(direct.into_iter().map(move |item| {
                            let (glyph, id) = rail_icon(item);
                            let focused = move || self.focused(Focus::Rail(item));
                            let active =
                                move || self.route.with(|route| destination(route) == item);
                            let base = view()
                                .test_id(id)
                                .flex_1()
                                .h(move || px(ctx.get().bottom_nav_height() - 8.))
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .gap(px(2.))
                                .role(AccessibilityRole::Button)
                                .label(item.label())
                                .accessibility_state(move || {
                                    selection(shows_focus(ctx.get(), focused()) || active())
                                })
                                .on_press(move || {
                                    self.shell.note_touch_input();
                                    self.select_rail(item);
                                })
                                .child(dynamic(move || {
                                    let size = ControlScale::for_distance(ctx.get().distance).icon;
                                    icon(glyph, size, move || {
                                        let is_focused = shows_focus(ctx.get(), focused());
                                        rgb(if is_focused || active() {
                                            tokens::ACCENT
                                        } else {
                                            tokens::MUTED
                                        })
                                    })
                                }))
                                .child(
                                    text(short_label(item))
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || {
                                            let is_focused = shows_focus(ctx.get(), focused());
                                            rgb(if is_focused || active() {
                                                tokens::ACCENT
                                            } else {
                                                tokens::MUTED
                                            })
                                        })
                                        .number_of_lines(1),
                                );
                            focus_chrome(base, ctx, focused, active, tokens::radius::LG)
                        }))
                        .children(has_overflow.then(more_button)),
                );
        }

        // Side rail (TV 92dp labeled, Tablet 76dp labeled, Landscape Phone 56dp compact).
        // Grouped visually into Primary Browse (top) and System Utilities (bottom).
        let (browse_items, utility_items) = nav.side_rail_groups();
        let has_groups = !browse_items.is_empty() && !utility_items.is_empty();
        let count = (browse_items.len() + utility_items.len()).max(1) as f32;
        let intra_gaps =
            browse_items.len().saturating_sub(1) + utility_items.len().saturating_sub(1);
        let measured = signal(None::<f32>);
        let item_height = move || {
            let p = ctx.get();
            let room = measured
                .get()
                .unwrap_or_else(|| (p.content_height() - p.top_bar_height()).max(120.));
            let target = if p.is_tv() || show_labels { 54. } else { 44. };
            let v_pad = if p.is_tv() { 26. } else { 16. };
            let group_spacer = if has_groups {
                if p.is_tv() { 12. } else { 10. }
            } else {
                0.
            };
            let gaps = intra_gaps as f32 * if p.is_tv() { 4. } else { 3. };
            ((room - v_pad - group_spacer - gaps) / count).clamp(34., target)
        };
        let render_item = move |item: Primary| {
            let (glyph, id) = rail_icon(item);
            let focused = move || self.focused(Focus::Rail(item));
            let active = move || self.route.with(|route| destination(route) == item);
            let base = view()
                .test_id(id)
                .w_full()
                .h(move || px(item_height()))
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(2.))
                .role(AccessibilityRole::Button)
                .label(item.label())
                .accessibility_state(move || {
                    selection(shows_focus(ctx.get(), focused()) || active())
                })
                .on_press(move || {
                    self.shell.note_touch_input();
                    self.select_rail(item);
                })
                .child(dynamic(move || {
                    let p = ctx.get();
                    let size = if p.is_tv() {
                        22.
                    } else if p.is_tablet() {
                        21.
                    } else {
                        20.
                    };
                    icon(glyph, size, move || {
                        let is_focused = shows_focus(ctx.get(), focused());
                        rgb(if is_focused || active() {
                            tokens::ACCENT
                        } else {
                            tokens::MUTED
                        })
                    })
                }))
                .children(show_labels.then(move || {
                    text(short_label(item))
                        .text_size(move || {
                            let p = ctx.get();
                            px(if p.is_tv() { 13. } else { 12. })
                        })
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            let is_focused = shows_focus(ctx.get(), focused());
                            rgb(if is_focused {
                                tokens::INK
                            } else if active() {
                                tokens::ACCENT
                            } else {
                                tokens::MUTED
                            })
                        })
                        .number_of_lines(1)
                }));
            focus_chrome(base, ctx, focused, active, tokens::radius::MD)
        };

        view()
            .test_id("side-rail")
            .bg(rgb(tokens::CHROME))
            .flex_none()
            .flex_col()
            .border_r_1()
            .border_color(tokens::hairline())
            .pl(move || px(ctx.get().overscan_padding().left))
            .pb(move || px(ctx.get().overscan_padding().bottom))
            .child(
                view()
                    .flex_1()
                    .flex_col()
                    .w(move || px(ctx.get().rail_width()))
                    .items_center()
                    .px(move || {
                        px(if ctx.get().is_tv() {
                            tokens::space::SM
                        } else {
                            tokens::space::XS
                        })
                    })
                    .pt(move || {
                        px(if ctx.get().is_tv() {
                            14.
                        } else {
                            tokens::space::SM
                        })
                    })
                    .pb(move || {
                        px(if ctx.get().is_tv() {
                            12.
                        } else {
                            tokens::space::SM
                        })
                    })
                    .on_layout(move |bounds: &Bounds<Points>| {
                        if bounds.size.height.0 > 0. {
                            measured.set(Some(bounds.size.height.0));
                        }
                    })
                    .child(
                        view()
                            .w_full()
                            .flex_col()
                            .gap(move || px(if ctx.get().is_tv() { 4. } else { 3. }))
                            .children(browse_items.into_iter().map(render_item)),
                    )
                    .children(has_groups.then(|| {
                        view()
                            .flex_grow(1.)
                            .min_h(move || px(if ctx.get().is_tv() { 12. } else { 10. }))
                    }))
                    .child(
                        view()
                            .w_full()
                            .flex_col()
                            .gap(move || px(if ctx.get().is_tv() { 4. } else { 3. }))
                            .children(utility_items.into_iter().map(render_item)),
                    ),
            )
    }

    pub(super) fn nav_more_sheet(self) -> View {
        let ctx = self.shell.ui_ctx;
        let overflow: Vec<Primary> = self.chrome.with_untracked(|nav| {
            let policy = ctx.get_untracked();
            nav.split_primary(policy, true).1
        });
        let items = stored(overflow);
        let focus = signal(0usize);
        let close = move || self.sheet.set(None);
        let activate = move |index: usize| {
            let picked = items.with(|list| list.get(index).copied());
            close();
            if let Some(dest) = picked {
                self.select_rail(dest);
            }
        };
        on_back_press(move || {
            close();
            true
        });
        on_host_event("lab.key", move |event| {
            if let Some(key) = event.as_str() {
                self.shell.note_key_event(key);
                let count = items.with(|list| list.len());
                sheet_key(key, focus, count, close, activate);
            }
        });
        let count = items.with(|list| list.len());
        let body = view()
            .flex_1()
            .flex_col()
            .p(px(tokens::space::SM))
            .gap(px(tokens::space::XS))
            .children((0..count).map(move |index| {
                let item = items.with(|list| list[index]);
                let (glyph, id) = rail_icon(item);
                let row_focused = move || focus.get() == index;
                let row_selected = move || self.route.with(|r| destination(r) == item);
                sheet_row(
                    ctx,
                    Some(glyph),
                    item.label(),
                    None,
                    row_focused,
                    row_selected,
                    true,
                    true,
                    move || {
                        self.shell.note_touch_input();
                        activate(index);
                    },
                )
                .test_id(id)
            }));
        adaptive_sheet(ctx, SheetConfig::new("nav-more-sheet", "更多"), close, body)
    }

    pub(super) fn tab_strip(self, tabs_ctl: ScrollableTabs) -> View {
        let ctx = self.shell.ui_ctx;
        let items = move || {
            self.chrome.with(|nav| {
                nav.tabs
                    .iter()
                    .copied()
                    .map(|tab| {
                        TabItem::new(tab.label()).with_test_id(format!("home-tab-{}", tool(tab)))
                    })
                    .collect()
            })
        };
        let selected = move || {
            let active = self.route.with(Browse::tab);
            self.chrome.with(|nav| {
                active
                    .and_then(|tab| nav.tabs.iter().position(|&t| t == tab))
                    .unwrap_or(0)
            })
        };
        let focused = move || match self.focus.get() {
            Focus::Tool(id) if self.shell.keys.get() && id < SEARCH_TOOL => self
                .chrome
                .with(|nav| nav.tabs.iter().position(|&t| tool(t) == id)),
            _ => None,
        };
        let on_select = move |index: usize| {
            self.shell.note_touch_input();
            let tab = self
                .chrome
                .with_untracked(|nav| nav.tabs.get(index).copied());
            if let Some(tab) = tab {
                self.select_tool(tool(tab));
            }
        };
        tabs_ctl.view(ctx, items, selected, focused, on_select)
    }

    pub(super) fn toolbar_button(
        self,
        glyph: &'static str,
        name: &'static str,
        focused: impl Fn() -> bool + Copy + 'static,
        active: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let base = view()
            .size(move || {
                let c = ControlScale::for_distance(ctx.get().distance);
                px(c.button.min(ctx.get().top_bar_height() - 6.))
            })
            .flex_none()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(2.))
            .label(name)
            .role(AccessibilityRole::Button)
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused()) || active()))
            .on_press(press)
            .child(dynamic(move || {
                let size = ControlScale::for_distance(ctx.get().distance).icon;
                icon(glyph, size, move || {
                    let is_focused = shows_focus(ctx.get(), focused());
                    rgb(if is_focused || active() {
                        tokens::ACCENT
                    } else {
                        tokens::INK
                    })
                })
            }));
        focus_chrome(base, ctx, focused, active, tokens::radius::MD)
    }

    pub(super) fn toolbar_pill(
        self,
        glyph: Option<&'static str>,
        caption: impl IntoReactive<SharedString>,
        focused: impl Fn() -> bool + Copy + 'static,
        active: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let caption = caption.into_reactive();
        let a11y_label = caption.clone();
        let base = view()
            .h(move || {
                px(ControlScale::for_distance(ctx.get().distance)
                    .pill_height
                    .min(ctx.get().top_bar_height() - 8.))
            })
            .px(move || {
                px(if ctx.get().is_tv() {
                    tokens::space::MD
                } else {
                    tokens::space::SM
                })
            })
            .flex_none()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(tokens::space::XS))
            .role(AccessibilityRole::Button)
            .label(move || a11y_label.get())
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused()) || active()))
            .on_press(press)
            .children(glyph.map(|source| {
                dynamic(move || {
                    let size = ControlScale::for_distance(ctx.get().distance).icon * 0.85;
                    icon(source, size, move || {
                        let is_focused = shows_focus(ctx.get(), focused());
                        rgb(if is_focused || active() {
                            tokens::ACCENT
                        } else {
                            tokens::INK
                        })
                    })
                })
            }))
            .child(
                text(caption)
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                    .text_color(move || {
                        let is_focused = shows_focus(ctx.get(), focused());
                        rgb(if is_focused || active() {
                            tokens::ACCENT
                        } else {
                            tokens::INK
                        })
                    })
                    .font_weight(FontWeight::MEDIUM)
                    .number_of_lines(1),
            );
        focus_chrome(base, ctx, focused, active, tokens::radius::MD)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::{DeviceKind, Inset, UiContext};

    fn ctx(device: DeviceKind, width: f32, height: f32, sw: Option<f32>) -> UiContext {
        UiContext::from_metrics(
            device,
            device.default_input(),
            Size {
                width: px(width),
                height: px(height),
            },
            Inset::ZERO,
            sw,
        )
    }

    #[test]
    fn traversal_uses_visible_order_and_skips_unsupported_services() {
        for (id, tab) in Home::ALL.into_iter().enumerate() {
            assert_eq!(tool(tab), id);
        }
        let mut prefs = Navigation::default();
        prefs.move_destination(Primary::Social, Primary::Search);
        prefs.toggle_destination(Primary::History);
        prefs.move_home(Home::Film, Home::Recommended);
        prefs.toggle_home(Home::Weekly);
        let chrome = Chrome::new(&prefs, |p| {
            !matches!(p, Primary::Account | Primary::Downloads)
        });
        assert_eq!(
            chrome.primary,
            [
                Primary::Home,
                Primary::Social,
                Primary::Search,
                Primary::Live,
                Primary::Settings
            ]
        );
        let tv = ctx(DeviceKind::AndroidTv, 960., 540., Some(540.));
        assert_eq!(
            chrome.adjacent(tv, Focus::Rail(Primary::Home), true),
            Focus::Rail(Primary::Social)
        );
        assert_eq!(
            chrome.adjacent(tv, Focus::Rail(Primary::Search), false),
            Focus::Rail(Primary::Social)
        );
        assert_eq!(
            chrome.focus(tv, Primary::History),
            Focus::Rail(Primary::Home)
        );
        assert!(!chrome.visible(&Browse::Home(Home::Weekly)));
        assert!(chrome.visible(&Browse::History(String::new())));
    }

    #[test]
    fn portrait_phone_splits_into_four_direct_slots_plus_more_and_tv_keeps_side_rail() {
        let prefs = Navigation::default();
        let chrome = Chrome::new(&prefs, |_| true);
        let phone = ctx(DeviceKind::Handheld, 412., 915., Some(412.));
        assert!(chrome.uses_bottom(phone));
        let (direct, overflow) = chrome.split_primary(phone, true);
        assert_eq!(direct.len(), 4);
        assert_eq!(overflow.len(), 3);
        assert!(!direct.contains(&Primary::Search));
        assert!(!overflow.contains(&Primary::Search));
        assert_eq!(
            chrome.focus(phone, Primary::Search),
            Focus::Tool(SEARCH_TOOL)
        );
        assert_eq!(chrome.focus(phone, Primary::Settings), Focus::NavMore);
        assert_eq!(
            chrome.adjacent(phone, Focus::Rail(direct[3]), true),
            Focus::NavMore
        );

        let phone_land = ctx(DeviceKind::Handheld, 915., 412., Some(412.));
        assert!(chrome.uses_rail(phone_land));
        assert!(!chrome.uses_bottom(phone_land));

        let tv = ctx(DeviceKind::AppleTv, 1038., 584., Some(584.));
        assert!(chrome.uses_rail(tv));
        assert!(chrome.search_in_rail(tv));
        assert!(!tv.shows_top_bar_search(chrome.search_in_rail(tv)));
        let (browse, utility) = chrome.side_rail_groups();
        assert_eq!(
            browse,
            [
                Primary::Home,
                Primary::Search,
                Primary::History,
                Primary::Live,
                Primary::Social,
            ]
        );
        assert_eq!(
            utility,
            [Primary::Downloads, Primary::Account, Primary::Settings]
        );

        let tablet_bottom = Chrome::new(
            &Navigation {
                layout: NavigationLayout::Bottom,
                ..prefs
            },
            |_| true,
        );
        let tablet = ctx(DeviceKind::Handheld, 1280., 800., Some(800.));
        assert!(tablet_bottom.uses_bottom(tablet));
        let (tab_direct, tab_overflow) = tablet_bottom.split_primary(tablet, true);
        assert_eq!(tab_direct.len(), 4);
        assert_eq!(tab_overflow.len(), 3);
        assert!(!tab_direct.contains(&Primary::Search));
        assert!(!tab_overflow.contains(&Primary::Search));
    }

    #[test]
    fn split_screen_tablet_caps_bottom_nav_to_five_slots_and_excludes_search() {
        let prefs = Navigation::default();
        let chrome = Chrome::new(&prefs, |_| true);
        let split = ctx(DeviceKind::Handheld, 640., 800., Some(800.));
        assert_eq!(split.window, crate::policy::WindowClass::Medium);
        assert!(split.is_tablet());
        assert!(chrome.uses_bottom(split));
        assert!(!chrome.search_in_rail(split));
        assert!(split.shows_top_bar_search(chrome.search_in_rail(split)));
        let (direct, overflow) = chrome.split_primary(split, true);
        assert_eq!(direct.len(), 4);
        assert_eq!(overflow.len(), 3);
        assert!(!direct.contains(&Primary::Search));
        assert!(!overflow.contains(&Primary::Search));
        assert_eq!(
            chrome.focus(split, Primary::Search),
            Focus::Tool(SEARCH_TOOL)
        );
        assert_eq!(chrome.focus(split, Primary::Settings), Focus::NavMore);
    }
}
