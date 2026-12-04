use std::num::NonZeroU64;

use app_core::{
    Application, RequestError,
    accounts::Purpose,
    feed::{AppFeedback, Card, CardTarget, FeedbackReason, Source},
    links::VideoId,
    video::AiSummary,
};
use gpui_kit::{ClipboardItem, Context, PromptLevel, Task, Window, component::WindowExt};

use crate::{LocalHistory, MainView};

use super::{AccountRevision, Feed, account::Reader};

#[derive(Clone)]
pub(super) enum Feedback {
    App(AppFeedback, FeedbackReason),
    Dislike(NonZeroU64),
}

impl Feedback {
    fn purpose(&self) -> Purpose {
        match self {
            Self::App(..) => Purpose::Recommendations,
            Self::Dislike(_) => Purpose::Main,
        }
    }

    fn submit(&self, api: &Application, reader: &Reader, undo: bool) -> Result<(), RequestError> {
        let key = reader.access_key()?;
        match self {
            Self::App(menu, reason) => api.feed_actions().app_feedback(key, menu, reason, undo),
            Self::Dislike(aid) => api.feed_actions().web_dislike(key, *aid, undo),
        }
    }
}

#[derive(Clone)]
struct Receipt {
    source: Source,
    target: CardTarget,
    uid: NonZeroU64,
    feedback: Feedback,
}

#[derive(Default)]
pub(super) struct CardActions {
    pub notice: Option<String>,
    pub summary: Option<(Feed, String, AiSummary)>,
    work: Option<Task<()>>,
    undo: Vec<Receipt>,
}

impl CardActions {
    pub(super) fn pending(&self) -> bool {
        self.work.is_some()
    }

    pub(super) fn can_undo(&self, feed: Feed, uid: Option<NonZeroU64>) -> bool {
        self.undo
            .iter()
            .any(|receipt| feed == Feed::Recommended(receipt.source) && uid == Some(receipt.uid))
    }

    pub(super) fn hidden(&self, feed: Feed, target: &CardTarget, uid: Option<NonZeroU64>) -> bool {
        self.undo.iter().any(|receipt| {
            feed == Feed::Recommended(receipt.source)
                && uid == Some(receipt.uid)
                && *target == receipt.target
        })
    }
}

impl MainView {
    pub(super) fn card_accounts_current(
        &mut self,
        revision: AccountRevision,
        cx: &mut Context<Self>,
    ) -> bool {
        if revision == AccountRevision::read(cx) {
            return true;
        }
        self.home_feeds.actions.notice = Some("账号已切换，请重新打开卡片菜单。".into());
        cx.notify();
        false
    }

    pub(super) fn copy_bvid(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.home_feeds.actions.notice = Some("已复制 BV 号".into());
        cx.notify();
    }

    pub(super) fn add_watch_later(&mut self, id: VideoId, window: &Window, cx: &mut Context<Self>) {
        let window = window.window_handle();
        let revision = AccountRevision::read(cx).main;
        self.request_card(
            cx,
            Purpose::Main,
            move |api, reader| {
                let (cookie, csrf) = reader.write_credentials()?;
                api.feed_actions().watch_later(&cookie, csrf, &id)
            },
            move |_, _, cx| {
                if revision == AccountRevision::read(cx).main {
                    let _ = window.update(cx, |_, window, cx| {
                        window.push_notification("已加入稍后再看", cx);
                    });
                }
            },
        );
    }

    pub(super) fn open_ai_summary(&mut self, feed: Feed, card: Card, cx: &mut Context<Self>) {
        let title = card.title.clone();
        self.home_feeds.actions.summary = None;
        if let Some(page) = self.current_page() {
            page.reset_scroll();
        }
        let revision = AccountRevision::read(cx).main;
        self.request_card(
            cx,
            Purpose::Main,
            move |api, reader| api.feed_actions().ai_summary(reader.cookie().as_ref(), &card),
            move |view, summary, cx| {
                if AccountRevision::read(cx).main == revision {
                    view.home_feeds.actions.summary = Some((feed, title, summary));
                }
            },
        );
    }

    pub(super) fn hide_creator(&mut self, uid: NonZeroU64, name: &str, cx: &mut Context<Self>) {
        let result = cx.global::<LocalHistory>().store().and_then(|store| {
            store
                .block_author(uid, name)
                .map_err(|error| error.to_string())
        });
        self.home_feeds.actions.notice = Some(match result {
            Ok(()) => {
                self.refresh_local_blocks(cx);
                "已在本地屏蔽该 UP 主".into()
            }
            Err(error) => error,
        });
        cx.notify();
    }

    pub(super) fn confirm_creator_block(
        &mut self,
        uid: NonZeroU64,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let revision = AccountRevision::read(cx);
        let prompt = window.prompt(
            PromptLevel::Warning,
            &format!("在哔哩哔哩拉黑 {name}？"),
            Some("此操作会更新当前主账号的平台黑名单。"),
            &["拉黑", "取消"],
            cx,
        );
        cx.spawn(async move |view, cx| {
            if prompt.await == Ok(0) {
                let _ = view.update(cx, |view, cx| {
                    if view.card_accounts_current(revision, cx) {
                        view.platform_block_creator(uid, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn platform_block_creator(&mut self, uid: NonZeroU64, cx: &mut Context<Self>) {
        self.request_card(
            cx,
            Purpose::Main,
            move |api, reader| {
                let (cookie, csrf) = reader.write_credentials()?;
                api.feed_actions().block_creator(&cookie, csrf, uid)?;
                Ok(reader.uid())
            },
            move |view, owner, cx| {
                view.home_feeds.platform_request = None;
                if view.home_feeds.platform_owner == owner {
                    view.home_feeds.platform_blocks.insert(uid);
                } else {
                    view.refresh_platform_blocks(cx);
                }
                view.home_feeds.actions.notice = Some("已拉黑该 UP 主".into());
            },
        );
    }

    pub(super) fn submit_feedback(
        &mut self,
        source: Source,
        target: CardTarget,
        feedback: Feedback,
        cx: &mut Context<Self>,
    ) {
        self.request_card(
            cx,
            feedback.purpose(),
            move |api, reader| {
                feedback.submit(&api, &reader, false)?;
                let uid = reader.uid().expect("feedback requires an account");
                Ok(Receipt {
                    source,
                    target,
                    uid,
                    feedback,
                })
            },
            |view, receipt, cx| {
                view.home_feeds.actions.notice = Some(
                    match receipt.feedback {
                        Feedback::App(..) => "已提交不感兴趣",
                        Feedback::Dislike(_) => "已点踩",
                    }
                    .into(),
                );
                view.home_feeds.actions.undo.push(receipt);
                cx.notify();
            },
        );
    }

    pub(super) fn undo_feedback(&mut self, feed: Feed, cx: &mut Context<Self>) {
        let uid = self.home_feeds.feedback_uid(feed);
        let Some(index) = self.home_feeds.actions.undo.iter().rposition(|receipt| {
            feed == Feed::Recommended(receipt.source) && uid == Some(receipt.uid)
        }) else {
            return;
        };
        let receipt = self.home_feeds.actions.undo[index].clone();
        self.request_card(
            cx,
            receipt.feedback.purpose(),
            move |api, reader| {
                if reader.uid() != Some(receipt.uid) {
                    return Err(RequestError::Unavailable(
                        "请切回提交反馈时使用的账号。".into(),
                    ));
                }
                receipt.feedback.submit(&api, &reader, true)
            },
            move |view, _, _| {
                view.home_feeds.actions.undo.remove(index);
                view.home_feeds.actions.notice = Some("已撤销反馈".into());
            },
        );
    }

    fn request_card<R: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        purpose: Purpose,
        run: impl FnOnce(Application, Reader) -> Result<R, RequestError> + Send + 'static,
        finish: impl FnOnce(&mut Self, R, &mut Context<Self>) + 'static,
    ) {
        if self.home_feeds.actions.pending() {
            return;
        }
        let reader = match Reader::selected(&crate::application(cx), purpose) {
            Ok(reader) => reader,
            Err(error) => {
                self.home_feeds.actions.notice = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        let api = crate::application(cx);
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { run(api, reader) })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.home_feeds.actions.work = None;
                match result {
                    Ok(result) => finish(view, result, cx),
                    Err(error) => view.home_feeds.actions.notice = Some(error.to_string()),
                }
                cx.notify();
            });
        });
        self.home_feeds.actions.notice = None;
        self.home_feeds.actions.work = Some(task);
        cx.notify();
    }
}
