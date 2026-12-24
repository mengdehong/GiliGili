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
    pub(super) fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Accounts => ("账号", "settings-account"),
            Self::Appearance => ("外观", "settings-cat-1"),
            Self::Viewing => ("观看", "settings-viewing"),
            Self::Content => ("内容", "settings-content"),
            Self::System => ("系统", "settings-cat-4"),
        }
    }
    pub(super) fn for_category(cat: Category) -> Self {
        match cat {
            Category::Detail(page) => Self::for_category(page.parent()),
            Category::Accounts => Self::Accounts,
            Category::Appearance => Self::Appearance,
            Category::Content => Self::Content,
            Category::Privacy => Self::System,
            _ => Self::Viewing,
        }
    }
    fn target(self, viewing: Category) -> Category {
        match self {
            Self::Accounts => Category::Accounts,
            Self::Appearance => Category::Appearance,
            Self::Viewing => viewing,
            Self::Content => Category::Content,
            Self::System => Category::Privacy,
        }
    }
}

impl Editor {
    pub(super) fn select(self, cat: Category) {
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
        let root = match cat {
            Category::Detail(d) => d.parent(),
            _ => cat,
        };
        if Section::for_category(root) == Section::Viewing {
            self.viewing.replace(root);
        }
        if cat != Category::Detail(Detail::Backup) {
            self.backup.clear();
        }
        self.category.set(cat);
        self.network.enter(self.shell, cat);
        self.message.set(String::new());
        if let Some(first) = cat.items(false).find(|&item| self.visible(item)) {
            self.focus_item(first);
        }
        self.list.scroll_to_offset(px(0.), false);
    }

    fn open_section(self, section: Section) {
        self.select(section.target(self.viewing.get()));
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
            .border_b_color(tokens::hairline)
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
            .min_w_0()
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
                        px(if self.rail.content_width(ctx.get()) < 540. {
                            tokens::space::SM
                        } else {
                            tokens::space::XXL
                        })
                    })
                    .child(when(
                        move || {
                            self.category.with(|&cat| {
                                !matches!(cat, Category::Detail(_))
                                    && Section::for_category(cat) == Section::Viewing
                            })
                        },
                        move || self.viewing_tabs(),
                    ))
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
                                view().w_full().pb(px(tokens::space::XXL)).child(dynamic(
                                    move || self.settings_group(self.category.get()),
                                )),
                            ),
                    ),
            )
    }

    pub(super) fn large_key(self, key: &str, focus: FocusArea) -> bool {
        match (focus, key) {
            (FocusArea::Parent, "ok" | "left") => {
                if let Category::Detail(page) = self.category.get_untracked() {
                    self.leave_detail(page)
                }
            }
            (FocusArea::Parent, "up") => self.focus.set(FocusArea::Category(
                Section::for_category(self.category.get_untracked()),
            )),
            (FocusArea::Parent, "down") => {
                if let Some(first) = self
                    .category
                    .get_untracked()
                    .items(false)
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
                    self.focus.set(FocusArea::Category(next));
                    self.category.set(next.target(self.viewing.get()));
                    self.list.scroll_to_offset(px(0.), false);
                } else if key == "left" {
                    self.focus.set(FocusArea::Back);
                } else {
                    self.focus.set(FocusArea::Search);
                }
            }
            (FocusArea::Back, "right" | "down") => self.focus.set(FocusArea::Category(
                Section::for_category(self.category.get_untracked()),
            )),
            (FocusArea::Category(_), "down")
                if matches!(self.category.get_untracked(), Category::Detail(_)) =>
            {
                self.focus.set(FocusArea::Parent)
            }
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
                let above = if matches!(category, Category::Detail(_)) {
                    FocusArea::Parent
                } else if section == Section::Viewing {
                    FocusArea::Tab(category)
                } else {
                    FocusArea::Category(section)
                };
                self.move_item(
                    index,
                    key,
                    &category
                        .items(false)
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
