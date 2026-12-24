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
    fn label(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Accounts => ("账号", PROFILE, "settings-account"),
            Self::Appearance => ("外观", HOME, "settings-cat-1"),
            Self::Viewing => ("观看", PLAY, "settings-viewing"),
            Self::Content => ("内容", FILTER, "settings-content"),
            Self::System => ("系统", SETTINGS, "settings-cat-4"),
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

    fn rail(self) -> View {
        let ctx = self.shell.ui_ctx;
        let narrow = move || ctx.get().safe_width() < 540.;
        view()
            .flex_none()
            .bg(rgb(tokens::CHROME))
            .border_r_1()
            .border_color(tokens::hairline())
            .pl(move || px(ctx.get().overscan_padding().left))
            .pb(move || px(ctx.get().overscan_padding().bottom))
            .child(
                scroll()
                    .flex_1()
                    .w(move || {
                        px(if narrow() {
                            60.
                        } else if ctx.get().is_tv() {
                            190.
                        } else {
                            156.
                        })
                    })
                    .child(
                        view()
                            .w_full()
                            .p(px(6.))
                            .gap(px(3.))
                            .children(self.sections().map(move |section| {
                                let (title, glyph, id) = section.label();
                                let selected =
                                    move || Section::for_category(self.category.get()) == section;
                                let focused = move || self.focused(FocusArea::Category(section));
                                let base = view()
                                    .test_id(id)
                                    .w_full()
                                    .element_ref(&reveal_focused(ctx, move || {
                                        focused() || selected()
                                    }))
                                    .h(move || px(ctx.get().sheet_row_height()))
                                    .flex_row()
                                    .items_center()
                                    .gap(px(tokens::space::SM))
                                    .px(px(11.))
                                    .role(AccessibilityRole::Tab)
                                    .label(title)
                                    .accessibility_state(move || {
                                        selection(selected() || shows_focus(ctx.get(), focused()))
                                    })
                                    .on_press(move || {
                                        self.shell.note_touch_input();
                                        self.open_section(section);
                                    })
                                    .child(dynamic(move || {
                                        icon(
                                            glyph,
                                            ControlScale::for_distance(ctx.get().distance).icon
                                                * 0.85,
                                            move || {
                                                rgb(if selected() {
                                                    tokens::ACCENT
                                                } else {
                                                    tokens::MUTED
                                                })
                                            },
                                        )
                                    }))
                                    .child(when(
                                        move || !narrow(),
                                        move || {
                                            text(title)
                                                .text_size(move || {
                                                    px(TypeScale::for_distance(ctx.get().distance)
                                                        .label)
                                                })
                                                .text_color(rgb(tokens::INK))
                                                .number_of_lines(1)
                                        },
                                    ));
                                focus_chrome(base, ctx, focused, selected, tokens::radius::SM)
                            })),
                    ),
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
                crate::kit::tabs::section_tab(self.shell, title, selected, focused, move || {
                    self.select(cat)
                })
                .max_w(move || px(if ctx.get().is_tv() { 92. } else { 66. }))
                .test_id(id)
            }))
    }

    pub(super) fn large_screen(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .flex_1()
            .min_h_0()
            .flex_row()
            .child(self.rail())
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .pr(move || px(ctx.get().overscan_padding().right))
                    .pb(move || px(ctx.get().overscan_padding().bottom))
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
                                view()
                                    .w_full()
                                    .px(move || {
                                        px(if ctx.get().safe_width() < 540. {
                                            8.
                                        } else {
                                            24.
                                        })
                                    })
                                    .pb(px(tokens::space::XXL))
                                    .child(dynamic(move || {
                                        self.settings_group(self.category.get(), true)
                                    })),
                            ),
                    ),
            )
    }

    pub(super) fn large_key(self, key: &str, focus: FocusArea) -> bool {
        match (focus, key) {
            (FocusArea::Category(section), "up" | "down") => {
                let mut rows = self.sections();
                let next = if key == "up" {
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
                } else if key == "up" {
                    self.focus.set(FocusArea::Back);
                }
            }
            (FocusArea::Category(Section::Viewing), "right") => self
                .focus
                .set(FocusArea::Tab(self.category.get_untracked())),
            (FocusArea::Category(section), "right" | "ok") => self.open_section(section),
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
            (FocusArea::Tab(_), "up") => self.focus.set(FocusArea::Back),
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
