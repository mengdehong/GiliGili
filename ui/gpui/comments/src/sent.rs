use std::collections::HashMap;

use app_core::{
    RequestError,
    comments::Comment,
    history::{sent_comment_anchors, SentComments},
};
use gpui_kit::{Context, Task, Window};

use super::{CommentsView, Id, Panel, Thread, ThreadTarget};

#[derive(Default)]
pub(super) struct Sent {
    pub(super) index: SentComments,
    lookup: Option<Task<()>>,
    pub(super) filter: Filter,
}

#[derive(Default)]
pub(super) enum Filter {
    #[default]
    Off,
    Loading {
        _task: Task<()>,
        reveal_reply: bool,
    },
    Ready(Vec<Comment>),
    Failed,
}

impl Sent {
    pub(super) fn active(&self) -> bool {
        !matches!(self.filter, Filter::Off)
    }

    pub(super) fn available(&self) -> bool {
        !self.index.is_empty()
    }

    pub(super) fn reply_target(&self, root: Id) -> Option<ThreadTarget> {
        if !self.active() {
            return None;
        }
        self.index.reply_in(root).map(ThreadTarget::Link)
    }

    pub(super) fn rows(&self) -> &[Comment] {
        match &self.filter {
            Filter::Ready(rows) => rows,
            _ => &[],
        }
    }

    pub(super) fn remove(&mut self, id: Id) {
        self.index.remove(id);
        if !self.available() {
            self.filter = Filter::Off;
        } else if let Filter::Ready(rows) = &mut self.filter {
            rows.retain(|row| self.index.contains_root(row.id));
        }
    }
}

impl CommentsView {
    pub(super) fn check_sent(&mut self, cx: &mut Context<Self>) {
        let (Some(uid), Some(subject)) = (self.uid(), self.subject()) else {
            return;
        };
        let api = self.api.clone();
        let url = self.url.clone();
        self.sent.lookup = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    api.history()
                        .and_then(|history| {
                            history.sent_comment_links(uid).map_err(|error| error.to_string())
                        })
                        .map(|links| sent_comment_anchors(&links, subject, &url))
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.sent.lookup.take();
                match result {
                    Ok(anchors) => {
                        for anchor in anchors.into_iter().rev() {
                            view.sent.index.record(anchor);
                        }
                        if view.sent.active() {
                            view.load_sent(cx);
                        }
                    }
                    Err(error) => eprintln!("无法读取已发送评论：{error}"),
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn select_sent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sync_reader(cx) || !self.sent.available() || self.sent.active() {
            return;
        }
        self.thread_request.take();
        self.panel = Panel::Comments;
        self.clear_selection();
        self.keyboard.reset();
        self.load_sent(cx);
        self.scroll_to_top(window, cx);
    }

    pub(super) fn load_sent(&mut self, cx: &mut Context<Self>) {
        let Some(subject) = self.subject() else { return };
        let api = self.api.clone();
        let cookie = self.cookie();
        let roots = self.sent.index.roots();
        let mut current = HashMap::new();
        if !self.sent.active()
            && let Some(page) = self.page.page()
        {
            for row in &page.items {
                if roots.contains(&row.id) {
                    current.insert(row.id, row.clone());
                }
            }
        }
        self.notice = None;
        let reveal_reply = matches!(
            self.sent.filter,
            Filter::Off | Filter::Failed | Filter::Loading { reveal_reply: true, .. }
        );
        self.sent.filter = Filter::Loading {
            reveal_reply,
            _task: cx.spawn(async move |view, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let mut rows = Vec::new();
                        let mut unavailable = Vec::new();
                        for root in roots {
                            if let Some(row) = current.remove(&root) {
                                rows.push(row);
                                continue;
                            }
                            match api.comments().comment_at(subject, root, cookie.as_ref()) {
                                Ok(row) => rows.push(row),
                                Err(RequestError::Unavailable(_)) => unavailable.push(root),
                                Err(error) => return Err(error),
                            }
                        }
                        Ok((rows, unavailable))
                    })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    match result {
                        Ok((rows, unavailable)) => {
                            view.sent.filter = Filter::Ready(rows);
                            for id in &unavailable {
                                view.sent.remove(*id);
                            }
                            view.feed_layout.invalidate_entries();
                            view.feed_layout.notify_mounted(cx);
                            if reveal_reply
                                && matches!(view.panel, Panel::Comments)
                                && let Some(thread) = view.sent.rows().iter().find_map(|row| {
                                    let target = view.sent.reply_target(row.id)?;
                                    Some(Thread::new(row.id, Some(target)))
                                })
                            {
                                view.open_thread(thread, cx);
                            }
                            if !unavailable.is_empty() {
                                view.notice = Some(
                                    if view.sent.active() {
                                        "部分已发送的评论已不可见。"
                                    } else {
                                        "已发送的评论已不可见。"
                                    }
                                    .into(),
                                );
                            }
                        }
                        Err(error) => {
                            view.sent.filter = Filter::Failed;
                            view.notice = Some(format!("无法加载我的评论。{error}"));
                        }
                    }
                    cx.notify();
                });
            }),
        };
        cx.notify();
    }
}
