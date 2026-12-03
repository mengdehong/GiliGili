use std::{collections::BTreeSet, fs, io::Write, num::NonZeroU64};

use app_core::{accounts::Purpose, links::SpaceLink};
use gpui_kit::{
    ClipboardItem, Context, Div, Entity, PathPromptOptions, Subscription, Task, Window,
    base::input::{InputEvent, InputState},
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
    },
    div,
    prelude::*,
    rgb,
};
use tempfile::NamedTempFile;

use crate::{
    LocalHistory, MainView,
    account_view::{self, AccountChanges},
    relations_view::{RelationsEvent, RelationsView},
    ui::Palette,
};

enum Tab {
    Local,
    Platform { revision: u64, list: PlatformList },
}

enum PlatformList {
    SignIn,
    Failed(String),
    Users(Entity<RelationsView>, Subscription),
}

pub(crate) struct Blacklist {
    tab: Tab,
    input: Entity<InputState>,
    notice: Option<String>,
    dialog: Option<Task<()>>,
    _input_events: Subscription,
}

impl Blacklist {
    pub fn new(window: &mut Window, cx: &mut Context<MainView>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("UID，多个用逗号分隔"));
        let input_events = cx.subscribe_in(&input, window, |view, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.import_blacklist_input(window, cx);
            }
        });
        Self {
            tab: Tab::Local,
            input,
            notice: None,
            dialog: None,
            _input_events: input_events,
        }
    }
}

impl MainView {
    pub(crate) fn refresh_blacklist_account(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Tab::Platform { revision, .. } = self.blacklist.tab
            && revision != AccountChanges::revision(cx, Purpose::Main)
        {
            self.show_platform_blacklist(window, cx);
        }
    }

    fn show_platform_blacklist(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let list = match crate::application(cx).space_client() {
            Err(error) => PlatformList::Failed(error.to_string()),
            Ok(client) => match client.uid() {
                None => PlatformList::SignIn,
                Some(uid) => {
                    let palette = self.palette(window);
                    let view = cx.new(|cx| {
                        let mut relations = RelationsView::for_blacklist(uid, window, cx);
                        relations.set_palette(palette, cx);
                        relations
                    });
                    let events = cx.subscribe_in(&view, window, |view, _, event, window, cx| {
                        let RelationsEvent::OpenSpace(uid) = *event;
                        view.open_space(SpaceLink::home(uid), window, cx);
                    });
                    PlatformList::Users(view, events)
                }
            },
        };
        self.blacklist.tab = Tab::Platform {
            revision: AccountChanges::revision(cx, Purpose::Main),
            list,
        };
        cx.notify();
    }

    pub(super) fn blacklist_controls(&self, palette: Palette, cx: &mut Context<Self>) -> Div {
        let local = matches!(self.blacklist.tab, Tab::Local);
        let tabs = crate::settings_view::segmented(
            "blacklist-tabs",
            [(true, "本地黑名单"), (false, "平台黑名单")],
            local,
            |view, local, window, cx| {
                if local {
                    view.blacklist.tab = Tab::Local;
                    cx.notify();
                } else {
                    view.show_platform_blacklist(window, cx);
                }
            },
            cx,
        );
        let body = match &self.blacklist.tab {
            Tab::Local => self.local_blacklist_controls(palette, cx),
            Tab::Platform { list, .. } => match list {
                PlatformList::SignIn => row().child("登录主账号以查看平台黑名单。").child(
                    Button::new("blacklist-sign-in")
                        .secondary()
                        .outline()
                        .label("账号与登录")
                        .on_click(cx.listener(|view, _, _, cx| {
                            account_view::open_or_focus(&mut view.account_window, cx);
                        })),
                ),
                PlatformList::Failed(error) => row().child(error.clone()).child(
                    Button::new("retry-platform-blacklist")
                        .label("重试")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.show_platform_blacklist(window, cx);
                        })),
                ),
                PlatformList::Users(view, _events) => {
                    view.update(cx, |view, cx| view.set_palette(palette, cx));
                    div().child(view.clone())
                }
            },
        };
        div().flex().flex_col().gap_3().child(tabs).child(body)
    }

    fn local_blacklist_controls(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let blocked = &self.home_feeds.local_blocks;
        let busy = self.blacklist.dialog.is_some();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                row()
                    .child(
                        div().min_w_40().flex_1().child(
                            Input::new(&self.blacklist.input)
                                .accessibility_id("blacklist-uids")
                                .cleanable(true),
                        ),
                    )
                    .child(
                        Button::new("blacklist-import-text")
                            .secondary()
                            .outline()
                            .label("添加 / 导入文本")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.import_blacklist_input(window, cx)
                            })),
                    ),
            )
            .child(
                row()
                    .child(
                        Button::new("blacklist-paste")
                            .secondary()
                            .outline()
                            .label("从剪贴板导入")
                            .on_click(cx.listener(|view, _, _, cx| {
                                let parsed = cx
                                    .read_from_clipboard()
                                    .and_then(|item| item.text())
                                    .ok_or_else(|| "剪贴板中没有文本。".to_owned())
                                    .and_then(|text| parse_uids(&text));
                                view.import_blacklist(parsed, cx);
                            })),
                    )
                    .child(
                        Button::new("blacklist-open-file")
                            .secondary()
                            .outline()
                            .label("从文件导入")
                            .disabled(busy)
                            .on_click(cx.listener(|view, _, _, cx| view.import_blacklist_file(cx))),
                    )
                    .child(
                        Button::new("blacklist-copy")
                            .ghost()
                            .label("复制 JSON")
                            .on_click(cx.listener(|view, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    view.blacklist_json(),
                                ));
                                view.blacklist_notice("已复制本地黑名单。".into(), cx);
                            })),
                    )
                    .child(
                        Button::new("blacklist-save-file")
                            .secondary()
                            .outline()
                            .label("导出 JSON 文件")
                            .disabled(busy)
                            .on_click(cx.listener(|view, _, _, cx| view.export_blacklist_file(cx))),
                    ),
            )
            .children(
                self.blacklist
                    .notice
                    .as_ref()
                    .map(|notice| div().text_sm().child(notice.clone())),
            )
            .when(blocked.is_empty(), |body| {
                body.child(
                    div()
                        .text_sm()
                        .text_color(rgb(palette.muted))
                        .child("本地黑名单为空。"),
                )
            })
            .child(row().children(blocked.iter().map(|(&uid, label)| {
                Button::new(("remove-local-block", uid.get()))
                    .secondary()
                    .outline()
                    .small()
                    .label(format!("解除屏蔽 · {label}"))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        let result = cx.global::<LocalHistory>().store().and_then(|store| {
                            store.unblock_author(uid).map_err(|error| error.to_string())
                        });
                        match result {
                            Ok(()) => {
                                view.refresh_local_blocks(cx);
                                view.blacklist_notice(
                                    format!("已解除对 UID {uid} 的本地屏蔽。"),
                                    cx,
                                );
                            }
                            Err(error) => {
                                view.blacklist_notice(format!("无法解除本地屏蔽。{error}"), cx)
                            }
                        }
                    }))
            })))
    }

    fn blacklist_notice(&mut self, notice: String, cx: &mut Context<Self>) {
        self.blacklist.notice = Some(notice);
        cx.notify();
    }

    fn import_blacklist_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let parsed = parse_uids(self.blacklist.input.read(cx).value().as_str());
        if self.import_blacklist(parsed, cx) {
            self.blacklist
                .input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    fn import_blacklist(
        &mut self,
        parsed: Result<BTreeSet<NonZeroU64>, String>,
        cx: &mut Context<Self>,
    ) -> bool {
        let result = parsed.and_then(|uids| {
            cx.global::<LocalHistory>()
                .store()?
                .import_blocked_authors(&uids)
                .map_err(|error| format!("无法保存本地黑名单。{error}"))
        });
        match result {
            Ok(added) => {
                self.refresh_local_blocks(cx);
                self.blacklist_notice(format!("已添加 {added} 个 UID。"), cx);
                true
            }
            Err(error) => {
                self.blacklist_notice(error, cx);
                false
            }
        }
    }

    fn import_blacklist_file(&mut self, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择黑名单文件".into()),
        });
        self.blacklist.dialog = Some(cx.spawn(async move |view, cx| {
            let result = match prompt.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(path) => Some(
                        cx.background_executor()
                            .spawn(async move {
                                let text = fs::read_to_string(&path)
                                    .map_err(|error| format!("无法读取黑名单文件。{error}"))?;
                                parse_uids(&text)
                            })
                            .await,
                    ),
                    None => None,
                },
                Ok(Ok(None)) => None,
                Ok(Err(error)) => Some(Err(format!("无法打开文件选择窗口。{error}"))),
                Err(_) => Some(Err("文件选择窗口已关闭。".into())),
            };
            let _ = view.update(cx, |view, cx| {
                view.blacklist.dialog = None;
                if let Some(result) = result {
                    view.import_blacklist(result, cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn blacklist_json(&self) -> String {
        let uids: Vec<_> = self.home_feeds.local_blocks.keys().copied().collect();
        serde_json::to_string(&uids).expect("UIDs are JSON numbers")
    }

    fn export_blacklist_file(&mut self, cx: &mut Context<Self>) {
        let directory = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let prompt = cx.prompt_for_new_path(&directory, Some("blackMids.json"));
        let json = self.blacklist_json();
        self.blacklist.dialog = Some(cx.spawn(async move |view, cx| {
            let notice = match prompt.await {
                Ok(Ok(Some(path))) => Some(
                    cx.background_executor()
                        .spawn(async move {
                            let write = || -> std::io::Result<()> {
                                let mut file =
                                    NamedTempFile::new_in(path.parent().unwrap_or(&directory))?;
                                file.write_all(json.as_bytes())?;
                                file.persist(path).map_err(|error| error.error)?;
                                Ok(())
                            };
                            match write() {
                                Ok(()) => "已导出本地黑名单。".into(),
                                Err(error) => format!("无法导出黑名单文件。{error}"),
                            }
                        })
                        .await,
                ),
                Ok(Ok(None)) => None,
                Ok(Err(error)) => Some(format!("无法打开文件保存窗口。{error}")),
                Err(_) => Some("文件保存窗口已关闭。".into()),
            };
            let _ = view.update(cx, |view, cx| {
                view.blacklist.dialog = None;
                if let Some(notice) = notice {
                    view.blacklist.notice = Some(notice);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

fn row() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}

fn parse_uids(text: &str) -> Result<BTreeSet<NonZeroU64>, String> {
    let text = text.trim();
    if text.starts_with('[') {
        serde_json::from_str(text)
            .map_err(|error| format!("黑名单应为正整数 UID 的 JSON 数组。{error}"))
    } else {
        let uids = text
            .split(|ch: char| ch.is_whitespace() || matches!(ch, ',' | '，' | '、'))
            .filter(|uid| !uid.is_empty())
            .map(|uid| uid.parse().map_err(|_| format!("无效的 UID：{uid}")))
            .collect::<Result<BTreeSet<_>, _>>()?;
        if uids.is_empty() {
            return Err("请输入至少一个 UID。".into());
        }
        Ok(uids)
    }
}
