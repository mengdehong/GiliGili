use super::*;
use crate::kit::{
    controls::{self, ButtonVariant},
    sheet::{SheetConfig, adaptive_sheet},
};
use app_core::favorites::FolderDraft;

fn dismiss(b: Browser) -> impl Fn() + Copy {
    let close = move || {
        dismiss_keyboard();
        b.sheet.set(None);
    };
    on_back_press(move || {
        close();
        true
    });
    on_host_event("giligili.key", move |e| {
        if e.as_str() == Some("back") {
            close()
        }
    });
    close
}

pub(in crate::features::feed) fn note(b: Browser, index: usize) -> View {
    let card = b.rows.with(|r| r.items.get(index).cloned());
    let title = card.as_ref().map_or("笔记", |c| c.title.as_str());
    let summary = card
        .as_ref()
        .map(|c| c.owner.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("这条笔记没有可用的摘要。");
    adaptive_sheet(
        b.shell.ui_ctx,
        SheetConfig::new("favorite-note", title.to_owned()),
        dismiss(b),
        scroll().flex_1().child(
            text(summary.to_owned())
                .p(px(16.))
                .text_color(tokens::INK)
                .text_size(px(16.)),
        ),
    )
}

impl Directory {
    pub(in crate::features::feed) fn editor(self, b: Browser, id: Option<NonZeroU64>) -> View {
        let ctx = b.shell.ui_ctx;
        let close = dismiss(b);
        let (uid, folder) = self.data.with(|d| {
            (
                d.account,
                d.folders.iter().find(|f| Some(f.id) == id).cloned(),
            )
        });
        let fixed = folder.as_ref().is_some_and(Folder::is_default);
        let title = signal(folder.as_ref().map(|f| f.title.clone()).unwrap_or_default());
        let intro = signal(folder.as_ref().map(|f| f.intro.clone()).unwrap_or_default());
        let public = signal(folder.as_ref().is_none_or(Folder::is_public));
        let error = signal(String::new());
        let busy = signal(false);
        let folder = stored(folder);
        let enabled = move || {
            !busy.get()
                && uid.is_some()
                && !title.with(|s| s.trim().is_empty())
                && (id.is_none() || folder.with(|f| f.is_some()))
        };
        let save = move || {
            if !untracked(enabled) {
                return;
            }
            let Some(uid) = uid else { return };
            let original = folder.get();
            let draft = FolderDraft {
                title: title.get_untracked().trim().to_owned(),
                intro: intro.get_untracked(),
                cover: original.as_ref().and_then(|f| f.cover.clone()),
                public: public.get_untracked(),
            };
            busy.set(true);
            error.set(String::new());
            let client = b.shell.client.get();
            let epoch = b.shell.identity_epoch.get_untracked();
            let owner = Owner::current();
            Owner::detached().run(|| {
                spawn(async move {
                    let result = client
                        .write(move |app| {
                            catalog::engagement::save_folder(app, uid, original.as_ref(), draft)
                        })
                        .await;
                    if b.shell.identity_epoch.try_get() != Some(epoch) {
                        return;
                    }
                    match result {
                        Ok(saved) => {
                            let name = saved.title.clone();
                            let target = SubscriptionId::Folder(saved.id);
                            self.folders.cancel();
                            self.data.with(|d| {
                                if let Some(item) = d.folders.iter_mut().find(|f| f.id == saved.id)
                                {
                                    *item = saved;
                                } else {
                                    d.folders.push(saved);
                                }
                                d.default = default_folder(&d.folders).map(|f| f.id);
                            });
                            self.changed();
                            if owner.is_live() {
                                close();
                                if id.is_none() {
                                    self.open.update(|groups| groups[0] = true);
                                    self.expanded.set(false);
                                    b.go(Browse::Library(
                                        Query::Collection(Collection::new(uid, target)),
                                        name,
                                    ));
                                }
                            }
                        }
                        Err(e) if owner.is_live() => {
                            busy.set(false);
                            error.set(describe(&e));
                        }
                        Err(e) => b.notify(describe(&e)),
                    }
                });
            });
        };
        let field = move |id: &'static str,
                          placeholder: &'static str,
                          limit: u32,
                          value: Signal<String>| {
            view().w_full().flex_row().child(
                crate::kit::search::search_field(ctx, placeholder, limit, || false)
                    .test_id(id)
                    .value(value)
                    .disabled(move || fixed || busy.get())
                    .on_change(move |s: &str| value.set(s.to_owned()))
                    .return_key_type(ReturnKeyType::Done)
                    .on_submit(move |_: &str| dismiss_keyboard()),
            )
        };
        let content = view()
            .w_full()
            .p(px(16.))
            .gap(px(12.))
            .child(field("folder-title", "收藏夹名称", 20, title))
            .child(field("folder-intro", "简介", 200, intro))
            .child(
                controls::switch_row(
                    ctx,
                    None,
                    "公开收藏夹",
                    None,
                    || false,
                    move || public.get(),
                    move || !busy.get(),
                    move || public.update(|v| *v = !*v),
                )
                .test_id("folder-public"),
            )
            .child(
                text(move || error.get())
                    .text_size(px(13.))
                    .text_color(tokens::status::DANGER),
            )
            .child(
                controls::button(
                    ctx,
                    None,
                    move || {
                        if busy.get() {
                            "正在保存…"
                        } else {
                            "保存"
                        }
                    },
                    ButtonVariant::Primary,
                    || false,
                    || false,
                    enabled,
                    save,
                )
                .test_id("save-folder"),
            );
        adaptive_sheet(
            ctx,
            SheetConfig::new(
                "favorite-editor",
                if id.is_none() {
                    "新建收藏夹"
                } else {
                    "编辑收藏夹"
                },
            ),
            close,
            scroll().flex_1().child(content),
        )
    }
}
