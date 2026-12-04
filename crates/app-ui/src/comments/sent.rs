use std::collections::HashMap;

use app_core::{RequestError, comments::Comment, history::sent_comment_roots};
use gpui_kit::{Context, Task, Window, component::WindowExt};

use super::{CommentsView, Id};
use crate::ui::Load;

pub(super) enum Sent {
    Idle,
    Loading { _task: Task<()> },
    Ready(Vec<Comment>),
}

impl Sent {
    pub(super) fn rows(&self) -> &[Comment] {
        match self {
            Self::Ready(rows) => rows,
            Self::Idle | Self::Loading { .. } => &[],
        }
    }
}

impl CommentsView {
    pub(super) fn sent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_reader(cx);
        if matches!(self.sent, Sent::Ready(_)) {
            self.sent = Sent::Idle;
            cx.notify();
            return;
        }
        let Some(uid) = self.uid() else {
            window.push_notification("登录主账号后可查看本机已发送的评论。", cx);
            return;
        };
        let Some(subject) = self.subject() else {
            return;
        };
        let api = self.api.clone();
        let cookie = self.cookie();
        let url = self.url.clone();
        let current: HashMap<Id, Comment> = self
            .feed_rows()
            .into_iter()
            .map(|row| (row.id, row.clone()))
            .collect();

        self.sent = Sent::Loading {
            _task: cx.spawn_in(window, async move |view, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let links = api
                            .history()
                            .and_then(|history| {
                                history
                                    .sent_comment_links(uid)
                                    .map_err(|error| error.to_string())
                            })
                            .map_err(|error| format!("无法读取已发送评论。{error}"))?;
                        let mut rows = Vec::new();
                        let mut unavailable = 0;
                        for root in sent_comment_roots(&links, subject, &url) {
                            if let Some(row) = current.get(&root) {
                                rows.push(row.clone());
                                continue;
                            }
                            match api.comments().comment_at(subject, root, cookie.as_ref()) {
                                Ok(row) => rows.push(row),
                                Err(RequestError::Unavailable(_)) => unavailable += 1,
                                Err(error) => return Err(format!("无法加载已发送评论。{error}")),
                            }
                        }
                        Ok((rows, unavailable))
                    })
                    .await;
                let _ = view.update_in(cx, |view, window, cx| {
                    match result {
                        Ok((rows, unavailable)) if rows.is_empty() => {
                            view.sent = Sent::Idle;
                            window.push_notification(
                                if unavailable == 0 {
                                    "当前账号在此内容下没有本机发送记录"
                                } else {
                                    "本机有发送记录，相关评论已不可见"
                                },
                                cx,
                            );
                        }
                        Ok((rows, unavailable)) => {
                            view.sent = Sent::Ready(rows);
                            view.scroll_to_top(window, cx);
                            if unavailable > 0 {
                                window.push_notification("部分已发送的评论已不可见", cx);
                            }
                        }
                        Err(error) => {
                            view.sent = Sent::Idle;
                            window.push_notification(error, cx);
                        }
                    }
                    cx.notify();
                });
            }),
        };
    }

    pub(super) fn feed_rows(&self) -> Vec<&Comment> {
        let page = match &self.page {
            Load::Ready(page) => page.items.as_slice(),
            Load::Loading | Load::Failed(_) => &[],
        };
        let thread = self.inline_thread().and_then(|thread| match &thread.data {
            Load::Ready(replies) => Some(&replies.root),
            Load::Loading | Load::Failed(_) => None,
        });
        let sent = self.sent.rows();
        let mut rows = Vec::with_capacity(page.len() + sent.len() + usize::from(thread.is_some()));
        let mut seen = std::collections::HashSet::new();
        for row in sent
            .iter()
            .map(|sent| page.iter().find(|row| row.id == sent.id).unwrap_or(sent))
            .chain(thread.filter(|root| !page.iter().any(|row| row.id == root.id)))
            .chain(page)
        {
            if seen.insert(row.id) {
                rows.push(row);
            }
        }
        rows.sort_by_key(|row| row.pin != Some(app_core::comments::Pin::Owner));
        rows
    }
}
