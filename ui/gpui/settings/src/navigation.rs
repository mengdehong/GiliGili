use app_core::search::Category;
use gpui_kit::{
    Context, Div, EntityId, KeyDownEvent, Modifiers, Stateful, Window, component::Disableable, div,
    prelude::*, rgb,
};
use ui_core::navigation::{with_last_tab, Destination, FeedTab, FilmTab, HomeTab, LiveTab, MineTab, PgcMode};

use super::{
    Card, SettingsView, content,
    controls::{
        CONTROL_WIDTH, choice, multi_select, nested_rows, segmented, toggle_group, toggle_segment,
    },
    preferences::{NavigationLayout, NavigationPrefs, Placement},
    ui::{
        self, Palette,
        settings::{Entry, SettingRow, detail_entry, hint, settings_switch},
    },
};

#[derive(Clone, Copy)]
struct SegmentDrag<T> {
    owner: EntityId,
    source: T,
    index: usize,
}

struct SegmentPreview {
    label: &'static str,
    visible: bool,
    palette: Palette,
}

impl Render for SegmentPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        multi_select(
            [toggle_segment(
                "drag-preview",
                self.label,
                self.label,
                self.visible,
                self.palette,
                cx,
            )],
            cx,
        )
    }
}

#[derive(Clone, Copy)]
enum NavigationEdit<T> {
    Toggle(T),
    Move(T, T),
}

struct NavigationGroup<T> {
    title: &'static str,
    label: fn(T) -> &'static str,
    row_width: f32,
}

impl<T: Copy + Eq + 'static> NavigationGroup<T> {
    fn controls<V: 'static>(
        &self,
        entries: &[&Placement<T>],
        can_toggle: impl Fn(T) -> bool,
        can_move: impl Fn(T, T) -> bool + Copy + 'static,
        palette: Palette,
        cx: &Context<V>,
        edit: impl Fn(&mut V, NavigationEdit<T>, &mut Window, &mut Context<V>) + Copy + 'static,
    ) -> Div {
        let owner = cx.entity_id();
        let mut segments = entries.iter().enumerate().map(|(index, entry)| {
            let item = entry.item;
            let visible = entry.visible;
            let label = (self.label)(item);
            let enabled = can_toggle(item);
            let movable = can_move(item, item);
            let button = toggle_segment(
                "toggle",
                label,
                format!("{} · {label}", self.title),
                visible,
                palette,
                cx,
            )
            .configure(|button| {
                button
                    .px(ui::rem(2.))
                    .tooltip(if !movable {
                        "点击切换显示，位置固定在设置上方"
                    } else if enabled {
                        "点击切换显示，拖拽或按 Shift + 方向键排序"
                    } else {
                        "至少保留一个首页标签"
                    })
                    .disabled(!enabled)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if !cx.has_active_drag() {
                            edit(view, NavigationEdit::Toggle(item), window, cx);
                        }
                    }))
            });
            let segment = div()
                .id(label)
                .debug_selector(|| label.to_owned())
                .flex()
                .flex_1()
                .h_full()
                .min_w_0();
            if !movable {
                return button.wrap(segment);
            }
            let previous = index
                .checked_sub(1)
                .map(|i| entries[i].item)
                .filter(|other| can_move(item, *other));
            let next = entries
                .get(index + 1)
                .map(|entry| entry.item)
                .filter(|other| can_move(item, *other));
            let segment = segment
                .on_drag(SegmentDrag { owner, source: item, index }, move |_, _, _, cx| {
                    cx.new(|_| SegmentPreview { label, visible, palette })
                })
                .drag_over::<SegmentDrag<T>>(move |style, drag, _, _| {
                    if drag.owner != owner || drag.source == item || !can_move(drag.source, item) {
                        return style;
                    }
                    let style = style.border_color(rgb(palette.accent));
                    if drag.index < index {
                        style.border_r_2()
                    } else {
                        style.border_l_2()
                    }
                })
                .on_drop(cx.listener(move |view, drag: &SegmentDrag<T>, window, cx| {
                    if drag.owner == owner && drag.source != item && can_move(drag.source, item) {
                        edit(view, NavigationEdit::Move(drag.source, item), window, cx);
                    }
                }))
                .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.modifiers != Modifiers::shift() {
                        return;
                    }
                    let target = match event.keystroke.key.as_str() {
                        "left" => previous,
                        "right" => next,
                        _ => return,
                    };
                    cx.stop_propagation();
                    if let Some(target) = target {
                        edit(view, NavigationEdit::Move(item, target), window, cx);
                    }
                }));
            button.wrap(segment)
        });
        let longest = entries
            .iter()
            .map(|entry| (self.label)(entry.item).chars().count())
            .max()
            .unwrap_or(0);
        let minimum = longest as f32 * 12. + 8.;
        let capacity = ((self.row_width - 2.) / minimum).floor().max(1.) as usize;
        let rows = entries.len().div_ceil(capacity);
        let columns = entries.len().div_ceil(rows.max(1));
        div()
            .flex()
            .flex_col()
            .max_w_full()
            .gap_1()
            .children((0..rows).map(|_| multi_select(segments.by_ref().take(columns), cx).w_full()))
    }
}

const STARTUP: &str = "默认启动页";

fn start_row<T: Copy + Eq + 'static>(
    title: &'static str,
    tabs: impl IntoIterator<Item = (T, &'static str)>,
    current: T,
    set: fn(&mut NavigationPrefs, T),
    matches: &impl Fn(Card, &str) -> bool,
    cx: &Context<SettingsView>,
) -> Option<SettingRow> {
    let tabs: Vec<_> = tabs.into_iter().collect();
    if !matches(Card::Navigation, title)
        && !tabs.iter().any(|(_, label)| matches(Card::Navigation, label))
        && !matches(Card::Navigation, STARTUP)
    {
        return None;
    }
    let controls = segmented(
        title,
        tabs,
        current,
        move |view, value, window, cx| {
            view.edit_settings(window, cx, |settings| set(&mut settings.navigation, value));
        },
        cx,
    );
    Some(SettingRow::new(title, controls))
}

impl SettingsView {
    pub(super) fn navigation_rows(
        &self,
        matches: &impl Fn(Card, &str) -> bool,
        filtering: bool,
        row_width: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Vec<(Card, Stateful<Div>)> {
        let navigation = &self.settings.navigation;
        let bottom = navigation.layout == NavigationLayout::Bottom;
        let mut rows = Vec::new();
        let card = Card::Navigation;
        let row = |title: &'static str, row: SettingRow| (card, row.render(cx).id(title));
        let title = "导航布局";
        if matches(card, title) || bottom && matches(card, "首页滚动时收起底栏") {
            let layout = segmented(
                "navigation-layout",
                [
                    (NavigationLayout::Sidebar, "左侧栏"),
                    (NavigationLayout::Bottom, "底部导航"),
                ],
                navigation.layout,
                |view, layout, window, cx| {
                    view.edit_settings(window, cx, |settings| settings.navigation.layout = layout)
                },
                cx,
            );
            let controls = toggle_group()
                .gap_3()
                .when(bottom, |controls| {
                    let label = "首页滚动时收起底栏";
                    controls.child(
                        div().flex().gap_2().items_center().text_sm().child(label).child(
                            settings_switch(
                                "hide-bottom",
                                label,
                                self.settings.hide_bottom_on_scroll,
                                cx,
                            )
                            .on_change(cx.listener(
                                |view, &enabled, window, cx| {
                                    view.edit_settings(window, cx, |settings| {
                                        settings.hide_bottom_on_scroll = enabled
                                    })
                                },
                            )),
                        ),
                    )
                })
                .child(layout);
            rows.push(row(title, SettingRow::new(title, controls)));
        }

        let title = STARTUP;
        let children = [
            start_row(
                "首页默认子页",
                with_last_tab(
                    navigation
                        .home_views
                        .iter()
                        .filter(|entry| entry.visible)
                        .map(|entry| (entry.item, entry.item.label())),
                ),
                navigation.home_start,
                |prefs, tab| prefs.home_start = tab,
                matches,
                cx,
            ),
            start_row(
                "搜索默认分类",
                Category::ALL.map(|tab| (tab, tab.label())),
                navigation.search_start,
                |prefs, tab| prefs.search_start = tab,
                matches,
                cx,
            ),
            start_row(
                "动态默认子页",
                with_last_tab(FeedTab::TABS),
                navigation.dynamics_start,
                |prefs, tab| prefs.dynamics_start = tab,
                matches,
                cx,
            ),
            start_row(
                "直播默认子页",
                with_last_tab(LiveTab::TABS),
                navigation.live_start,
                |prefs, tab| prefs.live_start = tab,
                matches,
                cx,
            ),
            start_row(
                "番剧默认子页",
                with_last_tab(PgcMode::ANIME_TABS),
                navigation.anime_start,
                |prefs, tab| prefs.anime_start = tab,
                matches,
                cx,
            ),
            start_row(
                "影视默认子页",
                with_last_tab(FilmTab::tabs(FilmTab::DEFAULT_CATEGORY)),
                navigation.film_start,
                |prefs, tab| prefs.film_start = tab,
                matches,
                cx,
            ),
            start_row(
                "“我的”默认子页",
                MineTab::all().map(|tab| (tab, tab.label())),
                navigation.mine_start,
                |prefs, tab| prefs.mine_start = tab,
                matches,
                cx,
            ),
        ];
        let has_children = children.iter().any(Option::is_some);
        if has_children || matches(card, "上次会话") {
            let startup = choice(
                "startup-page",
                title,
                std::iter::once((None, "上次会话")).chain(
                    Destination::ALL
                        .into_iter()
                        .filter(|item| item.can_start())
                        .map(|item| (Some(item), item.label())),
                ),
                if navigation.resume_session {
                    (None, "上次会话")
                } else {
                    (Some(navigation.startup), navigation.startup.label())
                },
                |view, destination, window, cx| {
                    view.edit_settings(window, cx, |settings| {
                        settings.navigation.resume_session = destination.is_none();
                        if let Some(destination) = destination {
                            settings.navigation.startup = destination;
                        }
                    })
                },
                cx,
            );
            rows.push(row(
                title,
                SettingRow::new(title, startup).help("选择启动 GiliGili 时默认打开的页面。"),
            ));
            if has_children {
                if !filtering {
                    let count = children.len();
                    let toggle = detail_entry(
                        "默认子页",
                        hint(format!("{count} 个页面"), cx),
                        Entry::Disclosure(self.subpages_open),
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.subpages_open = !view.subpages_open;
                        cx.notify();
                    }));
                    rows.push((card, div().id("startup-disclosure").child(toggle)));
                }
                if filtering || self.subpages_open {
                    rows.push((
                        card,
                        nested_rows(children.into_iter().flatten(), cx).id("startup-tabs"),
                    ));
                }
            }
        }

        let destinations: Vec<_> = navigation.editable_destinations().collect();
        let layout = navigation.layout;
        let destination_segments = |title: &'static str, entries: &[&Placement<Destination>]| {
            let group = NavigationGroup { title, label: Destination::label, row_width };
            group.controls(
                entries,
                |_| true,
                move |source, target| source.can_move_with(target, layout),
                palette,
                cx,
                |view, edit, window, cx| {
                    view.edit_settings(window, cx, |settings| match edit {
                        NavigationEdit::Toggle(item) => settings.navigation.toggle_destination(item),
                        NavigationEdit::Move(source, target) => {
                            settings.navigation.move_destination(source, target)
                        }
                    });
                },
            )
        };
        if bottom {
            let title = "底栏显示";
            if matches(card, title) || destinations.iter().any(|entry| matches(card, entry.item.label()))
            {
                rows.push(row(
                    title,
                    SettingRow::new(
                        title,
                        destination_segments(title, &destinations)
                            .w(ui::rem(48. * destinations.len() as f32)),
                    ),
                ));
            }
        } else {
            let (library, primary): (Vec<&Placement<Destination>>, Vec<&Placement<Destination>>) =
                destinations.into_iter().partition(|entry| entry.item.is_library());
            let title = "侧栏显示";
            if matches(card, title) || primary.iter().any(|entry| matches(card, entry.item.label())) {
                rows.push(row(
                    title,
                    SettingRow::new(
                        title,
                        destination_segments(title, &primary).w(content::CONTROL_WIDTH),
                    ),
                ));
            }
            let shortcuts_title = "快捷入口";
            if matches(card, shortcuts_title)
                || matches(card, title)
                || library.iter().any(|entry| matches(card, entry.item.label()))
            {
                rows.push(row(
                    shortcuts_title,
                    SettingRow::new(
                        shortcuts_title,
                        destination_segments(shortcuts_title, &library).w(CONTROL_WIDTH),
                    ),
                ));
            }
        }

        let title = "首页标签";
        if matches(card, title)
            || navigation
                .home_views
                .iter()
                .any(|entry| matches(card, entry.item.label()))
        {
            let tabs: Vec<_> = navigation.home_views.iter().collect();
            let group = NavigationGroup { title, label: HomeTab::label, row_width };
            let controls = group.controls(
                &tabs,
                |tab| navigation.can_toggle_home_tab(tab),
                |_, _| true,
                palette,
                cx,
                |view, edit, window, cx| {
                    view.edit_settings(window, cx, |settings| match edit {
                        NavigationEdit::Toggle(tab) => settings.navigation.toggle_home_tab(tab),
                        NavigationEdit::Move(source, target) => {
                            settings.navigation.move_home_tab(source, target)
                        }
                    });
                },
            );
            rows.push(row(title, SettingRow::new(title, controls.w(content::CONTROL_WIDTH))));
        }

        rows
    }
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use gpui_kit::{MouseButton, TestAppContext, TestDispatcher, component::Root, point, px};
    use ui_core::preferences::NavigationPrefs;

    struct Navigation(NavigationPrefs, f32);

    impl Render for Navigation {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            window.set_rem_size(ui::BASE_REM_SIZE);
            let entries = self.0.editable_destinations().collect::<Vec<_>>();
            let (library, primary): (Vec<_>, Vec<_>) =
                entries.into_iter().partition(|entry| entry.item.is_library());
            let layout = self.0.layout;
            let group = |title, items: &[&Placement<Destination>]| {
                NavigationGroup {
                    title,
                    label: Destination::label,
                    row_width: self.1,
                }
                .controls(
                    items,
                    |_| true,
                    move |source, target| source.can_move_with(target, layout),
                    Palette::LIGHT,
                    cx,
                    |view, edit, _, cx| {
                        match edit {
                            NavigationEdit::Toggle(item) => view.0.toggle_destination(item),
                            NavigationEdit::Move(source, target) => {
                                view.0.move_destination(source, target)
                            }
                        }
                        cx.notify();
                    },
                )
            };
            div()
                .w(px(self.1))
                .flex()
                .flex_col()
                .gap_2()
                .child(group("侧栏显示", &primary).w(content::CONTROL_WIDTH))
                .child(group("快捷入口", &library).w(CONTROL_WIDTH))
        }
    }

    #[test]
    fn keyboard_reordering_tracks_the_same_segment_across_wrapped_rows() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let nav = app.update(|cx| cx.new(|_| Navigation(NavigationPrefs::default(), 180.)));
        let (_, cx) = app.add_window_view(|window, cx| Root::new(nav.clone(), window, cx));
        cx.run_until_parked();
        let first = cx.debug_bounds("首页").unwrap();
        let next_row = cx.debug_bounds("番剧").unwrap();
        assert!(next_row.top() >= first.bottom());
        assert_eq!(first.left(), next_row.left());
        assert_eq!(first.right(), cx.debug_bounds("动态").unwrap().left());
        cx.update(|window, cx| window.focus_next(cx));
        cx.simulate_keystrokes("shift-right shift-right shift-right");
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("首页").unwrap(), next_row);
        cx.simulate_keystrokes("shift-left");
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("首页").unwrap().top(), first.top());
        assert!(cx.read(|cx| nav.read(cx).0.is_destination_visible(Destination::Home)));
    }

    #[test]
    fn dragging_a_segment_reorders_without_toggling_and_clicking_changes_visibility() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let nav = app.update(|cx| cx.new(|_| Navigation(NavigationPrefs::default(), 540.)));
        let (_, cx) = app.add_window_view(|window, cx| Root::new(nav.clone(), window, cx));
        cx.run_until_parked();
        let start = cx.debug_bounds("首页").unwrap().center();
        let end = cx.debug_bounds("影视").unwrap().center();
        let messages = cx.debug_bounds("消息").unwrap().center();
        let watch_later = cx.debug_bounds("待看").unwrap().center();
        let offline = cx.debug_bounds("缓存").unwrap().center();
        assert!(messages.x > end.x);
        assert_eq!(start.y, end.y);
        assert_eq!(end.y, messages.y);
        assert_eq!(watch_later.y, offline.y);
        assert!(watch_later.y > end.y);
        let modifiers = Modifiers::default();
        cx.simulate_mouse_move(start, None, modifiers);
        cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(start + point(px(8.), px(0.)), MouseButton::Left, modifiers);
        cx.simulate_mouse_up(start, MouseButton::Left, modifiers);
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert_eq!(nav.read(cx).0.primary_destinations().next(), Some(Destination::Home))
        });
        cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(start + point(px(8.), px(0.)), MouseButton::Left, modifiers);
        cx.simulate_mouse_move(end, MouseButton::Left, modifiers);
        cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
        cx.run_until_parked();
        cx.update(|_, cx| {
            let mut visible = nav.read(cx).0.primary_destinations();
            assert_eq!(visible.next(), Some(Destination::Dynamics));
            assert_eq!(visible.last(), Some(Destination::Home));
        });
        cx.simulate_click(watch_later, modifiers);
        cx.simulate_click(offline, modifiers);
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert_eq!(
                nav.read(cx).0.sidebar_library().collect::<Vec<_>>(),
                [Destination::WatchLater, Destination::Offline]
            );
        });
        let offline = cx.debug_bounds("缓存").unwrap().center();
        let watch_later = cx.debug_bounds("待看").unwrap().center();
        cx.simulate_mouse_down(offline, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(offline - point(px(8.), px(0.)), MouseButton::Left, modifiers);
        cx.simulate_mouse_move(watch_later, MouseButton::Left, modifiers);
        cx.simulate_mouse_up(watch_later, MouseButton::Left, modifiers);
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert_eq!(
                nav.read(cx).0.sidebar_library().collect::<Vec<_>>(),
                [Destination::Offline, Destination::WatchLater]
            );
        });
        cx.simulate_click(messages, modifiers);
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert_eq!(nav.read(cx).0.sidebar_tools().next(), Some(Destination::Settings));
        });
        let current = cx.debug_bounds("首页").unwrap().center();
        cx.simulate_click(current, modifiers);
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert!(
                !nav.read(cx)
                    .0
                    .primary_destinations()
                    .any(|item| item == Destination::Home)
            )
        });
    }
}
