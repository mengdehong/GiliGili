use std::{
    cell::OnceCell,
    collections::BTreeMap,
    num::NonZeroU64,
    ops::Range,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use app_core::{
    RequestError,
    accounts::{Identity, Purpose},
    pgc::{FollowStatus, SeasonLink},
    pgc_browse::{
        FollowFilter, FollowLibrary, FollowResume, FollowSort, FollowWatchHistory, FollowedSeason,
    },
};
use gpui_kit::{
    Anchor, Bounds, Context, Div, Pixels, ScrollHandle, Task, Window,
    assets::IconName,
    canvas,
    component::{
        ActiveTheme,
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
        scroll::ScrollableMask,
    },
    div, point,
    prelude::*,
    px, relative, rems, rgb, size,
};

use super::{
    BrowseKind, CardList, FollowCardPresentation, PgcCardPreview, PgcCardStyle, reveal_posters,
};
use crate::{
    MainView,
    content::{CardGrid, copy_link_menu},
    detail::VideoIdentity,
    navigation::links::SeasonOpen,
    settings_view::{OpenSettings, Section},
    ui::{
        self, Palette,
        browse::{BrowseSections, SubTabAlignment, filter_button, scroll_by, sub_tab, sub_tab_bar},
        reveal::CoverReveal,
    },
};

const UNDO_WINDOW: Duration = Duration::from_secs(5);
const REFRESH_AFTER: Duration = Duration::from_secs(90);
const CONTINUE_FOLLOWING_LIMIT: u16 = 8;

#[derive(PartialEq, Eq)]
struct RailPoster {
    id: NonZeroU64,
    url: Option<String>,
}

#[derive(Default)]
pub(super) struct RailReveal {
    posters: Rc<[RailPoster]>,
    covers: CoverReveal,
}

impl RailReveal {
    fn prepare(&mut self, posters: &Rc<[RailPoster]>) {
        if self.posters != *posters {
            self.covers.retain_shown(
                posters
                    .iter()
                    .map(|poster| self.posters.iter().position(|previous| previous == poster)),
            );
            self.posters = posters.clone();
        }
    }
}

fn visible_rail_posters(
    bounds: Bounds<Pixels>,
    viewport: Bounds<Pixels>,
    count: usize,
    width: Pixels,
    gap: Pixels,
) -> Range<usize> {
    let visible = |index| {
        Bounds::new(
            bounds.origin + point((width + gap) * index as f32, px(0.)),
            size(width, bounds.size.height),
        )
        .intersects(&viewport)
    };
    let first = (0..count).find(|&index| visible(index)).unwrap_or(count);
    let end = (first..count)
        .find(|&index| !visible(index))
        .unwrap_or(count);
    first..end
}

pub(crate) struct PgcLibrary {
    pub(super) kind: BrowseKind,
    updates_only: bool,
    sort: FollowSort,
    anime: FollowList,
    film: FollowList,
    rail: ScrollHandle,
    revision: u64,
}

impl Default for PgcLibrary {
    fn default() -> Self {
        Self {
            kind: BrowseKind::Anime,
            updates_only: false,
            sort: FollowSort::default(),
            anime: FollowList::default(),
            film: FollowList::default(),
            rail: ScrollHandle::new(),
            revision: 0,
        }
    }
}

#[derive(Default)]
struct FollowList {
    snapshot: Option<FollowSnapshot>,
    cover_revision: u64,
    fetch: Option<FollowFetch>,
    loaded_at: Option<Instant>,
    error: Option<RequestError>,
    writes: BTreeMap<NonZeroU64, FollowWrite>,
    notice: Option<String>,
}

enum FollowSnapshot {
    PendingHistory(FollowLibrary),
    HistoryReady(FollowLibrary),
}

impl FollowSnapshot {
    fn library(&self) -> &FollowLibrary {
        match self {
            Self::PendingHistory(library) | Self::HistoryReady(library) => library,
        }
    }

    fn library_mut(&mut self) -> &mut FollowLibrary {
        match self {
            Self::PendingHistory(library) | Self::HistoryReady(library) => library,
        }
    }
}

enum ContinueWatching<'a> {
    Ready(Vec<&'a FollowedSeason>),
    Loading(usize),
    Hidden,
}

impl FollowList {
    fn library(&self) -> Option<&FollowLibrary> {
        self.snapshot.as_ref().map(FollowSnapshot::library)
    }

    fn continue_watching(&self, logged_in: bool) -> ContinueWatching<'_> {
        self.continue_watching_state(self.fetch.is_some(), logged_in)
    }

    fn continue_watching_state(&self, loading: bool, logged_in: bool) -> ContinueWatching<'_> {
        match &self.snapshot {
            Some(FollowSnapshot::HistoryReady(library)) => {
                let items: Vec<_> = library
                    .select(FollowFilter::Watching, false, FollowSort::LastWatched)
                    .into_iter()
                    .filter(|item| item.watch.is_some() || item.position().is_some())
                    .take(usize::from(CONTINUE_FOLLOWING_LIMIT))
                    .collect();
                if items.is_empty() {
                    ContinueWatching::Hidden
                } else {
                    ContinueWatching::Ready(items)
                }
            }
            Some(FollowSnapshot::PendingHistory(library)) if loading => {
                let count = library
                    .select(FollowFilter::Watching, false, FollowSort::LastWatched)
                    .len()
                    .min(usize::from(CONTINUE_FOLLOWING_LIMIT));
                if count == 0 {
                    ContinueWatching::Hidden
                } else {
                    ContinueWatching::Loading(count)
                }
            }
            None if loading && logged_in => {
                ContinueWatching::Loading(usize::from(CONTINUE_FOLLOWING_LIMIT))
            }
            _ => ContinueWatching::Hidden,
        }
    }

    fn stage(&mut self, library: FollowLibrary) -> Option<FollowLibrary> {
        if matches!(self.snapshot, Some(FollowSnapshot::HistoryReady(_))) {
            return Some(library);
        }
        self.replace_snapshot(Some(FollowSnapshot::PendingHistory(library)));
        None
    }

    fn finish_history(&mut self, replacement: Option<FollowLibrary>, history: FollowWatchHistory) {
        if let Some(mut library) = replacement {
            library.merge_history(history);
            if let Some(error) = library.history_error.take() {
                if let Some(FollowSnapshot::HistoryReady(current)) = &mut self.snapshot {
                    current.history_error = Some(error);
                }
            } else {
                self.replace_snapshot(Some(FollowSnapshot::HistoryReady(library)));
            }
        } else if let Some(FollowSnapshot::PendingHistory(mut library)) = self.snapshot.take() {
            library.merge_history(history);
            let snapshot = if library.history_error.is_none() {
                FollowSnapshot::HistoryReady(library)
            } else {
                FollowSnapshot::PendingHistory(library)
            };
            self.replace_snapshot(Some(snapshot));
        }
    }

    fn replace_snapshot(&mut self, snapshot: Option<FollowSnapshot>) {
        self.snapshot = snapshot;
        self.cover_revision = self.cover_revision.wrapping_add(1);
    }
}

struct FollowFetch {
    cancel: Arc<AtomicBool>,
    _task: Task<()>,
}

impl Drop for FollowFetch {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

enum FollowWrite {
    Undo {
        previous: FollowStatus,
        _timer: Task<()>,
    },
    Saving,
}

#[derive(Clone, Copy)]
pub(super) enum FollowAction {
    Resume,
    Episodes,
    SetStatus(FollowStatus),
}

impl PgcLibrary {
    fn list(&self, kind: BrowseKind) -> &FollowList {
        match kind {
            BrowseKind::Anime => &self.anime,
            BrowseKind::Film => &self.film,
        }
    }

    fn list_mut(&mut self, kind: BrowseKind) -> &mut FollowList {
        match kind {
            BrowseKind::Anime => &mut self.anime,
            BrowseKind::Film => &mut self.film,
        }
    }

    pub(super) fn visible(&self, filter: FollowFilter) -> Vec<&FollowedSeason> {
        self.list(self.kind)
            .library()
            .map_or_else(Vec::new, |library| {
                library.select(filter, self.updates_only, self.sort)
            })
    }

    pub(super) fn follows_anime(&self, id: NonZeroU64) -> bool {
        self.anime.library().is_some_and(|library| {
            library
                .items
                .iter()
                .any(|item| item.id == id && item.status != FollowStatus::Unfollowed)
        })
    }

    pub(super) fn cover_revision(&self) -> (BrowseKind, u64, u64) {
        (
            self.kind,
            self.revision,
            self.list(self.kind).cover_revision,
        )
    }

    pub(super) fn invalidate(&mut self) {
        for list in [&mut self.anime, &mut self.film] {
            list.loaded_at = None;
            list.fetch = None;
            list.error = None;
        }
    }

    pub(super) fn reset_account(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.anime = FollowList::default();
        self.film = FollowList::default();
    }
}

impl MainView {
    pub(super) fn load_follow_library(
        &mut self,
        kind: BrowseKind,
        refresh: bool,
        cx: &mut Context<Self>,
    ) {
        let list = self.pgc_library.list_mut(kind);
        if list.fetch.is_some() || !list.writes.is_empty() {
            return;
        }
        if !refresh
            && (list.error.is_some()
                || list
                    .loaded_at
                    .is_some_and(|time| time.elapsed() < REFRESH_AFTER))
        {
            return;
        }
        list.error = None;
        let cancel = Arc::new(AtomicBool::new(false));
        let is_cancelled = cancel.clone();
        let api = crate::application(cx);
        let task = cx.spawn(async move |view, cx| {
            let request = api.clone();
            let cancel = is_cancelled.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let Some(identity) = VideoIdentity::selected(&request)? else {
                        return Ok(None);
                    };
                    FollowLibrary::load(
                        request.season_directory(),
                        kind,
                        &identity.account(),
                        || cancel.load(Ordering::Relaxed),
                    )
                    .map(|library| library.map(|library| (identity, library)))
                })
                .await;
            let (identity, library) = match result {
                Ok(Some(loaded)) => loaded,
                result => {
                    let _ = view.update(cx, |view, cx| {
                        let list = view.pgc_library.list_mut(kind);
                        list.fetch = None;
                        match result {
                            Ok(_) => {
                                list.replace_snapshot(None);
                                list.loaded_at = Some(Instant::now());
                            }
                            Err(error) => list.error = Some(error),
                        }
                        cx.notify();
                    });
                    return;
                }
            };
            let seasons = library.items.iter().map(|item| item.id).collect();
            let Ok(replacement) = view.update(cx, |view, cx| {
                let list = view.pgc_library.list_mut(kind);
                let replacement = list.stage(library);
                list.loaded_at = Some(Instant::now());
                cx.notify();
                replacement
            }) else {
                return;
            };
            let history = cx
                .background_executor()
                .spawn(async move {
                    FollowLibrary::watch_history(
                        api.season_directory(),
                        identity.account().cookie,
                        seasons,
                        || is_cancelled.load(Ordering::Relaxed),
                    )
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                let list = view.pgc_library.list_mut(kind);
                list.fetch = None;
                list.finish_history(replacement, history);
                cx.notify();
            });
        });
        list.fetch = Some(FollowFetch {
            cancel,
            _task: task,
        });
        cx.notify();
    }

    pub(super) fn activate_follow(
        &mut self,
        kind: BrowseKind,
        id: NonZeroU64,
        action: FollowAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let list = self.pgc_library.list_mut(kind);
        let Some(library) = list.library() else {
            return;
        };
        let Some(item) = library
            .items
            .iter()
            .find(|item| item.id == id && item.status != FollowStatus::Unfollowed)
        else {
            return;
        };
        let account = library.account;
        match action {
            FollowAction::Resume => {
                let resume = FollowResume {
                    account,
                    watch: item.watch,
                    position: item.position(),
                };
                list.loaded_at = None;
                self.load_season(
                    SeasonLink::Season(id),
                    None,
                    SeasonOpen::Resume(resume),
                    window,
                    cx,
                );
            }
            FollowAction::Episodes => {
                self.load_season(
                    SeasonLink::Season(id),
                    None,
                    SeasonOpen::Episodes,
                    window,
                    cx,
                );
            }
            FollowAction::SetStatus(next) => {
                let previous = item.status;
                if next == previous || list.writes.contains_key(&id) {
                    return;
                }
                list.fetch = None;
                list.notice = None;
                if next == FollowStatus::Unfollowed {
                    let timer = cx.spawn(async move |view, cx| {
                        cx.background_executor().timer(UNDO_WINDOW).await;
                        let _ = view.update(cx, |view, cx| {
                            view.save_follow(kind, account, id, previous, next, cx);
                        });
                    });
                    Self::update_follow_status(list, id, next);
                    list.writes.insert(
                        id,
                        FollowWrite::Undo {
                            previous,
                            _timer: timer,
                        },
                    );
                    cx.notify();
                } else {
                    self.save_follow(kind, account, id, previous, next, cx);
                }
            }
        }
    }

    fn update_follow_status(list: &mut FollowList, id: NonZeroU64, status: FollowStatus) {
        if let Some(snapshot) = &mut list.snapshot
            && let Some(item) = snapshot
                .library_mut()
                .items
                .iter_mut()
                .find(|item| item.id == id)
            && item.status != status
        {
            item.status = status;
            list.cover_revision = list.cover_revision.wrapping_add(1);
        }
    }

    fn save_follow(
        &mut self,
        kind: BrowseKind,
        account: NonZeroU64,
        id: NonZeroU64,
        previous: FollowStatus,
        next: FollowStatus,
        cx: &mut Context<Self>,
    ) {
        self.pgc_library
            .list_mut(kind)
            .writes
            .insert(id, FollowWrite::Saving);
        let revision = self.pgc_library.revision;
        let api = crate::application(cx);
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let identity = VideoIdentity::required(&api)?;
                    if identity.mid() != account {
                        return Err(RequestError::SignIn("主账号已切换，请重新操作。".into()));
                    }
                    let session = identity.account();
                    if session.csrf.is_none_or(str::is_empty) {
                        return Err(RequestError::SignIn(
                            "当前主账号登录已失效，请重新登录。".into(),
                        ));
                    }
                    api.seasons()
                        .set_season_follow(id, previous, next, &session)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if view.pgc_library.revision != revision {
                    return;
                }
                let list = view.pgc_library.list_mut(kind);
                if list.library().map(|library| library.account) != Some(account)
                    || !matches!(list.writes.remove(&id), Some(FollowWrite::Saving))
                {
                    return;
                }
                match result {
                    Ok(()) => Self::update_follow_status(list, id, next),
                    Err(error) => {
                        Self::update_follow_status(list, id, previous);
                        let label = follow_label(kind);
                        list.notice = Some(format!("{label}状态保存失败。{error}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn undo_unfollow(&mut self, kind: BrowseKind, id: NonZeroU64, cx: &mut Context<Self>) {
        let list = self.pgc_library.list_mut(kind);
        if matches!(list.writes.get(&id), Some(FollowWrite::Undo { .. }))
            && let Some(FollowWrite::Undo { previous, .. }) = list.writes.remove(&id)
        {
            Self::update_follow_status(list, id, previous);
            cx.notify();
        }
    }

    pub(crate) fn follow_feedback(
        &self,
        kind: BrowseKind,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let kind = match kind {
            BrowseKind::Anime => self.pgc_library.kind,
            BrowseKind::Film => BrowseKind::Film,
        };
        let list = self.pgc_library.list(kind);
        let library = list.library()?;
        if list.notice.is_none()
            && !list
                .writes
                .values()
                .any(|write| matches!(write, FollowWrite::Undo { .. }))
        {
            return None;
        }
        let pill = || {
            div()
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .py_1()
                .rounded_md()
                .shadow_md()
                .border_1()
                .border_color(rgb(palette.border))
                .bg(rgb(palette.popover))
                .text_sm()
        };
        Some(
            div()
                .absolute()
                .bottom_4()
                .right_5()
                .flex()
                .flex_col()
                .items_end()
                .gap_2()
                .children(list.notice.as_ref().map(|notice| {
                    pill().child(notice.clone()).child(
                        ui::button("dismiss-follow-notice", "关闭", false).on_click(cx.listener(
                            move |view, _, _, cx| {
                                view.pgc_library.list_mut(kind).notice = None;
                                cx.notify();
                            },
                        )),
                    )
                }))
                .children(
                    library
                        .items
                        .iter()
                        .filter(|item| {
                            matches!(list.writes.get(&item.id), Some(FollowWrite::Undo { .. }))
                        })
                        .map(|item| {
                            let id = item.id;
                            pill()
                                .child(format!(
                                    "已取消{} · {}",
                                    follow_label(kind),
                                    item.card.title,
                                ))
                                .child(
                                    ui::button(("undo-unfollow", id.get()), "撤销", false)
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            view.undo_unfollow(kind, id, cx);
                                        })),
                                )
                        }),
                ),
        )
    }

    pub(super) fn follow_contents(
        &self,
        count: usize,
        grid: CardGrid,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let kind = self.pgc_library.kind;
        let list = self.pgc_library.list(kind);
        let has_items = count != 0;
        let message = if let Some(error) = &list.error {
            Some(
                ui::notice(palette, "追番加载失败", Some(&error.to_string())).child(
                    ui::button("follow-retry", "重新加载", false).on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.load_follow_library(kind, true, cx);
                        },
                    )),
                ),
            )
        } else if list.fetch.is_some() && list.snapshot.is_none() {
            Some(ui::notice(palette, "正在更新追番…", None))
        } else if list.snapshot.is_none() {
            Some(ui::notice(palette, "登录主账号后查看追番", None).child(
                ui::button("follow-sign-in", "账号与登录", true).on_click(cx.listener(
                    |view, _, window, cx| {
                        view.open_settings(OpenSettings::Section(Section::Accounts), window, cx);
                    },
                )),
            ))
        } else if !has_items {
            let label = if self.pgc_library.updates_only {
                "没有未看的连载更新"
            } else {
                "这个状态下暂无作品"
            };
            Some(ui::notice(palette, label, None))
        } else {
            None
        };
        BrowseSections::tabbed(self.follow_controls(palette, cx), palette)
            .render()
            .children(
                list.library()
                    .and_then(|library| library.history_error.as_ref())
                    .map(|error| {
                        div()
                            .text_sm()
                            .text_color(rgb(palette.muted))
                            .child(format!("观看历史暂不可用。{error}"))
                    }),
            )
            .when(has_items, |body| {
                body.child(self.pgc_grid(BrowseKind::Anime, count, grid, palette, window, cx))
            })
            .children(message)
    }

    fn follow_controls(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let kind = self.pgc_library.kind;
        let sort = self.pgc_library.sort;
        let filter = self.settings.pgc_follow_filter;
        let updates_only = self.pgc_library.updates_only;
        let list = self.pgc_library.list(kind);
        let tabs = sub_tab_bar(
            "follow-states",
            FollowFilter::ALL
                .into_iter()
                .enumerate()
                .map(|(index, option)| {
                    let name = option.status().map_or("全部", status_label);
                    let label = list.library().map_or_else(
                        || name.to_owned(),
                        |library| {
                            let count = library
                                .items
                                .iter()
                                .filter(|item| option.matches(item.status))
                                .count();
                            format!("{name} {count}")
                        },
                    );
                    sub_tab(
                        ("follow-status", index),
                        label,
                        None,
                        option == filter,
                        palette,
                    )
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.pgc_follow_filter = option
                        });
                        view.reset_follow_grid();
                    }))
                }),
            palette,
            SubTabAlignment::Start,
        );
        let pill = |id, active| filter_button(id, active, palette, cx).rounded_full().px_3();
        let update = pill("follow-updates", updates_only)
            .icon(if updates_only {
                IconName::CircleCheck
            } else {
                IconName::Circle
            })
            .label("仅看有更新")
            .toggled(updates_only)
            .on_click(cx.listener(move |view, _, _, cx| {
                view.pgc_library.updates_only = !view.pgc_library.updates_only;
                view.reset_follow_grid();
                cx.notify();
            }));
        let view = cx.weak_entity();
        let kind_select = pill("follow-kind", kind != BrowseKind::Anime)
            .label(kind_label(kind))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for option in [BrowseKind::Anime, BrowseKind::Film] {
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(kind_label(option))
                            .checked(kind == option)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |view, cx| {
                                    view.pgc_library.kind = option;
                                    view.reset_follow_grid();
                                    view.load_follow_library(option, false, cx);
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu
            });
        let view = cx.weak_entity();
        let sort_select = pill("follow-sort", sort != FollowSort::default())
            .icon(IconName::ArrowUpDown)
            .accessibility_label(format!("排序 · {}", sort_label(sort)))
            .label(sort_label(sort))
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                for option in [
                    FollowSort::LastWatched,
                    FollowSort::LastUpdated,
                    FollowSort::FollowedAt,
                ] {
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(sort_label(option))
                            .checked(sort == option)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |view, cx| {
                                    view.pgc_library.sort = option;
                                    view.reset_follow_grid();
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu
            });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x_3()
            .gap_y_1()
            .child(div().w(rems(19.)).max_w_full().child(tabs))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .ml_auto()
                    .child(update)
                    .child(kind_select)
                    .child(sort_select),
            )
    }

    fn reset_follow_grid(&self) {
        let page = self.pgc_page();
        let mut state = page.pgc().borrow_mut();
        state.keyboard.get_mut().clear();
        *state.grid_reveal.get_mut() = super::PgcGridReveal::default();
        page.reset_scroll();
    }

    pub(super) fn continue_following(
        &self,
        grid: CardGrid,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let logged_in = self
            .account_view
            .read(cx)
            .snapshot()
            .is_ok_and(|saved| saved.selected(Purpose::Main) != Identity::Guest);
        let state = self.pgc_library.anime.continue_watching(logged_in);
        let count = match &state {
            ContinueWatching::Ready(recent) => recent.len(),
            ContinueWatching::Loading(count) => *count,
            ContinueWatching::Hidden => return None,
        };
        let scale = self.settings.scale();
        let gap = grid.gap;
        let pane_width = grid.width * f32::from(grid.columns) + gap * f32::from(grid.columns - 1);
        let limit = f32::from(CONTINUE_FOLLOWING_LIMIT);
        let width = (pane_width - gap * (limit - 1.)) / limit;
        let width = if count < usize::from(CONTINUE_FOLLOWING_LIMIT) {
            width.min(grid.width)
        } else {
            width
        }
        .max(120. * scale);
        let style = PgcCardStyle::new(BrowseKind::Anime, CardGrid { width, ..grid }, scale, window);
        let section = div()
            .flex()
            .flex_col()
            .gap_2()
            .pb_3()
            .border_b_1()
            .border_color(rgb(palette.border).opacity(0.65))
            .child(self.anime_section_header(
                "continue-following-all",
                "继续追番",
                "全部",
                CardList::Follows,
                palette,
                cx,
            ));
        let ContinueWatching::Ready(recent) = state else {
            let skeleton = cx.theme().skeleton;
            let placeholders = (0..count).map(|_| {
                div()
                    .flex_none()
                    .w(px(width))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .w_full()
                            .h(style.layout.cover)
                            .rounded(style.radius())
                            .bg(skeleton),
                    )
                    .child(
                        div()
                            .w_full()
                            .mt(style.layout.gap)
                            .h(style.layout.title)
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .w(relative(0.75))
                                    .h(px(12. * scale))
                                    .rounded_sm()
                                    .bg(skeleton),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .mt(style.layout.metadata_gap)
                            .h(style.layout.metadata)
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .w(relative(0.5))
                                    .h(px(10. * scale))
                                    .rounded_sm()
                                    .bg(skeleton),
                            ),
                    )
            });
            return Some(
                section.child(
                    div()
                        .id("continue-following-loading")
                        .flex()
                        .w_full()
                        .gap(px(gap))
                        .overflow_hidden()
                        .children(placeholders),
                ),
            );
        };
        let page = self.pgc_page();
        let rail = &self.pgc_library.rail;
        let content_width = count as f32 * width + (count - 1) as f32 * gap;
        let overflow = px(content_width - pane_width).max(px(0.));
        let posters: Rc<[RailPoster]> = recent
            .iter()
            .map(|item| RailPoster {
                id: item.id,
                url: item.card.cover.clone(),
            })
            .collect();
        let prepared = Rc::new(OnceCell::new());
        let coordinate_row = canvas(
            {
                let visit = Rc::downgrade(page);
                let prepared = prepared.clone();
                move |bounds, window, cx| {
                    let Some(page) = visit.upgrade() else {
                        return;
                    };
                    let indices = visible_rail_posters(
                        bounds,
                        window.content_mask().bounds,
                        count,
                        px(width),
                        px(gap),
                    );
                    if indices.is_empty() {
                        return;
                    }
                    let state = page.pgc().borrow();
                    let mut rail = state.rail_reveal.borrow_mut();
                    rail.prepare(&posters);
                    let mut reveal = rail.covers.frame(Instant::now(), !cx.reduce_motion());
                    let images = reveal_posters(
                        &mut reveal,
                        indices.clone(),
                        posters[indices.clone()]
                            .iter()
                            .map(|poster| poster.url.as_deref()),
                        window,
                        cx,
                    );
                    reveal.finish(window, cx);
                    let _ = prepared.set((indices.start, images.unwrap_or_default()));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .w(px(content_width))
        .h(style.layout.cover);
        let offset = -rail.offset().x;
        let arrows = [
            ("向左翻页", IconName::ChevronLeft, 1., offset > px(0.5)),
            (
                "向右翻页",
                IconName::ChevronRight,
                -1.,
                overflow - offset > px(0.5),
            ),
        ]
        .into_iter()
        .filter(|(_, _, _, available)| *available)
        .map(|(label, icon, direction, _)| {
            let rail = rail.clone();
            let size = px(28. * scale);
            div()
                .id(label)
                .absolute()
                .top((style.layout.cover - size) / 2.)
                .when(direction > 0., |arrow| arrow.left_2())
                .when(direction < 0., |arrow| arrow.right_2())
                .opacity(0.)
                .group_hover("continue-following", |arrow| arrow.opacity(1.))
                .child(
                    ui::page::icon_button("page", icon, label)
                        .outline()
                        .rounded_full()
                        .p_0()
                        .size(size)
                        .bg(rgb(palette.popover))
                        .border_color(rgb(palette.border))
                        .text_color(rgb(palette.ink))
                        .tab_stop(false)
                        .on_click(move |_, window, _| {
                            scroll_by(&rail, rail.bounds().size.width * (direction * 0.75), window);
                        }),
                )
        });
        Some(
            section.child(
                div()
                    .id("continue-following")
                    .group("continue-following")
                    .relative()
                    .child(
                        div()
                            .id("continue-following-rail")
                            .flex()
                            .w_full()
                            .gap(px(gap))
                            .overflow_x_scroll()
                            .restrict_scroll_to_axis()
                            .track_scroll(rail)
                            .child(coordinate_row)
                            .children(recent.into_iter().enumerate().map(|(index, item)| {
                                let url = item.card.cover.clone();
                                let prepared = prepared.clone();
                                let cover = ui::deferred_cover(move |_, _, cx| {
                                    let revealed = prepared.get().and_then(|(first, covers)| {
                                        covers.get(index.checked_sub(*first)?).cloned()
                                    });
                                    style.cover(url.as_ref(), revealed, cx)
                                });
                                div().flex_none().w(px(width)).child(Self::pgc_card(
                                    page,
                                    ("continue-following-card", item.id.get()),
                                    &PgcCardPreview::Following(
                                        item,
                                        FollowCardPresentation::Compact,
                                    ),
                                    cover,
                                    style,
                                    palette,
                                    cx,
                                ))
                            })),
                    )
                    .child(ScrollableMask::vertical_wheel(rail))
                    .children(arrows),
            ),
        )
    }

    pub(super) fn follow_menu(
        &self,
        item: &FollowedSeason,
        kind: BrowseKind,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let id = item.id;
        let status = item.status;
        let copy_link = copy_link_menu(item.card.target.address());
        let pending = self.pgc_library.list(kind).writes.contains_key(&id);
        let label = item.position().map_or_else(
            || "继续观看".to_owned(),
            |position| format!("继续观看（第{}{}）", position.episode, episode_unit(kind)),
        );
        let view = cx.weak_entity();
        let visit = Rc::downgrade(self.pgc_page());
        move |menu, window, cx| {
            let view = view.clone();
            let visit = visit.clone();
            let item = move |label: String, action| {
                let view = view.clone();
                let visit = visit.clone();
                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = view.update(cx, |view, cx| {
                        if view.active_page(&visit).is_some() && view.pgc_library.kind == kind {
                            view.activate_follow(kind, id, action, window, cx);
                        }
                    });
                })
            };
            let status_item = item.clone();
            let menu = menu
                .item(item(label.clone(), FollowAction::Resume))
                .item(item("查看番剧选集".into(), FollowAction::Episodes))
                .separator()
                .submenu("标记为", window, cx, move |mut menu, _, _| {
                    for next in FollowStatus::FOLLOWING {
                        menu = menu.item(
                            status_item(status_label(next).into(), FollowAction::SetStatus(next))
                                .checked(next == status)
                                .disabled(pending),
                        );
                    }
                    menu
                })
                .item(
                    item(
                        "取消追番".into(),
                        FollowAction::SetStatus(FollowStatus::Unfollowed),
                    )
                    .danger()
                    .disabled(pending),
                )
                .separator();
            copy_link(menu, window, cx)
        }
    }
}

pub(super) fn episode_unit(kind: BrowseKind) -> &'static str {
    match kind {
        BrowseKind::Anime => "话",
        BrowseKind::Film => "集",
    }
}

pub(super) fn follow_details(
    item: &FollowedSeason,
    kind: BrowseKind,
    presentation: FollowCardPresentation,
) -> String {
    let unit = episode_unit(kind);
    if let FollowCardPresentation::Compact = presentation {
        if item.is_complete() {
            return "已看完".into();
        }
        return match (item.position(), item.total) {
            (Some(position), Some(total)) => {
                format!("第{}{unit} / 共{total}{unit}", position.episode)
            }
            (Some(position), None) => format!("第{}{unit}", position.episode),
            (None, Some(total)) => format!("共{total}{unit}"),
            (None, None) => String::new(),
        };
    }
    let total = item.total.map(|total| format!("全{total}{unit}"));
    if item.is_complete() {
        return total.map_or_else(|| "已看完".into(), |total| format!("已看完 · {total}"));
    }
    if let Some(position) = item.position() {
        let mut label = format!("看到第{}{unit}", position.episode);
        if let Some(time) = position.elapsed.filter(|time| !time.is_zero()) {
            let seconds = time.as_secs();
            label.push_str(&format!(" {:02}:{:02}", seconds / 60, seconds % 60));
        }
        if let Some(total) = total {
            label.push_str(&format!(" / {total}"));
        }
        return label;
    }
    total
        .or_else(|| item.card.details.first().cloned())
        .unwrap_or_default()
}

fn status_label(status: FollowStatus) -> &'static str {
    match status {
        FollowStatus::Finished => "看过",
        _ => status.label(),
    }
}

fn follow_label(kind: BrowseKind) -> &'static str {
    match kind {
        BrowseKind::Anime => "追番",
        BrowseKind::Film => "追剧",
    }
}

fn kind_label(kind: BrowseKind) -> &'static str {
    match kind {
        BrowseKind::Anime => "番剧",
        BrowseKind::Film => "追剧",
    }
}

fn sort_label(sort: FollowSort) -> &'static str {
    match sort {
        FollowSort::LastWatched => "最近观看",
        FollowSort::LastUpdated => "最近更新",
        FollowSort::FollowedAt => "追番时间",
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use app_core::{
        list::HistoryPosition,
        pgc_browse::{
            AirDay, CardPage, FollowPage, FollowPosition, IndexCategory, IndexFilters, PgcCard,
            PgcWatch, PgcWatchPage, SeasonDirectory,
        },
    };
    use chrono::{DateTime, Utc};
    use http::HeaderValue;

    use super::*;

    struct History(Result<Vec<PgcWatch>, RequestError>);

    impl SeasonDirectory for History {
        fn pgc_watch_page(
            &self,
            _: Option<HistoryPosition>,
            _: &HeaderValue,
        ) -> Result<PgcWatchPage, RequestError> {
            self.0
                .clone()
                .map(|items| PgcWatchPage { items, next: None })
        }

        fn pgc_recommendations(
            &self,
            _: BrowseKind,
            _: NonZeroU32,
        ) -> Result<CardPage, RequestError> {
            unreachable!()
        }

        fn pgc_index_filters(&self, _: IndexCategory) -> Result<IndexFilters, RequestError> {
            unreachable!()
        }

        fn pgc_index_page(
            &self,
            _: IndexCategory,
            _: &IndexFilters,
            _: NonZeroU32,
        ) -> Result<CardPage, RequestError> {
            unreachable!()
        }

        fn pgc_follows(
            &self,
            _: BrowseKind,
            _: u64,
            _: NonZeroU64,
            _: &HeaderValue,
            _: Option<FollowStatus>,
        ) -> Result<FollowPage, RequestError> {
            unreachable!()
        }

        fn pgc_schedule(&self) -> Result<Vec<AirDay>, RequestError> {
            unreachable!()
        }
    }

    fn library(ids: &[u64]) -> FollowLibrary {
        FollowLibrary {
            account: NonZeroU64::MIN,
            items: ids
                .iter()
                .map(|&id| {
                    let id = NonZeroU64::new(id).unwrap();
                    FollowedSeason {
                        id,
                        card: PgcCard {
                            target: SeasonLink::Season(id),
                            season_id: Some(id),
                            title: id.to_string(),
                            cover: None,
                            badge: None,
                            details: Vec::new(),
                        },
                        status: FollowStatus::Watching,
                        total: None,
                        latest: None,
                        ongoing: true,
                        unread: false,
                        updated_at: None,
                        position: Some(FollowPosition {
                            episode: NonZeroU32::MIN,
                            elapsed: None,
                        }),
                        watch: None,
                    }
                })
                .collect(),
            history_error: None,
        }
    }

    fn history(results: Result<&[(u64, i64)], RequestError>, ids: &[u64]) -> FollowWatchHistory {
        let watches = results.map(|watches| {
            watches
                .iter()
                .map(|&(id, timestamp)| PgcWatch {
                    season: NonZeroU64::new(id).unwrap(),
                    episode: NonZeroU64::MIN,
                    number: Some(NonZeroU32::MIN),
                    viewed_at: DateTime::<Utc>::from_timestamp(timestamp, 0).unwrap(),
                    progress: None,
                    duration: None,
                })
                .collect()
        });
        FollowLibrary::watch_history(
            &History(watches),
            &HeaderValue::from_static("test"),
            ids.iter().map(|&id| NonZeroU64::new(id).unwrap()).collect(),
            || false,
        )
    }

    fn continue_ids(list: &FollowList) -> Vec<u64> {
        match list.continue_watching_state(false, true) {
            ContinueWatching::Ready(items) => items.iter().map(|item| item.id.get()).collect(),
            ContinueWatching::Loading(_) | ContinueWatching::Hidden => Vec::new(),
        }
    }

    #[test]
    fn continue_rail_reserves_skeleton_while_loading_for_signed_in_users() {
        let mut list = FollowList::default();
        assert!(matches!(
            list.continue_watching_state(true, false),
            ContinueWatching::Hidden
        ));
        assert!(matches!(
            list.continue_watching_state(true, true),
            ContinueWatching::Loading(8)
        ));

        let pending = list.stage(library(&[1, 2]));
        assert!(matches!(
            list.continue_watching_state(true, true),
            ContinueWatching::Loading(2)
        ));
        assert!(matches!(
            list.continue_watching_state(false, true),
            ContinueWatching::Hidden
        ));

        list.finish_history(pending, history(Ok(&[(1, 10), (2, 20)]), &[1, 2]));
        assert_eq!(continue_ids(&list), [2, 1]);
    }

    #[test]
    fn follows_can_render_before_history_but_continue_waits_for_the_merged_order() {
        let mut list = FollowList::default();
        let pending = list.stage(library(&[1, 2]));
        assert!(list.library().is_some());
        assert!(continue_ids(&list).is_empty());

        list.finish_history(pending, history(Ok(&[(1, 10), (2, 20)]), &[1, 2]));
        assert_eq!(continue_ids(&list), [2, 1]);
    }

    #[test]
    fn refresh_keeps_the_previous_merged_order_until_the_new_history_is_ready() {
        let mut list = FollowList::default();
        let pending = list.stage(library(&[1, 2]));
        list.finish_history(pending, history(Ok(&[(1, 10), (2, 20)]), &[1, 2]));

        let pending = list.stage(library(&[2, 3]));
        assert_eq!(continue_ids(&list), [2, 1]);

        list.finish_history(pending, history(Ok(&[(2, 20), (3, 30)]), &[2, 3]));
        assert_eq!(continue_ids(&list), [3, 2]);
    }

    #[test]
    fn a_failed_history_refresh_preserves_the_last_merged_rail() {
        let mut list = FollowList::default();
        let pending = list.stage(library(&[1, 2]));
        list.finish_history(pending, history(Ok(&[(1, 10), (2, 20)]), &[1, 2]));

        let pending = list.stage(library(&[2, 3]));
        let error = RequestError::InvalidResponse("history unavailable".into());
        list.finish_history(pending, history(Err(error), &[2, 3]));
        assert_eq!(continue_ids(&list), [2, 1]);
        assert!(list.library().unwrap().history_error.is_some());
    }

    #[test]
    fn a_scrolled_rail_reveals_only_the_posters_intersecting_the_viewport() {
        let rail = Bounds::new(point(px(-135.), px(0.)), size(px(506.), px(160.)));
        let viewport = Bounds::new(point(px(0.), px(10.)), size(px(240.), px(300.)));
        let visible = visible_rail_posters(rail, viewport, 4, px(120.), px(10.));
        assert_eq!(visible, 1..3);
    }
}
