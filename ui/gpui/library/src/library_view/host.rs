use std::{rc::Rc, sync::Arc};
use app_core::list::{
    AddedOrder, ListAction, ListItem, ListKey, Progress, WatchLaterCleanup, WatchLaterFilter,
    WatchLaterTransfer,
};
use chrono::{Datelike, Local};
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, ObjectFit, RenderOnce, Stateful, WeakEntity, Window,
    accesskit::Role,
    component::{
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};
use nsh_core::{JsonValue, element::EngineContext};
use nsh_platform_gpui::{AppOptions, AppView, CacheOptions, NativeComponent, Root};
use ui_core::{
    services::CurrentSettings,
    snapshot::Read,
    watch_sync::{self, Status},
};
use ui_kit::{
    gallery::{CardMenu, CardRemoval, VideoCardMenu, VideoCreator},
    ui::{self, Palette, grid::Region, page::*},
};
use ui_nsh_widgets::library_list::{
    self as widgets, Action, Batch, Footer, Layout, Media, PageState, Toolbar,
};
use super::{Append, CardKey, Contents, LibraryEvent, LibraryList, LibraryView, actions::Change};

#[derive(Default)]
pub(super) struct HistoryGroups {
    day: Option<chrono::NaiveDate>,
    indexed: usize,
    groups: [Vec<usize>; 4],
}

fn entry_title(item: &ListItem) -> std::borrow::Cow<'_, str> {
    if matches!(item.key, Some(ListKey::History(_)))
        && let Some(app_core::links::LinkTarget::Video(link)) = &item.target
    {
        ui_core::playlist::history_title(&item.title, link.part)
    } else {
        std::borrow::Cow::Borrowed(&item.title)
    }
}

fn entry_subtitle(item: &ListItem) -> String {
    let mut subtitle = item.subtitle.clone();
    if let Some(progress) = progress_label(item.progress) {
        if !subtitle.is_empty() {
            subtitle.push_str(" · ");
        }
        subtitle.push_str(&progress);
    }
    subtitle
}

pub(super) fn preview_labels(item: &ListItem) -> (String, String) {
    (entry_title(item).into_owned(), entry_subtitle(item))
}

impl HistoryGroups {
    fn update(&mut self, items: &[ListItem], today: chrono::NaiveDate) {
        if self.day != Some(today) {
            *self = Self { day: Some(today), ..Default::default() };
        }
        for (index, item) in items.iter().enumerate().skip(self.indexed) {
            let day = item
                .viewed_at
                .map(|date| date.with_timezone(&Local).date_naive().num_days_from_ce());
            self.groups[widgets::date_group(today.num_days_from_ce(), day)].push(index);
        }
        self.indexed = items.len();
    }
}

#[derive(Clone, PartialEq)]
enum Content {
    Toolbar(Toolbar),
    Header(&'static str),
    Card(Media, Option<String>),
    State(PageState, bool),
    Footer(Footer),
}

#[derive(Clone)]
struct Scene {
    content: Content,
    palette: Palette,
    scale: f32,
    events: async_channel::Sender<(u64, Action)>,
    revision: u64,
}

struct Surface {
    owner: WeakEntity<LibraryView>,
    id: (&'static str, usize),
    scene: Scene,
}

struct Mounted {
    transport: Arc<dyn nsh_core::image::loader::Transport>,
    scene: Scene,
    app: Entity<AppView>,
}

mod content {
    use super::{Scene, Content, Action, PageState, widgets};
    use nsh_core::prelude::*;
    use ui_nsh_widgets::controls::{button, ButtonVariant};

    #[component]
    pub(super) fn Library() -> impl IntoElement {
        let Some(scene) = engine_context::<Scene>() else {
            return view();
        };
        let scale = scene.scale;
        let ctx = ui_kit::ui::nsh_host::provide_desktop_theme();
        let events = stored(scene.events.clone());
        let revision = scene.revision;
        let press = move |event| {
            let _ = events.with(|tx| tx.try_send((revision, event)));
        };
        match &scene.content {
            Content::Toolbar(tools) => tools.render(
                ctx,
                native("search").w(px(190. * scale)).h(px(32. * scale)),
                if tools.preview.is_some() {
                    view()
                        .w(px(70. * scale))
                        .h(px(30. * scale))
                        .child(native("arrows").size_full())
                } else {
                    view()
                        .w(px(138. * scale))
                        .h(px(32. * scale))
                        .child(native("accounts").size_full())
                },
                press,
            ),
            Content::Header(label) => widgets::date_header(label, scale),
            Content::Card(media, _) => {
                media.render(scale, native("cover").size_full(), view().absolute())
            }
            Content::State(state, guest) => {
                let extra = match state {
                    PageState::Error(_) => Some(("重试", Action::Retry)),
                    PageState::SignIn(_) if *guest => Some(("登录", Action::Login)),
                    _ => None,
                };
                state
                    .panel(ctx)
                    .h(px(185. * scale))
                    .flex_none()
                    .child(extra.map(|(title, event)| {
                        button(
                            ctx,
                            None,
                            title,
                            ButtonVariant::Outlined,
                            || false,
                            || false,
                            || true,
                            move || press(event),
                        )
                    }))
                    .child(
                        (matches!(state, PageState::SignIn(_)) && !guest)
                            .then(|| native("login").w(px(116. * scale)).h(px(34. * scale))),
                    )
            }
            Content::Footer(footer) => footer.render(ctx, move || press(Action::More)),
        }
    }
}

struct Slot {
    owner: WeakEntity<LibraryView>,
    kind: &'static str,
    cover: Option<String>,
}

impl NativeComponent for Slot {
    fn set_prop(&mut self, _: &str, _: Option<&JsonValue>, _: &mut Window, _: &mut App) {}
    fn takes_pointer(&self) -> bool {
        self.kind != "cover"
    }
    fn render(&mut self, _: &mut Window, cx: &mut App) -> Option<AnyElement> {
        if self.kind == "cover" {
            return Some(ui::cover(self.cover.as_ref(), ObjectFit::Cover).into_any_element());
        }
        self.owner
            .update(cx, |view, cx| match self.kind {
                "search" => library_search(&view.search, cx)
                    .disabled(view.actions.working())
                    .w_full()
                    .into_any_element(),
                "login" => {
                    ui_account::login_button("login-library", view.list.purpose(), cx, |view, _, cx| {
                        view.refresh_account(cx)
                    })
                    .into_any_element()
                }
                "arrows" => view.rail(cx).controls(div()).into_any_element(),
                _ => view.accounts(cx).into_any_element(),
            })
            .ok()
    }
}

impl Surface {
    fn mount(self, window: &mut Window, cx: &mut App) -> Mounted {
        let scene = self.scene;
        let transport = ui::nsh_host::desktop_image_transport(cx);
        let app = cx.new(|cx| {
            let options = AppOptions {
                context: EngineContext::default().with(scene.clone()),
                cache: CacheOptions::off(),
                transparent: true,
                ..Default::default()
            };
            let host =
                ui::nsh_host::DesktopTheme::new(scene.palette, scene.scale).view(options, window, cx);
            let host = if matches!(scene.content, Content::Card(..)) {
                host.hosted(window)
            } else {
                host.fit_content_height(window).overflow_visible()
            };
            for kind in ["cover", "login", "accounts", "arrows", "search"] {
                let owner = self.owner.clone();
                let cover = if let Content::Card(_, cover) = &scene.content {
                    cover.clone()
                } else {
                    None
                };
                host.register_component(
                    kind,
                    Rc::new(move |_| {
                        Box::new(Slot { owner: owner.clone(), kind, cover: cover.clone() })
                    }),
                );
            }
            host.load(nsh_platform_gpui::App::Rust(Root::of::<content::Library>()));
            host
        });
        Mounted { scene, app, transport }
    }
}

impl IntoElement for Surface {
    type Element = gpui_kit::gpui::ViewElement<Self>;
    fn into_element(self) -> Self::Element {
        Self::Element::new(self)
    }
}
impl RenderOnce for Surface {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        #[cfg(feature = "playback-test")]
        let toolbar = matches!(&self.scene.content,Content::Toolbar(t) if t.preview.is_none());
        let app = window.with_global_id(self.id.into(), |id, window| {
            window.with_element_state(id, |old: Option<Mounted>, window| {
                let mounted = old
                    .filter(|m| {
                        Arc::ptr_eq(&m.transport, &ui::nsh_host::desktop_image_transport(cx))
                            && m.scene.content == self.scene.content
                            && m.scene.palette == self.scene.palette
                            && m.scene.scale == self.scene.scale
                            && m.scene.revision == self.scene.revision
                            && m.scene.events.same_channel(&self.scene.events)
                    })
                    .unwrap_or_else(|| self.mount(window, cx));
                (mounted.app.clone(), mounted)
            })
        });
        #[cfg(feature = "playback-test")]
        if toolbar && cx.has_global::<ui_kit::gallery::probe::LibraryTools>() {
            return div()
                .w_full()
                .flex_none()
                .child(app.clone())
                .on_children_prepainted(move |_, _, cx| {
                    let mut tools = ui_kit::gallery::probe::LibraryTools::default();
                    app.read(cx).visit_element_bounds(|id, area| match id {
                        "library-selection-mode" => tools.batch = Some(area),
                        "library-view" => tools.list = Some(area),
                        _ => {}
                    });
                    *cx.global_mut::<ui_kit::gallery::probe::LibraryTools>() = tools;
                })
                .into_any_element();
        }
        app.into_any_element()
    }
}

fn card_input(index: usize, palette: Palette) -> Stateful<Div> {
    div()
        .size_full()
        .block_mouse_except_scroll()
        .id(("library-entry", index))
        .rounded_md()
        .hover(move |v| v.bg(palette.hover_fill().opacity(0.12)))
        .focus_visible(move |v| v.border_2().border_color(rgb(palette.accent)))
}

impl LibraryView {
    fn surface(&self, id: (&'static str, usize), content: Content, cx: &Context<Self>) -> Surface {
        Surface {
            owner: cx.weak_entity(),
            id,
            scene: Scene {
                content,
                palette: self.palette,
                scale: cx.global::<CurrentSettings>().0.scale(),
                revision: self.account_revision,
                events: self.events.clone(),
            },
        }
    }

    pub(super) fn handle(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if self.actions.working() {
            return;
        }
        let history = matches!(self.list, LibraryList::History);
        match action {
            Action::Filter(index) => {
                if history {
                    let category = index
                        .checked_sub(1)
                        .and_then(|i| self.history_categories.get(i))
                        .cloned();
                    if self.history_category == category {
                        return;
                    }
                    self.history_category = category;
                } else {
                    let filter = if index == 0 {
                        WatchLaterFilter::All
                    } else {
                        WatchLaterFilter::Unfinished
                    };
                    if self.watch_later.filter == filter {
                        return;
                    }
                    self.watch_later.filter = filter;
                }
                self.submit(cx);
            }
            Action::Sort => {
                self.watch_later.order = match self.watch_later.order {
                    AddedOrder::Newest => AddedOrder::Oldest,
                    AddedOrder::Oldest => AddedOrder::Newest,
                };
                self.submit(cx);
            }
            Action::Layout => {
                self.layout = if self.layout == MediaLayout::Grid {
                    MediaLayout::List
                } else {
                    MediaLayout::Grid
                };
                cx.notify();
            }
            Action::Batch => self.set_selection_mode(self.selection.is_none(), cx),
            Action::SelectLoaded => self.select_loaded(cx),
            Action::Delete => self.delete_selected(window, cx),
            Action::Transfer(moving) => self.choose_transfer(
                if moving {
                    WatchLaterTransfer::Move
                } else {
                    WatchLaterTransfer::Copy
                },
                window,
                cx,
            ),
            Action::Folder(index) => {
                if let Some(transfer) = &self.actions.transfer
                    && let Some(folder) = transfer.folders.get(index)
                {
                    self.transfer_to(folder.clone(), transfer.operation, window, cx);
                }
            }
            Action::Clear if history => self.change(Change::ClearHistory, window, cx),
            Action::Clear => self.change(Change::ClearLater(WatchLaterCleanup::All), window, cx),
            Action::ClearCompleted if history => self.delete_completed(window, cx),
            Action::ClearCompleted => {
                self.change(Change::ClearLater(WatchLaterCleanup::Completed), window, cx)
            }
            Action::ClearInvalid => {
                self.change(Change::ClearLater(WatchLaterCleanup::Invalid), window, cx)
            }
            Action::Pause(paused) => self.change(Change::PauseHistory(paused), window, cx),
            Action::RetrySync => self.refresh_history_status(cx),
            Action::Sync(value) => cx.emit(LibraryEvent::WatchSync(value)),
            Action::Play => self.play_list(ListAction::All, window, cx),
            Action::Reverse => self.play_list(ListAction::Reverse, window, cx),
            Action::Continue => self.play_list(ListAction::Continue, window, cx),
            Action::Audio => self.play_list(ListAction::Audio, window, cx),
            Action::All => cx.emit(LibraryEvent::ViewAll),
            Action::Retry => self.first_page(&[], cx),
            Action::More => self.retry_append(cx),
            Action::Login => ui_account::open_guest_login(self.list.purpose(), window, cx),
        }
    }

    fn sync(&self, cx: &Context<Self>) -> (String, bool, bool) {
        let status = watch_sync::status(cx);
        let disabled = matches!(status, Status::Incognito);
        let label = match status {
            Status::Incognito => "无痕模式 · 不同步进度".into(),
            Status::Off => "进度同步已关闭".into(),
            Status::Checking => "正在查询云端记录状态…".into(),
            Status::SignIn => "进度同步需要登录观看记录账号".into(),
            Status::Paused => "云端观看记录已暂停".into(),
            Status::On => "进度同步已开启".into(),
            Status::ShadowFailed(error) => format!("无法查询云端记录状态。{error}"),
            Status::ReportFailed(error) => format!("未能确认进度同步。{error}"),
        };
        (label, cx.global::<CurrentSettings>().0.watch_sync_enabled(), !disabled)
    }

    fn accounts(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        Button::new("history-login")
            .ghost()
            .label("切换同步账号")
            .dropdown_menu_with_anchor(gpui_kit::Anchor::TopCenter, move |mut menu, _, cx| {
                use app_core::accounts::{Purpose, Identity};
                use ui_core::accounts::AccountChanges;
                if let Ok(accounts) =
                    ui_core::services::application(cx).accounts().and_then(|s| s.accounts())
                {
                    for account in accounts {
                        menu = menu.item(menu_item(&view, account.name, false, move |_, window, cx| {
                            if let Err(error) =
                                ui_core::services::application(cx).accounts().and_then(|store| {
                                    AccountChanges::switch(
                                        store.as_ref(),
                                        Some(Purpose::History),
                                        Identity::Saved(account.mid),
                                        cx,
                                    )
                                })
                            {
                                use gpui_kit::component::WindowExt;
                                window.push_notification(error, cx);
                            }
                        }));
                    }
                }
                menu.item(menu_item(&view, "登录其他账号", false, |_, window, cx| {
                    ui_account::open_guest_login(Purpose::History, window, cx)
                }))
            })
    }
    fn toolbar(&self, cx: &Context<Self>) -> Surface {
        let history = matches!(self.list, LibraryList::History);
        let entries = self.entries();
        let busy = self.actions.working();
        let mut tools = Toolbar {
            history,
            local: self.local_history(),
            busy,
            grid: self.layout == MediaLayout::Grid,
            has_items: entries.is_some_and(|e| !e.items.is_empty()),
            ..Default::default()
        };
        if self.preview {
            tools.preview = Some(
                if tools.local {
                    "观看记录（本机）"
                } else if history {
                    "继续观看"
                } else {
                    self.list.label()
                }
                .to_owned(),
            );
        } else if let Some(account) = &self.account {
            tools.batch = self.selection.as_ref().map(|selection| Batch {
                loaded: entries.map_or(0, |e| e.keys.len()),
                selected: selection.len(),
                busy,
            });
            if history {
                tools.filters = std::iter::once("全部".to_string())
                    .chain(self.history_categories.iter().map(|c| c.name.clone()))
                    .collect();
                tools.selected = self
                    .history_categories
                    .iter()
                    .position(|c| Some(c) == self.history_category.as_ref())
                    .map_or(0, |i| i + 1);
                tools.sync = Some(self.sync(cx));
                tools.paused = watch_sync::history_paused(account.uid, cx).map(|r| r.map_err(|_| ()));
                tools.has_completed = entries.is_some_and(|e| e.has_completed);
            } else {
                tools.filters = vec!["全部".into(), "未看完".into()];
                tools.selected = usize::from(self.watch_later.filter == WatchLaterFilter::Unfinished);
                tools.oldest = self.watch_later.order == AddedOrder::Oldest;
                tools.folders = self.actions.transfer.as_ref().map(|t| {
                    (
                        matches!(t.operation, WatchLaterTransfer::Move),
                        t.folders.iter().map(|f| f.title.clone()).collect(),
                    )
                });
            }
        }
        self.surface(("library-tools", 0), Content::Toolbar(tools), cx)
    }

    fn state(&self) -> PageState {
        match &self.contents {
            Read::Loading { .. } | Read::Idle => PageState::Loading,
            Read::Failed(error) if error.needs_sign_in() => PageState::SignIn(error.to_string()),
            Read::Failed(error) => PageState::Error(error.to_string()),
            Read::Ready(Contents::Guest) => PageState::SignIn("登录后查看稍后再看".into()),
            Read::Ready(Contents::Entries(entries)) if entries.items.is_empty() => {
                if self.preview && (entries.prefetch() || matches!(entries.next, Append::Loading { .. }))
                {
                    return PageState::Loading;
                }
                PageState::Empty(if !self.keyword.is_empty() {
                    "没有匹配的内容"
                } else if self.preview && matches!(self.list, LibraryList::History) {
                    "暂无未看完的视频"
                } else if matches!(self.list, LibraryList::History) {
                    "暂无观看记录"
                } else {
                    "暂无稍后再看"
                })
            }
            _ => PageState::Ready,
        }
    }

    fn footer(&self, cx: &Context<Self>) -> Option<Surface> {
        let entries = self.entries()?;
        let footer = match &entries.next {
            Append::Loading { .. } if !self.preview => Footer::Loading,
            Append::Ready(_) if !self.preview || !entries.prefetch() => Footer::More,
            Append::Failed { error, .. } => Footer::Error(format!("无法加载更多内容。{error}")),
            _ => return None,
        };
        Some(self.surface(("library-next", 0), Content::Footer(footer), cx))
    }

    fn rail<'a>(&'a self, cx: &Context<Self>) -> MediaRail<'a> {
        MediaRail::preview(
            self.width,
            &cx.global::<CurrentSettings>().0,
            &self.scroll,
            self.entries().map_or(0, |e| e.items.len()),
        )
    }

    fn body(&self, width: f32, cx: &Context<Self>) -> Div {
        let state = self.state();
        if state != PageState::Ready {
            return div().child(self.surface(
                ("library-state", 0),
                Content::State(state, matches!(self.contents, Read::Ready(Contents::Guest))),
                cx,
            ));
        }
        let Some(entries) = self.entries() else {
            return div();
        };
        if self.preview {
            return div().child(self.rail(cx).region_items(
                Region::new(("library-preview", cx.entity_id()), cx),
                cx,
                |view, index, width, _, cx| view.card(index, width, Layout::Preview, cx),
            ));
        }
        let settings = &cx.global::<CurrentSettings>().0;
        let later = matches!(self.list, LibraryList::WatchLater);
        let (grid, height) = self.layout.row_grid_with_metadata(width, settings, later);
        let layout = if self.layout == MediaLayout::Grid {
            Layout::Grid
        } else {
            Layout::List
        };
        let group = |group: Option<usize>, count| {
            let region = Region::media_rows(("library-group", group.unwrap_or(4)), self.layout, cx);
            grid.region_items(region, count, height, cx, move |view, index, _, cx| {
                let index = if let Some(group) = group {
                    *view.entries()?.history.groups[group].get(index)?
                } else {
                    index
                };
                view.card(index, grid.width, layout, cx)
            })
        };
        if later {
            return div().child(group(None, entries.items.len()));
        }
        div().flex().flex_col().gap_4().children(
            entries
                .history
                .groups
                .iter()
                .enumerate()
                .filter(|(_, items)| !items.is_empty())
                .map(|(i, items)| {
                    div()
                        .flex()
                        .flex_col()
                        .child(self.surface(("library-date", i), Content::Header(widgets::DATES[i]), cx))
                        .child(group(Some(i), items.len()))
                }),
        )
    }

    fn card(&self, index: usize, width: f32, layout: Layout, cx: &Context<Self>) -> Option<AnyElement> {
        let item = self.entries()?.items.get(index)?;
        let grid = layout == Layout::Grid;
        let rail = layout == Layout::Preview;
        let (title, subtitle) = if grid {
            (entry_title(item).into_owned(), item.subtitle.clone())
        } else {
            preview_labels(item)
        };
        let selected = self
            .selection
            .as_ref()
            .zip(item.key.as_ref())
            .map(|(s, k)| s.contains(k));
        let media = Media {
            title: title.clone(),
            subtitle: subtitle.clone(),
            layout,
            selected,
            duration: item.duration.filter(|time| !time.is_zero()).map(duration_label),
            timestamp: item.viewed_at.filter(|_| !rail).map(|date| {
                ui_core::format::history_viewed(
                    date.with_timezone(&Local),
                    Local::now().date_naive(),
                    grid,
                )
            }),
            progress: match item.progress {
                Some(Progress::Completed) => Some(1.),
                Some(Progress::Elapsed(time)) => item
                    .duration
                    .filter(|d| !d.is_zero())
                    .map(|d| time.as_secs_f32() / d.as_secs_f32()),
                None => None,
            },
            progress_label: if grid && matches!(self.list, LibraryList::WatchLater) {
                progress_label(item.progress)
            } else {
                None
            },
        };
        let (menu, actions) = self.entry_controls(item, cx);
        let panel = self.surface(("library-media", index), Content::Card(media, item.cover.clone()), cx);

        #[cfg(feature = "playback-test")]
        let has_menu = menu.is_some();
        let mut content = card_input(index, self.palette);
        if self.selection.is_none() {
            content = self.entry_link(content, item, cx);
        } else if let Some(key) = item.key.clone() {
            content = content
                .role(Role::CheckBox)
                .aria_label(format!("选择 {}", item.title))
                .track_focus(&self.card_focus.handle(CardKey::Entry(key.clone()), cx))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.set_selected(&key, !selected.unwrap_or(false), cx)
                }));
        }
        let content = content.when_some(actions, |card, actions| actions.attach(card, self.palette));
        let input = match menu {
            Some(menu) => menu.attach(content),
            None => content.into_any_element(),
        };
        let frame = div()
            .relative()
            .flex_none()
            .w(px(width))
            .h_full()
            .when(rail, |v| {
                v.h(px(width * 9. / 16. + 48. * cx.global::<CurrentSettings>().0.scale()))
            })
            .child(panel)
            .child(div().absolute().inset_0().child(input));
        #[cfg(feature = "playback-test")]
        let frame = {
            use ui_kit::gallery::probe::{Grid, RowTarget};
            if rail {
                Grid::track_region(
                    frame,
                    &(self.list, item.target.clone()?, item.progress),
                    item.owner_id,
                    self.palette.has_wallpaper(),
                    false,
                    cx,
                )
            } else {
                Grid::track_region(
                    frame,
                    &RowTarget {
                        id: ("library-entry", index).into(),
                        title,
                        subtitle,
                        layout: self.layout,
                        menu: has_menu,
                    },
                    item.owner_id,
                    self.palette.has_wallpaper(),
                    selected.unwrap_or(false),
                    cx,
                )
            }
        };
        Some(frame.into_any_element())
    }

    fn entry_controls(
        &self,
        item: &ListItem,
        cx: &Context<Self>,
    ) -> (Option<CardMenu>, Option<RowActions>) {
        if self.selection.is_some() {
            return (None, None);
        }
        let video = self.entry_video(item, cx);
        let remove = self.entry_removal(item, cx);
        let quick = video.as_ref().map(|video| match self.list {
            LibraryList::History => video.later(cx).button().into_any_element(),
            LibraryList::WatchLater => {
                let prefs = &cx.global::<CurrentSettings>().0.video;
                let quick_folder = self
                    .account
                    .as_ref()
                    .filter(|_| prefs.quick_favorite)
                    .and_then(|account| prefs.default_folders.get(&account.uid).copied());
                video.favorite_button(quick_folder, self.actions.working(), cx)
            }
        });
        let actions = (quick.is_some() || remove.is_some()).then(|| {
            RowActions::default()
                .children(quick)
                .children(remove.as_ref().map(CardRemoval::button))
        });
        (CardMenu::managed(video, item.target.as_ref(), remove), actions)
    }

    fn entry_link(&self, content: Stateful<Div>, item: &ListItem, cx: &Context<Self>) -> Stateful<Div> {
        let busy = self.actions.working();
        content.when_some(item.target.as_ref().filter(|_| !busy), |content, target| {
            let key = item
                .key
                .clone()
                .map(CardKey::Entry)
                .unwrap_or_else(|| CardKey::Link(target.clone()));
            let target = target.clone();
            let progress = item.progress;
            content
                .role(Role::Link)
                .aria_label(entry_title(item).into_owned())
                .cursor_pointer()
                .track_focus(&self.card_focus.handle(key, cx))
                .on_click(cx.listener(move |view, event, window, cx| {
                    if view.selection.is_none()
                        && ui_kit::gallery::WindowOpener::click_target(&target, event, window, cx)
                    {
                        return;
                    }
                    view.open_item(
                        LibraryEvent::Open { target: target.clone(), progress, play_now: false },
                        cx,
                    )
                }))
        })
    }

    fn entry_video(&self, item: &ListItem, cx: &Context<Self>) -> Option<VideoCardMenu> {
        let target = item.target.as_ref()?;
        let video = VideoCardMenu::from_link(
            target,
            &item.title,
            item.cover.as_deref(),
            VideoCreator::known(item.owner_id, &item.subtitle),
        )?;
        let target = target.clone();
        let progress = item.progress;
        let video =
            video
                .metrics(item.duration, None, None)
                .on_play(cx.listener(move |view, _, _, cx| {
                    if !view.actions.working() {
                        view.open_item(
                            LibraryEvent::Open { target: target.clone(), progress, play_now: true },
                            cx,
                        );
                    }
                }));
        Some(match self.list {
            LibraryList::WatchLater => video.in_watch_later(),
            LibraryList::History => video,
        })
    }

    fn entry_removal(&self, item: &ListItem, cx: &Context<Self>) -> Option<CardRemoval> {
        let (label, change) = match item.key.clone()? {
            ListKey::WatchLater(aid) => ("从稍后再看移除", Change::RemoveLater(vec![aid])),
            ListKey::History(key) => ("删除此条观看记录", Change::RemoveHistory(vec![key])),
        };
        let revision = self.account_revision;
        Some(CardRemoval::new(
            label,
            self.actions.working(),
            cx.listener(move |view, _, window, cx| {
                if view.selection.is_none() && view.account_revision == revision {
                    view.change(change.clone(), window, cx);
                }
            }),
        ))
    }
}
fn menu_item(
    view: &WeakEntity<LibraryView>,
    label: impl Into<gpui_kit::SharedString>,
    disabled: bool,
    run: impl Fn(&mut LibraryView, &mut Window, &mut Context<LibraryView>) + 'static,
) -> PopupMenuItem {
    let view = view.clone();
    PopupMenuItem::new(label)
        .disabled(disabled)
        .on_click(move |_, window, cx| {
            let _ = view.update(cx, |view, cx| run(view, window, cx));
        })
}

impl Render for LibraryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if matches!(self.list, LibraryList::History)
            && !self.preview
            && let Read::Ready(Contents::Entries(entries)) = &mut self.contents
        {
            entries.history.update(&entries.items, Local::now().date_naive());
        }
        let header = self.toolbar(cx);
        let body = self.body(library_body_width(self.width, window), cx);
        let footer = self.footer(cx);
        let busy = self.actions.working() || self.revalidation.is_some();
        if self.preview {
            let rail = self.rail(cx);
            let prefetch = !busy && self.entries().is_some_and(super::Entries::prefetch);
            return div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap_1()
                .when(prefetch, |section| rail.on_near_end(section, cx, Self::append))
                .child(header)
                .when(self.preview_failed, |section| {
                    section.child(ui::caption(self.palette).child("刷新失败，显示上次结果"))
                })
                .children(footer)
                .child(body);
        }
        if matches!(self.contents, Read::Ready(Contents::Guest)) {
            return body;
        }
        let can_append = !busy
            && self
                .entries()
                .is_some_and(|entries| matches!(entries.next, Append::Ready(_)));
        let on_bottom = cx.weak_entity();
        let threshold = window.rem_size() * 3.;
        let scroll = self.scroll.clone();
        let list = div()
            .when(can_append, |list| {
                list.on_children_prepainted(move |_, window, cx| {
                    if scroll.bounds().size.height > px(0.)
                        && scroll.max_offset().y + scroll.offset().y <= threshold
                    {
                        let view = on_bottom.clone();
                        window.defer(cx, move |_, cx| {
                            let _ = view.update(cx, |view, cx| view.append(cx));
                        });
                    }
                })
            })
            .id("library-items")
            .child(body)
            .children(footer);
        PageLayout::library(&self.scroll, header, list).render()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    #[test]
    fn continue_watching_requires_a_target_and_unfinished_progress() {
        use app_core::{links::LinkTarget, list::Progress};
        use std::time::Duration;
        let mut item = ListItem {
            title: String::new(),
            subtitle: String::new(),
            owner_id: None,
            cover: None,
            target: LinkTarget::parse("https://www.bilibili.com/video/av123"),
            key: None,
            progress: None,
            duration: Some(Duration::from_secs(90)),
            viewed_at: None,
            queueable: true,
        };
        assert!(!LibraryList::History.preview_item(&item));
        assert!(LibraryList::WatchLater.preview_item(&item));
        item.progress = Some(Progress::Completed);
        assert!(!LibraryList::History.preview_item(&item));
        for seconds in [0, 1, 89, 90, 100] {
            item.progress = Some(Progress::Elapsed(Duration::from_secs(seconds)));
            assert_eq!(LibraryList::History.preview_item(&item), (1..90).contains(&seconds));
        }
        item.target = None;
        assert!(!LibraryList::WatchLater.preview_item(&item));
    }

    #[test]
    fn history_groups_append_once_and_update_at_midnight() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 13).unwrap();
        let item = |day: Option<chrono::NaiveDate>| ListItem {
            title: String::new(),
            subtitle: String::new(),
            owner_id: None,
            cover: None,
            target: None,
            key: None,
            progress: None,
            duration: None,
            viewed_at: day.map(|date| {
                Local
                    .from_local_datetime(&date.and_hms_opt(12, 0, 0).unwrap())
                    .unwrap()
                    .with_timezone(&Utc)
            }),
            queueable: false,
        };
        let items = [item(Some(today)), item(None), item(today.pred_opt()), item(Some(today))];
        let mut history = HistoryGroups::default();
        history.update(&items[..2], today);
        history.update(&items, today);
        history.update(&items, today);
        assert_eq!(history.groups, [vec![0, 3], vec![2], vec![], vec![1]]);
        history.update(&items, today.succ_opt().unwrap());
        assert_eq!(history.groups, [vec![], vec![0, 3], vec![2], vec![1]]);
    }

    #[test]
    fn hovering_library_input_keeps_artwork_visible() {
        use gpui_kit::{TestAppContext, TestDispatcher, point};
        struct Card;
        impl Render for Card {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size(px(120.)).child(card_input(0, Palette::DARK))
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (_, cx) = app.add_window_view(|_, _| Card);
        cx.run_until_parked();
        cx.simulate_mouse_move(point(px(40.), px(40.)), None, Default::default());
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let hover = window
                .rendered_scene()
                .quads
                .iter()
                .find(|q| q.bounds.size.width.0 == 120. * window.scale_factor())
                .unwrap();
            assert!(hover.background.as_solid().unwrap().a < 1.);
        });
    }
}
