use app_core::{
    links::LinkTarget,
    messages::{LikeActor, LikeCursor, NoticeCursor, NoticeKind, Notification},
};
use gpui_kit::{
    Context, Div, Window,
    assets::IconName,
    component::button::{Button, ButtonVariants},
    div,
    prelude::*,
    rgb,
};

use super::{MessageEvent, MessagesView, Paged, Screen};

struct Likes {
    notice: Notification,
    people: Paged<LikeActor, LikeCursor>,
}

pub(super) struct Notices {
    pub(super) kind: NoticeKind,
    entries: Paged<Notification, NoticeCursor>,
    likes: Option<Likes>,
}

impl MessagesView {
    pub(super) fn open_notices(&mut self, kind: NoticeKind, cx: &mut Context<Self>) {
        self.change_screen(
            Screen::Notices(Notices {
                kind,
                entries: Paged::default(),
                likes: None,
            }),
            cx,
        );
        self.load_notices(true, cx);
    }

    fn load_notices(&mut self, reset: bool, cx: &mut Context<Self>) {
        let (Screen::Notices(page), Ok(client)) = (&mut self.screen, self.client.as_ref().cloned())
        else {
            return;
        };
        if !reset && self.page_request.is_some() {
            return;
        }
        let kind = page.kind;
        let cursor = page.entries.begin(reset);
        self.page_request = Some(Self::fetch(
            cx,
            client,
            move |client| {
                let page = client.notifications(kind, cursor.as_ref())?;
                let ack = if kind == NoticeKind::System && cursor.is_none() {
                    page.items
                        .first()
                        .map(|notice| client.mark_notice_read(notice))
                } else {
                    None
                };
                Ok((page, ack))
            },
            move |view, result, cx| {
                view.page_request = None;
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
        ));
        cx.notify();
    }

    fn open_likes(&mut self, notice: Notification, cx: &mut Context<Self>) {
        if let Screen::Notices(page) = &mut self.screen {
            page.likes = Some(Likes {
                notice,
                people: Paged::default(),
            });
            self.load_likes(true, cx);
        }
    }

    fn load_likes(&mut self, reset: bool, cx: &mut Context<Self>) {
        let (
            Screen::Notices(Notices {
                likes: Some(likes), ..
            }),
            Ok(client),
        ) = (&mut self.screen, self.client.as_ref().cloned())
        else {
            return;
        };
        if !reset && self.page_request.is_some() {
            return;
        }
        let cursor = likes.people.begin(reset);
        let notice = likes.notice.clone();
        self.page_request = Some(Self::fetch(
            cx,
            client,
            move |client| client.like_details(&notice, cursor.as_ref()),
            |view, result, cx| {
                view.page_request = None;
                if let Screen::Notices(Notices {
                    likes: Some(likes), ..
                }) = &mut view.screen
                {
                    likes
                        .people
                        .complete(result.map(|page| (page.items, page.next)), false);
                    cx.notify();
                }
            },
        ));
        cx.notify();
    }

    fn delete_notice(&mut self, notice: Notification, window: &mut Window, cx: &mut Context<Self>) {
        let kind = notice.kind;
        self.confirm(
            "删除这条通知？",
            "删除通知",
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

    pub(super) fn content_button(&self, url: String, label: &str, cx: &Context<Self>) -> Button {
        Button::new("message-open-link")
            .label(label.to_owned())
            .icon(IconName::ExternalLink)
            .ghost()
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(MessageEvent::Open(url.clone()))))
    }

    pub(super) fn notices_view(&self, page: &Notices, cx: &Context<Self>) -> Div {
        if let Some(likes) = &page.likes {
            return self.like_view(likes, cx);
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_4()
                    .py_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(self.title(page.kind.label()))
                    .child(
                        self.refresh_button("refresh-notices", "刷新")
                            .on_click(cx.listener(|view, _, _, cx| view.load_notices(true, cx))),
                    ),
            )
            .child(self.divider())
            .child(self.scroll_panel(
                "notifications-list",
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(
                        page.entries
                            .items
                            .iter()
                            .enumerate()
                            .map(|(index, notice)| self.notice_row(index, notice, cx)),
                    )
                    .child(self.list_status(
                        &page.entries,
                        "暂无通知",
                        "加载更多通知",
                        "more-notifications",
                        Self::load_notices,
                        cx,
                    )),
            ))
    }

    fn notice_row(
        &self,
        index: usize,
        notice: &Notification,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let names = notice.names.join("、");
        let like = notice.clone();
        let mute = notice.clone();
        let delete = notice.clone();
        div()
            .id(("notification", index))
            .flex()
            .items_start()
            .gap_3()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(rgb(self.palette.border))
            .bg(rgb(self.palette.surface))
            .child(self.avatar(notice.avatar.as_ref(), &names))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .justify_between()
                            .child(self.title(if names.is_empty() {
                                notice.kind.label().into()
                            } else {
                                names
                            }))
                            .child(self.caption(notice.timestamp.clone())),
                    )
                    .children((!notice.title.is_empty()).then(|| self.title(notice.title.clone())))
                    .children(
                        (!notice.content.is_empty()).then(|| self.caption(notice.content.clone())),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .children(
                                notice.url.as_ref().map(|url| {
                                    self.content_button(url.clone(), "打开关联内容", cx)
                                }),
                            )
                            .when(notice.kind == NoticeKind::Like, |actions| {
                                actions
                                    .child(
                                        self.header_button(
                                            "like-detail",
                                            &format!("点赞详情 {}", notice.likes),
                                            IconName::Heart,
                                        )
                                        .on_click(
                                            cx.listener(move |view, _, _, cx| {
                                                view.open_likes(like.clone(), cx)
                                            }),
                                        ),
                                    )
                                    .child(
                                        self.write_button(
                                            "mute-like",
                                            if notice.muted {
                                                "恢复通知"
                                            } else {
                                                "不再通知"
                                            },
                                        )
                                        .on_click(
                                            cx.listener(move |view, _, window, cx| {
                                                view.mute_notice(mute.clone(), window, cx)
                                            }),
                                        ),
                                    )
                            })
                            .child(self.write_button("delete-notice", "删除").ghost().on_click(
                                cx.listener(move |view, _, window, cx| {
                                    view.delete_notice(delete.clone(), window, cx)
                                }),
                            )),
                    ),
            )
    }

    fn like_view(&self, likes: &Likes, cx: &Context<Self>) -> Div {
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .child(
                        self.header_button("close-likes", "返回", IconName::ArrowLeft)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.page_request = None;
                                if let Screen::Notices(page) = &mut view.screen {
                                    page.likes = None;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(self.title("点赞详情")),
            )
            .child(self.divider())
            .child(self.scroll_panel(
                "like-details",
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(
                        likes
                            .people
                            .items
                            .iter()
                            .enumerate()
                            .map(|(index, person)| {
                                div()
                                    .id(("like-person", index))
                                    .flex()
                                    .gap_2()
                                    .items_center()
                                    .p_2()
                                    .rounded_md()
                                    .bg(rgb(self.palette.surface))
                                    .child(self.avatar(person.avatar.as_ref(), &person.name))
                                    .child(self.title(person.name.clone()).flex_1())
                                    .children(person.uid.map(|id| {
                                        self.content_button(
                                            LinkTarget::user_home(id).to_string(),
                                            "查看空间",
                                            cx,
                                        )
                                    }))
                            }),
                    )
                    .child(self.list_status(
                        &likes.people,
                        "暂无点赞详情",
                        "加载更多",
                        "more-like-details",
                        Self::load_likes,
                        cx,
                    )),
            ))
    }
}
