//! Navigate the displayed list without replacing the playlist or mounting
//! a second grid. The picker owns focus until the user accepts a target.
use super::*;
use crate::picker::{Choice, Picker, Prompt, filter_dialog};
use nsh_client::playlist::lookup::{Index, groups};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Closed,
    Browse,
    Edit,
    Searching,
}

#[derive(Clone)]
enum Action {
    Edit,
    Current(usize),
    Group(Range<usize>),
    Play(usize),
}

struct Directory {
    index: Arc<Index>,
    tab: Tab,
    current: Option<usize>,
    matches: Option<Vec<usize>>,
    page: Range<usize>,
    parents: Vec<(Range<usize>, usize)>,
    actions: Vec<Action>,
}

impl Directory {
    fn row(&self, at: usize) -> usize {
        self.matches.as_ref().map_or(at, |results| results[at])
    }

    fn number(&self, row: usize) -> String {
        let number = self.index.entry(row).map_or(row + 1, |e| e.number);
        match self.index.as_ref() {
            Index::Parts(detail) if detail.series().is_none() => format!("P{number}"),
            _ => format!("#{number}"),
        }
    }

    fn choices(&mut self) -> (String, Vec<Choice>) {
        let filtering = self.matches.is_some();
        let total = self.matches.as_ref().map_or(self.index.len(), Vec::len);
        let title = if filtering {
            format!("{} · 匹配 {total} 项", self.tab.label())
        } else {
            format!("{} · 共 {total} 项", self.tab.label())
        };
        let mut items = Vec::new();
        self.actions.clear();
        if self.parents.is_empty() {
            let prompt = if filtering {
                "重新查找"
            } else {
                "输入编号或标题"
            };
            let detail = if filtering && total == 0 {
                "没有匹配项"
            } else {
                "仅在本列表"
            };
            items.push(Choice::new(prompt, detail, false));
            self.actions.push(Action::Edit);
            if !filtering && let Some(row) = self.current {
                items.push(Choice::new("定位当前播放", self.number(row), false));
                self.actions.push(Action::Current(row));
            }
        }
        for range in groups(self.page.clone()) {
            let row = self.row(range.start);
            if range.len() > 1 {
                let label = if filtering {
                    format!("结果 {} – {}", range.start + 1, range.end)
                } else {
                    format!("{} – {}", self.number(row), self.number(range.end - 1))
                };
                items.push(Choice::new(label, "选择范围  ›", false));
                self.actions.push(Action::Group(range));
                continue;
            }
            let Some(entry) = self.index.entry(row) else {
                continue;
            };
            let current = self.current == Some(row);
            let title = format!("{}   {}", self.number(row), entry.title);
            items.push(Choice::new(
                title,
                if current { "当前" } else { "" },
                current,
            ));
            self.actions.push(Action::Play(row));
        }
        (title, items)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Locator {
    mode: Signal<Mode>,
    picker: Picker,
    directory: Stored<Option<Directory>>,
    field: ElementRef,
    query: Signal<String>,
    failed: Signal<bool>,
    search: Task,
}

impl Locator {
    pub(super) fn new(shell: Shell) -> Self {
        Self {
            mode: signal(Mode::Closed),
            picker: Picker::for_shell(shell),
            directory: stored(None),
            field: element_ref(),
            query: signal(String::new()),
            failed: signal(false),
            search: Task::new(),
        }
    }

    pub(super) fn visible(self) -> bool {
        self.mode.get() != Mode::Closed
    }

    fn show(self, focus: usize) {
        let Some((title, options)) = self.directory.with(|d| Some(d.as_mut()?.choices())) else {
            return;
        };
        self.picker.set(title, options, Some(focus));
        self.mode.set(Mode::Browse);
    }

    fn close(self) {
        self.search.cancel();
        self.directory.replace(None);
        self.query.set(String::new());
        self.mode.set(Mode::Closed);
    }

    pub(super) fn back(self) -> bool {
        match self.mode.get_untracked() {
            Mode::Closed => return false,
            Mode::Edit | Mode::Searching => {
                self.search.cancel();
                self.show(0);
            }
            Mode::Browse => {
                let previous = self.directory.with(|d| {
                    let d = d.as_mut()?;
                    if let Some((page, focus)) = d.parents.pop() {
                        d.page = page;
                        Some(focus)
                    } else if d.matches.take().is_some() {
                        d.page = 0..d.index.len();
                        Some(0)
                    } else {
                        None
                    }
                });
                if let Some(focus) = previous {
                    self.show(focus);
                } else {
                    self.close();
                }
            }
        }
        true
    }

    fn submit(self, shell: Shell, text: &str) {
        if self.mode.get_untracked() != Mode::Edit {
            return;
        }
        let term: String = text.trim().chars().take(80).collect();
        if term.is_empty() {
            self.back();
            return;
        }
        let Some(index) = self.directory.with(|d| d.as_ref().map(|d| d.index.clone())) else {
            return;
        };
        self.failed.set(false);
        self.mode.set(Mode::Searching);
        shell.load(
            self.search,
            Priority::Interactive,
            move |_| Ok(index.search(&term)),
            move |result| {
                let Ok(matches) = result else {
                    self.failed.set(true);
                    self.mode.set(Mode::Edit);
                    return;
                };
                let first = usize::from(!matches.is_empty());
                self.directory.with(|d| {
                    if let Some(d) = d {
                        d.page = 0..matches.len();
                        d.matches = Some(matches);
                        d.parents.clear();
                    }
                });
                self.show(first);
            },
        );
    }

    fn choose(self, details: Details, option: usize) {
        if self.mode.get_untracked() != Mode::Browse {
            return;
        }
        let Some((action, tab)) = self.directory.with(|d| {
            let d = d.as_ref()?;
            Some((d.actions.get(option)?.clone(), d.tab))
        }) else {
            return;
        };
        match action {
            Action::Edit => {
                self.failed.set(false);
                self.mode.set(Mode::Edit);
            }
            Action::Group(range) => {
                self.directory.with(|d| {
                    if let Some(d) = d {
                        d.parents.push((d.page.clone(), option));
                        d.page = range;
                    }
                });
                self.show(0);
            }
            Action::Current(row) | Action::Play(row) => {
                self.close();
                let row = row + details.episode_offset(tab);
                let details = if untracked(|| details.dual() && details.split.bottom.get() == tab) {
                    details.lower_pane()
                } else {
                    details
                };
                if details.tab.get_untracked() != tab || row >= details.count() {
                    return;
                }
                details.focus.set(Focus::Row(row));
                details
                    .panel
                    .scroll_to_index(row as u32, Percentage(0.4), px(0.), false);
                if matches!(action, Action::Play(_)) {
                    details.choose(row);
                }
            }
        }
    }
}

impl Details {
    pub(super) fn open_locator(self, edit: bool) -> bool {
        if self.inspector_hidden() || self.player.selecting() || self.player.showing_story() {
            return false;
        }
        let tab = self.tab.get_untracked();
        let data = self.data.get();
        let index = match tab {
            Tab::Queue => {
                let Some(index) = self
                    .nav
                    .playlist
                    .queue
                    .with(|q| q.as_ref().map(Index::queue))
                else {
                    return false;
                };
                index
            }
            Tab::Parts => Index::Parts(data),
            Tab::Collection => Index::Collection(data, self.player.collection_order()),
            Tab::Seasons => Index::Seasons(data),
            _ => return false,
        };
        let len = index.len();
        if len < 2 {
            return false;
        }
        let current = self.active_episode(tab).filter(|i| *i < len);
        let locator = self.locator;
        locator.directory.replace(Some(Directory {
            index: Arc::new(index),
            tab,
            current,
            matches: None,
            page: 0..len,
            parents: Vec::new(),
            actions: Vec::new(),
        }));
        locator.failed.set(false);
        locator.show(0);
        if edit {
            locator.mode.set(Mode::Edit);
        }
        true
    }

    pub(super) fn active_episode(self, tab: Tab) -> Option<usize> {
        let data = self.data.get();
        match tab {
            Tab::Queue => self.nav.playlist.queue_position().map(|(row, _)| row),
            Tab::Collection => data
                .collection_index(self.player.part.get())
                .map(|index| self.collection_position(index)),
            Tab::Seasons => data.series()?.active_season(),
            Tab::Parts => data.series().map_or_else(
                || {
                    let part = self.player.part.get();
                    data.video.parts.iter().position(|p| p.number == part)
                },
                |s| Some(s.active_index()),
            ),
            _ => None,
        }
    }

    pub(super) fn locator_button(self, compact: bool) -> View {
        let tv = self.shell.tv;
        let size = if tv {
            48.
        } else if compact && self.shell.policy_untracked().is_tablet() {
            ui_model::design::TOOLBAR_BUTTON
        } else {
            44.
        };
        let press = move || {
            self.shell.keys.set(false);
            self.open_locator(false);
        };
        let tab = self.tab.get_untracked();
        if compact && (tab == Tab::Queue || self.phone_collection(tab)) {
            return crate::kit::controls::sized_icon_button(
                self.shell.ui_ctx,
                SEARCH,
                if tab == Tab::Queue {
                    "查找队列"
                } else {
                    "查找合集"
                },
                size,
                || false,
                || false,
                press,
            )
            .test_id("find-episode");
        }
        let count = self.count().saturating_sub(self.episode_offset(tab));
        let name = if tab == Tab::Parts && self.shell.policy_untracked().is_tablet() {
            if self.data.get().series().is_some() {
                "分集"
            } else {
                "分 P"
            }
        } else {
            tab.label()
        };
        let title = format!("查找{name}");
        let font = if tv { 16. } else { 14. };
        view()
            .test_id("find-episode")
            .h(px(size))
            .flex_none()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .px(px(if compact { 5. } else { 16. }))
            .role(AccessibilityRole::Button)
            .label(title.clone())
            .hover(|v| v.bg(RAISED))
            .on_press(press)
            .child(icon(SEARCH, font + 3., || ACCENT.rgba()))
            .child((!compact).then(|| label(title, font, ACCENT)))
            .child(
                label(
                    move || {
                        self.active_episode(tab).map_or_else(
                            || format!("共 {count} 项"),
                            |row| format!("{} / {count}", row + 1),
                        )
                    },
                    font,
                    MUTED,
                )
                .when(!compact, |v| v.flex_1()),
            )
            .child(
                (!compact && self.shell.policy_untracked().input.is_dpad_remote())
                    .then(|| label("菜单键", 14., MUTED)),
            )
    }

    pub(super) fn locator_key(self, key: &str) -> bool {
        let locator = self.locator;
        match locator.mode.get_untracked() {
            Mode::Closed => return false,
            Mode::Browse => locator.picker.key(
                key,
                || {
                    locator.back();
                },
                |i| locator.choose(self, i),
            ),
            Mode::Edit if key == "ok" && self.shell.caps.fullscreen_input => locator.field.focus(),
            Mode::Edit if key == "ok" => locator.submit(self.shell, &locator.query.get_untracked()),
            _ => {}
        }
        true
    }

    pub(super) fn locator_layer(self) -> impl IntoElement {
        let locator = self.locator;
        let back = move || {
            locator.back();
        };
        dynamic(move || match locator.mode.get() {
            Mode::Closed => None,
            Mode::Browse => Some(
                locator
                    .picker
                    .view(back, move |i| locator.choose(self, i))
                    .test_id("episode-locator"),
            ),
            Mode::Edit => Some(filter_dialog(
                self.shell,
                locator.query,
                "episode-query",
                Prompt::Episode(locator.field),
                move || {
                    if locator.failed.get() {
                        "暂时无法查找，请重试"
                    } else {
                        "支持 #12 或多个关键词"
                    }
                },
                back,
                move |s| locator.submit(self.shell, s),
            )),
            Mode::Searching => Some(
                view()
                    .absolute()
                    .inset_0()
                    .bg(rgb(0).opacity(0.6))
                    .on_press(back)
                    .child(Notice::Loading.panel(self.shell.ui_ctx, "正在查找…", None)),
            ),
        })
    }
}
