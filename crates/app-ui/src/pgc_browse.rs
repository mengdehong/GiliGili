use std::{cell::RefCell, num::NonZeroU32, rc::Rc};

use app_core::{
    Application, RequestError,
    links::LinkTarget,
    pgc::SeasonLink,
    pgc_browse::{
        AirDay, CardPage, FilmCategory, IndexCategory, IndexField, IndexFilters, IndexGroup,
        PgcCard,
    },
};
use gpui_kit::{
    Anchor, App, Context, Div, FontWeight, ObjectFit, Window,
    assets::IconName,
    component::{
        button::{Button, ButtonVariants},
        menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};

use crate::{
    MainView, PageContent, PageState, PlaybackLink,
    content::{
        BrowseCardLayout, CardGrid, GridSelection, PaginationTrigger, adjacent_category,
        browse_sections, copy_link_menu, selection_outline,
    },
    detail::VideoIdentity,
    navigation::{
        Destination, HomeTab, Page, Route,
        chrome::{TOOLBAR_BUTTON, ToolbarButton, ToolbarTab, toolbar_tabs_menu},
    },
    settings_view::{OpenSettings, Section},
    shortcuts::GridCommand,
    ui::{
        self, AppendPage, Palette, Read,
        browse::{
            FilterBar, FilterSelection, ScrollArrows, SubTabAlignment, filter_select,
            reset_filters, sort_select, sub_tab, sub_tab_bar,
        },
    },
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
            Self::Schedule => "时间表",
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
    keyboard: RefCell<GridSelection<SeasonLink>>,
    mode: Mode,
    recommendations: PagedCards,
    follows: PagedCards,
    index: Index,
    schedule: Schedule,
}

impl PgcBrowse {
    fn active_cards(&self) -> &[PgcCard] {
        match self.mode {
            Mode::Cards(list) => &self.cards(list).cards,
            Mode::Schedule => self
                .schedule
                .selected_day()
                .map_or(&[], |day| day.cards.as_slice()),
        }
    }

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

enum IndexEdit {
    Select { group: usize, option: usize },
    Reset,
}

type EditIndex = Rc<dyn Fn(IndexEdit, &mut App)>;

#[derive(Clone)]
struct IndexChoices {
    group: usize,
    selected: usize,
    labels: Vec<String>,
}

impl IndexChoices {
    fn new(group: usize, filter: &IndexGroup) -> Self {
        Self {
            group,
            selected: filter.selected(),
            labels: filter.options().map(str::to_owned).collect(),
        }
    }

    fn menu(&self, mut menu: PopupMenu, edit: &EditIndex) -> PopupMenu {
        menu = menu.scrollable(true).max_h(px(340.));
        let group = self.group;
        for (option, label) in self.labels.iter().enumerate() {
            let edit = edit.clone();
            menu = menu.item(
                PopupMenuItem::new(label.clone())
                    .checked(option == self.selected)
                    .on_click(move |_, _, cx| edit(IndexEdit::Select { group, option }, cx)),
            );
        }
        menu
    }
}

#[derive(Default)]
struct Schedule {
    selected: Option<u64>,
    days: Read<Vec<AirDay>>,
}

impl Schedule {
    fn selected_day(&self) -> Option<&AirDay> {
        let Read::Ready(days) = &self.days else {
            return None;
        };
        days.iter().find(|day| Some(day.timestamp) == self.selected)
    }
}

#[derive(Default)]
struct PagedCards {
    cards: Vec<PgcCard>,
    status: AppendPage,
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
        page: NonZeroU32,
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
                    .pgc_follows(kind, page.get().into(), account.mid, account.cookie, None)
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
                    AppendPage::Available(NonZeroU32::MIN)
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
            Route::List(Page::Section(Destination::Anime), _) => BrowseKind::Anime,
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
        let Some(page) = state.cards(list).status.page_to_load() else {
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
                        AppendPage::after(page, result.has_next)
                    }
                    Ok(None) => AppendPage::LoginRequired,
                    Err(error) => AppendPage::Failed { page, error },
                };
                cx.notify();
            });
        });
        state.cards_mut(list).status = AppendPage::Loading { _task: task };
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

    pub(crate) fn anime_toolbar_tabs(&self, cx: &Context<Self>) -> Vec<ToolbarTab> {
        self.pgc_toolbar_tabs(BrowseKind::Anime, cx)
    }

    pub(crate) fn film_mode_menu(&self, cx: &Context<Self>) -> ToolbarButton {
        toolbar_tabs_menu(
            "film-modes",
            self.pgc_toolbar_tabs(BrowseKind::Film, cx),
            "影视浏览方式",
        )
    }

    fn pgc_toolbar_tabs(&self, kind: BrowseKind, cx: &Context<Self>) -> Vec<ToolbarTab> {
        let page = self.pgc_page();
        let active = page.pgc().borrow().mode;
        [
            Some(Mode::Cards(CardList::Recommendations)),
            Some(Mode::Cards(CardList::Follows)),
            (kind == BrowseKind::Anime).then_some(Mode::Schedule),
            Some(Mode::Cards(CardList::Index)),
        ]
        .into_iter()
        .flatten()
        .map(|mode| {
            let visit = Rc::downgrade(page);
            ToolbarTab::new(
                mode.label(kind),
                mode == active,
                cx.listener(move |view, _, _, cx| {
                    let Some(page) = view.active_page(&visit) else {
                        return;
                    };
                    if page.pgc().borrow().mode == mode {
                        return;
                    }
                    let mut state = page.pgc().borrow_mut();
                    state.mode = mode;
                    state.keyboard.get_mut().clear();
                    drop(state);
                    page.reset_scroll();
                    view.enter_pgc(kind, cx);
                    cx.notify();
                }),
            )
        })
        .collect()
    }

    pub(crate) fn pgc_refresh_action(&self, cx: &Context<Self>) -> ToolbarButton {
        ToolbarButton::icon(
            Self::icon_button(
                "pgc-refresh",
                IconName::RefreshCw,
                "刷新番剧",
                TOOLBAR_BUTTON,
            )
            .on_click(cx.listener(|view, _, _, cx| view.refresh_pgc(BrowseKind::Anime, cx))),
        )
    }

    pub(crate) fn refresh_pgc(&mut self, kind: BrowseKind, cx: &mut Context<Self>) {
        let page = self.pgc_page();
        let mode = page.pgc().borrow().mode;
        page.reset_scroll();
        match mode {
            Mode::Cards(list) => {
                let mut state = page.pgc().borrow_mut();
                *state.cards_mut(list) = PagedCards::default();
                let needs_filters =
                    list == CardList::Index && !matches!(state.index.filters, Read::Ready(_));
                drop(state);
                if needs_filters {
                    Self::load_pgc_filters(page, kind, cx);
                } else {
                    Self::load_pgc_cards(page, kind, list, cx);
                }
            }
            Mode::Schedule => Self::load_pgc_schedule(page, cx),
        }
    }

    pub(crate) fn pgc_grid_available(&self, kind: BrowseKind, command: GridCommand) -> bool {
        let state = self.pgc_page().pgc().borrow();
        match command {
            GridCommand::Top => true,
            GridCommand::PreviousCategory | GridCommand::NextCategory => {
                state.mode == Mode::Schedule
                    || (kind == BrowseKind::Film && state.mode == Mode::Cards(CardList::Index))
            }
            _ => state.keyboard.borrow().has_items(),
        }
    }

    pub(crate) fn navigate_pgc_grid(
        &mut self,
        kind: BrowseKind,
        command: GridCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let page = self.pgc_page().clone();
        match command {
            GridCommand::Top => {
                page.pgc().borrow().keyboard.borrow_mut().clear();
                page.reset_scroll();
            }
            GridCommand::PreviousCategory | GridCommand::NextCategory => {
                let mut state = page.pgc().borrow_mut();
                let next = command == GridCommand::NextCategory;
                match state.mode {
                    Mode::Cards(CardList::Index) if kind == BrowseKind::Film => {
                        if let Some(item) =
                            adjacent_category(&FilmCategory::ALL, state.index.film_category, next)
                        {
                            state.index = Index {
                                film_category: item,
                                ..Index::default()
                            };
                            state.keyboard.get_mut().clear();
                            drop(state);
                            page.reset_scroll();
                            Self::load_pgc_filters(&page, kind, cx);
                        }
                    }
                    Mode::Schedule => {
                        if let (Some(active), Read::Ready(days)) =
                            (state.schedule.selected, &state.schedule.days)
                        {
                            let dates: Vec<_> = days.iter().map(|day| day.timestamp).collect();
                            if let Some(date) = adjacent_category(&dates, active, next) {
                                state.schedule.selected = Some(date);
                                state.keyboard.get_mut().clear();
                                page.reset_scroll();
                            }
                        }
                    }
                    _ => return false,
                }
            }
            _ => {
                let state = page.pgc().borrow();
                let mut keyboard = state.keyboard.borrow_mut();
                keyboard.sync_focus(window);
                let target = keyboard.navigate(command);
                let Some(target) = target.filter(|target| {
                    state
                        .active_cards()
                        .iter()
                        .any(|card| card.target == *target)
                }) else {
                    return false;
                };
                drop(keyboard);
                drop(state);
                match command {
                    GridCommand::Open => {
                        self.open_playback_link(
                            PlaybackLink::Season(target, None),
                            None,
                            window,
                            cx,
                        );
                    }
                    GridCommand::OpenInNewWindow => {
                        if let Some(link) = LinkTarget::parse(&target.address()) {
                            self.open_link_in_new_window(link, window, cx);
                        }
                    }
                    _ => self.grid_focus.focus(window, cx),
                }
            }
        }
        cx.notify();
        true
    }

    pub(crate) fn pgc_contents(
        &self,
        kind: BrowseKind,
        grid: CardGrid,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let state = self.pgc_page().pgc().borrow();
        state
            .keyboard
            .borrow_mut()
            .layout(state.active_cards().iter().map(|card| card.target));
        match state.mode {
            Mode::Cards(CardList::Index) => self.pgc_index(kind, grid, palette, window, cx),
            Mode::Cards(list) => browse_sections(None::<Div>, self.settings.scale())
                .child(self.pgc_card_list(kind, list, grid, palette, window, cx)),
            Mode::Schedule => self.pgc_schedule(grid, palette, window, cx),
        }
    }

    fn pgc_card_list(
        &self,
        kind: BrowseKind,
        list: CardList,
        grid: CardGrid,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let page = self.pgc_page();
        let pgc = page.pgc().borrow();
        let state = pgc.cards(list);
        let empty = state.cards.is_empty();
        let footer = match &state.status {
            AppendPage::Available(_) | AppendPage::Loading { .. } if empty => {
                Some(ui::notice(palette, "正在加载…", None).into_any_element())
            }
            AppendPage::Loading { .. } => Some(ui::append_loading(cx).into_any_element()),
            AppendPage::Failed { error, .. } => {
                let retry = ui::button("pgc-load-cards", "重新加载", false).on_click(cx.listener(
                    move |view, _, _, cx| Self::load_pgc_cards(view.pgc_page(), kind, list, cx),
                ));
                Some(
                    ui::notice(palette, "列表加载失败", Some(&error.to_string()))
                        .child(retry)
                        .into_any_element(),
                )
            }
            AppendPage::LoginRequired => Some(
                ui::notice(palette, "请登录主账号", None)
                    .child(
                        ui::button("pgc-sign-in", "账号与登录", true).on_click(cx.listener(
                            |view, _, window, cx| {
                                view.open_settings(
                                    OpenSettings::Section(Section::Accounts),
                                    window,
                                    cx,
                                )
                            },
                        )),
                    )
                    .into_any_element(),
            ),
            AppendPage::Finished if empty => {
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
            AppendPage::Available(_) | AppendPage::Finished => None,
        };
        let body = div()
            .flex()
            .flex_col()
            .gap_3()
            .when(!empty, |section| {
                section.child(self.pgc_grid(grid, palette, window, cx))
            })
            .children(footer);
        let Some(next) = state.status.available() else {
            return body;
        };
        self.on_list_near_bottom(body, PaginationTrigger::AtBottom, cx, move |_, page, cx| {
            let state = page.pgc().borrow();
            let ready = state.mode == Mode::Cards(list)
                && state.cards(list).status.available() == Some(next);
            drop(state);
            if ready {
                Self::load_pgc_cards(page, kind, list, cx);
            }
        })
    }

    fn pgc_index(
        &self,
        kind: BrowseKind,
        grid: CardGrid,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let visit = self.pgc_page();
        let page = visit.pgc().borrow();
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
            Read::Ready(filters) => self
                .pgc_index_controls(kind, category, filters, palette, cx)
                .into_any_element(),
        };
        let controls = div()
            .flex()
            .flex_col()
            .gap_3()
            .when(kind == BrowseKind::Film, |section| {
                section.child(sub_tab_bar(
                    "pgc-film-categories",
                    FilmCategory::ALL.map(|item| {
                        let visit = Rc::downgrade(visit);
                        sub_tab(
                            ("pgc-film-category", item as usize),
                            item.label(),
                            None,
                            category == IndexCategory::Film(item),
                            palette,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            let Some(page) = view.active_page(&visit) else {
                                return;
                            };
                            if page.pgc().borrow().index.film_category != item {
                                page.pgc().borrow_mut().index = Index {
                                    film_category: item,
                                    ..Index::default()
                                };
                                page.reset_scroll();
                                Self::load_pgc_filters(&page, BrowseKind::Film, cx);
                            }
                        }))
                    }),
                    ScrollArrows::OnOverflow(palette),
                    SubTabAlignment::Start,
                ))
            })
            .child(filters);
        browse_sections(Some(controls), self.settings.scale()).when(
            matches!(page.index.filters, Read::Ready(_)),
            |section| {
                section.child(self.pgc_card_list(kind, CardList::Index, grid, palette, window, cx))
            },
        )
    }

    fn pgc_index_controls(
        &self,
        kind: BrowseKind,
        category: IndexCategory,
        filters: &IndexFilters,
        palette: Palette,
        cx: &Context<Self>,
    ) -> FilterBar {
        let view = cx.weak_entity();
        let visit = Rc::downgrade(self.pgc_page());
        let edit: EditIndex = Rc::new(move |edit, cx| {
            let _ = view.update(cx, |view, cx| {
                if let Some(page) = view.active_page(&visit) {
                    Self::edit_pgc_index(&page, kind, category, edit, cx);
                }
            });
        });
        let mut visible = Vec::new();
        let mut hidden = Vec::new();
        let mut hidden_active = 0;
        let mut can_reset = false;
        let mut sort = None;
        for (index, filter) in filters.groups().iter().enumerate() {
            let choices = IndexChoices::new(index, filter);
            let field = filter.field();
            if matches!(field, IndexField::Order) {
                let edit = edit.clone();
                sort = Some(
                    sort_select(
                        "pgc-index-sort",
                        &filter.selected_option().name,
                        palette,
                        cx,
                    )
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        choices.menu(menu, &edit)
                    })
                    .into_any_element(),
                );
                continue;
            }
            let name = if matches!(field, IndexField::Version) {
                "版本"
            } else {
                filter.name()
            };
            let selection = FilterSelection::Value {
                name,
                selected: filter.active_option().map(|option| option.name.as_str()),
            };
            let active = selection.active();
            can_reset |= active;
            let position = match (kind, field) {
                (BrowseKind::Film, _) => index,
                (_, IndexField::Region) => 0,
                (_, IndexField::Style) => 1,
                (_, IndexField::Year) => 2,
                (_, IndexField::Status) => 3,
                _ => {
                    hidden_active += usize::from(active);
                    hidden.push((selection.label(), choices));
                    continue;
                }
            };
            let edit = edit.clone();
            visible.push((
                position,
                filter_select(("pgc-filter", index), selection, palette, cx)
                    .dropdown_menu(move |menu, _, _| choices.menu(menu, &edit))
                    .into_any_element(),
            ));
        }
        visible.sort_by_key(|(position, _)| *position);
        let more = (!hidden.is_empty()).then(|| {
            let edit = edit.clone();
            filter_select(
                "pgc-more-filters",
                FilterSelection::More(hidden_active),
                palette,
                cx,
            )
            .dropdown_menu(move |mut menu, window, cx| {
                for (label, choices) in &hidden {
                    let choices = choices.clone();
                    let edit = edit.clone();
                    menu = menu.submenu(label.clone(), window, cx, move |menu, _, _| {
                        choices.menu(menu, &edit)
                    });
                }
                menu
            })
            .into_any_element()
        });
        let reset = can_reset.then(|| {
            reset_filters("pgc-reset-filters", palette, cx)
                .on_click(move |_, _, cx| edit(IndexEdit::Reset, cx))
                .into_any_element()
        });
        FilterBar::scrolling("pgc-index-controls", palette)
            .filters(visible.into_iter().map(|(_, control)| control).chain(more))
            .actions(reset.into_iter().chain(sort))
    }

    fn edit_pgc_index(
        page: &Rc<PageState>,
        kind: BrowseKind,
        category: IndexCategory,
        edit: IndexEdit,
        cx: &mut Context<Self>,
    ) {
        let mut state = page.pgc().borrow_mut();
        if state.mode != Mode::Cards(CardList::Index) || state.index_category(kind) != category {
            return;
        }
        let Read::Ready(filters) = &mut state.index.filters else {
            return;
        };
        let changed = match edit {
            IndexEdit::Select { group, option } => filters.select(group, option),
            IndexEdit::Reset => filters.reset(),
        };
        if changed {
            state.index.cards = PagedCards::default();
            drop(state);
            page.reset_scroll();
            Self::load_pgc_cards(page, kind, CardList::Index, cx);
        }
    }

    fn pgc_schedule(
        &self,
        grid: CardGrid,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.pgc_page().pgc().borrow().schedule;
        let refresh = || {
            ui::button("pgc-refresh-schedule", "刷新时间表", false).on_click(
                cx.listener(|view, _, _, cx| Self::load_pgc_schedule(view.pgc_page(), cx)),
            )
        };
        let Read::Ready(days) = &state.days else {
            let notice = match &state.days {
                Read::Failed(error) => {
                    ui::notice(palette, "时间表加载失败", Some(&error.to_string())).child(refresh())
                }
                _ => ui::notice(palette, "正在加载时间表…", None),
            };
            return browse_sections(None::<Div>, self.settings.scale()).child(notice);
        };
        let contents = match state.selected_day() {
            Some(day) if !day.cards.is_empty() => self.pgc_grid(grid, palette, window, cx),
            Some(_) => ui::notice(palette, "当天暂无更新", None),
            None => ui::notice(palette, "暂无更新日期", None),
        };
        let dates = sub_tab_bar(
            "pgc-schedule-dates",
            days.iter().map(|day| {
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
                sub_tab(
                    ("pgc-schedule-date", timestamp),
                    label,
                    None,
                    Some(timestamp) == state.selected,
                    palette,
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    let page = view.pgc_page();
                    let mut state = page.pgc().borrow_mut();
                    if state.schedule.selected != Some(timestamp) {
                        state.schedule.selected = Some(timestamp);
                        state.keyboard.get_mut().clear();
                        page.reset_scroll();
                        cx.notify();
                    }
                }))
            }),
            ScrollArrows::OnOverflow(palette),
            SubTabAlignment::Start,
        );
        browse_sections(Some(dates), self.settings.scale()).child(contents)
    }

    fn pgc_grid(
        &self,
        grid: CardGrid,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let scale = self.settings.scale();
        let layout = BrowseCardLayout::new(grid.width * 4. / 3., scale, window);
        let page = self.pgc_page();
        let state = page.pgc().borrow();
        let cards = state.active_cards();
        let count = cards.len();
        let visit = Rc::downgrade(page);
        let view = cx.weak_entity();
        div().w_full().child(
            grid.visible_rows(count, layout.height(), scale, window, move |rows, _, cx| {
                if rows.is_empty() {
                    return Vec::new();
                }
                view.update(cx, |view, cx| {
                    let Some(page) = view.active_page(&visit) else {
                        return Vec::new();
                    };
                    let state = page.pgc().borrow();
                    let cards = state.active_cards();
                    let mut keyboard = state.keyboard.borrow_mut();
                    rows.render(|index| {
                        let card = &cards[index];
                        div()
                            .id(("pgc-card-menu", index))
                            .relative()
                            .child(
                                Self::pgc_card(&page, index, card, layout, scale, palette, cx)
                                    .track_focus(&keyboard.card_focus(&card.target, cx)),
                            )
                            .when(keyboard.active() == Some(&card.target), |card| {
                                card.child(selection_outline(palette))
                            })
                            .context_menu(copy_link_menu(card.target.address()))
                            .into_any_element()
                    })
                })
                .unwrap_or_default()
            })
            .keyboard(0, &page.scroll, &mut state.keyboard.borrow_mut()),
        )
    }

    fn pgc_card(
        page: &Rc<PageState>,
        index: usize,
        card: &PgcCard,
        layout: BrowseCardLayout,
        scale: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Button {
        let visit = Rc::downgrade(page);
        let target = card.target;
        let poster = div()
            .relative()
            .w_full()
            .h(layout.cover)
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
                    .gap(layout.gap)
                    .child(poster)
                    .child(
                        div()
                            .w_full()
                            .h(layout.title)
                            .overflow_hidden()
                            .text_size(px(14. * scale))
                            .line_height(layout.title * 0.5)
                            .font_weight(FontWeight::MEDIUM)
                            .whitespace_normal()
                            .line_clamp(2)
                            .child(card.title.clone()),
                    )
                    .child(
                        div()
                            .h(layout.metadata)
                            .truncate()
                            .text_size(px(12. * scale))
                            .line_height(layout.metadata)
                            .text_color(rgb(palette.muted))
                            .child(card.details.join(" · ")),
                    ),
            )
            .on_click(cx.listener(move |view, _, window: &mut Window, cx| {
                if view.active_page(&visit).is_some() {
                    view.open_playback_link(PlaybackLink::Season(target, None), None, window, cx);
                }
            }))
    }
}
