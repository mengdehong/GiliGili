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

pub(super) fn editor_url_for_video(
    supported: bool,
    is_upload: bool,
    video: &app_core::VideoDetail,
) -> Option<String> {
    (supported && is_upload)
        .then(|| video.note_editor_url().map(String::from))
        .flatten()
}

pub(super) fn note_editor_url(supported: bool, detail: &Detail) -> Option<String> {
    editor_url_for_video(supported, detail.is_upload(), &detail.video)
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

    #[cfg(test)]
    pub(super) fn set_page_for_test(self, page: Option<Arc<Page>>) {
        self.request.cancel();
        self.fetch.set(Fetch::Idle);
        self.page.set(page);
    }

    #[cfg(test)]
    pub(super) fn set_failed_for_test(self, page: NonZeroU32, message: impl Into<String>) {
        self.request.cancel();
        self.fetch.set(Fetch::Failed(page, message.into()));
    }

    #[cfg(test)]
    pub(super) fn is_loading_for_test(self) -> bool {
        matches!(self.fetch.get_untracked(), Fetch::Loading(_))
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

    pub(super) fn refresh_notes(self) {
        let Some(panel) = self.workspace.notes() else {
            return;
        };
        let page = panel
            .page
            .with_untracked(|current| current.as_ref().map(|p| p.number));
        if let Some(number) = page {
            self.load_notes(number);
        } else if self.tab.get_untracked() == Tab::Notes
            || untracked(|| self.split.layout().contains(Tab::Notes))
        {
            self.load_notes(NonZeroU32::MIN);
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
                            } else {
                                let index = self
                                    .tabs
                                    .get_untracked()
                                    .iter()
                                    .position(|tab| *tab == Tab::Notes)
                                    .unwrap_or(0);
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
        let ctx = self.shell.ui_ctx;
        let editor_bar = dynamic(move || {
            let url = note_editor_url(!ctx.get().is_tv(), &self.data.get())?;
            Some(
                view()
                    .flex_none()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px(px(12.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(tokens::hairline)
                    .child(label("官方笔记", 13., MUTED))
                    .child(
                        crate::kit::controls::pill_button(
                            ctx,
                            Some(EDIT),
                            "新建/编辑笔记",
                            || false,
                            || false,
                            move || {
                                self.shell.note_touch_input();
                                self.shell.open_web(
                                    crate::features::web::WebRequest::bilibili(url.clone())
                                        .title("新建/编辑笔记")
                                        .on_close(move || self.refresh_notes())
                                        .on_error(move |msg| self.player.message(msg.to_owned())),
                                );
                            },
                        )
                        .test_id("open-note-editor"),
                    ),
            )
        });
        view()
            .flex_1()
            .min_h_0()
            .test_id("video-notes")
            .child(editor_bar)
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
                if total == 0 {
                    return Notice::Empty.panel(self.shell.ui_ctx, "暂无笔记", None);
                }
                let initial = match self.focus.get_untracked() {
                    Focus::Row(index) if index < total => index,
                    _ => 0,
                };
                let empty = page.notes.is_empty();
                let number = page.number;
                let data = stored(page);
                view()
                    .flex_1()
                    .min_h_0()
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use app_core::{VideoDetail, links::Bvid};

    fn sample_video(aid: Option<u64>, interactive: bool) -> VideoDetail {
        VideoDetail {
            bvid: Bvid::parse("BV17x411w7KC").unwrap(),
            aid: aid.and_then(std::num::NonZeroU64::new),
            title: "测试视频".into(),
            description: String::new(),
            owner: "作者".into(),
            owner_id: None,
            owner_avatar: None,
            cover: None,
            stats: None,
            published_at: None,
            staff: vec![],
            supporter: Default::default(),
            warning: None,
            collection: None,
            interactive,
            redirected_episode: None,
            parts: vec![],
            playback: Ok(()),
        }
    }

    #[test]
    fn note_editor_url_is_only_exposed_on_supported_uploads_with_aid() {
        let upload = sample_video(Some(170001), false);
        assert_eq!(
            editor_url_for_video(true, true, &upload).as_deref(),
            Some(
                "https://www.bilibili.com/h5/note-app?oid=170001&pagefrom=ugcvideo&is_stein_gate=0"
            )
        );
        let (choice, url) =
            super::super::actions::Panel::note_editor_choice_for_video(true, true, &upload)
                .unwrap();
        assert_eq!(choice.label, "新建/编辑笔记");
        assert_eq!(choice.detail, "");
        assert!(url.contains("oid=170001"));
        assert!(
            super::super::actions::Panel::note_editor_choice_for_video(false, true, &upload)
                .is_none()
        );
        assert!(
            super::super::actions::Panel::note_editor_choice_for_video(true, false, &upload)
                .is_none()
        );

        let interactive = sample_video(Some(170001), true);
        assert_eq!(
            editor_url_for_video(true, true, &interactive).as_deref(),
            Some(
                "https://www.bilibili.com/h5/note-app?oid=170001&pagefrom=ugcvideo&is_stein_gate=1"
            )
        );
        assert!(editor_url_for_video(false, true, &upload).is_none());
        assert!(editor_url_for_video(true, false, &upload).is_none());
        assert!(editor_url_for_video(true, true, &sample_video(None, false)).is_none());
    }
}
