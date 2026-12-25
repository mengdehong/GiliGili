use super::*;
use crate::picker::Choice;
use mobile_client::messages::Receipt;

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
            commands
                .iter()
                .map(|c| Choice::new(c.label(), "", false))
                .collect(),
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
                    Choice::new("取消", "", false),
                    Choice::new(command.label(), "", false),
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
                                        if let Some(Row::Item { unread, .. }) = rows.get_mut(index)
                                        {
                                            *unread = 0;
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

    pub(super) fn composer(self, split: impl Fn() -> bool + 'static) -> View {
        let ctx = self.shell.ui_ctx;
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
            .gap(px(4.))
            .child(when(
                move || !self.status.get().is_empty(),
                move || label(move || self.status.get(), 13., tokens::MUTED),
            ))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .px(px(10.))
                            .bg(tokens::BG)
                            .border_1()
                            .border_color(tokens::BORDER)
                            .rounded(px(tokens::radius::SM))
                            .child(
                                nsh_core::element::input()
                                    .test_id("message-input")
                                    .w_full()
                                    .h(px(38.))
                                    .text_color(tokens::INK)
                                    .caret_color(Hsla::from(tokens::ACCENT.rgba()))
                                    .text_size(px(14.))
                                    .placeholder("发送私信…")
                                    .placeholder_color(Hsla::from(tokens::META.rgba()))
                                    .value(move || self.draft.get())
                                    .disabled(move || self.sending.get())
                                    .on_change(move |s: &str| self.draft.set(s.into())),
                            ),
                    )
                    .child(crate::kit::controls::send_button(
                        "message-send",
                        move || !self.sending.get() && self.draft.with(|v| !v.trim().is_empty()),
                        move || self.send(),
                    )),
            )
    }
}
