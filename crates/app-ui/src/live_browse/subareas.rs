use std::{num::NonZeroU32, rc::Rc};

use app_core::live_browse::LiveArea;
use gpui_kit::{
    Anchor, App, Context, Entity, Focusable, SharedString, Subscription, Task, Window,
    assets::IconName,
    component::{
        ActiveTheme, IndexPath, Sizable,
        list::{List, ListDelegate, ListEvent, ListItem, ListState},
        popover::Popover,
        searchable_list::{SearchableListDelegate, SearchableListItem, SearchableVec},
    },
    div,
    prelude::*,
    px,
};

use super::{AreaSelection, MainView, PageState, Palette, Scope};
use crate::ui::browse::{FilterSelection, filter_select};

#[derive(Clone)]
struct SubareaOption {
    id: Option<NonZeroU32>,
    label: SharedString,
}

impl SearchableListItem for SubareaOption {
    type Value = Option<NonZeroU32>;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.id
    }
}

struct SubareaOptions {
    items: SearchableVec<SubareaOption>,
    current: Option<NonZeroU32>,
}

impl ListDelegate for SubareaOptions {
    type Item = ListItem;

    fn items_count(&self, section: usize, _: &App) -> usize {
        self.items.items_count(section)
    }

    fn render_item(
        &mut self,
        index: IndexPath,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let item = self.items.item(index)?;
        Some(
            ListItem::new(index.row)
                .rounded_sm()
                .text_sm()
                .accessibility_label(item.label.clone())
                .check_icon(IconName::Check)
                .confirmed(item.id == self.current)
                .child(item.label.clone()),
        )
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        div()
            .p_3()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child("未找到匹配的子分区")
    }

    fn perform_search(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.items.perform_search(query, window, cx)
    }

    fn set_selected_index(
        &mut self,
        _: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
    }
}

struct SubareaPicker {
    list: Entity<ListState<SubareaOptions>>,
    _subscription: Subscription,
}

impl MainView {
    pub(super) fn live_subarea_picker(
        page: &Rc<PageState>,
        area: &LiveArea,
        child: Option<NonZeroU32>,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Popover {
        let selected = area
            .children
            .iter()
            .find(|subarea| Some(subarea.id) == child)
            .map(|subarea| subarea.name.as_str());
        let parent = area.id;
        let items = std::iter::once(SubareaOption {
            id: None,
            label: "全部".into(),
        })
        .chain(area.children.iter().map(|subarea| SubareaOption {
            id: Some(subarea.id),
            label: subarea.name.clone().into(),
        }))
        .collect::<Vec<_>>();
        let view = cx.weak_entity();
        let visit = Rc::downgrade(page);
        Popover::new(("live-subareas-popover", parent.get()))
            .anchor(Anchor::TopRight)
            .p_1()
            .trigger(filter_select(
                "live-subareas",
                FilterSelection::ValueOnly {
                    placeholder: "子分区",
                    selected,
                },
                palette,
                cx,
            ))
            .content(move |_, window, cx| {
                let popover = cx.weak_entity();
                let picker = window.use_keyed_state(
                    ("live-subareas-list", parent.get()),
                    cx,
                    |window, cx| {
                        let items = SearchableVec::new(items.clone());
                        let list = cx.new(|cx| {
                            ListState::new(
                                SubareaOptions {
                                    items,
                                    current: child,
                                },
                                window,
                                cx,
                            )
                            .searchable(true)
                        });
                        let focus = list.read(cx).focus_handle(cx);
                        let open = popover.clone();
                        window.on_next_frame(move |window, cx| {
                            if open
                                .upgrade()
                                .is_some_and(|popover| popover.read(cx).is_open())
                            {
                                window.focus(&focus, cx);
                            }
                        });
                        let view = view.clone();
                        let visit = visit.clone();
                        let subscription =
                            window.subscribe(&list, cx, move |list, event, window, cx| {
                                let ListEvent::Confirm(index) = event else {
                                    return;
                                };
                                let Some(item) = list.read(cx).delegate().items.item(*index) else {
                                    return;
                                };
                                let scope = Scope::Area(Some(AreaSelection {
                                    parent,
                                    child: item.id,
                                }));
                                let _ = view.update(cx, |view, cx| {
                                    if let Some(page) = view.active_page(&visit) {
                                        Self::select_live_scope(&page, scope, cx);
                                    }
                                });
                                let _ =
                                    popover.update(cx, |popover, cx| popover.dismiss(window, cx));
                            });
                        SubareaPicker {
                            list,
                            _subscription: subscription,
                        }
                    },
                );
                List::new(&picker.read(cx).list)
                    .w(px(246.))
                    .max_h(px(300.))
                    .small()
                    .search_placeholder("搜索子分区")
            })
    }
}
