use std::num::NonZeroU64;

use serde::Deserialize;
use ureq::http::{HeaderValue, header};
use url::Url;

use crate::bilibili::network::ResponseRead;
use super::{API, Api, Envelope, Flag, RequestError, SITE, WEB_ORIGIN, api_error, http_error};

pub const SHORT_REVIEW_LIMIT: usize = 100;

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub enum ReviewKind {
    #[default]
    Long,
    Short,
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub enum ReviewSort {
    #[default]
    Default,
    Newest,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewCursor(String);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ReviewId(NonZeroU64);

impl ReviewId {
    fn new(id: u64) -> Option<Self> {
        NonZeroU64::new(id).map(Self)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord)]
pub enum ReviewScore {
    One = 1,
    Two,
    Three,
    Four,
    Five,
}

impl ReviewScore {
    pub const ALL: [Self; 5] = [Self::One, Self::Two, Self::Three, Self::Four, Self::Five];

    fn from_points(points: Option<i64>) -> Option<Self> {
        let points = points?;
        if !(2..=10).contains(&points) {
            return None;
        }
        Self::ALL
            .into_iter()
            .find(|score| i64::from(score.stars()) == points / 2)
    }

    pub fn stars(self) -> u8 {
        self as u8
    }
}

pub struct ReviewPage {
    pub items: Vec<Review>,
    pub next: Option<ReviewCursor>,
    pub total: Option<u64>,
}

pub struct Review {
    pub id: Option<ReviewId>,
    pub author_id: Option<NonZeroU64>,
    pub author: String,
    pub title: Option<String>,
    pub content: String,
    pub date: Option<String>,
    pub score: Option<ReviewScore>,
    pub article: Option<Url>,
}

#[derive(Clone)]
pub struct OwnShortReview {
    pub id: ReviewId,
    pub score: Option<ReviewScore>,
    pub content: String,
}

#[derive(Clone, Copy)]
pub enum ShortReviewAction {
    Publish { share_to_dynamics: bool },
    Edit(ReviewId),
}

impl Api {
    pub fn pgc_reviews(
        &self,
        media_id: NonZeroU64,
        kind: ReviewKind,
        sort: ReviewSort,
        cursor: Option<&ReviewCursor>,
        cookie: Option<&HeaderValue>,
    ) -> Result<ReviewPage, RequestError> {
        let path = match kind {
            ReviewKind::Long => "/pgc/review/long/list",
            ReviewKind::Short => "/pgc/review/short/list",
        };
        let sort = match sort {
            ReviewSort::Default => "0",
            ReviewSort::Newest => "1",
        };
        let id = media_id.to_string();
        let query = [
            ("media_id", id.as_str()),
            ("ps", "20"),
            ("sort", sort),
            ("web_location", "666.19"),
        ];
        let data: ReviewList = self
            .get_envelope(
                path,
                &media_url(media_id),
                query
                    .into_iter()
                    .chain(cursor.map(|cursor| ("cursor", cursor.0.as_str()))),
                cookie,
            )?
            .into_data()?;
        Ok(ReviewPage {
            items: data
                .list
                .unwrap_or_default()
                .into_iter()
                .map(ReviewRow::into_review)
                .collect(),
            next: data
                .next
                .filter(|next| !next.is_empty() && next != "0")
                .map(ReviewCursor)
                .filter(|next| Some(next) != cursor),
            total: data.total.or(data.count),
        })
    }

    pub fn own_pgc_short_review(
        &self,
        media_id: NonZeroU64,
        cookie: &HeaderValue,
    ) -> Result<Option<OwnShortReview>, RequestError> {
        let response: UserReviewResponse = self
            .transport
            .get(format!("{API}/pgc/review/user"))
            .no_redirect()
            .header(header::ACCEPT, "application/json")
            .header(header::COOKIE, cookie)
            .header(header::REFERER, media_url(media_id))
            .query("media_id", media_id.to_string())
            .call()
            .map_err(http_error)?
            .read_json()
            .map_err(http_error)?;
        if response.code != 0 {
            return Err(api_error(response.code, response.message));
        }
        let review = response
            .result
            .and_then(|result| result.review)
            .ok_or_else(|| {
                RequestError::Unavailable("哔哩哔哩未返回主账号的评分信息，请检查登录状态。".into())
            })?;
        Ok(review.short_review.and_then(|short| {
            Some(OwnShortReview {
                id: short.review_id.and_then(ReviewId::new)?,
                score: ReviewScore::from_points(short.score)
                    .or_else(|| ReviewScore::from_points(review.score)),
                content: short.content.unwrap_or_default(),
            })
        }))
    }

    pub fn submit_pgc_short_review(
        &self,
        media_id: NonZeroU64,
        action: ShortReviewAction,
        score: ReviewScore,
        content: String,
        cookie: &HeaderValue,
        csrf: &str,
    ) -> Result<Option<OwnShortReview>, RequestError> {
        if csrf.is_empty() {
            return Err(RequestError::Unavailable(
                "当前登录缺少 CSRF 凭据，请重新登录。".into(),
            ));
        }
        if content.chars().count() > SHORT_REVIEW_LIMIT {
            return Err(RequestError::Unavailable(format!(
                "短评最多 {SHORT_REVIEW_LIMIT} 字。"
            )));
        }
        let (path, extra) = match action {
            ShortReviewAction::Publish { share_to_dynamics } => (
                "/pgc/review/short/post",
                share_to_dynamics.then_some(("share_feed", "1".to_owned())),
            ),
            ShortReviewAction::Edit(id) => (
                "/pgc/review/short/modify",
                Some(("review_id", id.0.to_string())),
            ),
        };
        let data = Envelope::<SubmitResponse>::read(
            self.transport
                .post(format!("{API}{path}"))
                .header(header::ACCEPT, "application/json")
                .header(header::COOKIE, cookie)
                .header(header::ORIGIN, WEB_ORIGIN)
                .header(header::REFERER, media_url(media_id))
                .send_form(
                    [
                        ("media_id", media_id.to_string()),
                        ("score", (score.stars() * 2).to_string()),
                        ("content", content.clone()),
                        ("csrf", csrf.to_owned()),
                    ]
                    .into_iter()
                    .chain(extra),
                )
                .map_err(http_error)?,
        )?
        .checked()?
        .unwrap_or_default();
        if data.need_captcha.is_some_and(Flag::enabled) {
            return Err(RequestError::Unavailable(
                "哔哩哔哩要求验证码，请前往作品网页完成验证。".into(),
            ));
        }
        let id = match action {
            ShortReviewAction::Publish { .. } => data.id.and_then(ReviewId::new),
            ShortReviewAction::Edit(id) => Some(id),
        };
        Ok(id.map(|id| OwnShortReview {
            id,
            score: Some(score),
            content: data.content.unwrap_or(content),
        }))
    }
}

fn media_url(media_id: NonZeroU64) -> String {
    super::pgc::SeasonLink::Media(media_id).address()
}

#[derive(Deserialize)]
struct ReviewList {
    list: Option<Vec<ReviewRow>>,
    next: Option<String>,
    count: Option<u64>,
    total: Option<u64>,
}

#[derive(Deserialize)]
struct ReviewRow {
    review_id: Option<u64>,
    article_id: Option<u64>,
    url: Option<String>,
    author: Option<ReviewAuthor>,
    mid: Option<u64>,
    title: Option<String>,
    content: Option<String>,
    push_time_str: Option<String>,
    score: Option<i64>,
}

impl ReviewRow {
    fn into_review(self) -> Review {
        let article = self
            .url
            .as_deref()
            .and_then(super::https_url)
            .filter(|url| {
                url.host_str().is_some_and(super::links::is_main_host)
                    && (url.path().starts_with("/read/") || url.path().starts_with("/opus/"))
            })
            .or_else(|| {
                let id = NonZeroU64::new(self.article_id?)?;
                Url::parse(&format!("{SITE}read/cv{id}")).ok()
            });
        let author = self.author.unwrap_or_default();
        Review {
            id: self.review_id.and_then(ReviewId::new),
            author_id: author
                .mid
                .and_then(NonZeroU64::new)
                .or_else(|| NonZeroU64::new(self.mid?)),
            author: author
                .uname
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| "哔哩哔哩用户".into()),
            title: self.title.filter(|text| !text.is_empty()),
            content: self.content.unwrap_or_default(),
            date: self.push_time_str.filter(|date| !date.is_empty()),
            score: ReviewScore::from_points(self.score),
            article,
        }
    }
}

#[derive(Default, Deserialize)]
struct ReviewAuthor {
    mid: Option<u64>,
    uname: Option<String>,
}

#[derive(Deserialize)]
struct UserReviewResponse {
    code: i32,
    message: Option<String>,
    result: Option<UserReviewResult>,
}

#[derive(Deserialize)]
struct UserReviewResult {
    review: Option<UserReview>,
}

#[derive(Deserialize)]
struct UserReview {
    score: Option<i64>,
    short_review: Option<UserShortReview>,
}

#[derive(Deserialize)]
struct UserShortReview {
    review_id: Option<u64>,
    score: Option<i64>,
    content: Option<String>,
}

#[derive(Default, Deserialize)]
struct SubmitResponse {
    id: Option<u64>,
    content: Option<String>,
    need_captcha: Option<Flag>,
}
