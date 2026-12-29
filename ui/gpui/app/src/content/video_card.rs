use std::num::NonZeroU64;

use app_core::accounts::{LoginTarget, Purpose};
use gpui_kit::{App, Context, WeakEntity, Window, component::WindowExt};
use ui_core::{
    accounts::{AccountChanges, VideoIdentity},
    feed::WatchLater,
};
use ui_kit::{
    gallery::{VideoCardAction, VideoCardWrite, WriteResult},
    ui::feedback::Feedback,
};

use crate::{MainView, VideoOpen, account_view::offer_login, navigation::Route};

impl MainView {
    pub(crate) fn run_video_card_action(
        &mut self,
        action: &VideoCardAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            VideoCardAction::Play(link, anchor) => {
                self.open_detail(
                    link.clone(),
                    VideoOpen {
                        anchor: *anchor,
                        play_now: true,
                        ..Default::default()
                    },
                    window,
                    cx,
                );
            }
            VideoCardAction::Login => crate::account_view::open_guest_login(Purpose::Main, window, cx),
            VideoCardAction::Write(action, revision, feedback) => {
                if video_card_account_current(*revision, window, cx) {
                    self.run_video_card_write(action.clone(), feedback.clone(), window, cx);
                }
            }
        }
    }

    fn run_video_card_write(
        &mut self,
        action: VideoCardWrite,
        feedback: Option<WeakEntity<Feedback>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let identity = match VideoIdentity::required(&crate::application(cx)) {
            Ok(identity) => identity,
            Err(error) if error.needs_sign_in() => {
                offer_login(
                    LoginTarget::for_account(Purpose::Main, None),
                    window,
                    cx,
                    move |view, window, cx| {
                        view.run_video_card_write(action, feedback, window, cx);
                    },
                );
                return;
            }
            Err(error) => {
                window.push_notification(error.to_string(), cx);
                return;
            }
        };
        let api = crate::application(cx);
        let revision = AccountChanges::revision(cx, Purpose::Main);
        let target = LoginTarget::for_account(Purpose::Main, Some(identity.mid()));
        if let VideoCardWrite::WatchLater { id, .. } = &action
            && !WatchLater::begin(id, cx)
        {
            return;
        }
        let retry = action.clone();
        cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { action.submit(&api, &identity) })
                .await;
            if let VideoCardWrite::WatchLater { id, add, .. } = &retry {
                gpui_kit::AsyncApp::update(cx, |cx| {
                    WatchLater::finish(id, revision, *add, result.is_ok(), cx)
                });
            }
            let _ = view.update_in(cx, |_, window, cx| {
                if !video_card_account_current(revision, window, cx) {
                    return;
                }
                match result {
                    Ok(WriteResult::WatchLater(add)) => window.push_notification(
                        if add {
                            "已加入稍后再看"
                        } else {
                            "已移出稍后再看"
                        },
                        cx,
                    ),
                    Ok(WriteResult::Favorited) => {
                        if let Some(feedback) = feedback {
                            let _ = feedback.update(cx, |state, cx| state.show(cx));
                        }
                    }
                    Err(error) if error.needs_sign_in() => {
                        offer_login(target, window, cx, move |view, window, cx| {
                            view.run_video_card_write(retry, feedback, window, cx);
                        });
                    }
                    Err(error) => window.push_notification(error.to_string(), cx),
                }
            });
        })
        .detach();
    }

    pub(super) fn refresh_video_blocks(&mut self, blocked: Option<NonZeroU64>, cx: &mut Context<Self>) {
        if let Route::Detail { view, .. } = self.history.current() {
            view.update(cx, |detail, cx| detail.refresh_related_blocks(blocked, cx));
        }
    }
}

fn video_card_account_current(revision: u64, window: &mut Window, cx: &mut App) -> bool {
    if AccountChanges::revision(cx, Purpose::Main) == revision {
        return true;
    }
    window.push_notification("账号已切换，请重新操作", cx);
    false
}
