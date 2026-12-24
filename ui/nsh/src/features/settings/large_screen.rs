use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Section {
    Accounts,
    Appearance,
    Viewing,
    Content,
    System,
}

const TABS: [(Category, &str, &str); 3] = [
    (Category::Playback, "播放", "settings-cat-0"),
    (Category::Danmaku, "弹幕", "settings-cat-2"),
    (Category::Subtitles, "字幕", "settings-cat-3"),
];

impl Section {
    const ALL: [Self; 5] = [
        Self::Accounts,
        Self::Appearance,
        Self::Viewing,
        Self::Content,
        Self::System,
    ];
    fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Accounts => ("账号", "settings-account"),
            Self::Appearance => ("外观", "settings-cat-1"),
            Self::Viewing => ("观看", "settings-viewing"),
            Self::Content => ("内容", "settings-content"),
            Self::System => ("系统", "settings-cat-4"),
        }
    }
    fn for_category(cat: Category) -> Self {
        match cat {
            Category::Appearance => Self::Appearance,
            Category::Content => Self::Content,
            Category::Privacy => Self::System,
            _ => Self::Viewing,
        }
    }
    fn target(self, viewing: Category) -> Option<Category> {
        match self {
            Self::Accounts => None,
            Self::Appearance => Some(Category::Appearance),
            Self::Viewing => Some(viewing),
            Self::Content => Some(Category::Content),
            Self::System => Some(Category::Privacy),
        }
    }
}

impl Editor {
    fn select(self, cat: Category) {
        if Section::for_category(cat) == Section::Viewing {
            self.viewing.replace(cat);
        }
        self.focus_item(cat.flat_offset());
        self.list.scroll_to_offset(px(0.), false);
    }

    fn open_section(self, section: Section) {
        if let Some(cat) = section.target(self.viewing.get()) {
            self.select(cat);
        } else {
            self.focus.set(FocusArea::Category(Section::Accounts));
            self.account_open.set(true);
        }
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
                    .map(|section| {
                        let (label, id) = section.label();
                        TabItem::new(label).with_test_id(id)
                    })
                    .collect()
            },
            move || index(Section::for_category(self.category.get())).unwrap_or_default(),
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

    fn viewing_tabs(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .flex_row()
            .w_full()
            .flex_none()
            .border_b_1()
            .border_b_color(tokens::hairline())
            .h(move || px(ctx.get().sheet_row_height()))
            .items_center()
            .gap(px(tokens::space::XS))
            .children(TABS.into_iter().map(move |(cat, title, id)| {
                let selected = move || self.category.get() == cat;
                let focused = move || self.focused(FocusArea::Tab(cat));
                crate::kit::tabs::fixed_tab(self.shell, title, selected, focused, move || {
                    self.select(cat)
                })
                .max_w(move || px(if ctx.get().is_tv() { 84. } else { 52. }))
                .test_id(id)
            }))
    }

    pub(super) fn large_screen(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .flex_1()
            .min_h_0()
            .items_center()
            .pl(move || px(ctx.get().overscan_padding().left))
            .pr(move || px(ctx.get().overscan_padding().right))
            .pb(move || px(ctx.get().overscan_padding().bottom))
            .child(
                view()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .max_w(px(
                        tokens::space::SETTINGS_MAX_WIDTH + 2. * tokens::space::XXL
                    ))
                    .px(move || {
                        px(if ctx.get().safe_width() < 540. {
                            tokens::space::SM
                        } else {
                            tokens::space::XXL
                        })
                    })
                    .child(when(
                        move || Section::for_category(self.category.get()) == Section::Viewing,
                        move || self.viewing_tabs(),
                    ))
                    .child(
                        scroll()
                            .element_ref(&self.list)
                            .flex_1()
                            .on_scroll_drag_start(move |_: &Point<Points>| {
                                self.shell.note_touch_input()
                            })
                            .child(
                                view().w_full().pb(px(tokens::space::XXL)).child(dynamic(
                                    move || self.settings_group(self.category.get()),
                                )),
                            ),
                    ),
            )
    }

    pub(super) fn large_key(self, key: &str, focus: FocusArea) -> bool {
        match (focus, key) {
            (FocusArea::Shortcuts, "ok" | "right") => self.shortcuts_open.set(true),
            (FocusArea::Shortcuts, "up" | "pageUp") => {
                self.focus_item(Category::Privacy.flat_offset())
            }
            (FocusArea::Shortcuts, "left") => self.focus.set(FocusArea::Category(Section::System)),
            (FocusArea::Item(_), "down" | "pageDown")
                if self.category.get_untracked() == Category::Privacy =>
            {
                self.focus.set(FocusArea::Shortcuts)
            }
            (FocusArea::Category(section), "left" | "right") => {
                let mut rows = self.sections();
                let next = if key == "left" {
                    rows.take_while(|s| *s != section).last()
                } else {
                    rows.find(|s| *s == section);
                    rows.next()
                };
                if let Some(next) = next {
                    self.focus.set(FocusArea::Category(next));
                    if let Some(target) = next.target(self.viewing.get()) {
                        self.category.set(target);
                        self.list.scroll_to_offset(px(0.), false);
                    }
                } else if key == "left" {
                    self.focus.set(FocusArea::Back);
                }
            }
            (FocusArea::Back, "right" | "down") => self.focus.set(FocusArea::Category(
                Section::for_category(self.category.get_untracked()),
            )),
            (FocusArea::Category(Section::Viewing), "down") => self
                .focus
                .set(FocusArea::Tab(self.category.get_untracked())),
            (FocusArea::Category(section), "down" | "ok") => self.open_section(section),
            (FocusArea::Tab(cat), "left" | "right") => {
                let index = TABS.iter().position(|(item, ..)| *item == cat).unwrap_or(0);
                if key == "left" && index == 0 {
                    self.focus.set(FocusArea::Category(Section::Viewing));
                } else if let Some(&(next, ..)) =
                    TABS.get(if key == "left" { index - 1 } else { index + 1 })
                {
                    self.viewing.replace(next);
                    self.category.set(next);
                    self.focus.set(FocusArea::Tab(next));
                    self.list.scroll_to_offset(px(0.), false);
                }
            }
            (FocusArea::Tab(cat), "ok" | "down") => self.select(cat),
            (FocusArea::Tab(_), "up") => self.focus.set(FocusArea::Category(Section::Viewing)),
            (FocusArea::Item(_), "left") => self.focus.set(FocusArea::Category(
                Section::for_category(self.category.get_untracked()),
            )),
            (FocusArea::Item(index), "up" | "down" | "pageUp" | "pageDown") => {
                let category = self.category.get_untracked();
                let section = Section::for_category(category);
                let offset = category.flat_offset();
                let indices = category
                    .visible_items(UiFamily::LargeScreen)
                    .map(|(local, _)| offset + local);
                if key == "up" && index == offset {
                    self.focus.set(if section == Section::Viewing {
                        FocusArea::Tab(category)
                    } else {
                        FocusArea::Category(section)
                    });
                } else {
                    let page = if matches!(key, "pageUp" | "pageDown") {
                        4
                    } else {
                        1
                    };
                    let target = if matches!(key, "up" | "pageUp") {
                        indices.rev().filter(|&row| row < index).take(page).last()
                    } else {
                        indices.filter(|&row| row > index).take(page).last()
                    };
                    if let Some(row) = target {
                        self.focus.set(FocusArea::Item(row));
                    }
                }
            }
            _ => return false,
        }
        true
    }
}
