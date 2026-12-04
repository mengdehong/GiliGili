use gpui_kit::{
    AnyElement, Context, Div, Stateful,
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    rems,
};

use super::{
    Card, RESTART,
    controls::{choice, segmented},
};
use crate::{
    MainView,
    navigation::{Destination, HomeTab, SidebarSlot},
    preferences::{NavigationLayout, NavigationPrefs, Placement, Settings},
    ui::settings::{CONTROL_RADIUS, SECTION_PADDING, SettingRow, settings_switch},
};

#[derive(Clone, Copy)]
enum PlacementGroup {
    SidebarMain,
    SidebarUtilities,
    SidebarOther,
    Bottom,
}

impl PlacementGroup {
    fn heading(self) -> &'static str {
        match self {
            Self::SidebarMain => "侧栏主入口",
            Self::SidebarUtilities => "侧栏底部",
            Self::SidebarOther => "其他入口",
            Self::Bottom => "底部导航入口",
        }
    }

    fn slots(self) -> &'static [SidebarSlot] {
        match self {
            Self::SidebarMain => &[SidebarSlot::Main],
            Self::SidebarUtilities => &[SidebarSlot::Utilities],
            Self::SidebarOther => &[SidebarSlot::Profile, SidebarSlot::Toolbar],
            Self::Bottom => &[],
        }
    }

    fn note(self, item: Destination) -> Option<&'static str> {
        match (self, item.sidebar_slot()) {
            (_, _) if item == Destination::Settings => Some("常驻"),
            (Self::SidebarOther, SidebarSlot::Profile) => Some("侧栏底部头像"),
            (Self::SidebarOther, SidebarSlot::Toolbar) => Some("顶栏右侧"),
            _ => None,
        }
    }

    fn indices(self, entries: &[Placement<Destination>]) -> Vec<usize> {
        if matches!(self, Self::Bottom) {
            return (0..entries.len()).collect();
        }
        self.slots()
            .iter()
            .flat_map(|slot| {
                entries
                    .iter()
                    .enumerate()
                    .filter_map(move |(index, entry)| {
                        (entry.item.sidebar_slot() == *slot).then_some(index)
                    })
            })
            .collect()
    }

    fn strip(self, first: bool, cx: &Context<MainView>) -> Stateful<Div> {
        div()
            .id(self.heading())
            .w_full()
            .h(rems(26. / 14.))
            .px(rems(SECTION_PADDING / 14.))
            .flex()
            .items_center()
            .when(first, |strip| strip.rounded_t(CONTROL_RADIUS))
            .bg(cx.theme().foreground.alpha(0.035))
            .text_size(rems(11. / 14.))
            .text_color(cx.theme().muted_foreground)
            .child(self.heading())
    }
}

fn reset_label(card: Card) -> Option<&'static str> {
    match card {
        Card::NavigationEntries => Some("恢复默认导航入口"),
        Card::HomeEntries => Some("恢复默认首页标签页"),
        _ => None,
    }
}

impl MainView {
    pub(super) fn navigation_rows(
        &self,
        matches: &impl Fn(Card, &str) -> bool,
        row: impl Fn(Card, &'static str, &'static str, AnyElement) -> Option<(Card, Stateful<Div>)>,
        cx: &Context<Self>,
    ) -> Vec<(Card, Stateful<Div>)> {
        let settings = &self.settings;
        let navigation = &settings.navigation;
        let mine_start = settings.mine_start();
        let mut rows: Vec<_> = [
            row(
                Card::Navigation,
                "导航布局",
                "",
                segmented(
                    "navigation-layout",
                    [
                        (NavigationLayout::Sidebar, "左侧栏"),
                        (NavigationLayout::Bottom, "底部导航"),
                    ],
                    settings.navigation.layout,
                    |view, layout, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.navigation.layout = layout
                        })
                    },
                    cx,
                )
                .into_any_element(),
            ),
            row(
                Card::Navigation,
                "默认启动页",
                RESTART,
                choice(
                    "startup-page",
                    "默认启动页",
                    Destination::ALL.map(|value| (value, value.label())),
                    (
                        settings.navigation.startup,
                        settings.navigation.startup.label(),
                    ),
                    |view, destination, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.navigation.startup = destination
                        })
                    },
                    cx,
                )
                .into_any_element(),
            ),
        ]
        .into_iter()
        .flatten()
        .collect();

        let groups: &[_] = match navigation.layout {
            NavigationLayout::Sidebar => &[
                PlacementGroup::SidebarMain,
                PlacementGroup::SidebarUtilities,
                PlacementGroup::SidebarOther,
            ],
            NavigationLayout::Bottom => &[PlacementGroup::Bottom],
        };
        let card = Card::NavigationEntries;
        let reset_matches = reset_label(card).is_some_and(|label| matches(card, label));
        let mut first_group = true;
        for &group in groups {
            let group_matches = reset_matches || matches(card, group.heading());
            let indices = group.indices(&navigation.destinations);
            let mut entries = Self::placement_controls(
                &navigation.destinations,
                |settings| &mut settings.navigation.destinations,
                Destination::label,
                |entry| entry.item == Destination::Settings,
                &indices,
                !matches!(group, PlacementGroup::SidebarOther),
                cx,
            )
            .filter_map(|(index, label, controls)| {
                let note = group.note(navigation.destinations[index].item);
                (group_matches
                    || matches(card, label)
                    || note.is_some_and(|note| matches(card, note)))
                .then(|| {
                    (
                        card,
                        SettingRow::new(label, controls)
                            .inline_note(note)
                            .render(cx)
                            .id(label),
                    )
                })
            })
            .peekable();
            if entries.peek().is_some() && !matches!(group, PlacementGroup::Bottom) {
                rows.push((card, group.strip(first_group, cx)));
                first_group = false;
            }
            rows.extend(entries);
        }

        rows.extend(
            [
                row(
                    Card::Home,
                    "首页刷新按钮",
                    "",
                    self.settings_toggle(
                        "home-refresh",
                        "首页刷新按钮",
                        settings.home_refresh,
                        |settings| &mut settings.home_refresh,
                        cx,
                    )
                    .into_any_element(),
                ),
                row(
                    Card::Home,
                    "首页滚动时隐藏刷新",
                    "",
                    self.settings_toggle(
                        "hide-top",
                        "首页滚动时隐藏刷新",
                        settings.hide_top_on_scroll,
                        |settings| &mut settings.hide_top_on_scroll,
                        cx,
                    )
                    .into_any_element(),
                ),
            ]
            .into_iter()
            .flatten(),
        );
        if navigation.layout == NavigationLayout::Bottom {
            rows.extend(row(
                Card::Home,
                "首页滚动时收起底栏",
                "",
                self.settings_toggle(
                    "hide-bottom",
                    "首页滚动时收起底栏",
                    settings.hide_bottom_on_scroll,
                    |settings| &mut settings.hide_bottom_on_scroll,
                    cx,
                )
                .into_any_element(),
            ));
        }

        let card = Card::HomeEntries;
        let reset_matches = reset_label(card).is_some_and(|label| matches(card, label));
        let only_one_visible = navigation
            .home_views
            .iter()
            .filter(|entry| entry.visible)
            .count()
            == 1;
        let indices: Vec<_> = (0..navigation.home_views.len()).collect();
        rows.extend(
            Self::placement_controls(
                &navigation.home_views,
                |settings| &mut settings.navigation.home_views,
                HomeTab::label,
                |entry| entry.visible && only_one_visible,
                &indices,
                true,
                cx,
            )
            .filter_map(|(_, label, controls)| {
                (reset_matches || matches(card, label))
                    .then(|| (card, SettingRow::new(label, controls).render(cx).id(label)))
            }),
        );

        rows.extend(row(
            Card::Library,
            "默认子页",
            "",
            choice(
                "mine-start-page",
                "默认子页",
                settings.mine_tabs().map(|tab| (tab, tab.label())),
                (mine_start, mine_start.label()),
                |view, tab, window, cx| {
                    view.edit_settings(window, cx, |settings| settings.navigation.mine_start = tab)
                },
                cx,
            )
            .into_any_element(),
        ));
        let library = settings
            .library
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                let label = entry.item.label();
                row(
                    Card::Library,
                    label,
                    "",
                    settings_switch(("library-setting", index), label, entry.visible, cx)
                        .on_change(cx.listener(move |view, &checked, window, cx| {
                            view.edit_settings(window, cx, |settings| {
                                settings.library[index].visible = checked
                            })
                        }))
                        .into_any_element(),
                )
            });
        rows.extend(library);
        rows
    }

    pub(super) fn navigation_reset(card: Card, cx: &Context<Self>) -> Option<AnyElement> {
        let label = reset_label(card)?;
        let (id, reset): (&str, fn(&mut Settings)) = match card {
            Card::NavigationEntries => ("reset-navigation", |settings| {
                settings.navigation.destinations = NavigationPrefs::default().destinations;
            }),
            Card::HomeEntries => ("reset-home-tabs", |settings| {
                settings.navigation.home_views = NavigationPrefs::default().home_views;
            }),
            _ => return None,
        };
        Some(
            Button::new(id)
                .secondary()
                .outline()
                .small()
                .h(rems(26. / 14.))
                .icon(IconName::RotateCcw)
                .label("恢复默认")
                .accessibility_label(label)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.edit_settings(window, cx, reset);
                }))
                .into_any_element(),
        )
    }

    fn placement_controls<'a, T: Copy + 'static>(
        entries: &'a [Placement<T>],
        entries_mut: fn(&mut Settings) -> &mut Vec<Placement<T>>,
        label: fn(T) -> &'static str,
        keep_visible: impl Fn(&Placement<T>) -> bool + 'a,
        indices: &'a [usize],
        reorder: bool,
        cx: &'a Context<Self>,
    ) -> impl Iterator<Item = (usize, &'static str, Div)> + 'a {
        indices.iter().enumerate().map(move |(position, &index)| {
            let entry = &entries[index];
            let title = label(entry.item);
            let toggle = settings_switch(
                ("visibility", index),
                format!("显示{title}"),
                entry.visible,
                cx,
            )
            .disabled(keep_visible(entry))
            .on_change(cx.listener(move |view, &checked, window, cx| {
                view.edit_settings(window, cx, |settings| {
                    entries_mut(settings)[index].visible = checked;
                });
            }));
            let controls = div()
                .flex()
                .items_center()
                .gap_2()
                .when(reorder, |controls| {
                    controls.children(
                        [
                            (-1, IconName::ArrowUp, "上移"),
                            (1, IconName::ArrowDown, "下移"),
                        ]
                        .map(|(step, icon, action)| {
                            let target = position
                                .checked_add_signed(step)
                                .and_then(|position| indices.get(position))
                                .copied();
                            let label = format!("{action} {title}");
                            Button::new((action, index))
                                .ghost()
                                .icon(icon)
                                .small()
                                .disabled(target.is_none())
                                .tooltip(label.clone())
                                .accessibility_label(label)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    if let Some(target) = target {
                                        view.edit_settings(window, cx, |settings| {
                                            entries_mut(settings).swap(index, target);
                                        });
                                    }
                                }))
                        }),
                    )
                })
                .child(toggle);
            (index, title, controls)
        })
    }
}
