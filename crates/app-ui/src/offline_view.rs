use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    time::Duration,
};

use app_core::{
    list::Progress,
    offline::{Entry, Key, Kind, MediaAvailability, Metadata, State, UpdateKind},
};
use gpui_kit::{
    Anchor, AnyElement, Context, Div, ElementId, Entity, FontWeight, ObjectFit, ScrollHandle,
    Subscription, Window,
    accesskit::Role,
    assets::IconName,
    base::input::{InputEvent, InputState},
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, relative, rgb,
};

use ui_downloads::{
    cache::{GroupKey, episode_order, group_key},
    cache_cover,
};

use crate::{
    MainView, PageContent, downloads,
    mine::MineSubpage,
    navigation::{Library, MineTab, Page, Subpage},
    ui::{
        self, ConfirmAction, Palette,
        page::{self, MediaLayout},
    },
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
    layout: MediaLayout,
    _events: [Subscription; 3],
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
            let downloads = downloads::global(cx);
            let owner = page.clone();
            let progress =
                cx.subscribe(&downloads, move |view, _, _: &downloads::ProgressChanged, cx| {
                    if let Some(active) = view.offline()
                        && owner.upgrade().is_some_and(|page| Rc::ptr_eq(&page, active))
                        && active.borrow().tab == OfflineTab::Queue
                    {
                        cx.notify();
                    }
                });
            let page = page.clone();
            let queue =
                cx.observe(&downloads, move |view, queue, cx| {
                    let Some(cache) = page.upgrade() else { return };
                    let mut page = cache.borrow_mut();
                    let queue = queue.read(cx);
                    let tab = page.tab;
                    if let Some(selection) = &mut page.selection {
                        selection.retain(|key| queue.get(key).is_some_and(|entry| tab.includes(entry)));
                    }
                    if page.inspect.as_ref().is_some_and(|key| {
                        queue.get(key).is_none_or(|entry| entry.state != State::Complete)
                    }) {
                        page.inspect = None;
                    }
                    if view.offline().is_some_and(|active| Rc::ptr_eq(active, &cache)) {
                        cx.notify();
                    }
                });
            RefCell::new(Self {
                query,
                tab: OfflineTab::default(),
                selection: None,
                inspect: None,
                layout: MediaLayout::default(),
                _events: [changed, queue, progress],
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

impl OfflineTab {
    fn includes(self, entry: &Entry) -> bool {
        (self == Self::Cached) == (entry.state == State::Complete)
    }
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

    fn offline(&self) -> Option<&Rc<RefCell<CachePage>>> {
        match &self.current_page()?.content {
            PageContent::Offline(page) => Some(page),
            _ => None,
        }
    }

    pub fn offline_page(
        &self,
        scroll: &ScrollHandle,
        width: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(cache) = self.offline() else {
            return div().into_any_element();
        };
        let cache = cache.borrow();
        let mut toolbar = page::LibraryToolbar {
            search: Some(page::search_input(&cache.query, cx)),
            ..page::LibraryToolbar::default()
        };
        let header = page::PageHeader::new(Library::Offline.label(), palette);
        let content = div().id("offline-items").flex().flex_col().gap_3();
        let entity = downloads::global(cx);
        let queue = entity.read(cx);
        let entries = match queue.entries() {
            Ok(entries) => entries,
            Err(message) if queue.opening() => {
                return ui::notice(palette, message, None).into_any_element();
            }
            Err(error) => {
                return page::PageLayout::library(
                    scroll,
                    header.library_toolbar(toolbar),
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
            ("cached-tab", OfflineTab::Cached, format!("已缓存 · {cached}")),
            (
                "downloading-tab",
                OfflineTab::Queue,
                format!("下载任务 · {}", entries.len() - cached),
            ),
        ];
        let mut header = header.filter(page::underline_tabs("offline-tabs").children(
            tabs.into_iter().map(|(id, target, label)| {
                page::underline_tab(id, label, tab == target, palette).on_click(cx.listener(
                    move |view, _, window, cx| {
                        view.open_subpage(Subpage::Mine(MineSubpage::Offline(target)), window, cx);
                    },
                ))
            }),
        ));
        if tab == OfflineTab::Cached {
            toolbar.view = Some(
                cache
                    .layout
                    .switch("cache-view", palette, cx, |view, layout, cx| {
                        let Some(page) = view.current_page() else { return };
                        let PageContent::Offline(cache) = &page.content else {
                            return;
                        };
                        let mut cache = cache.borrow_mut();
                        if cache.tab == OfflineTab::Cached && cache.layout != layout {
                            cache.layout = layout;
                            page.reset_scroll();
                            cx.notify();
                        }
                    })
                    .into_any_element(),
            );
        }
        let selecting = cache.selection.is_some();
        toolbar.batch =
            Some(page::batch_button("toggle-cache-selection", selecting, palette, cx).on_click(
                cx.listener(|view, _, _, cx| {
                    let Some(page) = view.offline() else {
                        return;
                    };
                    let mut page = page.borrow_mut();
                    page.selection = page.selection.is_none().then(BTreeSet::new);
                    cx.notify();
                }),
            ));
        if tab == OfflineTab::Cached {
            let checking = queue.checking_media();
            toolbar.more = Some(
                page::more_button("offline-more")
                    .h(ui::browse::CONTROL_HEIGHT)
                    .disabled(cached == 0)
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        menu.item(
                            PopupMenuItem::new(if checking {
                                "正在检查文件…"
                            } else {
                                "重新检查文件"
                            })
                            .icon(IconName::RefreshCw)
                            .disabled(checking)
                            .on_click(|_, _, cx| {
                                downloads::global(cx).update(cx, |queue, cx| queue.check_media(cx))
                            }),
                        )
                    })
                    .into_any_element(),
            );
        }
        header = header.library_toolbar(toolbar);

        let query = cache.query.read(cx).value().trim().to_lowercase();
        let visible = entries
            .iter()
            .filter(|entry| tab.includes(entry) && matches_query(entry, &query))
            .collect::<Vec<_>>();
        if let Some(selection) = &cache.selection {
            header = header.batch(Self::cache_batch_actions(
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
                    .map(|entry| self.download_row(&cache, entry, queue.refreshing(), palette, cx)),
            )
        } else {
            self.cached_groups(&cache, entries, &query, width, palette, cx)
        };
        let notices = [queue.notice.as_deref(), queue.cache_refresh_notice()];
        page::PageLayout::library(
            scroll,
            header,
            content
                .children(notices.into_iter().flatten().map(|notice| {
                    div().text_sm().text_color(rgb(palette.muted)).child(notice.to_owned())
                }))
                .child(list),
        )
        .render()
        .into_any_element()
    }

    fn cached_groups(
        &self,
        cache: &CachePage,
        entries: &[Entry],
        query: &str,
        width: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let selection = cache.selection.as_ref();
        let mut groups: BTreeMap<(GroupKey, Kind), Vec<&Entry>> = BTreeMap::new();
        for entry in entries.iter().filter(|entry| OfflineTab::Cached.includes(entry)) {
            groups
                .entry((group_key(entry), entry.options.kind()))
                .or_default()
                .push(entry);
        }
        let items = || cache.layout.items(width, &self.settings);
        let scale = self.settings.scale();
        let metrics = ui::MediaRow::new(width / scale, scale);
        let mut sections = div().flex().flex_col().gap_3();
        let mut singles: Option<Div> = None;
        for mut episodes in groups.into_values() {
            episodes.sort_by_key(|entry| episode_order(entry));
            let shown = episodes
                .iter()
                .copied()
                .filter(|entry| matches_query(entry, query))
                .collect::<Vec<_>>();
            let Some(&first) = shown.first() else { continue };
            let playlist = episodes.iter().map(|entry| entry.key()).collect::<Vec<_>>();
            let title = group_title(first);
            let show_heading =
                episodes.len() > 1 || first.episode.group.is_some() || title != episode_title(first);
            if !show_heading {
                singles = Some(
                    singles
                        .take()
                        .unwrap_or_else(items)
                        .child(self.cached_row(cache, first, &playlist, metrics, palette, cx)),
                );
                continue;
            }
            sections = sections.children(singles.take().map(|items| cache_section("单集缓存", items)));
            let heading = ui::settings::action_flow()
                .px_2()
                .py_1()
                .children(selection.filter(|_| episodes.len() > 1).map(|selection| {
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
                }))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title.to_owned()))
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(palette.muted))
                        .child(format!("{} 集", episodes.len())),
                );
            let rows = items().children(
                shown
                    .into_iter()
                    .map(|entry| self.cached_row(cache, entry, &playlist, metrics, palette, cx)),
            );
            sections = sections.child(div().flex().flex_col().child(heading).child(rows));
        }
        sections.children(singles.map(|items| cache_section("单集缓存", items)))
    }

    fn cache_batch_actions(
        visible: &[&Entry],
        selection: &BTreeSet<Key>,
        tab: OfflineTab,
        busy: bool,
        palette: Palette,
        cx: &Context<Self>,
    ) -> page::BatchBar {
        let keys = visible.iter().map(|entry| entry.key()).collect();
        let disabled = selection.is_empty() || busy;
        let selected = selection.iter().cloned().collect::<Vec<_>>();
        let select_all = Self::cache_group_checkbox("select-all-cache", "全选", keys, selection, cx);
        let done = page::batch_done("finish-cache-selection").on_click(cx.listener(|view, _, _, cx| {
            if let Some(page) = view.offline() {
                page.borrow_mut().selection = None;
                cx.notify();
            }
        }));
        let bar = page::BatchBar::new(palette, select_all, selection.len(), done).when(
            tab == OfflineTab::Cached,
            |bar| {
                let keys = selected.clone();
                bar.action(
                    page::batch_action("batch-cache-update", IconName::RefreshCw, "更新资料")
                        .dropdown_caret(true)
                        .disabled(disabled)
                        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                            refresh_items(menu, &keys)
                        }),
                )
            },
        );
        bar.remove(
            page::batch_remove("batch-cache-delete", "删除", palette, cx)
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
        let Some(page) = self.offline() else {
            return;
        };
        let mut page = page.borrow_mut();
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

    fn cached_row(
        &self,
        cache: &CachePage,
        entry: &Entry,
        playlist: &[Key],
        metrics: ui::MediaRow,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let key = entry.key();
        let layout = cache.layout;
        let queue = downloads::global(cx).read(cx);
        let media = queue.media_availability(&key);
        let busy = queue.refreshing();
        let inspect = cache.inspect.as_ref() == Some(&key);
        let title = episode_title(entry);
        let app = crate::application(cx);
        let (status, bytes) = match media {
            Some(MediaAvailability::Available { bytes }) => (None, Some(bytes)),
            Some(MediaAvailability::Incomplete) => (Some("文件缺失或不完整"), None),
            Some(MediaAvailability::ReadError(_)) => (Some("无法读取缓存文件"), None),
            None => (Some("正在检查文件…"), None),
        };
        let subtitle = [
            (key.kind == Kind::Audio).then_some("音频".to_owned()),
            status.map(str::to_owned),
            (entry.position_ms > 0).then(|| format!("已播 {}", time(entry.position_ms))),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let cover = page::thumbnail(
            cache_cover(app.offline().cover(entry), ObjectFit::Cover),
            Some(Duration::from_millis(entry.episode.duration_ms)),
            Some(Progress::Elapsed(Duration::from_millis(entry.position_ms))),
            palette,
        );
        let row = page::VideoRow::new(
            format!("{}-{}-{:?}", key.bvid, key.cid, key.kind),
            layout,
            metrics,
            palette,
        );
        let content = row.content(title, &subtitle, Some(cover));
        let selecting = cache.selection.is_some();
        let actions = (!selecting).then(|| {
            let directory = entry.directory();
            let remove = key.clone();
            page::RowActions::default()
                .when(media == Some(MediaAvailability::Incomplete), |actions| {
                    let key = key.clone();
                    actions.child(
                        page::icon_button("retry-cache", IconName::Download, "重新下载")
                            .disabled(busy)
                            .on_click(move |_, _, cx| {
                                downloads::global(cx)
                                    .update(cx, |queue, cx| queue.retry_cached(&key, cx))
                            }),
                    )
                })
                .child(
                    page::icon_button("cache-folder", IconName::FolderOpen, cache_folder_label())
                        .on_click(move |_, _, cx| cx.open_with_system(&directory)),
                )
                .child(self.cache_row_menu(entry, inspect, busy, cx))
                .child(
                    page::icon_button("remove-cache", IconName::Trash, "删除离线缓存")
                        .disabled(busy)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.confirm_cache_removal(vec![remove.clone()], window, cx);
                        })),
                )
        });
        let selection = cache.selection.as_ref().map(|selection| {
            let checked = selection.contains(&key);
            let key = key.clone();
            page::RowSelection::new(
                format!("选择 {title}"),
                checked,
                false,
                cx.listener(move |view, &checked: &bool, _, cx| {
                    view.select_cache([key.clone()], checked, cx);
                }),
            )
        });
        let row = row
            .metadata(bytes.map(ui::format_bytes))
            .selection(selection)
            .actions(actions)
            .render(content)
            .when(bytes.is_some() && !selecting, |row| {
                let playlist = playlist.to_vec();
                row.role(Role::Link)
                    .aria_label(title.to_owned())
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .focus_visible(move |row| row.bg(rgb(palette.hover)).text_color(rgb(palette.accent)))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.open_cached(key.clone(), playlist.clone(), window, cx)
                    }))
            });
        div().min_w_0().flex().flex_col().child(row).when(inspect, |row| {
            row.child(metadata_details(app.offline().metadata(entry), palette))
        })
    }

    fn cache_entry_checkbox(
        cache: &CachePage,
        entry: &Entry,
        cx: &Context<Self>,
    ) -> Option<(Checkbox, bool)> {
        let selection = cache.selection.as_ref()?;
        let key = entry.key();
        let checked = selection.contains(&key);
        Some((
            Checkbox::new("select")
                .small()
                .accessibility_label(format!("选择 {}", episode_title(entry)))
                .checked(checked)
                .on_click(cx.listener(move |view, checked: &bool, _, cx| {
                    view.select_cache([key.clone()], *checked, cx);
                })),
            checked,
        ))
    }

    fn download_row(
        &self,
        cache: &CachePage,
        entry: &Entry,
        busy: bool,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let key = entry.key();
        let selection = Self::cache_entry_checkbox(cache, entry, cx);
        let checked = selection.as_ref().is_some_and(|(_, checked)| *checked);
        let action = match entry.state {
            State::Downloading => Some((IconName::Pause, "暂停")),
            State::Queued => Some((IconName::ArrowUp, "优先下载")),
            State::Paused | State::Failed(_) => Some((IconName::Download, "继续下载")),
            State::Complete | State::Removing | State::DeleteFailed(_) => None,
        };
        let activate = || {
            let key = key.clone();
            cx.listener(move |_, _, _, cx| {
                downloads::global(cx).update(cx, |queue, cx| queue.activate(&key, cx));
            })
        };
        let fraction = entry
            .progress
            .total
            .filter(|&total| total > 0)
            .map(|total| (entry.progress.bytes as f32 / total as f32).clamp(0., 1.));
        page::interactive_row(format!("{}-{}-{:?}", key.bvid, key.cid, key.kind), palette)
            .flex()
            .items_center()
            .gap_2()
            .min_h_11()
            .p_2()
            .when(checked, |row| row.bg(rgb(palette.selection)))
            .children(selection.map(|(checkbox, _)| checkbox))
            .child(
                div()
                    .id("entry")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .when(action.is_some(), |body| body.cursor_pointer().on_click(activate()))
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .flex_1()
                            .flex_col()
                            .gap_1()
                            .child(div().font_weight(FontWeight::MEDIUM).text_ellipsis().child(
                                match key.kind {
                                    Kind::Audio => format!("{} · 音频", episode_title(entry)),
                                    Kind::Video => episode_title(entry).to_owned(),
                                },
                            ))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(palette.muted))
                                    .child(download_status(entry, fraction)),
                            )
                            .children(fraction.map(|fraction| {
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
            .child(page::RowActions::default().child(self.cache_row_menu(entry, false, busy, cx)))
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
        let remove_label = if matches!(entry.state, State::DeleteFailed(_)) {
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
                                let Some(cache) = view.offline() else {
                                    return;
                                };
                                let mut cache = cache.borrow_mut();
                                cache.inspect =
                                    (cache.inspect.as_ref() != Some(&target)).then(|| target.clone());
                                cx.notify();
                            });
                        }),
                    );
                    return if busy {
                        menu.item(PopupMenuItem::new("更新缓存资料").disabled(true))
                    } else {
                        let key = key.clone();
                        menu.submenu("更新缓存资料", window, cx, move |menu, _, _| {
                            refresh_items(menu, std::slice::from_ref(&key))
                        })
                    };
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

    fn confirm_cache_removal(&mut self, keys: Vec<Key>, window: &mut Window, cx: &mut Context<Self>) {
        let answer = ui::confirm(
            window,
            cx,
            format!("删除 {} 项离线缓存？", keys.len()),
            Some("下载任务和本地文件将一并删除。".into()),
            ConfirmAction::Danger("删除"),
        );
        cx.spawn(async move |_, cx| {
            if answer.recv().await == Ok(true) {
                let _ =
                    cx.update(|cx| downloads::global(cx).update(cx, |queue, cx| queue.remove(keys, cx)));
            }
        })
        .detach();
    }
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
    let menu = menu.item(PopupMenuItem::new("更新全部资料").on_click(move |_, _, cx| {
        downloads::global(cx).update(cx, |queue, cx| {
            queue.refresh(
                downloads::RefreshRequest::CachePage { keys: &all, kinds: &UpdateKind::ALL },
                cx,
            )
        });
    }));
    UpdateKind::ALL.into_iter().fold(menu, |menu, kind| {
        let keys = keys.to_vec();
        menu.item(PopupMenuItem::new(format!("更新{}", kind.label())).on_click(move |_, _, cx| {
            downloads::global(cx).update(cx, |queue, cx| {
                queue.refresh(downloads::RefreshRequest::CachePage { keys: &keys, kinds: &[kind] }, cx)
            });
        }))
    })
}

fn cache_section(label: &'static str, rows: Div) -> Div {
    div()
        .flex()
        .flex_col()
        .child(div().px_2().py_1().font_weight(FontWeight::SEMIBOLD).child(label))
        .child(rows)
}

fn download_status(entry: &Entry, fraction: Option<f32>) -> String {
    let phase = match &entry.state {
        State::Complete => "已完成".into(),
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
        entry.progress.total.map_or_else(|| "待获取".into(), ui::format_bytes)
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

fn cache_folder_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "在访达中打开"
    } else if cfg!(target_os = "windows") {
        "在文件资源管理器中打开"
    } else {
        "在文件管理器中打开"
    }
}

fn time(millis: u64) -> String {
    page::duration_label(Duration::from_millis(millis))
}
