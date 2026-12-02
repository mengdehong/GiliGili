use std::num::{NonZeroU32, NonZeroU64};

use app_core::video::{AiPoint, AiSection, AiSummary, Note, NotePage, VideoInsights};
use http::HeaderValue;
use serde::Deserialize;

use crate::bilibili::{Api, RequestError, SITE, links::Bvid};

use super::{VideoAccount, VideoTarget, optional_default};

const NOTES_PER_PAGE: u32 = 10;

#[derive(Deserialize)]
struct WireAiSummary {
    #[serde(default, deserialize_with = "optional_default")]
    summary: String,
    #[serde(rename = "outline", deserialize_with = "optional_default", default)]
    sections: Vec<WireAiSection>,
}

#[derive(Deserialize)]
struct WireAiSection {
    #[serde(default, deserialize_with = "optional_default")]
    title: String,
    #[serde(rename = "timestamp")]
    seconds: Option<u64>,
    #[serde(
        rename = "part_outline",
        deserialize_with = "optional_default",
        default
    )]
    points: Vec<WireAiPoint>,
}

#[derive(Deserialize)]
struct WireAiPoint {
    #[serde(rename = "timestamp")]
    seconds: u64,
    #[serde(rename = "content")]
    text: String,
}

impl From<WireAiSummary> for AiSummary {
    fn from(summary: WireAiSummary) -> Self {
        Self {
            summary: summary.summary,
            sections: summary.sections.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<WireAiSection> for AiSection {
    fn from(section: WireAiSection) -> Self {
        Self {
            title: section.title,
            seconds: section.seconds,
            points: section.points.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<WireAiPoint> for AiPoint {
    fn from(point: WireAiPoint) -> Self {
        Self {
            seconds: point.seconds,
            text: point.text,
        }
    }
}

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

#[derive(Deserialize)]
struct AiResponse {
    code: i32,
    message: Option<String>,
    model_result: Option<WireAiSummary>,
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
                    author: note
                        .author
                        .and_then(|author| author.name)
                        .unwrap_or_default(),
                    summary: note.summary.unwrap_or_default(),
                    published_at: note.pubtime.unwrap_or_default(),
                })
            })
            .collect();
        Ok(NotePage { notes, has_more })
    }

    fn video_ai_summary(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        owner: Option<NonZeroU64>,
        cookie: Option<&HeaderValue>,
    ) -> Result<AiSummary, RequestError> {
        let mut query = vec![("bvid", bvid.to_string()), ("cid", cid.to_string())];
        if let Some(owner) = owner {
            query.push(("up_mid", owner.to_string()));
        }
        let query = self.sign_wbi_query(query, cookie)?;
        let response: AiResponse = self
            .get_envelope(
                "/x/web-interface/view/conclusion/get",
                &format!("{SITE}video/{bvid}/"),
                query,
                cookie,
            )?
            .into_data()?;
        let message = response
            .message
            .filter(|message| !message.trim().is_empty());
        match response.code {
            0 => response
                .model_result
                .filter(|result| !result.summary.trim().is_empty() || !result.sections.is_empty())
                .map(Into::into)
                .ok_or_else(|| RequestError::Unavailable("平台未提供此分 P 的 AI 总结。".into())),
            1 => Err(RequestError::Retryable(message.unwrap_or_else(|| {
                "哔哩哔哩正在生成 AI 总结，请稍后重试。".into()
            }))),
            _ => Err(RequestError::Unavailable(
                message.unwrap_or_else(|| "平台未提供此分 P 的 AI 总结。".into()),
            )),
        }
    }
}
