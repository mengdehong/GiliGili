use super::*;
use crate::picker::{Choice, Picker};
use mobile_client::live::{self, Browse as Section, LiveArea};

#[derive(Clone, Copy)]
struct Directory {
    browser: Browser,
    areas: Stored<Vec<LiveArea>>,
    picker: Picker,
    request: Task,
    parent: Stored<Option<usize>>,
    error: Signal<bool>,
    loaded: Signal<bool>,
}

pub(super) fn page(browser: Browser) -> View {
    let d = Directory {
        browser,
        areas: stored(vec![]),
        picker: Picker::for_shell(browser.shell),
        request: Task::new(),
        parent: stored(None),
        error: signal(false),
        loaded: signal(false),
    };
    d.fetch();
    on_back_press(move || {
        d.back();
        true
    });
    on_host_event("giligili.key", move |e| {
        let Some(key) = e.as_str() else { return };
        if d.loaded.get_untracked() {
            d.picker.key(key, move || d.back(), move |i| d.choose(i));
        } else if key == "back" {
            d.back();
        } else if key == "ok" && d.error.get_untracked() {
            d.fetch();
        }
    });
    view().absolute().inset_0().child(
        when(d.loaded, move || {
            d.picker.view(move || d.back(), move |i| d.choose(i))
        })
        .otherwise(move || {
            crate::kit::status::pending_choices(
                browser.shell,
                "直播分区",
                "正在加载分区…",
                move || d.error.get().then(|| "直播分区暂时不可用".to_owned()),
                move || d.back(),
                ("重试", move || d.fetch()),
            )
        }),
    )
}

impl Directory {
    fn fetch(self) {
        self.error.set(false);
        self.browser.shell.load(
            self.request,
            Priority::Interactive,
            live::areas,
            move |result| match result {
                Ok(areas) if !areas.is_empty() => {
                    self.areas.replace(areas);
                    self.roots(None);
                    self.loaded.set(true);
                }
                _ => self.error.set(true),
            },
        );
    }

    fn current(self) -> Section {
        match self.browser.route.get_untracked() {
            Browse::Live(section, _) => section,
            _ => Section::Hot,
        }
    }

    fn roots(self, focus: Option<usize>) {
        self.parent.replace(None);
        let active = self.current();
        let mut items = vec![Choice::new("热门直播", "", active == Section::Hot)];
        self.areas.with(|areas| {
            items.extend(areas.iter().map(|a| {
                let selected = matches!(active, Section::Area { parent, .. } if parent == a.id);
                let detail = if a.children.is_empty() {
                    String::new()
                } else {
                    format!("{} 个分区", a.children.len())
                };
                Choice::new(a.name.clone(), detail, selected)
            }));
        });
        self.picker.set("直播分区", items, focus);
    }

    fn back(self) {
        if let Some(parent) = self.parent.get() {
            self.roots(Some(parent + 1));
        } else {
            self.browser.sheet.set(None);
        }
    }

    fn open(self, section: Section, name: String) {
        self.browser.sheet.set(None);
        self.browser.go(Browse::Live(section, name));
    }

    fn choose(self, index: usize) {
        if let Some(parent) = self.parent.get() {
            self.areas.with(|areas| {
                let Some(area) = areas.get(parent) else {
                    return;
                };
                let (child, label) = if index == 0 {
                    (None, area.name.clone())
                } else if let Some(child) = area.children.get(index - 1) {
                    (Some(child.id), child.name.clone())
                } else {
                    return;
                };
                self.open(
                    Section::Area {
                        parent: area.id,
                        child,
                    },
                    label,
                );
            })
        } else if index == 0 {
            self.open(Section::Hot, "热门".into());
        } else {
            let active = self.current();
            self.areas.with(|areas| {
                let Some(area) = areas.get(index - 1) else {
                    return;
                };
                let section = Section::Area {
                    parent: area.id,
                    child: None,
                };
                if area.children.is_empty() {
                    self.open(section, area.name.clone());
                    return;
                }
                self.parent.replace(Some(index - 1));
                let items = ui_nsh_widgets::browse::subareas(
                    area.children.iter().map(|c| (c.id, c.name.as_str())),
                )
                .map(|(child, label)| {
                    Choice::new(
                        label,
                        "",
                        active
                            == Section::Area {
                                parent: area.id,
                                child,
                            },
                    )
                })
                .collect();
                self.picker.set(area.name.clone(), items, None);
            });
        }
    }
}
