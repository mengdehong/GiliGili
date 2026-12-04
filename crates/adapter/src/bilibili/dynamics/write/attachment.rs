use std::{collections::BTreeSet, num::NonZeroU64, path::Path};

use app_core::dynamics::{
    DynamicAttachments, DynamicId, Reservation, ReservationControl, ReservationDraft,
    ReservationUpdate, VOTE_OPTIONS, VoteDraft,
};
use chrono::Utc;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Value, json};
use ureq::http::HeaderValue;

use super::{WireId, comment_account, csrf, unavailable};
use crate::bilibili::{
    Api, Envelope, RequestError, SITE, accounts::Session, comments::Picture, http_error,
};

fn vote_payload(vote: VoteDraft, publisher: NonZeroU64, now: i64) -> Value {
    let with_pictures = vote.options.iter().any(|option| option.picture.is_some());
    let options: Vec<_> = vote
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
            "title": vote.title,
            "desc": vote.description,
            "type": u8::from(with_pictures),
            "choice_cnt": vote.max_choices,
            "duration": vote.ends_at - now,
            "options": options,
            "only_fans_level": 0,
            "vote_publisher": publisher,
        },
    })
}

#[derive(Deserialize)]
struct CreatedVote {
    vote_id: WireId,
}

#[derive(Deserialize)]
struct CreatedReservation {
    sid: WireId,
}

#[derive(Deserialize)]
struct ReservationReceipt {
    final_btn_status: u32,
    reserve_update: Option<u64>,
    desc_update: Option<String>,
}

impl DynamicAttachments for Api {
    fn create_dynamic_vote(
        &self,
        account: &Session,
        cookie: &HeaderValue,
        draft: VoteDraft,
    ) -> Result<NonZeroU64, RequestError> {
        let now = Utc::now().timestamp();
        draft.validate_at(now)?;
        let payload = vote_payload(draft, account.account().mid, now);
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

    fn upload_dynamic_vote_picture(
        &self,
        account: &Session,
        cookie: &HeaderValue,
        path: &Path,
    ) -> Result<Picture, RequestError> {
        self.upload_picture(path, &comment_account(account, cookie)?, "vote")
    }

    fn create_dynamic_reservation(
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

    fn click_dynamic_reservation(
        &self,
        account: &Session,
        cookie: &HeaderValue,
        post: DynamicId,
        reservation: &Reservation,
    ) -> Result<ReservationUpdate, RequestError> {
        let ReservationControl::Toggle(toggle) = &reservation.control else {
            return Err(unavailable("当前无法修改此直播预约。"));
        };
        let mut payload = json!({
            "reserve_id": reservation.id,
            "cur_btn_status": toggle.status,
            "dynamic_id_str": post.0.to_string(),
        });
        if let Some(total) = reservation.total {
            payload["reserve_total"] = json!(total);
        }
        let receipt: ReservationReceipt = self
            .dynamic_json(
                "/x/dynamic/feed/reserve/click",
                cookie,
                SITE,
                [("csrf", csrf(account)?)],
                payload,
            )?
            .ok_or_else(|| RequestError::InvalidResponse("预约结果缺少状态。".into()))?;
        Ok(ReservationUpdate {
            status: receipt.final_btn_status,
            total: receipt.reserve_update,
            participation: receipt.desc_update,
        })
    }

    fn cast_dynamic_vote(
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
