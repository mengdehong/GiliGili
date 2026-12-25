//! A single page of public notes. Keep the current page actionable during a
//! failed page turn. A return from the article reuses only the display rows.
use super::*;
use std::num::NonZeroU32;
use ui_model::notes::Page;

#[derive(Clone, PartialEq)]
enum Fetch {
    Idle,
    Loading(NonZeroU32),
    Failed(NonZeroU32, String),
}

pub(super) struct Saved {
    epoch: u64,
    page: Arc<Page>,
}

#[derive(Clone, Copy)]
pub(super) struct Panel {
    epoch: u64,
    page: Signal<Option<Arc<Page>>>,
    fetch: Signal<Fetch>,
    request: Task,
}

fn len(page: &Page) -> usize {
    page.notes.len() + page.page_choices().count()
}

fn turn(page: &Page, index: usize) -> Option<(&'static str, NonZeroU32)> {
    page.page_choices()
        .nth(index.checked_sub(page.notes.len())?)
}

impl Panel {
    pub(super) fn new(shell: Shell) -> Self {
        Self {
            epoch: shell.identity_epoch.get_untracked(),
            page: signal_with(None, SignalEquals::Never),
            fetch: signal(Fetch::Idle),
            request: Task::new(),
        }
    }

    pub(super) fn available(self) -> bool {
        self.page.with(|page| {
            page.as_ref()
                .is_none_or(|p| p.number != NonZeroU32::MIN || !p.notes.is_empty())
        })
    }

    pub(super) fn count(self) -> usize {
        self.page
            .with_untracked(|page| page.as_deref().map_or(0, len))
    }

    pub(super) fn save(self) -> Option<Saved> {
        Some(Saved {
            epoch: self.epoch,
            page: self.page.get_untracked()?,
        })
    }

    pub(super) fn restore(self, saved: Option<Saved>) {
        if let Some(saved) = saved.filter(|saved| saved.epoch == self.epoch) {
            self.page.set(Some(saved.page));
        }
    }

    pub(super) fn cancel(self) {
        if matches!(self.fetch.get_untracked(), Fetch::Loading(_)) {
            self.request.cancel();
            self.fetch.set(Fetch::Idle);
        }
    }
}

impl Details {
    pub(super) fn show_notes(self) {
        let Some(panel) = self.workspace.notes() else {
            return;
        };
        match panel.fetch.get_untracked() {
            Fetch::Idle if panel.page.with_untracked(Option::is_none) => {
                self.load_notes(NonZeroU32::MIN)
            }
            Fetch::Failed(page, _) => self.load_notes(page),
            _ => {}
        }
    }

    fn load_notes(self, number: NonZeroU32) {
        let Some(panel) = self.workspace.notes() else {
            return;
        };
        let detail = self.data.get();
        let Some(target) = detail.video.target().filter(|_| detail.is_upload()) else {
            return;
        };
        let owner = detail.video.owner_id;
        let background = !untracked(|| self.split.layout().contains(Tab::Notes));
        panel.fetch.set(Fetch::Loading(number));
        self.shell.load(
            panel.request,
            if background {
                Priority::Background
            } else {
                Priority::Interactive
            },
            move |app| {
                app.video_notes(&target, owner, number)
                    .map(|notes| Arc::new(Page::new(number, notes)))
            },
            move |result| {
                if panel.fetch.get_untracked() != Fetch::Loading(number) {
                    return;
                }
                match result {
                    Ok(page) if self.shell.identity_epoch.get_untracked() == panel.epoch => {
                        let has_rows = len(&page) > 0;
                        panel.fetch.set(Fetch::Idle);
                        if self.tab.get_untracked() == Tab::Notes
                            && matches!(self.focus.get_untracked(), Focus::Row(_))
                        {
                            if has_rows {
                                self.focus.set(Focus::Row(0));
                            } else if let Some(index) = self
                                .tabs
                                .get_untracked()
                                .iter()
                                .position(|tab| *tab == Tab::Notes)
                            {
                                self.focus.set(Focus::Tab(index));
                            }
                        }
                        panel.page.set(Some(page));
                    }
                    Ok(_) => {
                        panel.page.set(None);
                        panel
                            .fetch
                            .set(Fetch::Failed(number, "阅读账号已变更，请重新打开。".into()));
                    }
                    Err(err) => panel.fetch.set(Fetch::Failed(number, describe(&err))),
                }
            },
        );
    }

    pub(super) fn choose_note(self, index: usize) {
        let Some(panel) = self.workspace.notes() else {
            return;
        };
        let Some(page) = panel.page.get_untracked() else {
            return;
        };
        if let Some(note) = page.notes.get(index) {
            panel.cancel();
            self.follow(Target::Reading(note.source.into()), index);
        } else if let Some((_, number)) = turn(&page, index)
            && panel.fetch.get_untracked() != Fetch::Loading(number)
        {
            self.focus.set(Focus::Row(index));
            self.load_notes(number);
        }
    }

    pub(super) fn note_view(self) -> View {
        let Some(panel) = self.workspace.notes() else {
            return view();
        };
        view()
            .flex_1()
            .test_id("video-notes")
            .child(dynamic(move || {
                let Some(page) = panel.page.get() else {
                    return match panel.fetch.get() {
                        Fetch::Failed(_, message) => Notice::Error.action(
                            self.shell.ui_ctx,
                            message,
                            "重试",
                            move || self.focus.get() == Focus::Row(0),
                            move || self.show_notes(),
                        ),
                        _ => Notice::Loading.panel(self.shell.ui_ctx, "正在加载笔记…", None),
                    };
                };
                let total = len(&page);
                let initial = match self.focus.get_untracked() {
                    Focus::Row(index) if index < total => index,
                    _ => 0,
                };
                let empty = page.notes.is_empty();
                let number = page.number;
                let data = stored(page);
                view()
                    .flex_1()
                    .child(when(
                        move || empty || !matches!(panel.fetch.get(), Fetch::Idle),
                        move || {
                            view().flex_none().px(px(12.)).py(px(6.)).child(
                                text(move || match panel.fetch.get() {
                                    Fetch::Loading(_) => "正在加载笔记…".to_owned(),
                                    Fetch::Failed(_, msg) => {
                                        format!("翻页失败，可重新选择  ·  {msg}")
                                    }
                                    Fetch::Idle => "暂无笔记".to_owned(),
                                })
                                .text_color(MUTED)
                                .number_of_lines(2)
                                .text_size(px(if self.shell.tv { 16. } else { 14. })),
                            )
                        },
                    ))
                    .child(
                        list(total, move |at| self.note_row(at, data))
                            // Each page owns a scroll position. A replaced list with
                            // the same key would inherit the previous page's offset.
                            .test_id(&format!("notes-list-{number}"))
                            .key(format!("notes-{number}"))
                            .initial_scroll_index(initial)
                            .element_ref(&self.panel)
                            .flex_1()
                            .content_padding(px(8.))
                            .row_gap(px(4.))
                            .estimated_item_size(px(if self.shell.tv { 106. } else { 92. })),
                    )
            }))
    }

    fn note_row(self, at: Position, data: Stored<Arc<Page>>) -> View {
        let ctx = self.shell.ui_ctx;
        let tv = ctx.get_untracked().is_tv();
        let focused =
            move || kit::focus::shows_focus(ctx.get(), self.focus.get() == Focus::Row(at.index()));
        let size = tokens::TypeScale::for_distance(ctx.get_untracked().distance).body;
        // Page actions and articles have different layouts. Rebind this
        // inner row on reuse, leaving the list and selection in place.
        view().w_full().child(dynamic(move || {
            let i = at.index();
            let page = data.get();
            let row = self
                .row(at)
                .role(AccessibilityRole::Button)
                .accessibility_state(move || selection(focused()))
                .min_h(px(if tv { 60. } else { 50. }))
                .justify_center()
                .bg(move || {
                    if focused() {
                        ACTIVE.rgba()
                    } else {
                        transparent()
                    }
                });
            if let Some(note) = page.notes.get(i) {
                return Some(
                    row.test_id(&format!("video-note-{i}"))
                        .label(format!("{} {}", note.title, note.byline))
                        .gap(px(6.))
                        .p(px(10.))
                        .child(
                            text(note.title.clone())
                                .text_size(px(size))
                                .text_color(PRIMARY)
                                .number_of_lines(4),
                        )
                        .child((!note.byline.is_empty()).then(|| {
                            label(note.byline.clone(), if tv { 15. } else { 13. }, MUTED)
                        })),
                );
            }
            let (title, number) = turn(&page, i)?;
            Some(
                row.test_id(&format!("notes-page-{number}"))
                    .label(title)
                    .items_center()
                    .child(label(title, size, ACCENT)),
            )
        }))
    }
}
