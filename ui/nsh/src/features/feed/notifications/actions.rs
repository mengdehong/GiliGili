use super::*;
use crate::{
    kit::{
        controls::{self, ButtonVariant},
        search::search_field,
        sheet::{SheetConfig, adaptive_sheet},
    },
    picker::Choice,
};
use app_core::messages::{ConversationId, Message, ReportReason};
use nsh_client::messages::Receipt;
use nsh_core::{
    element::ImageSrc,
    picker::{FilePickRequest, PickedStatus},
};

#[derive(Clone)]
pub(super) struct ReportTarget {
    pub(super) id: ConversationId,
    pub(super) title: String,
    pub(super) message: Option<Message>,
}

fn command_choice(command: &Command) -> Choice {
    use crate::theme::icons::*;
    let icon = match command {
        Command::Read(_) => DONE,
        Command::Pin(_, true) => MOVE_UP,
        Command::Pin(_, false) => MOVE_DOWN,
        Command::Mute(_, true) => MUTE,
        Command::Mute(_, false) => BELL,
        Command::Remove(_) | Command::Local(..) | Command::DeleteNotice(_) => ERASE,
        Command::Recall(_) => UNDO,
        Command::ReportMessage(_) | Command::ReportConversation(..) => FLAG,
        Command::MuteLike(n) => {
            if n.muted {
                BELL
            } else {
                MUTE
            }
        }
        Command::Link(_) => LINK,
    };
    Choice::new(command.label(), "", false).icon(icon)
}

impl Panel {
    pub(super) fn dismiss_menu(self) {
        self.menu.set(false);
        self.commands.with(Vec::clear);
        self.confirming.replace(false);
    }

    pub(super) fn show_menu(self, commands: Vec<Command>) {
        if commands.is_empty() || self.sending.get_untracked() {
            return;
        }
        dismiss_keyboard();
        self.detail_menu.replace(self.parent.is_some());
        self.picker.set(
            "消息操作",
            commands.iter().map(command_choice).collect(),
            None,
        );
        self.commands.replace(commands);
        self.confirming.replace(false);
        self.menu.set(true);
    }

    pub(super) fn choose(self, i: usize) {
        let confirming = self.confirming.get();
        if confirming && i != 1 {
            self.dismiss_menu();
            return;
        }
        let Some(command) = self
            .commands
            .with(|commands| commands.get(if confirming { 0 } else { i }).cloned())
        else {
            return;
        };
        if !confirming && command.confirm() {
            self.picker.set(
                format!("确定要{}吗？", command.label()),
                vec![
                    Choice::new("取消", "", false).icon(crate::theme::icons::CLOSE),
                    command_choice(&command),
                ],
                Some(0),
            );
            self.commands.replace(vec![command]);
            self.confirming.replace(true);
            return;
        }
        self.dismiss_menu();
        if let Command::Link(action) = command {
            self.open(Action::Target(action.target));
            return;
        }
        match command {
            Command::ReportMessage(message) => {
                self.report_target.set(Some(ReportTarget {
                    id: message.conversation,
                    title: "举报私信消息".into(),
                    message: Some(*message),
                }));
                return;
            }
            Command::ReportConversation(id, name) => {
                self.report_target.set(Some(ReportTarget {
                    id,
                    title: format!("举报 {name}"),
                    message: None,
                }));
                return;
            }
            _ => {}
        }
        let Some(owner) = self.owner.get_untracked() else {
            return;
        };
        if self.sending.get_untracked() {
            return;
        }
        self.sending.set(true);
        let epoch = self.shell.identity_epoch.get_untracked();
        let page = self.page.get_untracked();
        let removed = match &command {
            Command::Remove(id) => Some(*id),
            _ => None,
        };
        let client = self.shell.client.get();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client.write(move |app| command.run(app, owner)).await;
                if self.shell.identity_epoch.try_get() != Some(epoch)
                    || self.sending.try_get().is_none()
                {
                    return;
                }
                self.sending.set(false);
                if let Err(error) = result {
                    self.browser.get().notify(describe(&error));
                } else if self.page.get_untracked() == page {
                    if matches!(self.selected.get_untracked(),Some(MessagePage::Chat(id,_)) if Some(id)==removed){self.selected.set(None);}
                    self.refresh();
                } else {
                    self.badges.refresh(self.shell);
                }
            })
        });
    }

    pub(super) fn acknowledge(self, receipt: Receipt) {
        let revision = self.revision.get_untracked();

        let epoch = self.shell.identity_epoch.get_untracked();
        let client = self.shell.client.get();
        spawn(async move {
            next_frame().await;
            if self.revision.try_get() != Some(revision)
                || self.shell.identity_epoch.try_get() != Some(epoch)
                || lifecycle() != Lifecycle::Active
                || self.account.get_untracked()
            {
                return;
            }
            Owner::detached().run(|| {
                spawn(async move {
                    match client.write(move |app| receipt.acknowledge(app)).await {
                        Ok(()) if self.shell.identity_epoch.try_get() == Some(epoch) => {
                            if let Some(root) = self.parent
                                && self.revision.try_get() == Some(revision)
                            {
                                let root = root.get();
                                if let Some(index) = root.selected_index.get_untracked() {
                                    root.rows.update(|rows| {
                                        if let Some(Row::Item(item)) = rows.get_mut(index) {
                                            item.unread = 0;
                                        }
                                    });
                                }
                            }
                            self.badges.refresh(self.shell)
                        }
                        Err(e) => log::warn!("message read receipt: {}", e.diagnostic()),
                        _ => {}
                    }
                })
            });
        });
    }

    pub(super) fn send(self) {
        let (MessagePage::Chat(id, _), Some(owner)) =
            (self.page.get_untracked(), self.owner.get_untracked())
        else {
            return;
        };
        let text = self.draft.get_untracked();
        if self.sending.get_untracked() || text.trim().is_empty() {
            return;
        }
        let epoch = self.shell.identity_epoch.get_untracked();
        let client = self.shell.client.get();
        self.sending.set(true);
        self.status.set(String::new());
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| messages::send(app, owner, id, text))
                    .await;
                if self.shell.identity_epoch.try_get() != Some(epoch)
                    || self.sending.try_get().is_none()
                {
                    return;
                }
                self.sending.set(false);
                if !matches!(self.page.get_untracked(),MessagePage::Chat(current,_) if id==current)
                {
                    return;
                }
                match result {
                    Ok(()) => {
                        self.draft.set(String::new());
                        self.refresh();
                    }
                    Err(error) => self.status.set(describe(&error)),
                }
            })
        });
    }

    pub(super) fn pick_image(self) {
        let (MessagePage::Chat(id, _), Some(owner)) =
            (self.page.get_untracked(), self.owner.get_untracked())
        else {
            return;
        };
        if self.sending.get_untracked() {
            return;
        }
        self.emote_open.set(false);
        let epoch = self.shell.identity_epoch.get_untracked();
        let client = self.shell.client.get();
        self.sending.set(true);
        self.status.set("正在选择图片…".into());
        Owner::detached().run(|| {
            spawn(async move {
                let request = FilePickRequest::default()
                    .max_size(messages::MAX_IMAGE_BYTES as u64)
                    .filter(FileFilter::new(
                        "图片",
                        ["png", "jpg", "jpeg", "gif", "webp"],
                    ));
                let picked = pick_files(request).await.into_iter().next();
                if self.shell.identity_epoch.try_get() != Some(epoch)
                    || self.sending.try_get().is_none()
                {
                    return;
                }
                let Some(file) = picked else {
                    self.sending.set(false);
                    self.status.set(String::new());
                    return;
                };
                if file.status != PickedStatus::Read {
                    self.sending.set(false);
                    self.status.set("单张图片大小不能超过 20 MiB。".into());
                    return;
                }
                self.status.set("正在发送图片…".into());
                let bytes = file.data.bytes().to_vec();
                let result = client
                    .write(move |app| messages::send_image_bytes(app, owner, id, &bytes))
                    .await;
                if self.shell.identity_epoch.try_get() != Some(epoch)
                    || self.sending.try_get().is_none()
                {
                    return;
                }
                self.sending.set(false);
                if !matches!(self.page.get_untracked(), MessagePage::Chat(current, _) if id == current)
                {
                    return;
                }
                match result {
                    Ok(()) => {
                        self.status.set(String::new());
                        self.refresh();
                    }
                    Err(error) => self.status.set(describe(&error)),
                }
            })
        });
    }

    pub(super) fn load_chat_emotes(self, force: bool) {
        let Some(owner) = self.owner.get_untracked() else {
            return;
        };
        if !force
            && self
                .chat_emotes
                .with_untracked(|state| matches!(state, Some(Ok(_))))
        {
            return;
        }
        self.chat_emotes.set(None);
        let epoch = self.shell.identity_epoch.get_untracked();
        self.shell.load(
            self.chat_emote_request,
            Priority::Interactive,
            move |app| messages::emote_list(app, owner),
            move |result| {
                if epoch != self.shell.identity_epoch.get_untracked() {
                    return;
                }
                match result {
                    Ok(list) => self.chat_emotes.set(Some(Ok(Rc::new(list)))),
                    Err(err) => self.chat_emotes.set(Some(Err(describe(&err)))),
                }
            },
        );
    }

    pub(super) fn toggle_emotes(self) {
        let next = !self.emote_open.get_untracked();
        if next {
            dismiss_keyboard();
            self.load_chat_emotes(false);
        }
        self.emote_open.set(next);
    }

    pub(super) fn report_sheet(self, target: ReportTarget) -> View {
        let ctx = self.shell.ui_ctx;
        let selected_reason = signal(ReportReason::Spam);
        let description = signal(String::new());
        let busy = signal(false);
        let error = signal(String::new());
        let close = move || {
            if busy.get_untracked() {
                return;
            }
            dismiss_keyboard();
            self.report_target.set(None);
        };
        on_back_press(move || {
            close();
            true
        });
        crate::host::on_event(crate::host::KEY, move |e| {
            if e.as_str() == Some("back") {
                close();
            }
        });
        let submit = move || {
            let Some(owner) = self.owner.get_untracked() else {
                error.set("请先登录主账号。".into());
                return;
            };
            if busy.get_untracked() {
                return;
            }
            let reason = selected_reason.get_untracked();
            let detail = description.get_untracked();
            let id = target.id;
            let message = target.message.clone();
            busy.set(true);
            error.set(String::new());
            let client = self.shell.client.get();
            let epoch = self.shell.identity_epoch.get_untracked();
            let scope = Owner::current();
            Owner::detached().run(|| {
                spawn(async move {
                    let result = client
                        .write(move |app| {
                            messages::report(app, owner, id, message, reason, &detail)
                        })
                        .await;
                    if self.shell.identity_epoch.try_get() != Some(epoch) {
                        return;
                    }
                    if scope.is_live() {
                        busy.set(false);
                    }
                    match result {
                        Ok(()) => {
                            dismiss_keyboard();
                            self.report_target.set(None);
                            self.browser.get().notify("举报已提交");
                        }
                        Err(err) if scope.is_live() => error.set(describe(&err)),
                        Err(err) => self.browser.get().notify(describe(&err)),
                    }
                });
            });
        };

        let body = view()
            .w_full()
            .p(px(16.))
            .gap(px(12.))
            .child(label("选择举报原因", 13., tokens::INK))
            .child(
                view().w_full().flex_row().flex_wrap().gap(px(6.)).children(
                    ReportReason::ALL
                        .into_iter()
                        .enumerate()
                        .map(|(index, reason)| {
                            controls::pill_button(
                                ctx,
                                None,
                                reason.label(),
                                || false,
                                move || selected_reason.get() == reason,
                                move || {
                                    error.set(String::new());
                                    selected_reason.set(reason);
                                },
                            )
                            .test_id(&format!("message-report-reason-{index}"))
                        }),
                ),
            )
            .child(label("补充说明（选填）", 13., tokens::INK))
            .child(
                search_field(
                    ctx,
                    "输入补充说明（最多 200 字）",
                    messages::MAX_REPORT_DESCRIPTION_CHARS as u32,
                    || false,
                )
                .test_id("message-report-description")
                .value(description)
                .disabled(busy)
                .on_change(move |s: &str| {
                    description.set(s.to_owned());
                    error.set(String::new());
                }),
            )
            .child(when(
                move || !error.with(String::is_empty),
                move || {
                    text(move || error.get())
                        .test_id("message-report-error")
                        .text_size(px(13.))
                        .text_color(tokens::status::DANGER)
                },
            ))
            .child(
                view()
                    .flex_row()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        controls::pill_button(ctx, None, "取消", || false, || false, close)
                            .test_id("message-report-cancel"),
                    )
                    .child(
                        controls::button(
                            ctx,
                            None,
                            "提交举报",
                            ButtonVariant::Destructive,
                            || false,
                            || false,
                            move || !busy.get(),
                            submit,
                        )
                        .test_id("message-report-submit"),
                    ),
            );

        adaptive_sheet(
            ctx,
            SheetConfig::new("message-report-sheet", target.title),
            close,
            scroll().flex_1().child(body),
        )
    }

    pub(super) fn composer(self, split: impl Fn() -> bool + 'static) -> View {
        let ctx = self.shell.ui_ctx;
        let emote_panel = when(self.emote_open, move || {
            view()
                .test_id("message-emote-picker")
                .w_full()
                .max_h(px(164.))
                .pb(px(6.))
                .border_b_1()
                .border_color(tokens::hairline)
                .child(dynamic(move || match self.chat_emotes.get() {
                    None => view().py(px(10.)).items_center().child(label(
                        "正在加载表情…",
                        12.,
                        tokens::MUTED,
                    )),
                    Some(Err(msg)) => view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .py(px(8.))
                        .child(label(msg, 12., tokens::status::DANGER))
                        .child(controls::pill_button(
                            ctx,
                            None,
                            "重试",
                            || false,
                            || false,
                            move || self.load_chat_emotes(true),
                        )),
                    Some(Ok(emotes)) if emotes.is_empty() => view()
                        .py(px(10.))
                        .items_center()
                        .child(label("暂无可用表情", 12., tokens::MUTED)),
                    Some(Ok(emotes)) => view().w_full().child(scroll().max_h(px(156.)).child(
                        view().w_full().flex_row().flex_wrap().gap(px(6.)).children(
                            emotes.iter().enumerate().map(|(index, emote)| {
                                let token = emote.token.clone();
                                let url = nsh_client::rich::emote_source(&emote.url);
                                let label_text = emote.label.clone();
                                view()
                                    .test_id(&format!("message-emote-{index}"))
                                    .size(px(38.))
                                    .rounded(px(tokens::radius::SM))
                                    .hover(|s| s.bg(tokens::HOVER))
                                    .items_center()
                                    .justify_center()
                                    .role(AccessibilityRole::Button)
                                    .label(label_text.clone())
                                    .on_press(move || {
                                        self.draft.update(|text| text.push_str(&token));
                                    })
                                    .child(if let Some(url) = url {
                                        image(ImageSrc::from(url))
                                            .size(px(30.))
                                            .object_fit(ResizeMode::Contain)
                                            .into_element()
                                    } else {
                                        text(label_text)
                                            .text_size(px(11.))
                                            .text_color(tokens::INK)
                                            .number_of_lines(1)
                                            .into_element()
                                    })
                            }),
                        ),
                    )),
                }))
        });
        view()
            .flex_none()
            .border_t_1()
            .border_color(tokens::BORDER)
            .bg(tokens::SURFACE)
            .px(px(10.))
            .pt(px(10.))
            .pb(move || {
                let bottom = ctx.get().safe_area.bottom;
                let extra = if split() && bottom > 0. {
                    (bottom + tokens::space::XL - bottom.max(keyboard_height().0)).max(0.)
                } else {
                    0.
                };
                px(10. + extra)
            })
            .gap(px(6.))
            .child(emote_panel)
            .child(when(
                move || !self.status.get().is_empty(),
                move || label(move || self.status.get(), 13., tokens::MUTED),
            ))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        controls::sized_icon_button(
                            ctx,
                            MEDIA_IMAGE,
                            "发送图片",
                            34.,
                            || false,
                            || false,
                            move || {
                                self.shell.note_touch_input();
                                self.pick_image();
                            },
                        )
                        .test_id("message-pick-image")
                        .disabled(move || self.sending.get()),
                    )
                    .child(
                        controls::sized_icon_button(
                            ctx,
                            EMOJI,
                            "选择表情",
                            34.,
                            || false,
                            move || self.emote_open.get(),
                            move || {
                                self.shell.note_touch_input();
                                self.toggle_emotes();
                            },
                        )
                        .test_id("message-toggle-emotes")
                        .disabled(move || self.sending.get()),
                    )
                    .child(view().flex_1().min_w_0().child(workspace::composer(
                        self.draft,
                        self.sending,
                        move || {
                            self.emote_open.set(false);
                            self.send();
                        },
                    ))),
            )
    }
}
