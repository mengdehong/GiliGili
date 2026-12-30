use super::*;
use crate::kit::sheet::{SheetConfig, adaptive_sheet, confirmation_dialog, confirmation_key};
use crate::theme::icons;
use nsh_client::catalog::engagement;

#[derive(Clone, Copy)]
enum FolderMenuAction {
    Edit,
    Clean,
    Share,
    CopyLink,
    Delete,
    ToggleSubscribe,
}

impl Directory {
    pub(in crate::features::feed) fn sync_folders(self, uid: NonZeroU64, folders: Vec<Folder>) {
        self.data.with(|d| {
            d.account = Some(uid);
            d.default = default_folder(&folders).map(|f| f.id);
            d.folders = folders;
        });
        self.changed();
    }

    pub(in crate::features::feed) fn default_folder_id(self) -> Option<NonZeroU64> {
        self.data.with(|d| d.default)
    }

    pub(in crate::features::feed) fn folder_by_id(self, id: NonZeroU64) -> Option<Folder> {
        self.data
            .with(|d| d.folders.iter().find(|f| f.id == id).cloned())
    }

    pub(in crate::features::feed) fn is_subscribed(self, id: SubscriptionId) -> bool {
        if self.unsubscribed.with(|set| set.contains(&id)) {
            return false;
        }
        if self.resubscribed.with(|set| set.contains(&id)) {
            return true;
        }
        self.data
            .with(|d| d.subscriptions.iter().any(|e| e.row == Row::Collection(id)))
    }

    pub(in crate::features::feed) fn clean_folder(self, b: Browser, folder: NonZeroU64) {
        let Some(uid) = self.data.with(|d| d.account) else {
            return;
        };
        let client = b.shell.client.get();
        let epoch = b.shell.identity_epoch.get_untracked();
        b.shell.owner.run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| engagement::clean_folder(app, uid, folder))
                    .await;
                if b.shell.identity_epoch.try_get() != Some(epoch) {
                    return;
                }
                match result {
                    Ok(()) => {
                        self.load(b, true);
                        b.reset_grid();
                        b.fetch(Load::Refresh);
                        b.notify("已清理失效内容");
                    }
                    Err(RequestError::SignIn(_)) => b.sheet.set(Some(Sheet::Account)),
                    Err(error) => b.notify(describe(&error)),
                }
            });
        });
    }

    pub(in crate::features::feed) fn toggle_subscription(
        self,
        b: Browser,
        id: SubscriptionId,
        title: String,
    ) {
        let Some(uid) = self.data.with(|d| d.account) else {
            return;
        };
        let currently = untracked(|| self.is_subscribed(id));
        let next = !currently;
        let client = b.shell.client.get();
        let epoch = b.shell.identity_epoch.get_untracked();
        b.shell.owner.run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| engagement::set_favorite_subscription(app, uid, id, next))
                    .await;
                if b.shell.identity_epoch.try_get() != Some(epoch) {
                    return;
                }
                match result {
                    Ok(()) => {
                        if next {
                            self.unsubscribed.update(|set| {
                                set.remove(&id);
                            });
                            self.resubscribed.update(|set| {
                                set.insert(id);
                            });
                            self.data.with(|d| {
                                let row = Row::Collection(id);
                                if !d.subscriptions.iter().any(|e| e.row == row) {
                                    d.subscriptions.push(Entry {
                                        row,
                                        name: title,
                                        count: None,
                                    });
                                }
                            });
                            b.notify("已订阅");
                        } else {
                            self.resubscribed.update(|set| {
                                set.remove(&id);
                            });
                            self.unsubscribed.update(|set| {
                                set.insert(id);
                            });
                            self.data.with(|d| {
                                d.subscriptions.retain(|e| e.row != Row::Collection(id));
                            });
                            b.notify("已取消订阅");
                        }
                        self.changed();
                    }
                    Err(RequestError::SignIn(_)) => b.sheet.set(Some(Sheet::Account)),
                    Err(error) => b.notify(describe(&error)),
                }
            });
        });
    }

    pub(in crate::features::feed) fn folder_actions(self, b: Browser, id: SubscriptionId) -> View {
        let picker = Picker::for_shell(b.shell);
        let owned = match id {
            SubscriptionId::Folder(folder_id) => self.folder_by_id(folder_id),
            SubscriptionId::Season(_) => None,
        };
        let title = match &owned {
            Some(folder) => folder.title.clone(),
            None => self.data.with(|d| {
                d.subscriptions
                    .iter()
                    .find(|e| e.row == Row::Collection(id))
                    .map(|e| e.name.clone())
                    .unwrap_or_else(|| match id {
                        SubscriptionId::Folder(_) => "收藏夹".into(),
                        SubscriptionId::Season(_) => "合集".into(),
                    })
            }),
        };
        let mut actions = Vec::new();
        let mut choices = Vec::new();
        if let Some(folder) = &owned {
            actions.push(FolderMenuAction::Edit);
            choices
                .push(Choice::new("编辑收藏夹", "修改名称、简介与隐私", false).icon(icons::EDIT));
            actions.push(FolderMenuAction::Clean);
            choices.push(
                Choice::new("清理失效内容", "移除当前收藏夹中的失效视频", false).icon(icons::ERASE),
            );
            if folder.public {
                actions.push(FolderMenuAction::Share);
                choices.push(
                    Choice::new("分享收藏夹", "分享到动态或复制链接", false).icon(icons::SHARE),
                );
            }
            if b.shell.caps.clipboard {
                actions.push(FolderMenuAction::CopyLink);
                choices.push(Choice::new("复制收藏夹链接", "", false).icon(icons::LINK));
            }
            if !folder.default_folder {
                actions.push(FolderMenuAction::Delete);
                choices
                    .push(Choice::new("删除收藏夹", "永久删除此收藏夹", false).icon(icons::ERASE));
            }
        } else {
            let subscribed = untracked(|| self.is_subscribed(id));
            actions.push(FolderMenuAction::ToggleSubscribe);
            choices.push(
                Choice::new(
                    if subscribed { "取消订阅" } else { "订阅" },
                    if matches!(id, SubscriptionId::Season(_)) {
                        "合集订阅状态"
                    } else {
                        "公开收藏夹订阅状态"
                    },
                    false,
                )
                .icon(icons::SAVE),
            );
            if let SubscriptionId::Folder(_) = id {
                actions.push(FolderMenuAction::Share);
                choices.push(
                    Choice::new("分享收藏夹", "分享到动态或复制链接", false).icon(icons::SHARE),
                );
                if b.shell.caps.clipboard {
                    actions.push(FolderMenuAction::CopyLink);
                    choices.push(Choice::new("复制收藏夹链接", "", false).icon(icons::LINK));
                }
            }
        }
        picker.set(title.clone(), choices, Some(0));
        let actions = stored(actions);
        let title_stored = stored(title);
        let close = move || b.sheet.set(None);
        let choose = move |index: usize| {
            let Some(action) = actions.with(|list| list.get(index).copied()) else {
                return;
            };
            match action {
                FolderMenuAction::Edit => {
                    if let SubscriptionId::Folder(folder_id) = id {
                        b.sheet.set(Some(Sheet::FavoriteFolder(Some(folder_id))));
                    }
                }
                FolderMenuAction::Clean => {
                    if let SubscriptionId::Folder(folder_id) = id {
                        b.sheet.set(None);
                        self.clean_folder(b, folder_id);
                    }
                }
                FolderMenuAction::Share => {
                    if let SubscriptionId::Folder(folder_id) = id {
                        b.sheet.set(Some(Sheet::FavoriteShare(folder_id)));
                    }
                }
                FolderMenuAction::CopyLink => {
                    if let SubscriptionId::Folder(folder_id) = id {
                        b.sheet.set(None);
                        b.copy(library::folder_link(folder_id));
                    }
                }
                FolderMenuAction::Delete => {
                    if let SubscriptionId::Folder(folder_id) = id {
                        b.sheet.set(Some(Sheet::FavoriteDeleteConfirm(folder_id)));
                    }
                }
                FolderMenuAction::ToggleSubscribe => {
                    b.sheet.set(None);
                    self.toggle_subscription(b, id, title_stored.get());
                }
            }
        };
        on_back_press(move || {
            close();
            true
        });
        crate::host::on_event(crate::host::KEY, move |e| {
            if let Some(key) = e.as_str() {
                picker.key(key, close, choose);
            }
        });
        picker
            .view(close, choose)
            .test_id("favorite-folder-actions-sheet")
    }

    pub(in crate::features::feed) fn share_sheet(self, b: Browser, folder: NonZeroU64) -> View {
        let ctx = b.shell.ui_ctx;
        let close = move || {
            dismiss_keyboard();
            b.sheet.set(None);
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
        let uid = self.data.with(|d| d.account);
        let folder_name = self
            .folder_by_id(folder)
            .map(|f| f.title)
            .unwrap_or_else(|| "收藏夹".into());
        let link = library::folder_link(folder);
        let draft = signal(format!("分享收藏夹「{folder_name}」"));
        let busy = signal(false);
        let error = signal(String::new());
        let submit = move || {
            if busy.get_untracked() {
                return;
            }
            let Some(uid) = uid else {
                b.sheet.set(Some(Sheet::Account));
                return;
            };
            let text_value = draft.get_untracked();
            busy.set(true);
            error.set(String::new());
            let client = b.shell.client.get();
            let epoch = b.shell.identity_epoch.get_untracked();
            let owner = Owner::current();
            Owner::detached().run(|| {
                spawn(async move {
                    let result = client
                        .write(move |app| engagement::share_folder(app, uid, folder, &text_value))
                        .await;
                    if b.shell.identity_epoch.try_get() != Some(epoch) {
                        return;
                    }
                    match result {
                        Ok(()) => {
                            if owner.is_live() {
                                close();
                            }
                            b.notify("已分享到动态");
                        }
                        Err(RequestError::SignIn(_)) => {
                            if owner.is_live() {
                                b.sheet.set(Some(Sheet::Account));
                            }
                        }
                        Err(err) if owner.is_live() => {
                            busy.set(false);
                            error.set(describe(&err));
                        }
                        Err(err) => b.notify(describe(&err)),
                    }
                });
            });
        };
        let copy_link = link.clone();
        let body = view()
            .w_full()
            .p(px(16.))
            .gap(px(12.))
            .child(
                text(link)
                    .text_size(px(13.))
                    .text_color(tokens::MUTED)
                    .number_of_lines(2),
            )
            .child(
                view().w_full().flex_row().child(
                    crate::kit::search::search_field(ctx, "说点什么…", 500, || false)
                        .test_id("favorite-share-input")
                        .value(draft)
                        .disabled(move || busy.get())
                        .on_change(move |value: &str| draft.set(value.to_owned()))
                        .return_key_type(ReturnKeyType::Done)
                        .on_submit(move |_: &str| dismiss_keyboard()),
                ),
            )
            .child(when(
                move || !error.with(String::is_empty),
                move || {
                    text(move || error.get())
                        .test_id("favorite-share-error")
                        .text_size(px(13.))
                        .text_color(tokens::status::DANGER)
                },
            ))
            .child(
                view()
                    .flex_row()
                    .gap(px(10.))
                    .child(when(
                        move || b.shell.caps.clipboard,
                        move || {
                            let link_to_copy = copy_link.clone();
                            crate::kit::controls::button(
                                ctx,
                                None,
                                "复制链接",
                                crate::kit::controls::ButtonVariant::Outlined,
                                || false,
                                || false,
                                move || !busy.get(),
                                move || {
                                    b.shell.note_touch_input();
                                    close();
                                    b.copy(link_to_copy.clone());
                                },
                            )
                            .test_id("favorite-share-copy")
                        },
                    ))
                    .child(
                        crate::kit::controls::button(
                            ctx,
                            None,
                            move || {
                                if busy.get() {
                                    "正在分享…"
                                } else {
                                    "分享到动态"
                                }
                            },
                            crate::kit::controls::ButtonVariant::Primary,
                            || false,
                            || false,
                            move || !busy.get() && uid.is_some(),
                            move || {
                                b.shell.note_touch_input();
                                submit();
                            },
                        )
                        .test_id("favorite-share-submit"),
                    ),
            );
        adaptive_sheet(
            ctx,
            SheetConfig::new("favorite-share-sheet", format!("分享「{folder_name}」")),
            close,
            scroll().flex_1().child(body),
        )
    }

    pub(in crate::features::feed) fn delete_confirm(self, b: Browser, folder: NonZeroU64) -> View {
        let confirm_action = signal(false);
        let busy = signal(false);
        let uid = self.data.with(|d| d.account);
        let folder_name = self
            .folder_by_id(folder)
            .map(|f| f.title)
            .unwrap_or_else(|| "此收藏夹".into());
        let respond = move |yes: bool| {
            if busy.get_untracked() {
                return;
            }
            if !yes {
                b.sheet.set(None);
                return;
            }
            let Some(uid) = uid else {
                b.sheet.set(Some(Sheet::Account));
                return;
            };
            busy.set(true);
            let client = b.shell.client.get();
            let epoch = b.shell.identity_epoch.get_untracked();
            let owner = Owner::current();
            Owner::detached().run(|| {
                spawn(async move {
                    let result = client
                        .write(move |app| engagement::delete_folder(app, uid, folder))
                        .await;
                    if b.shell.identity_epoch.try_get() != Some(epoch) {
                        return;
                    }
                    if owner.is_live() {
                        b.sheet.set(None);
                    }
                    match result {
                        Ok(()) => {
                            let fallback = self.data.with(|d| {
                                d.folders.retain(|f| f.id != folder);
                                d.default = default_folder(&d.folders).map(|f| f.id);
                                d.default.and_then(|id| {
                                    d.folders
                                        .iter()
                                        .find(|f| f.id == id)
                                        .map(|f| (f.id, f.title.clone()))
                                })
                            });
                            self.changed();
                            b.notify("已删除收藏夹");
                            let viewing_deleted = b.route.with_untracked(|route| match route {
                                Browse::Library(Query::Collection(c), _) => {
                                    c.id == SubscriptionId::Folder(folder)
                                }
                                Browse::Library(
                                    Query::Favorites {
                                        folder: Some(key), ..
                                    },
                                    _,
                                ) => key.id == folder,
                                _ => false,
                            });
                            if viewing_deleted {
                                if b.shell.policy_untracked().is_tablet() {
                                    if let Some((default_id, default_title)) = fallback {
                                        b.go(Browse::Library(
                                            Query::Collection(Collection::new(
                                                uid,
                                                SubscriptionId::Folder(default_id),
                                            )),
                                            default_title,
                                        ));
                                    } else {
                                        b.go(section(2));
                                    }
                                } else {
                                    b.go(section(2));
                                }
                            }
                        }
                        Err(RequestError::SignIn(_)) => b.sheet.set(Some(Sheet::Account)),
                        Err(error) => b.notify(describe(&error)),
                    }
                });
            });
        };
        on_back_press(move || {
            respond(false);
            true
        });
        crate::host::on_event(crate::host::KEY, move |e| {
            if let Some(key) = e.as_str() {
                confirmation_key(key, confirm_action, respond);
            }
        });
        confirmation_dialog(
            b.shell,
            format!("删除收藏夹「{folder_name}」？"),
            Some("将永久删除此收藏夹及其收藏关系。此操作无法撤销。".into()),
            "删除",
            true,
            confirm_action,
            move || !busy.get(),
            respond,
        )
    }
}
