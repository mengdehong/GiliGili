use super::*;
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
            Self::Privacy => Page::General,
            Self::Keys => Page::Shortcuts,
            Self::Data => Page::NetworkData,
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
            Page::General => Self::Privacy,
            Page::Shortcuts => Self::Keys,
            Page::NetworkData => Self::Data,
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
        Page::General => "settings-general",
        Page::Shortcuts => "settings-keys",
        Page::NetworkData => "settings-data",
        _ => id(page.category()),
    }
}

impl Editor {
    pub(super) fn select(self, cat: Category) {
        if self.busy.get_untracked() {
            return;
        }
        self.restore.cancel();
        self.highlight.set(None);
        if let Category::Detail(page) = cat {
            self.origin.replace(
                (self.category.get_untracked() == page.parent())
                    .then(|| (page.parent(), self.offset.get())),
            );
        } else {
            self.origin.replace(None);
        }
        let page = cat.page();
        match page.category() {
            Section::Viewing => {
                self.viewing.replace(page);
            }
            Section::System => {
                self.system.replace(page);
            }
            _ => {}
        }
        if cat != Category::Detail(Detail::Backup) {
            self.backup.clear();
        }
        self.category.set(cat);
        self.cdn.clear();
        self.network.enter(self.shell, cat);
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
        let last = match section {
            Section::System => self.system.get(),
            _ => self.viewing.get(),
        };
        self.select(section.target(last).into());
    }

    fn sections(self) -> impl Iterator<Item = Section> {
        Section::ALL
            .into_iter()
            .filter(move |section| *section != Section::Accounts || self.shell.secure_storage)
    }

    pub(super) fn categories(self) -> View {
        use crate::kit::{ScrollableTabs, TabItem};
        let index = move |section| self.sections().position(|s| s == section);
        ScrollableTabs::new().view(
            self.shell.ui_ctx,
            move || {
                self.sections()
                    .map(|section| TabItem::new(section.label()).with_test_id(id(section)))
                    .collect()
            },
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

    fn tabs(self, section: Section) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .flex_row()
            .w_full()
            .flex_none()
            .pt(px(8.))
            .h(move || px(ctx.get().sheet_row_height()))
            .items_center()
            .gap(px(tokens::space::XS))
            .children(section.tabs().iter().map(move |&page| {
                let cat = Category::from(page);
                let title = page.label();
                let selected = move || self.category.get() == cat;
                let focused = move || self.focused(FocusArea::Tab(cat));
                kit::controls::button(
                    ctx,
                    None,
                    title,
                    kit::controls::ButtonVariant::Subtle,
                    focused,
                    selected,
                    || true,
                    move || {
                        self.shell.note_touch_input();
                        self.select(cat)
                    },
                )
                .h(move || px(if ctx.get().is_tv() { 44. } else { 30. }))
                .test_id(tab_id(page))
            }))
    }

    pub(super) fn settings_body(self) -> View {
        let ctx = self.shell.ui_ctx;
        let tabs = computed(move || {
            let category = self.category.get();
            let section = category.page().category();
            (!matches!(category, Category::Detail(_)) && !section.tabs().is_empty())
                .then_some(section)
        });
        view()
            .map(crate::kit::transition::changes(
                ctx,
                move || self.category.get(),
                |old, new| match (old, new) {
                    (_, Category::Detail(_)) => 12.,
                    (Category::Detail(_), _) => -10.,
                    _ => 0.,
                },
            ))
            .flex_1()
            .min_h_0()
            .items_center()
            .min_w_0()
            .pr(move || px(ctx.get().overscan_padding().right))
            .pb(move || px(ctx.get().overscan_padding().bottom))
            .child(
                view()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .max_w(px(SETTINGS_WIDTH + 2. * tokens::space::XXL))
                    .px(move || {
                        px(if self.rail.content_width(ctx.get()) < 540. {
                            12.
                        } else {
                            tokens::space::XXL
                        })
                    })
                    .child(dynamic(move || {
                        tabs.get().map(|section| self.tabs(section))
                    }))
                    .child(dynamic(move || {
                        let Category::Detail(page) = self.category.get() else {
                            return None;
                        };
                        Some(self.detail_header(page))
                    }))
                    .child(
                        scroll()
                            .on_scroll(move |e: &ScrollEvent| {
                                self.offset.replace(e.offset.y);
                            })
                            .element_ref(&self.list)
                            .flex_1()
                            .on_scroll_drag_start(move |_: &Point<Points>| {
                                self.shell.note_touch_input()
                            })
                            .child(
                                view().w_full().pb(px(40.)).child(dynamic(move || {
                                    self.settings_group(self.category.get())
                                })),
                            ),
                    ),
            )
    }

    pub(super) fn large_key(self, key: &str, mut focus: FocusArea) -> bool {
        if let FocusArea::Item(item) = focus
            && matches!(key, "left" | "right" | "up" | "down")
            && let Some((items, at)) = self.switch_row(item)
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
                let mut rows = self.sections();
                let next = if key == "left" {
                    rows.take_while(|s| *s != section).last()
                } else {
                    rows.find(|s| *s == section);
                    rows.next()
                };
                if let Some(next) = next {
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
            (FocusArea::Category(section), "down") if !section.tabs().is_empty() => {
                if self.category.get_untracked().page().category() != section {
                    self.open_section(section);
                }
                self.focus
                    .set(FocusArea::Tab(self.category.get_untracked()));
            }
            (FocusArea::Category(section), "down" | "ok") => self.open_section(section),
            (FocusArea::Tab(cat), "left" | "right") => {
                let section = cat.page().category();
                let tabs = section.tabs();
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
                } else if !section.tabs().is_empty() {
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
