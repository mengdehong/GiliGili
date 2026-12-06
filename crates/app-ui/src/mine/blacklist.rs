use std::{collections::BTreeSet, fs, io::Write, num::NonZeroU64};

use app_core::{accounts::Purpose, links::SpaceLink};
use gpui_kit::{
    Anchor, ClipboardItem, Context, Div, Entity, FontWeight, PathPromptOptions, ScrollHandle,
    Stateful, Subscription, Task, Window,
    accesskit::Role,
    assets::IconName,
    base::input::{InputEvent, InputState},
    component::{
        Sizable, WindowExt,
        button::{Button, ButtonVariants},
        input::Input,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    rems, rgb,
};
use tempfile::NamedTempFile;

use crate::{
    LocalHistory, MainView,
    account_view::AccountChanges,
    navigation::{MineTab, Subpage},
    relations_view::{RelationsEvent, RelationsView},
    settings_view::{OpenSettings, Section},
    ui::{
        Palette,
        page::{
            PageHeader, PageLayout, RowActions, empty_state, icon_button, interactive_row,
            underline_tab, underline_tabs,
        },
    },
};

use super::MineSubpage;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BlacklistTab {
    #[default]
    Local,
    Platform,
}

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

    pub(super) fn tab(&self) -> BlacklistTab {
        match self.tab {
            Tab::Local => BlacklistTab::Local,
            Tab::Platform { .. } => BlacklistTab::Platform,
        }
    }
}

impl MainView {
    pub(super) fn restore_blacklist_subpage(
        &mut self,
        tab: BlacklistTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blacklist.tab() == tab {
            return;
        }
        if let Some(page) = self.current_page() {
            page.reset_scroll();
        }
        match tab {
            BlacklistTab::Local => {
                self.blacklist.tab = Tab::Local;
                cx.notify();
            }
            BlacklistTab::Platform => self.show_platform_blacklist(window, cx),
        }
    }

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

    pub(super) fn blacklist_page(
        &self,
        scroll: &ScrollHandle,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let tab = self.blacklist.tab();
        let local = tab == BlacklistTab::Local;
        let tabs = underline_tabs("blacklist-tabs").children(
            [
                ("blacklist-local", "本地", BlacklistTab::Local),
                ("blacklist-platform", "平台", BlacklistTab::Platform),
            ]
            .map(|(id, label, target)| {
                underline_tab(id, label, tab == target, palette).on_click(cx.listener(
                    move |view, _, window, cx| {
                        view.open_subpage(
                            Subpage::Mine(MineSubpage::Blacklist(target)),
                            window,
                            cx,
                        );
                    },
                ))
            }),
        );
        let mut header = PageHeader::new(MineTab::Blacklist.label(), palette).filter(tabs);
        if local {
            header = header
                .tool(
                    Input::new(&self.blacklist.input)
                        .accessibility_id("blacklist-uids")
                        .cleanable(true)
                        .small()
                        .w(rems(14.))
                        .max_w_full(),
                )
                .tool(
                    Button::new("blacklist-import-text")
                        .primary()
                        .small()
                        .label("添加")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.import_blacklist_input(window, cx);
                        })),
                )
                .action(self.blacklist_transfer_menu(cx));
        }
        let body = match &self.blacklist.tab {
            Tab::Local => self.local_blacklist(palette, cx),
            Tab::Platform { list, .. } => match list {
                PlatformList::SignIn => div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(empty_state(
                        IconName::Shield,
                        "登录主账号以查看平台黑名单",
                        None,
                        palette,
                    ))
                    .child(
                        Button::new("blacklist-sign-in")
                            .secondary()
                            .outline()
                            .small()
                            .label("账号与登录")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.open_settings(
                                    OpenSettings::Section(Section::Accounts),
                                    window,
                                    cx,
                                );
                            })),
                    ),
                PlatformList::Failed(error) => div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(empty_state(
                        IconName::CircleAlert,
                        "无法读取平台黑名单",
                        Some(error),
                        palette,
                    ))
                    .child(
                        Button::new("retry-platform-blacklist")
                            .secondary()
                            .outline()
                            .small()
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
        PageLayout::new(
            scroll,
            header,
            div().id("mine-blacklist-scroll").child(body),
        )
        .render()
    }

    fn blacklist_transfer_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let busy = self.blacklist.dialog.is_some();
        Button::new("blacklist-transfer")
            .secondary()
            .outline()
            .small()
            .label("导入 / 导出")
            .icon(IconName::ChevronDown)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let paste = weak.clone();
                let import = weak.clone();
                let copy = weak.clone();
                let export = weak.clone();
                menu.item(
                    PopupMenuItem::new("从剪贴板导入").on_click(move |_, window, cx| {
                        let parsed = cx
                            .read_from_clipboard()
                            .and_then(|item| item.text())
                            .ok_or_else(|| "剪贴板中没有文本。".to_owned())
                            .and_then(|text| parse_uids(&text));
                        let _ =
                            paste.update(cx, |view, cx| view.import_blacklist(parsed, window, cx));
                    }),
                )
                .item(PopupMenuItem::new("从文件导入").disabled(busy).on_click(
                    move |_, window, cx| {
                        let _ =
                            import.update(cx, |view, cx| view.import_blacklist_file(window, cx));
                    },
                ))
                .separator()
                .item(
                    crate::ui::feedback::copy_menu_item(PopupMenuItem::new("复制 JSON")).on_click(
                        move |_, _, cx| {
                            let _ = copy.update(cx, |view, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    view.blacklist_json(),
                                ));
                            });
                        },
                    ),
                )
                .item(
                    PopupMenuItem::new("导出 JSON 文件")
                        .disabled(busy)
                        .on_click(move |_, window, cx| {
                            let _ = export
                                .update(cx, |view, cx| view.export_blacklist_file(window, cx));
                        }),
                )
            })
    }

    fn local_blacklist(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let blocked = &self.home_feeds.local_blocks;
        div()
            .flex()
            .flex_col()
            .gap_1()
            .children(self.blacklist.notice.as_ref().map(|notice| {
                div()
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(notice.clone())
            }))
            .when(blocked.is_empty(), |body| {
                body.h_full()
                    .child(empty_state(IconName::Shield, "本地黑名单为空", None, palette).flex_1())
            })
            .children(
                blocked
                    .iter()
                    .map(|(&uid, label)| self.local_block_row(uid, label, palette, cx)),
            )
    }

    fn local_block_row(
        &self,
        uid: NonZeroU64,
        name: &str,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        interactive_row(("local-block", uid.get()), palette)
            .flex()
            .items_center()
            .gap_2()
            .min_h_10()
            .px_2()
            .child(
                div().flex().flex_1().min_w_0().child(
                    div()
                        .id("local-block-user")
                        .role(Role::Link)
                        .max_w_full()
                        .focusable()
                        .tab_stop(true)
                        .cursor_pointer()
                        .text_color(rgb(palette.ink))
                        .font_weight(FontWeight::SEMIBOLD)
                        .hover(move |style| style.underline().text_color(rgb(palette.accent)))
                        .focus_visible(move |style| {
                            style.underline().text_color(rgb(palette.accent))
                        })
                        .child(
                            div()
                                .text_ellipsis()
                                .overflow_hidden()
                                .child(name.to_owned()),
                        )
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.open_space(SpaceLink::home(uid), window, cx);
                        })),
                ),
            )
            .child(
                RowActions::default().child(
                    icon_button("remove-local-block", IconName::ShieldOff, "解除本地屏蔽")
                        .on_click(
                            cx.listener(move |view, _, _, cx| view.remove_local_block(uid, cx)),
                        ),
                ),
            )
    }

    fn remove_local_block(&mut self, uid: NonZeroU64, cx: &mut Context<Self>) {
        let result = cx
            .global::<LocalHistory>()
            .store()
            .and_then(|store| store.unblock_author(uid).map_err(|error| error.to_string()));
        self.blacklist.notice = match result {
            Ok(()) => {
                self.refresh_local_blocks(cx);
                None
            }
            Err(error) => Some(format!("无法解除本地屏蔽。{error}")),
        };
        cx.notify();
    }

    fn blacklist_notice(&mut self, notice: String, cx: &mut Context<Self>) {
        self.blacklist.notice = Some(notice);
        cx.notify();
    }

    fn import_blacklist_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let parsed = parse_uids(self.blacklist.input.read(cx).value().as_str());
        if self.import_blacklist(parsed, window, cx) {
            self.blacklist
                .input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    fn import_blacklist(
        &mut self,
        parsed: Result<BTreeSet<NonZeroU64>, String>,
        window: &mut Window,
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
                self.blacklist.notice = None;
                window.push_notification(format!("本地黑名单已添加 {added} 个 UID"), cx);
                cx.notify();
                true
            }
            Err(error) => {
                self.blacklist_notice(error, cx);
                false
            }
        }
    }

    fn import_blacklist_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择黑名单文件".into()),
        });
        self.blacklist.dialog = Some(cx.spawn_in(window, async move |view, cx| {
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
            let _ = view.update_in(cx, |view, window, cx| {
                view.blacklist.dialog = None;
                if let Some(result) = result {
                    view.import_blacklist(result, window, cx);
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

    fn export_blacklist_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let directory = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let prompt = cx.prompt_for_new_path(&directory, Some("blackMids.json"));
        let json = self.blacklist_json();
        self.blacklist.dialog = Some(cx.spawn_in(window, async move |view, cx| {
            let result = match prompt.await {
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
                            write().map_err(|error| format!("无法导出黑名单文件。{error}"))
                        })
                        .await,
                ),
                Ok(Ok(None)) => None,
                Ok(Err(error)) => Some(Err(format!("无法打开文件保存窗口。{error}"))),
                Err(_) => Some(Err("文件保存窗口已关闭。".into())),
            };
            let _ = view.update_in(cx, |view, window, cx| {
                view.blacklist.dialog = None;
                match result {
                    Some(Ok(())) => {
                        view.blacklist.notice = None;
                        window.push_notification("已导出本地黑名单", cx);
                    }
                    Some(Err(error)) => view.blacklist.notice = Some(error),
                    None => {}
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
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
