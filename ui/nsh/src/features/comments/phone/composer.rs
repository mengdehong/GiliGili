use super::*;
use crate::kit::{
    controls::{ButtonVariant, button, pill_button},
    sheet::{SheetConfig, adaptive_sheet, confirmation_dialog},
};
use app_core::{
    accounts::Identity,
    comments::{EmoteChoice, EmotePanel, Picture, Pin},
    dynamics::Person,
};
use mobile_client::replies::{
    COMMENT_REPORT_REASONS, Change, Edit, MAX_COMMENT_PICTURES, comment_report_needs_detail,
    emote_packages, search_mentions, upload_picture_bytes,
};
use nsh_core::{
    element::input,
    file_dialog::FileFilter,
    picker::{FilePickRequest, PickedStatus},
};
use std::{collections::BTreeMap, num::NonZeroU64, rc::Rc, sync::Arc};
use ui_nsh_widgets::{
    UserCard,
    composer::{self, Attachment, Composer, Event, Tools},
    rich_text::emote as emote_icon,
};

#[derive(Clone, PartialEq, Eq)]
struct Target {
    root: NonZeroU64,
    id: NonZeroU64,
    author: String,
    excerpt: String,
}

pub(super) fn reply_excerpt(row: &Comment) -> String {
    let message = comment_label(row).trim();
    if message.is_empty() && !row.pictures.is_empty() {
        return "[图片]".into();
    }
    message
        .chars()
        .take(100)
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect()
}

#[derive(Clone)]
pub(in crate::features::comments) enum CommentModal {
    Delete {
        id: NonZeroU64,
        root: Option<NonZeroU64>,
        preview: String,
    },
    Report {
        id: NonZeroU64,
        author_name: String,
    },
}

#[derive(Clone, Copy)]
pub(in crate::features::comments) struct Draft {
    #[cfg(test)]
    pub(in crate::features::comments) field: composer::Draft,
    #[cfg(not(test))]
    field: composer::Draft,
    target: Signal<Option<Target>>,
    #[cfg(test)]
    pub(in crate::features::comments) pictures: Signal<Vec<Picture>>,
    #[cfg(not(test))]
    pictures: Signal<Vec<Picture>>,
    attachments: Signal<Vec<Attachment>>,
    #[cfg(test)]
    pub(in crate::features::comments) mentions: Signal<BTreeMap<String, NonZeroU64>>,
    #[cfg(not(test))]
    mentions: Signal<BTreeMap<String, NonZeroU64>>,
    uploading: Signal<bool>,
    emotes_open: Signal<bool>,
    #[cfg(test)]
    pub(in crate::features::comments) mentions_open: Signal<bool>,
    #[cfg(not(test))]
    mentions_open: Signal<bool>,
    emote_tab: Signal<usize>,
    mention_query: Signal<String>,
    #[cfg(test)]
    pub(in crate::features::comments) mention_results: Signal<Vec<Person>>,
    #[cfg(not(test))]
    mention_results: Signal<Vec<Person>>,
    mention_loading: Signal<bool>,
    mention_error: Signal<String>,
    mention_task: Task,
    version: Stored<u64>,
}

impl Draft {
    fn new() -> Self {
        Self {
            field: composer::Draft::new(),
            target: signal(None),
            pictures: signal_with(Vec::new(), SignalEquals::Never),
            attachments: signal_with(Vec::new(), SignalEquals::Never),
            mentions: signal_with(BTreeMap::new(), SignalEquals::Never),
            uploading: signal(false),
            emotes_open: signal(false),
            mentions_open: signal(false),
            emote_tab: signal(0),
            mention_query: signal(String::new()),
            mention_results: signal_with(Vec::new(), SignalEquals::Never),
            mention_loading: signal(false),
            mention_error: signal(String::new()),
            mention_task: Task::new(),
            version: stored(0),
        }
    }

    pub(in crate::features::comments) fn sync_attachments(self) {
        let thumbs = self.pictures.with_untracked(|pics| {
            pics.iter()
                .map(|pic| Attachment {
                    thumb: prose::thumbnail(&pic.url, 128).unwrap_or_else(|| pic.url.clone()),
                })
                .collect()
        });
        self.attachments.set(thumbs);
    }

    pub(in crate::features::comments) fn clear(self) {
        self.field.clear();
        self.target.set(None);
        self.pictures.set(Vec::new());
        self.attachments.set(Vec::new());
        self.mentions.set(BTreeMap::new());
        self.uploading.set(false);
        self.emotes_open.set(false);
        self.mentions_open.set(false);
        self.mention_query.set(String::new());
        self.mention_results.set(Vec::new());
        self.mention_loading.set(false);
        self.mention_error.set(String::new());
        self.mention_task.cancel();
        self.version.replace(self.version.get().wrapping_add(1));
    }
}

#[derive(Clone, Copy)]
pub(in crate::features::comments) struct Controls {
    owner: Owner,
    pub(in crate::features::comments) panel: Stored<ElementRef>,
    pub(in crate::features::comments) busy: Signal<bool>,
    pub(in crate::features::comments) message: Signal<String>,
    visibility: Task,
    #[cfg(test)]
    pub(in crate::features::comments) main: Draft,
    #[cfg(not(test))]
    main: Draft,
    pub(in crate::features::comments) sheet: Draft,
    #[cfg(test)]
    pub(in crate::features::comments) emotes: Signal<Option<Result<Arc<EmotePanel>, String>>>,
    #[cfg(not(test))]
    emotes: Signal<Option<Result<Arc<EmotePanel>, String>>>,
    emotes_loading: Signal<bool>,
    emotes_task: Task,
    pub(in crate::features::comments) modal: Signal<Option<CommentModal>>,
    report_reason: Signal<Option<u32>>,
    report_detail: Signal<String>,
    report_error: Signal<String>,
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
            emotes: signal_with(None, SignalEquals::Never),
            emotes_loading: signal(false),
            emotes_task: Task::new(),
            modal: signal_with(None, SignalEquals::Never),
            report_reason: signal(None),
            report_detail: signal(String::new()),
            report_error: signal(String::new()),
        }
    }

    fn dismiss_feedback(self) {
        self.visibility.cancel();
        self.message.set(String::new());
    }

    pub(in crate::features::comments) fn clear(self) {
        self.dismiss_feedback();
        self.main.clear();
        self.sheet.clear();
        self.busy.set(false);
        self.emotes.set(None);
        self.emotes_loading.set(false);
        self.emotes_task.cancel();
        self.close_modal();
    }

    pub(in crate::features::comments) fn close_modal(self) {
        self.modal.set(None);
        self.report_reason.set(None);
        self.report_detail.set(String::new());
        self.report_error.set(String::new());
    }

    fn draft(self, sheet: bool) -> Draft {
        if sheet { self.sheet } else { self.main }
    }

    pub(super) fn replying_to(self, sheet: bool, id: NonZeroU64) -> bool {
        self.draft(sheet)
            .target
            .with(|t| t.as_ref().is_some_and(|t| t.id == id))
    }

    pub(in crate::features::comments) fn back(self, sheet: bool) -> bool {
        if self.modal.with_untracked(Option::is_some) {
            self.close_modal();
            return true;
        }
        let draft = self.draft(sheet);
        if draft.emotes_open.get_untracked() || draft.mentions_open.get_untracked() {
            draft.emotes_open.set(false);
            draft.mentions_open.set(false);
            return true;
        }
        if draft.field.focused.get_untracked() {
            draft.field.input.blur();
            draft.field.focused.set(false);
            keyboard_height().0 > 0.
        } else {
            false
        }
    }
}

impl Discussion {
    pub(in crate::features::comments) fn can_write(self, login: impl Fn()) -> Option<Identity> {
        if self.phone.busy.get_untracked()
            || !self
                .epoch
                .matches(self.shell.identity_epoch.get_untracked())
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

    pub(in crate::features::comments) fn open_delete_modal(
        self,
        id: NonZeroU64,
        root: Option<NonZeroU64>,
        message: &str,
        login: impl Fn(),
    ) {
        if self.can_write(login).is_none() {
            return;
        }
        let trimmed = message.trim();
        let preview = trimmed
            .lines()
            .next()
            .map(|line| {
                let short: String = line.chars().take(64).collect();
                if short.len() < trimmed.len() {
                    format!("{short}…")
                } else {
                    short
                }
            })
            .unwrap_or_default();
        self.phone
            .modal
            .set(Some(CommentModal::Delete { id, root, preview }));
    }

    pub(in crate::features::comments) fn open_report_modal(
        self,
        id: NonZeroU64,
        author_name: String,
        login: impl Fn(),
    ) {
        if self.can_write(login).is_none() {
            return;
        }
        self.phone.report_reason.set(None);
        self.phone.report_detail.set(String::new());
        self.phone.report_error.set(String::new());
        self.phone
            .modal
            .set(Some(CommentModal::Report { id, author_name }));
    }

    pub(in crate::features::comments) fn reply(
        self,
        root: Option<NonZeroU64>,
        row: &Comment,
        login: impl Fn(),
    ) {
        if self.can_write(login).is_none() {
            return;
        }
        let draft = self.phone.draft(root.is_some());
        let id = row.id;
        draft.target.set(Some(Target {
            root: root.unwrap_or(id),
            id,
            author: row.author.name.clone(),
            excerpt: reply_excerpt(row),
        }));
        if root.is_none() && self.in_replies() {
            self.close_replies();
            self.phone.owner.run(move || {
                spawn(async move {
                    next_frame().await;
                    if !self.in_replies()
                        && draft
                            .target
                            .with_untracked(|target| target.as_ref().is_some_and(|t| t.id == id))
                    {
                        draft.field.input.focus();
                    }
                });
            });
        } else {
            draft.field.input.focus();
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
        let epoch = self.epoch.current();
        let client = self.shell.client.get();
        self.phone.busy.set(true);
        self.phone.dismiss_feedback();
        let (record_sent, check) = self
            .shell
            .preferences
            .with_untracked(|p| (p.comments.record_sent, p.interactions.check_visibility));
        let version = draft.map(|d| (d, d.version.get()));
        let is_report = matches!(edit, Edit::Report { .. });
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
                        let message = match error {
                            RequestError::PermissionDenied => "没有操作权限".into(),
                            RequestError::SignIn(_) => "登录已失效，请重新登录".into(),
                            RequestError::Unavailable(ref msg) if !msg.trim().is_empty() => {
                                msg.clone()
                            }
                            RequestError::Unavailable(_) => "操作未完成，请刷新评论后重试".into(),
                            _ => describe(&error),
                        };
                        if is_report && self.phone.modal.with_untracked(Option::is_some) {
                            self.phone.report_error.set(message);
                        } else {
                            self.phone.message.set(message);
                        }
                    }
                }
            });
        });
    }

    fn load_emotes(self) {
        if self.phone.emotes_loading.get_untracked() {
            return;
        }
        let epoch = self.epoch.current();
        self.phone.emotes_loading.set(true);
        self.shell.load(
            self.phone.emotes_task,
            Priority::Interactive,
            emote_packages,
            move |result| {
                if epoch != self.shell.identity_epoch.get_untracked() {
                    return;
                }
                self.phone.emotes_loading.set(false);
                self.phone
                    .emotes
                    .set(Some(result.map_err(|error| describe(&error))));
            },
        );
    }

    fn load_mentions(self, draft: Draft, login: impl Fn() + Copy + 'static) {
        let Some(reader) = self.can_write(login) else {
            return;
        };
        let epoch = self.epoch.current();
        let keyword = draft.mention_query.get_untracked();
        draft.mention_loading.set(true);
        draft.mention_error.set(String::new());
        self.shell.load(
            draft.mention_task,
            Priority::Interactive,
            move |app| {
                search_mentions(
                    app,
                    reader,
                    (!keyword.trim().is_empty()).then_some(keyword.as_str()),
                )
            },
            move |result| {
                if epoch != self.shell.identity_epoch.get_untracked() {
                    return;
                }
                draft.mention_loading.set(false);
                match result {
                    Ok(people) => {
                        draft.mention_results.set(people);
                        draft.mention_error.set(String::new());
                    }
                    Err(error) => {
                        draft.mention_error.set(describe(&error));
                    }
                }
            },
        );
    }

    fn pick_images(self, draft: Draft, login: impl Fn() + Copy + 'static) {
        if draft.uploading.get_untracked() || self.phone.busy.get_untracked() {
            return;
        }
        let Some(reader) = self.can_write(login) else {
            return;
        };
        let current = draft.pictures.with_untracked(Vec::len);
        let remaining = MAX_COMMENT_PICTURES.saturating_sub(current);
        if remaining == 0 {
            self.phone
                .message
                .set(format!("评论最多添加 {MAX_COMMENT_PICTURES} 张图片"));
            return;
        }
        draft.uploading.set(true);
        self.phone.dismiss_feedback();
        let epoch = self.epoch.current();
        let version = draft.version.get();
        let client = self.shell.client.get();
        Owner::detached().run(|| {
            spawn(async move {
                let request = FilePickRequest::new(true, remaining as u32)
                    .max_size(20 * 1024 * 1024)
                    .filter(FileFilter::new(
                        "图片",
                        ["png", "jpg", "jpeg", "gif", "webp"],
                    ));
                let files = pick_files(request).await;
                if !self.phone.owner.is_live()
                    || self.shell.identity_epoch.get_untracked() != epoch
                    || draft.version.get() != version
                {
                    return;
                }
                for file in files {
                    if draft.pictures.with_untracked(Vec::len) >= MAX_COMMENT_PICTURES {
                        break;
                    }
                    if file.status != PickedStatus::Read {
                        self.phone
                            .message
                            .set("单张图片大小不能超过 20 MiB。".into());
                        continue;
                    }
                    let bytes = file.data.bytes().to_vec();
                    let uploaded = client
                        .write(move |app| upload_picture_bytes(app, reader, &bytes))
                        .await;
                    if !self.phone.owner.is_live()
                        || self.shell.identity_epoch.get_untracked() != epoch
                        || draft.version.get() != version
                    {
                        return;
                    }
                    match uploaded {
                        Ok(picture) => {
                            draft.pictures.update(|list| {
                                if list.len() < MAX_COMMENT_PICTURES {
                                    list.push(picture);
                                }
                            });
                            draft.sync_attachments();
                        }
                        Err(error) => {
                            self.phone.message.set(describe(&error));
                            break;
                        }
                    }
                }
                draft.uploading.set(false);
            });
        });
    }

    pub(in crate::features::comments) fn check_visibility_manual(self, anchor: CommentAnchor) {
        let Some(topic) = self.bound.get_untracked() else {
            return;
        };
        let Some(reader) = topic.expected() else {
            return;
        };
        let epoch = self.epoch.current();
        let client = self.shell.client.get();
        self.phone.message.set("正在检查游客可见性…".into());
        self.phone.visibility.start(async move {
            let result = client
                .read(Priority::Interactive, move |app| {
                    topic.guest_visible(app, reader, anchor)
                })
                .await;
            if self.shell.identity_epoch.get_untracked() == epoch {
                self.phone.message.set(match result {
                    Ok(true) => "游客可见".into(),
                    Ok(false) => "游客暂时看不到这条评论".into(),
                    Err(_) => "暂时无法确认游客可见性".into(),
                });
            }
        });
    }

    fn check_visibility(self, topic: Topic, reader: Identity, anchor: CommentAnchor) {
        let epoch = self.epoch.current();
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

    pub(in crate::features::comments) fn changed(self, change: &Change) {
        match change {
            Change::Posted { row, root } => {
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
            Change::Pinned { pinned, .. } => {
                self.phone.message.set(
                    if *pinned {
                        "已置顶评论"
                    } else {
                        "已取消置顶"
                    }
                    .into(),
                );
            }
            Change::Deleted { .. } => {
                self.phone.close_modal();
                self.phone.message.set("已删除评论".into());
            }
            Change::Reported { .. } => {
                self.phone.close_modal();
                self.phone.message.set("举报已提交".into());
                return;
            }
            Change::Vote { .. } => {}
        }
        let mut close_thread = false;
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
                    usize::from(self.located.get_untracked() == Some(true) && !rows.is_empty())
                        + rows.iter().take_while(|r| r.pin.is_some()).count();
                rows.insert(index.min(rows.len()), Arc::new((**row).clone()));
                rows.truncate(1000);
                self.phone.panel.get().scroll_to_offset(px(0.), false);
            }
            Change::Pinned { id, pinned } => {
                for row in rows.iter_mut() {
                    if row.id == *id || (*pinned && row.pin == Some(Pin::Owner)) {
                        change.apply(Arc::make_mut(row));
                    }
                }
                if *pinned && let Some(pos) = rows.iter().position(|r| r.id == *id) {
                    let item = rows.remove(pos);
                    let dest =
                        usize::from(self.located.get_untracked() == Some(true) && !rows.is_empty());
                    rows.insert(dest.min(rows.len()), item);
                }
            }
            Change::Deleted { id, root } => {
                if root.is_none() || *root == Some(*id) {
                    if let Some(pos) = rows.iter().position(|r| r.id == *id) {
                        let removed = rows.remove(pos).reply_count.saturating_add(1);
                        self.total
                            .update(|total| *total = total.map(|n| n.saturating_sub(removed)));
                    } else {
                        self.total
                            .update(|total| *total = total.map(|n| n.saturating_sub(1)));
                    }
                    if self
                        .replying
                        .with_untracked(|r| r.as_ref().is_some_and(|c| c.id == *id))
                    {
                        close_thread = true;
                    }
                } else if let Some(root_id) = root {
                    if let Some(row) = rows.iter_mut().find(|r| r.id == *root_id) {
                        change.apply(Arc::make_mut(row));
                    }
                    self.total
                        .update(|total| *total = total.map(|n| n.saturating_sub(1)));
                }
            }
            Change::Posted { row: None, .. } | Change::Reported { .. } => {}
        });
        if close_thread {
            self.close_replies();
        } else if let Some(panel) = self.thread.get_untracked() {
            panel.apply(change);
        }
    }

    pub(in crate::features) fn focus_editor(self, sheet: bool) {
        self.phone.draft(sheet).field.input.focus();
    }

    fn emote_panel(self, draft: Draft) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .test_id("comment-emote-panel")
            .w_full()
            .rounded(px(8.))
            .bg(tokens::SURFACE)
            .border_1()
            .border_color(tokens::BORDER)
            .p(px(8.))
            .gap(px(6.))
            .child(dynamic(move || {
                if self.phone.emotes_loading.get() {
                    return text("正在加载表情…")
                        .text_size(px(12.))
                        .text_color(MUTED)
                        .py(px(8.))
                        .into_element();
                }
                match self.phone.emotes.get() {
                    None => text("正在准备表情…")
                        .text_size(px(12.))
                        .text_color(MUTED)
                        .into_element(),
                    Some(Err(err)) => view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .child(text(err).text_size(px(12.)).text_color(MUTED).flex_1())
                        .child(button(
                            ctx,
                            None,
                            "重试",
                            ButtonVariant::Outlined,
                            || false,
                            || false,
                            || true,
                            move || self.load_emotes(),
                        ))
                        .into_element(),
                    Some(Ok(panel)) if panel.packages.is_empty() => text("暂无可用表情")
                        .text_size(px(12.))
                        .text_color(MUTED)
                        .into_element(),
                    Some(Ok(panel)) => {
                        let selected = draft
                            .emote_tab
                            .get()
                            .min(panel.packages.len().saturating_sub(1));
                        let items = panel.packages[selected].items.clone();
                        view()
                            .w_full()
                            .gap(px(6.))
                            .child(scroll().horizontal().w_full().child(
                                view().flex_row().gap(px(4.)).children(
                                    panel.packages.iter().enumerate().map(|(i, pkg)| {
                                        pill_button(
                                            ctx,
                                            None,
                                            pkg.name.clone(),
                                            || false,
                                            move || draft.emote_tab.get() == i,
                                            move || draft.emote_tab.set(i),
                                        )
                                        .test_id(&format!("comment-emote-tab-{i}"))
                                    }),
                                ),
                            ))
                            .child(scroll().w_full().max_h(px(156.)).child(
                                view().flex_row().flex_wrap().gap(px(4.)).children(
                                    items.into_iter().take(64).enumerate().map(|(i, choice)| {
                                        let (token, label_text, image_url) = match choice {
                                            EmoteChoice::Image(emote) => {
                                                let thumb = mobile_client::catalog::image_source(
                                                    &emote.url,
                                                );
                                                (emote.token, emote.label, thumb)
                                            }
                                            EmoteChoice::Text(text_emote) => {
                                                (text_emote.clone(), text_emote, None)
                                            }
                                        };
                                        let insert = token.clone();
                                        let btn = view()
                                            .test_id(&format!("comment-emote-item-{i}"))
                                            .role(AccessibilityRole::Button)
                                            .label(label_text.clone())
                                            .min_w(px(if image_url.is_some() { 36. } else { 54. }))
                                            .h(px(34.))
                                            .px(px(5.))
                                            .rounded(px(6.))
                                            .items_center()
                                            .justify_center()
                                            .hover(|s| s.bg(tokens::HOVER))
                                            .on_press(move || {
                                                draft.field.text.update(|s| {
                                                    if s.chars().count() + insert.chars().count()
                                                        <= composer::LIMIT
                                                    {
                                                        s.push_str(&insert);
                                                    }
                                                });
                                                self.phone.dismiss_feedback();
                                            });
                                        match image_url {
                                            Some(url) => {
                                                btn.child(emote_icon(url, label_text, 26.))
                                            }
                                            None => btn.child(
                                                text(label_text)
                                                    .text_size(px(13.))
                                                    .text_color(tokens::INK)
                                                    .number_of_lines(1),
                                            ),
                                        }
                                    }),
                                ),
                            ))
                            .into_element()
                    }
                }
            }))
    }

    fn mention_panel(self, draft: Draft, login: impl Fn() + Copy + 'static) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .test_id("comment-mention-panel")
            .w_full()
            .rounded(px(8.))
            .bg(tokens::SURFACE)
            .border_1()
            .border_color(tokens::BORDER)
            .p(px(8.))
            .gap(px(6.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        input()
                            .test_id("comment-mention-query")
                            .flex_1()
                            .h(px(34.))
                            .px(px(8.))
                            .rounded(px(6.))
                            .bg(tokens::CHROME)
                            .border_1()
                            .border_color(tokens::BORDER)
                            .text_color(tokens::INK)
                            .text_size(px(13.))
                            .placeholder("搜索要 @ 的用户")
                            .placeholder_color(Hsla::from(MUTED.rgba()))
                            .value(move || draft.mention_query.get())
                            .on_change(move |value: &str| {
                                draft.mention_query.set(value.to_owned());
                            })
                            .on_submit(move |_: &str| self.load_mentions(draft, login)),
                    )
                    .child(
                        button(
                            ctx,
                            None,
                            "搜索",
                            ButtonVariant::Outlined,
                            || false,
                            || false,
                            move || !draft.mention_loading.get(),
                            move || self.load_mentions(draft, login),
                        )
                        .test_id("comment-mention-search"),
                    ),
            )
            .child(dynamic(move || {
                if draft.mention_loading.get() {
                    return text("正在查找用户…")
                        .text_size(px(12.))
                        .text_color(MUTED)
                        .py(px(6.))
                        .into_element();
                }
                let err = draft.mention_error.get();
                if !err.is_empty() {
                    return text(err)
                        .text_size(px(12.))
                        .text_color(MUTED)
                        .into_element();
                }
                let people = draft.mention_results.get();
                if people.is_empty() {
                    return text("没有匹配的用户")
                        .text_size(px(12.))
                        .text_color(MUTED)
                        .into_element();
                }
                scroll()
                    .w_full()
                    .max_h(px(150.))
                    .child(view().w_full().gap(px(4.)).children(
                        people.into_iter().take(20).enumerate().map(|(i, person)| {
                            let uid = person.id;
                            let name = person.name.clone();
                            let insert_name = name.clone();
                            UserCard::new(26., 13., 11.)
                                .identity(
                                    UserCard::avatar(person.avatar, 26.),
                                    name.clone(),
                                    None::<Text>,
                                    None,
                                    None::<View>,
                                )
                                .test_id(&format!("comment-mention-item-{i}"))
                                .w_full()
                                .p(px(6.))
                                .rounded(px(6.))
                                .hover(|s| s.bg(tokens::HOVER))
                                .label(format!("提及 @{name}"))
                                .on_press(move || {
                                    let token = format!("@{insert_name} ");
                                    draft.field.text.update(|s| {
                                        if s.chars().count() + token.chars().count()
                                            <= composer::LIMIT
                                        {
                                            s.push_str(&token);
                                        }
                                    });
                                    draft.mentions.update(|map| {
                                        map.insert(insert_name.clone(), uid);
                                    });
                                    draft.mentions_open.set(false);
                                    self.phone.dismiss_feedback();
                                })
                        }),
                    ))
                    .into_element()
            }))
    }

    pub(in crate::features::comments) fn modal_layer(
        self,
        login: impl Fn() + Copy + 'static,
    ) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        dynamic(move || {
            let modal = self.phone.modal.get()?;
            let dismiss = move || self.phone.close_modal();
            let content = match modal {
                CommentModal::Delete { id, root, preview } => {
                    let message = if preview.is_empty() {
                        "删除后评论将无法恢复。".to_owned()
                    } else {
                        format!("确定删除「{preview}」？删除后无法恢复。")
                    };
                    let confirm_focus = signal(false);
                    confirmation_dialog(
                        self.shell,
                        "删除这条评论？",
                        Some(message.into()),
                        "删除",
                        true,
                        confirm_focus,
                        move || !self.phone.busy.get(),
                        move |confirmed| {
                            self.phone.close_modal();
                            if confirmed {
                                self.write(Edit::Delete { id, root }, None, login);
                            }
                        },
                    )
                    .test_id("comment-delete-dialog")
                }
                CommentModal::Report { id, author_name } => {
                    let submit = move || {
                        let Some(reason) = self.phone.report_reason.get_untracked() else {
                            self.phone.report_error.set("请选择举报原因。".into());
                            return;
                        };
                        let detail = self.phone.report_detail.get_untracked();
                        if comment_report_needs_detail(reason) && detail.trim().is_empty() {
                            self.phone.report_error.set("请填写举报说明。".into());
                            return;
                        }
                        self.phone.report_error.set(String::new());
                        self.write(Edit::Report { id, reason, detail }, None, login);
                    };
                    let body = scroll()
                        .flex_1()
                        .min_h_0()
                        .px(px(tokens::space::MD))
                        .pb(px(tokens::space::LG))
                        .child(
                            view()
                                .w_full()
                                .gap(px(tokens::space::MD))
                                .child(
                                    text(format!("举报 @{author_name} 的评论"))
                                        .text_size(px(13.))
                                        .text_color(MUTED),
                                )
                                .child(view().flex_row().flex_wrap().gap(px(6.)).children(
                                    COMMENT_REPORT_REASONS.iter().map(|&(code, caption)| {
                                        pill_button(
                                            ctx,
                                            None,
                                            caption,
                                            || false,
                                            move || self.phone.report_reason.get() == Some(code),
                                            move || {
                                                self.phone.report_reason.set(Some(code));
                                                self.phone.report_error.set(String::new());
                                            },
                                        )
                                        .test_id(&format!("comment-report-reason-{code}"))
                                    }),
                                ))
                                .child(
                                    input()
                                        .test_id("comment-report-detail")
                                        .w_full()
                                        .multiline(true)
                                        .min_h(px(72.))
                                        .max_h(px(140.))
                                        .p(px(10.))
                                        .rounded(px(8.))
                                        .bg(tokens::CHROME)
                                        .border_1()
                                        .border_color(tokens::BORDER)
                                        .text_color(tokens::INK)
                                        .text_size(px(14.))
                                        .max_length(500)
                                        .placeholder(move || {
                                            if self
                                                .phone
                                                .report_reason
                                                .get()
                                                .is_some_and(comment_report_needs_detail)
                                            {
                                                "请填写举报说明（必填）"
                                            } else {
                                                "补充说明（选填）"
                                            }
                                        })
                                        .placeholder_color(Hsla::from(MUTED.rgba()))
                                        .disabled(move || self.phone.busy.get())
                                        .value(move || self.phone.report_detail.get())
                                        .on_change(move |value: &str| {
                                            self.phone.report_detail.set(value.to_owned());
                                            self.phone.report_error.set(String::new());
                                        }),
                                )
                                .child(when(
                                    move || self.phone.report_error.with(|s| !s.is_empty()),
                                    move || {
                                        text(move || self.phone.report_error.get())
                                            .text_size(px(13.))
                                            .text_color(ACCENT)
                                    },
                                ))
                                .child(
                                    view()
                                        .flex_row()
                                        .justify_end()
                                        .gap(px(8.))
                                        .child(button(
                                            ctx,
                                            None,
                                            "取消",
                                            ButtonVariant::Outlined,
                                            || false,
                                            || false,
                                            move || !self.phone.busy.get(),
                                            dismiss,
                                        ))
                                        .child(
                                            button(
                                                ctx,
                                                None,
                                                move || {
                                                    if self.phone.busy.get() {
                                                        "提交中…"
                                                    } else {
                                                        "提交举报"
                                                    }
                                                },
                                                ButtonVariant::Primary,
                                                || false,
                                                || false,
                                                move || {
                                                    !self.phone.busy.get()
                                                        && self.phone.report_reason.get().is_some()
                                                },
                                                submit,
                                            )
                                            .test_id("comment-report-submit"),
                                        ),
                                ),
                        );
                    adaptive_sheet(
                        ctx,
                        SheetConfig::new("comment-report-sheet", "举报评论"),
                        dismiss,
                        body,
                    )
                }
            };
            Some(
                view().absolute().child(
                    overlay().on_cancel(dismiss).child(
                        view()
                            .w(move || window().width)
                            .h(move || window().height)
                            .child(content),
                    ),
                ),
            )
        })
    }

    pub(in crate::features::comments) fn composer(
        self,
        root: Option<NonZeroU64>,
        login: impl Fn() + Copy + 'static,
    ) -> View {
        self.composer_inner(root, stored(Rc::new(login)))
    }

    fn composer_inner(self, root: Option<NonZeroU64>, login: Stored<Rc<dyn Fn()>>) -> View {
        let login = move || login.get()();
        let draft = self.phone.draft(root.is_some());
        let send = move |s: &str| {
            let pictures = draft.pictures.get_untracked();
            if s.trim().is_empty() && pictures.is_empty() {
                return;
            }
            let reply_to = composer::reply_address(
                draft
                    .target
                    .with_untracked(|t| t.as_ref().map(|t| (t.root, t.id))),
                root,
            );
            let mentions = draft.mentions.get_untracked();
            self.write(
                Edit::Post {
                    message: s.to_owned(),
                    reply_to,
                    pictures,
                    mentions,
                },
                Some(draft),
                login,
            );
        };
        let busy = self.phone.busy;
        let feedback = self.phone.message;
        let mut field = Composer::new(draft.field, move || {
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
                "写一条评论…".to_owned()
            }
        });
        field.reply = root.is_some();
        field.multiline = !self.shell.tv;
        field.font = if self.shell.tv { 17. } else { 14. };
        if !self.shell.tv {
            field.excerpt = Some(computed(move || {
                draft
                    .target
                    .with(|t| t.as_ref().map(|t| t.excerpt.clone()).unwrap_or_default())
            }));
            let panel = dynamic(move || {
                if draft.emotes_open.get() {
                    Some(self.emote_panel(draft))
                } else if draft.mentions_open.get() {
                    Some(self.mention_panel(draft, login))
                } else {
                    None
                }
            })
            .into_element();
            field.tools = Some(Tools {
                attachments: draft.attachments,
                max_attachments: MAX_COMMENT_PICTURES,
                uploading: draft.uploading,
                emotes_open: draft.emotes_open,
                mentions_open: draft.mentions_open,
                on_emotes: Rc::new(move || {
                    let opening = !draft.emotes_open.get_untracked();
                    draft.mentions_open.set(false);
                    draft.emotes_open.set(opening);
                    if opening && self.phone.emotes.with_untracked(Option::is_none) {
                        self.load_emotes();
                    }
                }),
                on_pick_images: Rc::new(move || {
                    draft.emotes_open.set(false);
                    draft.mentions_open.set(false);
                    self.pick_images(draft, login);
                }),
                on_remove_image: Rc::new(move |index| {
                    draft.pictures.update(|items| {
                        if index < items.len() {
                            items.remove(index);
                        }
                    });
                    draft.sync_attachments();
                }),
                on_mentions: Rc::new(move || {
                    let opening = !draft.mentions_open.get_untracked();
                    if opening && self.can_write(login).is_none() {
                        return;
                    }
                    draft.emotes_open.set(false);
                    draft.mentions_open.set(opening);
                    if opening && draft.mention_results.with_untracked(Vec::is_empty) {
                        self.load_mentions(draft, login);
                    }
                }),
                panel: Some(panel),
            });
        }
        view()
            .flex_none()
            .bg(BG)
            .border_t(move || px(1. / pixel_ratio().max(1.)))
            .border_t_color(tokens::hairline)
            .px(px(12.))
            .py(px(9.))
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
            .child(field.render(
                move || draft.target.with(|t| t.as_ref().map(|t| t.author.clone())),
                move || busy.get(),
                move |event| match event {
                    Event::CancelReply => draft.target.set(None),
                    Event::Change => self.phone.dismiss_feedback(),
                    Event::Submit(text) => send(&text),
                },
            ))
    }
}
