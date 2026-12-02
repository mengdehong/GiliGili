use std::{collections::BTreeSet, num::NonZeroU64, ops::RangeInclusive, path::Path};

use chrono::Utc;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Value, json};
use ureq::http::HeaderValue;

use super::{DynamicId, WireId, comment_account, csrf, unavailable};
use crate::bilibili::{
    Api, Envelope, RequestError, SITE, accounts::Session, comments::Picture, http_error,
};

pub const ATTACHMENT_DELAY: RangeInclusive<i64> = 300..=7_776_000;
pub const RESERVATION_TITLE_LIMIT: usize = 14;
pub const VOTE_TITLE_LIMIT: usize = 32;
pub const VOTE_DESCRIPTION_LIMIT: usize = 100;
pub const VOTE_OPTION_LIMIT: usize = 20;
pub const VOTE_OPTIONS: RangeInclusive<usize> = 2..=20;

#[derive(Clone, Debug)]
pub struct VoteDraft {
    pub title: String,
    pub description: String,
    pub options: Vec<VoteOptionDraft>,
    pub max_choices: usize,
    pub ends_at: i64,
}

#[derive(Clone, Debug)]
pub struct VoteOptionDraft {
    pub text: String,
    pub picture: Option<Picture>,
}

#[derive(Clone, Debug)]
pub struct ReservationDraft {
    pub title: String,
    pub starts_at: i64,
    pub members_only: bool,
}

impl VoteDraft {
    pub fn validate(&self) -> Result<(), RequestError> {
        self.validate_at(Utc::now().timestamp())
    }

    fn validate_at(&self, now: i64) -> Result<(), RequestError> {
        if self.title.trim().is_empty() || self.title.chars().count() > VOTE_TITLE_LIMIT {
            return Err(unavailable(format!(
                "请填写不超过 {VOTE_TITLE_LIMIT} 字的投票标题。"
            )));
        }
        if self.description.chars().count() > VOTE_DESCRIPTION_LIMIT {
            return Err(unavailable(format!(
                "投票说明最多 {VOTE_DESCRIPTION_LIMIT} 字。"
            )));
        }
        if !VOTE_OPTIONS.contains(&self.options.len()) {
            return Err(unavailable(format!(
                "请添加 {} 至 {} 项投票选项。",
                VOTE_OPTIONS.start(),
                VOTE_OPTIONS.end(),
            )));
        }
        if !(1..=self.options.len()).contains(&self.max_choices) {
            return Err(unavailable("最多可选项数必须在 1 与选项数量之间。"));
        }
        let with_pictures = self.options.iter().any(|option| option.picture.is_some());
        for option in &self.options {
            if option.text.trim().is_empty() || option.text.chars().count() > VOTE_OPTION_LIMIT {
                return Err(unavailable(format!(
                    "请填写不超过 {VOTE_OPTION_LIMIT} 字的选项文字。"
                )));
            }
            if with_pictures && option.picture.is_none() {
                return Err(unavailable("请为图片投票的每个选项添加图片。"));
            }
        }
        if !ATTACHMENT_DELAY.contains(&self.ends_at.saturating_sub(now)) {
            return Err(unavailable("请选择 5 分钟后至 90 天内的投票截止时间。"));
        }
        Ok(())
    }

    fn payload(self, publisher: NonZeroU64, now: i64) -> Value {
        let with_pictures = self.options.iter().any(|option| option.picture.is_some());
        let options: Vec<_> = self
            .options
            .into_iter()
            .map(|option| {
                json!({
                    "opt_desc": option.text,
                    "img_url": option.picture.map(|picture| picture.url).unwrap_or_default(),
                })
            })
            .collect();
        json!({
            "vote_info": {
                "title": self.title,
                "desc": self.description,
                "type": u8::from(with_pictures),
                "choice_cnt": self.max_choices,
                "duration": self.ends_at - now,
                "options": options,
                "only_fans_level": 0,
                "vote_publisher": publisher,
            },
        })
    }
}

impl ReservationDraft {
    pub fn validate(&self) -> Result<(), RequestError> {
        self.validate_at(Utc::now().timestamp())
    }

    fn validate_at(&self, now: i64) -> Result<(), RequestError> {
        if self.title.trim().is_empty() || self.title.chars().count() > RESERVATION_TITLE_LIMIT {
            return Err(unavailable(format!(
                "请填写不超过 {RESERVATION_TITLE_LIMIT} 字的直播预约标题。"
            )));
        }
        if !ATTACHMENT_DELAY.contains(&self.starts_at.saturating_sub(now)) {
            return Err(unavailable("请选择 5 分钟后至 90 天内的直播预约时间。"));
        }
        Ok(())
    }
}

impl Api {
    pub fn create_dynamic_vote(
        &self,
        account: &Session,
        cookie: &HeaderValue,
        draft: VoteDraft,
    ) -> Result<NonZeroU64, RequestError> {
        let now = Utc::now().timestamp();
        draft.validate_at(now)?;
        let payload = draft.payload(account.account().mid, now);
        let data: Option<CreatedVote> = self.dynamic_json(
            "/x/vote/create",
            cookie,
            SITE,
            [("csrf", csrf(account)?)],
            payload,
        )?;
        data.and_then(|data| data.vote_id.nonzero())
            .ok_or_else(|| RequestError::Retryable("哔哩哔哩未返回投票编号。".into()))
    }

    pub fn upload_dynamic_vote_picture(
        &self,
        account: &Session,
        cookie: &HeaderValue,
        path: &Path,
    ) -> Result<Picture, RequestError> {
        self.upload_picture(path, &comment_account(account, cookie)?, "vote")
    }

    pub fn create_dynamic_reservation(
        &self,
        account: &Session,
        cookie: &HeaderValue,
        draft: ReservationDraft,
    ) -> Result<NonZeroU64, RequestError> {
        draft.validate()?;
        let response = self
            .dynamic_request("/x/new-reserve/up/reserve/create", cookie, SITE)
            .send_form([
                ("type", "2".into()),
                ("sub_type", u8::from(draft.members_only).to_string()),
                ("from", "1".into()),
                ("title", draft.title),
                ("live_plan_start_time", draft.starts_at.to_string()),
                ("csrf", csrf(account)?.into()),
            ])
            .map_err(http_error)?;
        Envelope::<CreatedReservation>::read(response)?
            .into_data()?
            .sid
            .nonzero()
            .ok_or_else(|| RequestError::Retryable("哔哩哔哩未返回直播预约编号。".into()))
    }

    pub fn cast_dynamic_vote(
        &self,
        account: &Session,
        cookie: &HeaderValue,
        post: DynamicId,
        vote: NonZeroU64,
        choices: Vec<NonZeroU64>,
    ) -> Result<(), RequestError> {
        if choices.is_empty()
            || choices.len() > *VOTE_OPTIONS.end()
            || choices.iter().collect::<BTreeSet<_>>().len() != choices.len()
        {
            return Err(unavailable("请选择有效的投票选项。"));
        }
        let csrf = csrf(account)?;
        self.dynamic_json::<IgnoredAny>(
            "/x/vote/do_vote",
            cookie,
            SITE,
            [("csrf", csrf)],
            json!({
                "vote_id": vote,
                "votes": choices,
                "voter_uid": account.account().mid,
                "status": 0,
                "op_bit": 0,
                "dynamic_id": post.0,
                "csrf_token": csrf,
                "csrf": csrf,
            }),
        )?;
        Ok(())
    }
}

#[derive(Deserialize)]
struct CreatedVote {
    vote_id: WireId,
}

#[derive(Deserialize)]
struct CreatedReservation {
    sid: WireId,
}
