use std::{
    collections::BTreeMap,
    num::NonZeroU64,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use app_core::{
    RequestError,
    pgc::{FollowStatus, SeasonLink},
    pgc_browse::{FollowFilter, FollowLibrary, FollowResume, FollowSort, FollowedSeason},
};
use gpui_kit::{
    Anchor, Context, Div, ScrollHandle, Task, Window,
    assets::IconName,
    component::{
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
        scroll::ScrollableMask,
    },
    div,
    prelude::*,
    px, rems, rgb,
};

use super::{BrowseKind, CardList, FollowCardPresentation, PgcCardPreview, PgcCardStyle};
use crate::{
    MainView,
    content::{CardGrid, copy_link_menu},
    detail::VideoIdentity,
    navigation::links::SeasonOpen,
    settings_view::{OpenSettings, Section},
    ui::{
        self, Palette,
        browse::{SubTabAlignment, filter_button, scroll_by, sub_tab, sub_tab_bar},
    },
};

const UNDO_WINDOW: Duration = Duration::from_secs(5);
const REFRESH_AFTER: Duration = Duration::from_secs(90);
const CONTINUE_FOLLOWING_LIMIT: u16 = 8;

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
    library: Option<FollowLibrary>,
    fetch: Option<FollowFetch>,
    loaded_at: Option<Instant>,
    error: Option<RequestError>,
    writes: BTreeMap<NonZeroU64, FollowWrite>,
    notice: Option<String>,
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
            .library
            .as_ref()
            .map_or_else(Vec::new, |library| {
                library.select(filter, self.updates_only, self.sort)
            })
    }

    pub(super) fn follows_anime(&self, id: NonZeroU64) -> bool {
        self.anime.library.as_ref().is_some_and(|library| {
            library
                .items
                .iter()
                .any(|item| item.id == id && item.status != FollowStatus::Unfollowed)
        })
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
                                list.library = None;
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
            if view
                .update(cx, |view, cx| {
                    let list = view.pgc_library.list_mut(kind);
                    list.library = Some(library);
                    list.loaded_at = Some(Instant::now());
                    cx.notify();
                })
                .is_err()
            {
                return;
            }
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
                if let Some(library) = &mut list.library {
                    library.merge_history(history);
                }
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
        let Some(library) = &list.library else {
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
        if let Some(library) = &mut list.library
            && let Some(item) = library.items.iter_mut().find(|item| item.id == id)
        {
            item.status = status;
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
                if list.library.as_ref().map(|library| library.account) != Some(account)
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
        let library = list.library.as_ref()?;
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
        } else if list.fetch.is_some() && list.library.is_none() {
            Some(ui::notice(palette, "正在更新追番…", None))
        } else if list.library.is_none() {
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
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.follow_controls(palette, cx))
            .children(
                list.library
                    .as_ref()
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
                    let label = list.library.as_ref().map_or_else(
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
        page.pgc().borrow().keyboard.borrow_mut().clear();
        page.reset_scroll();
    }

    pub(super) fn continue_following(
        &self,
        grid: CardGrid,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let library = self.pgc_library.anime.library.as_ref()?;
        let recent = library.select(FollowFilter::Watching, false, FollowSort::LastWatched);
        let recent: Vec<_> = recent
            .into_iter()
            .filter(|item| item.watch.is_some() || item.position().is_some())
            .take(usize::from(CONTINUE_FOLLOWING_LIMIT))
            .collect();
        if recent.is_empty() {
            return None;
        }
        let scale = self.settings.scale();
        let gap = grid.gap;
        let pane_width = grid.width * f32::from(grid.columns) + gap * f32::from(grid.columns - 1);
        let limit = f32::from(CONTINUE_FOLLOWING_LIMIT);
        let width = (pane_width - gap * (limit - 1.)) / limit;
        let width = if recent.len() < usize::from(CONTINUE_FOLLOWING_LIMIT) {
            width.min(grid.width)
        } else {
            width
        }
        .max(120. * scale);
        let style = PgcCardStyle::new(BrowseKind::Anime, CardGrid { width, ..grid }, scale, window);
        let page = self.pgc_page();
        let rail = &self.pgc_library.rail;
        let count = recent.len() as f32;
        let overflow = px(count * width + (count - 1.) * gap - pane_width).max(px(0.));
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
            div()
                .flex()
                .flex_col()
                .gap_2()
                .pb_3()
                .border_b_1()
                .border_color(rgb(palette.border).opacity(0.65))
                .child(self.anime_section_header(
                    "continue-following-all",
                    "继续追番",
                    "全部 ›",
                    CardList::Follows,
                    cx,
                ))
                .child(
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
                                .children(recent.into_iter().enumerate().map(|(index, item)| {
                                    div().flex_none().w(px(width)).child(Self::pgc_card(
                                        page,
                                        index,
                                        &PgcCardPreview::Following(
                                            item,
                                            FollowCardPresentation::Compact,
                                        ),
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
