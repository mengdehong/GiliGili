use std::{cell::RefCell, collections::HashSet, num::NonZeroU32, rc::Rc};

use app_core::{
    Application, RequestError,
    accounts::Purpose,
    links::LinkTarget,
    live_browse::{LiveArea, LiveRoomCard, LiveRoomPage},
};
use gpui_kit::{
    App, ClickEvent, Context, Div, FontWeight, ObjectFit, Window,
    assets::IconName,
    component::{
        WindowExt,
        button::{Button, ButtonVariants},
        input::Input,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};

use crate::{
    MainView, PageContent, PageState,
    account_view::{self, AccountChanges},
    content::{BrowseCardLayout, CardGrid, PaginationTrigger},
    detail::VideoIdentity,
    live_view::room_from_url,
    ui::{self, AppendPage, DialogSize, Palette, Read},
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
    fn load(
        self,
        api: &Application,
        page: NonZeroU32,
    ) -> Result<Option<LiveRoomPage>, RequestError> {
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
    areas: Read<Vec<LiveArea>>,
    list: RoomList,
    main_account_revision: u64,
}

#[derive(Default)]
struct RoomList {
    rooms: Vec<LiveRoomCard>,
    load: AppendPage,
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
    fn live_page(&self) -> &Rc<PageState> {
        self.current_page().expect("live browse page is active")
    }

    fn live_click(
        page: &Rc<PageState>,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &Rc<PageState>, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let visit = Rc::downgrade(page);
        cx.listener(move |view, _, window, cx| {
            if let Some(page) = view.active_page(&visit) {
                action(view, &page, window, cx);
            }
        })
    }

    pub(crate) fn enter_live_browse(&mut self, cx: &mut Context<Self>) {
        let page = self.live_page();
        if matches!(page.live().borrow().areas, Read::Idle) {
            Self::load_live_areas(page, cx);
        }
        if matches!(
            page.live().borrow().list.load,
            AppendPage::Available(NonZeroU32::MIN)
        ) {
            Self::load_live_rooms(page, cx);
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
        if let Some(page) = self.current_page()
            && let PageContent::Live(state) = &page.content
            && matches!(
                state.borrow().list.load,
                AppendPage::Available(NonZeroU32::MIN)
            )
        {
            Self::load_live_rooms(page, cx);
        }
    }

    fn select_live_scope(page: &Rc<PageState>, scope: Scope, cx: &mut Context<Self>) {
        let mut state = page.live().borrow_mut();
        if state.scope == scope {
            return;
        }
        state.scope = scope;
        state.list = RoomList::default();
        drop(state);
        page.reset_scroll();
        Self::load_live_rooms(page, cx);
    }

    fn load_live_areas(page: &Rc<PageState>, cx: &mut Context<Self>) {
        let visit = Rc::downgrade(page);
        let api = crate::application(cx);
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api.live_directory().live_areas() })
                .await;
            let Some(page) = visit.upgrade() else { return };
            let _ = view.update(cx, |_, cx| {
                page.live().borrow_mut().areas = result.into();
                cx.notify();
            });
        });
        page.live().borrow_mut().areas = Read::Loading { _task: task };
        cx.notify();
    }

    fn load_live_rooms(page: &Rc<PageState>, cx: &mut Context<Self>) {
        let visit = Rc::downgrade(page);
        let mut state = page.live().borrow_mut();
        let scope = state.scope;
        let Some(page_number) = state.list.load.page_to_load() else {
            return;
        };
        let api = crate::application(cx);
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { scope.load(&api, page_number) })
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
                        AppendPage::after(page_number, result.has_next)
                    }
                    Ok(None) => AppendPage::LoginRequired,
                    Err(error) => AppendPage::Failed {
                        page: page_number,
                        error,
                    },
                };
                cx.notify();
            });
        });
        state.list.load = AppendPage::Loading { _task: task };
        cx.notify();
    }

    pub(crate) fn live_browse_contents(
        &self,
        width: f32,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let page = self.live_page();
        let scope = page.live().borrow().scope;
        let tabs = div()
            .flex()
            .flex_1()
            .min_w_0()
            .flex_wrap()
            .gap_2()
            .children(
                [(Scope::Hot, "热门"), (Scope::Following, "关注")]
                    .into_iter()
                    .enumerate()
                    .map(|(index, (item, label))| {
                        ui::button(("live-tab", index), label, scope == item).on_click(
                            Self::live_click(page, cx, move |_, page, _, cx| {
                                Self::select_live_scope(page, item, cx);
                            }),
                        )
                    }),
            )
            .children(Self::live_area_tabs(page, palette, cx));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div().flex().items_start().gap_2().child(tabs).child(
                    Self::icon_button(
                        "live-room-entry-trigger",
                        IconName::LogIn,
                        "打开直播间",
                        32.,
                    )
                    .flex_none()
                    .accessibility_id("live-room-entry-trigger")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.open_live_room_dialog(window, cx);
                    })),
                ),
            )
            .children(Self::live_area_filters(page, cx))
            .child(self.live_room_cards(page, width, palette, window, cx))
    }

    fn open_live_room_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        let input = self.live_input.clone();
        window.open_dialog(cx, move |dialog, window, cx| {
            let invalid = view
                .upgrade()
                .is_some_and(|view| view.read(cx).live_input_invalid);
            let palette = Palette::current(window, cx);
            let view = view.clone();
            ui::dialog(dialog, window, DialogSize::Small)
                .title("打开直播间")
                .close_button(false)
                .on_ok(|_, _, _| false)
                .child(Input::new(&input).accessibility_id("live-room-number"))
                .children(invalid.then(|| {
                    div()
                        .text_sm()
                        .text_color(rgb(palette.accent))
                        .child("请输入有效的直播间号或直播链接")
                }))
                .footer(div().flex().justify_end().child(
                    ui::button("open-live-room", "打开", true).on_click(move |_, window, cx| {
                        let _ = view.update(cx, |view, cx| view.submit_live_room(window, cx));
                    }),
                ))
        });
    }

    pub(crate) fn submit_live_room(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.live_input.read(cx).value();
        let text = text.trim();
        let room = text
            .parse()
            .ok()
            .or_else(|| match LinkTarget::parse(text)? {
                LinkTarget::Page(url) => room_from_url(&url),
                _ => None,
            });
        self.live_input_invalid = room.is_none();
        if let Some(room) = room {
            window.close_dialog(cx);
            self.open_live(room, window, cx);
        } else {
            cx.notify();
        }
    }

    fn live_area_tabs(
        page: &Rc<PageState>,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Vec<gpui_kit::AnyElement> {
        let state = page.live().borrow();
        match &state.areas {
            Read::Idle | Read::Loading { .. } => vec![],
            Read::Failed(error) => vec![
                ui::notice(palette, "分区加载失败", Some(&error.to_string()))
                    .child(ui::button("live-areas-retry", "重新加载分区", false).on_click(
                        Self::live_click(page, cx, |_, page, _, cx| {
                            Self::load_live_areas(page, cx);
                        }),
                    ))
                    .into_any_element(),
            ],
            Read::Ready(areas) => areas
                .iter()
                .map(|area| {
                    let parent = area.id;
                    let selected = matches!(state.scope, Scope::Area { parent: current, .. } if current == parent);
                    ui::button(("live-area", parent.get() as usize), &area.name, selected)
                        .on_click(Self::live_click(page, cx, move |_, page, _, cx| {
                            Self::select_live_scope(page, Scope::Area { parent, child: None }, cx);
                        }))
                        .into_any_element()
                })
                .collect(),
        }
    }

    fn live_area_filters(page: &Rc<PageState>, cx: &Context<Self>) -> Option<Div> {
        let state = page.live().borrow();
        let Scope::Area { parent, child } = state.scope else {
            return None;
        };
        let Read::Ready(areas) = &state.areas else {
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
        let visit = Rc::downgrade(page);
        let subareas = Button::new("live-subareas")
            .label(format!("子分区 · {selected}"))
            .icon(IconName::ChevronDown)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.scrollable(true).max_h(px(340.));
                for (id, label) in &options {
                    let view = view.clone();
                    let visit = visit.clone();
                    let id = *id;
                    menu = menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(id == child)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |view, cx| {
                                    if let Some(page) = view.active_page(&visit) {
                                        Self::select_live_scope(
                                            &page,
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
                            .on_click(Self::live_click(
                                page,
                                cx,
                                move |_, page, _, cx| {
                                    page.live().borrow_mut().preview = preview;
                                    cx.notify();
                                },
                            ))
                        }),
                ),
        )
    }

    fn live_room_cards(
        &self,
        page: &Rc<PageState>,
        width: f32,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let state = page.live().borrow();
        let list = &state.list;
        let empty = list.rooms.is_empty();
        let status = match &list.load {
            AppendPage::Available(_) | AppendPage::Loading { .. } if empty => {
                Some(ui::notice(palette, "正在加载直播…", None).into_any_element())
            }
            AppendPage::Loading { .. } => Some(ui::append_loading(cx).into_any_element()),
            AppendPage::Failed { error, .. } => {
                let retry = ui::button("live-load-rooms", "重新加载", false).on_click(
                    Self::live_click(page, cx, |_, page, _, cx| Self::load_live_rooms(page, cx)),
                );
                Some(
                    ui::status(
                        palette,
                        ui::Notice::Error,
                        "直播列表加载失败",
                        Some(&error.to_string()),
                    )
                    .child(retry)
                    .into_any_element(),
                )
            }
            AppendPage::LoginRequired => Some(
                ui::status(palette, ui::Notice::SignIn, "登录后查看关注的直播", None)
                    .child(ui::button("live-sign-in", "账号与登录", true).on_click(
                        Self::live_click(page, cx, |view, _, _, cx| {
                            account_view::open_or_focus(&mut view.account_window, cx)
                        }),
                    ))
                    .into_any_element(),
            ),
            AppendPage::Finished if empty => {
                Some(ui::notice(palette, state.scope.empty_text(), None).into_any_element())
            }
            AppendPage::Available(_) | AppendPage::Finished => None,
        };

        let scope = state.scope;
        let grid = CardGrid::videos(width, &self.settings);
        let scale = self.settings.scale();
        let body = div()
            .flex()
            .flex_col()
            .gap_3()
            .when(!empty, |body| {
                let layout = BrowseCardLayout::new(grid.width * 9. / 16., scale, window);
                let visit = Rc::downgrade(page);
                let view = cx.weak_entity();
                body.child(grid.visible_rows(
                    list.rooms.len(),
                    layout.height(),
                    scale,
                    window,
                    move |rows, _, cx| {
                        if rows.is_empty() {
                            return Vec::new();
                        }
                        view.update(cx, |view, cx| {
                            let Some(page) = view.active_page(&visit) else {
                                return Vec::new();
                            };
                            let state = page.live().borrow();
                            let preview = match state.scope {
                                Scope::Area { .. } => state.preview,
                                _ => Preview::Cover,
                            };
                            rows.render(|index| {
                                Self::live_room_card(
                                    &page,
                                    &state.list.rooms[index],
                                    preview,
                                    layout,
                                    scale,
                                    palette,
                                    cx,
                                )
                                .into_any_element()
                            })
                        })
                        .unwrap_or_default()
                    },
                ))
            })
            .children(status);
        let Some(next) = list.load.available() else {
            return body;
        };
        self.on_list_near_bottom(body, PaginationTrigger::AtBottom, cx, move |_, page, cx| {
            let state = page.live().borrow();
            let ready = state.scope == scope && state.list.load.available() == Some(next);
            drop(state);
            if ready {
                Self::load_live_rooms(page, cx);
            }
        })
    }

    fn live_room_card(
        page: &Rc<PageState>,
        card: &LiveRoomCard,
        preview: Preview,
        layout: BrowseCardLayout,
        scale: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Button {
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
            .on_click(Self::live_click(page, cx, move |view, _, window, cx| {
                view.open_live(room, window, cx);
            }))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(layout.gap)
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(layout.cover)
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
                            .child(details),
                    ),
            )
    }
}
