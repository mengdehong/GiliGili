//! Display one bounded page of public notes. Neither UI keeps credentials,
//! raw article HTML or a second list of action targets in the page.
use std::num::NonZeroU32;
use app_core::{
    article::ArticleSource,
    video::{Note, NotePage},
};

pub struct Row {
    pub source: ArticleSource,
    pub title: String,
    pub byline: String,
}

impl From<Note> for Row {
    fn from(note: Note) -> Self {
        let title = note.summary.trim();
        let byline = [note.author.trim(), note.published_at.trim()]
            .into_iter()
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        Self {
            source: ArticleSource::Read(note.id),
            title: if title.is_empty() {
                "打开笔记".into()
            } else {
                title.to_owned()
            },
            byline,
        }
    }
}

pub struct Page {
    pub number: NonZeroU32,
    pub notes: Vec<Row>,
    has_more: bool,
}

impl Page {
    pub fn new(number: NonZeroU32, data: NotePage) -> Self {
        Self {
            number,
            notes: data.notes.into_iter().map(Row::from).collect(),
            has_more: data.has_more,
        }
    }

    pub fn page_choices(&self) -> impl Iterator<Item = (&'static str, NonZeroU32)> {
        [
            ("上一页", NonZeroU32::new(self.number.get() - 1)),
            ("下一页", self.has_more.then(|| self.number.checked_add(1)).flatten()),
        ]
        .into_iter()
        .filter_map(|(label, page)| Some((label, page?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU64;

    #[test]
    fn cards_keep_article_identity_even_when_the_summary_is_empty() {
        let note = Row::from(Note {
            id: NonZeroU64::MIN,
            author: "     ".into(),
            summary: "\n".into(),
            published_at: " 昨天 ".into(),
        });
        assert_eq!(note.title, "打开笔记");
        assert_eq!(note.byline, "昨天");
        assert_eq!(note.source, ArticleSource::Read(NonZeroU64::MIN));
        let titled = Row::from(Note {
            id: NonZeroU64::MAX,
            author: "作者 ".into(),
            summary: "  摘要  ".into(),
            published_at: "今天".into(),
        });
        assert_eq!(titled.title, "摘要");
        assert_eq!(titled.byline, "作者 · 今天");
    }

    #[test]
    fn paging_is_independent_of_how_many_rows_could_be_displayed() {
        let actions = |page, has_more| {
            Page::new(NonZeroU32::new(page).unwrap(), NotePage { notes: vec![], has_more })
                .page_choices()
                .map(|(label, page)| (label, page.get()))
                .collect::<Vec<_>>()
        };
        assert!(actions(1, false).is_empty());
        assert_eq!(actions(1, true), [("下一页", 2)]);
        assert_eq!(actions(2, true), [("上一页", 1), ("下一页", 3)]);
        assert_eq!(actions(u32::MAX, true), [("上一页", u32::MAX - 1)]);
    }
}
