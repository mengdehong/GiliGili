use app_core::{
    links::LinkTarget,
    messages::{LikeActor, LikeCursor, NoticeCursor, NoticeKind, NoticeSubject, Notification},
};
use chrono::{Datelike, Local};
use gpui_kit::{Context, Div, Window, div, prelude::*, px};
use ui_kit::ui;
use ui_nsh_widgets::{messages as m, dynamics::Tool};
use super::{
    Command, Content, MessagesView, Paged, Screen,
    surface::{NoticeCommand, system_runs},
    inbox::text::runs,
};
const NOTICE_WIDTH: f32 = 840.;

struct Likes {
    notice: Notification,
    people: Paged<LikeActor, LikeCursor>,
}

fn short_notice_time(value: &str) -> &str {
    const MINUTE_END: usize = "0000-00-00 00:00".len();
    let value = if value.as_bytes().get(MINUTE_END) == Some(&b':') {
        value.get(..MINUTE_END).unwrap_or(value)
    } else {
        value
    };
    value.split_once('-').map_or(value, |(year, date)| {
        if year.parse::<i32>().ok() == Some(Local::now().year()) {
            date
        } else {
            value
        }
    })
}

fn reply_message<'a>(text: &'a str, owner: Option<&str>) -> &'a str {
    owner
        .filter(|name| !name.is_empty())
        .and_then(|name| {
            text.trim_start()
                .strip_prefix("回复")?
                .trim_start()
                .strip_prefix('@')?
                .strip_prefix(name)?
                .trim_start()
                .strip_prefix([':', '：'])
        })
        .map_or(text, str::trim_start)
}

pub(super) struct Notices {
    pub(super) kind: NoticeKind,
    pub(super) entries: Paged<Notification, NoticeCursor>,
    likes: Option<Likes>,
}

impl MessagesView {
    pub(super) fn open_notices(&mut self, kind: NoticeKind, cx: &mut Context<Self>) {
        self.change_screen(
            Screen::Notices(Notices { kind, entries: Paged::default(), likes: None }),
            cx,
        );
        self.load_notices(true, cx);
    }

    pub(super) fn refresh_notices(&mut self, cx: &mut Context<Self>) {
        if matches!(&self.screen, Screen::Notices(page) if page.likes.is_some()) {
            self.load_likes(true, cx);
        } else {
            self.load_notices(true, cx);
        }
    }

    fn load_notices(&mut self, reset: bool, cx: &mut Context<Self>) {
        let (Screen::Notices(page), Ok(Some(client))) =
            (&mut self.screen, self.client.as_ref().cloned())
        else {
            return;
        };
        let kind = page.kind;
        if kind != NoticeKind::System
            && self.notice_emotes.is_none()
            && self.notice_emote_request.is_none()
        {
            self.notice_emote_request = Some(Self::fetch(
                cx,
                client.clone(),
                |client| client.emotes(),
                |view, result, cx| {
                    view.notice_emote_request = None;
                    if let Ok(emotes) = result {
                        view.notice_emotes =
                            Some(emotes.into_iter().map(|emote| (emote.token.clone(), emote)).collect());
                        cx.notify();
                    }
                },
            ));
        }
        page.entries.load(reset, |cursor| {
            Self::fetch(
                cx,
                client,
                move |client| {
                    let page = client.notifications(kind, cursor.as_ref())?;
                    let ack = if kind == NoticeKind::System && cursor.is_none() {
                        page.items.first().map(|notice| client.mark_notice_read(notice))
                    } else {
                        None
                    };
                    Ok((page, ack))
                },
                move |view, result, cx| {
                    if let Screen::Notices(page) = &mut view.screen {
                        let updated = page.entries.complete(
                            result.map(|(entries, ack)| {
                                if let Some(Err(error)) = ack {
                                    view.feedback = Some(error.to_string());
                                }
                                (entries.items, entries.next)
                            }),
                            false,
                        );
                        if updated {
                            view.refresh_unread(cx);
                        }
                        cx.notify();
                    }
                },
            )
        });
        cx.notify();
    }

    fn open_likes(&mut self, notice: Notification, cx: &mut Context<Self>) {
        if let Screen::Notices(page) = &mut self.screen {
            page.likes = Some(Likes { notice, people: Paged::default() });
            self.load_likes(true, cx);
        }
    }

    fn load_likes(&mut self, reset: bool, cx: &mut Context<Self>) {
        let (Screen::Notices(Notices { likes: Some(likes), .. }), Ok(Some(client))) =
            (&mut self.screen, self.client.as_ref().cloned())
        else {
            return;
        };
        likes.people.load(reset, |cursor| {
            let notice = likes.notice.clone();
            Self::fetch(
                cx,
                client,
                move |client| client.like_details(&notice, cursor.as_ref()),
                |view, result, cx| {
                    if let Screen::Notices(Notices { likes: Some(likes), .. }) = &mut view.screen {
                        likes.people.complete(result.map(|page| (page.items, page.next)), false);
                        cx.notify();
                    }
                },
            )
        });
        cx.notify();
    }

    fn delete_notice(&mut self, notice: Notification, window: &mut Window, cx: &mut Context<Self>) {
        let kind = notice.kind;
        self.confirm(
            ("删除这条通知？", None),
            ui::ConfirmAction::Danger("删除通知"),
            window,
            cx,
            move |client| client.delete_notification(&notice),
            move |view, _, cx| {
                if matches!(&view.screen, Screen::Notices(page) if page.kind == kind) {
                    view.load_notices(true, cx);
                } else {
                    view.refresh_unread(cx);
                }
            },
        );
    }

    fn mute_notice(&mut self, notice: Notification, window: &mut Window, cx: &mut Context<Self>) {
        self.run(
            window,
            cx,
            move |client| client.set_like_muted(&notice, !notice.muted),
            |view, _, cx| {
                if matches!(&view.screen, Screen::Notices(page) if page.kind == NoticeKind::Like) {
                    view.load_notices(true, cx);
                }
            },
        );
    }

    pub(super) fn notice_command(
        &mut self,
        kind: NoticeKind,
        index: usize,
        id: Option<u64>,
        cmd: NoticeCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Screen::Notices(page) = &self.screen else {
            return;
        };
        let Some(n) = page
            .entries
            .items
            .get(index)
            .filter(|n| n.kind == kind && n.id() == id)
            .cloned()
        else {
            return;
        };
        match cmd {
            NoticeCommand::Likes => self.open_likes(n, cx),
            NoticeCommand::Mute => self.mute_notice(n, window, cx),
            NoticeCommand::Delete => self.delete_notice(n, window, cx),
        }
    }
    pub(super) fn close_likes(&mut self, cx: &mut Context<Self>) {
        if let Screen::Notices(page) = &mut self.screen {
            page.likes = None;
            cx.notify();
        }
    }

    fn notice(&self, index: usize, n: &Notification) -> Content {
        let liked = n.kind == NoticeKind::Like;
        let system = n.kind == NoticeKind::System;
        let names = n
            .actors
            .iter()
            .map(|p| p.name.as_str())
            .filter(|s| !s.is_empty())
            .take(2)
            .collect::<Vec<_>>()
            .join("、");
        let subject = match n.subject {
            NoticeSubject::Comment => "评论",
            NoticeSubject::Video => "视频",
            NoticeSubject::Dynamic => "动态",
            NoticeSubject::Unknown => "内容",
        };
        let heading = if system || names.is_empty() {
            n.title.clone()
        } else {
            match n.kind {
                NoticeKind::Like => {
                    format!("{names}{}赞了你的{subject}", if n.likes > 2 { "等人" } else { "" })
                }
                NoticeKind::Mention => format!("{names} 在{subject}中 @了你"),
                _ => format!("{names} 回复了你的评论"),
            }
        };
        let prose = |s: &str| runs(s, |t| self.notice_emotes.as_ref()?.get(t).map(|e| e.url.as_str()));
        let owner = self
            .client
            .as_ref()
            .ok()
            .and_then(Option::as_ref)
            .map(|c| c.account().name.as_str());
        let body = if system && !n.system_segments.is_empty() {
            system_runs(&n.system_segments)
        } else if liked {
            vec![]
        } else if n.kind == NoticeKind::Reply {
            prose(reply_message(&n.content, owner))
        } else {
            prose(&n.content)
        };
        let quote = if liked {
            prose(if n.content.trim().is_empty() {
                &n.title
            } else {
                &n.content
            })
        } else {
            n.quoted_reply.as_deref().map(prose).unwrap_or_default()
        };
        let target = n.target.clone().map(Command::Open);
        let mut actions = vec![];
        let action = |op| Command::Notice(n.kind, index, n.id(), op);
        if let Some(t) = &target {
            actions.push(Tool::new("打开原文", t.clone()));
        }
        if liked {
            actions.push(Tool::new(format!("点赞详情 {}", n.likes), action(NoticeCommand::Likes)));
            actions.push(
                Tool::new(
                    if n.muted {
                        "恢复通知"
                    } else {
                        "不再通知此内容"
                    },
                    action(NoticeCommand::Mute),
                )
                .enabled(n.id().is_some() && self.work.is_none()),
            );
        }
        if n.id().is_some() {
            actions.push(Tool::new("删除", action(NoticeCommand::Delete)).enabled(self.work.is_none()));
        }
        Content::Notice(
            Box::new(m::Notice {
                heading,
                avatar: n.actors.first().and_then(|p| p.avatar.clone()),
                timestamp: short_notice_time(&n.timestamp).into(),
                system,
                body,
                quote,
                cover: n.cover.clone(),
                actions,
            }),
            target,
        )
    }

    pub(super) fn notices_view(&self, page: &Notices, cx: &Context<Self>) -> Div {
        if let Some(likes) = &page.likes {
            return self.like_view(likes, cx);
        }
        ui::virtual_list("notifications-list", &page.entries.rows, cx, |view, index, cx| {
            let Screen::Notices(page) = &view.screen else {
                return None;
            };
            let row = if let Some(notice) = page.entries.items.get(index) {
                view.surface(("notification", index), view.notice(index, notice))
                    .into_any_element()
            } else {
                view.list_status(
                    &page.entries,
                    "暂无通知",
                    "加载更多通知",
                    "more-notifications",
                    Self::load_notices,
                    cx,
                )
                .into_any_element()
            };
            Some(
                div()
                    .w_full()
                    .max_w(px(NOTICE_WIDTH))
                    .mx_auto()
                    .px_3()
                    .when(index == 0, |row| row.pt_3())
                    .when(index == page.entries.items.len(), |row| row.pb_3())
                    .child(row)
                    .into_any_element(),
            )
        })
    }

    fn like_view(&self, likes: &Likes, cx: &Context<Self>) -> Div {
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(self.surface(
                "close-likes",
                Content::Tools(vec![Tool::new("返回 · 点赞详情", Command::CloseLikes)]),
            ))
            .child(self.divider())
            .child(ui::virtual_list("like-details", &likes.people.rows, cx, |view, index, cx| {
                let Screen::Notices(page) = &view.screen else {
                    return None;
                };
                let likes = page.likes.as_ref()?;
                let row = if let Some(person) = likes.people.items.get(index) {
                    let target =
                        person.uid.map(|id| Command::Url(LinkTarget::user_home(id).to_string()));
                    view.surface(
                        ("like-person", index),
                        Content::Conversation(
                            m::Conversation {
                                name: person.name.clone(),
                                avatar: person.avatar.clone(),
                                ..Default::default()
                            },
                            target,
                            vec![],
                        ),
                    )
                    .into_any_element()
                } else {
                    view.list_status(
                        &likes.people,
                        "暂无点赞详情",
                        "加载更多",
                        "more-like-details",
                        Self::load_likes,
                        cx,
                    )
                    .into_any_element()
                };
                Some(
                    div()
                        .px_3()
                        .pb_2()
                        .when(index == 0, |row| row.pt_3())
                        .child(row)
                        .into_any_element(),
                )
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::Task;
    use std::num::NonZeroU64;

    #[test]
    fn closing_like_details_keeps_the_pending_notification_page() {
        let kind = NoticeKind::Like;
        let owner = NonZeroU64::MIN;
        let notice = Notification {
            kind,
            owner,
            id: Some(1),
            likes: 2,
            muted: false,
            actors: Vec::new(),
            title: String::new(),
            content: String::new(),
            subject: NoticeSubject::Video,
            quoted_reply: None,
            cover: None,
            system_segments: Vec::new(),
            target: None,
            timestamp: String::new(),
            system_cursor: None,
        };
        let mut page = Notices { kind, entries: Paged::default(), likes: None };
        let cursor = NoticeCursor { kind, owner, id: 1, time: None };
        page.entries.complete(Ok((vec![notice.clone()], Some(cursor))), false);
        page.entries.load(false, |_| Task::ready(()));
        page.likes = Some(Likes { notice, people: Paged::default() });
        if let Some(likes) = &mut page.likes {
            likes.people.load(true, |_| Task::ready(()));
        }
        page.likes = None;
        assert!(page.entries.loading());
        page.entries.load(false, |_| unreachable!());
        assert_eq!(page.entries.next.as_ref().map(|cursor| cursor.id), Some(1));
        page.entries.complete(Ok((Vec::new(), None)), false);
        assert!(!page.entries.loading());
        assert_eq!(page.entries.items.len(), 1);
    }
}
