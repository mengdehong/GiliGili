use std::num::{NonZeroU32, NonZeroU64};

use app_core::video::{Note, NotePage, VideoInsights};
use serde::Deserialize;

use crate::bilibili::{Api, RequestError, SITE};

use super::{VideoAccount, VideoTarget};

const NOTES_PER_PAGE: u32 = 10;

#[derive(Deserialize)]
struct NotesData {
    list: Option<Vec<NoteEntry>>,
    page: Option<NotesPagination>,
}

#[derive(Deserialize)]
struct NoteEntry {
    cvid: Option<u64>,
    author: Option<NoteAuthor>,
    summary: Option<String>,
    pubtime: Option<String>,
}

#[derive(Deserialize)]
struct NoteAuthor {
    name: Option<String>,
}

#[derive(Deserialize)]
struct NotesPagination {
    total: u64,
    size: Option<u32>,
    num: Option<u32>,
}

impl VideoInsights for Api {
    fn video_notes(
        &self,
        target: &VideoTarget,
        owner: Option<NonZeroU64>,
        page: NonZeroU32,
        account: Option<&VideoAccount<'_>>,
    ) -> Result<NotePage, RequestError> {
        let mut query = vec![
            ("oid", target.aid.to_string()),
            ("oid_type", "0".into()),
            ("pn", page.to_string()),
            ("ps", NOTES_PER_PAGE.to_string()),
        ];
        if let Some(owner) = owner {
            query.push(("uper_mid", owner.to_string()));
        }
        if let Some(csrf) = account.and_then(|account| account.csrf) {
            query.push(("csrf", csrf.into()));
        }
        let notes: NotesData = self
            .get_envelope(
                "/x/note/publish/list/archive",
                &format!("{SITE}video/{}/", target.bvid),
                query,
                account.map(|account| account.cookie),
            )?
            .into_data()?;
        let has_more = notes.page.is_some_and(|response| {
            u64::from(response.num.unwrap_or(page.get()))
                * u64::from(response.size.unwrap_or(NOTES_PER_PAGE))
                < response.total
        });
        let notes = notes
            .list
            .unwrap_or_default()
            .into_iter()
            .filter_map(|note| {
                Some(Note {
                    id: NonZeroU64::new(note.cvid?)?,
                    author: note.author.and_then(|author| author.name).unwrap_or_default(),
                    summary: note.summary.unwrap_or_default(),
                    published_at: note.pubtime.unwrap_or_default(),
                })
            })
            .collect();
        Ok(NotePage { notes, has_more })
    }
}
