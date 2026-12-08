use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs,
    num::NonZeroU64,
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

use app_core::{
    download::GroupKind,
    links::Bvid,
    list::Progress,
    offline::{Entry, Key, Kind, MediaAvailability, Metadata, State, UpdateKind},
};
use gpui_kit::{
    Anchor, AnyElement, Context, Div, ElementId, Entity, Focusable, FontWeight, ObjectFit,
    PathPromptOptions, ScrollHandle, Subscription, Window,
    assets::IconName,
    base::input::{InputEvent, InputState},
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    div, img,
    prelude::*,
    px, relative, rems, rgb,
};

use crate::ui::settings::{CONTROL_RADIUS, SECTION_PADDING, control_border, hint, inset_input};

use crate::{
    MainView, PageContent, downloads,
    mine::MineSubpage,
    navigation::{Library, MineTab, Page, Subpage},
    settings_view::DataSettings,
    ui::{self, ConfirmAction, Palette, page},
};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OfflineTab {
    #[default]
    Cached,
    Queue,
}

pub struct CachePage {
    query: Entity<InputState>,
    tab: OfflineTab,
    selection: Option<BTreeSet<Key>>,
    inspect: Option<Key>,
    _events: [Subscription; 2],
}

impl CachePage {
    pub fn new(window: &mut Window, cx: &mut Context<MainView>) -> Rc<RefCell<Self>> {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("搜索离线缓存"));
        let changed = cx.subscribe(&query, |view, query, event, cx| {
            if matches!(event, InputEvent::Change) {
                if let Some(page) = view.current_page()
                    && let PageContent::Offline(cache) = &page.content
                    && cache.borrow().query == query
                {
                    page.scroll.set_offset(Default::default());
                }
                cx.notify();
            }
        });
        Rc::new_cyclic(|page: &std::rc::Weak<RefCell<Self>>| {
            let page = page.clone();
            let queue = cx.observe(&downloads::global(cx), move |_, queue, cx| {
                let Some(page) = page.upgrade() else { return };
                let mut page = page.borrow_mut();
                let queue = queue.read(cx);
                let tab = page.tab;
                if let Some(selection) = &mut page.selection {
                    selection.retain(|key| queue.get(key).is_some_and(|entry| tab.includes(entry)));
                }
                if page.inspect.as_ref().is_some_and(|key| {
                    queue
                        .get(key)
                        .is_none_or(|entry| entry.state != State::Complete)
                }) {
                    page.inspect = None;
                }
                cx.notify();
            });
            RefCell::new(Self {
                query,
                tab: OfflineTab::default(),
                selection: None,
                inspect: None,
                _events: [changed, queue],
            })
        })
    }

    pub(crate) fn tab(&self) -> OfflineTab {
        self.tab
    }

    fn set_tab(&mut self, tab: OfflineTab) -> bool {
        if self.tab == tab {
            return false;
        }
        self.tab = tab;
        if let Some(selection) = &mut self.selection {
            selection.clear();
        }
        self.inspect = None;
        true
    }
}

pub(crate) struct CachePathEditor {
    input: Entity<InputState>,
    editing: bool,
    notice: Option<String>,
}

impl CachePathEditor {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<MainView>) -> Self {
        Self {
            input: cx.new(|cx| InputState::new(window, cx).placeholder("缓存目录的完整路径")),
            editing: false,
            notice: None,
        }
    }
}

impl OfflineTab {
    fn includes(self, entry: &Entry) -> bool {
        (self == Self::Cached) == (entry.state == State::Complete)
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum GroupKey {
    Album(GroupKind, NonZeroU64),
    Video(Bvid),
}

impl MainView {
    pub(crate) fn open_offline_queue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_page_with_subpage(
            Page::Mine(MineTab::Library(Library::Offline)),
            Subpage::Mine(MineSubpage::Offline(OfflineTab::Queue)),
            window,
            cx,
        );
    }

    pub(crate) fn restore_offline_subpage(&mut self, tab: OfflineTab, cx: &mut Context<Self>) {
        let Some(page) = self.current_page() else {
            return;
        };
        let PageContent::Offline(cache) = &page.content else {
            return;
        };
        if cache.borrow_mut().set_tab(tab) {
            page.reset_scroll();
            cx.notify();
        }
    }

    pub(crate) fn offline(&self) -> &Rc<RefCell<CachePage>> {
        match &self.current_page().expect("offline page is active").content {
            PageContent::Offline(page) => page,
            _ => unreachable!(),
        }
    }

    pub fn offline_page(
        &self,
        scroll: &ScrollHandle,
        palette: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let cache = self.offline().borrow();
        let mut header = page::PageHeader::new(Library::Offline.label(), palette)
            .tool(page::search_input(&cache.query, cx));
        let content = div().id("offline-items").flex().flex_col().gap_3();
        let entity = downloads::global(cx);
        let queue = entity.read(cx);
        let entries = match queue.entries() {
            Ok(entries) => entries,
            Err(message) if queue.opening() => {
                return ui::notice(palette, message, None).into_any_element();
            }
            Err(error) => {
                return page::PageLayout::new(
                    scroll,
                    header,
                    content.child(page::empty_state(
                        IconName::TriangleAlert,
                        "无法打开离线缓存",
                        Some(error),
                        palette,
                    )),
                )
                .render()
                .into_any_element();
            }
        };
        let tab = cache.tab;
        let cached = entries
            .iter()
            .filter(|entry| OfflineTab::Cached.includes(entry))
            .count();
        let tabs = [
            (
                "cached-tab",
                OfflineTab::Cached,
                format!("已缓存 · {cached}"),
            ),
            (
                "downloading-tab",
                OfflineTab::Queue,
                format!("下载任务 · {}", entries.len() - cached),
            ),
        ];
        header = header.filter(page::underline_tabs("offline-tabs").children(
            tabs.into_iter().map(|(id, target, label)| {
                page::underline_tab(id, label, tab == target, palette).on_click(cx.listener(
                    move |view, _, window, cx| {
                        view.open_subpage(Subpage::Mine(MineSubpage::Offline(target)), window, cx);
                    },
                ))
            }),
        ));
        if tab == OfflineTab::Cached && cached > 0 {
            let checking = queue.checking_media();
            header = header.tool(
                page::icon_button(
                    "recheck-cache-files",
                    IconName::RefreshCw,
                    if checking {
                        "正在检查文件…"
                    } else {
                        "重新检查文件"
                    },
                )
                .disabled(checking)
                .on_click(|_, _, cx| {
                    downloads::global(cx).update(cx, |queue, cx| queue.check_media(cx));
                }),
            );
        }
        let selecting = cache.selection.is_some();
        let (icon, label) = if selecting {
            (IconName::X, "退出批量选择")
        } else {
            (IconName::CircleCheck, "批量选择")
        };
        header = header.tool(
            page::icon_button("toggle-cache-selection", icon, label).on_click(cx.listener(
                |view, _, _, cx| {
                    let mut page = view.offline().borrow_mut();
                    page.selection = page.selection.is_none().then(BTreeSet::new);
                    cx.notify();
                },
            )),
        );

        let query = cache.query.read(cx).value().trim().to_lowercase();
        let visible = entries
            .iter()
            .filter(|entry| tab.includes(entry) && matches_query(entry, &query))
            .collect::<Vec<_>>();
        if let Some(selection) = &cache.selection {
            header = header.action(Self::cache_batch_actions(
                &visible,
                selection,
                tab,
                queue.refreshing(),
                palette,
                cx,
            ));
        }

        let list = if visible.is_empty() {
            let (icon, title) = match (query.is_empty(), tab) {
                (false, _) => (IconName::Search, "没有匹配的缓存"),
                (true, OfflineTab::Cached) => (IconName::HardDrive, "暂无已缓存媒体"),
                (true, OfflineTab::Queue) => (IconName::Download, "下载队列为空"),
            };
            page::empty_state(icon, title, None, palette)
        } else if tab == OfflineTab::Queue {
            div().flex().flex_col().children(
                visible
                    .into_iter()
                    .map(|entry| self.cache_row(entry, &[], queue, palette, cx)),
            )
        } else {
            self.cached_groups(
                entries,
                &query,
                queue,
                cache.selection.as_ref(),
                palette,
                cx,
            )
        };
        let notices = [queue.notice.as_deref(), queue.cache_refresh_notice()];
        page::PageLayout::new(
            scroll,
            header,
            content
                .children(notices.into_iter().flatten().map(|notice| {
                    div()
                        .text_sm()
                        .text_color(rgb(palette.muted))
                        .child(notice.to_owned())
                }))
                .child(list),
        )
        .render()
        .into_any_element()
    }

    fn cached_groups(
        &self,
        entries: &[Entry],
        query: &str,
        queue: &downloads::Downloads,
        selection: Option<&BTreeSet<Key>>,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let mut groups: BTreeMap<(GroupKey, Kind), Vec<&Entry>> = BTreeMap::new();
        for entry in entries
            .iter()
            .filter(|entry| OfflineTab::Cached.includes(entry))
        {
            groups
                .entry((group_key(entry), entry.options.kind()))
                .or_default()
                .push(entry);
        }
        div()
            .flex()
            .flex_col()
            .gap_3()
            .children(groups.into_values().filter_map(|mut episodes| {
                episodes.sort_by_key(|entry| episode_order(entry));
                let shown = episodes
                    .iter()
                    .copied()
                    .filter(|entry| matches_query(entry, query))
                    .collect::<Vec<_>>();
                let first = *shown.first()?;
                let playlist = episodes.iter().map(|entry| entry.key()).collect::<Vec<_>>();
                let title = group_title(first);
                let show_heading = episodes.len() > 1
                    || first.episode.group.is_some()
                    || title != episode_title(first);
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .when(show_heading, |group| {
                            group.child(
                                flow()
                                    .px_2()
                                    .py_1()
                                    .children(selection.filter(|_| episodes.len() > 1).map(
                                        |selection| {
                                            Self::cache_group_checkbox(
                                                format!(
                                                    "select-cache-group-{}-{}-{:?}",
                                                    first.episode.bvid,
                                                    first.episode.cid,
                                                    first.options.kind()
                                                ),
                                                "选择本组",
                                                shown.iter().map(|entry| entry.key()).collect(),
                                                selection,
                                                cx,
                                            )
                                        },
                                    ))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(title.to_owned()),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(rgb(palette.muted))
                                            .child(format!("{} 集", episodes.len())),
                                    ),
                            )
                        })
                        .children(
                            shown
                                .into_iter()
                                .map(|entry| self.cache_row(entry, &playlist, queue, palette, cx)),
                        ),
                )
            }))
    }

    fn cache_batch_actions(
        visible: &[&Entry],
        selection: &BTreeSet<Key>,
        tab: OfflineTab,
        busy: bool,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let keys = visible.iter().map(|entry| entry.key()).collect();
        let disabled = selection.is_empty() || busy;
        let selected = selection.iter().cloned().collect::<Vec<_>>();
        flow()
            .child(Self::cache_group_checkbox(
                "select-all-cache",
                "全选",
                keys,
                selection,
                cx,
            ))
            .child(
                page::selection_count(selection.len())
                    .text_color(rgb(palette.muted))
                    .whitespace_nowrap(),
            )
            .when(tab == OfflineTab::Cached, |actions| {
                let keys = selected.clone();
                actions.child(
                    page::icon_button("batch-cache-update", IconName::RefreshCw, "批量更新")
                        .disabled(disabled)
                        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                            refresh_items(menu, &keys)
                        }),
                )
            })
            .child(
                page::icon_button("batch-cache-delete", IconName::Delete, "删除所选")
                    .disabled(disabled)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.confirm_cache_removal(selected.clone(), window, cx);
                    })),
            )
    }

    fn cache_group_checkbox(
        id: impl Into<ElementId>,
        label: &'static str,
        keys: BTreeSet<Key>,
        selection: &BTreeSet<Key>,
        cx: &Context<Self>,
    ) -> Checkbox {
        page::SelectionMark::from_selection(
            !keys.is_empty() && keys.is_subset(selection),
            !keys.is_disjoint(selection),
        )
        .checkbox(id, label)
        .small()
        .disabled(keys.is_empty())
        .on_click(cx.listener(move |view, checked: &bool, _, cx| {
            view.select_cache(keys.iter().cloned(), *checked, cx);
        }))
    }

    fn select_cache(
        &mut self,
        keys: impl IntoIterator<Item = Key>,
        checked: bool,
        cx: &mut Context<Self>,
    ) {
        let mut page = self.offline().borrow_mut();
        let Some(selection) = &mut page.selection else {
            return;
        };
        if checked {
            selection.extend(keys);
        } else {
            for key in keys {
                selection.remove(&key);
            }
        }
        cx.notify();
    }

    fn cache_row(
        &self,
        entry: &Entry,
        playlist: &[Key],
        queue: &downloads::Downloads,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let key = entry.key();
        let cached = entry.state == State::Complete;
        let media = if cached {
            queue.media_availability(&key)
        } else {
            None
        };
        let busy = queue.refreshing();
        let cache = self.offline().borrow();
        let checked = cache
            .selection
            .as_ref()
            .map(|selection| selection.contains(&key));
        let inspect = cache.inspect.as_ref() == Some(&key);
        let title = episode_title(entry);
        let action = match entry.state {
            State::Complete => matches!(media, Some(MediaAvailability::Available { .. }))
                .then_some((
                    IconName::Play,
                    match key.kind {
                        Kind::Video => "播放",
                        Kind::Audio => "播放音频",
                    },
                )),
            State::Downloading => Some((IconName::Pause, "暂停")),
            State::Queued => Some((IconName::ArrowUp, "优先下载")),
            State::Paused | State::Failed(_) => Some((IconName::Download, "继续下载")),
            State::Removing | State::DeleteFailed(_) => None,
        };
        let activate = || {
            let key = key.clone();
            let playlist = playlist.to_vec();
            cx.listener(move |view, _, window, cx| {
                if cached {
                    view.open_cached(key.clone(), playlist.clone(), window, cx);
                } else {
                    downloads::global(cx).update(cx, |queue, cx| queue.activate(&key, cx));
                }
            })
        };
        let fraction = entry
            .progress
            .total
            .filter(|&total| total > 0)
            .map(|total| (entry.progress.bytes as f32 / total as f32).clamp(0., 1.));
        let app = crate::application(cx);
        page::interactive_row(format!("{}-{}-{:?}", key.bvid, key.cid, key.kind), palette)
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .when(checked == Some(true), |row| row.bg(rgb(palette.selection)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_h_11()
                    .children(checked.map(|checked| {
                        let key = key.clone();
                        Checkbox::new("select")
                            .small()
                            .accessibility_label(format!("选择{title}"))
                            .checked(checked)
                            .on_click(cx.listener(move |view, checked: &bool, _, cx| {
                                view.select_cache([key.clone()], *checked, cx);
                            }))
                    }))
                    .child(
                        div()
                            .id("entry")
                            .flex()
                            .min_w_0()
                            .flex_1()
                            .items_center()
                            .gap_3()
                            .when(action.is_some(), |body| {
                                body.cursor_pointer().on_click(activate())
                            })
                            .when(cached, |body| {
                                let cover =
                                    cache_cover(app.offline().cover(entry), ObjectFit::Cover)
                                        .bg(rgb(palette.border));
                                let duration = Duration::from_millis(entry.episode.duration_ms);
                                let progress =
                                    Progress::Elapsed(Duration::from_millis(entry.position_ms));
                                body.child(div().flex_none().w(px(104.)).h(px(58.)).child(
                                    page::thumbnail(cover, Some(duration), Some(progress), palette),
                                ))
                            })
                            .child(
                                div()
                                    .flex()
                                    .min_w_0()
                                    .flex_1()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_ellipsis()
                                            .child(match key.kind {
                                                Kind::Audio => format!("{title} · 音频"),
                                                Kind::Video => title.to_owned(),
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(rgb(palette.muted))
                                            .child(cache_status(entry, media, fraction)),
                                    )
                                    .children(fraction.filter(|_| !cached).map(|fraction| {
                                        div()
                                            .h(px(3.))
                                            .max_w(px(360.))
                                            .w_full()
                                            .bg(rgb(palette.border))
                                            .rounded_full()
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(relative(fraction))
                                                    .bg(rgb(palette.accent))
                                                    .rounded_full(),
                                            )
                                    })),
                            ),
                    )
                    .children(action.map(|(icon, label)| {
                        Button::new("cache-action")
                            .small()
                            .secondary()
                            .outline()
                            .icon(icon)
                            .label(label)
                            .on_click(activate())
                    }))
                    .when(media == Some(MediaAvailability::Incomplete), |row| {
                        let key = key.clone();
                        row.child(
                            Button::new("retry-cache")
                                .small()
                                .secondary()
                                .outline()
                                .icon(IconName::Download)
                                .label("重新下载")
                                .disabled(busy)
                                .on_click(move |_, _, cx| {
                                    downloads::global(cx).update(cx, |queue, cx| {
                                        queue.retry_cached(&key, cx);
                                    });
                                }),
                        )
                    })
                    .child(
                        page::RowActions::default()
                            .when(cached, |actions| {
                                let directory = entry.directory();
                                actions.child(
                                    page::icon_button(
                                        "cache-folder",
                                        IconName::FolderOpen,
                                        cache_folder_label(),
                                    )
                                    .on_click(move |_, _, cx| cx.open_with_system(&directory)),
                                )
                            })
                            .child(self.cache_row_menu(entry, inspect, busy, cx)),
                    ),
            )
            .when(inspect, |row| {
                row.child(metadata_details(app.offline().metadata(entry), palette))
            })
    }

    fn cache_row_menu(
        &self,
        entry: &Entry,
        inspect: bool,
        busy: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let key = entry.key();
        let cached = entry.state == State::Complete;
        let removing = entry.state == State::Removing;
        let remove_label = if cached || matches!(entry.state, State::DeleteFailed(_)) {
            "删除"
        } else {
            "取消任务"
        };
        let view = cx.weak_entity();
        page::more_button("cache-menu").dropdown_menu_with_anchor(
            Anchor::TopRight,
            move |mut menu, window, cx| {
                if cached {
                    let view = view.clone();
                    let target = key.clone();
                    menu = menu.item(
                        PopupMenuItem::new(if inspect {
                            "收起空降片段"
                        } else {
                            "空降片段"
                        })
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |view, cx| {
                                let mut cache = view.offline().borrow_mut();
                                cache.inspect = (cache.inspect.as_ref() != Some(&target))
                                    .then(|| target.clone());
                                cx.notify();
                            });
                        }),
                    );
                    menu = if busy {
                        menu.item(PopupMenuItem::new("更新缓存资料").disabled(true))
                    } else {
                        let key = key.clone();
                        menu.submenu("更新缓存资料", window, cx, move |menu, _, _| {
                            refresh_items(menu, std::slice::from_ref(&key))
                        })
                    }
                    .separator();
                }
                let view = view.clone();
                let key = key.clone();
                menu.item(
                    PopupMenuItem::new(remove_label)
                        .danger()
                        .disabled(busy || removing)
                        .on_click(move |_, window, cx| {
                            let _ = view.update(cx, |view, cx| {
                                view.confirm_cache_removal(vec![key.clone()], window, cx);
                            });
                        }),
                )
            },
        )
    }

    fn confirm_cache_removal(
        &mut self,
        keys: Vec<Key>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = ui::confirm(
            window,
            cx,
            format!("删除 {} 项离线缓存？", keys.len()),
            Some("下载任务和本地文件将一并删除。".into()),
            ConfirmAction::Danger("删除"),
        );
        cx.spawn(async move |_, cx| {
            if answer.recv().await == Ok(true) {
                let _ = cx.update(|cx| {
                    downloads::global(cx).update(cx, |queue, cx| queue.remove(keys, cx))
                });
            }
        })
        .detach();
    }

    pub(crate) fn cache_path_controls(&self, cx: &Context<Self>) -> (Div, Div) {
        let editor = &self.maintenance.cache_path;
        let root = downloads::global(cx).read(cx).root().cloned();
        let location = root.as_ref().map_or_else(
            |error| (*error).to_owned(),
            |path| path.display().to_string(),
        );
        let root = root.ok();
        let weak = cx.weak_entity();
        let customized = self.settings.offline_cache_path.is_some();
        let more = Button::new("cache-path-options")
            .secondary()
            .outline()
            .small()
            .label("目录操作")
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                let edit = weak.clone();
                let reset = weak.clone();
                menu.item(
                    PopupMenuItem::new("手动输入路径").on_click(move |_, window, cx| {
                        let _ = edit.update(cx, |view, cx| view.edit_cache_path(window, cx));
                    }),
                )
                .when_some(root.as_ref(), |menu, path| {
                    let open = path.clone();
                    let copy = path.clone();
                    let view = weak.clone();
                    menu.item(PopupMenuItem::new("打开路径").on_click(move |_, _, cx| {
                        match fs::create_dir_all(&open) {
                            Ok(()) => cx.open_with_system(&open),
                            Err(error) => {
                                let _ = view.update(cx, |view, cx| {
                                    view.maintenance.cache_path.notice = Some(error.to_string());
                                    cx.notify();
                                });
                            }
                        }
                    }))
                    .item(ui::feedback::copy_text_item(
                        "复制路径",
                        copy.display().to_string(),
                    ))
                })
                .item(
                    PopupMenuItem::new("恢复默认目录")
                        .danger()
                        .disabled(!customized || DataSettings::busy(cx))
                        .on_click(move |_, window, cx| {
                            let _ =
                                reset.update(cx, |view, cx| view.set_cache_path(None, window, cx));
                        }),
                )
            });
        let actions = flow()
            .justify_end()
            .child(
                Button::new("pick-cache-path")
                    .secondary()
                    .outline()
                    .small()
                    .label("选择目录…")
                    .disabled(DataSettings::busy(cx))
                    .on_click(cx.listener(|view, _, window, cx| view.pick_cache_path(window, cx))),
            )
            .child(more);
        let details = div()
            .min_w_0()
            .px(rems(SECTION_PADDING / 14.))
            .pb_2()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                hint(location, cx)
                    .font_family(cx.theme().mono_font_family.clone())
                    .whitespace_nowrap()
                    .text_ellipsis_middle()
                    .bg(cx.theme().background)
                    .border_1()
                    .border_color(control_border(cx))
                    .rounded(CONTROL_RADIUS)
                    .px_2()
                    .py_1(),
            )
            .when(editor.editing, |column| {
                column
                    .child(
                        inset_input(&editor.input, cx)
                            .w_full()
                            .accessibility_id("cache-path-input"),
                    )
                    .child(
                        flow()
                            .items_center()
                            .justify_between()
                            .child(hint("应用后切换缓存目录", cx))
                            .child(
                                flow()
                                    .child(
                                        Button::new("cancel-cache-path")
                                            .secondary()
                                            .outline()
                                            .small()
                                            .label("取消")
                                            .on_click(cx.listener(|view, _, _, cx| {
                                                view.maintenance.cache_path.editing = false;
                                                view.maintenance.cache_path.notice = None;
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("apply-cache-path")
                                            .secondary()
                                            .outline()
                                            .small()
                                            .label("应用路径")
                                            .disabled(DataSettings::busy(cx))
                                            .on_click(cx.listener(|view, _, window, cx| {
                                                let path = PathBuf::from(
                                                    view.maintenance
                                                        .cache_path
                                                        .input
                                                        .read(cx)
                                                        .value()
                                                        .trim(),
                                                );
                                                view.set_cache_path(Some(path), window, cx);
                                            })),
                                    ),
                            ),
                    )
            })
            .children(
                editor
                    .notice
                    .as_ref()
                    .map(|notice| hint(notice.clone(), cx).text_color(cx.theme().danger)),
            );
        (actions, details)
    }

    fn edit_cache_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let location = downloads::global(cx)
            .read(cx)
            .root()
            .as_ref()
            .map_or_else(|_| String::new(), |path| path.display().to_string());
        let editor = &mut self.maintenance.cache_path;
        if !editor.editing {
            editor.editing = true;
            editor
                .input
                .update(cx, |input, cx| input.set_value(location, window, cx));
        }
        let focus = editor.input.read(cx).focus_handle(cx);
        window.defer(cx, move |window, cx| window.focus(&focus, cx));
        cx.notify();
    }

    fn pick_cache_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let result = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择缓存目录".into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = result.await;
            match result {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        let _ = view.update_in(cx, |view, window, cx| {
                            view.set_cache_path(Some(path), window, cx)
                        });
                    }
                }
                Ok(Err(error)) => {
                    let _ = view.update_in(cx, |view, _, cx| {
                        view.maintenance.cache_path.notice = Some(error.to_string());
                        cx.notify();
                    });
                }
                _ => {}
            }
        })
        .detach();
    }

    fn set_cache_path(
        &mut self,
        path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let directory = match path.as_ref() {
            Some(path) if path.is_absolute() => Ok(path.clone()),
            Some(_) => Err("请输入完整的缓存目录路径。".into()),
            None => downloads::cache_path(None, cx),
        };
        let result = directory.and_then(|directory| {
            crate::application(cx)
                .offline()
                .prepare_directory(&directory)
                .map_err(|error| format!("无法使用缓存目录。{error}"))
        });
        match result {
            Ok(directory) => {
                self.edit_settings(window, cx, move |settings| {
                    settings.offline_cache_path = path.map(|_| directory)
                });
                if self.settings_error.is_none() {
                    self.maintenance.cache_path.editing = false;
                    self.maintenance.cache_path.notice = None;
                }
            }
            Err(error) => self.maintenance.cache_path.notice = Some(error),
        }
        cx.notify();
    }
}

pub fn cache_cover(path: Option<PathBuf>, fit: ObjectFit) -> Div {
    div()
        .size_full()
        .overflow_hidden()
        .children(path.map(|path| img(path).size_full().object_fit(fit)))
}

fn metadata_details(info: std::io::Result<Metadata>, palette: Palette) -> Div {
    let info = match info {
        Ok(info) => info,
        Err(error) => return ui::notice(palette, "无法读取缓存资料", Some(&error.to_string())),
    };
    div()
        .flex()
        .flex_col()
        .gap_1()
        .border_t_1()
        .border_color(rgb(palette.border))
        .pt_2()
        .text_sm()
        .when(info.clips.is_empty(), |body| {
            body.child(div().text_color(rgb(palette.muted)).child("暂无空降片段"))
        })
        .children(info.clips.iter().map(|clip| {
            div().child(format!(
                "{} · {} 至 {}",
                clip.title,
                time((clip.start * 1000.) as u64),
                time((clip.end * 1000.) as u64)
            ))
        }))
        .children(
            info.warnings
                .into_iter()
                .map(|warning| div().text_color(rgb(palette.muted)).child(warning)),
        )
}

fn refresh_items(menu: PopupMenu, keys: &[Key]) -> PopupMenu {
    let all = keys.to_vec();
    let menu = menu.item(
        PopupMenuItem::new("更新全部资料").on_click(move |_, _, cx| {
            downloads::global(cx).update(cx, |queue, cx| {
                queue.refresh(
                    downloads::RefreshRequest::CachePage {
                        keys: &all,
                        kinds: &UpdateKind::ALL,
                    },
                    cx,
                )
            });
        }),
    );
    UpdateKind::ALL.into_iter().fold(menu, |menu, kind| {
        let keys = keys.to_vec();
        menu.item(
            PopupMenuItem::new(format!("更新{}", kind.label())).on_click(move |_, _, cx| {
                downloads::global(cx).update(cx, |queue, cx| {
                    queue.refresh(
                        downloads::RefreshRequest::CachePage {
                            keys: &keys,
                            kinds: &[kind],
                        },
                        cx,
                    )
                });
            }),
        )
    })
}

fn cache_status(entry: &Entry, media: Option<MediaAvailability>, fraction: Option<f32>) -> String {
    let phase = match &entry.state {
        State::Complete => {
            let status = match media {
                Some(MediaAvailability::Available { bytes: total }) => {
                    format!("完成 · {}", ui::format_bytes(total))
                }
                Some(MediaAvailability::Incomplete) => "文件缺失或不完整".into(),
                Some(MediaAvailability::ReadError(_)) => "无法读取缓存文件".into(),
                None => "正在检查文件…".into(),
            };
            return format!(
                "{status} · 已播 {} / {}",
                time(entry.position_ms),
                time(entry.episode.duration_ms)
            );
        }
        State::Queued => "排队".into(),
        State::Downloading => "下载中".into(),
        State::Paused => "已暂停".into(),
        State::Failed(error) => format!("失败 · {error}"),
        State::Removing => "正在取消".into(),
        State::DeleteFailed(error) => format!("删除失败 · {error}"),
    };
    let size = format!(
        "{phase} · {} / {}",
        ui::format_bytes(entry.progress.bytes),
        entry
            .progress
            .total
            .map_or_else(|| "待获取".into(), ui::format_bytes)
    );
    match fraction {
        Some(fraction) => format!("{size} · {:.1}%", fraction * 100.),
        None => size,
    }
}

fn matches_query(entry: &Entry, query: &str) -> bool {
    let episode = &entry.episode;
    query.is_empty()
        || [
            episode.title.as_str(),
            episode.video_title.as_str(),
            episode.bvid.as_str(),
            group_title(entry),
        ]
        .into_iter()
        .any(|text| text.to_lowercase().contains(query))
}

fn group_key(entry: &Entry) -> GroupKey {
    entry.episode.group.as_ref().map_or_else(
        || GroupKey::Video(entry.episode.bvid.clone()),
        |group| GroupKey::Album(group.kind, group.id),
    )
}

fn group_title(entry: &Entry) -> &str {
    entry
        .episode
        .group
        .as_ref()
        .map_or(&entry.episode.video_title, |group| group.title.as_str())
}

fn episode_title(entry: &Entry) -> &str {
    if entry.episode.title.is_empty() {
        &entry.episode.video_title
    } else {
        &entry.episode.title
    }
}

fn episode_order(entry: &Entry) -> (u32, u32) {
    (
        entry.episode.group.as_ref().map_or(0, |group| group.order),
        entry.episode.part.get(),
    )
}

pub(crate) fn restore_cached_playlist(
    key: &Key,
    order: media_core::playlist::Order,
    cx: &gpui_kit::App,
) -> Option<media_core::playlist::Playlist<Key>> {
    let queue = downloads::global(cx).read(cx);
    let group = group_key(queue.get(key)?);
    let mut entries = queue
        .entries()
        .ok()?
        .iter()
        .filter(|entry| {
            OfflineTab::Cached.includes(entry)
                && entry.options.kind() == key.kind
                && group_key(entry) == group
        })
        .filter(|entry| {
            matches!(
                queue.media_availability(&entry.key()),
                Some(MediaAvailability::Available { .. })
            )
        })
        .collect::<Vec<_>>();
    entries.sort_by_key(|entry| episode_order(entry));
    let index = entries.iter().position(|entry| entry.has_key(key))?;
    let keys = entries.into_iter().map(Entry::key).collect();
    media_core::playlist::Playlist::new(keys, index, order)
}

fn cache_folder_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "在访达中打开"
    } else if cfg!(target_os = "windows") {
        "在文件资源管理器中打开"
    } else {
        "在文件管理器中打开"
    }
}

fn flow() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}

fn time(millis: u64) -> String {
    page::duration_label(Duration::from_millis(millis))
}
