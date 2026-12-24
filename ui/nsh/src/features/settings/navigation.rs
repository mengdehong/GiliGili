//! One saved order for touch, keyboard and remote. The browser adopts the
//! new visible set when settings close, retaining content by page identity.
mod order;

use super::*;
use crate::{
    picker::{Choice, Picker},
    sidebar::Sidebar,
    tokens,
};
use mobile_client::{catalog::Home, preferences::navigation::Navigation};
use ui_model::navigation::Placement;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Tabs,
    Rail,
}

impl Group {
    fn title(self) -> &'static str {
        match self {
            Self::Tabs => "首页栏目",
            Self::Rail => "导航栏入口",
        }
    }

    fn entries(self, nav: &Navigation, shell: Shell) -> Vec<Entry> {
        match self {
            Self::Tabs => nav
                .home_views
                .iter()
                .map(|e| Entry {
                    item: Item::Tab(e.item),
                    visible: e.visible,
                    can_toggle: Placement::can_toggle(&nav.home_views, e.item),
                    startup: nav.home_start == e.item,
                })
                .collect(),
            Self::Rail => nav
                .destinations
                .iter()
                .filter(|e| e.item.movable() && shell.supports(e.item))
                .map(|e| Entry {
                    item: Item::Link(e.item),
                    visible: e.visible,
                    can_toggle: e.item.can_hide(),
                    startup: e.item.section() == Some(nav.home_start),
                })
                .collect(),
        }
    }

    fn reset(self, nav: &mut Navigation) {
        let defaults = Navigation::default();
        match self {
            Self::Tabs => {
                nav.home_views = defaults.home_views;
                nav.home_start = defaults.home_start;
            }
            Self::Rail => nav.destinations = defaults.destinations,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Main,
    Start,
    Order(Group),
    Restore(Group),
    Width(Sidebar),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Item {
    Tab(Home),
    Link(Primary),
}

impl Item {
    fn label(self) -> &'static str {
        match self {
            Self::Tab(tab) => tab.label(),
            Self::Link(item) => item.label(),
        }
    }

    fn id(self) -> String {
        match self {
            Self::Tab(tab) => format!("nav-tab-{}", tab as usize),
            Self::Link(item) => format!("nav-link-{}", item as usize),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Entry {
    item: Item,
    visible: bool,
    can_toggle: bool,
    startup: bool,
}

impl Entry {
    fn detail(self) -> &'static str {
        match self {
            Self { startup: true, .. } => "启动页",
            Self {
                can_toggle: false, ..
            } => "始终显示",
            _ => "",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Panel {
    step: Signal<Option<Step>>,
    picker: Picker,
    rows: Signal<Vec<Entry>>,
    focus: Signal<usize>,
    list: ElementRef,
    reveal: Task,
}

impl Panel {
    pub(super) fn new(shell: Shell) -> Self {
        Self {
            step: signal(None),
            picker: Picker::for_shell(shell),
            rows: signal(vec![]),
            focus: signal(0),
            list: element_ref(),
            reveal: Task::new(),
        }
    }

    pub(super) fn open(self) -> bool {
        self.step.get().is_some()
    }

    fn select(self, index: usize) {
        self.focus.set(index);
        self.reveal.start(async move {
            next_frame().await;
            self.list
                .scroll_to_index(index as u32, Percentage(0.5), px(0.), false);
        });
    }
}

fn start_choices(nav: &Navigation, phone: bool) -> Vec<Home> {
    if phone {
        Home::ALL.to_vec()
    } else {
        nav.start_choices().collect()
    }
}

fn widths(side: Sidebar, current: Option<u16>, tv: bool) -> Vec<Option<u16>> {
    let presets: &[u16] = match side {
        Sidebar::Navigation => &[104, 110, 120, 132, 144],
        Sidebar::Detail if tv => &[312, 320, 360, 400, 440, 480],
        Sidebar::Detail => &[240, 280, 320, 360, 400, 440, 480],
        Sidebar::Fullscreen => &[320, 340, 360, 380, 400, 440, 480, 520],
    };
    let mut options = vec![None];
    options.extend(presets.iter().copied().map(Some));
    if let Err(i) = options.binary_search(&current) {
        options.insert(i, current);
    }
    options
}

fn width_label(side: Sidebar, width: Option<u16>) -> String {
    match width {
        None if side == Sidebar::Navigation => "仅图标".into(),
        None => "自动".into(),
        Some(n) => n.to_string(),
    }
}

impl Editor {
    pub(super) fn open_navigation(self) {
        self.message.set(String::new());
        self.show_navigation(
            if self.shell.family == UiFamily::Phone {
                Step::Start
            } else {
                Step::Main
            },
            0,
        );
    }

    fn show_navigation(self, step: Step, focus: usize) {
        let panel = self.navigation;
        panel.reveal.cancel();
        let phone = self.shell.family == UiFamily::Phone;
        self.shell.preferences.with_untracked(|prefs| {
            let nav = &prefs.navigation;
            let picker = panel.picker;
            match step {
                Step::Main => {
                    let mut items = vec![
                        Choice::new("启动时打开", nav.home_start.label(), false),
                        Choice::new(
                            Group::Tabs.title(),
                            format!("显示 {} 个", nav.tabs().count()),
                            false,
                        ),
                    ];
                    if !phone {
                        let rail = nav
                            .primary()
                            .filter(|&item| item == Primary::Account || self.shell.supports(item))
                            .count();
                        items.push(Choice::new(
                            Group::Rail.title(),
                            format!("显示 {rail} 个"),
                            false,
                        ));
                        items.extend(Sidebar::ALL.map(|side| {
                            Choice::new(
                                side.title(),
                                width_label(side, side.value(prefs.sidebars)),
                                false,
                            )
                        }));
                    }
                    picker.set("首页与导航", items, Some(focus));
                }
                Step::Width(side) => {
                    let current = side.value(prefs.sidebars);
                    let choices = widths(side, current, self.shell.tv)
                        .into_iter()
                        .map(|width| Choice::new(width_label(side, width), "", width == current))
                        .collect();
                    picker.set(side.title(), choices, None);
                }
                Step::Start => {
                    let items = start_choices(nav, phone)
                        .into_iter()
                        .map(|tab| Choice::new(tab.label(), "", tab == nav.home_start))
                        .collect();
                    picker.set("启动时打开", items, None);
                }
                Step::Restore(group) => {
                    picker.set(
                        format!("恢复默认{}？", group.title()),
                        vec![
                            Choice::new("取消", "", false),
                            Choice::new(
                                "恢复默认",
                                if group == Group::Tabs {
                                    "包含启动页"
                                } else {
                                    "不改变导航位置"
                                },
                                false,
                            ),
                        ],
                        Some(0),
                    );
                }
                Step::Order(group) => {
                    let entries = group.entries(nav, self.shell);
                    let index = focus.min(entries.len());
                    panel.rows.set(entries);
                    panel.select(index);
                }
            }
        });
        panel.step.set(Some(step));
    }

    pub(super) fn navigation_back(self) {
        if self.busy.get_untracked() {
            return;
        }
        let panel = self.navigation;
        if self.message.with_untracked(|text| text != "已保存") {
            self.message.set(String::new());
        }
        match panel.step.get_untracked() {
            Some(Step::Main) | None => {
                panel.reveal.cancel();
                panel.step.set(None);
            }
            Some(Step::Start) if self.shell.family == UiFamily::Phone => panel.step.set(None),
            Some(Step::Start) => self.show_navigation(Step::Main, 0),
            Some(Step::Width(side)) => self.show_navigation(Step::Main, 3 + side as usize),
            Some(Step::Order(Group::Tabs)) => self.show_navigation(Step::Main, 1),
            Some(Step::Order(Group::Rail)) => self.show_navigation(Step::Main, 2),
            Some(Step::Restore(group)) => {
                self.show_navigation(Step::Order(group), panel.focus.get_untracked())
            }
        }
    }

    fn choose_navigation(self, index: usize) {
        if self.busy.get_untracked() {
            return;
        }
        let Some(step) = self.navigation.step.get_untracked() else {
            return;
        };
        let phone = self.shell.family == UiFamily::Phone;
        let mut prefs = self.shell.preferences.get_untracked();
        let nav = &mut prefs.navigation;
        match step {
            Step::Main => {
                let next = match index {
                    0 => Step::Start,
                    1 => Step::Order(Group::Tabs),
                    2 if !phone => Step::Order(Group::Rail),
                    3.. if !phone => {
                        let Some(&side) = Sidebar::ALL.get(index - 3) else {
                            return;
                        };
                        Step::Width(side)
                    }
                    _ => return,
                };
                return self.show_navigation(next, 0);
            }
            Step::Start => {
                let Some(tab) = start_choices(nav, phone).get(index).copied() else {
                    return;
                };
                if !nav.start_choices().any(|t| t == tab) {
                    nav.toggle_home(tab);
                }
                nav.home_start = tab;
            }
            Step::Width(side) => {
                let Some(&value) =
                    widths(side, side.value(prefs.sidebars), self.shell.tv).get(index)
                else {
                    return;
                };
                side.set(&mut prefs.sidebars, value);
            }
            Step::Restore(group) if index == 1 => {
                group.reset(nav);
                return self
                    .persist_then(prefs, move || self.show_navigation(Step::Order(group), 0));
            }
            Step::Restore(_) => return self.navigation_back(),
            Step::Order(_) => return,
        }
        self.persist_then(prefs, move || self.navigation_back());
    }

    fn edit_navigation(self, group: Group, index: usize, delta: isize) {
        if self.busy.get_untracked() {
            return;
        }
        let panel = self.navigation;
        let row = |i: usize| panel.rows.with_untracked(|entries| entries.get(i).copied());
        let Some(entry) = row(index) else {
            if delta == 0 {
                panel.focus.set(panel.rows.with_untracked(Vec::len));
                self.show_navigation(Step::Restore(group), 0);
            }
            return;
        };
        let Some(to) = index.checked_add_signed(delta) else {
            return;
        };
        let Some(other) = row(to) else { return };
        let mut prefs = self.shell.preferences.get_untracked();
        let nav = &mut prefs.navigation;
        if delta == 0 {
            if !entry.can_toggle {
                self.message.set(
                    if group == Group::Tabs {
                        "至少保留一个栏目"
                    } else {
                        "搜索始终显示"
                    }
                    .into(),
                );
                return;
            }
            match entry.item {
                Item::Tab(tab) => nav.toggle_home(tab),
                Item::Link(item) => nav.toggle_destination(item),
            }
        } else {
            match (entry.item, other.item) {
                (Item::Tab(source), Item::Tab(target)) => nav.move_home(source, target),
                (Item::Link(source), Item::Link(target)) => nav.move_destination(source, target),
                _ => return,
            }
        }
        self.persist_then(prefs, move || self.show_navigation(Step::Order(group), to));
    }

    pub(super) fn navigation_key(self, key: &str) {
        if self.busy.get_untracked() {
            return;
        }
        let panel = self.navigation;
        let Some(Step::Order(group)) = panel.step.get_untracked() else {
            panel.picker.key(
                key,
                || self.navigation_back(),
                |i| self.choose_navigation(i),
            );
            return;
        };
        let at = panel.focus.get_untracked();
        let end = panel.rows.with_untracked(Vec::len);
        match key {
            "back" => self.navigation_back(),
            "up" => panel.select(at.saturating_sub(1)),
            "down" => panel.select((at + 1).min(end)),
            "pageUp" => panel.select(0),
            "pageDown" => panel.select(end),
            "left" => self.edit_navigation(group, at, -1),
            "right" => self.edit_navigation(group, at, 1),
            "ok" | "toggle" => self.edit_navigation(group, at, 0),
            _ => {}
        }
    }

    pub(super) fn navigation_view(self) -> View {
        let ctx = self.shell.ui_ctx;
        let panel = self.navigation;
        view()
            .test_id("navigation-settings")
            .absolute()
            .inset_0()
            .child(dynamic(move || match panel.step.get() {
                Some(Step::Order(group)) => self.order_view(group),
                _ => panel.picker.view(
                    move || self.navigation_back(),
                    move |i| self.choose_navigation(i),
                ),
            }))
            .child(dynamic(move || {
                let message = self.message.get();
                if message.is_empty() || message == "已保存" {
                    return None;
                }
                Some(
                    view()
                        .absolute()
                        .top(move || px(ctx.get().overscan_padding().top + tokens::space::SM))
                        .left(move || px(ctx.get().overscan_padding().left + tokens::space::MD))
                        .rounded(px(tokens::radius::MD))
                        .bg(rgb(tokens::SELECTION))
                        .border_1()
                        .border_color(rgb(tokens::ACCENT))
                        .px(px(tokens::space::MD))
                        .py(px(tokens::space::SM))
                        .pointer_events(PointerEvents::None)
                        .child(label(message, 15., tokens::INK)),
                )
            }))
    }
}
