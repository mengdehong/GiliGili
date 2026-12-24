use app_core::accounts::LoginTarget;
use app_core::{
    Application, RequestError,
    accounts::{Purpose, Session},
    comments::{CommentAccount, NewComment, Subject},
    dynamics::{Attachment, Draft, DynamicId, PICTURE_LIMIT, TITLE_LIMIT},
};
use gpui_kit::{Context, Window};
use http::HeaderValue;

use ui_account::{offer_login};

use super::{
    ComposeMode, ComposerEvent, ComposerView,
    attachments::{CardSubmission, PictureDraft},
    content::{as_comment, plain_text},
    schedule_value,
};

struct Submission {
    edit: Option<DynamicId>,
    draft: Draft,
    pictures: Vec<PictureDraft>,
    cards: Vec<CardSubmission>,
    comment: Option<(Subject, NewComment)>,
    check_public: bool,
}

impl ComposerView {
    pub(super) fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_submitting() || self.files.is_some() {
            return;
        }
        let submission = match self.submission(cx) {
            Ok(submission) => submission,
            Err(error) => {
                self.set_message(error, cx);
                return;
            }
        };
        self.send_submission(submission, window, cx);
    }

    fn send_submission(
        &mut self,
        mut submission: Submission,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_submitting() {
            return;
        }
        let owner = self.owner();
        match ui_core::services::application(cx).selected_session(Purpose::Main) {
            Ok((Some(session), buvid)) if session.account().mid == owner => {
                self.cookie = session.cookie_header(buvid.as_ref());
                self.session = session;
            }
            Ok(_) => return self.set_message("主账号已切换，请重新打开编辑区。", cx),
            Err(error) => return self.set_message(error.to_string(), cx),
        }
        let target = LoginTarget::for_account(Purpose::Main, Some(owner));
        if self.session.csrf().is_none() {
            offer_login(target, window, cx, move |view, window, cx| {
                view.send_submission(submission, window, cx);
            });
            return;
        }
        let api = self.api.clone();
        let session = self.session.clone();
        let cookie = self.cookie.clone();
        self.message = None;
        self.picker = None;
        self.preview = None;
        self.submit = Some(cx.spawn_in(window, async move |view, cx| {
            let (submission, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = submission.execute(&api, &session, &cookie);
                    (submission, result)
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.submit.take();
                view.pictures.clone_from(&submission.pictures);
                for (card, submitted) in view.cards.iter_mut().zip(submission.cards.iter().cloned()) {
                    card.retain(submitted);
                }
                match result {
                    Ok(event) => cx.emit(event),
                    Err((message, error)) => {
                        view.message = Some(format!("{message}{error}"));
                        if error.needs_sign_in() {
                            offer_login(target, window, cx, move |view, window, cx| {
                                view.send_submission(submission, window, cx);
                            });
                        }
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn submission(&self, cx: &Context<Self>) -> Result<Submission, String> {
        let title = self.title.read(cx).value().trim().to_owned();
        if title.chars().count() > TITLE_LIMIT {
            return Err(format!("动态标题最多 {TITLE_LIMIT} 字。"));
        }
        if self.pictures.len() > PICTURE_LIMIT {
            return Err(format!("最多添加 {PICTURE_LIMIT} 张图片。"));
        }
        let body = self.body.segments(cx);
        let (edit, repost) = match &self.mode {
            ComposeMode::New(_) => (None, None),
            ComposeMode::Edit(post) => (Some(post.id), post.original.as_ref().map(|post| post.id)),
            ComposeMode::Repost(post) => (None, Some(post.id)),
        };
        if repost.is_none()
            && self.pictures.is_empty()
            && self.cards.is_empty()
            && plain_text(&body).trim().is_empty()
        {
            return Err("请输入动态正文、添加图片或添加附件。".into());
        }
        let scheduled_at = self
            .schedule
            .as_ref()
            .map(|field| schedule_value(field, cx))
            .transpose()?;
        let cards = self
            .cards
            .iter()
            .map(|card| card.prepare(scheduled_at, cx))
            .collect::<Result<_, _>>()?;
        let comment = self
            .repost()
            .filter(|_| self.comment_original)
            .and_then(|post| post.comment_subject)
            .map(|subject| as_comment(&body).map(|comment| (subject, comment)))
            .transpose()?;
        Ok(Submission {
            edit,
            draft: Draft {
                title,
                body,
                topic: self.topic.clone(),
                access: self.access,
                comments: self.comments,
                scheduled_at,
                repost,
                ..Draft::default()
            },
            pictures: self.pictures.clone(),
            cards,
            comment,
            check_public: self.check_public.unwrap_or_default() && self.check_available(),
        })
    }
}

impl Submission {
    fn execute(
        &mut self,
        api: &Application,
        session: &Session,
        cookie: &HeaderValue,
    ) -> Result<ComposerEvent, (&'static str, RequestError)> {
        let mut draft = self.draft.clone();
        for picture in &mut self.pictures {
            draft.pictures.push(
                picture
                    .upload(api, session, cookie, false)
                    .map_err(|error| ("图片上传失败。", error))?,
            );
        }
        for card in &mut self.cards {
            match card
                .attach(api, session, cookie)
                .map_err(|error| ("添加附件失败。", error))?
            {
                Attachment::Vote { id, title } => draft.vote = Some((id, title)),
                Attachment::Reservation(id) => draft.reservation = Some(id),
            }
        }
        if let Some(id) = self.edit {
            api.dynamic_write()
                .edit_dynamic(session, cookie, id, draft)
                .map_err(|error| ("保存动态失败。", error))?;
            return Ok(ComposerEvent::Edited);
        }
        let id = api
            .dynamic_write()
            .publish_dynamic(session, cookie, draft)
            .map_err(|error| ("提交动态失败。", error))?;
        let warning = self.comment.take().and_then(|(subject, comment)| {
            let account = CommentAccount {
                csrf: session.csrf().unwrap_or_default().to_owned(),
                cookie: cookie.clone(),
            };
            api.comments()
                .post_comment(subject, comment, &account)
                .err()
                .map(|error| format!("动态已转发，评论原动态失败。{error}"))
        });
        Ok(ComposerEvent::Published { id, check_public: self.check_public, warning })
    }
}
