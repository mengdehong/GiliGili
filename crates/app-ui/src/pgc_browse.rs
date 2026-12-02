use std::{cell::RefCell, rc::Rc};

use app_core::{
    Application, RequestError,
    pgc_browse::{AirDay, CardPage, FilmCategory, IndexCategory, IndexFilters, PgcCard},
};
use gpui_kit::{
    Context, Div, FontWeight, ObjectFit, Task, Window,
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};

use crate::{
    MainView, PageContent, PageState, PlaybackLink, account_view,
    detail::VideoIdentity,
    navigation::{Destination, HomeTab, Page, Route},
    ui::{self, Palette},
};

pub(crate) use app_core::pgc_browse::BrowseKind;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Cards(CardList),
    Schedule,
}

impl Default for Mode {
    fn default() -> Self {
        Self::Cards(CardList::Recommendations)
    }
}

impl Mode {
    fn label(self, kind: BrowseKind) -> &'static str {
        match self {
            Self::Cards(CardList::Recommendations) => "推荐",
            Self::Cards(CardList::Follows) => match kind {
                BrowseKind::Anime => "最近追番",
                BrowseKind::Film => "最近追剧",
            },
            Self::Cards(CardList::Index) => "索引",
            Self::Schedule => "追番时间表",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CardList {
    Recommendations,
    Follows,
    Index,
}

#[derive(Default)]
pub(crate) struct PgcBrowse {
    mode: Mode,
    recommendations: PagedCards,
    follows: PagedCards,
    index: Index,
    schedule: Schedule,
}

impl PgcBrowse {
    fn cards(&self, list: CardList) -> &PagedCards {
        match list {
            CardList::Recommendations => &self.recommendations,
            CardList::Follows => &self.follows,
            CardList::Index => &self.index.cards,
        }
    }

    fn cards_mut(&mut self, list: CardList) -> &mut PagedCards {
        match list {
            CardList::Recommendations => &mut self.recommendations,
            CardList::Follows => &mut self.follows,
            CardList::Index => &mut self.index.cards,
        }
    }

    fn index_category(&self, kind: BrowseKind) -> IndexCategory {
        match kind {
            BrowseKind::Anime => IndexCategory::Anime,
            BrowseKind::Film => IndexCategory::Film(self.index.film_category),
        }
    }
}

#[derive(Default)]
struct Index {
    film_category: FilmCategory,
    filters: Read<IndexFilters>,
    cards: PagedCards,
}

#[derive(Default)]
struct Schedule {
    selected: Option<u64>,
    days: Read<Vec<AirDay>>,
}

#[derive(Default)]
enum Read<T> {
    #[default]
    Idle,
    Loading {
        _task: Task<()>,
    },
    Ready(T),
    Failed(RequestError),
}

impl<T> From<Result<T, RequestError>> for Read<T> {
    fn from(result: Result<T, RequestError>) -> Self {
        match result {
            Ok(value) => Self::Ready(value),
            Err(error) => Self::Failed(error),
        }
    }
}

#[derive(Default)]
struct PagedCards {
    cards: Vec<PgcCard>,
    status: CardLoad,
}

enum CardLoad {
    Available(u32),
    Loading { _task: Task<()> },
    Failed { page: u32, error: RequestError },
    Guest,
    Finished,
}

impl Default for CardLoad {
    fn default() -> Self {
        Self::Available(1)
    }
}

enum CardRequest {
    Recommendations,
    Follows,
    Index(IndexCategory, IndexFilters),
}

impl CardRequest {
    fn fetch(
        self,
        api: &Application,
        kind: BrowseKind,
        page: u32,
    ) -> Result<Option<CardPage>, RequestError> {
        match self {
            Self::Recommendations => api
                .season_directory()
                .pgc_recommendations(kind, page)
                .map(Some),
            Self::Follows => {
                let Some(identity) = VideoIdentity::selected(api)? else {
                    return Ok(None);
                };
                let account = identity.account();
                api.season_directory()
                    .pgc_follows(kind, page.into(), account.mid, account.cookie, None)
                    .map(Some)
            }
            Self::Index(category, filters) => api
                .season_directory()
                .pgc_index_page(category, &filters, page)
                .map(Some),
        }
    }
}

impl PageState {
    fn pgc(&self) -> &RefCell<PgcBrowse> {
        match &self.content {
            PageContent::Pgc(state) => state,
            _ => unreachable!(),
        }
    }
}

impl MainView {
    fn pgc_page(&self) -> &Rc<PageState> {
        self.current_page().expect("pgc browse page is active")
    }

    pub(crate) fn enter_pgc(&mut self, kind: BrowseKind, cx: &mut Context<Self>) {
        let page = self.pgc_page();
        let mode = page.pgc().borrow().mode;
        match mode {
            Mode::Cards(CardList::Index)
                if matches!(page.pgc().borrow().index.filters, Read::Idle) =>
            {
                Self::load_pgc_filters(page, kind, cx);
            }
            Mode::Cards(list)
                if matches!(
                    page.pgc().borrow().cards(list).status,
                    CardLoad::Available(1)
                ) =>
            {
                Self::load_pgc_cards(page, kind, list, cx);
            }
            Mode::Schedule if matches!(page.pgc().borrow().schedule.days, Read::Idle) => {
                Self::load_pgc_schedule(page, cx);
            }
            _ => {}
        }
    }

    pub(crate) fn refresh_pgc_account(&mut self, cx: &mut Context<Self>) {
        for (_, page) in self.history.pages() {
            if let PageContent::Pgc(state) = &page.content {
                let mut state = state.borrow_mut();
                state.follows = PagedCards::default();
                if state.mode == Mode::Cards(CardList::Follows) {
                    page.reset_scroll();
                }
            }
        }
        let kind = match self.history.current() {
            Route::List(Page::Home(HomeTab::Anime) | Page::Section(Destination::Anime), _) => {
                BrowseKind::Anime
            }
            Route::List(Page::Home(HomeTab::Film), _) => BrowseKind::Film,
            _ => return,
        };
        let page = self.pgc_page();
        if page.pgc().borrow().mode == Mode::Cards(CardList::Follows) {
            Self::load_pgc_cards(page, kind, CardList::Follows, cx);
        }
    }

    fn load_pgc_cards(
        visit: &Rc<PageState>,
        kind: BrowseKind,
        list: CardList,
        cx: &mut Context<Self>,
    ) {
        let mut state = visit.pgc().borrow_mut();
        let (CardLoad::Available(page) | CardLoad::Failed { page, .. }) = state.cards(list).status
        else {
            return;
        };
        let request = match list {
            CardList::Recommendations => CardRequest::Recommendations,
            CardList::Follows => CardRequest::Follows,
            CardList::Index => {
                let Read::Ready(filters) = &state.index.filters else {
                    return;
                };
                CardRequest::Index(state.index_category(kind), filters.clone())
            }
        };
        let target = Rc::downgrade(visit);
        let api = crate::application(cx);
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { request.fetch(&api, kind, page) })
                .await;
            let Some(target) = target.upgrade() else {
                return;
            };
            let _ = view.update(cx, |_, cx| {
                let state = &mut target.pgc().borrow_mut();
                let state = state.cards_mut(list);
                state.status = match result {
                    Ok(Some(result)) => {
                        state.cards.extend(result.cards);
                        if result.has_next {
                            CardLoad::Available(page + 1)
                        } else {
                            CardLoad::Finished
                        }
                    }
                    Ok(None) => CardLoad::Guest,
                    Err(error) => CardLoad::Failed { page, error },
                };
                cx.notify();
            });
        });
        state.cards_mut(list).status = CardLoad::Loading { _task: task };
        cx.notify();
    }

    fn load_pgc_filters(visit: &Rc<PageState>, kind: BrowseKind, cx: &mut Context<Self>) {
        let category = visit.pgc().borrow().index_category(kind);
        let target = Rc::downgrade(visit);
        let api = crate::application(cx);
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api.season_directory().pgc_index_filters(category) })
                .await;
            let Some(target) = target.upgrade() else {
                return;
            };
            let _ = view.update(cx, |_, cx| {
                let loaded = result.is_ok();
                target.pgc().borrow_mut().index.filters = result.into();
                if loaded {
                    Self::load_pgc_cards(&target, kind, CardList::Index, cx);
                } else {
                    cx.notify();
                }
            });
        });
        visit.pgc().borrow_mut().index.filters = Read::Loading { _task: task };
        cx.notify();
    }

    fn load_pgc_schedule(visit: &Rc<PageState>, cx: &mut Context<Self>) {
        let target = Rc::downgrade(visit);
        let api = crate::application(cx);
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api.season_directory().pgc_schedule() })
                .await;
            let Some(target) = target.upgrade() else {
                return;
            };
            let _ = view.update(cx, |_, cx| {
                let state = &mut target.pgc().borrow_mut().schedule;
                if let Ok(days) = &result {
                    state.selected = days
                        .iter()
                        .find(|day| Some(day.timestamp) == state.selected)
                        .or_else(|| days.iter().find(|day| day.today))
                        .or_else(|| days.first())
                        .map(|day| day.timestamp);
                }
                state.days = result.into();
                cx.notify();
            });
        });
        visit.pgc().borrow_mut().schedule.days = Read::Loading { _task: task };
        cx.notify();
    }

    pub(crate) fn pgc_contents(
        &self,
        kind: BrowseKind,
        width: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let mode = self.pgc_page().pgc().borrow().mode;
        let modes = [
            Some(Mode::Cards(CardList::Recommendations)),
            Some(Mode::Cards(CardList::Follows)),
            (kind == BrowseKind::Anime).then_some(Mode::Schedule),
            Some(Mode::Cards(CardList::Index)),
        ];
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div().flex().flex_wrap().gap_2().children(
                    modes
                        .into_iter()
                        .flatten()
                        .enumerate()
                        .map(|(index, item)| {
                            ui::button(("pgc-mode", index), item.label(kind), item == mode)
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.pgc_page().pgc().borrow_mut().mode = item;
                                    view.enter_pgc(kind, cx);
                                    cx.notify();
                                }))
                        }),
                ),
            )
            .child(match mode {
                Mode::Cards(CardList::Index) => {
                    self.pgc_index(kind, width, palette, cx).into_any_element()
                }
                Mode::Cards(list) => self
                    .pgc_card_list(kind, list, width, palette, cx)
                    .into_any_element(),
                Mode::Schedule => self.pgc_schedule(width, palette, cx).into_any_element(),
            })
    }

    fn pgc_card_list(
        &self,
        kind: BrowseKind,
        list: CardList,
        width: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let pgc = self.pgc_page().pgc().borrow();
        let state = pgc.cards(list);
        let empty = state.cards.is_empty();
        let load = |label| {
            ui::button("pgc-load-cards", label, false).on_click(cx.listener(
                move |view, _, _, cx| Self::load_pgc_cards(view.pgc_page(), kind, list, cx),
            ))
        };
        let footer = match &state.status {
            CardLoad::Loading { .. } => {
                Some(ui::notice(palette, "正在加载…", None).into_any_element())
            }
            CardLoad::Failed { error, .. } => Some(
                ui::notice(palette, "列表加载失败", Some(&error.to_string()))
                    .child(load("重新加载"))
                    .into_any_element(),
            ),
            CardLoad::Guest => Some(
                ui::notice(palette, "请登录主账号", None)
                    .child(
                        ui::button("pgc-sign-in", "账号与登录", true).on_click(cx.listener(
                            |view, _, _, cx| {
                                account_view::open_or_focus(&mut view.account_window, cx)
                            },
                        )),
                    )
                    .into_any_element(),
            ),
            CardLoad::Available(_) => Some(load("加载更多").into_any_element()),
            CardLoad::Finished if empty => {
                let label = match list {
                    CardList::Recommendations => "暂无推荐作品",
                    CardList::Follows => match kind {
                        BrowseKind::Anime => "暂无追番",
                        BrowseKind::Film => "暂无追剧",
                    },
                    CardList::Index => "没有符合条件的作品",
                };
                Some(ui::notice(palette, label, None).into_any_element())
            }
            CardLoad::Finished => None,
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .when(!empty, |section| {
                section.child(self.pgc_grid(&state.cards, width, palette, cx))
            })
            .children(footer)
    }

    fn pgc_index(&self, kind: BrowseKind, width: f32, palette: Palette, cx: &Context<Self>) -> Div {
        let page = self.pgc_page().pgc().borrow();
        let category = page.index_category(kind);
        let filters = match &page.index.filters {
            Read::Idle | Read::Loading { .. } => {
                ui::notice(palette, "正在加载索引…", None).into_any_element()
            }
            Read::Failed(error) => ui::notice(palette, "索引加载失败", Some(&error.to_string()))
                .child(
                    ui::button("pgc-filter-retry", "重新加载", false).on_click(cx.listener(
                        move |view, _, _, cx| Self::load_pgc_filters(view.pgc_page(), kind, cx),
                    )),
                )
                .into_any_element(),
            Read::Ready(filters) => div()
                .flex()
                .flex_wrap()
                .gap_2()
                .children(filters.groups().iter().enumerate().map(|(group, filter)| {
                    let view = cx.weak_entity();
                    let selected = filter.selected();
                    let options = filter.options().map(str::to_owned).collect::<Vec<_>>();
                    Button::new(("pgc-filter", group))
                        .label(filter.label())
                        .icon(IconName::ChevronDown)
                        .dropdown_menu(move |mut menu, _, _| {
                            menu = menu.scrollable(true).max_h(px(340.));
                            for (option, label) in options.iter().enumerate() {
                                let view = view.clone();
                                menu = menu.item(
                                    PopupMenuItem::new(label.clone())
                                        .checked(option == selected)
                                        .on_click(move |_, _, cx| {
                                            let _ = view.update(cx, |view, cx| {
                                                view.select_pgc_filter(
                                                    kind, category, group, option, cx,
                                                );
                                            });
                                        }),
                                );
                            }
                            menu
                        })
                }))
                .into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .when(kind == BrowseKind::Film, |section| {
                section.child(div().flex().flex_wrap().gap_2().children(
                    FilmCategory::ALL.into_iter().map(|item| {
                        ui::button(
                            ("pgc-film-category", item as usize),
                            item.label(),
                            category == IndexCategory::Film(item),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            let Some(page) = view
                                .current_page()
                                .filter(|page| matches!(&page.content, PageContent::Pgc(_)))
                            else {
                                return;
                            };
                            if page.pgc().borrow().index.film_category != item {
                                page.pgc().borrow_mut().index = Index {
                                    film_category: item,
                                    ..Index::default()
                                };
                                Self::load_pgc_filters(view.pgc_page(), BrowseKind::Film, cx);
                            }
                        }))
                    }),
                ))
            })
            .child(filters)
            .when(matches!(page.index.filters, Read::Ready(_)), |section| {
                section.child(self.pgc_card_list(kind, CardList::Index, width, palette, cx))
            })
    }

    fn select_pgc_filter(
        &mut self,
        kind: BrowseKind,
        category: IndexCategory,
        group: usize,
        option: usize,
        cx: &mut Context<Self>,
    ) {
        let mut page = self.pgc_page().pgc().borrow_mut();
        if page.index_category(kind) != category {
            return;
        }
        if let Read::Ready(filters) = &mut page.index.filters
            && filters.select(group, option)
        {
            page.index.cards = PagedCards::default();
            drop(page);
            Self::load_pgc_cards(self.pgc_page(), kind, CardList::Index, cx);
        }
    }

    fn pgc_schedule(&self, width: f32, palette: Palette, cx: &Context<Self>) -> Div {
        let state = &self.pgc_page().pgc().borrow().schedule;
        let refresh = || {
            ui::button("pgc-refresh-schedule", "刷新时间表", false).on_click(
                cx.listener(|view, _, _, cx| Self::load_pgc_schedule(view.pgc_page(), cx)),
            )
        };
        let Read::Ready(days) = &state.days else {
            return match &state.days {
                Read::Failed(error) => {
                    ui::notice(palette, "时间表加载失败", Some(&error.to_string())).child(refresh())
                }
                _ => ui::notice(palette, "正在加载时间表…", None),
            };
        };
        let contents = match days
            .iter()
            .find(|day| Some(day.timestamp) == state.selected)
        {
            Some(day) if !day.cards.is_empty() => self.pgc_grid(&day.cards, width, palette, cx),
            Some(_) => ui::notice(palette, "当天暂无更新", None),
            None => ui::notice(palette, "暂无更新日期", None),
        };
        let dates = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(days.iter().enumerate().map(|(index, day)| {
                let timestamp = day.timestamp;
                let weekday = match day.weekday {
                    1 => "周一",
                    2 => "周二",
                    3 => "周三",
                    4 => "周四",
                    5 => "周五",
                    6 => "周六",
                    7 => "周日",
                    _ => "",
                };
                let label = format!("{} {}", day.date, if day.today { "今天" } else { weekday });
                ui::button(
                    ("pgc-schedule-date", index),
                    &label,
                    Some(timestamp) == state.selected,
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.pgc_page().pgc().borrow_mut().schedule.selected = Some(timestamp);
                    cx.notify();
                }))
            }));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().flex().justify_end().child(refresh()))
            .child(dates)
            .child(contents)
    }

    fn pgc_grid(&self, cards: &[PgcCard], width: f32, palette: Palette, cx: &Context<Self>) -> Div {
        let scale = self.settings.scale();
        let gap = crate::navigation::chrome::CARD_GAP * scale;
        let columns = ((width + gap) / (144. * scale + gap)).floor().max(1.);
        let card_width = ((width - gap * (columns - 1.)) / columns).clamp(1., 192. * scale);
        div()
            .grid()
            .grid_cols(columns as u16)
            .w(px(card_width * columns + gap * (columns - 1.)))
            .gap_x(px(gap))
            .gap_y(px(24. * scale))
            .children(cards.iter().enumerate().map(|(index, card)| {
                let target = card.target;
                let poster = div()
                    .relative()
                    .w_full()
                    .h(px(card_width * 4. / 3.))
                    .child(ui::cover(card.cover.as_ref(), ObjectFit::Cover))
                    .children(card.badge.as_ref().map(|badge| {
                        let vip = badge.contains("会员");
                        let mut badge = ui::badge(
                            palette,
                            if vip {
                                "大会员".into()
                            } else {
                                badge.clone()
                            },
                            None,
                            false,
                        );
                        if vip {
                            badge = badge.text_color(rgb(palette.ink));
                        }
                        div().absolute().top_2().right_2().child(badge)
                    }));
                Button::new(("pgc-card", index))
                    .ghost()
                    .p_0()
                    .h_auto()
                    .w_full()
                    .min_w_0()
                    .accessibility_label(card.title.clone())
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(6. * scale))
                            .child(poster)
                            .child(
                                div()
                                    .w_full()
                                    .h(px(44. * scale))
                                    .overflow_hidden()
                                    .text_size(px(14. * scale))
                                    .line_height(px(22. * scale))
                                    .font_weight(FontWeight::MEDIUM)
                                    .whitespace_normal()
                                    .line_clamp(2)
                                    .child(card.title.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12. * scale))
                                    .line_height(px(18. * scale))
                                    .text_color(rgb(palette.muted))
                                    .child(card.details.join(" · ")),
                            ),
                    )
                    .on_click(cx.listener(move |view, _, window: &mut Window, cx| {
                        view.open_playback_link(
                            PlaybackLink::Season(target, None),
                            None,
                            window,
                            cx,
                        );
                    }))
            }))
    }
}
