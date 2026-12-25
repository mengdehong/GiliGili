use super::*;
use app_core::accounts::Identity;
use mobile_client::replies::Change;
use std::num::NonZeroU64;

type Target = (NonZeroU64, NonZeroU64, String);

#[derive(Clone, Copy)]
pub(in crate::features::comments) struct Draft {
    input: ElementRef,
    text: Signal<String>,
    target: Signal<Option<Target>>,
    focused: Signal<bool>,
    version: Stored<u64>,
}

impl Draft {
    fn new() -> Self {
        Self {
            input: element_ref(),
            text: signal(String::new()),
            target: signal(None),
            focused: signal(false),
            version: stored(0),
        }
    }
    pub(in crate::features::comments) fn clear(self) {
        if self.focused.get_untracked() {
            self.input.blur();
        }
        self.focused.set(false);
        self.target.set(None);
        self.text.set(String::new());
        self.version.replace(self.version.get().wrapping_add(1));
    }
}

#[derive(Clone, Copy)]
pub(in crate::features::comments) struct Controls {
    owner: Owner,
    pub(in crate::features::comments) panel: Stored<ElementRef>,
    pub(in crate::features::comments) busy: Signal<bool>,
    message: Signal<String>,
    visibility: Task,
    main: Draft,
    pub(in crate::features::comments) sheet: Draft,
}

impl Controls {
    pub(in crate::features::comments) fn new() -> Self {
        Self {
            owner: Owner::current(),
            panel: stored(element_ref()),
            busy: signal(false),
            message: signal(String::new()),
            visibility: Task::new(),
            main: Draft::new(),
            sheet: Draft::new(),
        }
    }
    fn dismiss_feedback(self) {
        self.visibility.cancel();
        self.message.set(String::new());
    }

    pub(in crate::features::comments) fn clear(self) {
        self.dismiss_feedback();
        self.main.clear();
        self.busy.set(false);
    }
    fn draft(self, sheet: bool) -> Draft {
        if sheet { self.sheet } else { self.main }
    }
    pub(in crate::features::comments) fn back(self, sheet: bool) -> bool {
        let draft = self.draft(sheet);
        if draft.focused.get_untracked() {
            draft.input.blur();
            draft.focused.set(false);
            keyboard_height().0 > 0.
        } else {
            false
        }
    }
}

impl Discussion {
    fn can_write(self, login: impl Fn()) -> Option<Identity> {
        if self.phone.busy.get_untracked()
            || self.epoch.get() != self.shell.identity_epoch.get_untracked()
        {
            return None;
        }
        match self.bound.get_untracked().and_then(Topic::expected) {
            Some(reader @ Identity::Saved(_)) => Some(reader),
            Some(Identity::Guest) => {
                login();
                None
            }
            None => {
                self.phone.message.set("请先加载评论".into());
                None
            }
        }
    }
    pub(in crate::features::comments) fn reply(
        self,
        root: Option<NonZeroU64>,
        id: NonZeroU64,
        author: String,
        login: impl Fn(),
    ) {
        if self.can_write(login).is_none() {
            return;
        }
        let draft = self.phone.draft(root.is_some());
        draft.target.set(Some((root.unwrap_or(id), id, author)));
        if root.is_none() && self.in_replies() {
            self.close_replies();
            self.phone.owner.run(move || {
                spawn(async move {
                    next_frame().await;
                    if !self.in_replies()
                        && draft
                            .target
                            .with_untracked(|target| target.as_ref().is_some_and(|t| t.1 == id))
                    {
                        draft.input.focus();
                    }
                });
            });
        } else {
            draft.input.focus();
        }
    }
    pub(in crate::features::comments) fn write(
        self,
        edit: Edit,
        draft: Option<Draft>,
        login: impl Fn() + Copy + 'static,
    ) {
        let Some(topic) = self.topic else { return };
        let Some(reader) = self.can_write(login) else {
            return;
        };
        let epoch = self.epoch.get();
        let client = self.shell.client.get();
        self.phone.busy.set(true);
        self.phone.dismiss_feedback();
        let (record_sent, check) = self
            .shell
            .preferences
            .with_untracked(|p| (p.comments.record_sent, p.interactions.check_visibility));
        let version = draft.map(|d| (d, d.version.get()));
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| topic.write(app, reader, edit, record_sent))
                    .await;
                if !self.phone.owner.is_live() || self.shell.identity_epoch.get_untracked() != epoch
                {
                    return;
                }
                self.phone.busy.set(false);
                match result {
                    Ok(change) => {
                        if let Some((draft, generation)) = version
                            && draft.version.get() == generation
                        {
                            draft.clear();
                        }
                        self.changed(&change);
                        if check && let Some(anchor) = change.posted() {
                            self.check_visibility(topic, reader, anchor);
                        }
                    }
                    Err(error) => {
                        log::warn!("comment interaction: {}", error.diagnostic());
                        self.phone.message.set(match error {
                            RequestError::PermissionDenied => "没有操作权限".into(),
                            RequestError::SignIn(_) => "登录已失效，请重新登录".into(),
                            RequestError::Unavailable(_) => "操作未完成，请刷新评论后重试".into(),
                            _ => describe(&error),
                        });
                    }
                }
            });
        });
    }
    fn check_visibility(self, topic: Topic, reader: Identity, anchor: CommentAnchor) {
        let epoch = self.epoch.get();
        let client = self.shell.client.get();
        let current = move || {
            self.shell.identity_epoch.get_untracked() == epoch
                && self
                    .shell
                    .preferences
                    .with_untracked(|p| p.interactions.check_visibility)
        };
        if !current() {
            return;
        }
        self.phone.message.set("已发送，稍后检查游客可见性…".into());
        self.phone.visibility.start(async move {
            timer(app_core::comments::VisibilityCheck::DELAY).await;
            if !current() {
                return;
            }
            let result = client
                .read(Priority::Background, move |app| {
                    topic.guest_visible(app, reader, anchor)
                })
                .await;
            if current() {
                self.phone.message.set(match result {
                    Ok(true) => "已发送，游客可见".into(),
                    Ok(false) => "已发送，游客暂时看不到这条评论".into(),
                    Err(_) => "已发送，暂时无法确认游客可见性".into(),
                });
            }
        });
    }

    pub(super) fn changed(self, change: &Change) {
        if let Change::Posted { row, root } = change {
            let Some(row) = row else {
                self.phone.message.set("已提交，稍后刷新查看".into());
                return;
            };
            self.sent.update(|sent| {
                sent.record(CommentAnchor {
                    id: row.id,
                    root: *root,
                })
            });
            self.total
                .update(|total| *total = total.map(|n| n.saturating_add(1)));
            self.phone.message.set(
                if root.is_some() {
                    "回复成功"
                } else {
                    "评论成功"
                }
                .into(),
            );
        }
        self.rows.update(|rows| match change {
            Change::Vote { id, .. } | Change::Posted { root: Some(id), .. } => {
                if let Some(row) = rows.iter_mut().find(|r| r.id == *id) {
                    change.apply(Arc::make_mut(row));
                }
            }
            Change::Posted {
                root: None,
                row: Some(row),
            } => {
                rows.retain(|r| r.id != row.id);
                let index =
                    usize::from(self.located.get_untracked() == Some(true) && !rows.is_empty());
                rows.insert(index, Arc::new((**row).clone()));
                rows.truncate(1000);
                self.phone.panel.get().scroll_to_offset(px(0.), false);
            }
            _ => {}
        });
        if let Some(panel) = self.thread.get_untracked() {
            panel.apply(change);
        }
    }
    pub(in crate::features) fn focus_editor(self, sheet: bool) {
        self.phone.draft(sheet).input.focus();
    }
    pub(in crate::features::comments) fn composer(
        self,
        root: Option<NonZeroU64>,
        login: impl Fn() + Copy + 'static,
    ) -> View {
        let draft = self.phone.draft(root.is_some());
        let send = move |s: &str| {
            if s.trim().is_empty() {
                return;
            }
            let reply_to = draft
                .target
                .get_untracked()
                .map(|(root, id, _)| (root, id))
                .or_else(|| root.map(|id| (id, id)));
            self.write(
                Edit::Post {
                    message: s.to_owned(),
                    reply_to,
                },
                Some(draft),
                login,
            );
        };
        let busy = self.phone.busy;
        let feedback = self.phone.message;
        let ready = move || !busy.get() && draft.text.with(|s| !s.trim().is_empty());
        view()
            .flex_none()
            .bg(BG)
            .border_t(move || px(1. / pixel_ratio().max(1.)))
            .border_t_color(tokens::hairline)
            .px(px(12.))
            .pt(px(9.))
            .pb(move || {
                let ctx = self.shell.policy();
                px(9.
                    + if ctx.is_tablet() {
                        ctx.safe_area.bottom.min(20.)
                    } else {
                        0.
                    })
            })
            .gap(px(4.))
            .child(when(
                move || feedback.with(|s| !s.is_empty()),
                move || {
                    view()
                        .flex_row()
                        .items_center()
                        .on_press(move || self.phone.dismiss_feedback())
                        .child(label(move || feedback.get(), 13., MUTED).flex_1())
                        .child(icon(CLOSE, 16., || MUTED.rgba()))
                },
            ))
            .child(when(
                move || draft.target.with(Option::is_some),
                move || {
                    view()
                        .flex_row()
                        .items_center()
                        .on_press(move || draft.target.set(None))
                        .child(
                            label(
                                move || {
                                    draft.target.with(|target| {
                                        target
                                            .as_ref()
                                            .map(|(_, _, name)| format!("回复 @{name}"))
                                            .unwrap_or_default()
                                    })
                                },
                                13.,
                                MUTED,
                            )
                            .flex_1(),
                        )
                        .child(icon(CLOSE, 16., || MUTED.rgba()))
                },
            ))
            .child(
                nsh_core::element::input()
                    .element_ref(&draft.input)
                    .test_id(if root.is_some() {
                        "reply-input"
                    } else {
                        "comment-input"
                    })
                    .w_full()
                    .multiline(!self.shell.tv)
                    .min_h(px(38.))
                    .max_h(px(100.))
                    .py(px(8.))
                    .px(px(11.))
                    .rounded(px(8.))
                    .border(move || px(1. / pixel_ratio().max(1.)))
                    .border_color(move || {
                        if draft.focused.get() {
                            ACCENT.rgba()
                        } else {
                            tokens::hairline_strong()
                        }
                    })
                    .bg(tokens::CHROME)
                    .text_color(PRIMARY)
                    .text_size(px(if self.shell.tv { 17. } else { 14. }))
                    .max_length(1000)
                    .placeholder(move || {
                        if matches!(
                            self.bound.get().and_then(Topic::expected),
                            Some(Identity::Guest)
                        ) {
                            "登录后发表评论".to_owned()
                        } else if draft.target.with(Option::is_some) {
                            "输入回复…".to_owned()
                        } else if root.is_some() {
                            self.replying.with(|row| {
                                row.as_ref().map_or_else(
                                    || "回复评论…".to_owned(),
                                    |r| format!("回复 @{}…", r.author.name),
                                )
                            })
                        } else {
                            "发一条友善的评论…".to_owned()
                        }
                    })
                    .placeholder_color(Hsla::from(MUTED.rgba()))
                    .return_key_type(ReturnKeyType::Send)
                    .disabled(move || busy.get())
                    .value(move || draft.text.get())
                    .on_focus(move || draft.focused.set(true))
                    .on_blur(move || draft.focused.set(false))
                    .on_change(move |s: &str| {
                        draft.text.set(s.to_owned());
                        self.phone.dismiss_feedback();
                    })
                    .on_submit(send),
            )
            .child(when(
                move || {
                    draft.focused.get()
                        || draft.text.with(|s| !s.is_empty())
                        || draft.target.with(Option::is_some)
                },
                move || {
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(12.))
                        .pt(px(2.))
                        .child(view().flex_1())
                        .child(label(
                            move || draft.text.with(|s| format!("{}/1000", s.chars().count())),
                            12.,
                            MUTED,
                        ))
                        .child(crate::kit::controls::send_button(
                            if root.is_some() {
                                "reply-send"
                            } else {
                                "comment-send"
                            },
                            ready,
                            move || send(&draft.text.get_untracked()),
                        ))
                },
            ))
    }
}
