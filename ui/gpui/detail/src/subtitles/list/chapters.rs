use std::{sync::Arc, time::Duration};

use app_core::timeline::Chapter;
use gpui_kit::{
    Anchor, Context, Div, FontWeight, Window,
    component::{
        Sizable,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};
use media_core::subtitles::Transcript;
use ui_kit::ui::{self, Palette};

use super::{DetailView, SubtitleList};
use crate::{timeline::chapter_at, timestamp};

#[derive(Default, Clone)]
pub(super) struct Sections {
    chapters: Arc<[Chapter]>,
    rows: Arc<[Header]>,
}

struct Header {
    row: usize,
    before_cue: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Row {
    Chapter(usize),
    Cue(usize),
}

impl Sections {
    pub(super) fn new(chapters: &Arc<[Chapter]>, data: &Transcript) -> Self {
        let rows = chapters
            .iter()
            .enumerate()
            .map(|(index, chapter)| {
                let before_cue = data
                    .cues()
                    .partition_point(|cue| cue.start().as_secs_f64() < chapter.start);
                Header { row: index + before_cue, before_cue }
            })
            .collect();
        Self { chapters: chapters.clone(), rows }
    }

    pub(super) fn matches(&self, chapters: &Arc<[Chapter]>) -> bool {
        Arc::ptr_eq(&self.chapters, chapters)
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn row(&self, index: usize) -> Row {
        match self.rows.binary_search_by_key(&index, |header| header.row) {
            Ok(section) => Row::Chapter(section),
            Err(before) => Row::Cue(index - before),
        }
    }

    pub(super) fn index(&self, row: Row) -> usize {
        match row {
            Row::Chapter(section) => self.rows[section].row,
            Row::Cue(cue) => cue + self.rows.partition_point(|header| header.before_cue <= cue),
        }
    }

    pub(super) fn current(&self, seconds: f64) -> Option<usize> {
        chapter_at(&self.chapters, seconds)
    }

    pub(super) fn chapter(&self, index: usize) -> &Chapter {
        &self.chapters[index]
    }
}

impl DetailView {
    pub(super) fn jump_to_chapter(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = &mut self.subtitles.list else {
            return;
        };
        let Some(chapter) = list.sections.chapters.get(index) else {
            return;
        };
        let Ok(time) = Duration::try_from_secs_f64(chapter.start) else {
            return;
        };
        list.scroll
            .scroll_to_reveal_item(list.sections.index(Row::Chapter(index)));
        list.cursor = None;
        self.seek_to_time(time, window, cx);
        cx.notify();
    }

    pub(super) fn chapter_picker(
        &self,
        state: &SubtitleList,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Option<gpui::ContainerQuery> {
        let chapters = &state.sections.chapters;
        if chapters.is_empty() {
            return None;
        }
        let selected = state.chapter;
        let title = selected.map_or("全部分段", |index| chapters[index].title.as_str());
        let chapters = chapters.clone();
        let owner = cx.weak_entity();
        let picker = Button::new("subtitle-chapters")
            .small()
            .ghost()
            .px_1()
            .min_w_0()
            .accessibility_label(format!("视频分段 · {title}"))
            .tooltip(format!("{title} · 查看全部分段"))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(rgb(palette.ink))
                    .child(title.to_owned()),
            )
            .dropdown_caret(true);
        Some(
            gpui::container_query(move |size, _, _| {
                let picker = picker.max_w(size.width).dropdown_menu_with_anchor(
                    Anchor::TopLeft,
                    move |mut menu, _, _| {
                        for (index, chapter) in chapters.iter().enumerate() {
                            let owner = owner.clone();
                            let chapters = chapters.clone();
                            menu = menu.item(
                                PopupMenuItem::new(format!(
                                    "{} · {}",
                                    timestamp(chapter.start),
                                    chapter.title
                                ))
                                .checked(selected == Some(index))
                                .on_click(move |_, window, cx| {
                                    let _ = owner.update(cx, |view, cx| {
                                        if Arc::ptr_eq(&view.timeline.chapters, &chapters) {
                                            view.jump_to_chapter(index, window, cx);
                                        }
                                    });
                                }),
                            );
                        }
                        menu.max_w(px(290.)).max_h(px(280.)).scrollable(true)
                    },
                );
                div().size_full().flex().items_center().child(picker)
            })
            .flex_1()
            .min_w_0()
            .h(ui::browse::CONTROL_HEIGHT),
        )
    }
}

pub(super) fn heading(chapter: &Chapter, active: bool, palette: Palette) -> Div {
    let rule = || {
        div().flex_1().min_w(px(12.)).h(px(1.)).bg(if active {
            palette.accent_fill(0.48)
        } else {
            palette.panel_border()
        })
    };
    div()
        .flex()
        .w_full()
        .items_center()
        .justify_center()
        .gap_2()
        .py_2()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(if active { palette.accent } else { palette.ink }))
        .child(rule())
        .child(
            ui::caption(palette)
                .flex_none()
                .text_xs()
                .font_features(ui::tabular_numbers())
                .px_1()
                .py(px(2.))
                .when(active, |time| time.text_color(rgb(palette.accent)))
                .child(timestamp(chapter.start)),
        )
        .child(
            div()
                .min_w_0()
                .text_center()
                .group_hover("subtitle-row", |title| title.text_color(rgb(palette.accent)))
                .child(chapter.title.clone()),
        )
        .child(rule())
}

#[cfg(test)]
mod tests {
    use super::*;
    use media_core::subtitles::TranscriptFormat;
    use Row::{Chapter as Heading, Cue};

    #[test]
    fn headers_keep_cue_indices_and_text_across_boundaries_and_silent_chapters() {
        let data = Transcript::parse(
            "WEBVTT\n\n00:00.000 --> 00:03.000\n片头\n\n00:06.250 --> 00:09.000\n正文",
            TranscriptFormat::WebVtt,
        )
        .unwrap();
        let chapters = [(1., 4.), (4., 6.25), (6.25, 9.), (10., 14.)]
            .map(|(start, end)| Chapter { start, end, title: "标题".into() })
            .into();
        let sections = Sections::new(&chapters, &data);
        let expected = [Cue(0), Heading(0), Heading(1), Heading(2), Cue(1), Heading(3)];
        for (index, row) in expected.into_iter().enumerate() {
            assert_eq!(sections.row(index), row);
            assert_eq!(sections.index(row), index);
        }
        assert_eq!(sections.current(0.), None);
        assert_eq!(sections.current(4.), Some(1));
        assert_eq!(sections.current(6.25), Some(2));
        assert_eq!(sections.current(9.), None);
        assert_eq!(sections.current(1.), Some(0));
        let hits = super::super::Matches::find(&data, "正文").unwrap();
        assert_eq!(sections.index(Cue(hits.rows[0])), 4);
        assert!(super::super::Matches::find(&data, "标题").unwrap().rows.is_empty());
        assert_eq!(data.full_text(), "片头\n正文");
    }
}
