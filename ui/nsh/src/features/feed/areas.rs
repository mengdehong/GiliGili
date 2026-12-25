use super::*;
use crate::{
    kit::controls::icon_button,
    picker::{Choice, Picker},
    tokens,
};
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
            let ctx = browser.shell.ui_ctx;
            view()
                .absolute()
                .inset_0()
                .bg(rgb(tokens::BG))
                .pt(move || px(ctx.get().overscan_padding().top))
                .pl(move || px(ctx.get().overscan_padding().left))
                .pr(move || px(ctx.get().overscan_padding().right))
                .pb(move || px(ctx.get().overscan_padding().bottom))
                .child(icon_button(
                    ctx,
                    BACK,
                    "返回",
                    || false,
                    || false,
                    move || d.back(),
                ))
                .child(
                    when(d.error, move || {
                        notice(
                            "直播分区暂时不可用".into(),
                            Some(("重试", move || d.fetch())),
                        )
                    })
                    .otherwise(|| waiting("正在加载分区…")),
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
                let mut items = vec![Choice::new("全部", "", active == section)];
                items.extend(area.children.iter().map(|child| {
                    Choice::new(
                        child.name.clone(),
                        "",
                        active
                            == Section::Area {
                                parent: area.id,
                                child: Some(child.id),
                            },
                    )
                }));
                self.picker.set(area.name.clone(), items, None);
            });
        }
    }
}
