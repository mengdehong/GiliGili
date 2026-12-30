//! One saved order for touch, keyboard and remote. The browser adopts the
//! new visible set when settings close, retaining content by page identity.
mod order;

use super::*;
use crate::{
    picker::{Choice, Picker},
    sidebar::Sidebar,
    tokens,
};
use nsh_client::{catalog::Home, preferences::navigation::Navigation};
use ui_model::navigation::Placement;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    Tabs,
    Rail,
    PhoneBar,
}

impl Group {
    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Tabs => "settings-home-tabs",
            Self::Rail => "settings-rail-order",
            Self::PhoneBar => "settings-phone-bar",
        }
    }

    pub(super) fn summary(self, prefs: &Preferences, shell: Shell) -> String {
        let count = match self {
            Self::PhoneBar => {
                2 + prefs
                    .navigation
                    .phone_visible_count(|item| shell.supports_phone(item))
            }
            Self::Tabs | Self::Rail => self
                .entries(&prefs.navigation, shell)
                .iter()
                .filter(|item| item.visible)
                .count(),
        };
        format!("显示 {count} 个")
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Tabs => "首页栏目",
            Self::Rail => "导航栏入口",
            Self::PhoneBar => "底部栏入口",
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
            Self::PhoneBar => nav
                .phone_destinations
                .iter()
                .filter(|e| shell.supports_phone(e.item))
                .map(|e| Entry {
                    item: Item::Link(e.item),
                    visible: e.visible,
                    can_toggle: e.item.phone_can_hide(),
                    startup: false,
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
            Self::PhoneBar => nav.reset_phone_destinations(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Start,
    Order(Group),
    Width(Sidebar),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Item {
    Tab(Home),
    Link(Primary),
}

impl Item {
    fn label(self, group: Group) -> &'static str {
        match self {
            Self::Tab(tab) => tab.label(),
            Self::Link(Primary::Social) if group == Group::PhoneBar => "动态",
            Self::Link(Primary::Downloads) if group == Group::PhoneBar => "离线缓存",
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
    step: Signal<Step>,
    picker: Picker,
    rows: Signal<Vec<Entry>>,
    focus: Signal<usize>,
    list: ElementRef,
    reveal: Task,
}

impl Panel {
    pub(super) fn new(shell: Shell) -> Self {
        Self {
            step: signal(Step::Start),
            picker: Picker::for_shell(shell),
            rows: signal(vec![]),
            focus: signal(0),
            list: element_ref(),
            reveal: Task::new(),
        }
    }

    pub(super) fn reset(self) {
        self.reveal.cancel();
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

pub(super) fn width_label(side: Sidebar, width: Option<u16>) -> String {
    match width {
        None if side == Sidebar::Navigation => "仅图标".into(),
        None => "自动".into(),
        Some(n) => n.to_string(),
    }
}

impl Editor {
    pub(super) fn open_navigation(self) {
        self.message.set(String::new());
        self.show_navigation(Step::Start, 0);
    }

    pub(super) fn open_width(self, side: Sidebar) {
        self.show_navigation(Step::Width(side), 0)
    }

    pub(super) fn open_order(self, group: Group) {
        self.show_navigation(Step::Order(group), 0)
    }

    fn show_navigation(self, step: Step, focus: usize) {
        let panel = self.navigation;
        panel.reveal.cancel();
        let phone = self.shell.family == UiFamily::Phone;
        self.shell.preferences.with_untracked(|prefs| {
            let nav = &prefs.navigation;
            let picker = panel.picker;
            match step {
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
                Step::Order(group) => {
                    let entries = group.entries(nav, self.shell);
                    let index = focus.min(entries.len());
                    panel.rows.set(entries);
                    panel.select(index);
                }
            }
        });
        panel.step.set(step);
        self.open_overlay(Overlay::Navigation);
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
            Step::Start | Step::Order(_) | Step::Width(_) => {
                self.close_overlay();
            }
        }
    }

    fn choose_navigation(self, index: usize) {
        if self.busy.get_untracked() {
            return;
        }
        let step = self.navigation.step.get_untracked();
        let phone = self.shell.family == UiFamily::Phone;
        let mut prefs = self.shell.preferences.get_untracked();
        let nav = &mut prefs.navigation;
        match step {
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
                let mut prefs = self.shell.preferences.get_untracked();
                group.reset(&mut prefs.navigation);
                self.persist_then(prefs, move || self.show_navigation(Step::Order(group), 0));
            }
            return;
        };
        let Some(to) = settings::destination(index, delta, panel.rows.with_untracked(Vec::len))
        else {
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
            match (group, entry.item) {
                (Group::PhoneBar, Item::Link(item)) => {
                    if !nav.toggle_phone_destination(item, |p| self.shell.supports_phone(p)) {
                        self.message.set("底部栏最多显示 5 项".into());
                        return;
                    }
                }
                (_, Item::Tab(tab)) => nav.toggle_home(tab),
                (_, Item::Link(item)) => nav.toggle_destination(item),
            }
        } else {
            match (group, entry.item, other.item) {
                (Group::PhoneBar, Item::Link(source), Item::Link(target)) => {
                    nav.move_phone_destination(source, target)
                }
                (_, Item::Tab(source), Item::Tab(target)) => nav.move_home(source, target),
                (_, Item::Link(source), Item::Link(target)) => nav.move_destination(source, target),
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
        let Step::Order(group) = panel.step.get_untracked() else {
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
            .test_id(if self.shell.family == UiFamily::Phone {
                "navigation-settings"
            } else {
                "navigation-picker"
            })
            .absolute()
            .inset_0()
            .child(dynamic(move || match panel.step.get() {
                Step::Order(group) => self.order_view(group),
                Step::Start | Step::Width(_) => panel.picker.view(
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
                        .bg(tokens::SELECTION)
                        .border_1()
                        .border_color(tokens::ACCENT)
                        .px(px(tokens::space::MD))
                        .py(px(tokens::space::SM))
                        .pointer_events(PointerEvents::None)
                        .child(label(message, 15., tokens::INK)),
                )
            }))
    }
}
