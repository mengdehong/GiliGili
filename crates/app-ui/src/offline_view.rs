use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs,
    num::NonZeroU64,
    path::PathBuf,
    rc::Rc,
};

use app_core::{
    download::GroupKind,
    links::Bvid,
    offline::{Entry, Key, Kind, MediaAvailability, Metadata, State, UpdateKind},
};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, Div, Entity, FontWeight, ObjectFit, PathPromptOptions,
    PromptLevel, Subscription, Window,
    base::input::{InputEvent, InputState},
    component::{
        Disableable, Selectable, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div, img,
    prelude::*,
    px, relative, rgb,
};

use crate::{
    MainView, PageContent, downloads,
    ui::{self, Palette},
};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Tab {
    #[default]
    Cached,
    Queue,
}

pub struct CachePage {
    query: Entity<InputState>,
    tab: Tab,
    selection: BTreeSet<Key>,
    inspect: Option<Key>,
    _events: [Subscription; 2],
}

impl CachePage {
    pub fn new(window: &mut Window, cx: &mut Context<MainView>) -> Rc<RefCell<Self>> {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("搜索离线缓存"));
        let changed = cx.subscribe(&query, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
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
                page.selection
                    .retain(|key| queue.get(key).is_some_and(|entry| tab.includes(entry)));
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
                tab: Tab::Cached,
                selection: BTreeSet::new(),
                inspect: None,
                _events: [changed, queue],
            })
        })
    }

    pub fn show_queue(&mut self) {
        self.set_tab(Tab::Queue);
    }

    fn set_tab(&mut self, tab: Tab) {
        if self.tab != tab {
            self.tab = tab;
            self.selection.clear();
            self.inspect = None;
        }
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

impl Tab {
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
    pub(crate) fn offline(&self) -> &Rc<RefCell<CachePage>> {
        match &self.current_page().expect("offline page is active").content {
            PageContent::Offline(page) => page,
            _ => unreachable!(),
        }
    }

    pub fn offline_page(&self, palette: Palette, cx: &Context<Self>) -> AnyElement {
        let entity = downloads::global(cx);
        let queue = entity.read(cx);
        let entries = match queue.entries() {
            Ok(entries) => entries,
            Err(message) if queue.opening() => {
                return ui::notice(palette, message, None).into_any_element();
            }
            Err(error) => {
                return ui::notice(palette, "无法打开离线缓存", Some(error)).into_any_element();
            }
        };
        let tab = self.offline().borrow().tab;
        let query = self
            .offline()
            .borrow()
            .query
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let visible = entries
            .iter()
            .filter(|entry| tab.includes(entry) && matches_query(entry, &query))
            .collect::<Vec<_>>();
        let keys = visible
            .iter()
            .map(|entry| entry.key())
            .collect::<BTreeSet<_>>();
        let selected = self
            .offline()
            .borrow()
            .selection
            .iter()
            .cloned()
            .collect::<Vec<_>>();
        let select_all = !keys.is_empty() && keys.is_subset(&self.offline().borrow().selection);
        let cached = entries
            .iter()
            .filter(|entry| entry.state == State::Complete)
            .count();
        let busy = queue.refreshing();
        let list = if visible.is_empty() {
            let message = match (query.is_empty(), tab) {
                (false, _) => "没有匹配的缓存",
                (true, Tab::Cached) => "暂无已缓存媒体",
                (true, Tab::Queue) => "下载队列为空",
            };
            ui::notice(palette, message, None)
        } else if tab == Tab::Queue {
            div().flex().flex_col().gap_2().children(
                visible
                    .iter()
                    .map(|entry| self.cache_row(entry, &[], None, busy, palette, cx)),
            )
        } else {
            let mut groups: BTreeMap<(GroupKey, Kind), Vec<&Entry>> = BTreeMap::new();
            for entry in visible {
                groups
                    .entry((group_key(entry), entry.options.kind()))
                    .or_default()
                    .push(entry);
            }
            div()
                .flex()
                .flex_col()
                .gap_4()
                .children(groups.into_iter().map(|((group, kind), rows)| {
                    let mut episodes = entries
                        .iter()
                        .filter(|entry| {
                            entry.state == State::Complete
                                && entry.options.kind() == kind
                                && group_key(entry) == group
                        })
                        .collect::<Vec<_>>();
                    episodes.sort_by_key(|entry| episode_order(entry));
                    let playlist = episodes.iter().map(|entry| entry.key()).collect::<Vec<_>>();
                    let title = group_title(rows[0]);
                    let shown = rows
                        .iter()
                        .map(|entry| entry.key())
                        .collect::<BTreeSet<_>>();
                    let header =
                        flow()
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
                            )
                            .when(rows.len() > 1, |header| {
                                header.child(
                                    Button::new(format!(
                                        "select-cache-group-{}-{kind:?}",
                                        rows[0].episode.cid
                                    ))
                                    .ghost()
                                    .small()
                                    .label("选择本组")
                                    .selected(shown.is_subset(&self.offline().borrow().selection))
                                    .on_click(cx.listener(
                                        move |view, _, _, cx| view.select_cache(&shown, cx),
                                    )),
                                )
                            });
                    div().flex().flex_col().gap_2().child(header).children(
                        episodes
                            .into_iter()
                            .filter(|entry| matches_query(entry, &query))
                            .map(|entry| {
                                let media = queue.media_availability(&entry.key());
                                self.cache_row(entry, &playlist, media, busy, palette, cx)
                            }),
                    )
                }))
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                flow()
                    .child(
                        Button::new("cached-tab")
                            .label(format!("已缓存 · {cached}"))
                            .selected(tab == Tab::Cached)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.offline().borrow_mut().set_tab(Tab::Cached);
                                downloads::global(cx).update(cx, |queue, cx| queue.check_media(cx));
                            })),
                    )
                    .child(
                        Button::new("downloading-tab")
                            .label(format!("下载任务 · {}", entries.len() - cached))
                            .selected(tab == Tab::Queue)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.offline().borrow_mut().show_queue();
                                cx.notify();
                            })),
                    )
                    .child(
                        Input::new(&self.offline().borrow().query)
                            .cleanable(true)
                            .w(px(240.)),
                    )
                    .when(tab == Tab::Cached && cached > 0, |row| {
                        row.child(
                            Button::new("recheck-cache-files")
                                .ghost()
                                .label(if queue.checking_media() {
                                    "正在检查文件…"
                                } else {
                                    "重新检查文件"
                                })
                                .disabled(queue.checking_media())
                                .on_click(|_, _, cx| {
                                    downloads::global(cx)
                                        .update(cx, |queue, cx| queue.check_media(cx));
                                }),
                        )
                    }),
            )
            .child(
                flow()
                    .child(
                        Button::new("select-all-cache")
                            .ghost()
                            .label(if select_all { "取消全选" } else { "全选" })
                            .disabled(keys.is_empty())
                            .on_click(
                                cx.listener(move |view, _, _, cx| view.select_cache(&keys, cx)),
                            ),
                    )
                    .when(!selected.is_empty(), |actions| {
                        actions
                            .child(div().text_sm().child(format!("已选 {} 项", selected.len())))
                            .when(tab == Tab::Cached, |actions| {
                                actions.child(self.update_menu(
                                    "batch-cache-update",
                                    "批量更新",
                                    selected.clone(),
                                    busy,
                                ))
                            })
                            .child(
                                Button::new("batch-cache-delete")
                                    .danger()
                                    .label("删除所选")
                                    .disabled(busy)
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.confirm_cache_removal(selected.clone(), window, cx);
                                    })),
                            )
                    }),
            )
            .children(queue.notice.as_ref().map(|notice| {
                div()
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(notice.clone())
            }))
            .child(list)
            .into_any_element()
    }

    fn select_cache(&mut self, keys: &BTreeSet<Key>, cx: &mut Context<Self>) {
        let selected = &mut self.offline().borrow_mut().selection;
        if keys.is_subset(selected) {
            selected.retain(|key| !keys.contains(key));
        } else {
            selected.extend(keys.iter().cloned());
        }
        cx.notify();
    }

    fn cache_row(
        &self,
        entry: &Entry,
        playlist: &[Key],
        media: Option<MediaAvailability>,
        busy: bool,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let key = entry.key();
        let cached = entry.state == State::Complete;
        let selected = self.offline().borrow().selection.contains(&key);
        let title = if entry.episode.title.is_empty() {
            entry.episode.video_title.clone()
        } else {
            entry.episode.title.clone()
        };
        let id = format!("{}-{}-{:?}", key.bvid, key.cid, key.kind);
        let inspect = self.offline().borrow().inspect.as_ref() == Some(&key);
        let action = match entry.state {
            State::Complete => matches!(media, Some(MediaAvailability::Available { .. }))
                .then_some(match key.kind {
                    Kind::Video => "播放",
                    Kind::Audio => "播放音频",
                }),
            State::Downloading => Some("暂停"),
            State::Queued => Some("优先下载"),
            State::Paused | State::Failed(_) => Some("继续下载"),
            State::Removing | State::DeleteFailed(_) => None,
        };
        let play = || {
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
        let progress = if cached {
            let status = match media {
                Some(MediaAvailability::Available { bytes: total }) => {
                    format!("完成 · {}", bytes(total))
                }
                Some(MediaAvailability::Incomplete) => "文件缺失或不完整".into(),
                Some(MediaAvailability::ReadError(_)) => "无法读取缓存文件".into(),
                None => "正在检查文件…".into(),
            };
            format!(
                "{status} · 已播 {} / {}",
                time(entry.position_ms),
                time(entry.episode.duration_ms)
            )
        } else {
            let phase = match &entry.state {
                State::Queued => "排队".into(),
                State::Downloading => "下载中".into(),
                State::Paused => "已暂停".into(),
                State::Failed(error) => format!("失败 · {error}"),
                State::Removing => "正在取消".into(),
                State::DeleteFailed(error) => format!("删除失败 · {error}"),
                State::Complete => unreachable!(),
            };
            let size = format!(
                "{phase} · {} / {}",
                bytes(entry.progress.bytes),
                entry.progress.total.map_or_else(|| "待获取".into(), bytes)
            );
            match fraction {
                Some(fraction) => format!("{size} · {:.1}%", fraction * 100.),
                None => size,
            }
        };
        let directory = entry.directory();
        let app = crate::application(cx);
        div()
            .id(id.clone())
            .flex()
            .flex_col()
            .gap_2()
            .rounded_lg()
            .border_1()
            .border_color(rgb(if selected {
                palette.accent
            } else {
                palette.border
            }))
            .bg(rgb(palette.surface))
            .p_3()
            .child(
                flow()
                    .child(
                        Button::new("select")
                            .outline()
                            .small()
                            .label(if selected { "已选" } else { "选择" })
                            .selected(selected)
                            .on_click(cx.listener({
                                let key = key.clone();
                                move |view, _, _, cx| {
                                    view.select_cache(&BTreeSet::from([key.clone()]), cx)
                                }
                            })),
                    )
                    .when(cached, |row| {
                        row.child(
                            cache_cover(app.offline().cover(entry), ObjectFit::Cover)
                                .w(px(88.))
                                .h(px(50.))
                                .rounded_md(),
                        )
                    })
                    .child(
                        div()
                            .id("entry")
                            .flex_1()
                            .min_w(px(132.))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .when(action.is_some(), |row| {
                                row.cursor_pointer().on_click(play())
                            })
                            .child(div().font_weight(FontWeight::MEDIUM).child(
                                if key.kind == Kind::Audio {
                                    format!("{title} · 音频")
                                } else {
                                    title
                                },
                            ))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(palette.muted))
                                    .child(progress),
                            )
                            .when(!cached && fraction.is_some(), |row| {
                                row.child(
                                    div()
                                        .h(px(3.))
                                        .max_w(px(360.))
                                        .w_full()
                                        .bg(rgb(palette.border))
                                        .rounded_full()
                                        .child(
                                            div()
                                                .h_full()
                                                .w(relative(fraction.unwrap()))
                                                .bg(rgb(palette.accent))
                                                .rounded_full(),
                                        ),
                                )
                            }),
                    )
                    .children(action.map(|label| {
                        Button::new("cache-action")
                            .small()
                            .label(label)
                            .on_click(play())
                    }))
                    .when(media == Some(MediaAvailability::Incomplete), |row| {
                        let key = key.clone();
                        row.child(
                            Button::new("retry-cache")
                                .small()
                                .label("重新下载")
                                .disabled(busy)
                                .on_click(move |_, _, cx| {
                                    downloads::global(cx).update(cx, |queue, cx| {
                                        queue.retry_cached(&key, cx);
                                    });
                                }),
                        )
                    })
                    .when(cached, |row| {
                        row.child(
                            Button::new("inspect-cache")
                                .small()
                                .ghost()
                                .label(if inspect {
                                    "收起空降片段"
                                } else {
                                    "空降片段"
                                })
                                .on_click(cx.listener({
                                    let key = key.clone();
                                    move |view, _, _, cx| {
                                        let mut page = view.offline().borrow_mut();
                                        page.inspect = (page.inspect.as_ref() != Some(&key))
                                            .then(|| key.clone());
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(
                            Button::new("cache-folder")
                                .small()
                                .ghost()
                                .label("打开文件夹")
                                .on_click(move |_, _, cx| cx.open_with_system(&directory)),
                        )
                        .child(self.update_menu(
                            format!("cache-update-{id}"),
                            "更新",
                            vec![key.clone()],
                            busy,
                        ))
                    })
                    .child(
                        Button::new("delete-cache")
                            .small()
                            .ghost()
                            .disabled(busy || entry.state == State::Removing)
                            .label(if cached || matches!(entry.state, State::DeleteFailed(_)) {
                                "删除"
                            } else {
                                "取消任务"
                            })
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.confirm_cache_removal(vec![key.clone()], window, cx)
                            })),
                    ),
            )
            .when(inspect, |row| {
                row.child(metadata_details(app.offline().metadata(entry), palette))
            })
    }

    fn update_menu(
        &self,
        id: impl Into<gpui_kit::ElementId>,
        label: &'static str,
        keys: Vec<Key>,
        busy: bool,
    ) -> impl IntoElement {
        Button::new(id)
            .ghost()
            .small()
            .label(label)
            .disabled(busy)
            .dropdown_menu(move |mut menu, _, _| {
                let all = keys.clone();
                menu = menu.item(
                    PopupMenuItem::new("更新全部资料").on_click(move |_, _, cx| {
                        downloads::global(cx)
                            .update(cx, |queue, cx| queue.refresh(&all, &UpdateKind::ALL, cx));
                    }),
                );
                for kind in UpdateKind::ALL {
                    let keys = keys.clone();
                    menu = menu.item(
                        PopupMenuItem::new(format!("更新{}", kind.label())).on_click(
                            move |_, _, cx| {
                                downloads::global(cx)
                                    .update(cx, |queue, cx| queue.refresh(&keys, &[kind], cx));
                            },
                        ),
                    );
                }
                menu
            })
    }

    fn confirm_cache_removal(
        &mut self,
        keys: Vec<Key>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("删除 {} 项离线缓存？", keys.len()),
            Some("下载任务和本地文件将一并删除。"),
            &["删除", "取消"],
            cx,
        );
        cx.spawn(async move |_, cx| {
            if answer.await.ok() == Some(0) {
                let _ = cx.update(|cx| {
                    downloads::global(cx).update(cx, |queue, cx| queue.remove(keys, cx))
                });
            }
        })
        .detach();
    }

    pub fn cache_path_controls(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let editor = &self.maintenance.cache_path;
        let queue = downloads::global(cx);
        let root = queue.read(cx).root().cloned();
        let location = root.as_ref().map_or_else(
            |error| (*error).to_owned(),
            |path| path.display().to_string(),
        );
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(location),
            )
            .child(
                flow()
                    .justify_end()
                    .child(Button::new("pick-cache-path").label("选择目录").on_click(
                        cx.listener(|view, _, window, cx| view.pick_cache_path(window, cx)),
                    ))
                    .child(
                        Button::new("edit-cache-path")
                            .label("输入路径")
                            .selected(editor.editing)
                            .on_click(cx.listener(|view, _, window, cx| {
                                let editor = &mut view.maintenance.cache_path;
                                editor.editing = !editor.editing;
                                if editor.editing
                                    && let Ok(path) = downloads::global(cx).read(cx).root()
                                {
                                    let value = path.display().to_string();
                                    editor
                                        .input
                                        .update(cx, |input, cx| input.set_value(value, window, cx));
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("reset-cache-path")
                            .label("恢复默认")
                            .disabled(self.settings.offline_cache_path.is_none())
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.set_cache_path(None, window, cx)
                            })),
                    )
                    .children(root.ok().map(|path| {
                        let open = path.clone();
                        flow()
                            .child(Button::new("open-cache-path").label("打开路径").on_click(
                                cx.listener(move |view, _, _, cx| {
                                    match fs::create_dir_all(&open) {
                                        Ok(()) => cx.open_with_system(&open),
                                        Err(error) => {
                                            view.maintenance.cache_path.notice =
                                                Some(error.to_string())
                                        }
                                    }
                                    cx.notify();
                                }),
                            ))
                            .child(Button::new("copy-cache-path").label("复制路径").on_click(
                                cx.listener(move |view, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        path.display().to_string(),
                                    ));
                                    view.maintenance.cache_path.notice =
                                        Some("已复制缓存路径。".into());
                                    cx.notify();
                                }),
                            ))
                    })),
            )
            .when(editor.editing, |column| {
                column.child(
                    flow()
                        .justify_end()
                        .child(Input::new(&editor.input).w(px(360.)).max_w_full())
                        .child(
                            Button::new("apply-cache-path")
                                .secondary()
                                .outline()
                                .label("应用路径")
                                .on_click(cx.listener(|view, _, window, cx| {
                                    let path = PathBuf::from(
                                        view.maintenance.cache_path.input.read(cx).value().trim(),
                                    );
                                    view.set_cache_path(Some(path), window, cx);
                                })),
                        ),
                )
            })
            .children(editor.notice.as_ref().map(|notice| {
                div()
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(notice.clone())
            }))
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

fn episode_order(entry: &Entry) -> (u32, u32) {
    (
        entry.episode.group.as_ref().map_or(0, |group| group.order),
        entry.episode.part.get(),
    )
}

fn flow() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}

fn bytes(value: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = MIB * 1024;
    if value >= GIB {
        format!("{:.2} GiB", value as f64 / GIB as f64)
    } else if value >= MIB {
        format!("{:.1} MiB", value as f64 / MIB as f64)
    } else if value >= 1024 {
        format!("{:.1} KiB", value as f64 / 1024.)
    } else {
        format!("{value} B")
    }
}

fn time(millis: u64) -> String {
    let seconds = millis / 1000;
    let minutes = seconds / 60;
    if minutes >= 60 {
        format!("{}:{:02}:{:02}", minutes / 60, minutes % 60, seconds % 60)
    } else {
        format!("{minutes:02}:{:02}", seconds % 60)
    }
}
