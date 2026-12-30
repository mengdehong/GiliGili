use super::*;
use crate::kit::tabs::{Swipe, phone_swipe_tabs};
pub(super) use ui_model::settings::SettingsCategory as Section;
use ui_model::settings::SettingsSection as Page;

impl Category {
    pub(super) fn page(self) -> Page {
        match self {
            Self::Accounts => Page::Accounts,
            Self::Appearance => Page::Appearance,
            Self::Playback => Page::Playback,
            Self::Danmaku => Page::Danmaku,
            Self::Subtitles => Page::Subtitles,
            Self::Content => Page::Content,
            Self::System => Page::General,
            Self::Detail(detail) => detail.parent().page(),
        }
    }
}

impl From<Page> for Category {
    fn from(page: Page) -> Self {
        match page {
            Page::Accounts => Self::Accounts,
            Page::Appearance => Self::Appearance,
            Page::Playback => Self::Playback,
            Page::Danmaku => Self::Danmaku,
            Page::Subtitles => Self::Subtitles,
            Page::Content => Self::Content,
            Page::General | Page::Shortcuts | Page::NetworkData => Self::System,
        }
    }
}

fn id(section: Section) -> &'static str {
    match section {
        Section::Accounts => "settings-account",
        Section::Appearance => "settings-cat-1",
        Section::Viewing => "settings-viewing",
        Section::Content => "settings-content",
        Section::System => "settings-cat-4",
    }
}

fn tab_id(page: Page) -> &'static str {
    match page {
        Page::Playback => "settings-cat-0",
        Page::Danmaku => "settings-cat-2",
        Page::Subtitles => "settings-cat-3",
        _ => id(page.category()),
    }
}

impl Editor {
    pub(super) fn select(self, cat: Category) {
        if self.busy.get_untracked() {
            return;
        }
        self.origins.with(Vec::clear);
        self.show(cat);
    }

    pub(super) fn show(self, cat: Category) {
        self.restore.cancel();
        self.highlight.set(None);
        let page = cat.page();
        if self.shell.family != UiFamily::Phone && page.category() == Section::Viewing {
            self.viewing.replace(page);
        }
        if cat != Category::Detail(Detail::WebDav) {
            self.backup.clear();
        }
        self.category.set(cat);
        self.cdn.clear();
        self.network.enter(self.shell, cat);
        self.diagnostics.enter(self.shell, cat);
        self.copy_task.cancel();
        self.copied.set(None);
        self.message.set(String::new());
        if let Some(first) = cat
            .items(self.shell.policy_untracked().experience)
            .find(|&item| self.visible(item))
        {
            self.focus_item(first);
        } else if matches!(cat, Category::Detail(_)) {
            self.focus.set(FocusArea::Parent);
        }
        self.list.scroll_to_offset(px(0.), false);
    }

    fn open_section(self, section: Section) {
        self.select(section.target(self.viewing.get()).into());
    }

    fn sections(self) -> impl Iterator<Item = Section> {
        Section::ALL
            .into_iter()
            .filter(move |section| *section != Section::Accounts || self.shell.caps.secure_storage)
    }

    pub(super) fn categories(self, rail: bool) -> View {
        let index = move |section| self.sections().position(|s| s == section);
        settings::categories(
            self.shell.ui_ctx,
            self.sections()
                .map(|section| settings::Tab {
                    id: id(section),
                    label: section.label(),
                })
                .collect(),
            rail,
            move || index(self.category.get().page().category()).unwrap_or_default(),
            move || match self.focus.get() {
                FocusArea::Category(section) if self.focused(FocusArea::Category(section)) => {
                    index(section)
                }
                _ => None,
            },
            move |i| {
                if let Some(section) = self.sections().nth(i) {
                    self.shell.note_touch_input();
                    self.open_section(section);
                }
            },
        )
    }

    pub(super) fn section_tabs(self, section: Section) -> &'static [Page] {
        if section == Section::System || self.shell.family == UiFamily::Phone {
            &[]
        } else {
            section.tabs()
        }
    }

    fn tabs(self, section: Section) -> View {
        let pages = self.section_tabs(section);
        settings::tabs(
            self.shell.ui_ctx,
            pages.iter().map(|&page| settings::Tab {
                id: tab_id(page),
                label: page.label(),
            }),
            move |i| self.category.get() == Category::from(pages[i]),
            move |i| self.focused(FocusArea::Tab(pages[i].into())),
            move |i| {
                self.shell.note_touch_input();
                self.select(pages[i].into())
            },
        )
    }

    fn section_container(self) -> View {
        phone_swipe_tabs(self.shell, move |direction| {
            let section = self.category.get_untracked().page().category();
            if self.overlay.get_untracked().is_none()
                && let Some(next) = direction.neighbor(self.sections(), section)
            {
                self.open_section(next);
            }
        })
    }

    pub(super) fn settings_body(self) -> View {
        let ctx = self.shell.ui_ctx;
        let tabs = computed(move || {
            let category = self.category.get();
            let section = category.page().category();
            (!matches!(category, Category::Detail(_)) && !self.section_tabs(section).is_empty())
                .then_some(section)
        });
        self.section_container()
            .map(crate::kit::transition::changes(
                ctx,
                move || self.category.get(),
                move |old, new| {
                    let position = |category: &Category| {
                        let page = category.page();
                        let section = page.category();
                        (
                            self.sections().position(|s| s == section),
                            self.section_tabs(section).iter().position(|p| *p == page),
                            matches!(category, Category::Detail(_)),
                        )
                    };
                    crate::kit::transition::ordered(&position(old), &position(new))
                },
            ))
            .flex_1()
            .min_h_0()
            .items_center()
            .min_w_0()
            .when(self.shell.family == UiFamily::LargeScreen, |body| {
                body.pr(move || px(ctx.get().overscan_padding().right))
            })
            .pb(move || px(ctx.get().overscan_padding().bottom))
            .child(settings::detail(
                move || self.detail_width(),
                move || self.overlay.get().is_none(),
                dynamic(move || match self.category.get() {
                    Category::Detail(page) => Some(self.detail_header(page)),
                    _ => tabs.get().map(|section| self.tabs(section)),
                }),
                self.list,
                self.offset,
                move || self.shell.note_touch_input(),
                dynamic(move || self.settings_group(self.category.get())),
            ))
    }

    pub(super) fn large_key(self, key: &str, mut focus: FocusArea) -> bool {
        if let FocusArea::Item(item) = focus
            && matches!(key, "left" | "right" | "up" | "down")
            && let Some((items, at)) = self.grouped_row(item)
        {
            let last = items.len() - 1;
            match key {
                "up" => focus = FocusArea::Item(items[0]),
                "down" => focus = FocusArea::Item(items[last]),
                "left" if at == 0 => {}
                _ => {
                    self.focus_item(
                        items[if key == "left" {
                            at - 1
                        } else {
                            (at + 1).min(last)
                        }],
                    );
                    return true;
                }
            }
        }
        match (focus, key) {
            (FocusArea::Item(Setting::Visual(Visual::Wallpaper)), "right")
                if self.visuals.get_untracked().wallpaper().is_some() =>
            {
                self.effects.set(!self.effects.get_untracked())
            }
            (FocusArea::Parent, "ok" | "left") => {
                if let Category::Detail(page) = self.category.get_untracked() {
                    self.leave_detail(page)
                }
            }
            (FocusArea::Parent, "up") => self.focus.set(FocusArea::Category(
                self.category.get_untracked().page().category(),
            )),
            (FocusArea::Parent, "down") => {
                if let Some(first) = self
                    .category
                    .get_untracked()
                    .items(self.shell.policy_untracked().experience)
                    .find(|&item| self.visible(item))
                {
                    self.focus_item(first)
                }
            }
            (FocusArea::Search, "ok" | "down") => self.open_search(),
            (FocusArea::Search, "left") => self.focus.set(FocusArea::Category(Section::System)),
            (FocusArea::Category(section), "left" | "right") => {
                let direction = if key == "left" {
                    Swipe::Previous
                } else {
                    Swipe::Next
                };
                if let Some(next) = direction.neighbor(self.sections(), section) {
                    self.open_section(next);
                    self.focus.set(FocusArea::Category(next));
                } else if key == "left" {
                    self.focus.set(FocusArea::Back);
                } else {
                    self.focus.set(FocusArea::Search);
                }
            }
            (FocusArea::Back, "right" | "down") => self.focus.set(FocusArea::Category(
                self.category.get_untracked().page().category(),
            )),
            (FocusArea::Category(_), "down")
                if matches!(self.category.get_untracked(), Category::Detail(_)) =>
            {
                self.focus.set(FocusArea::Parent)
            }
            (FocusArea::Category(section), "down") if !self.section_tabs(section).is_empty() => {
                if self.category.get_untracked().page().category() != section {
                    self.open_section(section);
                }
                self.focus
                    .set(FocusArea::Tab(self.category.get_untracked()));
            }
            (FocusArea::Category(section), "down" | "ok") => self.open_section(section),
            (FocusArea::Tab(cat), "left" | "right") => {
                let section = cat.page().category();
                let tabs = self.section_tabs(section);
                let index = tabs
                    .iter()
                    .position(|page| *page == cat.page())
                    .unwrap_or(0);
                if key == "left" && index == 0 {
                    self.focus.set(FocusArea::Category(section));
                } else if let Some(&page) =
                    tabs.get(if key == "left" { index - 1 } else { index + 1 })
                {
                    let next = Category::from(page);
                    self.select(next);
                    self.focus.set(FocusArea::Tab(next));
                }
            }
            (FocusArea::Tab(cat), "ok" | "down") => self.select(cat),
            (FocusArea::Tab(cat), "up") => {
                self.focus.set(FocusArea::Category(cat.page().category()))
            }
            (FocusArea::Item(_), "left") => self.focus.set(FocusArea::Category(
                self.category.get_untracked().page().category(),
            )),
            (FocusArea::Item(index), "up" | "down" | "pageUp" | "pageDown") => {
                let category = self.category.get_untracked();
                let section = category.page().category();
                let above = if matches!(category, Category::Detail(_)) {
                    FocusArea::Parent
                } else if !self.section_tabs(section).is_empty() {
                    FocusArea::Tab(category)
                } else {
                    FocusArea::Category(section)
                };
                self.move_item(
                    index,
                    key,
                    &category
                        .items(self.shell.policy_untracked().experience)
                        .filter(|&item| self.visible(item))
                        .collect::<Vec<_>>(),
                    above,
                );
            }
            _ => return false,
        }
        true
    }
}
