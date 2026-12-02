use std::{cell::RefCell, collections::HashSet, num::NonZeroU32, rc::Rc};

use app_core::{
    Application, RequestError,
    accounts::Purpose,
    live_browse::{LiveArea, LiveRoomCard, LiveRoomPage},
};
use gpui_kit::{
    Context, Div, FontWeight, ObjectFit, Task,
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
    MainView, PageContent, PageState,
    account_view::{self, AccountChanges},
    content::card_dimensions,
    detail::VideoIdentity,
    ui::{self, Palette},
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Scope {
    #[default]
    Hot,
    Following,
    Area {
        parent: NonZeroU32,
        child: Option<NonZeroU32>,
    },
}

impl Scope {
    fn load(self, api: &Application, page: u32) -> Result<Option<LiveRoomPage>, RequestError> {
        match self {
            Self::Hot => api.live_directory().live_hot(page).map(Some),
            Self::Following => {
                let Some(identity) = VideoIdentity::selected(api)? else {
                    return Ok(None);
                };
                api.live_directory()
                    .live_following(page, identity.account().cookie)
                    .map(Some)
            }
            Self::Area { parent, child } => api
                .live_directory()
                .live_area_rooms(parent, child, page)
                .map(Some),
        }
    }

    fn empty_text(self) -> &'static str {
        match self {
            Self::Hot => "暂无热门直播",
            Self::Following => "关注的主播暂未开播",
            Self::Area { .. } => "当前分区暂无直播",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Preview {
    #[default]
    Cover,
    FirstFrame,
}

impl Preview {
    fn label(self) -> &'static str {
        match self {
            Self::Cover => "封面",
            Self::FirstFrame => "直播首帧",
        }
    }

    fn image(self, room: &LiveRoomCard) -> Option<&String> {
        match self {
            Self::Cover => room.cover.as_ref().or(room.first_frame.as_ref()),
            Self::FirstFrame => room.first_frame.as_ref().or(room.cover.as_ref()),
        }
    }
}

#[derive(Default)]
pub(crate) struct LiveBrowse {
    scope: Scope,
    preview: Preview,
    areas: Areas,
    list: RoomList,
    main_account_revision: u64,
}

#[derive(Default)]
enum Areas {
    #[default]
    Idle,
    Loading {
        _task: Task<()>,
    },
    Ready(Vec<LiveArea>),
    Failed(RequestError),
}

#[derive(Default)]
struct RoomList {
    rooms: Vec<LiveRoomCard>,
    load: RoomLoad,
}

enum RoomLoad {
    Available(u32),
    Loading { _task: Task<()> },
    Failed { page: u32, error: RequestError },
    LoginRequired,
    Finished,
}

impl Default for RoomLoad {
    fn default() -> Self {
        Self::Available(1)
    }
}

impl LiveBrowse {
    pub(crate) fn new(cx: &gpui_kit::App) -> Self {
        Self {
            main_account_revision: AccountChanges::revision(cx, Purpose::Main),
            ..Self::default()
        }
    }
}

impl PageState {
    fn live(&self) -> &RefCell<LiveBrowse> {
        match &self.content {
            PageContent::Live(state) => state,
            _ => unreachable!(),
        }
    }
}

impl MainView {
    fn live_browse(&self) -> &RefCell<LiveBrowse> {
        self.current_page()
            .expect("live browse page is active")
            .live()
    }

    pub(crate) fn enter_live_browse(&mut self, cx: &mut Context<Self>) {
        if matches!(self.live_browse().borrow().areas, Areas::Idle) {
            self.load_live_areas(cx);
        }
        if matches!(
            self.live_browse().borrow().list.load,
            RoomLoad::Available(1)
        ) {
            self.load_live_rooms(cx);
        }
    }

    pub(crate) fn refresh_live_browse_account(&mut self, cx: &mut Context<Self>) {
        let revision = AccountChanges::revision(cx, Purpose::Main);
        for (_, page) in self.history.pages() {
            if let PageContent::Live(state) = &page.content {
                let mut state = state.borrow_mut();
                let previous = std::mem::replace(&mut state.main_account_revision, revision);
                if revision != previous && state.scope == Scope::Following {
                    state.list = RoomList::default();
                    page.reset_scroll();
                }
            }
        }
        if self
            .current_page()
            .is_some_and(|page| matches!(&page.content, PageContent::Live(_)))
            && matches!(
                self.live_browse().borrow().list.load,
                RoomLoad::Available(1)
            )
        {
            self.load_live_rooms(cx);
        }
    }

    fn select_live_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        let page = self.current_page().expect("live browse page is active");
        let mut state = page.live().borrow_mut();
        if state.scope == scope {
            return;
        }
        state.scope = scope;
        state.list = RoomList::default();
        drop(state);
        page.reset_scroll();
        self.load_live_rooms(cx);
    }

    fn load_live_areas(&mut self, cx: &mut Context<Self>) {
        let page = Rc::downgrade(self.current_page().expect("live browse page is active"));
        let api = crate::application(cx);
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api.live_directory().live_areas() })
                .await;
            let Some(page) = page.upgrade() else { return };
            let _ = view.update(cx, |_, cx| {
                page.live().borrow_mut().areas = match result {
                    Ok(areas) => Areas::Ready(areas),
                    Err(error) => Areas::Failed(error),
                };
                cx.notify();
            });
        });
        self.live_browse().borrow_mut().areas = Areas::Loading { _task: task };
        cx.notify();
    }

    fn load_live_rooms(&mut self, cx: &mut Context<Self>) {
        let visit = Rc::downgrade(self.current_page().expect("live browse page is active"));
        let mut state = self.live_browse().borrow_mut();
        let scope = state.scope;
        let (RoomLoad::Available(page) | RoomLoad::Failed { page, .. }) = state.list.load else {
            return;
        };
        let api = crate::application(cx);
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { scope.load(&api, page) })
                .await;
            let Some(visit) = visit.upgrade() else { return };
            let _ = view.update(cx, |_, cx| {
                let list = &mut visit.live().borrow_mut().list;
                list.load = match result {
                    Ok(Some(result)) => {
                        let mut seen = list
                            .rooms
                            .iter()
                            .map(|room| room.room)
                            .collect::<HashSet<_>>();
                        list.rooms.extend(
                            result
                                .rooms
                                .into_iter()
                                .filter(|room| seen.insert(room.room)),
                        );
                        if result.has_next {
                            RoomLoad::Available(page + 1)
                        } else {
                            RoomLoad::Finished
                        }
                    }
                    Ok(None) => RoomLoad::LoginRequired,
                    Err(error) => RoomLoad::Failed { page, error },
                };
                cx.notify();
            });
        });
        state.list.load = RoomLoad::Loading { _task: task };
        cx.notify();
    }

    pub(crate) fn live_browse_contents(
        &self,
        width: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let scope = self.live_browse().borrow().scope;
        let tabs = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(
                [(Scope::Hot, "热门"), (Scope::Following, "关注")]
                    .into_iter()
                    .enumerate()
                    .map(|(index, (item, label))| {
                        ui::button(("live-tab", index), label, scope == item).on_click(
                            cx.listener(move |view, _, _, cx| view.select_live_scope(item, cx)),
                        )
                    }),
            )
            .children(self.live_area_tabs(palette, cx));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(tabs)
            .children(self.live_area_filters(cx))
            .child(self.live_room_entry(palette, cx))
            .child(self.live_room_cards(width, palette, cx))
    }

    fn live_area_tabs(&self, palette: Palette, cx: &Context<Self>) -> Vec<gpui_kit::AnyElement> {
        match &self.live_browse().borrow().areas {
            Areas::Idle | Areas::Loading { .. } => vec![],
            Areas::Failed(error) => vec![
                ui::notice(palette, "分区加载失败", Some(&error.to_string()))
                    .child(ui::button("live-areas-retry", "重新加载分区", false).on_click(
                        cx.listener(|view, _, _, cx| view.load_live_areas(cx)),
                    ))
                    .into_any_element(),
            ],
            Areas::Ready(areas) => areas
                .iter()
                .map(|area| {
                    let parent = area.id;
                    let selected = matches!(self.live_browse().borrow().scope, Scope::Area { parent: current, .. } if current == parent);
                    ui::button(("live-area", parent.get() as usize), &area.name, selected)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.select_live_scope(Scope::Area { parent, child: None }, cx);
                        }))
                        .into_any_element()
                })
                .collect(),
        }
    }

    fn live_area_filters(&self, cx: &Context<Self>) -> Option<Div> {
        let state = self.live_browse().borrow();
        let Scope::Area { parent, child } = state.scope else {
            return None;
        };
        let Areas::Ready(areas) = &state.areas else {
            return None;
        };
        let area = areas.iter().find(|area| area.id == parent)?;
        let selected = area
            .children
            .iter()
            .find(|subarea| Some(subarea.id) == child)
            .map_or("全部", |subarea| subarea.name.as_str());
        let options = std::iter::once((None, "全部".to_owned()))
            .chain(
                area.children
                    .iter()
                    .map(|subarea| (Some(subarea.id), subarea.name.clone())),
            )
            .collect::<Vec<_>>();
        let view = cx.weak_entity();
        let subareas = Button::new("live-subareas")
            .label(format!("子分区 · {selected}"))
            .icon(IconName::ChevronDown)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.scrollable(true).max_h(px(340.));
                for (id, label) in &options {
                    let view = view.clone();
                    let id = *id;
                    menu = menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(id == child)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |view, cx| {
                                    if view.current_page().is_some_and(|page| {
                                        matches!(&page.content, PageContent::Live(_))
                                    }) {
                                        view.select_live_scope(
                                            Scope::Area { parent, child: id },
                                            cx,
                                        );
                                    }
                                });
                            }),
                    );
                }
                menu
            });
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(subareas)
                .children(
                    [Preview::Cover, Preview::FirstFrame]
                        .into_iter()
                        .enumerate()
                        .map(|(index, preview)| {
                            ui::button(
                                ("live-preview", index),
                                preview.label(),
                                preview == state.preview,
                            )
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    view.live_browse().borrow_mut().preview = preview;
                                    cx.notify();
                                },
                            ))
                        }),
                ),
        )
    }

    fn live_room_cards(&self, width: f32, palette: Palette, cx: &Context<Self>) -> Div {
        let state = self.live_browse().borrow();
        let list = &state.list;
        let empty = list.rooms.is_empty();
        let load = |label| {
            ui::button("live-load-rooms", label, false)
                .on_click(cx.listener(|view, _, _, cx| view.load_live_rooms(cx)))
        };
        let status =
            match &list.load {
                RoomLoad::Available(_) => Some(load("加载更多").into_any_element()),
                RoomLoad::Loading { .. } => {
                    Some(ui::notice(palette, "正在加载直播…", None).into_any_element())
                }
                RoomLoad::Failed { error, .. } => Some(
                    ui::status(
                        palette,
                        ui::Notice::Error,
                        "直播列表加载失败",
                        Some(&error.to_string()),
                    )
                    .child(load("重新加载"))
                    .into_any_element(),
                ),
                RoomLoad::LoginRequired => Some(
                    ui::status(palette, ui::Notice::SignIn, "登录后查看关注的直播", None)
                        .child(ui::button("live-sign-in", "账号与登录", true).on_click(
                            cx.listener(|view, _, _, cx| {
                                account_view::open_or_focus(&mut view.account_window, cx)
                            }),
                        ))
                        .into_any_element(),
                ),
                RoomLoad::Finished if empty => {
                    Some(ui::notice(palette, state.scope.empty_text(), None).into_any_element())
                }
                RoomLoad::Finished => None,
            };

        let grid = card_dimensions(width, &self.settings, true);
        let preview = match state.scope {
            Scope::Area { .. } => state.preview,
            _ => Preview::Cover,
        };
        let scale = self.settings.scale();
        let grid = grid.container()
            .gap_y(px(24. * scale))
            .children(list.rooms.iter().map(|card| {
                let room = card.room;
                let details = card
                    .streamer
                    .iter()
                    .chain(card.area.iter())
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(" · ");
                Button::new(format!("live-room-{room}"))
                    .ghost()
                    .p_0()
                    .h_auto()
                    .w_full()
                    .min_w_0()
                    .accessibility_label(card.title.clone())
                    .on_click(
                        cx.listener(move |view, _, window, cx| view.open_live(room, window, cx)),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(6. * scale))
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .h(px(grid.width * 9. / 16.))
                                    .child(ui::cover(preview.image(card), ObjectFit::Cover))
                                    .child(div().absolute().top_2().left_2().child(ui::badge(
                                        palette,
                                        if card.live { "直播中" } else { "未开播" },
                                        card.live.then_some(palette.danger),
                                        false,
                                    )))
                                    .children(card.online.map(|online| {
                                        div().absolute().right_2().bottom_2().child(ui::badge(
                                            Palette::DARK,
                                            format!("{online} 人在线"),
                                            None,
                                            false,
                                        ))
                                    })),
                            )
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
                                    .child(details),
                            ),
                    )
            }));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .when(!empty, |list| list.child(grid))
            .children(status)
    }
}
